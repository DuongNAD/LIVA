//! Kiểm thử tích hợp & bảo mật cho nút tắt mic phần mềm GPIO trên `liva-cup-bridge` (M34 `CUP-MUTE-BUTTON`).
//!
//! Xác minh đủ 5 yêu cầu DONE WHEN phía cầu nối:
//! 1. Bấm nút giả -> tắt mic -> 0 khung `MIC_IN` vượt qua cầu nối lên upstream TLS (trong khi `PRESENCE` vẫn qua);
//!    bấm lại -> `MIC_IN` chuyển lại bình thường; MCP `cup_get_status` phản ánh đúng `mic_muted`.
//! 2. Chống dội: hai lần đổi trạng thái trong 10 ms (< `DEFAULT_MUTE_DEBOUNCE`) chỉ tính là một lần bấm.
//! 3. Lưu trạng thái `0600` trong `state_dir` và giữ nguyên sau khi khởi động lại cầu nối.
//! 4. Lỗi đọc GPIO giữ nguyên trạng thái hiện hành, không tự bật mic.
//! 5. Cập nhật trạng thái LED WLED riêng (`muted`) khi tắt mic và khôi phục `idle` khi mở lại.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use bytes::BytesMut;
use futures_util::{SinkExt, StreamExt};
use liva_body_link::{
    BodyLinkMessage, CAPABILITY_MIC_STATUS, ClientCertPolicy, ErrorCode, ErrorPayload, HelloAck,
    IdentityRole, McpMessage, MicIn, MicStatusPayload, PresencePayload, PresenceSource,
    PresenceState, SelfSignedIdentity, build_server_config, decode_envelope, encode_envelope,
};
use liva_cup_bridge::{
    BridgeConfig, BridgeControlEvent, BridgeHandle, BridgeServer, ConnectionState,
    DEFAULT_MUTE_DEBOUNCE, McpServerConfig, MockMuteButtonHandle, PairedServerRecord, WS_PATH,
    WledConfig,
};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, mpsc};
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::client_async_with_config;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::client::{Request, generate_key};
use zeroize::Zeroizing;

fn loopback_ephemeral() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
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
        panic!("WS đóng trước khi nhận BridgeControlEvent mong đợi");
    })
    .await
    .expect("timeout chờ BridgeControlEvent")
}

/// Máy chủ TLS 1.3 Body Link giả lập cho phép đếm chính xác khung `MIC_IN`, `PRESENCE`
/// và gửi yêu cầu MCP `cup_get_status` tới `liva-cup-bridge`.
struct SpyUpstreamServer {
    addr: SocketAddr,
    server_id: SelfSignedIdentity,
    mic_count: Arc<AtomicUsize>,
    presence_count: Arc<AtomicUsize>,
    presence_rx: Mutex<mpsc::Receiver<()>>,
    mic_status_rx: Mutex<mpsc::Receiver<MicStatusPayload>>,
    unexpected_mic_status_count: Arc<AtomicUsize>,
    session_count: Arc<AtomicUsize>,
    mcp_req_tx: mpsc::Sender<Value>,
    mcp_resp_rx: Mutex<mpsc::Receiver<Value>>,
    task: tokio::task::JoinHandle<()>,
}

impl SpyUpstreamServer {
    async fn start() -> Self {
        Self::start_with_mode(false, false).await
    }

