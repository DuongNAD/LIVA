//! Kiểm thử tích hợp & đối kháng cho M19 B6a (`liva-native-core/src/cup/`).

use std::future::Future;
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use liva_body_link::{
    BodyLinkMessage, ClientPairingSession, ErrorCode, FrameType, HeartbeatPacket, IdentityRole,
    PROTOCOL_VERSION_MAJOR, PresencePayload, PresenceSource, PresenceState, RawFrame,
    SelfSignedIdentity, ServerCertPolicy, body_link_server_name, build_client_config,
    decode_envelope, encode_envelope, extract_peer_fingerprint,
};
use liva_body_sim::SimClient;
use liva_native_core::authorization::authorize_command;
use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::cup::{
    CupConfig, CupServer, CupStatus, configured_bind_addr_from, serve_global_with_config,
    with_scoped_handle, with_scoped_startup_failure,
};
use liva_native_core::{AppState, CommandPrincipal, db, handle_command_as, stt, tts};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Barrier;
use tokio_rustls::TlsConnector;

fn loopback_ephemeral() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
}

fn test_state() -> Arc<AppState> {
    let db = db::DatabasePool::new_in_memory().expect("in-memory database");
    let stt_manager = stt::SttManager::new("non-existent-model");
    let mock_capturer = Arc::new(liva_native_core::vision::capture::MockScreenCapturer::new(
        64,
        64,
        liva_native_core::vision::capture::PixelFormat::Rgba,
    ));

    Arc::new(AppState {
        db,
        crypto: EncryptionEngine::new_rescue("cup-test-master-key-0123456789abcdef"),
        stt: tokio::sync::Mutex::new(stt_manager),
        tts: tokio::sync::Mutex::new(None),
        tts_player: tts::audio::TtsAudioPlayer::new(None),
        llm: AppState::mock_llm(),
        vad: tokio::sync::Mutex::new(None),
        denoiser: tokio::sync::Mutex::new(None),
        turn_shadow: tokio::sync::Mutex::new(None),
        aec: tokio::sync::Mutex::new(None),
        mcp_server: Arc::new(liva_native_core::mcp::server::NativeMcpServer::new(
            "test_vault",
        )),
        embedder: AppState::empty_embedder(),
        vision: tokio::sync::Mutex::new(liva_native_core::vision::VisionManager::new(
            mock_capturer,
            liva_native_core::vision::VisionConfig::default(),
        )),
        active_recall: Arc::new(liva_native_core::active_recall::ActiveRecallManager::new()),
        cua: AppState::mock_cua(),
    })
}

fn test_cup_config(dir: &tempfile::TempDir) -> CupConfig {
    CupConfig {
        trust_store_path: dir.path().join("cup_trust.enc"),
        ..CupConfig::for_bind(loopback_ephemeral())
    }
}

struct SharedLogBuffer(Arc<Mutex<Vec<u8>>>);

struct BufWriterGuard(Arc<Mutex<Vec<u8>>>);

impl Write for BufWriterGuard {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .expect("log buffer mutex")
            .extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for SharedLogBuffer {
    type Writer = BufWriterGuard;

    fn make_writer(&'a self) -> Self::Writer {
        BufWriterGuard(Arc::clone(&self.0))
    }
}

struct RunWithDispatch<T> {
    dispatch: tracing::Dispatch,
    inner: Pin<Box<dyn Future<Output = T> + Send>>,
}

impl<T> RunWithDispatch<T> {
    fn new(dispatch: tracing::Dispatch, fut: impl Future<Output = T> + Send + 'static) -> Self {
        Self {
            dispatch,
            inner: Box::pin(fut),
        }
    }
}

impl<T> Future for RunWithDispatch<T> {
    type Output = T;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let dispatch = self.dispatch.clone();
        let inner = self.inner.as_mut();
        tracing::dispatcher::with_default(&dispatch, || inner.poll(cx))
    }
}

#[tokio::test]
async fn cup_disabled_by_default_status_and_config_parsing() {
    assert_eq!(configured_bind_addr_from(None, None), None);
    assert_eq!(
        configured_bind_addr_from(Some("false"), Some("0.0.0.0:9443")),
        None
    );
    assert_eq!(
        configured_bind_addr_from(Some("1"), None),
        Some("127.0.0.1:9443".parse().unwrap())
    );
    assert_eq!(
        configured_bind_addr_from(Some("true"), Some("127.0.0.1:19443")),
        Some("127.0.0.1:19443".parse().unwrap())
    );
    assert_eq!(configured_bind_addr_from(Some("1"), Some("bad-addr")), None);

    let state = test_state();
    with_scoped_handle(None, async move {
        let status_val = handle_command_as(
            CommandPrincipal::TauriDashboard,
            state.clone(),
            "cup:status",
            json!({}),
            None,
            None,
        )
        .await
        .expect("cup:status phải trả về trạng thái tắt");
        let parsed: CupStatus = serde_json::from_value(status_val).expect("parse CupStatus");
        assert!(!parsed.enabled);
        assert!(!parsed.running);
        assert!(parsed.bind_addr.is_none());

        for verb in ["cup:pair_start", "cup:pair_cancel", "cup:unpair"] {
            let err = handle_command_as(
                CommandPrincipal::TauriDashboard,
                state.clone(),
                verb,
                json!({}),
                None,
                None,
            )
            .await
            .expect_err("khi tắt phải báo lỗi");
            assert!(err.contains("chưa bật"), "{verb}: {err}");
        }
    })
    .await;
}

#[tokio::test]
async fn cup_ipc_authorization_dashboard_only_denies_widget_setup_telegram_local_cli() {
    let state = test_state();
    let cmds = [
        "cup:pair_start",
        "cup:pair_cancel",
        "cup:status",
        "cup:unpair",
    ];
    let denied_principals = [
        CommandPrincipal::TauriWidget,
        CommandPrincipal::TauriSetup,
        CommandPrincipal::Telegram,
        CommandPrincipal::LocalCli,
    ];

    with_scoped_handle(None, async move {
        for cmd in cmds {
            assert!(authorize_command(CommandPrincipal::TauriDashboard, cmd).is_ok());
            for principal in denied_principals {
                assert!(
                    authorize_command(principal, cmd).is_err(),
                    "{principal:?} phải bị từ chối ở authorize_command({cmd})"
                );
                let err = handle_command_as(principal, state.clone(), cmd, json!({}), None, None)
                    .await
                    .expect_err("handle_command_as phải từ chối principal ngoài Dashboard");
                assert!(
                    err.contains("not authorized"),
                    "{principal:?} với {cmd} -> {err}"
                );
            }
        }
    })
    .await;
}

