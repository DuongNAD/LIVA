#![forbid(unsafe_code)]
//! Kiểm thử tích hợp & bảo mật cho `liva-cup-bridge --health` / `--status` (Thẻ K3).
//!
//! Xác minh:
//! - In đủ 6 thông tin: phiên bản, trạng thái ghép đôi, kết nối tới LIVA, phản hồi WLED,
//!   trạng thái mic tắt (M34 nếu có), và thiết bị âm thanh mặc định.
//! - Tuyệt đối không lộ `auth_token`, `session.token`, chứng chỉ (`cert_der_hex`),
//!   khóa riêng (`key_pkcs8_der_hex`), hay dấu vân tay máy chủ (`server_fp_hex`) ra stdout/stderr.
//! - Hoàn toàn chỉ-đọc: chạy trên `state_dir` rỗng không tạo bất kỳ tệp nào.

use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::process::Command;
use std::time::Duration;

use liva_body_link::{IdentityRole, SelfSignedIdentity};
use liva_cup_bridge::{
    BridgeStore, HealthConfig, LivaReachability, MicMuteHealth, MockAudioProbe, PairedServerRecord,
    PairingHealth, WledConfig, WledHealth, format_health_report, run_health_check_with_audio,
    write_session_token_file,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use zeroize::Zeroizing;

fn loopback_ephemeral() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
}

async fn start_mock_wled_info_server() -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind(loopback_ephemeral())
        .await
        .expect("bind mock wled");
    let addr = listener.local_addr().expect("wled addr");
    let task = tokio::spawn(async move {
        if let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = [0u8; 2048];
            let _ = sock.read(&mut buf).await;
            let body = r#"{"ver":"0.16.0","name":"WLED-Lyra-Test","leds":{"count":20}}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.flush().await;
        }
    });
    (addr, task)
}

