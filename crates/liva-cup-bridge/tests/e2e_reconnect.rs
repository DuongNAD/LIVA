#![forbid(unsafe_code)]
//! Kiểm thử E2E tự nối lại (`K2 CUP-RECONNECT-TEST`) cho `liva-cup-bridge`.
//!
//! Xác minh đủ cả 2 tình huống mất kết nối thật + bất biến bảo mật ghim vân tay TLS 1.3:
//! 1. Máy chủ Body Link tắt sạch rồi khởi động lại (không `unpair`, giữ nguyên hồ sơ ghép đôi).
//! 2. Đường truyền TCP/TLS bị cắt đột ngột giữa chừng khi đang truyền khung thoại (qua proxy cắt kết nối).
//! 3. Máy chủ giả mạo sai vân tay TLS trên cùng cổng bị từ chối ghim vân tay và không làm mất ghép đôi.
//!
//! Mỗi trường hợp chứng minh:
//! - Cầu nối tự nối lại theo backoff mũ có trần (`MIN_BACKOFF_FLOOR <= backoff_ms <= max_backoff`).
//! - Không phải ghép đôi lại (`paired_server.json` giữ nguyên từng byte, 0 `PairingResult` mới).
//! - Phía `cup.html` (kết nối `/ws` bằng token từ `/cup.html`) thấy chuỗi trạng thái ổn định
//!   `"reconnecting"` (`paired: true`, không nhấp nháy về `"connecting"`/`"unpaired"`) rồi `"connected"`,
//!   và relay khung Body Link hai chiều hoạt động lại ngay sau khi nối lại.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use liva_body_link::{
    BodyLinkMessage, IdentityRole, MicIn, PairedDeviceRecord, SelfSignedIdentity, decode_envelope,
    encode_envelope, hash_auth_token,
};
use liva_body_sim::{SimConfig, SimServer};
use liva_cup_bridge::{
    BridgeConfig, BridgeControlEvent, BridgeHandle, BridgeServer, ClientControlCommand,
    ConnectionState, MIN_BACKOFF_FLOOR, WS_PATH, WS_SUBPROTOCOL, WS_TOKEN_PREFIX,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, watch};
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::client::generate_key;
use tokio_tungstenite::tungstenite::http::{Request, StatusCode};
use tokio_tungstenite::{WebSocketStream, client_async_with_config};

const TEST_INITIAL_BACKOFF_MS: u64 = 250;
const TEST_MAX_BACKOFF_MS: u64 = 500;

fn fast_sim_config() -> SimConfig {
    SimConfig {
        mic_trigger_frames: 2,
        think_delay: Duration::from_millis(5),
        chunk_pace: Duration::from_millis(5),
        ..SimConfig::default()
    }
}

async fn start_reconnect_bridge(
    state_dir: &std::path::Path,
    web_dir: &std::path::Path,
) -> BridgeHandle {
    let cfg = BridgeConfig {
        ws_bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        state_dir: state_dir.to_path_buf(),
        web_dir: Some(web_dir.to_path_buf()),
        session_token_file: Some(state_dir.join("session.token")),
        max_clients: 2,
        device_name: "cup-k2-reconnect".to_string(),
        initial_backoff: Duration::from_millis(TEST_INITIAL_BACKOFF_MS),
        max_backoff: Duration::from_millis(TEST_MAX_BACKOFF_MS),
        ..BridgeConfig::default()
    };
    BridgeServer::start(cfg)
        .await
        .expect("khởi động BridgeServer loopback thành công")
}

async fn fetch_cup_html_meta_token(addr: SocketAddr) -> String {
    let mut stream = TcpStream::connect(addr).await.expect("connect http");
    let raw_req = format!(
        "GET /cup.html HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
        addr.port()
    );
    stream
        .write_all(raw_req.as_bytes())
        .await
        .expect("write http");
    let mut resp_bytes = Vec::new();
    timeout(Duration::from_secs(3), stream.read_to_end(&mut resp_bytes))
        .await
        .expect("http timeout")
        .expect("http read");
    let full = String::from_utf8_lossy(&resp_bytes);
    let marker = r#"<meta name="liva-cup-token" content=""#;
    let start = full.find(marker).expect("cup.html có meta token") + marker.len();
    let rest = &full[start..];
    let end = rest.find('"').expect("kết thúc thuộc tính content");
    rest[..end].to_string()
}

