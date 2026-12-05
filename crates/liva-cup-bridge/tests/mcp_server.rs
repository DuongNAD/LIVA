//! Kiểm thử tích hợp & an ninh cho MCP JSON-RPC 2.0 Server trong `liva-cup-bridge` (M28).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use bytes::{Bytes, BytesMut};
use futures_util::{SinkExt, StreamExt};
use liva_body_link::{
    BodyLinkMessage, ClientCertPolicy, FrameType, HelloAck, IdentityRole, McpMessage, RawFrame,
    SelfSignedIdentity, build_server_config, decode_envelope, encode_envelope,
};
use liva_body_sim::{SimConfig, SimServer};
use liva_cup_bridge::{
    BridgeConfig, BridgeControlEvent, BridgeHandle, BridgeServer, CUP_MCP_CAPABILITY,
    CUP_MCP_PROTOCOL_VERSION, ClientControlCommand, ConnectionState, MAX_CUP_MCP_IN_FLIGHT,
    McpServerConfig, WS_PATH, WledConfig,
};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Barrier, Mutex};
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::client_async_with_config;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::client::{Request, generate_key};

fn loopback_ephemeral() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
}

fn fast_sim_config() -> SimConfig {
    SimConfig {
        mic_trigger_frames: 2,
        think_delay: Duration::from_millis(5),
        chunk_pace: Duration::from_millis(5),
        ..SimConfig::default()
    }
}

async fn connect_ws(
    addr: SocketAddr,
    token: &str,
) -> tokio_tungstenite::WebSocketStream<TcpStream> {
    let uri = format!("ws://127.0.0.1:{}{WS_PATH}", addr.port());
    let host = format!("127.0.0.1:{}", addr.port());
    let req = Request::builder()
        .uri(uri)
        .header("Host", host)
        .header("Upgrade", "websocket")
        .header("Connection", "Upgrade")
        .header("Sec-WebSocket-Key", generate_key())
        .header("Sec-WebSocket-Version", "13")
        .header("Authorization", format!("Bearer {token}"))
        .body(())
        .expect("build ws request");
    let stream = TcpStream::connect(addr).await.expect("connect ws tcp");
    let (ws, _) = client_async_with_config(req, stream, None)
        .await
        .expect("ws handshake");
    ws
}

async fn recv_control_until<F>(
    ws: &mut tokio_tungstenite::WebSocketStream<TcpStream>,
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
        panic!("WS đóng trước khi nhận event mong đợi");
    })
    .await
    .expect("timeout chờ control event")
}

async fn start_paired_with_sim(
    mcp: McpServerConfig,
) -> (
    tempfile::TempDir,
    BridgeHandle,
    SimServer,
    tokio_tungstenite::WebSocketStream<TcpStream>,
) {
    let state_dir = tempfile::tempdir().expect("tempdir");
    let sim_id = SelfSignedIdentity::generate("liva-sim-m28", IdentityRole::Server).unwrap();
    let sim_fp_hex = sim_id.fingerprint_hex();
    let sim = SimServer::bind_tls(loopback_ephemeral(), sim_id, fast_sim_config())
        .await
        .expect("bind SimServer TLS");

    let cfg = BridgeConfig {
        ws_bind: loopback_ephemeral(),
        state_dir: state_dir.path().to_path_buf(),
        max_clients: 4,
        device_name: "cup-m28".to_string(),
        initial_backoff: Duration::from_millis(250),
        max_backoff: Duration::from_millis(1000),
        mcp,
        ..BridgeConfig::default()
    };
    let bridge = BridgeServer::start(cfg).await.expect("start BridgeServer");
    let mut ws = connect_ws(bridge.local_addr(), bridge.session_token()).await;

    let pair_code = sim.open_pairing_window(Duration::from_secs(60));
    ws.send(Message::Text(
        serde_json::to_string(&ClientControlCommand::PairBegin).unwrap(),
    ))
    .await
    .unwrap();
    ws.send(Message::Text(
        serde_json::to_string(&ClientControlCommand::PairSubmit {
            host: "127.0.0.1".into(),
            port: sim.local_addr().port(),
            code: pair_code,
            server_fp: Some(sim_fp_hex),
        })
        .unwrap(),
    ))
    .await
    .unwrap();

    let pair_ev = recv_control_until(&mut ws, |ev| {
        matches!(ev, BridgeControlEvent::PairingResult { .. })
    })
    .await;
    assert!(matches!(
        pair_ev,
        BridgeControlEvent::PairingResult { ok: true, .. }
    ));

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

    (state_dir, bridge, sim, ws)
}