    async fn start_with_mode(advertise_mic_status: bool, reject_mic_status: bool) -> Self {
        let server_id = SelfSignedIdentity::generate("spy-liva-m34", IdentityRole::Server)
            .expect("generate server id");
        let server_cfg =
            build_server_config(&server_id, ClientCertPolicy::AnySelfSignedWithKeyProof)
                .expect("build server tls cfg");
        let acceptor = TlsAcceptor::from(server_cfg);
        let listener = TcpListener::bind(loopback_ephemeral())
            .await
            .expect("bind spy upstream");
        let addr = listener.local_addr().expect("spy addr");

        let mic_count = Arc::new(AtomicUsize::new(0));
        let presence_count = Arc::new(AtomicUsize::new(0));
        let unexpected_mic_status_count = Arc::new(AtomicUsize::new(0));
        let session_count = Arc::new(AtomicUsize::new(0));
        let (presence_tx, presence_rx) = mpsc::channel(32);
        let (mic_status_tx, mic_status_rx) = mpsc::channel(32);
        let (mcp_req_tx, mut mcp_req_rx) = mpsc::channel::<Value>(16);
        let (mcp_resp_tx, mcp_resp_rx) = mpsc::channel::<Value>(16);

        let mic_c = Arc::clone(&mic_count);
        let pres_c = Arc::clone(&presence_count);
        let unexp_c = Arc::clone(&unexpected_mic_status_count);
        let sess_c = Arc::clone(&session_count);
        let task = tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let Ok(tls) = acceptor.accept(tcp).await else {
                    continue;
                };
                sess_c.fetch_add(1, Ordering::SeqCst);
                let (mut rd, mut wr) = tokio::io::split(tls);
                let mut buf = BytesMut::with_capacity(8192);
                let mut out_seq: u32 = 1;

                // Đọc HELLO và trả HELLO_ACK
                let mut got_hello = false;
                loop {
                    let n = match rd.read_buf(&mut buf).await {
                        Ok(n) if n > 0 => n,
                        _ => break,
                    };
                    let _ = n;
                    if let Ok(Some(env)) = decode_envelope(&mut buf)
                        && matches!(env.message, BodyLinkMessage::Hello(_))
                    {
                        let mut capabilities = vec!["mic_in".into(), "mcp_2024_11_05".into()];
                        if advertise_mic_status {
                            capabilities.push(CAPABILITY_MIC_STATUS.into());
                        }
                        let ack = BodyLinkMessage::HelloAck(HelloAck {
                            protocol_major: 1,
                            protocol_minor: 0,
                            server_id: "spy-liva".to_string(),
                            heartbeat_interval_ms: 5_000,
                            max_payload_bytes: 262_144,
                            capabilities,
                        });
                        let raw = encode_envelope(out_seq, &ack).expect("encode ack");
                        out_seq += 1;
                        if wr.write_all(&raw).await.is_ok() && wr.flush().await.is_ok() {
                            got_hello = true;
                        }
                        break;
                    }
                }
                if !got_hello {
                    continue;
                }

                let mut close_due_to_unknown = false;
                loop {
                    tokio::select! {
                        Some(req_val) = mcp_req_rx.recv() => {
                            let msg = BodyLinkMessage::McpMessage(McpMessage {
                                payload: req_val,
                            });
                            let raw = encode_envelope(out_seq, &msg).expect("encode mcp req");
                            out_seq += 1;
                            if wr.write_all(&raw).await.is_err() || wr.flush().await.is_err() {
                                break;
                            }
                        }
                        read_res = rd.read_buf(&mut buf) => {
                            match read_res {
                                Ok(0) | Err(_) => break,
                                Ok(_) => {
                                    while let Ok(Some(env)) = decode_envelope(&mut buf) {
                                        match env.message {
                                            BodyLinkMessage::MicIn(_) => {
                                                mic_c.fetch_add(1, Ordering::SeqCst);
                                            }
                                            BodyLinkMessage::Presence(_) => {
                                                pres_c.fetch_add(1, Ordering::SeqCst);
                                                let _ = presence_tx.try_send(());
                                            }
                                            BodyLinkMessage::MicStatus(ms) => {
                                                if reject_mic_status {
                                                    // Giả lập lõi cũ chưa biết opcode 0x22: trả lỗi & ngắt kết nối ngay
                                                    unexp_c.fetch_add(1, Ordering::SeqCst);
                                                    let err_msg = BodyLinkMessage::Error(ErrorPayload {
                                                        code: ErrorCode::ErrInvalidFrame,
                                                        message: "opcode 0x22 chưa được lõi cũ hỗ trợ".to_string(),
                                                        fatal: true,
                                                        ref_seq_id: Some(env.seq_id),
                                                    });
                                                    if let Ok(raw) = encode_envelope(out_seq, &err_msg) {
                                                        out_seq += 1;
                                                        let _ = wr.write_all(&raw).await;
                                                        let _ = wr.flush().await;
                                                    }
                                                    close_due_to_unknown = true;
                                                    break;
                                                }
                                                let _ = mic_status_tx.try_send(ms);
                                            }
                                            BodyLinkMessage::Ping(hb) => {
                                                let pong = BodyLinkMessage::Pong(hb);
                                                let raw = encode_envelope(out_seq, &pong).unwrap();
                                                out_seq += 1;
                                                let _ = wr.write_all(&raw).await;
                                                let _ = wr.flush().await;
                                            }
                                            BodyLinkMessage::McpMessage(m) => {
                                                let _ = mcp_resp_tx.send(m.payload).await;
                                            }
                                            _ => {}
                                        }
                                    }
                                    if close_due_to_unknown {
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        });

        Self {
            addr,
            server_id,
            mic_count,
            presence_count,
            presence_rx: Mutex::new(presence_rx),
            mic_status_rx: Mutex::new(mic_status_rx),
            unexpected_mic_status_count,
            session_count,
            mcp_req_tx,
            mcp_resp_rx: Mutex::new(mcp_resp_rx),
            task,
        }
    }

    fn mic_frames_received(&self) -> usize {
        self.mic_count.load(Ordering::SeqCst)
    }

    fn presence_frames_received(&self) -> usize {
        self.presence_count.load(Ordering::SeqCst)
    }

    async fn wait_presence_sentinel(&self) {
        let mut rx = self.presence_rx.lock().await;
        timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("timeout chờ khung PRESENCE sentinel tại upstream")
            .expect("kênh presence đóng");
    }

    async fn call_mcp_get_status(&self, req_id: &str) -> Value {
        self.mcp_req_tx
            .send(json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "method": "tools/call",
                "params": {
                    "name": "cup_get_status",
                    "arguments": {}
                }
            }))
            .await
            .expect("send mcp request");
        let mut rx = self.mcp_resp_rx.lock().await;
        let resp = timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("timeout chờ MCP response")
            .expect("mcp resp channel closed");
        let text = resp["result"]["content"][0]["text"]
            .as_str()
            .expect("cup_get_status phải trả JSON text");
        serde_json::from_str::<Value>(text).expect("parse cup_get_status payload")
    }
}

impl Drop for SpyUpstreamServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn seed_paired_store(state_dir: &std::path::Path, spy: &SpyUpstreamServer) {
    let store = liva_cup_bridge::BridgeStore::new(state_dir.to_path_buf());
    let _ = store
        .load_or_generate_identity("cup-m34-test")
        .expect("gen cup id");
    let rec = PairedServerRecord {
        host: "127.0.0.1".to_string(),
        port: spy.addr.port(),
        server_fp: spy.server_id.fingerprint(),
        server_fp_hex: spy.server_id.fingerprint_hex(),
        device_id: "cup-m34-dev".to_string(),
        auth_token: Zeroizing::new("test-auth-token-m34".to_string()),
    };
    store.save_paired_server(&rec).expect("seed paired server");
}

async fn send_mic_frame(ws: &mut tokio_tungstenite::WebSocketStream<TcpStream>, seq_id: u32) {
    let raw = encode_envelope(
        seq_id,
        &BodyLinkMessage::MicIn(MicIn {
            timestamp_ms: u64::from(seq_id) * 20,
            samples: vec![120, -120, 240, -240],
        }),
    )
    .expect("encode mic_in");
    ws.send(Message::Binary(raw.to_vec()))
        .await
        .expect("send mic_in ws");
}

async fn send_presence_sentinel(
    ws: &mut tokio_tungstenite::WebSocketStream<TcpStream>,
    seq_id: u32,
) {
    let raw = encode_envelope(
        seq_id,
        &BodyLinkMessage::Presence(PresencePayload {
            state: PresenceState::Present,
            source: PresenceSource::Vision,
            confidence: Some(0.95),
            timestamp_ms: u64::from(seq_id) * 20,
        }),
    )
    .expect("encode presence");
    ws.send(Message::Binary(raw.to_vec()))
        .await
        .expect("send presence ws");
}

async fn start_paired_bridge(
    state_dir: &std::path::Path,
    button_reader: Option<Box<dyn liva_cup_bridge::MuteButtonReader>>,
    wled: Option<WledConfig>,
) -> BridgeHandle {
    let cfg = BridgeConfig {
        ws_bind: loopback_ephemeral(),
        state_dir: state_dir.to_path_buf(),
        max_clients: 4,
        device_name: "cup-m34".to_string(),
        initial_backoff: Duration::from_millis(250),
        max_backoff: Duration::from_millis(1000),
        mcp: McpServerConfig {
            wled,
            ..McpServerConfig::default()
        },
        mute_debounce: DEFAULT_MUTE_DEBOUNCE,
        ..BridgeConfig::default()
    };
    BridgeServer::start_with_mute_button(cfg, button_reader)
        .await
        .expect("start BridgeServer")
}

#[tokio::test]
async fn mute_button_press_blocks_all_mic_frames_to_upstream_and_unmute_restores_relay() {
    let state_dir = tempfile::tempdir().expect("tempdir");
    let spy = SpyUpstreamServer::start().await;
    seed_paired_store(state_dir.path(), &spy);

    let (reader, button) = MockMuteButtonHandle::channel();
    let bridge = start_paired_bridge(state_dir.path(), Some(Box::new(reader)), None).await;
    let mut ws = connect_ws(bridge.local_addr(), bridge.session_token()).await;

    recv_control_until(&mut ws, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                connection: ConnectionState::Connected,
                paired: true,
                mic_muted: false,
                ..
            }
        )
    })
    .await;

    // 1. Khi mic mở: gửi 2 khung MIC_IN + sentinel PRESENCE -> cả 2 khung MIC_IN phải tới upstream
    send_mic_frame(&mut ws, 1).await;
    send_mic_frame(&mut ws, 2).await;
    send_presence_sentinel(&mut ws, 3).await;
    spy.wait_presence_sentinel().await;
    assert_eq!(spy.mic_frames_received(), 2);

    let status_before = spy.call_mcp_get_status("st-1").await;
    assert_eq!(status_before["mic_muted"], json!(false));

    // 2. Bấm nút tắt mic -> WS nhận Status { mic_muted: true }, cầu nối chặn 100% khung MIC_IN
    let t0 = Instant::now();
    button.press_at(t0);
    recv_control_until(&mut ws, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                mic_muted: true,
                ..
            }
        )
    })
    .await;
    assert!(bridge.is_mic_muted());

    for seq in 10..15 {
        send_mic_frame(&mut ws, seq).await;
    }
    send_presence_sentinel(&mut ws, 15).await;
    spy.wait_presence_sentinel().await;
    assert_eq!(
        spy.presence_frames_received(),
        2,
        "khung PRESENCE không phải mic vẫn phải đi qua bình thường khi mic tắt"
    );
    assert_eq!(
        spy.mic_frames_received(),
        2,
        "khi mic tắt, số khung MIC_IN mới chuyển lên upstream phải bằng 0"
    );

    let status_muted = spy.call_mcp_get_status("st-2").await;
    assert_eq!(status_muted["mic_muted"], json!(true));

    // 3. Bấm lại sau khoảng chống dội -> mic mở lại, khung MIC_IN đi qua bình thường
    button.press_at(t0 + DEFAULT_MUTE_DEBOUNCE + Duration::from_millis(10));
    recv_control_until(&mut ws, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                mic_muted: false,
                ..
            }
        )
    })
    .await;
    assert!(!bridge.is_mic_muted());

    send_mic_frame(&mut ws, 20).await;
    send_mic_frame(&mut ws, 21).await;
    send_presence_sentinel(&mut ws, 22).await;
    spy.wait_presence_sentinel().await;
    assert_eq!(
        spy.mic_frames_received(),
        4,
        "sau khi bấm mở lại mic, khung MIC_IN phải chuyển lên upstream bình thường"
    );

    let status_after = spy.call_mcp_get_status("st-3").await;
    assert_eq!(status_after["mic_muted"], json!(false));

    bridge.shutdown().await;
}

