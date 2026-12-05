//! Máy chủ HTTP/1.1 + WebSocket cục bộ (`http://127.0.0.1:9444` & `ws://127.0.0.1:9444/ws`).
//!
//! Tuân thủ `QD-CUP-CLIENT`:
//! - Chỉ bind loopback và chỉ nhận kết nối từ loopback.
//! - Phục vụ bundle web tĩnh trong `web_dir`, chặn path traversal / symlink thoát gốc,
//!   và chèn `<meta name="liva-cup-token" content="...">` vào `cup.html`.
//! - Chỉ chấp nhận `Origin` là `http://127.0.0.1:<port>` hoặc `http://localhost:<port>` (bỏ `file://`).
//! - Xác thực WS Phương án A: `Sec-WebSocket-Protocol: liva-cup-v1, liva-token.<hex>` (server chỉ chọn
//!   lại `liva-cup-v1`, không bao giờ phản hồi subprotocol chứa token) hoặc `Authorization: Bearer <hex>`.

use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::server::conn::Http;
use hyper::service::service_fn;
use hyper::{Body, Method, Request, Response, StatusCode};
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, broadcast, mpsc, watch};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};
use tracing::{debug, warn};
use zeroize::Zeroizing;

use crate::error::BridgeError;
use crate::mcp::{UiMcpBroker, UiMcpResponse};
use crate::mute::{MicMuteState, should_block_relay_frame};
use crate::protocol::{
    BridgeControlEvent, ClientControlCommand, MAX_CONTROL_TEXT_BYTES, MAX_WS_BINARY_FRAME_BYTES,
    WS_PATH, WS_SUBPROTOCOL, WS_TOKEN_PREFIX, validate_relay_frame,
};
use crate::static_files::{StaticPathError, StaticWebDir, content_type_for, inject_cup_token_meta};
use crate::store::ct_eq_str;
use crate::upstream::{DownstreamPacket, UpstreamCommand, ensure_loopback_bind};

const ACCEPT_BACKOFF_MIN: Duration = Duration::from_millis(20);
const ACCEPT_BACKOFF_MAX: Duration = Duration::from_millis(500);
const MAX_CONCURRENT_HTTP_CONNS: usize = 32;
const HTTP_HEADER_READ_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_CONCURRENT_STATIC_READS: usize = 4;
const STATIC_READ_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_CUP_HTML_BYTES: u64 = 1024 * 1024;
const STATIC_STREAM_CHUNK_BYTES: usize = 64 * 1024;
const STATIC_CHUNK_SEND_TIMEOUT: Duration = Duration::from_secs(10);

/// Chỉ cho phép địa chỉ peer là loopback cho mọi kết nối HTTP/WS nội bộ.
pub fn is_allowed_peer_ip(ip: IpAddr) -> bool {
    ip.is_loopback()
}

pub(crate) struct LocalAppState {
    bound_addr: SocketAddr,
    session_token: Zeroizing<String>,
    web_dir: Option<StaticWebDir>,
    client_semaphore: Arc<Semaphore>,
    http_conn_semaphore: Arc<Semaphore>,
    static_read_semaphore: Arc<Semaphore>,
    cmd_tx: mpsc::Sender<UpstreamCommand>,
    status_rx: watch::Receiver<BridgeControlEvent>,
    downstream_tx: broadcast::Sender<DownstreamPacket>,
    ui_broker: Arc<UiMcpBroker>,
    mic_mute: Arc<MicMuteState>,
}

/// Bind listener loopback trên `bind_addr` và khởi chạy vòng phục vụ HTTP + WS tới khi tắt.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn bind_and_prepare(
    bind_addr: SocketAddr,
    session_token: Zeroizing<String>,
    web_dir: Option<StaticWebDir>,
    max_clients: usize,
    cmd_tx: mpsc::Sender<UpstreamCommand>,
    status_rx: watch::Receiver<BridgeControlEvent>,
    downstream_tx: broadcast::Sender<DownstreamPacket>,
    ui_broker: Arc<UiMcpBroker>,
    mic_mute: Arc<MicMuteState>,
) -> Result<(SocketAddr, TcpListener, Arc<LocalAppState>), BridgeError> {
    ensure_loopback_bind(bind_addr)?;
    if max_clients == 0 {
        return Err(BridgeError::InvalidConfig(
            "max_clients phải >= 1".to_string(),
        ));
    }

    let listener = TcpListener::bind(bind_addr).await?;
    let bound_addr = listener.local_addr()?;
    ensure_loopback_bind(bound_addr)?;

    let state = Arc::new(LocalAppState {
        bound_addr,
        session_token,
        web_dir,
        client_semaphore: Arc::new(Semaphore::new(max_clients)),
        http_conn_semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_HTTP_CONNS)),
        static_read_semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_STATIC_READS)),
        cmd_tx,
        status_rx,
        downstream_tx,
        ui_broker,
        mic_mute,
    });
    Ok((bound_addr, listener, state))
}