#[tokio::test]
async fn cup_e2e_pair_connect_heartbeat_presence_encrypted_store_and_unpair_revocation() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = test_state();
    let cfg = test_cup_config(&dir);
    let trust_path = cfg.trust_store_path.clone();

    let server = CupServer::start(cfg, state.crypto.clone())
        .await
        .expect("start CupServer");
    let handle = server.handle();
    let addr = handle.local_addr();
    let fp_server = handle.server_fingerprint();

    with_scoped_handle(Some(handle.clone()), async move {
        let ticket_val = handle_command_as(
            CommandPrincipal::TauriDashboard,
            state.clone(),
            "cup:pair_start",
            json!({ "host": "127.0.0.1" }),
            None,
            None,
        )
        .await
        .expect("cup:pair_start");

        let code = ticket_val["code"].as_str().expect("code").to_string();
        let qr = ticket_val["qrUri"].as_str().expect("qrUri");
        assert_eq!(code.len(), 7);
        assert!(qr.starts_with("liva-pair://v1?host=127.0.0.1&"));
        assert_eq!(
            ticket_val["serverFingerprint"].as_str().unwrap(),
            handle.server_fingerprint_hex()
        );

        let cup_id = SelfSignedIdentity::generate("e2e-cup", IdentityRole::Client).unwrap();
        let creds = SimClient::pair_tls(
            addr,
            &cup_id,
            Some(fp_server),
            "cup-b6a-1",
            "Lyra Desk Cup",
            &code,
        )
        .await
        .expect("SimClient SPAKE2 pairing phải thành công");

        assert_eq!(creds.device_id, "cup-b6a-1");
        assert_eq!(creds.pinned_server_cert_sha256, fp_server);

        // Xác minh cup_trust.enc mã hoá AES-256-GCM v2, không lộ plaintext token/tên thiết bị
        let raw_enc = std::fs::read_to_string(&trust_path).expect("đọc cup_trust.enc");
        assert!(raw_enc.starts_with("v2:"));
        assert!(!raw_enc.contains("cup-b6a-1"));
        assert!(!raw_enc.contains("Lyra Desk Cup"));
        assert!(!raw_enc.contains(&creds.device_token));

        // Kết nối bằng TLS 1.3 mTLS ghim vân tay + HELLO
        let mut client = SimClient::connect_tls_pinned(addr, &cup_id, fp_server)
            .await
            .expect("connect TLS pinned");
        let ack = client
            .handshake(&creds.device_id, &creds.device_token)
            .await
            .expect("HELLO_ACK");
        assert_eq!(ack.server_id, "liva-native-core");

        let state_env = client.recv_timeout(Duration::from_secs(2)).await.unwrap();
        assert!(matches!(state_env.message, BodyLinkMessage::State(_)));

        // Ping -> Pong
        client
            .send(&BodyLinkMessage::Ping(HeartbeatPacket {
                nonce: 42,
                timestamp_ms: 123_456,
            }))
            .await
            .unwrap();
        let pong_env = client.recv_timeout(Duration::from_secs(2)).await.unwrap();
        assert_eq!(
            pong_env.message,
            BodyLinkMessage::Pong(HeartbeatPacket {
                nonce: 42,
                timestamp_ms: 123_456,
            })
        );

        // Presence -> chỉ cập nhật trạng thái (QD-BODYLINK Q3, không kích LLM)
        client
            .send(&BodyLinkMessage::Presence(PresencePayload {
                state: PresenceState::Present,
                source: PresenceSource::Mmwave,
                confidence: Some(0.95),
                timestamp_ms: 999_001,
            }))
            .await
            .unwrap();

        tokio::time::sleep(Duration::from_millis(60)).await;
        let status_val = handle_command_as(
            CommandPrincipal::TauriDashboard,
            state.clone(),
            "cup:status",
            json!({}),
            None,
            None,
        )
        .await
        .expect("cup:status");
        let st: CupStatus = serde_json::from_value(status_val).unwrap();
        assert!(st.connected);
        assert_eq!(st.active_device_id.as_deref(), Some("cup-b6a-1"));
        assert_eq!(st.paired_devices.len(), 1);
        assert_eq!(
            st.last_presence.as_ref().map(|p| p.state),
            Some(PresenceState::Present)
        );
        // Bảo đảm PRESENCE không ghi thêm khung SPEECH/LLM hay chạm DB hội thoại
        assert!(
            client
                .try_recv_timeout(Duration::from_millis(100))
                .await
                .unwrap()
                .is_none()
        );

        // Bổ sung 2: cup:unpair ngắt phiên đang chạy ngay lập tức + xoá khỏi cup_trust.enc
        let unpair_val = handle_command_as(
            CommandPrincipal::TauriDashboard,
            state.clone(),
            "cup:unpair",
            json!({ "deviceId": "cup-b6a-1" }),
            None,
            None,
        )
        .await
        .expect("cup:unpair");
        assert_eq!(unpair_val["unpaired"], true);
        assert_eq!(unpair_val["disconnectedActive"], true);

        let err_env = client.recv_timeout(Duration::from_secs(2)).await.unwrap();
        match err_env.message {
            BodyLinkMessage::Error(e) => {
                assert_eq!(e.code, ErrorCode::ErrUnauthorized);
                assert!(e.fatal);
            }
            other => panic!("chờ ErrUnauthorized khi unpair, nhận {other:?}"),
        }

        // Token cũ kết nối lại sau unpair phải bị từ chối
        let mut client2 = SimClient::connect_tls_pinned(addr, &cup_id, fp_server)
            .await
            .unwrap();
        let err_reconnect = client2
            .handshake(&creds.device_id, &creds.device_token)
            .await
            .expect_err("token cũ sau unpair phải bị từ chối");
        assert!(err_reconnect.contains("ErrUnauthorized"), "{err_reconnect}");

        let st_after: CupStatus = serde_json::from_value(
            handle_command_as(
                CommandPrincipal::TauriDashboard,
                state.clone(),
                "cup:status",
                json!({}),
                None,
                None,
            )
            .await
            .unwrap(),
        )
        .unwrap();
        assert!(!st_after.connected);
        assert!(st_after.paired_devices.is_empty());
    })
    .await;

    server.shutdown().await;
}

#[tokio::test]
async fn cup_e2e_wrong_code_cancels_window_cancel_ipc_and_rejects_unpaired_tofu() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = test_state();
    let server = CupServer::start(test_cup_config(&dir), state.crypto.clone())
        .await
        .expect("start CupServer");
    let handle = server.handle();
    let addr = handle.local_addr();
    let fp_server = handle.server_fingerprint();

    with_scoped_handle(Some(handle.clone()), async move {
        let cup_id = SelfSignedIdentity::generate("stranger-cup", IdentityRole::Client).unwrap();

        // 1. Thiết bị lạ (chưa ghép) gửi HELLO bị từ chối (chặn TOFU ngoài bước ghép đôi)
        let mut client = SimClient::connect_tls_pinned(addr, &cup_id, fp_server)
            .await
            .unwrap();
        let err_hello = client
            .handshake("cup-stranger", "forged-token")
            .await
            .expect_err("chưa ghép không được HELLO");
        assert!(err_hello.contains("ErrUnauthorized"), "{err_hello}");

        // 2. Gửi khung khác trước HELLO/PAIR_START bị từ chối ErrHandshakeRequired
        let mut client_ping = SimClient::connect_tls_pinned(addr, &cup_id, fp_server)
            .await
            .unwrap();
        client_ping
            .send(&BodyLinkMessage::Ping(HeartbeatPacket {
                nonce: 1,
                timestamp_ms: 1,
            }))
            .await
            .unwrap();
        let ping_err = client_ping
            .recv_timeout(Duration::from_secs(2))
            .await
            .unwrap();
        assert!(matches!(
            ping_err.message,
            BodyLinkMessage::Error(e) if e.code == ErrorCode::ErrHandshakeRequired
        ));

        // 3. Mã sai huỷ cửa sổ ngay lập tức (MAX_PAIR_ATTEMPTS = 1)
        let ticket = handle_command_as(
            CommandPrincipal::TauriDashboard,
            state.clone(),
            "cup:pair_start",
            json!({}),
            None,
            None,
        )
        .await
        .unwrap();
        let real_code = ticket["code"].as_str().unwrap();
        let wrong_code = if real_code == "000-000" {
            "999-999"
        } else {
            "000-000"
        };

        let err_wrong = SimClient::pair_tls(addr, &cup_id, None, "cup-1", "Cup", wrong_code)
            .await
            .expect_err("sai mã phải thất bại");
        assert!(err_wrong.contains("ErrPairLocked"), "{err_wrong}");

        let err_retry = SimClient::pair_tls(addr, &cup_id, None, "cup-1", "Cup", real_code)
            .await
            .expect_err("sau 1 lần sai, dùng mã đúng vẫn phải bị từ chối");
        assert!(err_retry.contains("ErrPairLocked"), "{err_retry}");

        // 4. cup:pair_cancel đóng cửa sổ đang mở
        let ticket2 = handle_command_as(
            CommandPrincipal::TauriDashboard,
            state.clone(),
            "cup:pair_start",
            json!({}),
            None,
            None,
        )
        .await
        .unwrap();
        let cancel_res = handle_command_as(
            CommandPrincipal::TauriDashboard,
            state.clone(),
            "cup:pair_cancel",
            json!({}),
            None,
            None,
        )
        .await
        .unwrap();
        assert_eq!(cancel_res["cancelled"], true);
        assert_eq!(cancel_res["wasOpen"], true);

        let err_after_cancel = SimClient::pair_tls(
            addr,
            &cup_id,
            None,
            "cup-1",
            "Cup",
            ticket2["code"].as_str().unwrap(),
        )
        .await
        .expect_err("sau pair_cancel phải trả ErrPairDisabled");
        assert!(
            err_after_cancel.contains("ErrPairDisabled"),
            "{err_after_cancel}"
        );
    })
    .await;

    server.shutdown().await;
}

#[tokio::test]
async fn cup_rejects_tls12_client() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = test_state();
    let server = CupServer::start(test_cup_config(&dir), state.crypto.clone())
        .await
        .expect("start CupServer");
    let addr = server.handle().local_addr();

    // ClientHello TLS 1.2 thuần trên dây (không kèm extension supported_versions TLS 1.3)
    let mut body = Vec::with_capacity(45);
    body.extend_from_slice(&[0x03, 0x03]); // TLS 1.2
    body.extend_from_slice(&[0x11; 32]); // ClientRandom
    body.push(0x00); // SessionID len = 0
    body.extend_from_slice(&[0x00, 0x04, 0xc0, 0x2f, 0xc0, 0x2b]); // ECDHE-GCM-SHA256 suites
    body.extend_from_slice(&[0x01, 0x00]); // null compression
    body.extend_from_slice(&[0x00, 0x00]); // no extensions

    let hs_len = body.len() as u32;
    let rec_len = (hs_len + 4) as u16;
    let mut client_hello = Vec::with_capacity(5 + 4 + body.len());
    client_hello.push(0x16); // Handshake record
    client_hello.extend_from_slice(&[0x03, 0x01]);
    client_hello.extend_from_slice(&rec_len.to_be_bytes());
    client_hello.push(0x01); // ClientHello
    client_hello.extend_from_slice(&hs_len.to_be_bytes()[1..]);
    client_hello.extend_from_slice(&body);

    let mut tcp = TcpStream::connect(addr).await.expect("TCP connect");
    tcp.write_all(&client_hello).await.unwrap();
    tcp.flush().await.unwrap();

    let mut resp = [0u8; 64];
    let n = tokio::time::timeout(Duration::from_secs(2), tcp.read(&mut resp))
        .await
        .expect("phải nhận phản hồi từ chối TLS 1.2")
        .unwrap();
    assert!(n >= 7, "chờ TLS Fatal Alert từ server, nhận {n} byte");
    assert_eq!(resp[0], 0x15, "phải trả bản ghi TLS Alert (0x15)");
    assert_eq!(resp[5], 0x02, "mức Alert phải là Fatal (2)");
    assert!(
        matches!(resp[6], 40 | 70),
        "mã Alert từ chối TLS 1.2 phải là handshake_failure(40) hoặc protocol_version(70), nhận {}",
        resp[6]
    );

    server.shutdown().await;
}