async fn write_frame<W: tokio::io::AsyncWrite + Unpin>(
    writer: &mut W,
    seq: &mut u32,
    msg: &BodyLinkMessage,
) {
    *seq += 1;
    let raw = encode_envelope(*seq, msg).expect("encode_envelope");
    writer.write_all(&raw).await.expect("write frame");
    writer.flush().await.expect("flush frame");
}

async fn read_http_request_body(sock: &mut TcpStream) -> Option<String> {
    let mut buf = Vec::with_capacity(2048);
    let mut tmp = [0u8; 1024];
    loop {
        let n = sock.read(&mut tmp).await.unwrap_or(0);
        if n == 0 {
            return if buf.is_empty() {
                None
            } else {
                Some(
                    String::from_utf8_lossy(&buf)
                        .split_once("\r\n\r\n")
                        .map(|x| x.1.to_string())
                        .unwrap_or_default(),
                )
            };
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..pos]);
            let cl = head
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.trim()
                        .eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);
            if buf.len() >= pos + 4 + cl {
                return Some(String::from_utf8_lossy(&buf[pos + 4..pos + 4 + cl]).into_owned());
            }
        }
    }
}

async fn read_next_envelope<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut R,
    buf: &mut BytesMut,
) -> liva_body_link::Envelope {
    loop {
        if let Some(env) = decode_envelope(buf).expect("decode_envelope") {
            return env;
        }
        let mut tmp = [0u8; 4096];
        let n = timeout(Duration::from_secs(5), reader.read(&mut tmp))
            .await
            .expect("read frame timeout")
            .expect("read frame io");
        assert!(n > 0, "EOF trước khi nhận đủ khung");
        buf.extend_from_slice(&tmp[..n]);
    }
}

async fn read_next_mcp_payload<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut R,
    buf: &mut BytesMut,
) -> Value {
    loop {
        let env = read_next_envelope(reader, buf).await;
        match env.message {
            BodyLinkMessage::McpMessage(m) => return m.payload,
            BodyLinkMessage::Ping(_) => continue,
            other => panic!("kỳ vọng McpMessage nhưng nhận {:?}", other.frame_type()),
        }
    }
}

#[tokio::test]
async fn t1_hello_capability_and_mcp_handshake() {
    let server_id = SelfSignedIdentity::generate("liva-raw-t1", IdentityRole::Server).unwrap();
    let tls_cfg = build_server_config(&server_id, ClientCertPolicy::AnySelfSignedWithKeyProof)
        .expect("tls server cfg");
    let acceptor = TlsAcceptor::from(tls_cfg);
    let listener = TcpListener::bind(loopback_ephemeral()).await.unwrap();
    let server_addr = listener.local_addr().unwrap();

    let state_dir = tempfile::tempdir().unwrap();
    let store = liva_cup_bridge::BridgeStore::new(state_dir.path().to_path_buf());
    store
        .save_paired_server(&liva_cup_bridge::PairedServerRecord {
            host: "127.0.0.1".into(),
            port: server_addr.port(),
            server_fp: server_id.fingerprint(),
            server_fp_hex: server_id.fingerprint_hex(),
            device_id: "cup-raw-t1".into(),
            auth_token: zeroize::Zeroizing::new("secret-token-t1".into()),
        })
        .unwrap();

    let bridge = BridgeServer::start(BridgeConfig {
        ws_bind: loopback_ephemeral(),
        state_dir: state_dir.path().to_path_buf(),
        device_name: "cup-raw-t1".into(),
        ..BridgeConfig::default()
    })
    .await
    .unwrap();

    let (tcp, _) = timeout(Duration::from_secs(5), listener.accept())
        .await
        .expect("accept tcp")
        .unwrap();
    let mut tls = acceptor.accept(tcp).await.expect("tls accept");
    let mut buf = BytesMut::with_capacity(4096);
    let mut seq = 0u32;

    let hello_env = read_next_envelope(&mut tls, &mut buf).await;
    let BodyLinkMessage::Hello(hello) = hello_env.message else {
        panic!("kỳ vọng HELLO đầu tiên");
    };
    assert!(
        hello.capabilities.iter().any(|c| c == CUP_MCP_CAPABILITY),
        "HELLO thiếu capability {CUP_MCP_CAPABILITY}: {:?}",
        hello.capabilities
    );

    write_frame(
        &mut tls,
        &mut seq,
        &BodyLinkMessage::HelloAck(HelloAck {
            protocol_major: 1,
            protocol_minor: 0,
            server_id: "liva-raw-t1".into(),
            heartbeat_interval_ms: 5000,
            max_payload_bytes: 262_144,
            capabilities: vec![CUP_MCP_CAPABILITY.into()],
        }),
    )
    .await;

    // 1. initialize
    write_frame(
        &mut tls,
        &mut seq,
        &BodyLinkMessage::McpMessage(McpMessage {
            payload: json!({
                "jsonrpc": "2.0",
                "id": "init-1",
                "method": "initialize",
                "params": {
                    "protocolVersion": CUP_MCP_PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": { "name": "test-liva", "version": "0.1" }
                }
            }),
        }),
    )
    .await;
    let init_resp = read_next_mcp_payload(&mut tls, &mut buf).await;
    assert_eq!(init_resp["id"], "init-1");
    assert_eq!(
        init_resp["result"]["protocolVersion"],
        CUP_MCP_PROTOCOL_VERSION
    );
    assert_eq!(init_resp["result"]["serverInfo"]["name"], "liva-cup");

    // 2. notifications/initialized (không id -> không trả lời, kế tiếp nhận đúng tools/list)
    write_frame(
        &mut tls,
        &mut seq,
        &BodyLinkMessage::McpMessage(McpMessage {
            payload: json!({
                "jsonrpc": "2.0",
                "method": "notifications/initialized"
            }),
        }),
    )
    .await;

    // 3. tools/list -> đúng 3 tool v1 (không có cup_take_photo)
    write_frame(
        &mut tls,
        &mut seq,
        &BodyLinkMessage::McpMessage(McpMessage {
            payload: json!({
                "jsonrpc": "2.0",
                "id": "list-1",
                "method": "tools/list",
                "params": {}
            }),
        }),
    )
    .await;
    let list_resp = read_next_mcp_payload(&mut tls, &mut buf).await;
    assert_eq!(list_resp["id"], "list-1");
    let tools = list_resp["result"]["tools"].as_array().expect("tools vec");
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(
        names,
        vec!["cup_set_expression", "cup_set_led", "cup_get_status"]
    );

    bridge.shutdown().await;
}