/// Vòng accept phục vụ HTTP/1.1 + WS upgrades trên loopback tới khi nhận tín hiệu tắt.
pub(crate) async fn run_local_server(
    listener: TcpListener,
    state: Arc<LocalAppState>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let mut accept_backoff = ACCEPT_BACKOFF_MIN;
    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            accept_res = listener.accept() => {
                let (stream, peer_addr) = match accept_res {
                    Ok(pair) => {
                        accept_backoff = ACCEPT_BACKOFF_MIN;
                        pair
                    }
                    Err(err) => {
                        warn!(
                            error = %err,
                            backoff_ms = accept_backoff.as_millis() as u64,
                            "lỗi accept trên HTTP/WS cục bộ; tạm nghỉ trước khi thử lại"
                        );
                        tokio::select! {
                            _ = tokio::time::sleep(accept_backoff) => {}
                            _ = shutdown_rx.changed() => {
                                if *shutdown_rx.borrow() {
                                    break;
                                }
                            }
                        }
                        accept_backoff = accept_backoff.saturating_mul(2).min(ACCEPT_BACKOFF_MAX);
                        continue;
                    }
                };
                if !is_allowed_peer_ip(peer_addr.ip()) {
                    warn!(%peer_addr, "từ chối kết nối ngoài loopback");
                    drop(stream);
                    continue;
                }
                let Ok(http_permit) = Arc::clone(&state.http_conn_semaphore).try_acquire_owned() else {
                    warn!("đạt trần kết nối HTTP cục bộ đồng thời; từ chối kết nối mới");
                    drop(stream);
                    continue;
                };
                let _ = stream.set_nodelay(true);

                let conn_state = Arc::clone(&state);
                let mut conn_shutdown = shutdown_rx.clone();
                tokio::spawn(async move {
                    let _http_permit = http_permit;
                    let svc = service_fn(move |req| {
                        let req_state = Arc::clone(&conn_state);
                        async move { Ok::<_, Infallible>(handle_http_request(req, req_state).await) }
                    });
                    let conn = Http::new()
                        .http1_only(true)
                        .http1_header_read_timeout(HTTP_HEADER_READ_TIMEOUT)
                        .serve_connection(stream, svc)
                        .with_upgrades();
                    tokio::pin!(conn);
                    tokio::select! {
                        res = &mut conn => {
                            if let Err(err) = res {
                                debug!(error = %err, "kết nối HTTP/WS cục bộ đóng");
                            }
                        }
                        _ = conn_shutdown.changed() => {
                            if *conn_shutdown.borrow() {
                                conn.as_mut().graceful_shutdown();
                            }
                        }
                    }
                });
            }
        }
    }
}