#[tokio::test]
async fn health_cli_binary_reports_all_fields_and_never_leaks_secrets() {
    let state_dir = tempfile::tempdir().expect("tempdir");
    let store = BridgeStore::new(state_dir.path().to_path_buf());

    // 1. Tạo danh tính thật (chứa cert_der_hex & key_pkcs8_der_hex)
    let _cup_id = store
        .load_or_generate_identity("cup-k3-test")
        .expect("generate cup identity");
    let raw_identity =
        fs::read_to_string(state_dir.path().join("cup_identity.json")).expect("read identity json");
    let parsed_id: serde_json::Value =
        serde_json::from_str(&raw_identity).expect("parse identity json");
    let cert_hex = parsed_id["cert_der_hex"].as_str().expect("cert_der_hex");
    let key_hex = parsed_id["key_pkcs8_der_hex"]
        .as_str()
        .expect("key_pkcs8_der_hex");
    assert!(cert_hex.len() > 64);
    assert!(key_hex.len() > 64);

    // 2. Tạo máy chủ LIVA TCP giả cục bộ & lưu paired_server.json với auth_token đặc trưng
    let liva_listener = TcpListener::bind(loopback_ephemeral())
        .await
        .expect("bind mock liva");
    let liva_addr = liva_listener.local_addr().expect("liva addr");
    let liva_task = tokio::spawn(async move { while liva_listener.accept().await.is_ok() {} });

    let server_id =
        SelfSignedIdentity::generate("liva-server-k3", IdentityRole::Server).expect("server id");
    let secret_auth_token = "K3_SUPER_SECRET_AUTH_TOKEN_9876543210ABCDEF";
    let server_fp_hex = server_id.fingerprint_hex();
    store
        .save_paired_server(&PairedServerRecord {
            host: "127.0.0.1".to_string(),
            port: liva_addr.port(),
            server_fp: server_id.fingerprint(),
            server_fp_hex: server_fp_hex.clone(),
            device_id: "cup-k3-dev-01".to_string(),
            auth_token: Zeroizing::new(secret_auth_token.to_string()),
        })
        .expect("save paired_server.json");

    // 3. Tạo session.token 0600 với giá trị bí mật riêng
    let secret_session_token = "deadbeefcafebabe0123456789abcdefdeadbeefcafebabe0123456789abcdef";
    let token_path = state_dir.path().join("session.token");
    write_session_token_file(&token_path, secret_session_token).expect("write session.token");

    // 4. Tạo mic_mute_state.json (M34) để kiểm tra đọc chỉ-đọc trạng thái tắt mic
    fs::write(
        state_dir.path().join("mic_mute_state.json"),
        br#"{"mic_muted":true}"#,
    )
    .expect("write mic_mute_state.json");

    // 5. Mở mock WLED /json/info
    let (wled_addr, wled_task) = start_mock_wled_info_server().await;

    // 6a. SEC-CUP-01: chạy binary mặc định (KHÔNG bật cờ test) → phải CHẶN loopback 127.0.0.1
    let bin_path = env!("CARGO_BIN_EXE_liva-cup-bridge");
    let state_dir_prod = state_dir.path().to_path_buf();
    let token_path_prod = token_path.clone();
    let wled_url_prod = format!("http://127.0.0.1:{}", wled_addr.port());

    let prod_output = tokio::task::spawn_blocking(move || {
        Command::new(bin_path)
            .arg("--health")
            .arg("--state-dir")
            .arg(&state_dir_prod)
            .arg("--wled-url")
            .arg(&wled_url_prod)
            .arg("--session-token-file")
            .arg(&token_path_prod)
            .output()
            .expect("run liva-cup-bridge --health (production default)")
    })
    .await
    .expect("join blocking (prod)");

    assert!(prod_output.status.success());
    let prod_stdout = String::from_utf8_lossy(&prod_output.stdout);
    assert!(
        prod_stdout.contains("wled                 : invalid_config"),
        "SEC-CUP-01: binary mặc định phải chặn WLED loopback 127.0.0.1; nhận được:\n{prod_stdout}"
    );

    // 6b. Chạy binary thật `liva-cup-bridge --health` với cờ test tường minh `--allow-loopback-wled-for-test`
    let state_dir_arg = state_dir.path().to_path_buf();
    let token_path_arg = token_path.clone();
    let wled_url_arg = format!("http://127.0.0.1:{}", wled_addr.port());

    let output = tokio::task::spawn_blocking(move || {
        Command::new(bin_path)
            .arg("--health")
            .arg("--state-dir")
            .arg(&state_dir_arg)
            .arg("--wled-url")
            .arg(&wled_url_arg)
            .arg("--allow-loopback-wled-for-test")
            .arg("--session-token-file")
            .arg(&token_path_arg)
            .output()
            .expect("run liva-cup-bridge --health")
    })
    .await
    .expect("join blocking");

    liva_task.abort();
    wled_task.abort();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "--health phải thoát 0; stderr={stderr}; stdout={stdout}"
    );

    // Khẳng định BẢO MẬT (kiểm trước tiên): không bao giờ lộ token, chứng chỉ hay khoá ra stdout lẫn stderr
    let combined = format!("{stdout}\n{stderr}");
    for (label, secret) in [
        ("auth_token", secret_auth_token),
        ("session.token", secret_session_token),
        ("cert_der_hex prefix", &cert_hex[..48]),
        ("key_pkcs8_der_hex prefix", &key_hex[..48]),
        ("server_fp_hex", server_fp_hex.as_str()),
        ("PEM PRIVATE KEY", "BEGIN PRIVATE KEY"),
        ("PEM CERTIFICATE", "BEGIN CERTIFICATE"),
    ] {
        assert!(
            !combined.contains(secret),
            "VI PHẠM BẢO MẬT: đầu ra --health làm lộ {label}!\n{combined}"
        );
    }

    // Kiểm tra đủ 6 mục báo cáo
    assert!(
        stdout.contains(env!("CARGO_PKG_VERSION")),
        "thiếu phiên bản: {stdout}"
    );
    assert!(
        stdout.contains("paired               : yes (device_id=cup-k3-dev-01)"),
        "thiếu trạng thái ghép đôi: {stdout}"
    );
    assert!(
        stdout.contains("liva_reachable       : yes"),
        "thiếu trạng thái nối LIVA: {stdout}"
    );
    assert!(
        stdout.contains("wled                 : ok (ver=0.16.0, name=WLED-Lyra-Test)"),
        "thiếu phản hồi WLED: {stdout}"
    );
    assert!(
        stdout.contains("mic_muted            : true"),
        "thiếu trạng thái tắt mic: {stdout}"
    );
    assert!(
        stdout.contains("default_audio_device :"),
        "thiếu dòng thiết bị âm thanh mặc định: {stdout}"
    );
}

