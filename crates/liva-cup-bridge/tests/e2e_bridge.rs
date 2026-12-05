//! Kiểm thử E2E & bảo mật cho `liva-cup-bridge` đối chứng với `SimServer::bind_tls`.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use liva_body_link::{
    AckPlaying, BodyLinkMessage, FrameType, Hello, IdentityRole, MicIn, PresencePayload,
    PresenceSource, PresenceState, RawFrame, SelfSignedIdentity, decode_envelope, encode_envelope,
};
use liva_body_sim::{SimConfig, SimServer};
use liva_cup_bridge::{
    BridgeConfig, BridgeControlEvent, BridgeError, BridgeHandle, BridgeServer,
    ClientControlCommand, ConnectionState, MAX_CONTROL_TEXT_BYTES, MAX_WS_BINARY_FRAME_BYTES,
    WS_PATH, WS_SUBPROTOCOL, WS_TOKEN_PREFIX,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::client::generate_key;
use tokio_tungstenite::tungstenite::http::{Request, StatusCode};
use tokio_tungstenite::{WebSocketStream, client_async_with_config};

fn fast_sim_config() -> SimConfig {
    SimConfig {
        mic_trigger_frames: 2,
        think_delay: Duration::from_millis(5),
        chunk_pace: Duration::from_millis(5),
        ..SimConfig::default()
    }
}

async fn start_bridge(
    state_dir: &std::path::Path,
    web_dir: Option<&std::path::Path>,
    max_clients: usize,
) -> BridgeHandle {
    let cfg = BridgeConfig {
        ws_bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        state_dir: state_dir.to_path_buf(),
        web_dir: web_dir.map(|p| p.to_path_buf()),
        session_token_file: Some(state_dir.join("session.token")),
        max_clients,
        device_name: "cup-e2e".to_string(),
        initial_backoff: Duration::from_millis(250),
        max_backoff: Duration::from_millis(1000),
        ..BridgeConfig::default()
    };
    BridgeServer::start(cfg)
        .await
        .expect("khởi động BridgeServer loopback thành công")
}

async fn connect_ws_raw(
    addr: SocketAddr,
    req: Request<()>,
) -> Result<
    (
        WebSocketStream<TcpStream>,
        tokio_tungstenite::tungstenite::handshake::client::Response,
    ),
    tokio_tungstenite::tungstenite::Error,
> {
    let stream = TcpStream::connect(addr).await.expect("connect TCP");
    client_async_with_config(req, stream, None).await
}

fn build_ws_request(
    uri: &str,
    host: &str,
    origin: Option<&str>,
    subprotocols: Option<&str>,
    bearer: Option<&str>,
) -> Request<()> {
    let mut builder = Request::builder()
        .uri(uri)
        .header("Host", host)
        .header("Upgrade", "websocket")
        .header("Connection", "Upgrade")
        .header("Sec-WebSocket-Key", generate_key())
        .header("Sec-WebSocket-Version", "13");
    if let Some(org) = origin {
        builder = builder.header("Origin", org);
    }
    if let Some(proto) = subprotocols {
        builder = builder.header("Sec-WebSocket-Protocol", proto);
    }
    if let Some(tok) = bearer {
        builder = builder.header("Authorization", format!("Bearer {tok}"));
    }
    builder.body(()).expect("build ws request")
}

async fn send_raw_http_get(addr: SocketAddr, target: &str) -> (u16, String, String) {
    let mut stream = TcpStream::connect(addr).await.expect("connect http");
    let raw_req = format!(
        "GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
        addr.port()
    );
    stream
        .write_all(raw_req.as_bytes())
        .await
        .expect("write http");
    let mut resp_bytes = Vec::new();
    timeout(Duration::from_secs(3), stream.read_to_end(&mut resp_bytes))
        .await
        .expect("http read timeout")
        .expect("http read");
    let full = String::from_utf8_lossy(&resp_bytes).into_owned();
    let (head, body) = full.split_once("\r\n\r\n").unwrap_or((&full, ""));
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    (status, head.to_string(), body.to_string())
}

fn extract_meta_token(html: &str) -> Option<String> {
    let marker = r#"<meta name="liva-cup-token" content=""#;
    let start = html.find(marker)? + marker.len();
    let rest = &html[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

async fn recv_control_until<F>(
    ws: &mut WebSocketStream<TcpStream>,
    mut pred: F,
) -> BridgeControlEvent
where
    F: FnMut(&BridgeControlEvent) -> bool,
{
    timeout(Duration::from_secs(5), async {
        while let Some(msg) = ws.next().await {
            if let Ok(Message::Text(txt)) = msg
                && let Ok(ev) = serde_json::from_str::<BridgeControlEvent>(&txt)
                && pred(&ev)
            {
                return ev;
            }
        }
        panic!("WS đóng trước khi nhận control event mong đợi");
    })
    .await
    .expect("timeout chờ control event")
}

#[tokio::test]
async fn e2e_pair_and_bidirectional_relay() {
    let state_dir = tempfile::tempdir().expect("state");
    let web_dir = tempfile::tempdir().expect("web");
    std::fs::write(
        web_dir.path().join("cup.html"),
        "<!doctype html><html><head><title>Cup</title></head><body>cup</body></html>",
    )
    .expect("write cup.html");

    let bridge = start_bridge(state_dir.path(), Some(web_dir.path()), 2).await;
    let local_addr = bridge.local_addr();

    // 1. Lấy /cup.html qua HTTP cục bộ & trích token từ <meta name="liva-cup-token">
    let (status, headers, html) = send_raw_http_get(local_addr, "/cup.html").await;
    assert_eq!(status, 200);
    assert!(
        headers
            .to_ascii_lowercase()
            .contains("cache-control: no-store")
    );
    let meta_token = extract_meta_token(&html).expect("meta token injected");
    assert_eq!(meta_token, bridge.session_token());

    // 2. Kết nối WebSocket /ws bằng Phương án A (Sec-WebSocket-Protocol) + Origin hợp lệ
    let ws_uri = format!("ws://127.0.0.1:{}{WS_PATH}", local_addr.port());
    let host = format!("127.0.0.1:{}", local_addr.port());
    let origin = format!("http://127.0.0.1:{}", local_addr.port());
    let subproto_hdr = format!("{WS_SUBPROTOCOL}, {WS_TOKEN_PREFIX}{meta_token}");
    let req = build_ws_request(&ws_uri, &host, Some(&origin), Some(&subproto_hdr), None);
    let (mut ws, resp) = connect_ws_raw(local_addr, req)
        .await
        .expect("WS upgrade succeeds");
    assert_eq!(resp.status(), StatusCode::SWITCHING_PROTOCOLS);

    // Server CHỈ chọn lại liva-cup-v1, tuyệt đối KHÔNG echo liva-token.<hex>.
    let selected_proto = resp
        .headers()
        .get("sec-websocket-protocol")
        .and_then(|v| v.to_str().ok())
        .expect("Sec-WebSocket-Protocol present");
    assert_eq!(selected_proto, WS_SUBPROTOCOL);
    assert!(!selected_proto.contains(&meta_token));

    // Nhận Status ban đầu (unpaired)
    let first_ev = recv_control_until(&mut ws, |ev| {
        matches!(ev, BridgeControlEvent::Status { .. })
    })
    .await;
    assert!(matches!(
        first_ev,
        BridgeControlEvent::Status {
            connection: ConnectionState::Unpaired,
            paired: false,
            ..
        }
    ));

    // 3. Mở SimServer TLS 1.3 và thực hiện ghép đôi SPAKE2 từ kênh JSON Control
    let sim_id = SelfSignedIdentity::generate("liva-sim", IdentityRole::Server).expect("sim id");
    let sim_fp_hex = sim_id.fingerprint_hex();
    let sim = SimServer::bind_tls(
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        sim_id,
        fast_sim_config(),
    )
    .await
    .expect("bind SimServer TLS");
    let pair_code = sim.open_pairing_window(Duration::from_secs(120));

    let pair_begin = serde_json::to_string(&ClientControlCommand::PairBegin).unwrap();
    ws.send(Message::Text(pair_begin)).await.unwrap();

    let submit = serde_json::to_string(&ClientControlCommand::PairSubmit {
        host: "127.0.0.1".to_string(),
        port: sim.local_addr().port(),
        code: pair_code,
        server_fp: Some(sim_fp_hex.clone()),
    })
    .unwrap();
    ws.send(Message::Text(submit)).await.unwrap();

    let pair_ev = recv_control_until(&mut ws, |ev| {
        matches!(ev, BridgeControlEvent::PairingResult { .. })
    })
    .await;
    match pair_ev {
        BridgeControlEvent::PairingResult {
            ok,
            server_fp,
            error_code,
            message,
            ..
        } => {
            assert!(ok, "ghép đôi thất bại: {error_code:?} {message:?}");
            assert_eq!(server_fp.as_deref(), Some(sim_fp_hex.as_str()));
        }
        other => panic!("unexpected event: {other:?}"),
    }

    // Chờ bridge tự mở phiên TLS ghim vân tay tới Connected
    recv_control_until(&mut ws, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                connection: ConnectionState::Connected,
                paired: true,
                ..
            }
        )
    })
    .await;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(state_dir.path().join("paired_server.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    // 4. Chuyển tiếp hai chiều khung nhị phân Body Link nguyên bản
    let presence = encode_envelope(
        1,
        &BodyLinkMessage::Presence(PresencePayload {
            state: PresenceState::Present,
            source: PresenceSource::Mmwave,
            confidence: Some(0.95),
            timestamp_ms: 100,
        }),
    )
    .unwrap();
    ws.send(Message::Binary(presence.to_vec())).await.unwrap();

    for seq in 2..=3u32 {
        let mic = encode_envelope(
            seq,
            &BodyLinkMessage::MicIn(MicIn {
                timestamp_ms: u64::from(seq) * 20,
                samples: vec![120i16; 160],
            }),
        )
        .unwrap();
        ws.send(Message::Binary(mic.to_vec())).await.unwrap();
    }

    // Phải nhận được State / Viseme / SpeakerOut từ SimServer chảy qua cầu nối
    let mut saw_state = false;
    let mut saw_viseme = false;
    let mut saw_speaker = false;
    let mut seen_speaker_seq = None;

    timeout(Duration::from_secs(5), async {
        while !(saw_state && saw_viseme && saw_speaker) {
            if let Some(Ok(Message::Binary(raw))) = ws.next().await {
                let mut buf = bytes::BytesMut::from(raw.as_slice());
                let env = decode_envelope(&mut buf).unwrap().unwrap();
                match env.message {
                    BodyLinkMessage::State(_) => saw_state = true,
                    BodyLinkMessage::Viseme(_) => saw_viseme = true,
                    BodyLinkMessage::SpeakerOut(sp) => {
                        saw_speaker = true;
                        if seen_speaker_seq.is_none() {
                            seen_speaker_seq = Some((sp.turn_epoch, env.seq_id));
                        }
                    }
                    _ => {}
                }
            }
        }
    })
    .await
    .expect("nhận đủ State + Viseme + SpeakerOut từ LIVA");

    let (epoch, seq_id) = seen_speaker_seq.unwrap();
    let ack = encode_envelope(
        4,
        &BodyLinkMessage::AckPlaying(AckPlaying {
            turn_epoch: epoch,
            played_seq_id: seq_id,
        }),
    )
    .unwrap();
    ws.send(Message::Binary(ack.to_vec())).await.unwrap();

    tokio::time::sleep(Duration::from_millis(40)).await;
    let stats = sim.stats();
    assert!(stats.mic_frames_received >= 2);
    assert_eq!(stats.last_presence, Some(PresenceState::Present));
    assert_eq!(stats.last_ack_playing, Some((epoch, seq_id)));

    ws.close(None).await.ok();
    sim.shutdown();
    bridge.shutdown().await;
}

#[tokio::test]
async fn e2e_reconnect_after_server_restart() {
    let state_dir = tempfile::tempdir().expect("state");
    let bridge = start_bridge(state_dir.path(), None, 2).await;
    let local_addr = bridge.local_addr();

    let sim_id = SelfSignedIdentity::generate("liva-sim", IdentityRole::Server).expect("sim id");
    let sim = SimServer::bind_tls(
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        sim_id.clone(),
        fast_sim_config(),
    )
    .await
    .expect("bind sim1");
    let sim_addr = sim.local_addr();
    let pair_code = sim.open_pairing_window(Duration::from_secs(120));

    let ws_uri = format!("ws://127.0.0.1:{}{WS_PATH}", local_addr.port());
    let host = format!("127.0.0.1:{}", local_addr.port());
    let (mut ws, _) = connect_ws_raw(
        local_addr,
        build_ws_request(&ws_uri, &host, None, None, Some(bridge.session_token())),
    )
    .await
    .expect("cli bearer auth");

    ws.send(Message::Text(
        serde_json::to_string(&ClientControlCommand::PairSubmit {
            host: "127.0.0.1".to_string(),
            port: sim_addr.port(),
            code: pair_code,
            server_fp: Some(sim_id.fingerprint_hex()),
        })
        .unwrap(),
    ))
    .await
    .unwrap();

    recv_control_until(&mut ws, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                connection: ConnectionState::Connected,
                ..
            }
        )
    })
    .await;

    // Đọc record đã ghép từ paired_server.json, sau đó cắt phiên đang nối & tắt SimServer
    let raw_paired = std::fs::read_to_string(state_dir.path().join("paired_server.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&raw_paired).unwrap();
    let dev_id = v["device_id"].as_str().unwrap().to_string();
    let auth_tok = v["auth_token"].as_str().unwrap().to_string();

    sim.unpair_device(&dev_id);
    sim.shutdown();

    recv_control_until(&mut ws, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                connection: ConnectionState::Reconnecting,
                ..
            }
        )
    })
    .await;

    // Để vòng backoff chạy ít nhất 1 nhịp khi server tắt hẳn rồi mới mở lại trên cùng port
    tokio::time::sleep(Duration::from_millis(120)).await;

    let sim2 = SimServer::bind_tls(sim_addr, sim_id, fast_sim_config())
        .await
        .expect("rebind sim2");
    sim2.insert_paired_device(liva_body_link::PairedDeviceRecord {
        device_id: dev_id,
        device_name: "cup-e2e".to_string(),
        client_cert_sha256: bridge.cup_fingerprint(),
        token_sha256: liva_body_link::hash_auth_token(&auth_tok),
    });

    recv_control_until(&mut ws, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                connection: ConnectionState::Connected,
                ..
            }
        )
    })
    .await;

    // Relay hoạt động lại sau khi tự nối lại
    let mic = encode_envelope(
        9,
        &BodyLinkMessage::MicIn(MicIn {
            timestamp_ms: 999,
            samples: vec![50i16; 160],
        }),
    )
    .unwrap();
    ws.send(Message::Binary(mic.to_vec())).await.unwrap();
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(sim2.stats().mic_frames_received, 1);

    ws.close(None).await.ok();
    sim2.shutdown();
    bridge.shutdown().await;
}