async fn handle_http_request(req: Request<Body>, state: Arc<LocalAppState>) -> Response<Body> {
    if !is_allowed_host_header(req.headers(), state.bound_addr) {
        return text_response(StatusCode::FORBIDDEN, "Host header không hợp lệ");
    }

    let path = req.uri().path();
    if path == WS_PATH {
        return handle_ws_upgrade_request(req, state).await;
    }

    if req.method() != Method::GET && req.method() != Method::HEAD {
        return text_response(StatusCode::METHOD_NOT_ALLOWED, "Chỉ cho phép GET hoặc HEAD");
    }

    let Some(ref web_dir) = state.web_dir else {
        return text_response(StatusCode::NOT_FOUND, "Chưa cấu hình thư mục web cốc");
    };

    let raw_target = req
        .uri()
        .path_and_query()
        .map(|pq| pq.as_str())
        .unwrap_or("/");
    let (file_path, is_cup_html) = match web_dir.resolve_safe_path(raw_target) {
        Ok(res) => res,
        Err(StaticPathError::Traversal) => {
            return text_response(StatusCode::FORBIDDEN, "Đường dẫn không hợp lệ");
        }
        Err(StaticPathError::NotFound) => {
            return text_response(StatusCode::NOT_FOUND, "Không tìm thấy tệp");
        }
        Err(StaticPathError::TooLarge) => {
            return text_response(StatusCode::PAYLOAD_TOO_LARGE, "Tệp tĩnh vượt quá giới hạn");
        }
    };

    // `cup.html` mang `<meta name="liva-cup-token">` không bị chặn bởi giới hạn đọc file tĩnh lớn.
    if is_cup_html {
        let Ok(meta) = tokio::fs::metadata(&file_path).await else {
            return text_response(StatusCode::INTERNAL_SERVER_ERROR, "Không đọc được cup.html");
        };
        if meta.len() > MAX_CUP_HTML_BYTES {
            return text_response(StatusCode::PAYLOAD_TOO_LARGE, "cup.html vượt quá 1 MiB");
        }
        let html = match tokio::fs::read_to_string(&file_path).await {
            Ok(s) => s,
            Err(_) => {
                return text_response(StatusCode::INTERNAL_SERVER_ERROR, "Không đọc được cup.html");
            }
        };
        let rendered = match inject_cup_token_meta(&html, &state.session_token) {
            Ok(s) => s,
            Err(_) => {
                return text_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Không chèn được meta token",
                );
            }
        };
        let body = if req.method() == Method::HEAD {
            Body::empty()
        } else {
            Body::from(rendered)
        };
        let csp = build_cup_html_csp(state.bound_addr);
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .header(header::CACHE_CONTROL, "no-store")
            .header("Content-Security-Policy", csp)
            .header("X-Content-Type-Options", "nosniff")
            .header("X-Frame-Options", "DENY")
            .header("Referrer-Policy", "no-referrer")
            .body(body)
            .unwrap_or_else(|_| {
                text_response(StatusCode::INTERNAL_SERVER_ERROR, "Lỗi dựng phản hồi")
            });
    }

    let Ok(Ok(read_permit)) = tokio::time::timeout(
        STATIC_READ_ACQUIRE_TIMEOUT,
        Arc::clone(&state.static_read_semaphore).acquire_owned(),
    )
    .await
    else {
        return text_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "Quá tải đọc tệp tĩnh đồng thời",
        );
    };

    let file = match tokio::fs::File::open(&file_path).await {
        Ok(f) => f,
        Err(_) => {
            return text_response(StatusCode::INTERNAL_SERVER_ERROR, "Không đọc được tệp tĩnh");
        }
    };
    let Ok(meta) = file.metadata().await else {
        return text_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Không đọc được metadata tệp",
        );
    };
    let file_len = meta.len();
    let mime = content_type_for(&file_path);
    if req.method() == Method::HEAD {
        drop(read_permit);
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::CONTENT_LENGTH, file_len.to_string())
            .header("X-Content-Type-Options", "nosniff")
            .body(Body::empty())
            .unwrap_or_else(|_| {
                text_response(StatusCode::INTERNAL_SERVER_ERROR, "Lỗi dựng phản hồi")
            });
    }

    let (body_tx, body) = Body::channel();
    spawn_static_file_stream(file, read_permit, body_tx);
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_LENGTH, file_len.to_string())
        .header("X-Content-Type-Options", "nosniff")
        .body(body)
        .unwrap_or_else(|_| text_response(StatusCode::INTERNAL_SERVER_ERROR, "Lỗi dựng phản hồi"))
}

fn spawn_static_file_stream(
    mut file: tokio::fs::File,
    read_permit: OwnedSemaphorePermit,
    mut body_tx: hyper::body::Sender,
) {
    tokio::spawn(async move {
        let _read_permit = read_permit;
        let mut buf = vec![0u8; STATIC_STREAM_CHUNK_BYTES];
        loop {
            match file.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => {
                    match tokio::time::timeout(
                        STATIC_CHUNK_SEND_TIMEOUT,
                        body_tx.send_data(Bytes::copy_from_slice(&buf[..n])),
                    )
                    .await
                    {
                        Ok(Ok(())) => {}
                        Ok(Err(_)) => break,
                        Err(_) => {
                            debug!("quá hạn gửi chunk tệp tĩnh (client đọc chậm); huỷ stream");
                            body_tx.abort();
                            break;
                        }
                    }
                }
                Err(err) => {
                    debug!(error = %err, "lỗi đọc chunk tệp tĩnh");
                    body_tx.abort();
                    break;
                }
            }
        }
    });
}