async fn connect_cup_html_ws(addr: SocketAddr) -> WebSocketStream<TcpStream> {
    let token = fetch_cup_html_meta_token(addr).await;
    let port = addr.port();
    let req = Request::builder()
        .uri(format!("ws://127.0.0.1:{port}{WS_PATH}"))
        .header("Host", format!("127.0.0.1:{port}"))
        .header("Origin", format!("http://127.0.0.1:{port}"))
        .header("Upgrade", "websocket")
        .header("Connection", "Upgrade")
        .header("Sec-WebSocket-Key", generate_key())
        .header("Sec-WebSocket-Version", "13")
        .header(
            "Sec-WebSocket-Protocol",
            format!("{WS_SUBPROTOCOL}, {WS_TOKEN_PREFIX}{token}"),
        )
        .body(())
        .expect("build cup.html ws request");
    let tcp = TcpStream::connect(addr).await.expect("tcp connect ws");
    let (ws, resp) = client_async_with_config(req, tcp, None)
        .await
        .expect("cup.html WS upgrade thành công");
    assert_eq!(resp.status(), StatusCode::SWITCHING_PROTOCOLS);
    ws
}

async fn recv_control_collecting<F>(
    ws: &mut WebSocketStream<TcpStream>,
    wait: Duration,
    collected: &mut Vec<BridgeControlEvent>,
    mut stop_pred: F,
) -> BridgeControlEvent
where
    F: FnMut(&BridgeControlEvent) -> bool,
{
    timeout(wait, async {
        while let Some(msg) = ws.next().await {
            if let Ok(Message::Text(txt)) = msg
                && let Ok(ev) = serde_json::from_str::<BridgeControlEvent>(&txt)
            {
                let done = stop_pred(&ev);
                collected.push(ev.clone());
                if done {
                    return ev;
                }
            }
        }
        panic!("WS đóng trước khi nhận sự kiện điều khiển mong đợi");
    })
    .await
    .expect("quá hạn chờ sự kiện điều khiển từ cầu nối")
}

async fn send_mic_turn_and_expect_speaker_out(ws: &mut WebSocketStream<TcpStream>, start_seq: u32) {
    for offset in 0..2u32 {
        let seq = start_seq + offset;
        let mic = encode_envelope(
            seq,
            &BodyLinkMessage::MicIn(MicIn {
                timestamp_ms: u64::from(seq) * 20,
                samples: vec![120i16; 160],
            }),
        )
        .expect("encode mic_in");
        ws.send(Message::Binary(mic.to_vec()))
            .await
            .expect("send mic_in");
    }

    let mut saw_state = false;
    let mut saw_speaker = false;
    timeout(Duration::from_secs(5), async {
        while !(saw_state && saw_speaker) {
            if let Some(Ok(Message::Binary(raw))) = ws.next().await {
                let mut buf = bytes::BytesMut::from(raw.as_slice());
                let env = decode_envelope(&mut buf)
                    .expect("decode envelope")
                    .expect("complete envelope");
                match env.message {
                    BodyLinkMessage::State(_) => saw_state = true,
                    BodyLinkMessage::SpeakerOut(_) => saw_speaker = true,
                    _ => {}
                }
            }
        }
    })
    .await
    .expect("nhận đủ STATE + SPEAKER_OUT sau khi gửi MIC_IN");
}