#[tokio::test]
async fn cup_enforces_handshake_timeout_first_frame_timeout_and_connection_cap() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = test_state();
    let cfg = CupConfig {
        tls_handshake_timeout: Duration::from_millis(150),
        first_frame_timeout: Duration::from_millis(150),
        max_concurrent_connections: 2,
        ..test_cup_config(&dir)
    };
    let server = CupServer::start(cfg, state.crypto.clone())
        .await
        .expect("start CupServer");
    let handle = server.handle();
    let addr = handle.local_addr();
    let fp_server = handle.server_fingerprint();

    // 1. Raw TCP im lặng không bắt tay TLS -> bị đóng sau tls_handshake_timeout
    let mut silent_tcp = TcpStream::connect(addr).await.unwrap();
    let mut byte = [0u8; 1];
    let n = tokio::time::timeout(Duration::from_secs(2), silent_tcp.read(&mut byte))
        .await
        .expect("TCP im lặng phải bị ngắt")
        .unwrap_or(0);
    assert_eq!(n, 0);

    // 2. Xong TLS 1.3 nhưng im lặng không gửi khung đầu -> nhận ErrHandshakeRequired
    let cup_id = SelfSignedIdentity::generate("timeout-cup", IdentityRole::Client).unwrap();
    let cli_cfg = build_client_config(&cup_id, ServerCertPolicy::Pinned(fp_server)).unwrap();
    let connector = TlsConnector::from(cli_cfg.clone());
    let tcp2 = TcpStream::connect(addr).await.unwrap();
    let mut tls2 = connector
        .connect(body_link_server_name(), tcp2)
        .await
        .unwrap();
    let mut buf = BytesMut::with_capacity(1024);
    let env = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Some(e) = decode_envelope(&mut buf).unwrap() {
                break e;
            }
            if tls2.read_buf(&mut buf).await.unwrap() == 0 {
                panic!("chờ ErrHandshakeRequired trước EOF");
            }
        }
    })
    .await
    .unwrap();
    assert!(matches!(
        env.message,
        BodyLinkMessage::Error(e) if e.code == ErrorCode::ErrHandshakeRequired
    ));
    drop(tls2);

    // 3. Trần kết nối đồng thời = 2 -> kết nối thứ 3 bị đóng ngay khi kết nối
    let _hold1 = TcpStream::connect(addr).await.unwrap();
    let _hold2 = TcpStream::connect(addr).await.unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;

    let mut over_cap = TcpStream::connect(addr).await.unwrap();
    let over_res = tokio::time::timeout(Duration::from_millis(120), over_cap.read(&mut byte)).await;
    match over_res {
        Ok(Ok(0)) | Ok(Err(_)) => {} // đóng ngay theo mong đợi
        other => panic!("kết nối thứ 3 vượt trần phải đóng ngay, nhận {other:?}"),
    }

    // Sau khi 2 slot kia hết timeout và giải phóng, client mới kết nối lại bình thường
    drop(_hold1);
    drop(_hold2);
    tokio::time::sleep(Duration::from_millis(220)).await;
    let client_ok = SimClient::connect_tls_pinned(addr, &cup_id, fp_server)
        .await
        .expect("sau khi giải phóng slot phải kết nối lại được");
    drop(client_ok);

    server.shutdown().await;
}

#[tokio::test]
async fn cup_enforces_ttl_at_both_pair_start_and_pair_confirm() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = test_state();
    let cfg = CupConfig {
        pairing_ttl: Duration::from_millis(250),
        pair_confirm_timeout: Duration::from_secs(5),
        ..test_cup_config(&dir)
    };
    let server = CupServer::start(cfg, state.crypto.clone())
        .await
        .expect("start CupServer");
    let handle = server.handle();
    let addr = handle.local_addr();
    let cup_id = SelfSignedIdentity::generate("ttl-cup", IdentityRole::Client).unwrap();

    // Ca A: Hết TTL trước PAIR_START -> ErrPairLocked
    let ticket_a = handle.pair_start(None).unwrap();
    tokio::time::sleep(Duration::from_millis(320)).await;
    let err_a = SimClient::pair_tls(addr, &cup_id, None, "cup-ttl-a", "Cup", &ticket_a.code)
        .await
        .expect_err("hết TTL trước PAIR_START phải trả ErrPairLocked");
    assert!(err_a.contains("ErrPairLocked"), "{err_a}");

    // Ca B: PAIR_START còn hạn, nhận PAIR_CHALLENGE, chờ quá TTL mới gửi PAIR_CONFIRM -> bị huỷ
    let ticket_b = handle.pair_start(None).unwrap();
    let cfg_tls =
        build_client_config(&cup_id, ServerCertPolicy::TrustOnFirstUseForPairing).unwrap();
    let connector = TlsConnector::from(cfg_tls);
    let tcp = TcpStream::connect(addr).await.unwrap();
    let mut tls = connector
        .connect(body_link_server_name(), tcp)
        .await
        .unwrap();
    let fp_liva = extract_peer_fingerprint(tls.get_ref().1.peer_certificates()).unwrap();

    let (mut client_pair, pair_start) = ClientPairingSession::start(
        &ticket_b.code,
        cup_id.fingerprint(),
        fp_liva,
        "cup-ttl-b".to_string(),
        "Cup TTL B".to_string(),
    )
    .unwrap();
    let wire_start = encode_envelope(0, &BodyLinkMessage::PairStart(pair_start)).unwrap();
    tls.write_all(&wire_start).await.unwrap();
    tls.flush().await.unwrap();

    let mut read_buf = BytesMut::with_capacity(4096);
    let ch_env = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Some(e) = decode_envelope(&mut read_buf).unwrap() {
                break e;
            }
            if tls.read_buf(&mut read_buf).await.unwrap() == 0 {
                panic!("EOF khi chờ PAIR_CHALLENGE");
            }
        }
    })
    .await
    .unwrap();
    let challenge = match ch_env.message {
        BodyLinkMessage::PairChallenge(c) => c,
        other => panic!("chờ PAIR_CHALLENGE, nhận {other:?}"),
    };
    let confirm = client_pair.handle_challenge(&challenge).unwrap();

    // Ngủ vượt TTL 250 ms trước khi gửi PAIR_CONFIRM
    tokio::time::sleep(Duration::from_millis(320)).await;
    let wire_confirm = encode_envelope(1, &BodyLinkMessage::PairConfirm(confirm)).unwrap();
    let _ = tls.write_all(&wire_confirm).await;
    let _ = tls.flush().await;

    let mut got_locked_or_eof = false;
    let _ = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Some(e) = decode_envelope(&mut read_buf).unwrap() {
                if matches!(
                    e.message,
                    BodyLinkMessage::Error(err) if err.code == ErrorCode::ErrPairLocked
                ) {
                    got_locked_or_eof = true;
                }
                break;
            }
            match tls.read_buf(&mut read_buf).await {
                Ok(0) | Err(_) => {
                    got_locked_or_eof = true;
                    break;
                }
                Ok(_) => {}
            }
        }
    })
    .await;
    assert!(got_locked_or_eof);
    assert!(handle.status().paired_devices.is_empty());

    server.shutdown().await;
}