#[tokio::test]
async fn security_non_loopback_bind_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = BridgeConfig {
        ws_bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 9444),
        state_dir: dir.path().to_path_buf(),
        ..BridgeConfig::default()
    };
    let err = match BridgeServer::start(cfg).await {
        Ok(_) => panic!("không được phép bind 0.0.0.0"),
        Err(e) => e,
    };
    assert!(matches!(err, BridgeError::NonLoopbackBind(_)));
}

#[tokio::test]
async fn security_ws_auth_and_origin_enforcement() {
    let state_dir = tempfile::tempdir().unwrap();
    let bridge = start_bridge(state_dir.path(), None, 4).await;
    let addr = bridge.local_addr();
    let port = addr.port();
    let host = format!("127.0.0.1:{port}");
    let uri = format!("ws://127.0.0.1:{port}{WS_PATH}");
    let good_proto = format!(
        "{WS_SUBPROTOCOL}, {WS_TOKEN_PREFIX}{}",
        bridge.session_token()
    );

    // Thiếu token -> 401
    let err = connect_ws_raw(
        addr,
        build_ws_request(
            &uri,
            &host,
            Some(&format!("http://127.0.0.1:{port}")),
            Some(WS_SUBPROTOCOL),
            None,
        ),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err,
        tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == StatusCode::UNAUTHORIZED
    ));

    // Sai token -> 401
    let err = connect_ws_raw(
        addr,
        build_ws_request(
            &uri,
            &host,
            Some(&format!("http://127.0.0.1:{port}")),
            Some(&format!("{WS_SUBPROTOCOL}, {WS_TOKEN_PREFIX}deadbeef")),
            None,
        ),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err,
        tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == StatusCode::UNAUTHORIZED
    ));

    // Truyền ?token= trên URL -> 401
    let url_tok = format!("{uri}?token={}", bridge.session_token());
    let err = connect_ws_raw(
        addr,
        build_ws_request(&url_tok, &host, None, None, Some(bridge.session_token())),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err,
        tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == StatusCode::UNAUTHORIZED
    ));

    // Origin file:// bị từ chối -> 403 (`QD-CUP-CLIENT` bỏ file://)
    let err = connect_ws_raw(
        addr,
        build_ws_request(&uri, &host, Some("file://"), Some(&good_proto), None),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err,
        tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == StatusCode::FORBIDDEN
    ));

    // Origin ngoài bị từ chối -> 403
    let err = connect_ws_raw(
        addr,
        build_ws_request(
            &uri,
            &host,
            Some("https://evil.example"),
            Some(&good_proto),
            None,
        ),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err,
        tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == StatusCode::FORBIDDEN
    ));

    // Origin sai port -> 403
    let err = connect_ws_raw(
        addr,
        build_ws_request(
            &uri,
            &host,
            Some(&format!("http://127.0.0.1:{}", port + 1)),
            Some(&good_proto),
            None,
        ),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err,
        tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == StatusCode::FORBIDDEN
    ));

    // http://localhost:<port> hợp lệ -> 101
    let (mut ws_local, resp_local) = connect_ws_raw(
        addr,
        build_ws_request(
            &uri,
            &format!("localhost:{port}"),
            Some(&format!("http://localhost:{port}")),
            Some(&good_proto),
            None,
        ),
    )
    .await
    .expect("localhost origin ok");
    assert_eq!(resp_local.status(), StatusCode::SWITCHING_PROTOCOLS);
    ws_local.close(None).await.ok();

    bridge.shutdown().await;
}