async fn handle_ws_upgrade_request(
    req: Request<Body>,
    state: Arc<LocalAppState>,
) -> Response<Body> {
    if req.method() != Method::GET {
        return text_response(StatusCode::METHOD_NOT_ALLOWED, "WebSocket chỉ nhận GET");
    }
    if !is_ws_upgrade_headers(req.headers()) {
        return text_response(StatusCode::UPGRADE_REQUIRED, "Yêu cầu nâng cấp WebSocket");
    }

    // Tuyệt đối không cho đặt token trên URL query (`QD-CUP-CLIENT`).
    if let Some(query) = req.uri().query()
        && query_has_token(query)
    {
        return text_response(StatusCode::UNAUTHORIZED, "Không truyền token trong URL");
    }

    if !is_allowed_origin_header(req.headers(), state.bound_addr) {
        return text_response(StatusCode::FORBIDDEN, "Origin không hợp lệ");
    }

    let auth_res = authenticate_ws_headers(req.headers(), &state.session_token);
    let Some(selected_subprotocol) = auth_res else {
        return text_response(StatusCode::UNAUTHORIZED, "Thiếu hoặc sai token phiên");
    };

    let Some(ws_key) = req
        .headers()
        .get("sec-websocket-key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return text_response(StatusCode::BAD_REQUEST, "Thiếu Sec-WebSocket-Key");
    };
    let accept_key = derive_accept_key(ws_key.as_bytes());

    let Ok(permit) = Arc::clone(&state.client_semaphore).try_acquire_owned() else {
        return text_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "Đã đạt trần số client WebSocket cục bộ",
        );
    };

    let cmd_tx = state.cmd_tx.clone();
    let status_rx = state.status_rx.clone();
    let downstream_rx = state.downstream_tx.subscribe();
    let ui_broker = Arc::clone(&state.ui_broker);
    let mic_mute = Arc::clone(&state.mic_mute);

    tokio::spawn(async move {
        let _permit = permit;
        match hyper::upgrade::on(req).await {
            Ok(upgraded) => {
                let ws_cfg = WebSocketConfig {
                    max_message_size: Some(MAX_WS_BINARY_FRAME_BYTES),
                    max_frame_size: Some(MAX_WS_BINARY_FRAME_BYTES),
                    ..Default::default()
                };
                let ws_stream =
                    WebSocketStream::from_raw_socket(upgraded, Role::Server, Some(ws_cfg)).await;
                serve_ws_client(
                    ws_stream,
                    cmd_tx,
                    status_rx,
                    downstream_rx,
                    ui_broker,
                    mic_mute,
                )
                .await;
            }
            Err(err) => {
                debug!(error = %err, "nâng cấp hyper WebSocket thất bại");
            }
        }
    });

    let mut builder = Response::builder()
        .status(StatusCode::SWITCHING_PROTOCOLS)
        .header(header::CONNECTION, "Upgrade")
        .header(header::UPGRADE, "websocket")
        .header("Sec-WebSocket-Accept", accept_key);

    if let Some(subproto) = selected_subprotocol {
        // Chỉ trả `liva-cup-v1`, tuyệt đối KHÔNG gửi lại `liva-token.<hex>`.
        builder = builder.header("Sec-WebSocket-Protocol", HeaderValue::from_static(subproto));
    }

    builder
        .body(Body::empty())
        .unwrap_or_else(|_| text_response(StatusCode::INTERNAL_SERVER_ERROR, "Lỗi nâng cấp 101"))
}

