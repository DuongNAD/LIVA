//! Kiểm thử riêng cô lập quá trình khởi tạo logging giống `main.rs` (`tracing_subscriber::fmt().init()`)
//! để xác minh cầu nối `log -> tracing` ở mức `TRACE` không rò mã ghép đôi hay token bí mật.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use liva_body_link::{IdentityRole, SelfSignedIdentity};
use liva_body_sim::{SimConfig, SimServer};
use liva_cup_bridge::{
    BridgeConfig, BridgeControlEvent, BridgeServer, ClientControlCommand, ConnectionState, WS_PATH,
    WS_SUBPROTOCOL, WS_TOKEN_PREFIX, init_bridge_logging_with_writer,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::client_async_with_config;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::client::generate_key;
use tokio_tungstenite::tungstenite::http::Request;
use tracing_subscriber::fmt::MakeWriter;

#[derive(Clone, Default)]
struct CaptureWriter {
    buf: Arc<Mutex<Vec<u8>>>,
}

struct CaptureGuard(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for CaptureGuard {
    fn write(&mut self, d: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(d);
        Ok(d.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for CaptureWriter {
    type Writer = CaptureGuard;

    fn make_writer(&'a self) -> Self::Writer {
        CaptureGuard(Arc::clone(&self.buf))
    }
}

#[tokio::test]
async fn trace_logs_via_main_init_never_leak_secrets() {
    let writer = CaptureWriter::default();
    let captured = Arc::clone(&writer.buf);

    // Khởi tạo qua `init_bridge_logging_with_writer` (không đọc `RUST_LOG` môi trường) với
    // directive cụ thể `tungstenite::protocol=trace,...` để chứng minh layer filter không thể bị ghi đè.
    init_bridge_logging_with_writer(
        "trace,tungstenite::protocol=trace,tokio_tungstenite=trace,hyper::proto::h1=trace",
        writer,
    );

    let state_dir = tempfile::tempdir().unwrap();
    let web_dir = tempfile::tempdir().unwrap();
    std::fs::write(
        web_dir.path().join("cup.html"),
        "<!doctype html><html><head></head><body>cup</body></html>",
    )
    .unwrap();

    let cfg = BridgeConfig {
        ws_bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        state_dir: state_dir.path().to_path_buf(),
        web_dir: Some(web_dir.path().to_path_buf()),
        session_token_file: Some(state_dir.path().join("session.token")),
        max_clients: 2,
        device_name: "cup-trace".to_string(),
        initial_backoff: Duration::from_millis(40),
        max_backoff: Duration::from_millis(120),
        ..BridgeConfig::default()
    };
    let bridge = BridgeServer::start(cfg).await.expect("start bridge");
    let addr = bridge.local_addr();

    // Kích hoạt GET /cup.html (trình duyệt đọc meta token)
    let mut http_stream = TcpStream::connect(addr).await.unwrap();
    let req_txt = format!(
        "GET /cup.html HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
        addr.port()
    );
    http_stream.write_all(req_txt.as_bytes()).await.unwrap();
    let mut http_buf = Vec::new();
    http_stream.read_to_end(&mut http_buf).await.unwrap();

    let sim_id = SelfSignedIdentity::generate("liva-sim", IdentityRole::Server).unwrap();
    let sim = SimServer::bind_tls(
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        sim_id.clone(),
        SimConfig::default(),
    )
    .await
    .unwrap();
    let pair_code = sim.open_pairing_window(Duration::from_secs(120));
    let session_tok = bridge.session_token().to_string();

    // Kết nối WS /ws qua Phương án A (Sec-WebSocket-Protocol: liva-cup-v1, liva-token.<hex>)
    let uri = format!("ws://127.0.0.1:{}{WS_PATH}", addr.port());
    let req = Request::builder()
        .uri(&uri)
        .header("Host", format!("127.0.0.1:{}", addr.port()))
        .header("Origin", format!("http://127.0.0.1:{}", addr.port()))
        .header("Upgrade", "websocket")
        .header("Connection", "Upgrade")
        .header("Sec-WebSocket-Key", generate_key())
        .header("Sec-WebSocket-Version", "13")
        .header(
            "Sec-WebSocket-Protocol",
            format!("{WS_SUBPROTOCOL}, {WS_TOKEN_PREFIX}{session_tok}"),
        )
        .body(())
        .unwrap();
    let tcp = TcpStream::connect(addr).await.unwrap();
    let (mut ws, _) = client_async_with_config(req, tcp, None).await.unwrap();

    ws.send(Message::Text(
        serde_json::to_string(&ClientControlCommand::PairSubmit {
            host: "127.0.0.1".into(),
            port: sim.local_addr().port(),
            code: pair_code.clone(),
            server_fp: Some(sim_id.fingerprint_hex()),
        })
        .unwrap(),
    ))
    .await
    .unwrap();

    timeout(Duration::from_secs(5), async {
        while let Some(Ok(Message::Text(txt))) = ws.next().await {
            if let Ok(BridgeControlEvent::Status {
                connection: ConnectionState::Connected,
                ..
            }) = serde_json::from_str(&txt)
            {
                break;
            }
        }
    })
    .await
    .expect("connected after pairing");

    let raw_paired = std::fs::read_to_string(state_dir.path().join("paired_server.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&raw_paired).unwrap();
    let auth_tok = v["auth_token"].as_str().unwrap().to_string();

    let logs = String::from_utf8_lossy(&captured.lock().unwrap()).into_owned();
    assert!(
        !logs.trim().is_empty(),
        "negative control: subscriber phải ghi được bản ghi log thực"
    );

    let code_digits = pair_code.replace('-', "");
    assert!(
        !logs.contains(&pair_code),
        "pairing code leaked in TRACE logs"
    );
    assert!(
        !logs.contains(&code_digits),
        "pairing digits leaked in TRACE logs"
    );
    assert!(
        !logs.contains(&session_tok),
        "session token leaked in TRACE logs"
    );
    assert!(
        !logs.contains(&auth_tok),
        "device auth_token leaked in TRACE logs"
    );

    ws.close(None).await.ok();
    sim.shutdown();
    bridge.shutdown().await;
}