#[tokio::test]
async fn security_http_static_path_traversal_blocked() {
    let outer = tempfile::tempdir().unwrap();
    let state_dir = outer.path().join("state");
    let web_dir = outer.path().join("web");
    std::fs::create_dir_all(web_dir.join("assets")).unwrap();
    std::fs::write(
        web_dir.join("cup.html"),
        "<!doctype html><html><head></head><body>ok</body></html>",
    )
    .unwrap();
    std::fs::write(web_dir.join("assets/main.js"), "export const x = 1;").unwrap();
    std::fs::write(outer.path().join("secret.txt"), "PRIVATE").unwrap();

    #[cfg(unix)]
    std::os::unix::fs::symlink(outer.path().join("secret.txt"), web_dir.join("leak.txt")).unwrap();

    let bridge = start_bridge(&state_dir, Some(&web_dir), 2).await;
    let addr = bridge.local_addr();

    let (st_root, _, body_root) = send_raw_http_get(addr, "/").await;
    assert_eq!(st_root, 200);
    assert!(extract_meta_token(&body_root).as_deref() == Some(bridge.session_token()));

    let (st_js, hdr_js, body_js) = send_raw_http_get(addr, "/assets/main.js").await;
    assert_eq!(st_js, 200);
    assert!(
        hdr_js
            .to_ascii_lowercase()
            .contains("application/javascript")
    );
    assert_eq!(body_js, "export const x = 1;");

    let (st_dotdot, _, _) = send_raw_http_get(addr, "/../secret.txt").await;
    assert_eq!(st_dotdot, 403);

    let (st_enc, _, _) = send_raw_http_get(addr, "/%2e%2e/secret.txt").await;
    assert_eq!(st_enc, 403);

    let (st_sub, _, _) = send_raw_http_get(addr, "/assets/../../secret.txt").await;
    assert_eq!(st_sub, 403);

    #[cfg(unix)]
    {
        let (st_sym, _, _) = send_raw_http_get(addr, "/leak.txt").await;
        assert_eq!(st_sym, 403);
    }

    let (st_missing, _, _) = send_raw_http_get(addr, "/nope.js").await;
    assert_eq!(st_missing, 404);

    bridge.shutdown().await;
}