#[tokio::test]
async fn mute_button_debounces_two_changes_within_10ms_as_single_toggle() {
    let state_dir = tempfile::tempdir().expect("tempdir");
    let (reader, button) = MockMuteButtonHandle::channel();
    let bridge = start_paired_bridge(state_dir.path(), Some(Box::new(reader)), None).await;
    let mut ws = connect_ws(bridge.local_addr(), bridge.session_token()).await;

    recv_control_until(&mut ws, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                mic_muted: false,
                ..
            }
        )
    })
    .await;

    let t0 = Instant::now();
    // Hai lần bấm chỉ cách nhau 10 ms (< 40 ms): chỉ tính là MỘT lần chuyển sang mic_muted = true.
    button.press_at(t0);
    button.release_at(t0 + Duration::from_millis(5));
    button.press_at(t0 + Duration::from_millis(10));

    recv_control_until(&mut ws, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                mic_muted: true,
                ..
            }
        )
    })
    .await;

    // Xác nhận không có event lật ngược về mic_muted: false từ xung dội 10 ms.
    let spurious = timeout(Duration::from_millis(120), async {
        while let Some(Ok(Message::Text(txt))) = ws.next().await {
            if let Ok(BridgeControlEvent::Status {
                mic_muted: false, ..
            }) = serde_json::from_str::<BridgeControlEvent>(&txt)
            {
                return true;
            }
        }
        false
    })
    .await;
    assert!(
        spurious.is_err(),
        "xung dội 10 ms không được lật trạng thái mic trở lại false"
    );
    assert!(bridge.is_mic_muted());

    // Bấm lần tiếp theo sau >= DEFAULT_MUTE_DEBOUNCE -> mở lại bình thường
    button.press_at(t0 + DEFAULT_MUTE_DEBOUNCE);
    recv_control_until(&mut ws, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                mic_muted: false,
                ..
            }
        )
    })
    .await;
    assert!(!bridge.is_mic_muted());

    bridge.shutdown().await;
}

