//! openai_api.rs — bề mặt HTTP tương thích OpenAI
//! ================================================
//!
//! Mở ba đường dẫn quen thuộc để **công cụ có sẵn dùng được LIVA mà không cần
//! biết gì về giao thức riêng ở cổng 8002**:
//!
//! | Đường dẫn | Việc |
//! |---|---|
//! | `GET  /v1/models` | Danh sách model — thứ mọi SDK gọi đầu tiên để dò kết nối |
//! | `POST /v1/chat/completions` | Sinh văn bản; `stream: true` trả SSE |
//! | `POST /v1/audio/speech` | Tổng hợp giọng nói, trả WAV |
//!
//! ## Ba quyết định thiết kế, và lý do
//!
//! **1. Cổng RIÊNG, mặc định TẮT, và bắt buộc token.**
//! Bề mặt này chỉ mở khi đặt cả `LIVA_OPENAI_PORT` lẫn `LIVA_OPENAI_TOKEN`
//! (dài tối thiểu 32 ký tự). Thiếu token hoặc token ngắn hơn 32 ký tự thì API
//! **không khởi động** và ghi một dòng `WARN` (không in token).
//!
//! **2. Rào trình duyệt và giới hạn thân request.**
//! Mọi request đều phải qua kiểm tra header `Origin` (từ chối request từ trình
//! duyệt với `403`), header `Host` loopback khi bind loopback (`403`), `Authorization: Bearer`
//! so theo thời gian hằng (`401`), `Content-Type: application/json` (`415` cho
//! endpoint POST), và cắt luồng đọc thân request ngay khi vượt `MAX_BODY_BYTES`
//! kể cả với `Transfer-Encoding: chunked` (`413`).
//!
//! **3. Đây là LIVA, không phải một proxy LLM trung tính.**
//! `handle_chat_completion_scoped` chèn `PERSONA_LIVA` khi request không có
//! message `system`, có truy hồi RAG và có ghi lượt vào bộ nhớ. Đó là chủ đích:
//! giá trị của endpoint này là *LIVA offline dùng được từ công cụ khác*, không
//! phải *một máy chủ suy luận vô danh*. Ai muốn model trần thì gửi kèm message
//! `system` của mình.
//!
//! **4. Bộ nhớ đi vào scope riêng `openai_api`.**
//! Lưu lượng API không trộn vào hội thoại cục bộ (`local`/`default`) của người
//! dùng. Đổi hằng số dưới đây là đổi ranh giới đó — đọc kỹ trước khi đụng.
//!
//! ## Cái này KHÔNG làm
//!
//! - **Không hạn mức, không đa phiên.** Bind mặc định `127.0.0.1`. Đừng bind ra
//!   ngoài khi chưa đặt TLS ở reverse proxy phía trước.
//! - **Không có `/v1/audio/transcriptions`.** Cần phân tích `multipart/form-data`
//!   thủ công; để riêng một mục.
//! - **Không tôn trọng trường `model` của request.** LIVA luôn dùng model router
//!   đang nạp. Trường đó được **phản chiếu nguyên văn** vào hồi âm cho khớp kỳ
//!   vọng của SDK, chứ không phải vì nó chọn được model.

use crate::{AppState, agent};
use hyper::body::HttpBody as _;
use hyper::service::{make_service_fn, service_fn};
use hyper::{Body, Method, Request, Response, Server, StatusCode};
use sha2::{Digest, Sha256};
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use tracing::{info, warn};

/// Tên biến môi trường chứa Bearer token cho bề mặt OpenAI HTTP.
pub const OPENAI_TOKEN_ENV: &str = "LIVA_OPENAI_TOKEN";
/// Biến môi trường ngân sách thời gian sinh cho API kiểu OpenAI (ms, mặc định TẮT — K62 / TK E).
pub const OPENAI_GEN_TIMEOUT_MS_ENV: &str = "LIVA_OPENAI_GEN_TIMEOUT_MS";
/// Biến môi trường ngân sách thời gian sinh dùng chung nếu chưa đặt biến riêng.
pub const SHARED_GEN_TIME_BUDGET_MS_ENV: &str = "LIVA_GEN_TIME_BUDGET_MS";
/// Lý do kết thúc khi lượt sinh dừng do chạm ngân sách thời gian.
pub const FINISH_REASON_TIME_BUDGET: &str = "time_budget";

/// Độ dài tối thiểu (theo số ký tự) của `LIVA_OPENAI_TOKEN`.
pub const MIN_TOKEN_LEN: usize = 32;

/// Chủ sở hữu bộ nhớ cho lưu lượng đi qua bề mặt này. Tách khỏi `local` để API
/// không trộn ký ức vào hội thoại cục bộ của người dùng.
const MEMORY_OWNER: &str = "openai_api";
const MEMORY_CONVERSATION: &str = "default";

/// Tên model báo ra ở `/v1/models` khi request không nêu tên nào.
const DEFAULT_MODEL_ID: &str = "liva-local";

/// Chặn thân request phình. Prompt dài nhất vẫn thừa chỗ; mục đích là để một
/// client hỏng không kéo được cả tiến trình vào chỗ hết bộ nhớ.
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;

/// Kiểm tra tính hợp lệ của `LIVA_OPENAI_TOKEN` (tách thuần để test không đụng env).
fn validate_token(raw: Option<&str>) -> Result<String, &'static str> {
    let Some(token) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Err("thiếu biến môi trường LIVA_OPENAI_TOKEN (cần tối thiểu 32 ký tự)");
    };
    if token.chars().count() < MIN_TOKEN_LEN {
        return Err("LIVA_OPENAI_TOKEN ngắn hơn 32 ký tự");
    }
    Ok(token.to_string())
}

fn configured_addr_from(
    port_var: Option<&str>,
    host_var: Option<&str>,
    token_var: Option<&str>,
) -> Option<SocketAddr> {
    let port: u16 = port_var?.trim().parse().ok()?;
    let host = host_var
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("127.0.0.1");
    let addr: SocketAddr = match format!("{host}:{port}").parse() {
        Ok(addr) => addr,
        Err(error) => {
            warn!("LIVA_OPENAI_PORT đặt rồi nhưng địa chỉ không hợp lệ: {error}");
            return None;
        }
    };
    if let Err(reason) = validate_token(token_var) {
        warn!("LIVA_OPENAI_PORT đã đặt nhưng {reason}; không khởi động OpenAI API");
        return None;
    }
    Some(addr)
}

/// Địa chỉ bề mặt này sẽ bind, hoặc `None` khi chưa bật hoặc thiếu token hợp lệ.
///
/// Bật bằng `LIVA_OPENAI_PORT` kèm `LIVA_OPENAI_TOKEN` (>= 32 ký tự). Host dùng
/// chung `LIVA_SERVER_HOST` với gateway (mặc định `127.0.0.1`).
pub fn configured_addr() -> Option<SocketAddr> {
    let port = std::env::var("LIVA_OPENAI_PORT").ok();
    let host = std::env::var("LIVA_SERVER_HOST").ok();
    let token = std::env::var(OPENAI_TOKEN_ENV).ok();
    configured_addr_from(port.as_deref(), host.as_deref(), token.as_deref())
}