#[tokio::test]
async fn security_limits_and_frame_allowlist() {
    let state_dir = tempfile::tempdir().unwrap();
    let bridge = start_bridge(state_dir.path(), None, 2).await;
    let addr = bridge.local_addr();
    let host = format!("127.0.0.1:{}", addr.port());
    let uri = format!("ws://127.0.0.1:{}{WS_PATH}", addr.port());
    let tok = bridge.session_token().to_string();

    let (mut ws1, _) = connect_ws_raw(addr, build_ws_request(&uri, &host, None, None, Some(&tok)))
        .await
        .expect("client 1");
    let (mut ws2, _) = connect_ws_raw(addr, build_ws_request(&uri, &host, None, None, Some(&tok)))
        .await
        .expect("client 2");

    // Client thứ 3 vượt max_clients=2 -> 503
    let err = connect_ws_raw(addr, build_ws_request(&uri, &host, None, None, Some(&tok)))
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == StatusCode::SERVICE_UNAVAILABLE
    ));

    // Giả mạo HELLO từ web -> bị chặn và trả control error
    let forged_hello = encode_envelope(
        1,
        &BodyLinkMessage::Hello(Hello {
            protocol_major: 1,
            protocol_minor: 0,
            device_id: "forged".into(),
            device_name: "forged".into(),
            auth_token: "forged".into(),
            capabilities: vec![],
        }),
    )
    .unwrap();
    ws1.send(Message::Binary(forged_hello.to_vec()))
        .await
        .unwrap();
    let err_ev = recv_control_until(&mut ws1, |ev| {
        matches!(ev, BridgeControlEvent::Error { .. })
    })
    .await;
    assert!(matches!(
        err_ev,
        BridgeControlEvent::Error { ref code, .. } if code == "FORBIDDEN_OR_INVALID_FRAME"
    ));

    // Khung nhị phân vượt MAX_WS_BINARY_FRAME_BYTES phải bị server từ chối / đóng kết nối WS
    let oversized = vec![0u8; MAX_WS_BINARY_FRAME_BYTES + 128];
    let _ = ws1.send(Message::Binary(oversized)).await;
    let next_after_oversized = timeout(Duration::from_secs(2), ws1.next())
        .await
        .expect("server phải đóng hoặc báo lỗi ngay sau khung quá cỡ");
    assert!(
        matches!(
            next_after_oversized,
            None | Some(Ok(Message::Close(_))) | Some(Err(_))
        ),
        "khung vượt trần phải bị đóng kết nối WS, nhận {next_after_oversized:?}"
    );

    // Khung text điều khiển vượt trần 16 KiB bị từ chối với CONTROL_TOO_LARGE
    let huge_text = "x".repeat(MAX_CONTROL_TEXT_BYTES + 64);
    ws2.send(Message::Text(huge_text)).await.unwrap();
    let ctrl_err = recv_control_until(&mut ws2, |ev| {
        matches!(ev, BridgeControlEvent::Error { .. })
    })
    .await;
    assert!(matches!(
        ctrl_err,
        BridgeControlEvent::Error { ref code, .. } if code == "CONTROL_TOO_LARGE"
    ));

    // Giả mạo raw PAIR_START trên ws2 cũng bị chặn
    let forged_pair = RawFrame::new(FrameType::PairStart, 2, Bytes::from_static(b"{}"))
        .encode()
        .unwrap();
    ws2.send(Message::Binary(forged_pair.to_vec()))
        .await
        .unwrap();
    let err_ev2 = recv_control_until(&mut ws2, |ev| {
        matches!(ev, BridgeControlEvent::Error { .. })
    })
    .await;
    assert!(matches!(
        err_ev2,
        BridgeControlEvent::Error { ref code, .. } if code == "FORBIDDEN_OR_INVALID_FRAME"
    ));

    ws1.close(None).await.ok();
    ws2.close(None).await.ok();
    bridge.shutdown().await;
}