#[tokio::test]
async fn mute_state_persists_with_0600_across_bridge_restart() {
    let state_dir = tempfile::tempdir().expect("tempdir");
    let spy = SpyUpstreamServer::start().await;
    seed_paired_store(state_dir.path(), &spy);

    // Phiên 1: bấm tắt mic rồi dừng cầu nối
    {
        let (reader, button) = MockMuteButtonHandle::channel();
        let bridge1 = start_paired_bridge(state_dir.path(), Some(Box::new(reader)), None).await;
        let mut ws1 = connect_ws(bridge1.local_addr(), bridge1.session_token()).await;
        recv_control_until(&mut ws1, |ev| {
            matches!(
                ev,
                BridgeControlEvent::Status {
                    connection: ConnectionState::Connected,
                    mic_muted: false,
                    ..
                }
            )
        })
        .await;

        button.press();
        recv_control_until(&mut ws1, |ev| {
            matches!(
                ev,
                BridgeControlEvent::Status {
                    mic_muted: true,
                    ..
                }
            )
        })
        .await;
        assert!(bridge1.is_mic_muted());

        let state_file = state_dir.path().join("mic_mute_state.json");
        assert!(state_file.exists(), "phải tạo mic_mute_state.json");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&state_file)
                .expect("meta")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600, "mic_mute_state.json phải có quyền 0600");
        }

        bridge1.shutdown().await;
    }

    // Phiên 2: khởi động lại từ đúng state_dir -> vẫn giữ mic_muted = true và vẫn chặn MIC_IN
    let bridge2 = start_paired_bridge(state_dir.path(), None, None).await;
    assert!(
        bridge2.is_mic_muted(),
        "trạng thái tắt mic phải còn sau khi khởi động lại"
    );

    let mut ws2 = connect_ws(bridge2.local_addr(), bridge2.session_token()).await;
    recv_control_until(&mut ws2, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                connection: ConnectionState::Connected,
                mic_muted: true,
                ..
            }
        )
    })
    .await;

    send_mic_frame(&mut ws2, 100).await;
    send_mic_frame(&mut ws2, 101).await;
    send_presence_sentinel(&mut ws2, 102).await;
    spy.wait_presence_sentinel().await;
    assert_eq!(
        spy.mic_frames_received(),
        0,
        "sau khởi động lại với trạng thái mic tắt, 0 khung MIC_IN được phép lên upstream"
    );

    bridge2.shutdown().await;
}