async fn serve_ws_client(
    ws_stream: WebSocketStream<hyper::upgrade::Upgraded>,
    cmd_tx: mpsc::Sender<UpstreamCommand>,
    status_rx: watch::Receiver<BridgeControlEvent>,
    mut downstream_rx: broadcast::Receiver<DownstreamPacket>,
    ui_broker: Arc<UiMcpBroker>,
    mic_mute: Arc<MicMuteState>,
) {
    let _ui_guard = ui_broker.on_client_connected();
    let (mut ws_sink, mut ws_source) = ws_stream.split();

    let mut initial_status = status_rx.borrow().clone();
    if let BridgeControlEvent::Status {
        ref mut mic_muted, ..
    } = initial_status
    {
        *mic_muted = mic_mute.is_muted();
    }
    if let Ok(json) = serde_json::to_string(&initial_status)
        && ws_sink.send(Message::Text(json)).await.is_err()
    {
        return;
    }

    loop {
        tokio::select! {
            recv_down = downstream_rx.recv() => {
                match recv_down {
                    Ok(DownstreamPacket::Frame(raw)) => {
                        if ws_sink.send(Message::Binary(raw.to_vec())).await.is_err() {
                            break;
                        }
                    }
                    Ok(DownstreamPacket::Control(ev)) => {
                        if let Ok(json) = serde_json::to_string(&ev)
                            && ws_sink.send(Message::Text(json)).await.is_err()
                        {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        debug!(skipped, "client WebSocket cục bộ trễ khung broadcast");
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            maybe_msg = ws_source.next() => {
                let Some(msg_res) = maybe_msg else {
                    break;
                };
                match msg_res {
                    Ok(Message::Binary(payload)) => {
                        match validate_relay_frame(&payload, true) {
                            Ok(frame_type) => {
                                if should_block_relay_frame(frame_type, mic_mute.is_muted()) {
                                    debug!("chặn khung MIC_IN tại cổng WS cục bộ vì mic đang tắt");
                                    continue;
                                }
                                if cmd_tx
                                    .send(UpstreamCommand::RelayFromWeb(Bytes::from(payload)))
                                    .await
                                    .is_err()
                                {
                                    break;
                                }
                            }
                            Err(err) => {
                                let ev = BridgeControlEvent::Error {
                                    code: "FORBIDDEN_OR_INVALID_FRAME".to_string(),
                                    message: err.to_string(),
                                    fatal: false,
                                };
                                if let Ok(json) = serde_json::to_string(&ev)
                                    && ws_sink.send(Message::Text(json)).await.is_err()
                                {
                                    break;
                                }
                            }
                        }
                    }
                    Ok(Message::Text(text)) => {
                        if text.len() > MAX_CONTROL_TEXT_BYTES {
                            let ev = BridgeControlEvent::Error {
                                code: "CONTROL_TOO_LARGE".to_string(),
                                message: "thông điệp điều khiển JSON vượt trần 16 KiB".to_string(),
                                fatal: false,
                            };
                            if let Ok(json) = serde_json::to_string(&ev)
                                && ws_sink.send(Message::Text(json)).await.is_err()
                            {
                                break;
                            }
                            continue;
                        }
                        match serde_json::from_str::<ClientControlCommand>(&text) {
                            Ok(ClientControlCommand::GetStatus) => {
                                let mut st = status_rx.borrow().clone();
                                if let BridgeControlEvent::Status {
                                    ref mut mic_muted, ..
                                } = st
                                {
                                    *mic_muted = mic_mute.is_muted();
                                }
                                if let Ok(json) = serde_json::to_string(&st)
                                    && ws_sink.send(Message::Text(json)).await.is_err()
                                {
                                    break;
                                }
                            }
                            Ok(ClientControlCommand::PairBegin) => {
                                let _ = cmd_tx.send(UpstreamCommand::PairBegin).await;
                            }
                            Ok(ClientControlCommand::PairSubmit { host, port, code, server_fp }) => {
                                let _ = cmd_tx.send(UpstreamCommand::PairSubmit {
                                    host,
                                    port,
                                    code: Zeroizing::new(code),
                                    server_fp,
                                }).await;
                            }
                            Ok(ClientControlCommand::PairCancel) => {
                                let _ = cmd_tx.send(UpstreamCommand::PairCancel).await;
                            }
                            Ok(ClientControlCommand::Unpair) => {
                                let _ = cmd_tx.send(UpstreamCommand::Unpair).await;
                            }
                            Ok(ClientControlCommand::Reconnect) => {
                                let _ = cmd_tx.send(UpstreamCommand::Reconnect).await;
                            }
                            Ok(ClientControlCommand::McpUiResponse {
                                req_id,
                                ok,
                                result,
                                error,
                                error_code,
                            }) => {
                                ui_broker.handle_ui_response(UiMcpResponse {
                                    req_id,
                                    ok,
                                    result,
                                    error,
                                    error_code,
                                });
                            }
                            Err(err) => {
                                let ev = BridgeControlEvent::Error {
                                    code: "INVALID_CONTROL_JSON".to_string(),
                                    message: err.to_string(),
                                    fatal: false,
                                };
                                if let Ok(json) = serde_json::to_string(&ev)
                                    && ws_sink.send(Message::Text(json)).await.is_err()
                                {
                                    break;
                                }
                            }
                        }
                    }
                    Ok(Message::Ping(p)) => {
                        if ws_sink.send(Message::Pong(p)).await.is_err() {
                            break;
                        }
                    }
                    Ok(Message::Pong(_)) | Ok(Message::Frame(_)) => {}
                    Ok(Message::Close(_)) | Err(_) => break,
                }
            }
        }
    }
}

fn authenticate_ws_headers(
    headers: &HeaderMap,
    expected_token: &str,
) -> Option<Option<&'static str>> {
    // 1. Đường CLI / test: Authorization: Bearer <hex>
    if let Some(auth_val) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        let trimmed = auth_val.trim();
        if let Some(bearer) = trimmed
            .strip_prefix("Bearer ")
            .or_else(|| trimmed.strip_prefix("bearer "))
            && ct_eq_str(bearer.trim(), expected_token)
        {
            let wants_proto = headers
                .get_all("sec-websocket-protocol")
                .iter()
                .filter_map(|v| v.to_str().ok())
                .flat_map(|s| s.split(','))
                .any(|item| item.trim() == WS_SUBPROTOCOL);
            return Some(wants_proto.then_some(WS_SUBPROTOCOL));
        }
        return None;
    }

    // 2. Đường trình duyệt Chromium (Phương án A):
    // Sec-WebSocket-Protocol: liva-cup-v1, liva-token.<hex>
    let mut saw_cup_v1 = false;
    let mut token_matched = false;
    for val in headers.get_all("sec-websocket-protocol") {
        let Ok(raw) = val.to_str() else {
            return None;
        };
        for item in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if item == WS_SUBPROTOCOL {
                saw_cup_v1 = true;
            } else if let Some(tok) = item.strip_prefix(WS_TOKEN_PREFIX) {
                if ct_eq_str(tok, expected_token) {
                    token_matched = true;
                } else {
                    return None;
                }
            }
        }
    }

    if saw_cup_v1 && token_matched {
        Some(Some(WS_SUBPROTOCOL))
    } else {
        None
    }
}

fn is_ws_upgrade_headers(headers: &HeaderMap) -> bool {
    let has_upgrade = headers
        .get(header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("websocket"));
    let has_conn_upgrade = headers
        .get(header::CONNECTION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',')
                .any(|part| part.trim().eq_ignore_ascii_case("upgrade"))
        });
    has_upgrade && has_conn_upgrade
}