fn assert_clean_reconnecting_events_with_capped_backoff(
    events: &[BridgeControlEvent],
    max_backoff_ms: u64,
    min_capped_attempts: u32,
) {
    let min_floor_ms = MIN_BACKOFF_FLOOR.as_millis() as u64;
    let mut non_zero_backoffs: Vec<(u32, u64)> = Vec::new();
    let mut max_attempt: u32 = 0;

    for ev in events {
        match ev {
            BridgeControlEvent::PairingResult { .. } => {
                panic!("không được phép phát PairingResult trong lúc tự nối lại: {ev:?}");
            }
            BridgeControlEvent::Status {
                connection,
                paired,
                attempt,
                backoff_ms,
                ..
            } => {
                assert!(
                    *paired,
                    "cầu nối không được mất trạng thái paired=true khi nối lại: {ev:?}"
                );
                assert_eq!(
                    *connection,
                    ConnectionState::Reconnecting,
                    "cup.html phải thấy ổn định trạng thái 'reconnecting' (không nhấp nháy về '{connection:?}'): {ev:?}"
                );
                if *attempt > max_attempt {
                    max_attempt = *attempt;
                }
                if *backoff_ms > 0 {
                    assert!(
                        *backoff_ms >= min_floor_ms && *backoff_ms <= max_backoff_ms,
                        "backoff_ms={backoff_ms} phải nằm trong [{min_floor_ms}, {max_backoff_ms}]"
                    );
                    non_zero_backoffs.push((*attempt, *backoff_ms));
                }
            }
            BridgeControlEvent::Error { .. } | BridgeControlEvent::McpUiRequest { .. } => {}
        }
    }

    assert!(
        max_attempt >= min_capped_attempts,
        "cần ít nhất {min_capped_attempts} nhịp thử lại để kiểm chứng trần backoff, chỉ thấy max_attempt={max_attempt}; events={events:?}"
    );
    assert!(
        non_zero_backoffs.len() >= 3,
        "cần ít nhất 3 giá trị backoff > 0 (khởi đầu + tăng mũ + chạm trần), nhận {non_zero_backoffs:?}"
    );
    // Nhịp đầu sau khi đứt phiên sạch là initial_backoff = 250 ms; các nhịp sau tăng lên vùng trần [75%, 100%] của max_backoff.
    let first_wait = non_zero_backoffs[0].1;
    let later_max = non_zero_backoffs[1..]
        .iter()
        .map(|(_, b)| *b)
        .max()
        .unwrap_or(0);
    assert_eq!(
        first_wait, TEST_INITIAL_BACKOFF_MS,
        "nhịp backoff đầu tiên phải bằng initial_backoff={TEST_INITIAL_BACKOFF_MS}, nhận {first_wait}"
    );
    assert!(
        later_max >= (max_backoff_ms * 3) / 4 && later_max <= max_backoff_ms,
        "backoff các nhịp kế phải tăng tới vùng trần [{}, {}], nhận {non_zero_backoffs:?}",
        (max_backoff_ms * 3) / 4,
        max_backoff_ms
    );
}

/// Proxy TCP thuần chuyển tiếp byte mã hoá TLS 1.3 giữa `liva-cup-bridge` và `SimServer`,
/// cho phép cắt kết nối đang hoạt động đột ngột giữa chừng rồi mở lại đường mạng mà không tắt server.
struct FaultyTcpProxy {
    local_addr: SocketAddr,
    allow_forward: Arc<AtomicBool>,
    active_conns: Arc<Mutex<Vec<JoinHandle<()>>>>,
    shutdown_tx: watch::Sender<bool>,
    accept_task: JoinHandle<()>,
}

impl FaultyTcpProxy {
    async fn start(upstream_addr: SocketAddr) -> Self {
        let listener = TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
            .await
            .expect("bind FaultyTcpProxy");
        let local_addr = listener.local_addr().expect("proxy addr");
        let allow_forward = Arc::new(AtomicBool::new(true));
        let active_conns: Arc<Mutex<Vec<JoinHandle<()>>>> = Arc::new(Mutex::new(Vec::new()));
        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

        let allow_clone = Arc::clone(&allow_forward);
        let active_clone = Arc::clone(&active_conns);
        let accept_task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    changed = shutdown_rx.changed() => {
                        if changed.is_err() || *shutdown_rx.borrow() {
                            break;
                        }
                    }
                    accepted = listener.accept() => {
                        let Ok((mut inbound, _)) = accepted else {
                            break;
                        };
                        if !allow_clone.load(Ordering::SeqCst) {
                            drop(inbound);
                            continue;
                        }
                        let task = tokio::spawn(async move {
                            let Ok(mut outbound) = TcpStream::connect(upstream_addr).await else {
                                drop(inbound);
                                return;
                            };
                            let _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await;
                        });
                        active_clone.lock().await.push(task);
                    }
                }
            }
        });

        Self {
            local_addr,
            allow_forward,
            active_conns,
            shutdown_tx,
            accept_task,
        }
    }

    fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Cắt toàn bộ kết nối TCP đang chạy giữa chừng và chặn kết nối mới (giả lập rớt mạng LAN).
    async fn cut_and_block(&self) {
        self.allow_forward.store(false, Ordering::SeqCst);
        let mut tasks = self.active_conns.lock().await;
        for handle in tasks.drain(..) {
            handle.abort();
            let _ = handle.await;
        }
    }

    /// Khôi phục đường mạng TCP tới máy chủ Body Link.
    fn restore(&self) {
        self.allow_forward.store(true, Ordering::SeqCst);
    }

    async fn shutdown(self) {
        let _ = self.shutdown_tx.send(true);
        self.cut_and_block().await;
        self.accept_task.abort();
        let _ = self.accept_task.await;
    }
}