#[tokio::test]
async fn cup_trace_logs_never_leak_pairing_code_qr_uri_or_device_token() {
    let logs = Arc::new(Mutex::new(Vec::<u8>::new()));
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(SharedLogBuffer(Arc::clone(&logs)))
        .finish();
    let dispatch = tracing::Dispatch::new(subscriber);

    let dir = tempfile::tempdir().expect("tempdir");
    let state = test_state();
    let cfg = test_cup_config(&dir);

    let (code_dash, code_digits, qr_uri, device_token) =
        RunWithDispatch::new(dispatch, async move {
            let server = CupServer::start(cfg, state.crypto.clone())
                .await
                .expect("start CupServer");
            let handle = server.handle();
            let addr = handle.local_addr();
            let fp_server = handle.server_fingerprint();

            let res = with_scoped_handle(Some(handle.clone()), async move {
                let ticket = handle_command_as(
                    CommandPrincipal::TauriDashboard,
                    state.clone(),
                    "cup:pair_start",
                    json!({ "host": "127.0.0.1" }),
                    None,
                    None,
                )
                .await
                .unwrap();

                let code = ticket["code"].as_str().unwrap().to_string();
                let digits = code.replace('-', "");
                let qr = ticket["qrUri"].as_str().unwrap().to_string();

                let cup_id =
                    SelfSignedIdentity::generate("trace-cup", IdentityRole::Client).unwrap();
                let creds = SimClient::pair_tls(
                    addr,
                    &cup_id,
                    Some(fp_server),
                    "cup-trace-1",
                    "Trace Cup",
                    &code,
                )
                .await
                .unwrap();

                let mut client = SimClient::connect_tls_pinned(addr, &cup_id, fp_server)
                    .await
                    .unwrap();
                client
                    .handshake(&creds.device_id, &creds.device_token)
                    .await
                    .unwrap();
                handle_command_as(
                    CommandPrincipal::TauriDashboard,
                    state,
                    "cup:unpair",
                    json!({ "deviceId": "cup-trace-1" }),
                    None,
                    None,
                )
                .await
                .unwrap();

                (code, digits, qr, creds.device_token)
            })
            .await;

            server.shutdown().await;
            res
        })
        .await;

    let captured = String::from_utf8_lossy(&logs.lock().expect("log buffer")).to_string();
    assert!(!captured.is_empty(), "log TRACE phải có sự kiện vòng đời");
    assert!(
        !captured.contains(&code_dash),
        "lộ mã ghép đôi dạng XXX-XXX"
    );
    assert!(
        !captured.contains(&code_digits),
        "lộ mã ghép đôi dạng XXXXXX"
    );
    assert!(!captured.contains(&qr_uri), "lộ QR URI đầy đủ");
    assert!(!captured.contains("liva-pair://"), "lộ scheme liva-pair://");
    assert!(!captured.contains(&device_token), "lộ device_token");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cup_multithread_race_and_parallel_handle_isolation() {
    let dir1 = tempfile::tempdir().expect("tempdir 1");
    let dir2 = tempfile::tempdir().expect("tempdir 2");
    let state1 = test_state();
    let state2 = test_state();

    let srv1 = CupServer::start(test_cup_config(&dir1), state1.crypto.clone())
        .await
        .unwrap();
    let srv2 = CupServer::start(test_cup_config(&dir2), state2.crypto.clone())
        .await
        .unwrap();
    let h1 = srv1.handle();
    let h2 = srv2.handle();

    // Bổ sung 5: Hai handle cô lập chạy song song không giẫm lên nhau
    let (res1, res2) = tokio::join!(
        with_scoped_handle(Some(h1.clone()), {
            let st = state1.clone();
            async move {
                handle_command_as(
                    CommandPrincipal::TauriDashboard,
                    st,
                    "cup:pair_start",
                    json!({}),
                    None,
                    None,
                )
                .await
                .unwrap()
            }
        }),
        with_scoped_handle(Some(h2.clone()), {
            let st = state2.clone();
            async move {
                handle_command_as(
                    CommandPrincipal::TauriDashboard,
                    st,
                    "cup:status",
                    json!({}),
                    None,
                    None,
                )
                .await
                .unwrap()
            }
        }),
    );
    assert!(res1["code"].as_str().is_some());
    assert_eq!(
        res2["bindAddr"].as_str().unwrap(),
        h2.local_addr().to_string()
    );
    assert_eq!(res2["pairingOpen"], false);

    // Tranh chấp 8 luồng đồng thời vào 1 cửa sổ ghép đôi -> chỉ đúng 1 thắng, 7 thua
    h1.pair_cancel();
    let ticket = h1.pair_start(None).unwrap();
    let code = ticket.code.to_string();
    let addr1 = h1.local_addr();
    let fp1 = h1.server_fingerprint();
    let barrier = Arc::new(Barrier::new(8));

    let mut tasks = Vec::with_capacity(8);
    for idx in 0..8 {
        let bar = Arc::clone(&barrier);
        let c = code.clone();
        tasks.push(tokio::spawn(async move {
            let id =
                SelfSignedIdentity::generate(&format!("race-{idx}"), IdentityRole::Client).unwrap();
            bar.wait().await;
            SimClient::pair_tls(
                addr1,
                &id,
                Some(fp1),
                &format!("cup-race-{idx}"),
                "Race Cup",
                &c,
            )
            .await
        }));
    }

    let mut ok_count = 0usize;
    for t in tasks {
        if t.await.unwrap().is_ok() {
            ok_count += 1;
        }
    }
    assert_eq!(ok_count, 1, "đúng 1 luồng được thắng ghép đôi");
    assert_eq!(h1.status().paired_devices.len(), 1);

    srv1.shutdown().await;
    srv2.shutdown().await;
}

#[tokio::test]
async fn cup_enforces_single_active_connection_and_same_device_supersede() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = test_state();
    let server = CupServer::start(test_cup_config(&dir), state.crypto.clone())
        .await
        .unwrap();
    let handle = server.handle();
    let addr = handle.local_addr();
    let fp_server = handle.server_fingerprint();

    let cup1_id = SelfSignedIdentity::generate("cup-a", IdentityRole::Client).unwrap();
    let t1 = handle.pair_start(None).unwrap();
    let creds1 = SimClient::pair_tls(addr, &cup1_id, Some(fp_server), "cup-a", "Cup A", &t1.code)
        .await
        .unwrap();

    let cup2_id = SelfSignedIdentity::generate("cup-b", IdentityRole::Client).unwrap();
    let t2 = handle.pair_start(None).unwrap();
    let creds2 = SimClient::pair_tls(addr, &cup2_id, Some(fp_server), "cup-b", "Cup B", &t2.code)
        .await
        .unwrap();

    // cup-a kết nối
    let mut c1_old = SimClient::connect_tls_pinned(addr, &cup1_id, fp_server)
        .await
        .unwrap();
    c1_old
        .handshake(&creds1.device_id, &creds1.device_token)
        .await
        .unwrap();
    let _ = c1_old.recv_timeout(Duration::from_secs(2)).await.unwrap();

    // cup-b kết nối khi cup-a đang giữ phiên -> ErrDeviceBusy (QD-BODYLINK Q2)
    let mut c2 = SimClient::connect_tls_pinned(addr, &cup2_id, fp_server)
        .await
        .unwrap();
    let err_busy = c2
        .handshake(&creds2.device_id, &creds2.device_token)
        .await
        .expect_err("thiết bị khác phải nhận ErrDeviceBusy");
    assert!(err_busy.contains("ErrDeviceBusy"), "{err_busy}");

    // Cùng device_id cup-a kết nối lại -> thay thế phiên cũ (ErrSessionSuperseded)
    let mut c1_new = SimClient::connect_tls_pinned(addr, &cup1_id, fp_server)
        .await
        .unwrap();
    c1_new
        .handshake(&creds1.device_id, &creds1.device_token)
        .await
        .unwrap();
    let superseded = c1_old.recv_timeout(Duration::from_secs(2)).await.unwrap();
    assert!(matches!(
        superseded.message,
        BodyLinkMessage::Error(e) if e.code == ErrorCode::ErrSessionSuperseded
    ));

    server.shutdown().await;
}

#[tokio::test]
async fn cup_unpair_terminates_stalled_non_reading_session_and_frees_slot() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = test_state();
    let server = CupServer::start(test_cup_config(&dir), state.crypto.clone())
        .await
        .expect("start CupServer");
    let handle = server.handle();
    let addr = handle.local_addr();
    let fp_server = handle.server_fingerprint();

    // Ghép đôi 2 thiết bị: cup-stalled và cup-second.
    let stalled_id = SelfSignedIdentity::generate("cup-stalled", IdentityRole::Client).unwrap();
    let t1 = handle.pair_start(None).unwrap();
    let creds1 = SimClient::pair_tls(
        addr,
        &stalled_id,
        Some(fp_server),
        "cup-stalled",
        "Stalled Cup",
        &t1.code,
    )
    .await
    .unwrap();

    let second_id = SelfSignedIdentity::generate("cup-second", IdentityRole::Client).unwrap();
    let t2 = handle.pair_start(None).unwrap();
    let creds2 = SimClient::pair_tls(
        addr,
        &second_id,
        Some(fp_server),
        "cup-second",
        "Second Cup",
        &t2.code,
    )
    .await
    .unwrap();

    // cup-stalled bắt tay TLS + gửi HELLO nhưng tuyệt đối không đọc socket,
    // đồng thời dội PING liên tục để làm đầy bộ đệm ghi PONG phía server (B2).
    let client_cfg = build_client_config(&stalled_id, ServerCertPolicy::Pinned(fp_server)).unwrap();
    let tcp = TcpStream::connect(addr).await.unwrap();
    let tls = TlsConnector::from(client_cfg)
        .connect(body_link_server_name(), tcp)
        .await
        .unwrap();
    let (_stalled_reader, mut stalled_writer) = tokio::io::split(tls);
    let hello_raw = encode_envelope(
        1,
        &BodyLinkMessage::Hello(liva_body_link::Hello {
            protocol_major: liva_body_link::PROTOCOL_VERSION_MAJOR,
            protocol_minor: liva_body_link::PROTOCOL_VERSION_MINOR,
            device_id: creds1.device_id.clone(),
            device_name: "Stalled Cup".to_string(),
            auth_token: creds1.device_token.clone(),
            capabilities: Vec::new(),
        }),
    )
    .unwrap();
    stalled_writer.write_all(&hello_raw).await.unwrap();
    stalled_writer.flush().await.unwrap();

    // Đợi tới khi phiên xuất hiện trong active_session.
    let started = std::time::Instant::now();
    while !handle.status().connected {
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "cup-stalled phải vào active_session"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let ping_flood = tokio::spawn(async move {
        let mut batch = Vec::with_capacity(4096 * 48);
        for seq in 2..=4097u32 {
            let pkt = encode_envelope(
                seq,
                &BodyLinkMessage::Ping(HeartbeatPacket {
                    nonce: u64::from(seq),
                    timestamp_ms: 1000,
                }),
            )
            .unwrap();
            batch.extend_from_slice(&pkt);
        }
        // Dội liên tục không sleep để lấp đầy TCP send/recv buffer (trên macOS loopback ~1-2 MiB).
        for _ in 0..200 {
            match tokio::time::timeout(Duration::from_millis(50), stalled_writer.write_all(&batch))
                .await
            {
                Ok(Ok(())) => {
                    let _ = stalled_writer.flush().await;
                    tokio::task::yield_now().await;
                }
                Ok(Err(_)) | Err(_) => break,
            }
        }
        // Giữ nửa đọc & ghi sống để mô phỏng client kẹt hoàn toàn không đọc socket.
        std::future::pending::<()>().await;
    });

    // Đợi tới khi phía server thực sự đầy bộ đệm và bị kẹt trong write_message(Pong).
    tokio::time::sleep(Duration::from_millis(400)).await;

    let outcome = handle
        .unpair(Some(&creds1.device_id))
        .expect("unpair phải thành công");
    assert!(outcome.disconnected_active);

    // Sau unpair, trong thời hạn ngắn active_session phải trống và cup-second kết nối được.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while handle.status().connected && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        !handle.status().connected,
        "sau unpair, phiên bị kẹt không được giữ connected=true mãi"
    );

    let mut c2 = SimClient::connect_tls_pinned(addr, &second_id, fp_server)
        .await
        .unwrap();
    c2.handshake(&creds2.device_id, &creds2.device_token)
        .await
        .expect("cup-second phải kết nối được thay vì ErrDeviceBusy");

    ping_flood.abort();
    server.shutdown().await;
}