fn is_allowed_host_header(headers: &HeaderMap, bound_addr: SocketAddr) -> bool {
    let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let port = bound_addr.port();
    let lower = host.trim().to_ascii_lowercase();
    lower == format!("127.0.0.1:{port}")
        || lower == format!("localhost:{port}")
        || (bound_addr.ip().is_ipv6() && lower == format!("[::1]:{port}"))
}

/// Tạo header `Content-Security-Policy` phòng thủ sâu cho `cup.html` (`SEC-CUP-04`).
///
/// Ngăn rò `<meta name="liva-cup-token">` ra mạng ngoài (`connect-src` chỉ nhận loopback cổng cầu nối),
/// cấm nhúng iframe/object/base-uri, đồng thời giữ tương thích WebGL/VRM/MediaPipe WASM (`'wasm-unsafe-eval'`).
pub(crate) fn build_cup_html_csp(bound_addr: SocketAddr) -> String {
    let port = bound_addr.port();
    let ws_origins = if bound_addr.ip().is_ipv6() {
        format!("ws://127.0.0.1:{port} ws://localhost:{port} ws://[::1]:{port}")
    } else {
        format!("ws://127.0.0.1:{port} ws://localhost:{port}")
    };
    format!(
        "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self' blob:; img-src 'self' data: blob:; media-src 'self' blob:; style-src 'self' 'unsafe-inline'; connect-src 'self' blob: data: {ws_origins}; frame-ancestors 'none'; object-src 'none'; base-uri 'none'"
    )
}