#[tokio::test]
async fn security_rejects_state_or_token_inside_web_dir() {
    let outer = tempfile::tempdir().unwrap();
    let web_dir = outer.path().join("web");
    std::fs::create_dir_all(&web_dir).unwrap();
    std::fs::write(web_dir.join("cup.html"), "<html></html>").unwrap();

    let cfg_state_inside = BridgeConfig {
        ws_bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        state_dir: web_dir.join("nested_state"),
        web_dir: Some(web_dir.clone()),
        ..BridgeConfig::default()
    };
    let err1 = match BridgeServer::start(cfg_state_inside).await {
        Ok(_) => panic!("phải từ chối state_dir nằm trong web_dir"),
        Err(e) => e,
    };
    assert!(matches!(err1, BridgeError::InvalidConfig(_)));
    assert!(!web_dir.join("nested_state").exists());

    let safe_state = outer.path().join("safe_state");
    let cfg_token_inside = BridgeConfig {
        ws_bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        state_dir: safe_state,
        web_dir: Some(web_dir.clone()),
        session_token_file: Some(web_dir.join("session.token")),
        ..BridgeConfig::default()
    };
    let err2 = match BridgeServer::start(cfg_token_inside).await {
        Ok(_) => panic!("phải từ chối session_token_file nằm trong web_dir"),
        Err(e) => e,
    };
    assert!(matches!(err2, BridgeError::InvalidConfig(_)));
    assert!(!web_dir.join("session.token").exists());
}