#[tokio::test]
async fn cup_idle_session_times_out_and_clears_active_slot() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = test_state();
    let mut cfg = test_cup_config(&dir);
    cfg.heartbeat_interval_ms = 80; // effective_idle_timeout() = 240 ms (N3)
    assert_eq!(cfg.effective_idle_timeout(), Duration::from_millis(240));

    let server = CupServer::start(cfg, state.crypto.clone()).await.unwrap();
    let handle = server.handle();
    let addr = handle.local_addr();
    let fp_server = handle.server_fingerprint();

    let cup_id = SelfSignedIdentity::generate("cup-idle", IdentityRole::Client).unwrap();
    let ticket = handle.pair_start(None).unwrap();
    let creds = SimClient::pair_tls(
        addr,
        &cup_id,
        Some(fp_server),
        "cup-idle",
        "Idle Cup",
        &ticket.code,
    )
    .await
    .unwrap();

    let mut client = SimClient::connect_tls_pinned(addr, &cup_id, fp_server)
        .await
        .unwrap();
    client
        .handshake(&creds.device_id, &creds.device_token)
        .await
        .unwrap();
    let _initial_state = client.recv_timeout(Duration::from_secs(2)).await.unwrap();
    assert!(handle.status().connected);

    // Client im lặng vượt quá 3 × heartbeat_interval_ms (240 ms) -> server phải đóng bằng ErrHeartbeatTimeout.
    let err_env = client
        .recv_timeout(Duration::from_secs(2))
        .await
        .expect("phải nhận ErrHeartbeatTimeout khi phiên rảnh quá hạn");
    assert!(matches!(
        err_env.message,
        BodyLinkMessage::Error(e) if e.code == ErrorCode::ErrHeartbeatTimeout && e.fatal
    ));

    let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
    while handle.status().connected && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        !handle.status().connected,
        "sau idle timeout active_session phải trống"
    );

    server.shutdown().await;
}

#[tokio::test]
async fn cup_unpair_disconnects_active_session_even_when_store_save_fails() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = test_state();
    let cfg = test_cup_config(&dir);
    let trust_path = cfg.trust_store_path.clone();

    let server = CupServer::start(cfg, state.crypto.clone()).await.unwrap();
    let handle = server.handle();
    let addr = handle.local_addr();
    let fp_server = handle.server_fingerprint();

    let cup_id = SelfSignedIdentity::generate("cup-n4", IdentityRole::Client).unwrap();
    let ticket = handle.pair_start(None).unwrap();
    let creds = SimClient::pair_tls(
        addr,
        &cup_id,
        Some(fp_server),
        "cup-n4",
        "N4 Cup",
        &ticket.code,
    )
    .await
    .unwrap();

    let mut client = SimClient::connect_tls_pinned(addr, &cup_id, fp_server)
        .await
        .unwrap();
    client
        .handshake(&creds.device_id, &creds.device_token)
        .await
        .unwrap();
    let _ = client.recv_timeout(Duration::from_secs(2)).await.unwrap();
    assert!(handle.status().connected);

    // Gây lỗi store.save() xác định trên mọi OS: thay thế file cup_trust.enc bằng thư mục.
    std::fs::remove_file(&trust_path).unwrap();
    std::fs::create_dir_all(&trust_path).unwrap();

    let err = handle
        .unpair(Some(&creds.device_id))
        .expect_err("store.save thất bại phải trả Err");
    assert!(!err.is_empty());

    // N4: phiên đang chạy VẪN phải bị ngắt ngay bất chấp save() lỗi.
    let err_env = client.recv_timeout(Duration::from_secs(2)).await.unwrap();
    assert!(matches!(
        err_env.message,
        BodyLinkMessage::Error(e) if e.code == ErrorCode::ErrUnauthorized && e.fatal
    ));

    let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
    while handle.status().connected && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!handle.status().connected);

    let mut client_re = SimClient::connect_tls_pinned(addr, &cup_id, fp_server)
        .await
        .unwrap();
    let err_re = client_re
        .handshake(&creds.device_id, &creds.device_token)
        .await
        .expect_err("thiết bị đã xoá trong RAM không được phép nối lại");
    assert!(err_re.contains("ErrUnauthorized"), "{err_re}");

    server.shutdown().await;
}

#[tokio::test]
async fn cup_unpair_dirty_flag_persists_on_retry_after_save_failure() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = test_state();
    let cfg = test_cup_config(&dir);
    let trust_path = cfg.trust_store_path.clone();

    let server = CupServer::start(cfg, state.crypto.clone()).await.unwrap();
    let handle = server.handle();
    let addr = handle.local_addr();
    let fp_server = handle.server_fingerprint();

    let cup_id = SelfSignedIdentity::generate("cup-n4-dirty", IdentityRole::Client).unwrap();
    let ticket = handle.pair_start(None).unwrap();
    let creds = SimClient::pair_tls(
        addr,
        &cup_id,
        Some(fp_server),
        "cup-n4-dirty",
        "N4 Dirty Cup",
        &ticket.code,
    )
    .await
    .unwrap();

    // Lưu lại bản cup_trust.enc trước khi unpair (vẫn còn thiết bị cup-n4-dirty trên đĩa).
    let stale_disk_bytes = std::fs::read(&trust_path).unwrap();

    // Lần 1: ép store.save() thất bại bằng cách thay cup_trust.enc bằng thư mục.
    std::fs::remove_file(&trust_path).unwrap();
    std::fs::create_dir_all(&trust_path).unwrap();
    let err = handle
        .unpair(Some(&creds.device_id))
        .expect_err("lần unpair đầu khi store.save lỗi phải trả Err");
    assert!(!err.is_empty());
    assert!(handle.status().paired_devices.is_empty());

    // Khôi phục bản đĩa cũ (vẫn còn cup-n4-dirty) rồi gọi unpair lại:
    // nhờ cờ dirty, lần thử lại vẫn ghi đè cup_trust.enc để xoá thiết bị trên đĩa.
    std::fs::remove_dir_all(&trust_path).unwrap();
    std::fs::write(&trust_path, &stale_disk_bytes).unwrap();
    let retry = handle
        .unpair(Some(&creds.device_id))
        .expect("lần thử lại unpair sau khi đĩa hết lỗi phải thành công");
    assert!(retry.removed_device_ids.is_empty());

    server.shutdown().await;

    let mut cfg_reload = test_cup_config(&dir);
    cfg_reload.trust_store_path = trust_path;
    let reloaded_server = CupServer::start(cfg_reload, state.crypto.clone())
        .await
        .unwrap();
    assert!(
        reloaded_server.handle().status().paired_devices.is_empty(),
        "N4 dirty flag: sau khi khởi động lại từ đĩa không được còn thiết bị đã unpair"
    );
    reloaded_server.shutdown().await;
}