#[tokio::test]
async fn k2_reconnect_after_body_link_server_restart_capped_backoff_no_repair() {
    let state_dir = tempfile::tempdir().expect("state_dir");
    let web_dir = tempfile::tempdir().expect("web_dir");
    std::fs::write(
        web_dir.path().join("cup.html"),
        "<!doctype html><html><head><title>Cup K2</title></head><body>cup</body></html>",
    )
    .expect("write cup.html");

    let bridge = start_reconnect_bridge(state_dir.path(), web_dir.path()).await;
    let mut ws = connect_cup_html_ws(bridge.local_addr()).await;

    let mut init_events = Vec::new();
    recv_control_collecting(&mut ws, Duration::from_secs(3), &mut init_events, |ev| {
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

    // 1. Ghép đôi SPAKE2 một lần duy nhất với máy chủ Body Link
    let sim_id =
        SelfSignedIdentity::generate("liva-k2-restart", IdentityRole::Server).expect("sim_id");
    let sim_fp_hex = sim_id.fingerprint_hex();
    let sim1 = SimServer::bind_tls(
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        sim_id.clone(),
        fast_sim_config(),
    )
    .await
    .expect("bind sim1");
    let sim_addr = sim1.local_addr();
    let pair_code = sim1.open_pairing_window(Duration::from_secs(120));

    ws.send(Message::Text(
        serde_json::to_string(&ClientControlCommand::PairSubmit {
            host: "127.0.0.1".to_string(),
            port: sim_addr.port(),
            code: pair_code,
            server_fp: Some(sim_fp_hex.clone()),
        })
        .expect("serialize pair_submit"),
    ))
    .await
    .expect("send pair_submit");

    let mut pair_events = Vec::new();
    recv_control_collecting(&mut ws, Duration::from_secs(5), &mut pair_events, |ev| {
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

    send_mic_turn_and_expect_speaker_out(&mut ws, 1).await;
    assert!(sim1.stats().mic_frames_received >= 2);

    // Ghi lại nguyên trạng paired_server.json để chứng minh không đổi/không ghép đôi lại
    let paired_path = state_dir.path().join("paired_server.json");
    let paired_bytes_before = std::fs::read(&paired_path).expect("read paired_server.json");
    let paired_json: serde_json::Value =
        serde_json::from_slice(&paired_bytes_before).expect("parse paired_server.json");
    let device_id = paired_json["device_id"]
        .as_str()
        .expect("device_id")
        .to_string();
    let auth_token = paired_json["auth_token"]
        .as_str()
        .expect("auth_token")
        .to_string();

    // 2. Tắt sạch máy chủ Body Link (KHÔNG gọi unpair_device) và giữ tắt qua >= 3 nhịp backoff
    sim1.stop().await;

    let mut outage_events = Vec::new();
    recv_control_collecting(&mut ws, Duration::from_secs(6), &mut outage_events, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                connection: ConnectionState::Reconnecting,
                attempt,
                backoff_ms,
                ..
            } if *attempt >= 2 && *backoff_ms > 0
        )
    })
    .await;

    assert_clean_reconnecting_events_with_capped_backoff(&outage_events, TEST_MAX_BACKOFF_MS, 2);
    assert_eq!(
        std::fs::read(&paired_path).expect("read paired_server.json during outage"),
        paired_bytes_before,
        "paired_server.json không được bị xoá hay ghi đè khi server tắt"
    );

    // 3. Khởi động lại máy chủ Body Link trên cùng cổng & cùng danh tính + thiết bị đã ghép (KHÔNG mở pairing window)
    let sim2 = SimServer::bind_tls(sim_addr, sim_id, fast_sim_config())
        .await
        .expect("rebind sim2 on same port");
    sim2.insert_paired_device(PairedDeviceRecord {
        device_id,
        device_name: "cup-k2-reconnect".to_string(),
        client_cert_sha256: bridge.cup_fingerprint(),
        token_sha256: hash_auth_token(&auth_token),
    });

    // 4. Cầu nối phải tự nối lại thành Connected mà không ghép đôi lại
    let mut recovery_events = Vec::new();
    let connected_ev = recv_control_collecting(
        &mut ws,
        Duration::from_secs(5),
        &mut recovery_events,
        |ev| {
            matches!(
                ev,
                BridgeControlEvent::Status {
                    connection: ConnectionState::Connected,
                    ..
                }
            )
        },
    )
    .await;

    for ev in &recovery_events[..recovery_events.len().saturating_sub(1)] {
        if let BridgeControlEvent::Status {
            connection, paired, ..
        } = ev
        {
            assert!(*paired);
            assert_eq!(*connection, ConnectionState::Reconnecting);
        }
        assert!(
            !matches!(ev, BridgeControlEvent::PairingResult { .. }),
            "không được ghép đôi lại trong pha hồi phục"
        );
    }
    match connected_ev {
        BridgeControlEvent::Status {
            connection,
            paired,
            server_fp,
            ..
        } => {
            assert_eq!(connection, ConnectionState::Connected);
            assert!(paired);
            assert_eq!(server_fp.as_deref(), Some(sim_fp_hex.as_str()));
        }
        other => panic!("kỳ vọng Status::Connected, nhận {other:?}"),
    }
    assert_eq!(
        std::fs::read(&paired_path).expect("read paired_server.json after reconnect"),
        paired_bytes_before
    );

    // 5. Xác nhận đường thoại Body Link hoạt động trở lại sau khi tự nối lại
    send_mic_turn_and_expect_speaker_out(&mut ws, 10).await;
    assert!(sim2.stats().mic_frames_received >= 2);

    ws.close(None).await.ok();
    sim2.shutdown();
    bridge.shutdown().await;
}

#[tokio::test]
async fn k2_reconnect_after_midflight_connection_drop_capped_backoff_no_repair() {
    let state_dir = tempfile::tempdir().expect("state_dir");
    let web_dir = tempfile::tempdir().expect("web_dir");
    std::fs::write(
        web_dir.path().join("cup.html"),
        "<!doctype html><html><head><title>Cup K2 Drop</title></head><body>cup</body></html>",
    )
    .expect("write cup.html");

    let sim_id =
        SelfSignedIdentity::generate("liva-k2-midflight", IdentityRole::Server).expect("sim_id");
    let sim_fp_hex = sim_id.fingerprint_hex();
    let sim = SimServer::bind_tls(
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        sim_id,
        fast_sim_config(),
    )
    .await
    .expect("bind sim");
    let proxy = FaultyTcpProxy::start(sim.local_addr()).await;

    let bridge = start_reconnect_bridge(state_dir.path(), web_dir.path()).await;
    let mut ws = connect_cup_html_ws(bridge.local_addr()).await;

    let mut init_events = Vec::new();
    recv_control_collecting(&mut ws, Duration::from_secs(3), &mut init_events, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                connection: ConnectionState::Unpaired,
                ..
            }
        )
    })
    .await;

    // 1. Ghép đôi SPAKE2 một lần qua proxy TCP (TLS 1.3 mTLS đầu-cuối vẫn ghim vân tay trực tiếp tới SimServer)
    let pair_code = sim.open_pairing_window(Duration::from_secs(120));
    ws.send(Message::Text(
        serde_json::to_string(&ClientControlCommand::PairSubmit {
            host: "127.0.0.1".to_string(),
            port: proxy.local_addr().port(),
            code: pair_code,
            server_fp: Some(sim_fp_hex.clone()),
        })
        .expect("serialize pair_submit"),
    ))
    .await
    .expect("send pair_submit");

    let mut pair_events = Vec::new();
    recv_control_collecting(&mut ws, Duration::from_secs(5), &mut pair_events, |ev| {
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

    send_mic_turn_and_expect_speaker_out(&mut ws, 1).await;
    let mic_before_drop = sim.stats().mic_frames_received;
    assert!(mic_before_drop >= 2);

    let paired_path = state_dir.path().join("paired_server.json");
    let paired_bytes_before = std::fs::read(&paired_path).expect("read paired_server.json");

    // 2. Cắt đứt kết nối TCP giữa chừng (SimServer vẫn sống, đường mạng đứt qua >= 3 nhịp backoff)
    proxy.cut_and_block().await;

    let mut outage_events = Vec::new();
    recv_control_collecting(&mut ws, Duration::from_secs(6), &mut outage_events, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                connection: ConnectionState::Reconnecting,
                attempt,
                backoff_ms,
                ..
            } if *attempt >= 2 && *backoff_ms > 0
        )
    })
    .await;

    assert_clean_reconnecting_events_with_capped_backoff(&outage_events, TEST_MAX_BACKOFF_MS, 2);
    assert_eq!(
        std::fs::read(&paired_path).expect("read paired_server.json during drop"),
        paired_bytes_before
    );

    // 3. Khôi phục đường mạng (KHÔNG mở cửa sổ ghép đôi mới trên SimServer)
    proxy.restore();

    let mut recovery_events = Vec::new();
    let connected_ev = recv_control_collecting(
        &mut ws,
        Duration::from_secs(5),
        &mut recovery_events,
        |ev| {
            matches!(
                ev,
                BridgeControlEvent::Status {
                    connection: ConnectionState::Connected,
                    ..
                }
            )
        },
    )
    .await;

    for ev in &recovery_events[..recovery_events.len().saturating_sub(1)] {
        if let BridgeControlEvent::Status {
            connection, paired, ..
        } = ev
        {
            assert!(*paired);
            assert_eq!(*connection, ConnectionState::Reconnecting);
        }
        assert!(!matches!(ev, BridgeControlEvent::PairingResult { .. }));
    }
    assert!(matches!(
        connected_ev,
        BridgeControlEvent::Status {
            connection: ConnectionState::Connected,
            paired: true,
            ..
        }
    ));
    assert_eq!(
        std::fs::read(&paired_path).expect("read paired_server.json after recovery"),
        paired_bytes_before
    );

    // 4. Gửi lượt MIC_IN mới sau khi mạng hồi phục -> SimServer nhận thêm khung & trả SPEAKER_OUT
    send_mic_turn_and_expect_speaker_out(&mut ws, 20).await;
    assert!(
        sim.stats().mic_frames_received >= mic_before_drop + 2,
        "SimServer phải nhận thêm khung MIC_IN sau khi tự nối lại"
    );

    ws.close(None).await.ok();
    proxy.shutdown().await;
    sim.shutdown();
    bridge.shutdown().await;
}