#[test]
fn health_cli_is_strictly_read_only_and_supports_status_alias() {
    let empty_dir = tempfile::tempdir().expect("tempdir");
    let bin_path = env!("CARGO_BIN_EXE_liva-cup-bridge");

    let output = Command::new(bin_path)
        .arg("--status")
        .arg("--state-dir")
        .arg(empty_dir.path())
        .output()
        .expect("run liva-cup-bridge --status");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("paired               : no"), "{stdout}");
    assert!(
        stdout.contains("cup_identity_present : no"),
        "phải báo chưa có danh tính: {stdout}"
    );
    assert!(
        stdout.contains("liva_reachable       : skipped"),
        "{stdout}"
    );
    assert!(
        stdout.contains("wled                 : not_configured"),
        "{stdout}"
    );
    assert!(
        stdout.contains("mic_muted            : unavailable"),
        "{stdout}"
    );

    // Đảm bảo chỉ-đọc: không tạo bất kỳ tệp nào trong state_dir rỗng
    let entries: Vec<_> = fs::read_dir(empty_dir.path()).expect("read_dir").collect();
    assert!(
        entries.is_empty(),
        "--health/--status không được phép tạo tệp trong state_dir: {entries:?}"
    );
}

#[tokio::test]
async fn health_check_reports_unreachable_liva_ssrf_wled_and_mock_audio() {
    let state_dir = tempfile::tempdir().expect("tempdir");
    let store = BridgeStore::new(state_dir.path().to_path_buf());

    // Lấy 1 cổng đã đóng để chắc chắn TCP connect báo unreachable
    let closed_port = {
        let l = TcpListener::bind(loopback_ephemeral()).await.unwrap();
        l.local_addr().unwrap().port()
    };
    let server_id =
        SelfSignedIdentity::generate("liva-closed-k3", IdentityRole::Server).expect("server id");
    store
        .save_paired_server(&PairedServerRecord {
            host: "127.0.0.1".to_string(),
            port: closed_port,
            server_fp: server_id.fingerprint(),
            server_fp_hex: server_id.fingerprint_hex(),
            device_id: "cup-k3-closed".to_string(),
            auth_token: Zeroizing::new("TOKEN_NEVER_PRINT_123456".to_string()),
        })
        .expect("save paired");

    let cfg = HealthConfig {
        state_dir: state_dir.path().to_path_buf(),
        wled: Some(WledConfig {
            base_url: "http://169.254.169.254".to_string(),
            timeout: Duration::from_millis(500),
            max_brightness: 128,
            allow_loopback_for_test: false,
        }),
        connect_timeout: Duration::from_millis(500),
    };
    let audio = MockAudioProbe {
        device: "reSpeaker XVF3800 4-Mic Array Analog Stereo".to_string(),
    };
    let report = run_health_check_with_audio(&cfg, &audio).await;

    assert!(matches!(report.pairing, PairingHealth::Paired { .. }));
    assert!(matches!(report.liva, LivaReachability::Unreachable(_)));
    assert!(matches!(report.wled, WledHealth::InvalidConfig(_)));

    // SEC-CUP-01: WLED loopback cũng phải trả InvalidConfig trong chế độ production
    let loopback_cfg = HealthConfig {
        state_dir: state_dir.path().to_path_buf(),
        wled: Some(WledConfig {
            base_url: "http://127.0.0.1:9444".to_string(),
            ..WledConfig::default()
        }),
        connect_timeout: Duration::from_millis(500),
    };
    let loopback_report = run_health_check_with_audio(&loopback_cfg, &audio).await;
    assert!(matches!(loopback_report.wled, WledHealth::InvalidConfig(_)));
    assert_eq!(report.mic_mute, MicMuteHealth::Unavailable);
    assert_eq!(
        report.default_audio_device,
        "reSpeaker XVF3800 4-Mic Array Analog Stereo"
    );

    let formatted = format_health_report(&report);
    assert!(formatted.contains("reSpeaker XVF3800"));
    assert!(formatted.contains("invalid_config"));
    assert!(!formatted.contains("TOKEN_NEVER_PRINT_123456"));
}