#[tokio::test]
async fn cup_unpair_requires_explicit_device_id_or_all_true() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = test_state();
    let server = CupServer::start(test_cup_config(&dir), state.crypto.clone())
        .await
        .unwrap();
    let handle = server.handle();
    let addr = handle.local_addr();
    let fp_server = handle.server_fingerprint();

    let id1 = SelfSignedIdentity::generate("cup-n7-1", IdentityRole::Client).unwrap();
    let t1 = handle.pair_start(None).unwrap();
    let _c1 = SimClient::pair_tls(addr, &id1, Some(fp_server), "cup-n7-1", "N7 One", &t1.code)
        .await
        .unwrap();

    let id2 = SelfSignedIdentity::generate("cup-n7-2", IdentityRole::Client).unwrap();
    let t2 = handle.pair_start(None).unwrap();
    let creds2 = SimClient::pair_tls(addr, &id2, Some(fp_server), "cup-n7-2", "N7 Two", &t2.code)
        .await
        .unwrap();

    let mut active_c2 = SimClient::connect_tls_pinned(addr, &id2, fp_server)
        .await
        .unwrap();
    active_c2
        .handshake(&creds2.device_id, &creds2.device_token)
        .await
        .unwrap();
    let _ = active_c2
        .recv_timeout(Duration::from_secs(2))
        .await
        .unwrap();

    with_scoped_handle(Some(handle.clone()), async {
        // Thiếu deviceId, sai chính tả khoá, deviceId rỗng, all: false, hoặc cả 2 cùng lúc -> từ chối, giữ nguyên 2 thiết bị.
        for bad_payload in [
            json!({}),
            json!({ "device_Id": "cup-n7-1" }),
            json!({ "deviceId": "   " }),
            json!({ "all": false }),
            json!({ "all": "yes" }),
            json!({ "deviceId": "cup-n7-1", "all": true }),
        ] {
            let err = handle_command_as(
                CommandPrincipal::TauriDashboard,
                state.clone(),
                "cup:unpair",
                bad_payload.clone(),
                None,
                None,
            )
            .await
            .expect_err(&format!("payload {bad_payload} phải bị từ chối"));
            assert!(!err.is_empty());
        }
        assert_eq!(handle.status().paired_devices.len(), 2);
        assert!(handle.status().connected);

        // Chỉ all: true mới gỡ toàn bộ thiết bị và ngắt phiên đang chạy.
        let ok = handle_command_as(
            CommandPrincipal::TauriDashboard,
            state.clone(),
            "cup:unpair",
            json!({ "all": true }),
            None,
            None,
        )
        .await
        .expect("cup:unpair all:true phải thành công");
        assert_eq!(ok["unpaired"], true);
        assert_eq!(ok["disconnectedActive"], true);
        assert_eq!(handle.status().paired_devices.len(), 0);
    })
    .await;

    let err_env = active_c2
        .recv_timeout(Duration::from_secs(2))
        .await
        .unwrap();
    assert!(matches!(
        err_env.message,
        BodyLinkMessage::Error(e) if e.code == ErrorCode::ErrUnauthorized
    ));

    server.shutdown().await;
}

#[tokio::test]
async fn cup_pair_start_rejects_unspecified_bind_host_without_opening_window() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = test_state();
    let mut cfg = test_cup_config(&dir);
    cfg.bind_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0);

    let server = CupServer::start(cfg, state.crypto.clone()).await.unwrap();
    let handle = server.handle();

    // Không có host_override / LIVA_CUP_ADVERTISE_HOST khi bind 0.0.0.0 -> từ chối và KHÔNG mở cửa sổ.
    let err = handle
        .pair_start(None)
        .expect_err("pair_start trên 0.0.0.0 không có host phải từ chối");
    assert!(err.contains("0.0.0.0"), "{err}");
    assert!(!handle.status().pairing_open);

    // Host chứa ký tự URI hay cổng phải bị từ chối trước khi mở cửa sổ.
    assert!(handle.pair_start(Some("192.168.1.1&fp=abc")).is_err());
    assert!(!handle.status().pairing_open);

    // Khi có host cụ thể hợp lệ thì mở được và QR chứa đúng host đó.
    let ok = handle.pair_start(Some("192.168.1.50")).unwrap();
    assert!(ok.qr_uri.contains("host=192.168.1.50&"));
    assert!(handle.status().pairing_open);

    server.shutdown().await;
}

#[tokio::test]
async fn cup_rejects_tls13_client_without_body_link_alpn() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = test_state();
    let server = CupServer::start(test_cup_config(&dir), state.crypto.clone())
        .await
        .unwrap();
    let handle = server.handle();
    let addr = handle.local_addr();
    let fp_server = handle.server_fingerprint();

    let cup_id = SelfSignedIdentity::generate("cup-no-alpn", IdentityRole::Client).unwrap();
    let ticket = handle.pair_start(None).unwrap();

    // Dựng client TLS 1.3 hợp lệ (có chứng chỉ + pin đúng fp_server) nhưng xoá ALPN.
    let mut no_alpn_cfg =
        (*build_client_config(&cup_id, ServerCertPolicy::Pinned(fp_server)).unwrap()).clone();
    no_alpn_cfg.alpn_protocols.clear();

    let tcp = TcpStream::connect(addr).await.unwrap();
    let mut tls = TlsConnector::from(Arc::new(no_alpn_cfg))
        .connect(body_link_server_name(), tcp)
        .await
        .expect("bắt tay TLS vẫn hoàn tất để server kiểm ALPN");

    let pair_start_raw = encode_envelope(
        1,
        &BodyLinkMessage::PairStart(liva_body_link::PairStart {
            protocol_major: liva_body_link::PROTOCOL_VERSION_MAJOR,
            device_id: "cup-no-alpn".to_string(),
            device_name: "No ALPN".to_string(),
            spake_msg_a: "00".repeat(33),
        }),
    )
    .unwrap();
    let _ = tls.write_all(&pair_start_raw).await;
    let _ = tls.flush().await;

    let mut buf = [0u8; 64];
    let read_res = tokio::time::timeout(Duration::from_secs(2), tls.read(&mut buf))
        .await
        .expect("server phải đóng kết nối thiếu ALPN ngay");
    match read_res {
        Ok(0) | Err(_) => {}
        Ok(n) => panic!("client thiếu ALPN không được nhận dữ liệu ({n} byte)"),
    }
    // Cửa sổ ghép đôi không bị tiêu hao lượt thử bởi kết nối sai ALPN.
    assert!(
        handle.status().pairing_open,
        "cửa sổ ghép đôi vẫn phải còn mở ({} thiết bị)",
        ticket.expires_in_secs
    );

    server.shutdown().await;
}

#[tokio::test]
async fn cup_startup_failure_reports_enabled_not_running_with_error() {
    let state = test_state();
    // Chiếm trước một cổng loopback để buộc CupServer::start thất bại khi bind.
    let occupied = tokio::net::TcpListener::bind(loopback_ephemeral())
        .await
        .unwrap();
    let busy_addr = occupied.local_addr().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = test_cup_config(&dir);
    cfg.bind_addr = busy_addr;

    let err = CupServer::start(cfg, state.crypto.clone())
        .await
        .err()
        .expect("bind vào cổng đang bận phải thất bại");

    with_scoped_startup_failure(busy_addr, err.clone(), async {
        let val = handle_command_as(
            CommandPrincipal::TauriDashboard,
            state.clone(),
            "cup:status",
            json!({}),
            None,
            None,
        )
        .await
        .unwrap();
        let st: CupStatus = serde_json::from_value(val).unwrap();
        assert!(
            st.enabled,
            "N14: enabled phải là true khi bật nhưng lỗi khởi động"
        );
        assert!(!st.running, "N14: running phải là false khi khởi động lỗi");
        assert_eq!(
            st.bind_addr.as_deref(),
            Some(busy_addr.to_string()).as_deref()
        );
        assert_eq!(st.startup_error.as_deref(), Some(err.as_str()));

        let pair_err = handle_command_as(
            CommandPrincipal::TauriDashboard,
            state.clone(),
            "cup:pair_start",
            json!({}),
            None,
            None,
        )
        .await
        .expect_err("cup:pair_start khi khởi động lỗi phải trả thông báo lỗi khởi động");
        assert!(pair_err.contains("thất bại"), "{pair_err}");
    })
    .await;

    // Kiểm tra thêm đường serve_global_with_config ghi và dọn GLOBAL_CUP khi task bị huỷ (cô lập tempdir).
    let mut cfg_global = test_cup_config(&dir);
    cfg_global.bind_addr = busy_addr;
    let task = tokio::spawn(serve_global_with_config(cfg_global, state.crypto.clone()));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while tokio::time::Instant::now() < deadline {
        if liva_native_core::cup::active_status()
            .startup_error
            .is_some()
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    let st_global = liva_native_core::cup::active_status();
    assert!(st_global.enabled && !st_global.running);
    assert!(st_global.startup_error.is_some());
    task.abort();
    let _ = task.await;
    assert_eq!(
        liva_native_core::cup::active_status(),
        CupStatus::disabled()
    );
}

#[tokio::test]
async fn cup_n1_per_ip_cap_and_rate_limited_warning_logs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = test_state();
    let log_buf = Arc::new(Mutex::new(Vec::<u8>::new()));
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .with_writer(SharedLogBuffer(Arc::clone(&log_buf)))
        .with_ansi(false)
        .finish();
    let dispatch = tracing::Dispatch::new(subscriber);

    let cfg = CupConfig {
        max_concurrent_connections: 8,
        max_connections_per_ip: 2,
        warn_log_interval: Duration::from_millis(500),
        tls_handshake_timeout: Duration::from_millis(250),
        ..test_cup_config(&dir)
    };
    let handle = RunWithDispatch::new(dispatch, async move {
        let server = CupServer::start(cfg, state.crypto.clone())
            .await
            .expect("start CupServer");
        let handle = server.handle();
        let addr = handle.local_addr();
        let fp_server = handle.server_fingerprint();

        let hold1 = TcpStream::connect(addr).await.unwrap();
        let hold2 = TcpStream::connect(addr).await.unwrap();
        tokio::time::sleep(Duration::from_millis(25)).await;

        for _ in 0..8 {
            let mut rejected = TcpStream::connect(addr).await.unwrap();
            let mut byte = [0u8; 1];
            let res =
                tokio::time::timeout(Duration::from_millis(150), rejected.read(&mut byte)).await;
            match res {
                Ok(Ok(0)) | Ok(Err(_)) => {}
                other => panic!("vượt trần kết nối theo IP phải đóng ngay, nhận {other:?}"),
            }
        }

        drop(hold1);
        drop(hold2);
        tokio::time::sleep(Duration::from_millis(300)).await;

        let id = SelfSignedIdentity::generate("cup-n1-ok", IdentityRole::Client).unwrap();
        let _ok = SimClient::connect_tls_pinned(addr, &id, fp_server)
            .await
            .expect("sau khi giải phóng IP slot phải kết nối lại được");

        server.shutdown().await;
        handle
    })
    .await;

    let (emitted, suppressed) = handle.warn_rate_stats();
    assert!(
        (1..=2).contains(&emitted),
        "N1: bộ giới hạn tần suất cảnh báo chỉ được phát 1..=2 lần trong cửa sổ 500ms, đo được emitted={emitted}, suppressed={suppressed}"
    );
    assert!(
        suppressed >= 6,
        "N1: các cảnh báo dư phải bị dìm, đo được suppressed={suppressed}"
    );

    let logs = String::from_utf8_lossy(&log_buf.lock().unwrap()).to_string();
    let ip_warns = logs.matches("vượt trần kết nối theo IP").count();
    assert!(
        ip_warns <= 2,
        "N1: log cảnh báo phải giới hạn tần suất (<= 2, đo được {ip_warns})\n{logs}"
    );
}