#[tokio::test]
async fn gpio_read_error_preserves_state_and_never_auto_unmutes() {
    let state_dir = tempfile::tempdir().expect("tempdir");
    let spy = SpyUpstreamServer::start().await;
    seed_paired_store(state_dir.path(), &spy);

    let (reader, button) = MockMuteButtonHandle::channel();
    let bridge = start_paired_bridge(state_dir.path(), Some(Box::new(reader)), None).await;
    let mut ws = connect_ws(bridge.local_addr(), bridge.session_token()).await;
    recv_control_until(&mut ws, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                connection: ConnectionState::Connected,
                mic_muted: false,
                ..
            }
        )
    })
    .await;

    // Lỗi GPIO lúc đang mở mic -> vẫn giữ false
    button.inject_error("EIO: lỗi đọc tạm thời khi mic mở");
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(!bridge.is_mic_muted());

    // Bấm tắt mic
    button.press();
    recv_control_until(&mut ws, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                mic_muted: true,
                ..
            }
        )
    })
    .await;

    // Tiêm liên tiếp lỗi đọc GPIO -> tuyệt đối KHÔNG tự bật mic, vẫn chặn MIC_IN
    button.inject_error("EIO: lỗi đọc GPIO 1");
    button.inject_error("ENODEV: lỗi đọc GPIO 2");
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        bridge.is_mic_muted(),
        "lỗi đọc GPIO không bao giờ được tự bật lại mic"
    );

    send_mic_frame(&mut ws, 50).await;
    send_presence_sentinel(&mut ws, 51).await;
    spy.wait_presence_sentinel().await;
    assert_eq!(spy.mic_frames_received(), 0);

    bridge.shutdown().await;
}