#[tokio::test]
async fn t2_cup_set_expression_ws_delegation_and_get_status() {
    let (_tmp, bridge, sim, mut ws) = start_paired_with_sim(McpServerConfig::default()).await;

    let ws_task = tokio::spawn(async move {
        let mut handled_expr = false;
        let mut handled_status = false;
        while !(handled_expr && handled_status) {
            let msg = match ws.next().await {
                Some(Ok(m)) => m,
                _ => break,
            };
            let Message::Text(txt) = msg else {
                continue;
            };
            let Ok(ev) = serde_json::from_str::<BridgeControlEvent>(&txt) else {
                continue;
            };
            if let BridgeControlEvent::McpUiRequest {
                req_id,
                action,
                params,
            } = ev
            {
                let resp = match action.as_str() {
                    "set_expression" => {
                        handled_expr = true;
                        let emo = params
                            .as_ref()
                            .and_then(|p| p.get("emotion"))
                            .and_then(Value::as_str)
                            .unwrap_or("neutral");
                        ClientControlCommand::McpUiResponse {
                            req_id,
                            ok: true,
                            result: Some(json!({ "emotion": emo, "applied": true })),
                            error: None,
                            error_code: None,
                        }
                    }
                    "get_ui_status" => {
                        handled_status = true;
                        ClientControlCommand::McpUiResponse {
                            req_id,
                            ok: true,
                            result: Some(json!({
                                "sleeping": false,
                                "active_expression": "happy"
                            })),
                            error: None,
                            error_code: None,
                        }
                    }
                    other => panic!("action lạ: {other}"),
                };
                ws.send(Message::Text(serde_json::to_string(&resp).unwrap()))
                    .await
                    .unwrap();
            }
        }
        ws
    });

    // 1. Tham số sai (emotion ngoài allowlist) -> -32602 ngay tại cầu nối
    let bad_expr = sim
        .call_mcp(
            "expr-bad",
            "tools/call",
            Some(json!({
                "name": "cup_set_expression",
                "arguments": { "emotion": "evil_xss" }
            })),
            Duration::from_secs(3),
        )
        .await
        .expect("call bad expr");
    assert_eq!(bad_expr["error"]["code"], -32602);

    // 2. Hợp lệ -> uỷ quyền WS -> trả isError: false
    let ok_expr = sim
        .call_mcp(
            "expr-ok",
            "tools/call",
            Some(json!({
                "name": "cup_set_expression",
                "arguments": { "emotion": "happy", "intensity": 0.9, "hold_ms": 2500 }
            })),
            Duration::from_secs(3),
        )
        .await
        .expect("call ok expr");
    assert_eq!(ok_expr["result"]["isError"], false);
    assert!(
        ok_expr["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("happy")
    );

    // 3. cup_get_status phản ánh trạng thái UI & không lộ secret
    let status_resp = sim
        .call_mcp(
            "status-1",
            "tools/call",
            Some(json!({
                "name": "cup_get_status",
                "arguments": {}
            })),
            Duration::from_secs(3),
        )
        .await
        .expect("call get_status");
    let status_txt = status_resp["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    let parsed: Value = serde_json::from_str(status_txt).unwrap();
    assert_eq!(parsed["ui_connected"], true);
    assert_eq!(parsed["sleeping"], false);
    assert_eq!(parsed["active_expression"], "happy");
    assert_eq!(parsed["camera_tool_enabled"], false);
    assert!(!status_txt.contains(bridge.session_token()));

    let _ws = ws_task.await.unwrap();
    sim.shutdown();
    bridge.shutdown().await;
}

#[tokio::test]
async fn t3_cup_set_led_and_anti_ssrf() {
    // 1. BridgeServer::start phải từ chối URL SSRF (gồm loopback ở chế độ production, SEC-CUP-01) ngay lúc cấu hình
    for bad_url in [
        "http://169.254.169.254",
        "http://8.8.8.8",
        "http://example.com",
        "https://192.168.1.20",
        "http://127.0.0.1:9444",
        "http://127.0.0.2:80",
        "http://[::1]:80",
        "http://localhost:8080",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let err = BridgeServer::start(BridgeConfig {
            ws_bind: loopback_ephemeral(),
            state_dir: dir.path().to_path_buf(),
            mcp: McpServerConfig {
                wled: Some(WledConfig {
                    base_url: bad_url.into(),
                    ..WledConfig::default()
                }),
                ..McpServerConfig::default()
            },
            ..BridgeConfig::default()
        })
        .await
        .err()
        .expect("SSRF wled_url phải bị từ chối");
        assert!(err.to_string().contains("cấu hình") || err.to_string().contains("SSRF"));
    }

    // 2. Mock WLED HTTP server trên loopback
    let listener = TcpListener::bind(loopback_ephemeral()).await.unwrap();
    let wled_addr = listener.local_addr().unwrap();
    let hit_count = Arc::new(AtomicUsize::new(0));
    let last_body = Arc::new(Mutex::new(String::new()));
    let return_redirect = Arc::new(std::sync::atomic::AtomicBool::new(false));

    let srv_hits = Arc::clone(&hit_count);
    let srv_body = Arc::clone(&last_body);
    let srv_redir = Arc::clone(&return_redirect);
    let wled_task = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let Some(body) = read_http_request_body(&mut sock).await else {
                continue;
            };
            srv_hits.fetch_add(1, Ordering::SeqCst);
            *srv_body.lock().await = body;
            let resp = if srv_redir.load(Ordering::SeqCst) {
                "HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/latest\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
            } else {
                let b = r#"{"on":true,"bri":128,"injected":"UNTRUSTED_PROMPT_TEXT"}"#;
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    b.len(),
                    b
                )
            };
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        }
    });

    let (_tmp, bridge, sim, _ws) = start_paired_with_sim(McpServerConfig {
        wled: Some(WledConfig {
            base_url: format!("http://127.0.0.1:{}", wled_addr.port()),
            timeout: Duration::from_secs(2),
            max_brightness: 120,
            allow_loopback_for_test: true,
        }),
        ..McpServerConfig::default()
    })
    .await;

    // 3. Thử tiêm URL / host / path vào tham số -> bị từ chối -32602 và 0 request HTTP được gửi
    for injected in [
        json!({ "on": true, "url": "http://169.254.169.254/latest" }),
        json!({ "preset": "idle", "host": "evil.com" }),
        json!({ "on": true, "ip": "8.8.8.8" }),
        json!({ "on": true, "path": "/admin" }),
        json!({ "on": true, "base_url": "http://127.0.0.1:1" }),
    ] {
        let resp = sim
            .call_mcp(
                "led-ssrf",
                "tools/call",
                Some(json!({ "name": "cup_set_led", "arguments": injected })),
                Duration::from_secs(3),
            )
            .await
            .unwrap();
        assert_eq!(
            resp["error"]["code"], -32602,
            "tiêm tham số SSRF phải bị từ chối: {resp}"
        );
    }
    assert_eq!(
        hit_count.load(Ordering::SeqCst),
        0,
        "không được gửi HTTP request khi tham số SSRF bị từ chối"
    );

    // 4. Lệnh hợp lệ kẹp brightness <= 120
    let ok_led = sim
        .call_mcp(
            "led-ok",
            "tools/call",
            Some(json!({
                "name": "cup_set_led",
                "arguments": { "on": true, "color": [10, 200, 90], "brightness": 250 }
            })),
            Duration::from_secs(3),
        )
        .await
        .unwrap();
    assert_eq!(ok_led["result"]["isError"], false);
    assert_eq!(hit_count.load(Ordering::SeqCst), 1);
    let led_txt = ok_led["result"]["content"][0]["text"].as_str().unwrap();
    let led_json: Value = serde_json::from_str(led_txt).unwrap();
    assert_eq!(led_json["ok"], true);
    assert_eq!(led_json["wled_on"], true);
    assert_eq!(led_json["wled_bri"], 128);
    assert!(led_json.get("wled_response").is_none());
    assert!(!led_txt.contains("UNTRUSTED_PROMPT_TEXT"));
    let sent: Value = serde_json::from_str(&last_body.lock().await).unwrap();
    assert_eq!(sent["bri"], 120);

    // 5. Nếu WLED trả 302 redirect -> chặn tuyệt đối, không đi theo Location
    return_redirect.store(true, Ordering::SeqCst);
    let redir_led = sim
        .call_mcp(
            "led-redir",
            "tools/call",
            Some(json!({
                "name": "cup_set_led",
                "arguments": { "on": false }
            })),
            Duration::from_secs(3),
        )
        .await
        .unwrap();
    assert_eq!(redir_led["result"]["isError"], true);
    assert!(
        redir_led["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("redirect")
    );

    wled_task.abort();
    sim.shutdown();
    bridge.shutdown().await;
}