#[tokio::test]
async fn cup_n6_pair_cancel_aborts_in_flight_spake2_handshake() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = test_state();
    let server = CupServer::start(test_cup_config(&dir), state.crypto.clone())
        .await
        .unwrap();
    let handle = server.handle();
    let addr = handle.local_addr();
    let fp_server = handle.server_fingerprint();

    let cup_id = SelfSignedIdentity::generate("cup-cancel-flight", IdentityRole::Client).unwrap();
    let ticket = handle.pair_start(None).unwrap();

    let mut client = SimClient::connect_tls_pinned(addr, &cup_id, fp_server)
        .await
        .unwrap();
    let (mut session, start) = ClientPairingSession::start(
        &ticket.code,
        cup_id.fingerprint(),
        fp_server,
        "cup-cancel-flight".to_string(),
        "Cancel In-Flight Cup".to_string(),
    )
    .unwrap();
    client
        .send(&BodyLinkMessage::PairStart(start))
        .await
        .unwrap();

    let ch_env = client.recv_timeout(Duration::from_secs(2)).await.unwrap();
    let challenge = match ch_env.message {
        BodyLinkMessage::PairChallenge(ch) => ch,
        other => panic!("chờ PAIR_CHALLENGE, nhận {other:?}"),
    };

    assert!(
        handle.pair_cancel(),
        "N6: pair_cancel khi lượt ghép đôi đang chạy phải trả true"
    );

    let confirm = session.handle_challenge(&challenge).unwrap();
    let _ = client.send(&BodyLinkMessage::PairConfirm(confirm)).await;

    let err_env = client.recv_timeout(Duration::from_secs(2)).await.unwrap();
    assert!(
        matches!(
            err_env.message,
            BodyLinkMessage::Error(ref e) if e.code == ErrorCode::ErrPairDisabled && e.fatal
        ),
        "N6: sau pair_cancel phải nhận ErrPairDisabled, nhận {:?}",
        err_env.message
    );
    assert!(
        handle.status().paired_devices.is_empty(),
        "N6: lượt ghép đã bị huỷ không được ghi vào paired_devices"
    );

    server.shutdown().await;
}

#[tokio::test]
async fn cup_n6_repair_same_device_kicks_active_session_and_revokes_old_credentials() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = test_state();
    let server = CupServer::start(test_cup_config(&dir), state.crypto.clone())
        .await
        .unwrap();
    let handle = server.handle();
    let addr = handle.local_addr();
    let fp_server = handle.server_fingerprint();

    let old_id = SelfSignedIdentity::generate("cup-repair-old", IdentityRole::Client).unwrap();
    let t1 = handle.pair_start(None).unwrap();
    let old_creds = SimClient::pair_tls(
        addr,
        &old_id,
        Some(fp_server),
        "cup-repair",
        "Repair Cup",
        &t1.code,
    )
    .await
    .unwrap();

    let mut active_old = SimClient::connect_tls_pinned(addr, &old_id, fp_server)
        .await
        .unwrap();
    active_old
        .handshake(&old_creds.device_id, &old_creds.device_token)
        .await
        .unwrap();
    let _ = active_old
        .recv_timeout(Duration::from_secs(2))
        .await
        .unwrap();
    assert!(handle.status().connected);

    // Ghép lại cùng device_id với chứng chỉ mới -> phải đá phiên đang mở bằng ErrSessionSuperseded.
    let new_id = SelfSignedIdentity::generate("cup-repair-new", IdentityRole::Client).unwrap();
    let t2 = handle.pair_start(None).unwrap();
    let new_creds = SimClient::pair_tls(
        addr,
        &new_id,
        Some(fp_server),
        "cup-repair",
        "Repair Cup v2",
        &t2.code,
    )
    .await
    .unwrap();

    let kicked_env = active_old
        .recv_timeout(Duration::from_secs(2))
        .await
        .unwrap();
    assert!(
        matches!(
            kicked_env.message,
            BodyLinkMessage::Error(ref e) if e.code == ErrorCode::ErrSessionSuperseded && e.fatal
        ),
        "N6: phiên cũ của cùng device_id phải bị đá khi ghép đôi lại, nhận {:?}",
        kicked_env.message
    );

    let mut stale_client = SimClient::connect_tls_pinned(addr, &old_id, fp_server)
        .await
        .unwrap();
    let old_err = stale_client
        .handshake(&old_creds.device_id, &old_creds.device_token)
        .await
        .expect_err("thông tin xác thực cũ phải bị từ chối sau khi ghép lại");
    assert!(old_err.contains("ErrUnauthorized"), "{old_err}");

    let mut fresh_client = SimClient::connect_tls_pinned(addr, &new_id, fp_server)
        .await
        .unwrap();
    fresh_client
        .handshake(&new_creds.device_id, &new_creds.device_token)
        .await
        .expect("thông tin ghép đôi mới phải kết nối thành công");

    server.shutdown().await;
}