#[tokio::test]
async fn mute_button_updates_wled_with_dedicated_muted_preset_and_restores_idle() {
    let wled_listener = TcpListener::bind(loopback_ephemeral())
        .await
        .expect("bind mock wled");
    let wled_addr = wled_listener.local_addr().unwrap();
    let (wled_tx, mut wled_rx) = mpsc::channel::<Value>(8);

    let wled_task = tokio::spawn(async move {
        while let Ok((mut sock, _)) = wled_listener.accept().await {
            let mut raw = Vec::new();
            let mut tmp = [0u8; 2048];
            let mut body_json: Option<Value> = None;
            loop {
                let n = sock.read(&mut tmp).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&tmp[..n]);
                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&raw[..pos]);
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
                    if raw.len() >= pos + 4 + cl {
                        if let Ok(v) = serde_json::from_slice::<Value>(&raw[pos + 4..pos + 4 + cl])
                        {
                            body_json = Some(v);
                        }
                        break;
                    }
                }
            }
            let resp = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}";
            let _ = sock.write_all(resp.as_bytes()).await;
            if let Some(v) = body_json {
                let _ = wled_tx.send(v).await;
            }
        }
    });

    let state_dir = tempfile::tempdir().expect("tempdir");
    let (reader, button) = MockMuteButtonHandle::channel();
    let wled_cfg = WledConfig {
        base_url: format!("http://127.0.0.1:{}", wled_addr.port()),
        timeout: Duration::from_secs(2),
        max_brightness: 128,
        allow_loopback_for_test: true,
    };
    let bridge =
        start_paired_bridge(state_dir.path(), Some(Box::new(reader)), Some(wled_cfg)).await;

    let t0 = Instant::now();
    // Bấm tắt mic -> WLED nhận trạng thái đỏ tĩnh riêng của mic tắt
    button.press_at(t0);
    let muted_payload = timeout(Duration::from_secs(3), wled_rx.recv())
        .await
        .expect("timeout chờ POST /json/state khi tắt mic")
        .expect("wled payload");
    assert_eq!(muted_payload["on"], json!(true));
    assert_eq!(muted_payload["bri"], json!(96));
    assert_eq!(muted_payload["seg"][0]["col"], json!([[220, 20, 40]]));
    assert_eq!(muted_payload["seg"][0]["fx"], json!(0));

    // Bấm mở lại mic -> WLED trở về preset idle
    button.press_at(t0 + DEFAULT_MUTE_DEBOUNCE + Duration::from_millis(10));
    let unmuted_payload = timeout(Duration::from_secs(3), wled_rx.recv())
        .await
        .expect("timeout chờ POST /json/state khi mở lại mic")
        .expect("wled payload");
    assert_eq!(unmuted_payload["on"], json!(true));
    assert_eq!(unmuted_payload["seg"][0]["col"], json!([[110, 180, 255]]));
    assert_eq!(unmuted_payload["seg"][0]["fx"], json!(2));

    bridge.shutdown().await;
    wled_task.abort();
}