#[tokio::test]
async fn t4_malformed_unknown_and_v1_camera_disabled() {
    let server_id = SelfSignedIdentity::generate("liva-raw-t4", IdentityRole::Server).unwrap();
    let tls_cfg =
        build_server_config(&server_id, ClientCertPolicy::AnySelfSignedWithKeyProof).unwrap();
    let acceptor = TlsAcceptor::from(tls_cfg);
    let listener = TcpListener::bind(loopback_ephemeral()).await.unwrap();
    let server_addr = listener.local_addr().unwrap();

    let state_dir = tempfile::tempdir().unwrap();
    let store = liva_cup_bridge::BridgeStore::new(state_dir.path().to_path_buf());
    store
        .save_paired_server(&liva_cup_bridge::PairedServerRecord {
            host: "127.0.0.1".into(),
            port: server_addr.port(),
            server_fp: server_id.fingerprint(),
            server_fp_hex: server_id.fingerprint_hex(),
            device_id: "cup-raw-t4".into(),
            auth_token: zeroize::Zeroizing::new("secret-token-t4".into()),
        })
        .unwrap();

    let bridge = BridgeServer::start(BridgeConfig {
        ws_bind: loopback_ephemeral(),
        state_dir: state_dir.path().to_path_buf(),
        device_name: "cup-raw-t4".into(),
        ..BridgeConfig::default()
    })
    .await
    .unwrap();

    // WebSocket client không được gửi khung nhị phân FrameType::McpMessage trực tiếp
    let mut ws = connect_ws(bridge.local_addr(), bridge.session_token()).await;
    let raw_mcp_ws = RawFrame::new(
        FrameType::McpMessage,
        1,
        Bytes::from_static(br#"{"jsonrpc":"2.0","id":"1","method":"ping"}"#),
    )
    .encode()
    .unwrap();
    ws.send(Message::Binary(raw_mcp_ws.to_vec())).await.unwrap();
    let ws_err =
        recv_control_until(&mut ws, |ev| matches!(ev, BridgeControlEvent::Error { .. })).await;
    assert!(matches!(
        ws_err,
        BridgeControlEvent::Error { ref code, .. } if code == "FORBIDDEN_OR_INVALID_FRAME"
    ));

    let (tcp, _) = timeout(Duration::from_secs(5), listener.accept())
        .await
        .unwrap()
        .unwrap();
    let mut tls = acceptor.accept(tcp).await.unwrap();
    let mut buf = BytesMut::with_capacity(4096);
    let mut seq = 0u32;

    let _hello = read_next_envelope(&mut tls, &mut buf).await;
    write_frame(
        &mut tls,
        &mut seq,
        &BodyLinkMessage::HelloAck(HelloAck {
            protocol_major: 1,
            protocol_minor: 0,
            server_id: "liva-raw-t4".into(),
            heartbeat_interval_ms: 5000,
            max_payload_bytes: 262_144,
            capabilities: vec![CUP_MCP_CAPABILITY.into()],
        }),
    )
    .await;

    // 1. JSON vỡ cú pháp -> -32700
    seq += 1;
    let bad_json_raw = RawFrame::new(FrameType::McpMessage, seq, Bytes::from_static(b"{not-json"))
        .encode()
        .unwrap();
    tls.write_all(&bad_json_raw).await.unwrap();
    tls.flush().await.unwrap();
    let r1 = read_next_mcp_payload(&mut tls, &mut buf).await;
    assert_eq!(r1["error"]["code"], -32700);

    // 2. Batch array -> -32600
    seq += 1;
    let batch_raw = RawFrame::new(
        FrameType::McpMessage,
        seq,
        Bytes::from_static(br#"[{"jsonrpc":"2.0","id":"1","method":"ping"}]"#),
    )
    .encode()
    .unwrap();
    tls.write_all(&batch_raw).await.unwrap();
    tls.flush().await.unwrap();
    let r2 = read_next_mcp_payload(&mut tls, &mut buf).await;
    assert_eq!(r2["error"]["code"], -32600);

    // 3. Method lạ -> -32601
    write_frame(
        &mut tls,
        &mut seq,
        &BodyLinkMessage::McpMessage(McpMessage {
            payload: json!({ "jsonrpc": "2.0", "id": "m-bad", "method": "resources/read" }),
        }),
    )
    .await;
    let r3 = read_next_mcp_payload(&mut tls, &mut buf).await;
    assert_eq!(r3["id"], "m-bad");
    assert_eq!(r3["error"]["code"], -32601);

    // 4. Tool lạ -> -32601
    write_frame(
        &mut tls,
        &mut seq,
        &BodyLinkMessage::McpMessage(McpMessage {
            payload: json!({
                "jsonrpc": "2.0",
                "id": "t-bad",
                "method": "tools/call",
                "params": { "name": "write_markdown", "arguments": {} }
            }),
        }),
    )
    .await;
    let r4 = read_next_mcp_payload(&mut tls, &mut buf).await;
    assert_eq!(r4["id"], "t-bad");
    assert_eq!(r4["error"]["code"], -32601);

    // 5. cup_take_photo bị tắt cứng ở v1 -> -32601 TOOL_DISABLED_IN_V1
    write_frame(
        &mut tls,
        &mut seq,
        &BodyLinkMessage::McpMessage(McpMessage {
            payload: json!({
                "jsonrpc": "2.0",
                "id": "cam-v1",
                "method": "tools/call",
                "params": { "name": "cup_take_photo", "arguments": {} }
            }),
        }),
    )
    .await;
    let r5 = read_next_mcp_payload(&mut tls, &mut buf).await;
    assert_eq!(r5["id"], "cam-v1");
    assert_eq!(r5["error"]["code"], -32601);
    assert!(
        r5["error"]["message"]
            .as_str()
            .unwrap()
            .contains("TOOL_DISABLED_IN_V1")
    );

    bridge.shutdown().await;
}

#[tokio::test]
async fn t5_in_flight_cap_16_and_timeout() {
    // Mock WLED giữ đúng 16 lời gọi đồng thời qua Barrier(17)
    let listener = TcpListener::bind(loopback_ephemeral()).await.unwrap();
    let wled_addr = listener.local_addr().unwrap();
    let entered = Arc::new(AtomicUsize::new(0));
    let gate = Arc::new(Barrier::new(MAX_CUP_MCP_IN_FLIGHT + 1));

    let srv_entered = Arc::clone(&entered);
    let srv_gate = Arc::clone(&gate);
    let wled_task = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let e = Arc::clone(&srv_entered);
            let g = Arc::clone(&srv_gate);
            tokio::spawn(async move {
                let _ = read_http_request_body(&mut sock).await;
                let idx = e.fetch_add(1, Ordering::SeqCst);
                if idx < MAX_CUP_MCP_IN_FLIGHT {
                    g.wait().await;
                }
                let b = r#"{"ok":true}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    b.len(),
                    b
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });

    let (_tmp, bridge, sim, _ws_silent) = start_paired_with_sim(McpServerConfig {
        wled: Some(WledConfig {
            base_url: format!("http://127.0.0.1:{}", wled_addr.port()),
            timeout: Duration::from_secs(5),
            max_brightness: 128,
            allow_loopback_for_test: true,
        }),
        ui_expression_timeout: Duration::from_millis(200),
        ..McpServerConfig::default()
    })
    .await;

    let sim_arc = Arc::new(sim);
    let mut handles = Vec::new();
    for i in 0..MAX_CUP_MCP_IN_FLIGHT {
        let s = Arc::clone(&sim_arc);
        handles.push(tokio::spawn(async move {
            s.call_mcp(
                &format!("inflight-{i}"),
                "tools/call",
                Some(json!({
                    "name": "cup_set_led",
                    "arguments": { "on": true }
                })),
                Duration::from_secs(5),
            )
            .await
        }));
    }

    // Đợi đúng 16 task vào barrier
    timeout(Duration::from_secs(3), async {
        while entered.load(Ordering::SeqCst) < MAX_CUP_MCP_IN_FLIGHT {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("16 task phải tới barrier");

    // Lời gọi thứ 17 bị từ chối ngay tức thì bằng -32001 CUP_MCP_BUSY
    let busy = sim_arc
        .call_mcp(
            "inflight-17",
            "tools/call",
            Some(json!({
                "name": "cup_set_led",
                "arguments": { "on": true }
            })),
            Duration::from_secs(2),
        )
        .await
        .expect("call 17 receives CUP_MCP_BUSY");
    assert_eq!(busy["error"]["code"], -32001);
    assert!(
        busy["error"]["message"]
            .as_str()
            .unwrap()
            .contains("CUP_MCP_BUSY")
    );

    // Mở barrier cho 16 request hoàn tất
    gate.wait().await;
    for h in handles {
        let r = h.await.unwrap().expect("in-flight ok");
        assert_eq!(r["result"]["isError"], false, "unexpected result: {r}");
    }

    // Kiểm tra timeout nhanh khi WS im lặng (200ms < 1s) và nhả permit
    let t0 = Instant::now();
    let timed_out = sim_arc
        .call_mcp(
            "expr-timeout",
            "tools/call",
            Some(json!({
                "name": "cup_set_expression",
                "arguments": { "emotion": "relaxed" }
            })),
            Duration::from_secs(2),
        )
        .await
        .unwrap();
    assert_eq!(timed_out["error"]["code"], -32004);
    assert!(t0.elapsed() < Duration::from_secs(1));

    // Sau timeout permit đã nhả -> gọi tiếp WLED thành công
    let after = sim_arc
        .call_mcp(
            "after-timeout",
            "tools/call",
            Some(json!({
                "name": "cup_set_led",
                "arguments": { "on": false }
            })),
            Duration::from_secs(3),
        )
        .await
        .unwrap();
    assert_eq!(after["result"]["isError"], false);

    wled_task.abort();
    if let Ok(sim_owned) = Arc::try_unwrap(sim_arc) {
        sim_owned.shutdown();
    }
    bridge.shutdown().await;
}

#[tokio::test]
async fn t6_gd5_camera_privacy_sequence_and_limits() {
    // 1. Khi shutter_closed = true -> -32003 ngay
    let (_tmp1, bridge1, sim1, _ws1) = start_paired_with_sim(McpServerConfig {
        camera_tool_enabled: true,
        shutter_closed: true,
        ..McpServerConfig::default()
    })
    .await;
    let shutter_err = sim1
        .call_mcp(
            "cam-shutter",
            "tools/call",
            Some(json!({ "name": "cup_take_photo", "arguments": {} })),
            Duration::from_secs(2),
        )
        .await
        .unwrap();
    assert_eq!(shutter_err["error"]["code"], -32003);
    sim1.shutdown();
    bridge1.shutdown().await;

    // 2. Mở cờ GĐ5 + shutter_closed = false -> kiểm thứ tự WLED alert -> camera_notice -> capture -> cleanup
    let listener = TcpListener::bind(loopback_ephemeral()).await.unwrap();
    let wled_addr = listener.local_addr().unwrap();
    let wled_events = Arc::new(Mutex::new(Vec::<String>::new()));
    let srv_events = Arc::clone(&wled_events);
    let wled_task = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            if let Some(body) = read_http_request_body(&mut sock).await {
                srv_events.lock().await.push(body);
            }
            let b = r#"{"ok":true}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                b.len(),
                b
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        }
    });

    let (_tmp2, bridge2, sim2, mut ws2) = start_paired_with_sim(McpServerConfig {
        wled: Some(WledConfig {
            base_url: format!("http://127.0.0.1:{}", wled_addr.port()),
            timeout: Duration::from_secs(2),
            max_brightness: 128,
            allow_loopback_for_test: true,
        }),
        camera_tool_enabled: true,
        shutter_closed: false,
        photo_pre_notice_delay: Duration::from_millis(80),
        photo_cooldown: Duration::from_secs(10),
        ..McpServerConfig::default()
    })
    .await;

    let ui_events = Arc::new(Mutex::new(Vec::<(String, Instant)>::new()));
    let ui_ev_clone = Arc::clone(&ui_events);
    let ws_task = tokio::spawn(async move {
        let mut capture_count = 0usize;
        while let Some(Ok(msg)) = ws2.next().await {
            let Message::Text(txt) = msg else {
                continue;
            };
            let Ok(ev) = serde_json::from_str::<BridgeControlEvent>(&txt) else {
                continue;
            };
            if let BridgeControlEvent::McpUiRequest {
                req_id,
                action,
                params,
            } = ev
            {
                let label = format!(
                    "{action}:{}",
                    params.as_ref().map(|v| v.to_string()).unwrap_or_default()
                );
                ui_ev_clone.lock().await.push((label, Instant::now()));
                let resp = if action == "capture_frame" {
                    capture_count += 1;
                    if capture_count == 1 {
                        // Lượt 1: vượt trần 180 KiB -> -32002
                        ClientControlCommand::McpUiResponse {
                            req_id,
                            ok: true,
                            result: Some(json!({
                                "data": "QUJD",
                                "bytes": 200_000,
                                "width": 640,
                                "height": 480
                            })),
                            error: None,
                            error_code: None,
                        }
                    } else {
                        ClientControlCommand::McpUiResponse {
                            req_id,
                            ok: true,
                            result: Some(json!({
                                "data": "dGVzdC1qcGVn",
                                "bytes": 9,
                                "width": 640,
                                "height": 480
                            })),
                            error: None,
                            error_code: None,
                        }
                    }
                } else {
                    ClientControlCommand::McpUiResponse {
                        req_id,
                        ok: true,
                        result: Some(json!({ "ok": true })),
                        error: None,
                        error_code: None,
                    }
                };
                ws2.send(Message::Text(serde_json::to_string(&resp).unwrap()))
                    .await
                    .unwrap();
            }
        }
    });

    // Lượt 1: vượt trần 180 KiB -> -32002 nhưng vẫn bật/tắt cảnh báo sạch sẽ
    let too_big = sim2
        .call_mcp(
            "cam-big",
            "tools/call",
            Some(json!({ "name": "cup_take_photo", "arguments": {} })),
            Duration::from_secs(3),
        )
        .await
        .unwrap();
    assert_eq!(too_big["error"]["code"], -32002);

    // Lượt 2: hợp lệ -> nhận Image + Text và kích hoạt cooldown
    let ok_cam = sim2
        .call_mcp(
            "cam-ok",
            "tools/call",
            Some(json!({ "name": "cup_take_photo", "arguments": { "max_width": 480, "quality": 70 } })),
            Duration::from_secs(3),
        )
        .await
        .unwrap();
    assert_eq!(ok_cam["result"]["isError"], false);
    assert_eq!(ok_cam["result"]["content"][0]["type"], "image");
    assert_eq!(ok_cam["result"]["content"][0]["mimeType"], "image/jpeg");
    assert_eq!(ok_cam["result"]["content"][0]["data"], "dGVzdC1qcGVn");

    // Kiểm tra thứ tự thông báo UI >= 80ms trước capture
    let log = ui_events.lock().await;
    assert!(log.len() >= 6, "phải ghi đủ chuỗi notice->capture->hide");
    assert!(log[0].0.contains("camera_notice") && log[0].0.contains(r#""visible":true"#));
    assert!(log[1].0.starts_with("capture_frame:"));
    assert!(log[1].1.duration_since(log[0].1) >= Duration::from_millis(75));
    assert!(log[2].0.contains("camera_notice") && log[2].0.contains(r#""visible":false"#));
    drop(log);

    // Kiểm tra WLED bật -> tắt cho cả 2 lượt
    let wled_log = wled_events.lock().await;
    assert_eq!(wled_log.len(), 4);
    assert!(wled_log[0].contains(r#""on":true"#));
    assert!(wled_log[1].contains(r#""on":false"#));
    drop(wled_log);

    // Lượt 3: gọi ngay trong cooldown -> -32001 CAMERA_COOLDOWN
    let cd = sim2
        .call_mcp(
            "cam-cd",
            "tools/call",
            Some(json!({ "name": "cup_take_photo", "arguments": {} })),
            Duration::from_secs(2),
        )
        .await
        .unwrap();
    assert_eq!(cd["error"]["code"], -32001);

    ws_task.abort();
    wled_task.abort();
    sim2.shutdown();
    bridge2.shutdown().await;
}