#[tokio::test]
async fn security_http_blocks_dotfiles_and_bad_host() {
    let outer = tempfile::tempdir().unwrap();
    let state_dir = outer.path().join("state");
    let web_dir = outer.path().join("web");
    std::fs::create_dir_all(web_dir.join("assets")).unwrap();
    std::fs::write(web_dir.join("cup.html"), "<html><head></head></html>").unwrap();
    std::fs::write(web_dir.join(".env"), "SECRET=1").unwrap();
    std::fs::write(web_dir.join("assets/.hidden"), "SECRET=2").unwrap();

    let bridge = start_bridge(&state_dir, Some(&web_dir), 2).await;
    let addr = bridge.local_addr();

    let (st_env, _, _) = send_raw_http_get(addr, "/.env").await;
    assert_eq!(st_env, 403);
    let (st_hidden, _, _) = send_raw_http_get(addr, "/assets/.hidden").await;
    assert_eq!(st_hidden, 403);

    // Bad Host header trên HTTP GET -> 403 (chống DNS rebinding)
    let mut http_stream = TcpStream::connect(addr).await.unwrap();
    http_stream
        .write_all(
            format!(
                "GET /cup.html HTTP/1.1\r\nHost: evil.example:{}\r\nConnection: close\r\n\r\n",
                addr.port()
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    let mut raw_resp = Vec::new();
    http_stream.read_to_end(&mut raw_resp).await.unwrap();
    assert!(String::from_utf8_lossy(&raw_resp).starts_with("HTTP/1.1 403"));

    // Bad Host header trên WS /ws -> 403
    let uri = format!("ws://127.0.0.1:{}{WS_PATH}", addr.port());
    let ws_err = connect_ws_raw(
        addr,
        build_ws_request(
            &uri,
            &format!("evil.example:{}", addr.port()),
            None,
            None,
            Some(bridge.session_token()),
        ),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        ws_err,
        tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == StatusCode::FORBIDDEN
    ));

    bridge.shutdown().await;
}

#[tokio::test]
async fn e2e_revoked_token_before_hello_ack_unpairs_cleanly() {
    let state_dir = tempfile::tempdir().unwrap();
    let sim_id = SelfSignedIdentity::generate("liva-sim", IdentityRole::Server).unwrap();
    let sim = SimServer::bind_tls(
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        sim_id.clone(),
        fast_sim_config(),
    )
    .await
    .unwrap();

    // Ghi trước hồ sơ đã ghép nhưng server chưa/không còn chấp nhận token -> HELLO bị ErrUnauthorized
    let store = liva_cup_bridge::BridgeStore::new(state_dir.path().to_path_buf());
    store
        .save_paired_server(&liva_cup_bridge::PairedServerRecord {
            host: "127.0.0.1".to_string(),
            port: sim.local_addr().port(),
            server_fp: sim_id.fingerprint(),
            server_fp_hex: sim_id.fingerprint_hex(),
            device_id: "cup-revoked".to_string(),
            auth_token: zeroize::Zeroizing::new("revoked-token".to_string()),
        })
        .unwrap();

    let bridge = start_bridge(state_dir.path(), None, 2).await;
    let addr = bridge.local_addr();
    let uri = format!("ws://127.0.0.1:{}{WS_PATH}", addr.port());
    let host = format!("127.0.0.1:{}", addr.port());
    let (mut ws, _) = connect_ws_raw(
        addr,
        build_ws_request(&uri, &host, None, None, Some(bridge.session_token())),
    )
    .await
    .unwrap();

    recv_control_until(&mut ws, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                connection: ConnectionState::Unpaired,
                paired: false,
                ..
            }
        )
    })
    .await;
    assert!(!state_dir.path().join("paired_server.json").exists());

    ws.close(None).await.ok();
    sim.shutdown();
    bridge.shutdown().await;
}