/// So sánh hai chuỗi byte theo thời gian hằng bằng cách băm SHA-256 trước khi
/// gập XOR toàn bộ 32 byte kèm XOR độ dài — tránh nhánh sớm theo nội dung token.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let da: [u8; 32] = Sha256::digest(a).into();
    let db: [u8; 32] = Sha256::digest(b).into();
    let mut diff: u8 = 0;
    for (x, y) in da.iter().zip(db.iter()) {
        diff |= std::hint::black_box(*x ^ *y);
    }
    let len_diff = std::hint::black_box(a.len() ^ b.len());
    std::hint::black_box(diff == 0) & std::hint::black_box(len_diff == 0)
}

fn verify_bearer_auth(headers: &hyper::HeaderMap, expected_token: &str) -> bool {
    let mut all = headers.get_all(hyper::header::AUTHORIZATION).iter();
    let Some(value) = all.next() else {
        return false;
    };
    if all.next().is_some() {
        return false;
    }
    let Ok(raw) = value.to_str() else {
        return false;
    };
    if raw.len() <= 7 || !raw[..7].eq_ignore_ascii_case("bearer ") {
        return false;
    }
    let provided = &raw[7..];
    !provided.is_empty() && constant_time_eq(provided.as_bytes(), expected_token.as_bytes())
}

fn is_valid_port_suffix(port: &str) -> bool {
    !port.is_empty()
        && port.bytes().all(|b| b.is_ascii_digit())
        && port.parse::<u16>().is_ok_and(|p| p > 0)
}

fn is_loopback_host_header(host: &str) -> bool {
    if host.is_empty() || host.bytes().any(|b| b.is_ascii_control() || b == b' ') {
        return false;
    }
    if let Some(rest) = host.strip_prefix('[') {
        let Some((inner, after)) = rest.split_once(']') else {
            return false;
        };
        if inner != "::1" {
            return false;
        }
        return after.is_empty() || after.strip_prefix(':').is_some_and(is_valid_port_suffix);
    }
    match host.split_once(':') {
        Some((name, port)) => {
            is_valid_port_suffix(port)
                && (name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost"))
        }
        None => host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost"),
    }
}

fn has_valid_loopback_host(headers: &hyper::HeaderMap) -> bool {
    let mut all = headers.get_all(hyper::header::HOST).iter();
    let Some(value) = all.next() else {
        return false;
    };
    if all.next().is_some() {
        return false;
    }
    value.to_str().is_ok_and(is_loopback_host_header)
}

fn has_json_content_type(headers: &hyper::HeaderMap) -> bool {
    let mut all = headers.get_all(hyper::header::CONTENT_TYPE).iter();
    let Some(value) = all.next() else {
        return false;
    };
    if all.next().is_some() {
        return false;
    }
    let Ok(raw) = value.to_str() else {
        return false;
    };
    raw.split(';')
        .next()
        .map(str::trim)
        .is_some_and(|mime| mime.eq_ignore_ascii_case("application/json"))
}

/// Chạy máy chủ tới khi tiến trình dừng (chỉ khởi động khi `LIVA_OPENAI_TOKEN` hợp lệ).
pub async fn serve(state: Arc<AppState>, addr: SocketAddr) -> Result<(), String> {
    let raw_token = std::env::var(OPENAI_TOKEN_ENV).ok();
    let token = match validate_token(raw_token.as_deref()) {
        Ok(token) => Arc::new(token),
        Err(reason) => {
            warn!("Không khởi động OpenAI API: {reason}");
            return Err(format!("Không khởi động OpenAI API: {reason}"));
        }
    };
    serve_with_token(state, addr, token).await
}

async fn serve_with_token(
    state: Arc<AppState>,
    addr: SocketAddr,
    expected_token: Arc<String>,
) -> Result<(), String> {
    let enforce_loopback_host = addr.ip().is_loopback();
    let make_service = make_service_fn(move |_conn| {
        let state = Arc::clone(&state);
        let expected_token = Arc::clone(&expected_token);
        async move {
            Ok::<_, Infallible>(service_fn(move |req| {
                let state = Arc::clone(&state);
                let expected_token = Arc::clone(&expected_token);
                async move {
                    Ok::<_, Infallible>(
                        route_with_policy(state, req, &expected_token, enforce_loopback_host).await,
                    )
                }
            }))
        }
    });

    info!("OpenAI-compatible API listening on http://{addr}/v1");
    Server::bind(&addr)
        .serve(make_service)
        .await
        .map_err(|error| format!("OpenAI API server dừng: {error}"))
}

async fn route_with_policy(
    state: Arc<AppState>,
    req: Request<Body>,
    expected_token: &str,
    enforce_loopback_host: bool,
) -> Response<Body> {
    if req.headers().contains_key(hyper::header::ORIGIN) {
        return loi(
            StatusCode::FORBIDDEN,
            "Không chấp nhận request có header Origin",
            "invalid_request_error",
        );
    }

    if enforce_loopback_host && !has_valid_loopback_host(req.headers()) {
        return loi(
            StatusCode::FORBIDDEN,
            "Header Host không hợp lệ cho địa chỉ loopback",
            "invalid_request_error",
        );
    }

    if expected_token.is_empty() || !verify_bearer_auth(req.headers(), expected_token) {
        return loi_unauthorized("Thiếu hoặc sai Authorization Bearer token");
    }

    let method = req.method().clone();
    let path = req.uri().path().to_string();

    match (&method, path.as_str()) {
        (&Method::GET, "/v1/models") => list_models(),
        (&Method::POST, "/v1/chat/completions") => match read_body(req).await {
            Ok(body) => chat_completions(state, body).await,
            Err(response) => response,
        },
        (&Method::POST, "/v1/audio/speech") => match read_body(req).await {
            Ok(body) => audio_speech(state, body).await,
            Err(response) => response,
        },
        _ => loi(
            StatusCode::NOT_FOUND,
            &format!("Không có đường dẫn {method} {path}"),
            "invalid_request_error",
        ),
    }
}

// ─── Đọc thân request ───────────────────────────────────────────────────────

async fn read_body(req: Request<Body>) -> Result<serde_json::Value, Response<Body>> {
    read_body_with_limit(req, MAX_BODY_BYTES).await
}

async fn read_body_with_limit(
    req: Request<Body>,
    max_bytes: usize,
) -> Result<serde_json::Value, Response<Body>> {
    if !has_json_content_type(req.headers()) {
        return Err(loi(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Yêu cầu Content-Type: application/json",
            "invalid_request_error",
        ));
    }

    // Chặn theo Content-Length TRƯỚC khi đọc: từ chối sớm rẻ hơn nhiều so với
    // đọc từng chunk rồi mới ngắt.
    if let Some(len) = req
        .headers()
        .get(hyper::header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<usize>().ok())
        && len > max_bytes
    {
        return Err(loi(
            StatusCode::PAYLOAD_TOO_LARGE,
            &format!("Thân request vượt {max_bytes} byte"),
            "invalid_request_error",
        ));
    }

    // Đọc từng chunk và kiểm ngưỡng tích luỹ ngay để `Transfer-Encoding: chunked`
    // không thể bơm bộ nhớ vượt trần trước khi bị từ chối.
    let mut body = req.into_body();
    let mut buf = Vec::new();
    while let Some(next) = body.data().await {
        let chunk = next.map_err(|e| {
            loi(
                StatusCode::BAD_REQUEST,
                &format!("Không đọc được thân request: {e}"),
                "invalid_request_error",
            )
        })?;
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(loi(
                StatusCode::PAYLOAD_TOO_LARGE,
                &format!("Thân request vượt {max_bytes} byte"),
                "invalid_request_error",
            ));
        }
        buf.extend_from_slice(&chunk);
    }

    serde_json::from_slice(&buf).map_err(|e| {
        loi(
            StatusCode::BAD_REQUEST,
            &format!("JSON không hợp lệ: {e}"),
            "invalid_request_error",
        )
    })
}