/// Kiểm `Origin`: nếu có, chỉ chấp nhận `http://127.0.0.1:<port>`, `http://localhost:<port>`
/// và `http://[::1]:<port>` khi cầu nối bind IPv6 (`QD-CUP-CLIENT`, `SEC-CUP-04`).
/// Bỏ `file://`, bỏ domain/port khác. Thiếu `Origin` được phép cho CLI/test ngoài trình duyệt.
fn is_allowed_origin_header(headers: &HeaderMap, bound_addr: SocketAddr) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    let Ok(raw) = origin.to_str() else {
        return false;
    };
    let port = bound_addr.port();
    let lower = raw.trim().trim_end_matches('/').to_ascii_lowercase();
    lower == format!("http://127.0.0.1:{port}")
        || lower == format!("http://localhost:{port}")
        || (bound_addr.ip().is_ipv6() && lower == format!("http://[::1]:{port}"))
}

fn query_has_token(query: &str) -> bool {
    query.split('&').any(|pair| {
        let key = pair.split('=').next().unwrap_or("");
        key.eq_ignore_ascii_case("token")
    })
}

fn text_response(status: StatusCode, msg: &'static str) -> Response<Body> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(msg))
        .unwrap_or_else(|_| Response::new(Body::from(msg)))
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr};

    use super::*;

    #[test]
    fn peer_ip_allows_loopback_only() {
        assert!(is_allowed_peer_ip(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert!(is_allowed_peer_ip(IpAddr::V6(Ipv6Addr::LOCALHOST)));
        assert!(!is_allowed_peer_ip(IpAddr::V4(Ipv4Addr::new(
            192, 168, 1, 10
        ))));
        assert!(!is_allowed_peer_ip(IpAddr::V4(Ipv4Addr::UNSPECIFIED)));
    }

    #[test]
    fn sec_cup_04_csp_header_and_ipv6_origin_match_host_header() {
        let v4_addr: SocketAddr = "127.0.0.1:9444".parse().unwrap();
        let v6_addr: SocketAddr = "[::1]:9444".parse().unwrap();

        let csp_v4 = build_cup_html_csp(v4_addr);
        assert!(csp_v4.contains("frame-ancestors 'none'"));
        assert!(csp_v4.contains("object-src 'none'"));
        assert!(csp_v4.contains("base-uri 'none'"));
        assert!(
            csp_v4.contains(
                "connect-src 'self' blob: data: ws://127.0.0.1:9444 ws://localhost:9444;"
            )
        );
        assert!(!csp_v4.contains("'unsafe-eval'"));
        assert!(!csp_v4.contains("script-src 'self' 'unsafe-inline'"));

        let csp_v6 = build_cup_html_csp(v6_addr);
        assert!(csp_v6.contains("ws://[::1]:9444"));

        let mut hdrs_v6 = HeaderMap::new();
        hdrs_v6.insert(header::HOST, HeaderValue::from_static("[::1]:9444"));
        hdrs_v6.insert(
            header::ORIGIN,
            HeaderValue::from_static("http://[::1]:9444"),
        );
        assert!(is_allowed_host_header(&hdrs_v6, v6_addr));
        assert!(
            is_allowed_origin_header(&hdrs_v6, v6_addr),
            "Origin http://[::1]:9444 phải được phép khi bind IPv6 (SEC-CUP-04)"
        );
        assert!(
            !is_allowed_origin_header(&hdrs_v6, v4_addr),
            "Origin http://[::1]:9444 phải bị từ chối khi bind IPv4"
        );

        let mut hdrs_bad = HeaderMap::new();
        hdrs_bad.insert(
            header::ORIGIN,
            HeaderValue::from_static("http://evil.local:9444"),
        );
        assert!(!is_allowed_origin_header(&hdrs_bad, v6_addr));
    }
}