#[tokio::test]
async fn m38_new_bridge_sends_initial_and_toggled_mic_status_to_new_core() {
    let spy = SpyUpstreamServer::start_with_mode(true, false).await;
    let state_dir = tempfile::tempdir().expect("tempdir");
    seed_paired_store(state_dir.path(), &spy);

    let (reader, button) = MockMuteButtonHandle::channel();
    let bridge = start_paired_bridge(state_dir.path(), Some(Box::new(reader)), None).await;

    // 1. Ngay sau HELLO_ACK: cầu nối PHẢI gửi 1 khung MIC_STATUS ban đầu (muted=false, seq=1)
    let first = timeout(Duration::from_secs(5), async {
        spy.mic_status_rx.lock().await.recv().await
    })
    .await
    .expect("timeout chờ MIC_STATUS ban đầu")
    .expect("mic_status ban đầu");
    assert_eq!(
        first,
        MicStatusPayload {
            mic_muted: false,
            seq: 1,
        }
    );

    // 2. Bấm nút tắt mic -> gửi MIC_STATUS (muted=true, seq=2)
    let t0 = Instant::now();
    button.press_at(t0);
    let second = timeout(Duration::from_secs(5), async {
        spy.mic_status_rx.lock().await.recv().await
    })
    .await
    .expect("timeout chờ MIC_STATUS sau khi bấm tắt mic")
    .expect("mic_status lần 2");
    assert_eq!(
        second,
        MicStatusPayload {
            mic_muted: true,
            seq: 2,
        }
    );

    // 3. Bấm mở lại mic sau ngưỡng debounce -> gửi MIC_STATUS (muted=false, seq=3)
    button.press_at(t0 + DEFAULT_MUTE_DEBOUNCE + Duration::from_millis(15));
    let third = timeout(Duration::from_secs(5), async {
        spy.mic_status_rx.lock().await.recv().await
    })
    .await
    .expect("timeout chờ MIC_STATUS sau khi bấm mở lại mic")
    .expect("mic_status lần 3");
    assert_eq!(
        third,
        MicStatusPayload {
            mic_muted: false,
            seq: 3,
        }
    );

    bridge.shutdown().await;
}

#[tokio::test]
async fn m38_new_bridge_with_old_core_skips_mic_status_and_stays_connected() {
    // Lõi cũ không quảng bá capability `mic_status_v1` và sẽ ngắt kết nối nếu gặp opcode lạ 0x22.
    let spy = SpyUpstreamServer::start_with_mode(false, true).await;
    let state_dir = tempfile::tempdir().expect("tempdir");
    seed_paired_store(state_dir.path(), &spy);

    let (reader, button) = MockMuteButtonHandle::channel();
    let bridge = start_paired_bridge(state_dir.path(), Some(Box::new(reader)), None).await;

    let mut ws = connect_ws(bridge.local_addr(), bridge.session_token()).await;
    let _ = recv_control_until(&mut ws, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                connection: ConnectionState::Connected,
                ..
            }
        )
    })
    .await;

    // Bấm tắt mic rồi mở lại trên cầu nối mới khi đang nối lõi cũ:
    // cầu nối KHÔNG gửi 0x22, lõi cũ KHÔNG ngắt kết nối (session_count giữ nguyên = 1).
    let t0 = Instant::now();
    button.press_at(t0);
    let _ = recv_control_until(&mut ws, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                mic_muted: true,
                ..
            }
        )
    })
    .await;
    button.press_at(t0 + DEFAULT_MUTE_DEBOUNCE + Duration::from_millis(15));
    let _ = recv_control_until(&mut ws, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                mic_muted: false,
                ..
            }
        )
    })
    .await;

    // Gửi 1 khung PRESENCE qua cùng phiên cũ để xác nhận kết nối vẫn sống nguyên vẹn
    send_presence_sentinel(&mut ws, 99).await;
    spy.wait_presence_sentinel().await;

    assert_eq!(
        spy.unexpected_mic_status_count.load(Ordering::SeqCst),
        0,
        "cầu nối mới không được gửi opcode 0x22 khi lõi cũ chưa quảng bá mic_status_v1"
    );
    assert_eq!(
        spy.session_count.load(Ordering::SeqCst),
        1,
        "phiên với lõi cũ phải giữ nguyên không bị ngắt kết nối / nối lại"
    );

    let _ = ws.close(None).await;
    bridge.shutdown().await;
}