// ─── GET /v1/models ─────────────────────────────────────────────────────────

/// N14: Đọc trần token từ body. `max_completion_tokens` (mới) thắng `max_tokens` (cũ);
/// giá trị không phải số nguyên dương (0, âm, chuỗi, số thực) bị bỏ qua.
fn doc_tran_token(body: &serde_json::Value) -> Option<u64> {
    ["max_completion_tokens", "max_tokens"]
        .iter()
        .find_map(|key| body[*key].as_u64().filter(|&n| n > 0))
}

/// N14: Dịch `stop_reason` (serde của `StopReason`) sang `finish_reason` của OpenAI.
/// Chỉ `MaxTokens` là `"length"`; thiếu hoặc không đọc được thì `"stop"`.
fn finish_reason(stop_reason: &serde_json::Value) -> &'static str {
    match serde_json::from_value::<crate::llm::StopReason>(stop_reason.clone()) {
        Ok(crate::llm::StopReason::MaxTokens) => "length",
        _ => "stop",
    }
}

/// Đọc ngân sách thời gian sinh (ms) cho API kiểu OpenAI.
/// Không đặt / rỗng / `"0"` / giá trị không hợp lệ → `None` (tắt, không cắt).
fn parse_openai_gen_time_budget_ms(
    primary: Option<&str>,
    fallback: Option<&str>,
) -> Option<std::time::Duration> {
    let parse_one = |name: &str, raw: Option<&str>| -> Option<std::time::Duration> {
        let trimmed = raw.map(str::trim).filter(|s| !s.is_empty())?;
        if trimmed == "0" {
            return None;
        }
        match trimmed.parse::<u64>() {
            Ok(ms) if ms > 0 => Some(std::time::Duration::from_millis(ms)),
            _ => {
                warn!(
                    "OpenAI API: {name}='{trimmed}' không phải số nguyên dương (ms) — giữ tắt ngân sách thời gian"
                );
                None
            }
        }
    };
    if let Some(raw) = primary.map(str::trim).filter(|s| !s.is_empty()) {
        return parse_one(OPENAI_GEN_TIMEOUT_MS_ENV, Some(raw));
    }
    parse_one(SHARED_GEN_TIME_BUDGET_MS_ENV, fallback)
}

fn openai_gen_time_budget() -> Option<std::time::Duration> {
    let primary = std::env::var(OPENAI_GEN_TIMEOUT_MS_ENV).ok();
    let fallback = std::env::var(SHARED_GEN_TIME_BUDGET_MS_ENV).ok();
    parse_openai_gen_time_budget_ms(primary.as_deref(), fallback.as_deref())
}

fn extract_visible_openai_token(raw: &str) -> Option<String> {
    let parsed: serde_json::Value = serde_json::from_str(raw).ok()?;
    let data = parsed.get("data")?;
    if data.get("done").and_then(|v| v.as_bool()) == Some(true)
        || data.get("is_thought").and_then(|v| v.as_bool()) == Some(true)
    {
        return None;
    }
    let token = data.get("token").and_then(|v| v.as_str())?;
    (!token.is_empty()).then(|| token.to_string())
}