#[tokio::test]
async fn k2_reconnect_rejects_wrong_server_fingerprint_and_preserves_pairing() {
    let state_dir = tempfile::tempdir().expect("state_dir");
    let web_dir = tempfile::tempdir().expect("web_dir");
    std::fs::write(
        web_dir.path().join("cup.html"),
        "<!doctype html><html><head><title>Cup K2 Pin</title></head><body>cup</body></html>",
    )
    .expect("write cup.html");

    let bridge = start_reconnect_bridge(state_dir.path(), web_dir.path()).await;
    let mut ws = connect_cup_html_ws(bridge.local_addr()).await;

    let mut init_events = Vec::new();
    recv_control_collecting(&mut ws, Duration::from_secs(3), &mut init_events, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                connection: ConnectionState::Unpaired,
                ..
            }
        )
    })
    .await;

    let real_id =
        SelfSignedIdentity::generate("liva-k2-genuine", IdentityRole::Server).expect("real_id");
    let real_fp_hex = real_id.fingerprint_hex();
    let sim1 = SimServer::bind_tls(
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        real_id.clone(),
        fast_sim_config(),
    )
    .await
    .expect("bind real sim");
    let sim_addr = sim1.local_addr();
    let pair_code = sim1.open_pairing_window(Duration::from_secs(120));

    ws.send(Message::Text(
        serde_json::to_string(&ClientControlCommand::PairSubmit {
            host: "127.0.0.1".to_string(),
            port: sim_addr.port(),
            code: pair_code,
            server_fp: Some(real_fp_hex.clone()),
        })
        .expect("serialize pair_submit"),
    ))
    .await
    .expect("send pair_submit");

    let mut pair_events = Vec::new();
    recv_control_collecting(&mut ws, Duration::from_secs(5), &mut pair_events, |ev| {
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

    let paired_path = state_dir.path().join("paired_server.json");
    let paired_bytes_before = std::fs::read(&paired_path).expect("read paired_server.json");
    let paired_json: serde_json::Value =
        serde_json::from_slice(&paired_bytes_before).expect("parse paired_server.json");
    let device_id = paired_json["device_id"]
        .as_str()
        .expect("device_id")
        .to_string();
    let auth_token = paired_json["auth_token"]
        .as_str()
        .expect("auth_token")
        .to_string();

    // Tắt máy chủ thật, bật máy chủ GIẢ MẠO cùng cổng nhưng khác chứng chỉ TLS (sai vân tay ghim)
    sim1.stop().await;
    let rogue_id =
        SelfSignedIdentity::generate("liva-k2-rogue", IdentityRole::Server).expect("rogue_id");
    assert_ne!(rogue_id.fingerprint_hex(), real_fp_hex);
    let rogue_sim = SimServer::bind_tls(sim_addr, rogue_id, fast_sim_config())
        .await
        .expect("bind rogue sim on same port");
    rogue_sim.insert_paired_device(PairedDeviceRecord {
        device_id: device_id.clone(),
        device_name: "cup-k2-reconnect".to_string(),
        client_cert_sha256: bridge.cup_fingerprint(),
        token_sha256: hash_auth_token(&auth_token),
    });

    // Cầu nối phải từ chối máy chủ giả mạo, giữ nguyên Reconnecting + backoff có trần và KHÔNG mất pairing
    let mut rogue_events = Vec::new();
    recv_control_collecting(&mut ws, Duration::from_secs(6), &mut rogue_events, |ev| {
        matches!(
            ev,
            BridgeControlEvent::Status {
                connection: ConnectionState::Reconnecting,
                attempt,
                backoff_ms,
                ..
            } if *attempt >= 2 && *backoff_ms > 0
        )
    })
    .await;
    assert_clean_reconnecting_events_with_capped_backoff(&rogue_events, TEST_MAX_BACKOFF_MS, 2);
    assert_eq!(
        std::fs::read(&paired_path).expect("paired_server.json preserved under rogue server"),
        paired_bytes_before
    );

    // Tắt máy chủ giả mạo, bật lại máy chủ thật đúng vân tay -> tự nối lại Connected ngay
    rogue_sim.stop().await;
    let sim2 = SimServer::bind_tls(sim_addr, real_id, fast_sim_config())
        .await
        .expect("rebind real sim");
    sim2.insert_paired_device(PairedDeviceRecord {
        device_id,
        device_name: "cup-k2-reconnect".to_string(),
        client_cert_sha256: bridge.cup_fingerprint(),
        token_sha256: hash_auth_token(&auth_token),
    });

    let mut recovery_events = Vec::new();
    let connected_ev = recv_control_collecting(
        &mut ws,
        Duration::from_secs(5),
        &mut recovery_events,
        |ev| {
            matches!(
                ev,
                BridgeControlEvent::Status {
                    connection: ConnectionState::Connected,
                    ..
                }
            )
        },
    )
    .await;
    assert!(matches!(
        connected_ev,
        BridgeControlEvent::Status {
            connection: ConnectionState::Connected,
            paired: true,
            ..
        }
    ));

    ws.close(None).await.ok();
    sim2.shutdown();
    bridge.shutdown().await;
}