#[tokio::test]
async fn cup_n6_n11_pair_save_failure_restores_previous_entry_and_hides_paths() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = test_state();
    let cfg = test_cup_config(&dir);
    let trust_path = cfg.trust_store_path.clone();
    let temp_dir_str = dir.path().to_string_lossy().to_string();

    let server = CupServer::start(cfg, state.crypto.clone()).await.unwrap();
    let handle = server.handle();
    let addr = handle.local_addr();
    let fp_server = handle.server_fingerprint();

    // 1. Ghép thành công cup-keep với old_id và giữ một phiên đang mở.
    let old_id = SelfSignedIdentity::generate("cup-keep-old", IdentityRole::Client).unwrap();
    let t1 = handle.pair_start(None).unwrap();
    let old_creds = SimClient::pair_tls(
        addr,
        &old_id,
        Some(fp_server),
        "cup-keep",
        "Keep Cup",
        &t1.code,
    )
    .await
    .unwrap();
    let mut old_session = SimClient::connect_tls_pinned(addr, &old_id, fp_server)
        .await
        .unwrap();
    old_session
        .handshake(&old_creds.device_id, &old_creds.device_token)
        .await
        .unwrap();
    let _ = old_session
        .recv_timeout(Duration::from_secs(2))
        .await
        .unwrap();

    // 2. Phá đường lưu cup_trust.enc để ép store.save() thất bại.
    std::fs::remove_file(&trust_path).unwrap();
    std::fs::create_dir_all(&trust_path).unwrap();

    // Ghép lại cup-keep thất bại -> lỗi N11 không lộ đường dẫn + giữ nguyên mục old_id & phiên cũ.
    let new_id = SelfSignedIdentity::generate("cup-keep-new", IdentityRole::Client).unwrap();
    let t2 = handle.pair_start(None).unwrap();
    let err_repair = SimClient::pair_tls(
        addr,
        &new_id,
        Some(fp_server),
        "cup-keep",
        "Keep Cup Failed",
        &t2.code,
    )
    .await
    .expect_err("store.save() lỗi phải trả ErrInternal");
    assert!(err_repair.contains("ErrInternal"), "{err_repair}");
    let wire_msg_repair = err_repair
        .split_once(": ")
        .map(|(_, m)| m)
        .unwrap_or(&err_repair);
    assert!(
        !wire_msg_repair.contains("cup_trust.enc")
            && !wire_msg_repair.contains(&temp_dir_str)
            && !wire_msg_repair.contains('/')
            && !wire_msg_repair.contains('\\'),
        "N11: thông báo lỗi gửi client không được chứa đường dẫn tệp: {wire_msg_repair}"
    );

    let paired = handle.status().paired_devices;
    assert_eq!(paired.len(), 1);
    assert_eq!(paired[0].device_id, "cup-keep");
    assert_eq!(
        paired[0].client_cert_fingerprint,
        old_id.fingerprint_hex(),
        "N6: lưu thất bại khi ghép lại phải khôi phục đúng mục cũ của cup-keep"
    );
    assert!(
        handle.status().connected,
        "N6: phiên hợp lệ cũ vẫn phải được giữ khi lưu ghép lại thất bại"
    );

    // Kiểm chứng chứng chỉ + token cũ vẫn đăng nhập lại được bình thường.
    old_session
        .send(&BodyLinkMessage::Ping(HeartbeatPacket {
            nonce: 11,
            timestamp_ms: 11,
        }))
        .await
        .unwrap();
    let pong = old_session
        .recv_timeout(Duration::from_secs(2))
        .await
        .unwrap();
    assert!(matches!(pong.message, BodyLinkMessage::Pong(_)));

    // 3. Với thiết bị mới hoàn toàn bị lỗi lưu -> không tồn tại trong paired_devices.
    let brand_new_id = SelfSignedIdentity::generate("cup-brand-new", IdentityRole::Client).unwrap();
    let t3 = handle.pair_start(None).unwrap();
    let err_new = SimClient::pair_tls(
        addr,
        &brand_new_id,
        Some(fp_server),
        "cup-brand-new",
        "New Cup",
        &t3.code,
    )
    .await
    .expect_err("lưu thất bại cho thiết bị mới phải trả ErrInternal");
    assert!(err_new.contains("ErrInternal"), "{err_new}");
    let wire_msg_new = err_new.split_once(": ").map(|(_, m)| m).unwrap_or(&err_new);
    assert!(
        !wire_msg_new.contains("cup_trust.enc")
            && !wire_msg_new.contains(&temp_dir_str)
            && !wire_msg_new.contains('/')
            && !wire_msg_new.contains('\\'),
        "N11: thông báo lỗi gửi client không được chứa đường dẫn tệp: {wire_msg_new}"
    );
    assert_eq!(handle.status().paired_devices.len(), 1);

    server.shutdown().await;
}

#[tokio::test]
async fn cup_n5_rejects_oversized_device_id_and_rate_limits_per_device_reconnect() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = test_state();
    let cfg = CupConfig {
        max_concurrent_connections: 16,
        max_connections_per_ip: 16,
        max_reconnects_per_device_window: 2,
        device_reconnect_window: Duration::from_millis(250),
        ..test_cup_config(&dir)
    };
    let server = CupServer::start(cfg, state.crypto.clone()).await.unwrap();
    let handle = server.handle();
    let addr = handle.local_addr();
    let fp_server = handle.server_fingerprint();

    // 1. device_id vượt 64 byte bị từ chối ở cả PAIR_START lẫn HELLO (trực tiếp trên dây); đúng 64 byte hợp lệ.
    let ok_64 = "a".repeat(liva_body_link::MAX_DEVICE_ID_LEN);
    let too_long_65 = "b".repeat(liva_body_link::MAX_DEVICE_ID_LEN + 1);
    let raw_id = SelfSignedIdentity::generate("cup-id-len", IdentityRole::Client).unwrap();
    let cli_cfg = build_client_config(&raw_id, ServerCertPolicy::Pinned(fp_server)).unwrap();
    let connector = TlsConnector::from(cli_cfg);
    let tcp_65 = TcpStream::connect(addr).await.unwrap();
    let mut tls_65 = connector
        .connect(body_link_server_name(), tcp_65)
        .await
        .unwrap();
    let rogue_hello = RawFrame {
        version: PROTOCOL_VERSION_MAJOR,
        frame_type: FrameType::Hello,
        flags: 0,
        seq_id: 1,
        payload: Bytes::from(
            serde_json::to_vec(&json!({
                "protocol_major": PROTOCOL_VERSION_MAJOR,
                "protocol_minor": 0,
                "device_id": too_long_65,
                "device_name": "Rogue Cup",
                "auth_token": "aa".repeat(32),
            }))
            .unwrap(),
        ),
    }
    .encode()
    .unwrap();
    tls_65.write_all(&rogue_hello).await.unwrap();
    tls_65.flush().await.unwrap();
    let mut buf_65 = BytesMut::with_capacity(512);
    let err_env_65 = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Some(e) = decode_envelope(&mut buf_65).unwrap() {
                break e;
            }
            if tls_65.read_buf(&mut buf_65).await.unwrap() == 0 {
                panic!("chờ ErrInvalidFrame trước EOF");
            }
        }
    })
    .await
    .unwrap();
    assert!(matches!(
        err_env_65.message,
        BodyLinkMessage::Error(e) if e.code == ErrorCode::ErrInvalidFrame
    ));
    drop(tls_65);

    let t_len = handle.pair_start(None).unwrap();
    let creds_64 = SimClient::pair_tls(
        addr,
        &raw_id,
        Some(fp_server),
        &ok_64,
        "MaxLen Cup",
        &t_len.code,
    )
    .await
    .expect("device_id đúng 64 byte phải ghép đôi thành công");

    // 2. Ghép thêm cup-other để kiểm chứng cô lập theo device_id và miễn nhiễm với brute token sai.
    let id_b = SelfSignedIdentity::generate("cup-other", IdentityRole::Client).unwrap();
    let t_b = handle.pair_start(None).unwrap();
    let creds_b = SimClient::pair_tls(
        addr,
        &id_b,
        Some(fp_server),
        "cup-other",
        "Other Cup",
        &t_b.code,
    )
    .await
    .unwrap();

    let mut c1 = SimClient::connect_tls_pinned(addr, &raw_id, fp_server)
        .await
        .unwrap();
    c1.handshake(&creds_64.device_id, &creds_64.device_token)
        .await
        .unwrap();

    let mut c2 = SimClient::connect_tls_pinned(addr, &raw_id, fp_server)
        .await
        .unwrap();
    c2.handshake(&creds_64.device_id, &creds_64.device_token)
        .await
        .unwrap();
    let _ = c2.recv_timeout(Duration::from_secs(2)).await.unwrap();

    // Nối lại lần thứ 3 trong cửa sổ 250 ms -> bị chặn ErrBackpressure, nhưng phiên c2 vẫn sống!
    let mut c3 = SimClient::connect_tls_pinned(addr, &raw_id, fp_server)
        .await
        .unwrap();
    let rate_err = c3
        .handshake(&creds_64.device_id, &creds_64.device_token)
        .await
        .expect_err("kết nối lại quá tần suất phải trả ErrBackpressure");
    assert!(rate_err.contains("ErrBackpressure"), "{rate_err}");

    c2.send(&BodyLinkMessage::Ping(HeartbeatPacket {
        nonce: 99,
        timestamp_ms: 99,
    }))
    .await
    .unwrap();
    let pong = c2.recv_timeout(Duration::from_secs(2)).await.unwrap();
    assert!(matches!(pong.message, BodyLinkMessage::Pong(hb) if hb.nonce == 99));

    // Sai auth_token tới cup-other không được đốt hạn mức nối lại của cup-other.
    for _ in 0..4 {
        let mut spoof = SimClient::connect_tls_pinned(addr, &id_b, fp_server)
            .await
            .unwrap();
        let err_unauth = spoof
            .handshake(&creds_b.device_id, &"ff".repeat(32))
            .await
            .expect_err("token sai phải bị từ chối");
        assert!(err_unauth.contains("ErrUnauthorized"), "{err_unauth}");
    }

    drop(c1);
    drop(c2);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
    while handle.status().connected && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(15)).await;
    }

    let mut cb = SimClient::connect_tls_pinned(addr, &id_b, fp_server)
        .await
        .unwrap();
    cb.handshake(&creds_b.device_id, &creds_b.device_token)
        .await
        .expect("cup-other không bị ảnh hưởng bởi giới hạn của thiết bị kia hay lỗi xác thực sai");
    drop(cb);

    tokio::time::sleep(Duration::from_millis(280)).await;
    let deadline2 = tokio::time::Instant::now() + Duration::from_secs(1);
    while handle.status().connected && tokio::time::Instant::now() < deadline2 {
        tokio::time::sleep(Duration::from_millis(15)).await;
    }

    let mut c_after = SimClient::connect_tls_pinned(addr, &raw_id, fp_server)
        .await
        .unwrap();
    c_after
        .handshake(&creds_64.device_id, &creds_64.device_token)
        .await
        .expect("hết cửa sổ 250 ms phải cho nối lại");

    server.shutdown().await;
}