/// Gom token cho nhánh non-stream của OpenAI API khi bật ngân sách thời gian.
/// Hết hạn thì `drop(token_rx)` để đóng kênh riêng của đúng request này (không gọi
/// `llm::engine::request_cancel()` toàn cục), dừng `CompletionStream` và trả phần đã có.
async fn collect_non_stream_with_budget(
    mut token_rx: tokio::sync::mpsc::Receiver<String>,
    budget: Option<std::time::Duration>,
) -> (String, usize, bool) {
    let mut accumulated = String::new();
    let mut chunks = 0usize;
    match budget {
        None => {
            while let Some(raw) = token_rx.recv().await {
                if let Some(piece) = extract_visible_openai_token(&raw) {
                    accumulated.push_str(&piece);
                    chunks += 1;
                }
            }
            (accumulated, chunks, false)
        }
        Some(limit) => {
            let sleep = tokio::time::sleep(limit);
            tokio::pin!(sleep);
            loop {
                tokio::select! {
                    biased;
                    _ = &mut sleep => {
                        drop(token_rx);
                        return (accumulated, chunks, true);
                    }
                    maybe_raw = token_rx.recv() => {
                        match maybe_raw {
                            Some(raw) => {
                                if let Some(piece) = extract_visible_openai_token(&raw) {
                                    accumulated.push_str(&piece);
                                    chunks += 1;
                                }
                            }
                            None => return (accumulated, chunks, false),
                        }
                    }
                }
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum SsePumpOutcome {
    Completed,
    TimedOut,
    ClientDisconnected,
}

async fn pump_sse_tokens_with_budget<F>(
    mut token_rx: tokio::sync::mpsc::Receiver<String>,
    sse_tx: &tokio::sync::mpsc::Sender<Result<String, std::io::Error>>,
    budget: Option<std::time::Duration>,
    khung: &F,
) -> SsePumpOutcome
where
    F: Fn(serde_json::Value, Option<&str>) -> String,
{
    // Bộ lọc phải sống QUA CẢ vòng lặp, không dựng lại mỗi mẩu: một tag có
    // thể bị cắt đôi giữa hai token (`[wa` + `ve]`), và một bộ lọc mới mỗi
    // mẩu sẽ không bao giờ ghép được hai nửa đó.
    let mut filter = crate::tts::AvatarSpeechFilter::default();

    let flush_tail = |filter: &mut crate::tts::AvatarSpeechFilter| -> Option<String> {
        let tail = filter.finish();
        (!tail.is_empty()).then_some(tail)
    };

    match budget {
        None => {
            while let Some(raw) = token_rx.recv().await {
                let Some(token) = extract_visible_openai_token(&raw) else {
                    continue;
                };
                let sach = filter.push(&token);
                if sach.is_empty() {
                    continue;
                }
                if sse_tx
                    .send(Ok(khung(serde_json::json!({ "content": sach }), None)))
                    .await
                    .is_err()
                {
                    drop(token_rx);
                    return SsePumpOutcome::ClientDisconnected;
                }
            }
            if let Some(tail) = flush_tail(&mut filter) {
                let _ = sse_tx
                    .send(Ok(khung(serde_json::json!({ "content": tail }), None)))
                    .await;
            }
            SsePumpOutcome::Completed
        }
        Some(limit) => {
            let sleep = tokio::time::sleep(limit);
            tokio::pin!(sleep);
            loop {
                tokio::select! {
                    biased;
                    _ = &mut sleep => {
                        // Đóng kênh riêng của đúng request này; không gọi request_cancel() toàn cục.
                        drop(token_rx);
                        if let Some(tail) = flush_tail(&mut filter) {
                            let _ = sse_tx
                                .send(Ok(khung(serde_json::json!({ "content": tail }), None)))
                                .await;
                        }
                        return SsePumpOutcome::TimedOut;
                    }
                    maybe_raw = token_rx.recv() => {
                        match maybe_raw {
                            Some(raw) => {
                                let Some(token) = extract_visible_openai_token(&raw) else {
                                    continue;
                                };
                                let sach = filter.push(&token);
                                if sach.is_empty() {
                                    continue;
                                }
                                if sse_tx
                                    .send(Ok(khung(serde_json::json!({ "content": sach }), None)))
                                    .await
                                    .is_err()
                                {
                                    drop(token_rx);
                                    return SsePumpOutcome::ClientDisconnected;
                                }
                            }
                            None => {
                                if let Some(tail) = flush_tail(&mut filter) {
                                    let _ = sse_tx
                                        .send(Ok(khung(serde_json::json!({ "content": tail }), None)))
                                        .await;
                                }
                                return SsePumpOutcome::Completed;
                            }
                        }
                    }
                }
            }
        }
    }
}

fn list_models() -> Response<Body> {
    json_ok(serde_json::json!({
        "object": "list",
        "data": [{
            "id": DEFAULT_MODEL_ID,
            "object": "model",
            "created": now_unix(),
            "owned_by": "liva",
        }],
    }))
}

// ─── POST /v1/chat/completions ──────────────────────────────────────────────

async fn chat_completions(state: Arc<AppState>, body: serde_json::Value) -> Response<Body> {
    if !body["messages"].is_array() {
        return loi(
            StatusCode::BAD_REQUEST,
            "Thiếu mảng 'messages'",
            "invalid_request_error",
        );
    }

    let model = body["model"]
        .as_str()
        .unwrap_or(DEFAULT_MODEL_ID)
        .to_string();
    let streaming = body["stream"].as_bool().unwrap_or(false);
    let id = format!("chatcmpl-{}", uuid::Uuid::new_v4().simple());

    let scope = match agent::graph::ConversationMemoryScope::new(MEMORY_OWNER, MEMORY_CONVERSATION)
    {
        Ok(scope) => scope,
        Err(error) => {
            return loi(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error,
                "internal_server_error",
            );
        }
    };

    // Chỉ chuyển tiếp những tham số lõi thật sự đọc. Gửi nguyên `body` sang sẽ
    // im lặng nuốt các trường OpenAI mà LIVA không hiểu và làm người gọi tưởng
    // chúng có tác dụng.
    let mut payload = serde_json::json!({
        "messages": body["messages"].clone(),
        "stream": streaming,
    });
    if let Some(t) = body["temperature"].as_f64() {
        payload["temperature"] = serde_json::json!(t);
    }
    if let Some(p) = body["top_p"].as_f64() {
        payload["top_p"] = serde_json::json!(p);
    }
    // N14: Chuyển tiếp max_tokens / max_completion_tokens cho trần token sinh.
    // OpenAI API dùng `max_completion_tokens` (mới) và `max_tokens` (cũ); ưu tiên
    // bản mới nếu cả hai đều có.
    if let Some(mt) = doc_tran_token(&body) {
        payload["max_tokens"] = serde_json::json!(mt);
    }

    let time_budget = openai_gen_time_budget();
    if streaming {
        stream_completion(state, payload, scope, id, model, time_budget)
    } else if let Some(budget) = time_budget {
        non_stream_completion_with_budget(state, payload, scope, id, model, budget).await
    } else {
        match crate::handle_chat_completion_scoped(
            state,
            payload,
            None,
            None,
            scope,
            crate::agent::graph::turn_record::OPENAI_ENTRY_PATH,
        )
        .await
        {
            Ok(result) => {
                // N14: Dịch stop_reason → finish_reason theo chuẩn OpenAI.
                let finish_reason = finish_reason(&result["stop_reason"]);
                json_ok(serde_json::json!({
                    "id": id,
                    "object": "chat.completion",
                    "created": now_unix(),
                    "model": model,
                    "choices": [{
                        "index": 0,
                        "message": {
                            "role": "assistant",
                            "content": loc_tag_avatar(result["text"].as_str().unwrap_or_default()),
                        },
                        "finish_reason": finish_reason,
                    }],
                    "usage": {
                        "prompt_tokens": result["usage"]["prompt_tokens"].as_u64().unwrap_or(0),
                        "completion_tokens": result["usage"]["completion_tokens"].as_u64().unwrap_or(0),
                        "total_tokens": result["usage"]["total_tokens"].as_u64().unwrap_or(0),
                    },
                }))
            }
            Err(error) => loi(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error,
                "internal_server_error",
            ),
        }
    }
}

async fn non_stream_completion_with_budget(
    state: Arc<AppState>,
    mut payload: serde_json::Value,
    scope: agent::graph::ConversationMemoryScope,
    id: String,
    model: String,
    budget: std::time::Duration,
) -> Response<Body> {
    payload["stream"] = serde_json::json!(true);
    let (token_tx, token_rx) = tokio::sync::mpsc::channel::<String>(64);
    let req_id = uuid::Uuid::new_v4().to_string();
    let completion = tokio::spawn(crate::handle_chat_completion_scoped(
        state,
        payload,
        Some(token_tx),
        Some(req_id),
        scope,
        crate::agent::graph::turn_record::OPENAI_ENTRY_PATH,
    ));

    let (partial, chunks, timed_out) = collect_non_stream_with_budget(token_rx, Some(budget)).await;
    if timed_out {
        warn!(
            "OpenAI non-stream hết ngân sách thời gian sinh ({} ms), trả phần đã có ({} mẩu) với finish_reason={}",
            budget.as_millis(),
            chunks,
            FINISH_REASON_TIME_BUDGET
        );
        return json_ok(serde_json::json!({
            "id": id,
            "object": "chat.completion",
            "created": now_unix(),
            "model": model,
            "choices": [{
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": loc_tag_avatar(&partial),
                },
                "finish_reason": FINISH_REASON_TIME_BUDGET,
            }],
            "usage": {
                "prompt_tokens": 0,
                "completion_tokens": chunks,
                "total_tokens": chunks,
            },
        }));
    }

    match completion.await {
        Ok(Ok(result)) => {
            let finish_reason = finish_reason(&result["stop_reason"]);
            json_ok(serde_json::json!({
                "id": id,
                "object": "chat.completion",
                "created": now_unix(),
                "model": model,
                "choices": [{
                    "index": 0,
                    "message": {
                        "role": "assistant",
                        "content": loc_tag_avatar(result["text"].as_str().unwrap_or_default()),
                    },
                    "finish_reason": finish_reason,
                }],
                "usage": {
                    "prompt_tokens": result["usage"]["prompt_tokens"].as_u64().unwrap_or(0),
                    "completion_tokens": result["usage"]["completion_tokens"].as_u64().unwrap_or(0),
                    "total_tokens": result["usage"]["total_tokens"].as_u64().unwrap_or(0),
                },
            }))
        }
        Ok(Err(error)) => loi(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error,
            "internal_server_error",
        ),
        Err(error) => loi(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("Tác vụ sinh hỏng: {error}"),
            "internal_server_error",
        ),
    }
}

/// Biến luồng `IpcResponse` của lõi thành Server-Sent Events kiểu OpenAI.
fn stream_completion(
    state: Arc<AppState>,
    payload: serde_json::Value,
    scope: agent::graph::ConversationMemoryScope,
    id: String,
    model: String,
    time_budget: Option<std::time::Duration>,
) -> Response<Body> {
    // `loi_tx` mang từng dòng SSE đã định dạng sẵn. Hai kênh chứ không một:
    // lõi nói ngôn ngữ `IpcResponse`, còn dây ra nói SSE — dịch ở giữa để không
    // bên nào phải biết bên kia.
    let (sse_tx, sse_rx) = tokio::sync::mpsc::channel::<Result<String, std::io::Error>>(64);
    let (token_tx, token_rx) = tokio::sync::mpsc::channel::<String>(64);

    let created = now_unix();
    let khung = move |delta: serde_json::Value, finish: Option<&str>| {
        format!(
            "data: {}\n\n",
            serde_json::json!({
                "id": id,
                "object": "chat.completion.chunk",
                "created": created,
                "model": model,
                "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }],
            })
        )
    };

    tokio::spawn(async move {
        let req_id = uuid::Uuid::new_v4().to_string();
        let completion = tokio::spawn(crate::handle_chat_completion_scoped(
            state,
            payload,
            Some(token_tx),
            Some(req_id),
            scope,
            crate::agent::graph::turn_record::OPENAI_ENTRY_PATH,
        ));

        // Mẩu đầu tiên khai `role` — SDK của OpenAI trông đợi đúng thứ tự này.
        let _ = sse_tx
            .send(Ok(khung(serde_json::json!({ "role": "assistant" }), None)))
            .await;

        match pump_sse_tokens_with_budget(token_rx, &sse_tx, time_budget, &khung).await {
            SsePumpOutcome::ClientDisconnected => return,
            SsePumpOutcome::TimedOut => {
                if let Some(budget) = time_budget {
                    warn!(
                        "OpenAI stream hết ngân sách thời gian sinh ({} ms), đóng luồng với finish_reason={}",
                        budget.as_millis(),
                        FINISH_REASON_TIME_BUDGET
                    );
                }
                let _ = sse_tx
                    .send(Ok(khung(
                        serde_json::json!({}),
                        Some(FINISH_REASON_TIME_BUDGET),
                    )))
                    .await;
                let _ = sse_tx.send(Ok("data: [DONE]\n\n".to_string())).await;
                return;
            }
            SsePumpOutcome::Completed => {}
        }

        // `token_rx` cạn nghĩa là lượt sinh đã xong HOẶC hỏng. Phải chờ kết quả
        // thật để không đóng luồng bằng "stop" trong khi nó thất bại.
        match completion.await {
            Ok(Ok(result)) => {
                // N14: Dịch stop_reason → finish_reason cho SSE.
                let finish_reason = finish_reason(&result["stop_reason"]);
                let _ = sse_tx
                    .send(Ok(khung(serde_json::json!({}), Some(finish_reason))))
                    .await;
            }
            Ok(Err(error)) => {
                warn!("OpenAI stream lỗi: {error}");
                let _ = sse_tx
                    .send(Ok(format!(
                        "data: {}\n\n",
                        serde_json::json!({ "error": { "message": error, "type": "internal_server_error" } })
                    )))
                    .await;
            }
            Err(error) => warn!("OpenAI stream task hỏng: {error}"),
        }
        let _ = sse_tx.send(Ok("data: [DONE]\n\n".to_string())).await;
    });

    let stream = futures_util::stream::unfold(sse_rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    });

    Response::builder()
        .status(StatusCode::OK)
        .header(hyper::header::CONTENT_TYPE, "text/event-stream")
        .header(hyper::header::CACHE_CONTROL, "no-cache")
        .body(Body::wrap_stream(stream))
        .expect("khung SSE tĩnh luôn hợp lệ")
}

// ─── POST /v1/audio/speech ──────────────────────────────────────────────────

async fn audio_speech(state: Arc<AppState>, body: serde_json::Value) -> Response<Body> {
    let Some(input) = body["input"].as_str().map(str::to_string) else {
        return loi(
            StatusCode::BAD_REQUEST,
            "Thiếu 'input'",
            "invalid_request_error",
        );
    };
    if input.trim().is_empty() {
        return loi(
            StatusCode::BAD_REQUEST,
            "'input' rỗng",
            "invalid_request_error",
        );
    }

    // Chỉ WAV. `response_format` khác (mp3/opus/aac) cần bộ mã hoá mà lõi không
    // có — từ chối thẳng còn hơn trả WAV dán nhãn mp3.
    match body["response_format"].as_str() {
        None | Some("wav") | Some("pcm") => {}
        Some(khac) => {
            return loi(
                StatusCode::BAD_REQUEST,
                &format!("response_format '{khac}' chưa hỗ trợ; chỉ có 'wav'"),
                "invalid_request_error",
            );
        }
    }

    let plan = {
        let guard = state.tts.lock().await;
        let Some(manager) = guard.as_ref() else {
            return loi(
                StatusCode::SERVICE_UNAVAILABLE,
                "TTS chưa khởi tạo — thiếu model weights?",
                "internal_server_error",
            );
        };
        manager.synthesis_plan(&input)
    };
    let Some(plan) = plan else {
        return loi(
            StatusCode::BAD_REQUEST,
            "Không tổng hợp được: 'input' không còn nội dung đọc được sau khi chuẩn hoá",
            "invalid_request_error",
        );
    };

    // Tổng hợp là việc nặng CPU và đồng bộ — đẩy khỏi luồng runtime.
    match tokio::task::spawn_blocking(move || plan.synthesize(|| false)).await {
        Ok(Ok(outcome)) => {
            let wav = wav_tu_f32(&outcome.samples, outcome.sample_rate);
            Response::builder()
                .status(StatusCode::OK)
                .header(hyper::header::CONTENT_TYPE, "audio/wav")
                .body(Body::from(wav))
                .expect("khung WAV tĩnh luôn hợp lệ")
        }
        Ok(Err(error)) => loi(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error,
            "internal_server_error",
        ),
        Err(error) => loi(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("Tác vụ tổng hợp hỏng: {error}"),
            "internal_server_error",
        ),
    }
}

/// Đóng gói PCM f32 thành WAV 16-bit mono.
///
/// Tự viết thay vì kéo một crate: WAV không nén chỉ là 44 byte header cộng mẫu,
/// và thêm một dependency cho ngần đó là đắt hơn nhiều so với đoạn mã này.
pub(crate) fn wav_tu_f32(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    const BITS: u16 = 16;
    const CHANNELS: u16 = 1;
    let byte_rate = sample_rate * u32::from(CHANNELS) * u32::from(BITS / 8);
    let data_len = (samples.len() * usize::from(BITS / 8)) as u32;

    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // cỡ khối fmt
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM không nén
    out.extend_from_slice(&CHANNELS.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&(CHANNELS * BITS / 8).to_le_bytes()); // block align
    out.extend_from_slice(&BITS.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());

    for sample in samples {
        // Kẹp TRƯỚC khi đổi kiểu. Thiếu bước này thì một mẫu vượt biên sẽ cuộn
        // vòng qua i16 và biến thành tiếng nổ ở đúng chỗ to nhất.
        let clamped = sample.clamp(-1.0, 1.0);
        out.extend_from_slice(&((clamped * i16::MAX as f32) as i16).to_le_bytes());
    }
    out
}

// ─── Tiện ích ───────────────────────────────────────────────────────────────

/// Gỡ tag điều khiển avatar (`[happy]`, `[wave]`…) khỏi văn bản trả ra ngoài.
///
/// LIVA sinh chúng ở đầu câu trả lời để dẫn biểu cảm 3D. Đường thoại và giao
/// diện đều lọc trước khi dùng; bề mặt này **phải làm y hệt**, vì một công cụ
/// bên ngoài không có cách nào biết `[happy]` là chỉ thị chứ không phải chữ mà
/// LIVA muốn nói. Đo lần đầu 06/08/2026: thiếu bước này thì `message.content`
/// trả về nguyên văn `"[happy][wave] Xin chào bạn nhé."`.
fn loc_tag_avatar(text: &str) -> String {
    let mut filter = crate::tts::AvatarSpeechFilter::default();
    let mut sach = filter.push(text);
    sach.push_str(&filter.finish());
    sach
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn json_ok(value: serde_json::Value) -> Response<Body> {
    Response::builder()
        .status(StatusCode::OK)
        .header(hyper::header::CONTENT_TYPE, "application/json")
        .body(Body::from(value.to_string()))
        .expect("khung JSON tĩnh luôn hợp lệ")
}

/// Lỗi theo đúng hình dạng OpenAI — SDK đọc `error.message`, không đọc thân thô.
fn loi(status: StatusCode, message: &str, kind: &str) -> Response<Body> {
    let body = serde_json::json!({
        "error": { "message": message, "type": kind, "param": null, "code": null }
    });
    Response::builder()
        .status(status)
        .header(hyper::header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .expect("khung lỗi tĩnh luôn hợp lệ")
}

fn loi_unauthorized(message: &str) -> Response<Body> {
    let body = serde_json::json!({
        "error": { "message": message, "type": "invalid_request_error", "param": null, "code": null }
    });
    Response::builder()
        .status(StatusCode::UNAUTHORIZED)
        .header(hyper::header::CONTENT_TYPE, "application/json")
        .header(hyper::header::WWW_AUTHENTICATE, "Bearer")
        .body(Body::from(body.to_string()))
        .expect("khung lỗi 401 tĩnh luôn hợp lệ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn khong_dat_bien_moi_truong_thi_khong_mo_cong() {
        // Không thể đặt/xoá biến môi trường an toàn trong test song song, nên
        // chỉ khẳng định nhánh phân tích: rỗng và rác đều ra None.
        assert!("".trim().parse::<u16>().is_err());
        assert!("khong-phai-so".trim().parse::<u16>().is_err());
        assert_eq!("8003".trim().parse::<u16>().ok(), Some(8003u16));
    }

    #[test]
    fn wav_co_header_44_byte_va_dung_so_mau() {
        let wav = wav_tu_f32(&[0.0, 0.5, -0.5], 24_000);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(wav.len(), 44 + 3 * 2, "3 mẫu 16-bit sau header 44 byte");

        // Cỡ ghi trong header phải khớp thân thật, nếu không trình phát sẽ cắt.
        let riff_size = u32::from_le_bytes([wav[4], wav[5], wav[6], wav[7]]);
        assert_eq!(riff_size as usize, wav.len() - 8);
        let data_size = u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]);
        assert_eq!(data_size as usize, wav.len() - 44);
    }

    #[test]
    fn wav_kep_mau_vuot_bien_thay_vi_cuon_vong() {
        // Đây là hồi quy cho một lỗi kinh điển: `(2.0 * 32767.0) as i16` không
        // cuộn vòng trong Rust (nó bão hoà), nhưng phép nhân trước khi kẹp vẫn
        // làm mất biên độ đúng. Kẹp trước ⇒ đúng đỉnh, không méo.
        let wav = wav_tu_f32(&[2.0, -2.0], 16_000);
        let mau1 = i16::from_le_bytes([wav[44], wav[45]]);
        let mau2 = i16::from_le_bytes([wav[46], wav[47]]);
        assert_eq!(mau1, i16::MAX);
        assert_eq!(mau2, -i16::MAX);
    }

    #[test]
    fn tag_dieu_khien_avatar_khong_ro_ra_ngoai_api() {
        // Hồi quy cho lỗi đo được 06/08/2026: `/v1/chat/completions` trả nguyên
        // văn "[happy][wave] Xin chào bạn nhé." cho client bên ngoài.
        assert_eq!(
            loc_tag_avatar("[happy][wave] Xin chào bạn nhé."),
            "Xin chào bạn nhé."
        );
        // Ngoặc thật giữa câu vẫn phải nguyên vẹn — cùng hợp đồng với U26.
        assert_eq!(
            loc_tag_avatar("Kết quả [2 + 2] là 4."),
            "Kết quả [2 + 2] là 4."
        );
        assert_eq!(loc_tag_avatar("Không có tag."), "Không có tag.");
    }

    #[test]
    fn loi_dung_hinh_dang_openai() {
        let response = loi(StatusCode::NOT_FOUND, "không thấy", "invalid_request_error");
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            response
                .headers()
                .get(hyper::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("application/json")
        );
    }

    // ─── N14: Tests cho đọc max_tokens từ body ─────────────────────────────

    #[test]
    fn doc_max_tokens_tu_body() {
        let body = serde_json::json!({
            "messages": [{"role": "user", "content": "hi"}],
            "max_tokens": 100
        });
        assert_eq!(doc_tran_token(&body), Some(100));
    }

    #[test]
    fn doc_tran_token_bo_qua_gia_tri_khong_hop_le() {
        for v in [
            serde_json::json!(0),
            serde_json::json!(-5),
            serde_json::json!("100"),
            serde_json::json!(1.5),
            serde_json::Value::Null,
        ] {
            assert_eq!(
                doc_tran_token(&serde_json::json!({ "max_tokens": v })),
                None
            );
        }
        // max_completion_tokens không hợp lệ thì rơi về max_tokens hợp lệ.
        let body = serde_json::json!({"max_completion_tokens": 0, "max_tokens": 7});
        assert_eq!(doc_tran_token(&body), Some(7));
    }

    #[test]
    fn finish_reason_anh_xa_stop_reason() {
        use crate::llm::StopReason;
        let v = |r: StopReason| serde_json::to_value(r).unwrap();
        assert_eq!(finish_reason(&v(StopReason::MaxTokens)), "length");
        assert_eq!(finish_reason(&v(StopReason::EndOfTurn)), "stop");
        assert_eq!(finish_reason(&v(StopReason::CallbackStopped)), "stop");
        assert_eq!(finish_reason(&v(StopReason::ByteLimit)), "stop");
        assert_eq!(finish_reason(&serde_json::Value::Null), "stop");
    }

    #[test]
    fn max_completion_tokens_uu_tien_hon_max_tokens() {
        let body = serde_json::json!({
            "messages": [{"role": "user", "content": "hi"}],
            "max_tokens": 100,
            "max_completion_tokens": 50
        });
        assert_eq!(doc_tran_token(&body), Some(50));
    }

    #[test]
    fn khong_co_max_tokens_thi_none() {
        let body = serde_json::json!({
            "messages": [{"role": "user", "content": "hi"}],
        });
        assert_eq!(doc_tran_token(&body), None);
    }

    fn test_app_state() -> Arc<AppState> {
        let db = crate::db::DatabasePool::new_in_memory().expect("in-memory database");
        let stt_manager = crate::stt::SttManager::new("non-existent-model");
        let mock_capturer = Arc::new(crate::vision::capture::MockScreenCapturer::new(
            64,
            64,
            crate::vision::capture::PixelFormat::Rgba,
        ));
        Arc::new(AppState {
            db,
            crypto: crate::crypto::EncryptionEngine::new("00000000000000000000000000000000"),
            stt: tokio::sync::Mutex::new(stt_manager),
            tts: tokio::sync::Mutex::new(None),
            tts_player: crate::tts::audio::TtsAudioPlayer::new(None),
            llm: AppState::mock_llm(),
            vad: tokio::sync::Mutex::new(None),
            denoiser: tokio::sync::Mutex::new(None),
            turn_shadow: tokio::sync::Mutex::new(None),
            aec: tokio::sync::Mutex::new(None),
            mcp_server: Arc::new(crate::mcp::server::NativeMcpServer::new("test_vault")),
            embedder: AppState::empty_embedder(),
            vision: tokio::sync::Mutex::new(crate::vision::VisionManager::new(
                mock_capturer,
                crate::vision::VisionConfig::default(),
            )),
            active_recall: Arc::new(crate::active_recall::ActiveRecallManager::new()),
            cua: AppState::mock_cua(),
        })
    }

    const TEST_TOKEN: &str = "0123456789abcdef0123456789abcdef";

    #[tokio::test]
    async fn route_tu_choi_khong_co_bearer_token() {
        let req = Request::builder()
            .method(Method::GET)
            .uri("/v1/models")
            .header(hyper::header::HOST, "127.0.0.1:8003")
            .body(Body::empty())
            .unwrap();
        let resp = route_with_policy(test_app_state(), req, TEST_TOKEN, true).await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            resp.headers()
                .get(hyper::header::WWW_AUTHENTICATE)
                .and_then(|v| v.to_str().ok()),
            Some("Bearer")
        );
    }

    #[tokio::test]
    async fn route_tu_choi_header_origin() {
        let req = Request::builder()
            .method(Method::GET)
            .uri("/v1/models")
            .header(hyper::header::HOST, "127.0.0.1:8003")
            .header(hyper::header::ORIGIN, "https://example.com")
            .header(hyper::header::AUTHORIZATION, format!("Bearer {TEST_TOKEN}"))
            .body(Body::empty())
            .unwrap();
        let resp = route_with_policy(test_app_state(), req, TEST_TOKEN, true).await;
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn route_tu_choi_host_khong_phai_loopback() {
        let req = Request::builder()
            .method(Method::GET)
            .uri("/v1/models")
            .header(hyper::header::HOST, "evil.example:8003")
            .header(hyper::header::AUTHORIZATION, format!("Bearer {TEST_TOKEN}"))
            .body(Body::empty())
            .unwrap();
        let resp = route_with_policy(test_app_state(), req, TEST_TOKEN, true).await;
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn route_tu_choi_content_type_khong_phai_json() {
        let req = Request::builder()
            .method(Method::POST)
            .uri("/v1/chat/completions")
            .header(hyper::header::HOST, "127.0.0.1:8003")
            .header(hyper::header::AUTHORIZATION, format!("Bearer {TEST_TOKEN}"))
            .header(hyper::header::CONTENT_TYPE, "text/plain")
            .body(Body::from("{}"))
            .unwrap();
        let resp = route_with_policy(test_app_state(), req, TEST_TOKEN, true).await;
        assert_eq!(resp.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }

    #[tokio::test]
    async fn read_body_ngat_som_chunked_vuot_tran_khong_doc_tiep() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let (mut tx, body) = Body::channel();
        let sent_chunks = Arc::new(AtomicUsize::new(0));
        let sent_clone = Arc::clone(&sent_chunks);

        let producer = tokio::spawn(async move {
            for _ in 0..10 {
                let chunk = hyper::body::Bytes::from(vec![b'a'; 1024 * 1024]);
                if tx.send_data(chunk).await.is_err() {
                    break;
                }
                sent_clone.fetch_add(1, Ordering::SeqCst);
            }
        });

        let req = Request::builder()
            .method(Method::POST)
            .uri("/v1/chat/completions")
            .header(hyper::header::CONTENT_TYPE, "application/json")
            .body(body)
            .unwrap();

        let err_resp = read_body(req)
            .await
            .expect_err("oversized chunked body must fail");
        let _ = producer.await;

        assert_eq!(err_resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
        let total_sent = sent_chunks.load(Ordering::SeqCst);
        assert!(
            total_sent <= 5,
            "streaming reader must abort immediately once > MAX_BODY_BYTES (sent {total_sent}/10 chunks)"
        );
    }

    #[test]
    fn configured_addr_bat_buoc_token_du_32_ky_tu() {
        assert_eq!(
            configured_addr_from(Some("8003"), None, None),
            None,
            "thiếu token không được mở cổng"
        );
        assert_eq!(
            configured_addr_from(Some("8003"), None, Some("   ")),
            None,
            "token rỗng không được mở cổng"
        );
        assert_eq!(
            configured_addr_from(Some("8003"), None, Some(&"a".repeat(31))),
            None,
            "token 31 ký tự không được mở cổng"
        );
        let expected: SocketAddr = "127.0.0.1:8003".parse().unwrap();
        assert_eq!(
            configured_addr_from(Some("8003"), None, Some(TEST_TOKEN)),
            Some(expected)
        );
    }

    #[test]
    fn constant_time_eq_kiem_dung_va_lech() {
        assert!(constant_time_eq(
            TEST_TOKEN.as_bytes(),
            TEST_TOKEN.as_bytes()
        ));
        assert!(!constant_time_eq(
            TEST_TOKEN.as_bytes(),
            b"0123456789abcdef0123456789abcdee"
        ));
        assert!(!constant_time_eq(TEST_TOKEN.as_bytes(), b"short"));
        assert!(constant_time_eq(b"", b""));
    }

    #[test]
    fn kiem_host_loopback_va_content_type() {
        for valid in [
            "127.0.0.1",
            "127.0.0.1:8003",
            "localhost",
            "LOCALHOST:8003",
            "[::1]",
            "[::1]:8003",
        ] {
            assert!(
                is_loopback_host_header(valid),
                "expected valid host: {valid}"
            );
        }
        for invalid in [
            "",
            "evil.com",
            "localhost.evil.com",
            "127.0.0.1.evil.com",
            "127.0.0.1:",
            "127.0.0.1:0",
            "127.0.0.1:abc",
            "[::1]:",
            "[::1]:99999",
            "::1",
        ] {
            assert!(
                !is_loopback_host_header(invalid),
                "expected invalid host: {invalid}"
            );
        }

        let mut json_ct = hyper::HeaderMap::new();
        json_ct.insert(
            hyper::header::CONTENT_TYPE,
            "application/json; charset=utf-8".parse().unwrap(),
        );
        assert!(has_json_content_type(&json_ct));

        let mut plain_ct = hyper::HeaderMap::new();
        plain_ct.insert(hyper::header::CONTENT_TYPE, "text/plain".parse().unwrap());
        assert!(!has_json_content_type(&plain_ct));
    }

    #[tokio::test]
    async fn route_chap_nhan_token_hop_le_va_tu_choi_token_sai() {
        let state = test_app_state();

        let bad_req = Request::builder()
            .method(Method::GET)
            .uri("/v1/models")
            .header(hyper::header::HOST, "localhost:8003")
            .header(
                hyper::header::AUTHORIZATION,
                "Bearer 0123456789abcdef0123456789abcdee",
            )
            .body(Body::empty())
            .unwrap();
        let bad_resp = route_with_policy(Arc::clone(&state), bad_req, TEST_TOKEN, true).await;
        assert_eq!(bad_resp.status(), StatusCode::UNAUTHORIZED);

        let ok_req = Request::builder()
            .method(Method::GET)
            .uri("/v1/models")
            .header(hyper::header::HOST, "[::1]:8003")
            .header(hyper::header::AUTHORIZATION, format!("Bearer {TEST_TOKEN}"))
            .body(Body::empty())
            .unwrap();
        let ok_resp = route_with_policy(Arc::clone(&state), ok_req, TEST_TOKEN, true).await;
        assert_eq!(ok_resp.status(), StatusCode::OK);

        // Non-loopback listener permits custom Host when token + no Origin are valid
        let non_loopback_req = Request::builder()
            .method(Method::GET)
            .uri("/v1/models")
            .header(hyper::header::HOST, "api.internal:8003")
            .header(hyper::header::AUTHORIZATION, format!("Bearer {TEST_TOKEN}"))
            .body(Body::empty())
            .unwrap();
        let ok_non_loopback = route_with_policy(state, non_loopback_req, TEST_TOKEN, false).await;
        assert_eq!(ok_non_loopback.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn read_body_chunked_trong_gioi_han_doc_thanh_cong() {
        let (mut tx, body) = Body::channel();
        tokio::spawn(async move {
            let _ = tx
                .send_data(hyper::body::Bytes::from_static(b"{\"k\":"))
                .await;
            let _ = tx.send_data(hyper::body::Bytes::from_static(b"42}")).await;
        });

        let req = Request::builder()
            .method(Method::POST)
            .uri("/v1/chat/completions")
            .header(
                hyper::header::CONTENT_TYPE,
                "application/json; charset=utf-8",
            )
            .body(body)
            .unwrap();

        let val = read_body_with_limit(req, 1024)
            .await
            .expect("chunked JSON under limit must succeed");
        assert_eq!(val["k"], 42);
    }

    #[test]
    fn openai_gen_time_budget_mac_dinh_tat_va_parse_dung() {
        assert_eq!(parse_openai_gen_time_budget_ms(None, None), None);
        assert_eq!(parse_openai_gen_time_budget_ms(Some(""), None), None);
        assert_eq!(
            parse_openai_gen_time_budget_ms(Some("0"), Some("500")),
            None
        );
        assert_eq!(
            parse_openai_gen_time_budget_ms(Some("invalid"), Some("500")),
            None
        );
        assert_eq!(
            parse_openai_gen_time_budget_ms(None, Some("1200")),
            Some(std::time::Duration::from_millis(1200))
        );
        assert_eq!(
            parse_openai_gen_time_budget_ms(Some("300"), Some("1200")),
            Some(std::time::Duration::from_millis(300))
        );
    }

    #[tokio::test]
    async fn openai_non_stream_va_sse_budget_tat_khong_cat_va_bat_tra_time_budget() {
        // 1. Non-stream: tắt ngân sách -> không cắt
        let (tx_off, rx_off) = tokio::sync::mpsc::channel::<String>(16);
        tokio::spawn(async move {
            for piece in ["[happy] Xin ", "chào ", "API!"] {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                let _ = tx_off
                    .send(
                        serde_json::json!({
                            "id": "r1",
                            "status": "ok",
                            "data": { "token": piece, "done": false, "is_thought": false }
                        })
                        .to_string(),
                    )
                    .await;
            }
        });
        let (full, chunks, timed_out_off) = collect_non_stream_with_budget(rx_off, None).await;
        assert!(!timed_out_off);
        assert_eq!(chunks, 3);
        assert_eq!(loc_tag_avatar(&full), "Xin chào API!");

        // 2. Non-stream: bật ngân sách 50 ms -> cắt đúng hạn, đóng kênh dừng producer
        let (tx_on, rx_on) = tokio::sync::mpsc::channel::<String>(16);
        let producer = tokio::spawn(async move {
            let _ = tx_on
                .send(
                    serde_json::json!({
                        "id": "r2",
                        "status": "ok",
                        "data": { "token": "Đã sinh phần 1", "done": false, "is_thought": false }
                    })
                    .to_string(),
                )
                .await;
            for i in 0..20 {
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                if tx_on
                    .send(
                        serde_json::json!({
                            "id": "r2",
                            "status": "ok",
                            "data": { "token": format!(" mẩu-{i}"), "done": false, "is_thought": false }
                        })
                        .to_string(),
                    )
                    .await
                    .is_err()
                {
                    return true;
                }
            }
            false
        });
        let (partial, chunks_on, timed_out_on) =
            collect_non_stream_with_budget(rx_on, Some(std::time::Duration::from_millis(50))).await;
        assert!(timed_out_on);
        assert!(chunks_on >= 1 && partial.starts_with("Đã sinh phần 1"));
        assert!(
            producer.await.expect("producer join"),
            "non-stream timeout phải đóng kênh riêng để dừng lượt sinh"
        );

        // 3. SSE stream: bật ngân sách 50 ms -> trả phần đã có + SsePumpOutcome::TimedOut
        let (token_tx, token_rx) = tokio::sync::mpsc::channel::<String>(16);
        let (sse_tx, mut sse_rx) = tokio::sync::mpsc::channel::<Result<String, std::io::Error>>(16);
        let khung = |delta: serde_json::Value, finish: Option<&str>| {
            format!(
                "data: {}\n\n",
                serde_json::json!({
                    "id": "chatcmpl-test",
                    "object": "chat.completion.chunk",
                    "created": 1,
                    "model": "liva-local",
                    "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }],
                })
            )
        };
        let sse_producer = tokio::spawn(async move {
            let _ = token_tx
                .send(
                    serde_json::json!({
                        "id": "r3",
                        "status": "ok",
                        "data": { "token": "[wave] Nội dung SSE", "done": false, "is_thought": false }
                    })
                    .to_string(),
                )
                .await;
            for i in 0..20 {
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                if token_tx
                    .send(
                        serde_json::json!({
                            "id": "r3",
                            "status": "ok",
                            "data": { "token": format!(" +{i}"), "done": false, "is_thought": false }
                        })
                        .to_string(),
                    )
                    .await
                    .is_err()
                {
                    return true;
                }
            }
            false
        });
        let outcome = pump_sse_tokens_with_budget(
            token_rx,
            &sse_tx,
            Some(std::time::Duration::from_millis(50)),
            &khung,
        )
        .await;
        assert_eq!(outcome, SsePumpOutcome::TimedOut);
        let _ = sse_tx
            .send(Ok(khung(
                serde_json::json!({}),
                Some(FINISH_REASON_TIME_BUDGET),
            )))
            .await;
        drop(sse_tx);

        let mut sse_frames = String::new();
        while let Some(Ok(frame)) = sse_rx.recv().await {
            sse_frames.push_str(&frame);
        }
        assert!(sse_frames.contains("Nội dung SSE"));
        assert!(!sse_frames.contains("[wave]"));
        assert!(sse_frames.contains("\"finish_reason\":\"time_budget\""));
        assert!(
            sse_producer.await.expect("sse producer join"),
            "SSE timeout phải đóng kênh riêng để dừng lượt sinh"
        );
    }

    #[tokio::test]
    async fn openai_timeout_khong_huy_luot_chat_dashboard_khac() {
        let _cancel_lock = crate::llm::engine::CANCEL_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());

        let other_ticket = crate::llm::engine::issue_turn_ticket();
        let (api_tx, api_rx) = tokio::sync::mpsc::channel::<String>(16);

        let api_worker = tokio::task::spawn_blocking(move || {
            let mut stream = crate::llm::engine::CompletionStream::new(&api_tx);
            for i in 0..40 {
                let piece = format!("tok{i} ");
                let chunk = serde_json::json!({
                    "id": "api-turn",
                    "status": "ok",
                    "data": { "token": piece, "done": false, "is_thought": false }
                });
                if !stream.forward(&piece, &chunk) {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            false
        });

        let (_partial, _chunks, timed_out) =
            collect_non_stream_with_budget(api_rx, Some(std::time::Duration::from_millis(40)))
                .await;
        assert!(timed_out);
        assert!(
            api_worker.await.expect("api worker join"),
            "CompletionStream của OpenAI API phải dừng sớm khi hết ngân sách"
        );
        assert!(
            !crate::llm::engine::is_ticket_cancelled(other_ticket),
            "hết hạn ở OpenAI API không được huỷ vé của lượt sinh khác"
        );
    }
}