#[tokio::test]
async fn e2e_fatal_error_after_hello_ack_keeps_exponential_backoff() {
    let state_dir = tempfile::tempdir().unwrap();
    let cfg = BridgeConfig {
        ws_bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        state_dir: state_dir.path().to_path_buf(),
        web_dir: None,
        session_token_file: None,
        max_clients: 2,
        device_name: "cup-fatal-backoff".to_string(),
        initial_backoff: Duration::from_millis(250),
        max_backoff: Duration::from_millis(1000),
        ..BridgeConfig::default()
    };
    let bridge = BridgeServer::start(cfg).await.unwrap();
    let addr = bridge.local_addr();

    let sim_id = SelfSignedIdentity::generate("liva-sim", IdentityRole::Server).unwrap();
    let sim = SimServer::bind_tls(
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        sim_id.clone(),
        fast_sim_config(),
    )
    .await
    .unwrap();
    let pair_code = sim.open_pairing_window(Duration::from_secs(120));

    let uri = format!("ws://127.0.0.1:{}{WS_PATH}", addr.port());
    let host = format!("127.0.0.1:{}", addr.port());
    let (mut ws, _) = connect_ws_raw(
        addr,
        build_ws_request(&uri, &host, None, None, Some(bridge.session_token())),
    )
    .await
    .unwrap();

    ws.send(Message::Text(
        serde_json::to_string(&ClientControlCommand::PairSubmit {
            host: "127.0.0.1".into(),
            port: sim.local_addr().port(),
            code: pair_code,
            server_fp: Some(sim_id.fingerprint_hex()),
        })
        .unwrap(),
    ))
    .await
    .unwrap();

    recv_control_until(&mut ws, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                connection: ConnectionState::Connected,
                ..
            }
        )
    })
    .await;

    let raw_paired = std::fs::read_to_string(state_dir.path().join("paired_server.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&raw_paired).unwrap();
    let dev_id = v["device_id"].as_str().unwrap().to_string();

    // unpair_device gửi ERROR(fatal: true) sau HELLO_ACK -> backoff tăng lên bậc >= 2 (375..500 ms > sàn 250 ms)
    sim.unpair_device(&dev_id);

    let reconnecting = recv_control_until(&mut ws, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                connection: ConnectionState::Reconnecting,
                ..
            }
        )
    })
    .await;
    match reconnecting {
        BridgeControlEvent::Status {
            backoff_ms,
            attempt,
            ..
        } => {
            assert_eq!(attempt, 1);
            assert!(
                backoff_ms >= 375,
                "lỗi fatal sau HELLO_ACK không được reset backoff về 250 ms, nhận backoff_ms={backoff_ms}"
            );
        }
        other => panic!("unexpected status: {other:?}"),
    }

    ws.close(None).await.ok();
    sim.shutdown();
    bridge.shutdown().await;
}

#[tokio::test]
async fn security_cup_html_not_starved_by_static_reads() {
    let outer = tempfile::tempdir().unwrap();
    let state_dir = outer.path().join("state");
    let web_dir = outer.path().join("web");
    std::fs::create_dir_all(web_dir.join("assets")).unwrap();
    std::fs::write(
        web_dir.join("cup.html"),
        "<!doctype html><html><head><title>Cup</title></head><body>ok</body></html>",
    )
    .unwrap();
    // 16 MiB > TCP loopback buffer để giữ bận 4 suất đọc file tĩnh đồng thời
    std::fs::write(
        web_dir.join("assets/large.bin"),
        vec![b'X'; 16 * 1024 * 1024],
    )
    .unwrap();

    let bridge = start_bridge(&state_dir, Some(&web_dir), 2).await;
    let addr = bridge.local_addr();

    let mut stalled = Vec::new();
    for _ in 0..4 {
        let mut s = TcpStream::connect(addr).await.unwrap();
        s.write_all(
            format!(
                "GET /assets/large.bin HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
                addr.port()
            )
            .as_bytes(),
        )
        .await
        .unwrap();
        stalled.push(s);
    }
    tokio::time::sleep(Duration::from_millis(80)).await;

    // cup.html không tính vào giới hạn 4 suất đọc tĩnh -> vẫn trả 200 ngay lập tức
    let (status, _, html) = timeout(Duration::from_secs(1), send_raw_http_get(addr, "/cup.html"))
        .await
        .expect("GET /cup.html không được bị treo hay 503 bởi 4 kết nối tải file tĩnh lớn");
    assert_eq!(status, 200);
    assert_eq!(
        extract_meta_token(&html).as_deref(),
        Some(bridge.session_token())
    );

    drop(stalled);
    bridge.shutdown().await;
}

#[cfg(unix)]
#[tokio::test]
async fn security_rejects_symlink_parent_traversal_into_web_dir() {
    let outer = tempfile::tempdir().unwrap();
    let web_dir = outer.path().join("web");
    let sub_dir = web_dir.join("sub");
    std::fs::create_dir_all(&sub_dir).unwrap();
    std::fs::write(web_dir.join("cup.html"), "<html></html>").unwrap();
    std::os::unix::fs::symlink(&sub_dir, outer.path().join("link")).unwrap();

    // Case 1: state_dir đi qua symlink + .. quay ngược vào web_dir
    let cfg_state = BridgeConfig {
        ws_bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        state_dir: outer.path().join("link/../state"),
        web_dir: Some(web_dir.clone()),
        ..BridgeConfig::default()
    };
    let err_state = match BridgeServer::start(cfg_state).await {
        Ok(_) => panic!("phải từ chối link/../state nằm trong web_dir"),
        Err(e) => e,
    };
    assert!(matches!(err_state, BridgeError::InvalidConfig(_)));
    assert!(!web_dir.join("state").exists());

    // Case 2: session_token_file đi qua symlink + .. quay ngược vào web_dir
    let safe_state = outer.path().join("safe_state");
    let cfg_token = BridgeConfig {
        ws_bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        state_dir: safe_state,
        web_dir: Some(web_dir.clone()),
        session_token_file: Some(outer.path().join("link/../state/session.token")),
        ..BridgeConfig::default()
    };
    let err_token = match BridgeServer::start(cfg_token).await {
        Ok(_) => panic!("phải từ chối link/../state/session.token nằm trong web_dir"),
        Err(e) => e,
    };
    assert!(matches!(err_token, BridgeError::InvalidConfig(_)));
    assert!(!web_dir.join("state").exists());
    assert!(!web_dir.join("state/session.token").exists());

    // Case 3: link/../../valid_outside_state thoát ra ngoài web_dir -> hợp lệ
    let cfg_outside = BridgeConfig {
        ws_bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        state_dir: outer.path().join("link/../../valid_outside_state"),
        web_dir: Some(web_dir),
        ..BridgeConfig::default()
    };
    let bridge = BridgeServer::start(cfg_outside)
        .await
        .expect("đường dẫn ngoài web_dir phải được phép");
    assert!(
        outer
            .path()
            .join("valid_outside_state/cup_identity.json")
            .exists()
    );
    bridge.shutdown().await;
}

#[tokio::test]
async fn sec_cup_04_http_cup_html_serves_strict_csp_header() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let state_dir = tempfile::tempdir().unwrap();
    let web_dir = tempfile::tempdir().unwrap();
    std::fs::write(
        web_dir.path().join("cup.html"),
        "<!doctype html><html><head><title>Cup</title></head><body></body></html>",
    )
    .unwrap();

    let bridge = start_bridge(state_dir.path(), Some(web_dir.path()), 2).await;
    let addr = bridge.local_addr();
    let port = addr.port();

    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let req =
        format!("GET /cup.html HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    let resp = String::from_utf8_lossy(&raw);
    let header_block = resp.split("\r\n\r\n").next().unwrap_or("");
    let lower = header_block.to_ascii_lowercase();

    assert!(lower.starts_with("http/1.1 200 ok"), "resp: {header_block}");
    assert!(
        lower.contains("content-security-policy:"),
        "cup.html phải có header Content-Security-Policy (SEC-CUP-04): {header_block}"
    );
    assert!(lower.contains("frame-ancestors 'none'"));
    assert!(lower.contains("object-src 'none'"));
    assert!(lower.contains("base-uri 'none'"));
    assert!(lower.contains(&format!(
        "connect-src 'self' blob: data: ws://127.0.0.1:{port} ws://localhost:{port};"
    )));
    assert!(!lower.contains("'unsafe-eval'"));

    bridge.shutdown().await;
}
