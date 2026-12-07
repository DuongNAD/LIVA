use crate::AppState;
use rusqlite::OptionalExtension;
use std::sync::Arc;
use teloxide::prelude::*;
use tracing::{error, info, warn};

pub use command::TelegramCommand;

/// Maximum compressed voice message size accepted from Telegram (20 MiB).
const MAX_VOICE_DOWNLOAD_BYTES: usize = 20 * 1024 * 1024;
/// Maximum decoded mono 16 kHz f32le PCM output size from ffmpeg (64 MiB).
const MAX_VOICE_PCM_BYTES: u64 = 64 * 1024 * 1024;

/// Biến môi trường ngân sách thời gian sinh cho Telegram (ms, mặc định TẮT — K62 / TK E).
pub const TELEGRAM_GEN_TIMEOUT_MS_ENV: &str = "LIVA_TELEGRAM_GEN_TIMEOUT_MS";
/// Biến môi trường ngân sách thời gian sinh dùng chung nếu không đặt biến riêng cho từng kênh.
pub const SHARED_GEN_TIME_BUDGET_MS_ENV: &str = "LIVA_GEN_TIME_BUDGET_MS";

/// Đọc ngân sách thời gian sinh (ms) từ chuỗi cấu hình.
/// Không đặt / rỗng / `"0"` / giá trị không hợp lệ → `None` (tắt, không cắt).
fn parse_gen_time_budget_ms(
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
                    "[Telegram] {name}='{trimmed}' không phải số nguyên dương (ms) — giữ tắt ngân sách thời gian"
                );
                None
            }
        }
    };
    if let Some(raw) = primary.map(str::trim).filter(|s| !s.is_empty()) {
        return parse_one(TELEGRAM_GEN_TIMEOUT_MS_ENV, Some(raw));
    }
    parse_one(SHARED_GEN_TIME_BUDGET_MS_ENV, fallback)
}

fn telegram_gen_time_budget() -> Option<std::time::Duration> {
    let primary = std::env::var(TELEGRAM_GEN_TIMEOUT_MS_ENV).ok();
    let fallback = std::env::var(SHARED_GEN_TIME_BUDGET_MS_ENV).ok();
    parse_gen_time_budget_ms(primary.as_deref(), fallback.as_deref())
}

fn extract_visible_stream_token(raw: &str) -> Option<String> {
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

/// Gom token từ luồng IPC của một lượt sinh Telegram có áp ngân sách thời gian tuỳ chọn.
///
/// **Cách ly huỷ (K62):** khi hết hạn chỉ `drop(token_rx)` để đóng kênh riêng của đúng
/// lượt sinh này — `CompletionStream::forward` nhận `self.tx.is_closed() == true` và dừng
/// ngay ở token kế tiếp mà **không** gọi `llm::engine::request_cancel()` toàn cục, nên các
/// lượt sinh khác (ví dụ Dashboard chat) không bao giờ bị huỷ lây.
async fn collect_stream_with_budget(
    mut token_rx: tokio::sync::mpsc::Receiver<String>,
    budget: Option<std::time::Duration>,
) -> (String, bool) {
    let mut accumulated = String::new();
    match budget {
        None => {
            while let Some(raw) = token_rx.recv().await {
                if let Some(piece) = extract_visible_stream_token(&raw) {
                    accumulated.push_str(&piece);
                }
            }
            (accumulated, false)
        }
        Some(limit) => {
            let sleep = tokio::time::sleep(limit);
            tokio::pin!(sleep);
            loop {
                tokio::select! {
                    biased;
                    _ = &mut sleep => {
                        drop(token_rx);
                        return (accumulated, true);
                    }
                    maybe_raw = token_rx.recv() => {
                        match maybe_raw {
                            Some(raw) => {
                                if let Some(piece) = extract_visible_stream_token(&raw) {
                                    accumulated.push_str(&piece);
                                }
                            }
                            None => return (accumulated, false),
                        }
                    }
                }
            }
        }
    }
}

/// Scrubs Telegram bot tokens from log/error strings (explicit secret and `/bot<id>:<token>` URL segments).
pub(crate) fn redact_bot_token(input: &str, token: Option<&str>) -> String {
    let scrubbed = match token.filter(|t| !t.is_empty()) {
        Some(secret) => input.replace(secret, "[REDACTED]"),
        None => input.to_string(),
    };

    let mut out = String::with_capacity(scrubbed.len());
    let mut rest = scrubbed.as_str();
    while let Some(idx) = rest.find("/bot") {
        out.push_str(&rest[..idx + 4]);
        let after_bot = &rest[idx + 4..];
        let bytes = after_bot.as_bytes();
        let digits_len = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
        if digits_len > 0 && bytes.get(digits_len) == Some(&b':') {
            let secret_start = digits_len + 1;
            let secret_len = bytes[secret_start..]
                .iter()
                .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_' || **b == b'-')
                .count();
            if secret_len > 0 {
                out.push_str("[REDACTED]");
                rest = &after_bot[secret_start + secret_len..];
                continue;
            }
        }
        rest = after_bot;
    }
    out.push_str(rest);
    out
}

fn format_reqwest_error_redacted(err: reqwest::Error, token: &str) -> String {
    let without_url = err.without_url().to_string();
    redact_bot_token(&without_url, Some(token))
}

fn authorize_telegram_sender(
    allowed_ids: &std::collections::HashSet<String>,
    user_id: &str,
    is_private_chat: bool,
) -> bool {
    is_private_chat && !allowed_ids.is_empty() && allowed_ids.contains(user_id)
}

fn check_voice_declared_size(size_bytes: u64, max_bytes: usize) -> Result<(), String> {
    if size_bytes > max_bytes as u64 {
        return Err(format!(
            "Voice payload size {size_bytes} bytes exceeds limit of {max_bytes} bytes"
        ));
    }
    Ok(())
}

fn append_bounded_chunk(buf: &mut Vec<u8>, chunk: &[u8], max_bytes: usize) -> Result<(), String> {
    let next_len = buf
        .len()
        .checked_add(chunk.len())
        .ok_or_else(|| "Voice payload size overflowed buffer limit".to_string())?;
    if next_len > max_bytes {
        return Err(format!(
            "Voice download stream exceeded limit of {max_bytes} bytes"
        ));
    }
    buf.extend_from_slice(chunk);
    Ok(())
}

async fn download_bounded_response(
    mut response: reqwest::Response,
    max_bytes: usize,
    token: &str,
) -> Result<Vec<u8>, String> {
    if let Some(len) = response.content_length() {
        check_voice_declared_size(len, max_bytes)?;
    }
    let mut buf = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| {
        format!(
            "Đọc byte voice Telegram thất bại: {}",
            format_reqwest_error_redacted(e, token)
        )
    })? {
        append_bounded_chunk(&mut buf, &chunk, max_bytes)?;
    }
    Ok(buf)
}

async fn read_bounded_pcm_file(path: &std::path::Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let metadata = tokio::fs::metadata(path)
        .await
        .map_err(|e| format!("Failed to stat decoded voice PCM file: {e}"))?;
    if metadata.len() > max_bytes {
        return Err(format!(
            "Decoded voice PCM size {} bytes exceeds limit of {max_bytes} bytes",
            metadata.len()
        ));
    }
    tokio::fs::read(path)
        .await
        .map_err(|e| format!("Failed to read decoded voice PCM file: {e}"))
}

fn voice_temp_paths(base_dir: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let id = uuid::Uuid::new_v4();
    (
        base_dir.join(format!("tg_voice_{id}.ogg")),
        base_dir.join(format!("tg_voice_{id}.raw")),
    )
}

fn extract_latest_reply(turn_content: &str) -> Option<String> {
    let reply = if let Some((_, after)) = turn_content.split_once("\nLIVA: ") {
        after
    } else if let Some(after) = turn_content.strip_prefix("LIVA: ") {
        after
    } else {
        turn_content
    };
    let trimmed = reply.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Holds only the `BotCommands` derive. teloxide-macros 0.10.0 (latest) emits
/// code that rustc >= 1.100 flags as `unreachable_code` inside the macro
/// expansion. An `allow` on the enum does not reach the derived impl (checked),
/// so it sits on this module, which contains nothing else.
#[allow(unreachable_code)]
mod command {
    use teloxide::utils::command::BotCommands;

    #[derive(BotCommands, Clone)]
    #[command(
        rename_rule = "lowercase",
        description = "LIVA Remote Control Commands:"
    )]
    pub enum TelegramCommand {
        #[command(description = "Start the bot and display Chat ID.")]
        Start,
        #[command(description = "Display help menu.")]
        Help,
        #[command(description = "Show system status.")]
        Status,
        #[command(description = "🔴 Panic! Kill active environments and processes.")]
        Panic,
        #[command(description = "Ask LIVA a question. Example: /ask hello")]
        Ask(String),
        #[command(description = "Fetch latest agent response from short-term memory.")]
        Latest,
        #[command(description = "Barge-in and stop current response generation.")]
        Stop,
        #[command(description = "Explore directory. Example: /ls src")]
        Ls(String),
        #[command(description = "View file contents. Example: /cat Cargo.toml")]
        Cat(String),
    }
}

/// Bot Telegram đã thật sự được khởi động trong tiến trình NÀY chưa.
///
/// Cần một cờ riêng vì "có `TELEGRAM_BOT_TOKEN`" và "bot đang chạy" là hai
/// chuyện khác nhau ở LIVA: chỉ gateway (`main.rs`) spawn bot, còn vỏ Tauri
/// KHÔNG — nên trên app desktop token có mà bot không hề chạy. Bảng sức khoẻ
/// trước đây in cứng `telegram: "online"` và che mất đúng khoảng cách đó.
static BOT_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Bot Telegram có đang chạy trong tiến trình này không.
pub fn bot_running() -> bool {
    BOT_RUNNING.load(std::sync::atomic::Ordering::Relaxed)
}

pub struct TelegramBotManager {
    bot: Bot,
    allowed_ids: std::collections::HashSet<String>,
    state: Arc<AppState>,
    ipc_tx: Option<tokio::sync::mpsc::Sender<String>>,
}

impl TelegramBotManager {
    pub fn new(
        token: String,
        allowed_ids: std::collections::HashSet<String>,
        state: Arc<AppState>,
        ipc_tx: Option<tokio::sync::mpsc::Sender<String>>,
    ) -> Self {
        let bot = Bot::new(token);
        Self {
            bot,
            allowed_ids,
            state,
            ipc_tx,
        }
    }

    pub async fn start(self: Arc<Self>) {
        info!("📡 Starting Rust Telegram Bot Service (Teloxide)...");
        BOT_RUNNING.store(true, std::sync::atomic::Ordering::Relaxed);

        let manager = Arc::clone(&self);
        let handler = dptree::entry().branch(
            Update::filter_message()
                .branch(
                    dptree::entry()
                        .filter_command::<TelegramCommand>()
                        .endpoint(handle_command),
                )
                .branch(dptree::endpoint(handle_message)),
        );

        Dispatcher::builder(self.bot.clone(), handler)
            .dependencies(dptree::deps![manager])
            .enable_ctrlc_handler()
            .build()
            .dispatch()
            .await;
    }

    fn is_private_chat_authorized(&self, user_id: &str, is_private_chat: bool) -> bool {
        authorize_telegram_sender(&self.allowed_ids, user_id, is_private_chat)
    }
}

async fn load_latest_reply(
    db: crate::db::DatabasePool,
    crypto: crate::crypto::EncryptionEngine,
    scope: crate::agent::graph::ConversationMemoryScope,
) -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(move || {
        let conn = db
            .readers
            .get()
            .map_err(|error| format!("failed to acquire database reader: {error}"))?;
        let mut statement = conn
            .prepare(
                "SELECT content FROM vectors_meta \
                 WHERE type = 'conversation_turn' \
                   AND domain = ?1 \
                   AND category = ?2 \
                 ORDER BY created_at DESC, id DESC LIMIT 1",
            )
            .map_err(|error| format!("failed to prepare latest-reply query: {error}"))?;
        let raw: Option<String> = statement
            .query_row(
                rusqlite::params![scope.storage_domain(), scope.storage_category()],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| format!("failed to query latest reply: {error}"))?;
        match raw {
            None => Ok(None),
            Some(stored) => match crypto.read_fact(&stored) {
                crate::crypto::FactRead::Ok(plain) => Ok(extract_latest_reply(&plain)),
                crate::crypto::FactRead::Locked { reason } => {
                    Err(format!("latest reply memory is locked ({reason})"))
                }
            },
        }
    })
    .await
    .map_err(|error| format!("latest-reply database worker failed: {error}"))?
}

// Handler for textual commands
async fn handle_command(
    bot: Bot,
    msg: Message,
    cmd: TelegramCommand,
    manager: Arc<TelegramBotManager>,
) -> ResponseResult<()> {
    if !msg.chat.is_private() {
        warn!(
            chat_id = %msg.chat.id,
            "⛔ [Telegram] Rejected command from non-private chat"
        );
        return Ok(());
    }
    let user_id = msg
        .from
        .as_ref()
        .map(|u| u.id.to_string())
        .unwrap_or_default();
    if !manager.is_private_chat_authorized(&user_id, msg.chat.is_private()) {
        bot.send_message(msg.chat.id, "⛔ Bạn không có quyền sử dụng bot này.")
            .await?;
        return Ok(());
    }

    match cmd {
        TelegramCommand::Start => {
            bot.send_message(
                msg.chat.id,
                format!(
                    "👋 Xin chào! Tôi là LIVA Native Control Hub.\nChat ID của bạn: `{}`",
                    msg.chat.id
                ),
            )
            .parse_mode(teloxide::types::ParseMode::MarkdownV2)
            .await?;
        }
        TelegramCommand::Help => {
            let help_text = "\
🤖 *LIVA Native Control Hub*
/start \\- Xem Chat ID
/help \\- Liệt kê lệnh
/status \\- Xem trạng thái hệ thống
/panic \\- 🔴 Dừng khẩn cấp toàn bộ tiến trình
/ask <query> \\- Gửi câu hỏi tới Agent
/latest \\- Đọc phản hồi mới nhất
/stop \\- Ngắt luồng AI hiện tại
/ls <path> \\- Liệt kê thư mục
/cat <file> \\- Đọc tệp tin";
            bot.send_message(msg.chat.id, help_text)
                .parse_mode(teloxide::types::ParseMode::MarkdownV2)
                .await?;
        }
        TelegramCommand::Status => {
            bot.send_message(
                msg.chat.id,
                "🟢 Hệ thống LIVA Native Engine đang hoạt động bình thường.",
            )
            .await?;
        }
        TelegramCommand::Panic => {
            warn!("🔴 PANIC command triggered from Telegram!");
            if let Some(ref tx) = manager.ipc_tx {
                let event = serde_json::json!({
                    "id": format!("tg_panic_{}", msg.id),
                    "command": "panic",
                    "payload": {}
                })
                .to_string();
                let _ = tx.send(event).await;
            }
            bot.send_message(msg.chat.id, "🔴 PANIC: Yêu cầu dừng khẩn cấp đã được gửi.")
                .await?;
        }
        TelegramCommand::Ask(query) => {
            if query.trim().is_empty() {
                bot.send_message(
                    msg.chat.id,
                    "❌ Vui lòng nhập câu hỏi sau lệnh `/ask`. Ví dụ: `/ask kiểm tra thời tiết`",
                )
                .await?;
                return Ok(());
            }
            route_input_to_agent(
                &manager,
                msg.chat.id,
                user_id.clone(),
                msg.chat.is_private(),
                query,
            )
            .await;
        }
        TelegramCommand::Latest => {
            let scope = match telegram_memory_scope(
                &user_id,
                &msg.chat.id.to_string(),
                msg.chat.is_private(),
            ) {
                Ok(scope) => scope,
                Err(error) => {
                    error!("Invalid Telegram memory scope for /latest: {error}");
                    bot.send_message(
                        msg.chat.id,
                        "⚠️ Không thể xác định phạm vi hội thoại hiện tại.",
                    )
                    .await?;
                    return Ok(());
                }
            };
            match load_latest_reply(
                manager.state.db.clone(),
                manager.state.crypto.clone(),
                scope,
            )
            .await
            {
                Ok(Some(reply)) => {
                    bot.send_message(
                        msg.chat.id,
                        format!("🤖 LIVA phản hồi mới nhất:\n\n{reply}"),
                    )
                    .await?;
                }
                Ok(None) => {
                    bot.send_message(msg.chat.id, "💬 LIVA chưa có phản hồi nào trong phiên này.")
                        .await?;
                }
                Err(error) => {
                    error!("Failed to fetch latest Telegram reply: {error}");
                    bot.send_message(
                        msg.chat.id,
                        "⚠️ Không thể đọc phản hồi mới nhất từ bộ nhớ LIVA.",
                    )
                    .await?;
                }
            }
        }
        TelegramCommand::Stop => {
            manager.state.tts_player.stop().await;
            if let Some(ref tx) = manager.ipc_tx {
                let event = serde_json::json!({
                    "id": format!("tg_stop_{}", msg.id),
                    "command": "voice:tts_stop",
                    "payload": {}
                })
                .to_string();
                let _ = tx.send(event).await;
            }
            bot.send_message(msg.chat.id, "🛑 Đã gửi lệnh dừng tiến trình AI hiện tại.")
                .await?;
        }
        TelegramCommand::Ls(path) => {
            // SANDBOX (22/07/2026, lộ trình 0.7): ghim dưới vault bằng đúng
            // resolve_path của MCP. Trước đó read_dir chạy trên đường dẫn thô —
            // `/ls C:\` liệt kê được cả ổ đĩa, qua Internet.
            let rel = path.trim();
            let target = match manager.state.mcp_server.resolve_path(rel) {
                Ok(p) => p,
                Err(_) => {
                    bot.send_message(
                        msg.chat.id,
                        "❌ Đường dẫn không hợp lệ. /ls chỉ duyệt được BÊN TRONG vault \
                         (đường dẫn tương đối, không có `..`).",
                    )
                    .await?;
                    return Ok(());
                }
            };
            match tokio::fs::read_dir(&target).await {
                Ok(mut entries) => {
                    // Hiện đường dẫn TƯƠNG ĐỐI trong vault, không lộ đường dẫn
                    // tuyệt đối của máy chủ qua Telegram.
                    let mut listing_entries = Vec::new();
                    while let Ok(Some(entry)) = entries.next_entry().await {
                        let name = entry.file_name().to_string_lossy().into_owned();
                        let is_dir = entry.file_type().await.map(|t| t.is_dir()).unwrap_or(false);
                        listing_entries.push((name, is_dir));
                    }
                    for chunk in directory_listing_chunks(rel, &listing_entries) {
                        bot.send_message(msg.chat.id, chunk).await?;
                    }
                }
                Err(e) => {
                    bot.send_message(msg.chat.id, format!("❌ Lỗi đọc thư mục: {}", e))
                        .await?;
                }
            }
        }
        TelegramCommand::Cat(file_path) => {
            if file_path.trim().is_empty() {
                bot.send_message(
                    msg.chat.id,
                    "❌ Cung cấp đường dẫn tệp tin trong vault. Ví dụ: `/cat ghi-chu.md`",
                )
                .await?;
                return Ok(());
            }
            // SANDBOX (22/07/2026, lộ trình 0.7): cùng hàng rào với /ls. Trước
            // đó read_to_string chạy trên đường dẫn thô — `/cat .env` hay
            // `/cat C:\...\liva_vault.json` đọc được khoá thật, qua Internet.
            let duong_dan = match manager.state.mcp_server.resolve_path(file_path.trim()) {
                Ok(p) => p,
                Err(_) => {
                    bot.send_message(
                        msg.chat.id,
                        "❌ Đường dẫn không hợp lệ. /cat chỉ đọc được file BÊN TRONG vault \
                         (đường dẫn tương đối, không có `..`).",
                    )
                    .await?;
                    return Ok(());
                }
            };
            match tokio::fs::read_to_string(&duong_dan).await {
                Ok(content) => {
                    let result = format!("📄 {}\n\n{}", file_path, file_preview(&content));
                    for chunk in split_for_telegram(&result) {
                        bot.send_message(msg.chat.id, chunk).await?;
                    }
                }
                Err(e) => {
                    bot.send_message(msg.chat.id, format!("❌ Lỗi đọc tệp: {}", e))
                        .await?;
                }
            }
        }
    }
    Ok(())
}

// Handler for raw messages (plain text or voice messages)
async fn handle_message(
    bot: Bot,
    msg: Message,
    manager: Arc<TelegramBotManager>,
) -> ResponseResult<()> {
    let user_id = msg
        .from
        .as_ref()
        .map(|u| u.id.to_string())
        .unwrap_or_default();
    if !manager.is_private_chat_authorized(&user_id, msg.chat.is_private()) {
        if !msg.chat.is_private() {
            warn!(
                chat_id = %msg.chat.id,
                "⛔ [Telegram] Ignored message from non-private chat"
            );
        }
        return Ok(());
    }

    if let Some(text) = msg.text() {
        if text.starts_with('/') {
            return Ok(());
        }
        info!(
            chars = text.chars().count(),
            "💬 [Telegram] Received text message"
        );
        route_input_to_agent(
            &manager,
            msg.chat.id,
            user_id.clone(),
            msg.chat.is_private(),
            text.to_string(),
        )
        .await;
    } else if let Some(voice) = msg.voice() {
        info!("🗣️ [Telegram] Received voice message!");
        bot.send_chat_action(msg.chat.id, teloxide::types::ChatAction::RecordVoice)
            .await?;

        let manager_clone = manager.clone();
        let bot_clone = bot.clone();
        let voice_file_id = voice.file.id.clone();
        let chat_id = msg.chat.id;
        let owner_id = user_id.clone();
        let is_private_chat = msg.chat.is_private();

        tokio::spawn(async move {
            match process_voice_message(&bot_clone, &voice_file_id, &manager_clone.state).await {
                Ok(transcription) => {
                    let _ = bot_clone
                        .send_message(chat_id, format!("🗣️ Bạn nói: {}", transcription))
                        .await;
                    route_input_to_agent(
                        &manager_clone,
                        chat_id,
                        owner_id,
                        is_private_chat,
                        transcription,
                    )
                    .await;
                }
                Err(e) => {
                    let safe_err = redact_bot_token(&e.to_string(), Some(bot_clone.token()));
                    error!("Failed to process voice message: {}", safe_err);
                    let _ = bot_clone
                        .send_message(chat_id, "⚠️ Đã xảy ra lỗi khi xử lý tin nhắn thoại.")
                        .await;
                }
            }
        });
    }

    Ok(())
}

// Download and transcribe voice messages using the local STT model
async fn process_voice_message(
    bot: &Bot,
    file_id: &teloxide::types::FileId,
    state: &Arc<AppState>,
) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    struct TempFileGuard {
        input: std::path::PathBuf,
        output: std::path::PathBuf,
    }

    impl Drop for TempFileGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.input);
            let _ = std::fs::remove_file(&self.output);
        }
    }

    let file = bot.get_file(file_id.clone()).await.map_err(|e| {
        format!(
            "Failed to fetch Telegram file metadata: {}",
            redact_bot_token(&e.to_string(), Some(bot.token()))
        )
    })?;
    if file.size != u32::MAX {
        check_voice_declared_size(u64::from(file.size), MAX_VOICE_DOWNLOAD_BYTES)?;
    }
    let file_url = format!(
        "https://api.telegram.org/file/bot{}/{}",
        bot.token(),
        file.path
    );

    // Hạn chờ tải file thoại từ Telegram API (mặc định 30 giây). Nếu mạng nghẽn hoặc mất kết nối,
    // reqwest::Client có timeout tường minh sẽ ngắt và cảnh báo thay vì treo vô hạn.
    let download_timeout_secs = std::env::var("LIVA_TELEGRAM_DOWNLOAD_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(30);

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(download_timeout_secs))
        .build()
        .map_err(|e| format!("Failed to build reqwest client: {e}"))?;

    let response = match client.get(&file_url).send().await {
        Ok(resp) => resp,
        Err(e) => {
            let safe_err = format_reqwest_error_redacted(e, bot.token());
            warn!(
                "Tải tin nhắn thoại Telegram thất bại / quá hạn {}s: {}",
                download_timeout_secs, safe_err
            );
            return Err(format!("Tải voice Telegram thất bại: {safe_err}").into());
        }
    };
    if !response.status().is_success() {
        let status = response.status();
        warn!("Tải tin nhắn thoại Telegram trả về mã HTTP {}", status);
        return Err(format!("Tải voice Telegram thất bại: HTTP {status}").into());
    }
    let audio_bytes =
        match download_bounded_response(response, MAX_VOICE_DOWNLOAD_BYTES, bot.token()).await {
            Ok(b) => b,
            Err(safe_err) => {
                warn!("Đọc dữ liệu voice Telegram thất bại: {}", safe_err);
                return Err(safe_err.into());
            }
        };

    let (temp_input_path, temp_output_path) = voice_temp_paths(&std::env::temp_dir());
    let _guard = TempFileGuard {
        input: temp_input_path.clone(),
        output: temp_output_path.clone(),
    };

    tokio::fs::write(&temp_input_path, audio_bytes).await?;

    let input_path_str = temp_input_path
        .to_str()
        .ok_or("Temp input path is not valid UTF-8")?;
    let output_path_str = temp_output_path
        .to_str()
        .ok_or("Temp output path is not valid UTF-8")?;

    // Hạn chờ giải mã ffmpeg (mặc định 30 giây). Nếu ffmpeg treo chờ stdin hoặc lặp vô hạn,
    // bọc trong `tokio::time::timeout` và huỷ cả cây tiến trình con (qua taskkill trên Windows
    // và child.kill) để tránh rò rỉ tiến trình và giải phóng tài nguyên.
    let ffmpeg_timeout_secs = std::env::var("LIVA_TELEGRAM_FFMPEG_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(30);

    let mut cmd = tokio::process::Command::new("ffmpeg");
    cmd.args([
        "-y",
        "-i",
        input_path_str,
        "-ar",
        "16000",
        "-ac",
        "1",
        "-f",
        "f32le",
        output_path_str,
    ]);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn ffmpeg: {e}"))?;

    let wait_child = child.wait();
    match tokio::time::timeout(
        std::time::Duration::from_secs(ffmpeg_timeout_secs),
        wait_child,
    )
    .await
    {
        Ok(Ok(status)) => {
            if !status.success() {
                warn!("ffmpeg decoding failed with status: {:?}", status);
                return Err("ffmpeg decoding failed".into());
            }
        }
        Ok(Err(e)) => {
            warn!("ffmpeg process wait error: {}", e);
            return Err(format!("ffmpeg process wait error: {e}").into());
        }
        Err(_) => {
            warn!(
                "ffmpeg giải mã tin thoại quá hạn {}s; tiến hành huỷ cây tiến trình",
                ffmpeg_timeout_secs
            );
            #[cfg(target_os = "windows")]
            {
                if let Some(pid) = child.id() {
                    let _ = tokio::process::Command::new("taskkill")
                        .args(["/F", "/T", "/PID", &pid.to_string()])
                        .status()
                        .await;
                }
            }
            let _ = child.kill().await;
            return Err(format!("ffmpeg decoding timed out after {}s", ffmpeg_timeout_secs).into());
        }
    }

    let raw_bytes = read_bounded_pcm_file(&temp_output_path, MAX_VOICE_PCM_BYTES).await?;
    let samples: Vec<f32> = raw_bytes
        .chunks_exact(4)
        .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect();

    let text = tokio::task::spawn_blocking({
        let state_clone = Arc::clone(state);
        move || {
            let mut stt = state_clone.stt.blocking_lock();
            stt.reset_stream();
            stt.feed_audio(&samples, true)
        }
    })
    .await??;

    text.ok_or_else(|| "ASR output was empty".into())
}

// Forward the input text to the Agent Loop
/// Giới hạn độ dài một tin nhắn Telegram (API từ chối > 4096 ký tự).
const TELEGRAM_MAX_MESSAGE: usize = 4000;
const TELEGRAM_FILE_PREVIEW_CHARS: usize = 3500;

fn file_preview(content: &str) -> String {
    let mut chars = content.chars();
    let preview: String = chars.by_ref().take(TELEGRAM_FILE_PREVIEW_CHARS).collect();
    if chars.next().is_some() {
        format!("{preview}\n... (bị cắt bớt)")
    } else {
        preview
    }
}

fn telegram_memory_scope(
    owner_id: &str,
    chat_id: &str,
    is_private_chat: bool,
) -> Result<crate::agent::graph::ConversationMemoryScope, String> {
    let owner_id = format!("telegram:{owner_id}");
    let conversation_id = format!("telegram_chat:{chat_id}");
    if is_private_chat {
        crate::agent::graph::ConversationMemoryScope::new(&owner_id, &conversation_id)
    } else {
        crate::agent::graph::ConversationMemoryScope::new_audience_scoped(
            &owner_id,
            &conversation_id,
        )
    }
}

/// Đưa câu của người dùng vào agent và **gửi câu trả lời ngược lại Telegram**.
///
/// Trước đây hàm này chỉ đẩy một chuỗi JSON vào `ipc_tx` — tức là ra **stdout**.
/// Không có ai tiêu thụ stdout như một lệnh, nên `/ask` và mọi tin nhắn thường
/// đều rơi vào hư vô: người dùng gửi câu hỏi và không bao giờ nhận được gì.
///
/// Vẫn giữ phần phát ra `ipc_tx` để kênh IPC cũ (dùng cho tooling/regression)
/// không mất sự kiện, nhưng vòng lặp hội thoại giờ khép kín ngay tại đây.
async fn route_input_to_agent(
    manager: &TelegramBotManager,
    chat_id: ChatId,
    owner_id: String,
    is_private_chat: bool,
    text: String,
) {
    let chat_id_str = chat_id.to_string();

    // Kênh IPC cũ: giữ nguyên hợp đồng sự kiện cho tooling bên ngoài.
    if let Some(ref tx) = manager.ipc_tx {
        let event = serde_json::json!({
            "id": format!("tg_msg_{}", chat_id_str),
            "command": "telegram:message",
            "payload": {
                "senderId": chat_id_str,
                "text": text
            }
        })
        .to_string();
        let _ = tx.send(event).await;
    }

    // Sinh câu trả lời có thể mất vài giây; báo cho người dùng biết máy đang chạy.
    let _ = manager
        .bot
        .send_chat_action(chat_id, teloxide::types::ChatAction::Typing)
        .await;

    let time_budget = telegram_gen_time_budget();
    let payload = serde_json::json!({
        "messages": [{ "role": "user", "content": text }],
        "stream": time_budget.is_some()
    });

    // Không stream ra Telegram (gửi trọn một tin vẫn tốt hơn spam nhiều tin nhỏ);
    // chỉ bật kênh stream nội bộ khi có ngân sách thời gian để dừng riêng lượt này
    // bằng cách đóng `token_rx` mà không chạm cờ huỷ toàn cục `request_cancel()`.
    let memory_scope = match telegram_memory_scope(&owner_id, &chat_id_str, is_private_chat) {
        Ok(scope) => scope,
        Err(e) => {
            error!("[Telegram] memory scope khong hop le: {}", e);
            return;
        }
    };

    let reply = if let Some(budget) = time_budget {
        let (token_tx, token_rx) = tokio::sync::mpsc::channel::<String>(64);
        let req_id = format!("tg_gen_{}", uuid::Uuid::new_v4().simple());
        let completion = tokio::spawn(crate::handle_chat_completion_scoped(
            Arc::clone(&manager.state),
            payload,
            Some(token_tx),
            Some(req_id),
            memory_scope,
            crate::agent::graph::turn_record::TELEGRAM_ENTRY_PATH,
        ));
        let (partial, timed_out) = collect_stream_with_budget(token_rx, Some(budget)).await;
        if timed_out {
            let trimmed = partial.trim().to_string();
            warn!(
                "[Telegram] het ngan sach thoi gian sinh ({} ms) cho chat {}; da dong kenh stream rieng (khong huy toan cuc) va tra phan da co ({} ky tu)",
                budget.as_millis(),
                chat_id_str,
                trimmed.chars().count()
            );
            if trimmed.is_empty() {
                let _ = manager
                    .bot
                    .send_message(
                        chat_id,
                        format!(
                            "⏱️ Quá ngân sách thời gian sinh ({} ms) trước khi có nội dung trả lời.",
                            budget.as_millis()
                        ),
                    )
                    .await;
                return;
            }
            trimmed
        } else {
            match completion.await {
                Ok(Ok(v)) => v
                    .get("text")
                    .and_then(|t| t.as_str())
                    .unwrap_or(&partial)
                    .trim()
                    .to_string(),
                Ok(Err(e)) => {
                    error!("[Telegram] chat:completion that bai: {}", e);
                    let _ = manager
                        .bot
                        .send_message(chat_id, format!("⚠️ LIVA chưa trả lời được: {}", e))
                        .await;
                    return;
                }
                Err(e) => {
                    error!("[Telegram] task chat:completion hong: {}", e);
                    let _ = manager
                        .bot
                        .send_message(chat_id, format!("⚠️ LIVA chưa trả lời được: {}", e))
                        .await;
                    return;
                }
            }
        }
    } else {
        match crate::handle_chat_completion_scoped(
            Arc::clone(&manager.state),
            payload,
            None,
            None,
            memory_scope,
            crate::agent::graph::turn_record::TELEGRAM_ENTRY_PATH,
        )
        .await
        {
            Ok(v) => v
                .get("text")
                .and_then(|t| t.as_str())
                .unwrap_or("")
                .trim()
                .to_string(),
            Err(e) => {
                error!("[Telegram] chat:completion that bai: {}", e);
                let _ = manager
                    .bot
                    .send_message(chat_id, format!("⚠️ LIVA chưa trả lời được: {}", e))
                    .await;
                return;
            }
        }
    };

    if reply.is_empty() {
        let _ = manager
            .bot
            .send_message(chat_id, "🤔 LIVA không sinh được nội dung nào cho câu này.")
            .await;
        return;
    }

    // Cắt theo ranh giới ký tự (không phải byte) để không vỡ chữ có dấu.
    for chunk in split_for_telegram(&reply) {
        if let Err(e) = manager.bot.send_message(chat_id, chunk).await {
            let safe_err = redact_bot_token(&e.to_string(), Some(manager.bot.token()));
            error!("[Telegram] gui tin nhan that bai: {}", safe_err);
            break;
        }
    }
}

/// Chia câu trả lời dài thành nhiều tin nhắn hợp lệ với Telegram.
///
/// Cắt theo **ký tự** chứ không theo byte: tiếng Việt là đa byte trong UTF-8,
/// cắt theo byte sẽ tạo ký tự vỡ.
fn split_for_telegram(text: &str) -> Vec<String> {
    if text.chars().count() <= TELEGRAM_MAX_MESSAGE {
        return vec![text.to_string()];
    }
    let mut out = Vec::new();
    let mut current = String::new();
    let mut count = 0usize;
    for ch in text.chars() {
        current.push(ch);
        count += 1;
        if count >= TELEGRAM_MAX_MESSAGE {
            out.push(std::mem::take(&mut current));
            count = 0;
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

fn directory_listing_chunks(relative_path: &str, entries: &[(String, bool)]) -> Vec<String> {
    let display_path = if relative_path.is_empty() {
        "(gốc vault)"
    } else {
        relative_path
    };
    let mut listing = format!("📁 Thư mục: {display_path}\n\n");
    for (name, is_directory) in entries {
        let icon = if *is_directory { "📁" } else { "📄" };
        listing.push_str(icon);
        listing.push(' ');
        listing.push_str(name);
        listing.push('\n');
    }
    split_for_telegram(&listing)
}

#[cfg(test)]
mod telegram_tests {
    use super::{
        TELEGRAM_MAX_MESSAGE, directory_listing_chunks, file_preview, split_for_telegram,
        telegram_memory_scope,
    };

    #[tokio::test]
    async fn latest_reply_propagates_database_errors() {
        let pool = crate::db::DatabasePool::new_in_memory().expect("in-memory database");
        pool.writer
            .get()
            .expect("writer")
            .execute("DROP TABLE vectors_meta", [])
            .expect("remove source table");

        let scope = telegram_memory_scope("100", "100", true).expect("scope");
        let crypto = crate::crypto::EncryptionEngine::new("test-key-secret");
        let result = super::load_latest_reply(pool, crypto, scope).await;
        assert!(
            result.is_err(),
            "missing schema must not be reported as no reply"
        );
    }

    #[test]
    fn file_preview_never_splits_a_vietnamese_character() {
        let content = format!("{}ữtail", "a".repeat(3499));
        let preview = file_preview(&content);

        assert!(preview.starts_with(&format!("{}ữ", "a".repeat(3499))));
        assert!(preview.ends_with("\n... (bị cắt bớt)"));
        assert_eq!(
            preview
                .trim_end_matches("\n... (bị cắt bớt)")
                .chars()
                .count(),
            3500
        );
    }

    #[test]
    fn directory_listing_is_split_into_valid_unicode_messages() {
        let entries: Vec<(String, bool)> = (0..800)
            .map(|index| (format!("thư-mục-ữ-{index:04}"), index % 2 == 0))
            .collect();
        let chunks = directory_listing_chunks("Knowledge", &entries);

        assert!(chunks.len() > 1, "large listing must be chunked");
        assert!(
            chunks
                .iter()
                .all(|chunk| chunk.chars().count() <= TELEGRAM_MAX_MESSAGE)
        );
        let joined = chunks.concat();
        assert!(joined.contains("📁 thư-mục-ữ-0000"));
        assert!(joined.contains("📄 thư-mục-ữ-0799"));
    }

    #[test]
    fn memory_scope_telegram_phan_biet_dm_va_group_audience() {
        let dm = telegram_memory_scope("100", "100", true).expect("DM scope hop le");
        let group = telegram_memory_scope("100", "-200", false).expect("group scope hop le");
        let group_other_sender =
            telegram_memory_scope("101", "-200", false).expect("group scope sender khac hop le");

        assert!(
            dm.recall_filter().category.is_none(),
            "DM duoc recall xuyen conversation cua cung owner"
        );
        assert_eq!(
            group.recall_filter().category.as_deref(),
            Some("conversation:telegram_chat:-200"),
            "group chi duoc recall trong dung audience"
        );
        assert_ne!(
            group.storage_domain(),
            group_other_sender.storage_domain(),
            "hai sender trong cung group phai co owner domain rieng"
        );
        assert_eq!(
            group.storage_category(),
            group_other_sender.storage_category(),
            "hai sender trong cung group van chia se audience category"
        );
    }

    #[test]
    fn khong_cat_khi_du_ngan() {
        let s = "xin chào";
        assert_eq!(split_for_telegram(s), vec![s.to_string()]);
    }

    #[test]
    fn cat_dung_o_nguong() {
        let s: String = "a".repeat(TELEGRAM_MAX_MESSAGE);
        assert_eq!(
            split_for_telegram(&s).len(),
            1,
            "dung bang nguong thi khong cat"
        );

        let s2: String = "a".repeat(TELEGRAM_MAX_MESSAGE + 1);
        let parts = split_for_telegram(&s2);
        assert_eq!(parts.len(), 2, "vuot 1 ky tu thi thanh 2 tin");
        assert_eq!(parts[0].chars().count(), TELEGRAM_MAX_MESSAGE);
        assert_eq!(parts[1].chars().count(), 1);
    }

    /// Tiếng Việt là đa byte trong UTF-8. Cắt theo BYTE sẽ tạo ký tự vỡ;
    /// test này khoá lại việc phải cắt theo KÝ TỰ.
    #[test]
    fn cat_tieng_viet_khong_vo_ky_tu() {
        // mỗi "ữ" là 3 byte -> chuỗi này dài gấp 3 nếu tính theo byte
        let s: String = "ữ".repeat(TELEGRAM_MAX_MESSAGE + 500);
        let parts = split_for_telegram(&s);

        // Ghép lại phải bằng đúng chuỗi gốc, không mất và không vỡ ký tự nào
        let joined: String = parts.concat();
        assert_eq!(joined, s, "ghep lai phai bang chuoi goc");

        for p in &parts {
            assert!(
                p.chars().count() <= TELEGRAM_MAX_MESSAGE,
                "moi phan phai lot gioi han"
            );
            assert!(p.chars().all(|c| c == 'ữ'), "khong duoc co ky tu vo");
        }
    }

    #[test]
    fn chuoi_rong() {
        assert_eq!(split_for_telegram(""), vec!["".to_string()]);
    }

    #[test]
    fn redact_bot_token_scrubs_explicit_token_and_url_pattern() {
        let secret = "123456:ABCdef_secret-99";
        let input = format!(
            "error sending request for url (https://api.telegram.org/file/bot{secret}/voice.oga) and retry {secret}"
        );
        let cleaned = super::redact_bot_token(&input, Some(secret));
        assert!(!cleaned.contains(secret));
        assert!(!cleaned.contains("ABCdef_secret-99"));
        assert!(cleaned.contains("https://api.telegram.org/file/bot[REDACTED]/voice.oga"));

        let url_only = "GET https://api.telegram.org/bot998877:XYZ_TOKEN_01/getMe failed";
        let scrubbed_pattern = super::redact_bot_token(url_only, None);
        assert!(!scrubbed_pattern.contains("XYZ_TOKEN_01"));
        assert_eq!(
            scrubbed_pattern,
            "GET https://api.telegram.org/bot[REDACTED]/getMe failed"
        );

        let benign = "/bottom/file and /bot123/path";
        assert_eq!(super::redact_bot_token(benign, None), benign);
    }

    #[tokio::test]
    async fn format_reqwest_error_redacted_never_leaks_token_from_url() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind loopback port");
        let port = listener.local_addr().expect("local addr").port();
        drop(listener);
        let token = "123456:SECRET_TOKEN_ABC";
        let url = format!("http://127.0.0.1:{port}/file/bot{token}/voice.oga");
        let err = reqwest::Client::new()
            .get(&url)
            .send()
            .await
            .expect_err("closed port must fail");
        let rendered = super::format_reqwest_error_redacted(err, token);
        assert!(
            !rendered.contains("SECRET_TOKEN_ABC"),
            "redacted reqwest error must not contain token: {rendered}"
        );
        assert!(
            !rendered.contains(token),
            "redacted reqwest error must not contain full bot token: {rendered}"
        );
    }

    #[test]
    fn authorize_telegram_sender_requires_private_chat_and_allowlist() {
        let mut allowed = std::collections::HashSet::new();
        assert!(!super::authorize_telegram_sender(&allowed, "100", true));

        allowed.insert("100".to_string());
        assert!(super::authorize_telegram_sender(&allowed, "100", true));
        assert!(!super::authorize_telegram_sender(&allowed, "100", false));
        assert!(!super::authorize_telegram_sender(&allowed, "999", true));
    }

    #[tokio::test]
    async fn voice_download_size_caps_reject_oversized_declared_and_streamed_bodies() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        assert!(super::check_voice_declared_size(256, 256).is_ok());
        assert!(super::check_voice_declared_size(257, 256).is_err());

        let mut buf = Vec::new();
        assert!(super::append_bounded_chunk(&mut buf, b"abcd", 5).is_ok());
        assert!(super::append_bounded_chunk(&mut buf, b"ef", 5).is_err());

        async fn serve_once(response: &'static str) -> String {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind");
            let addr = listener.local_addr().expect("addr");
            tokio::spawn(async move {
                if let Ok((mut stream, _)) = listener.accept().await {
                    let mut req_buf = [0u8; 1024];
                    let _ = stream.read(&mut req_buf).await;
                    let _ = stream.write_all(response.as_bytes()).await;
                    let _ = stream.shutdown().await;
                }
            });
            format!("http://{addr}/voice.oga")
        }

        let client = reqwest::Client::new();

        // 1. Oversized Content-Length rejected
        let url_cl =
            serve_once("HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\n").await;
        let resp_cl = client.get(&url_cl).send().await.expect("resp");
        let err_cl = super::download_bounded_response(resp_cl, 64, "t")
            .await
            .expect_err("oversized Content-Length must fail");
        assert!(err_cl.contains("exceeds limit"));

        // 2. Chunked stream exceeding cap rejected
        let url_chunked = serve_once(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n\
             28\r\n0123456789012345678901234567890123456789\r\n\
             28\r\n0123456789012345678901234567890123456789\r\n\
             0\r\n\r\n",
        )
        .await;
        let resp_chunked = client.get(&url_chunked).send().await.expect("resp");
        let err_chunked = super::download_bounded_response(resp_chunked, 64, "t")
            .await
            .expect_err("oversized chunked stream must fail");
        assert!(err_chunked.contains("exceeded limit"));

        // 3. Within-cap body succeeds
        let url_ok =
            serve_once("HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello")
                .await;
        let resp_ok = client.get(&url_ok).send().await.expect("resp");
        let bytes = super::download_bounded_response(resp_ok, 64, "t")
            .await
            .expect("within-cap response must succeed");
        assert_eq!(bytes, b"hello");
    }

    #[tokio::test]
    async fn read_bounded_pcm_file_rejects_oversized_and_reads_within_cap() {
        let dir = std::env::temp_dir();
        let small = dir.join(format!("liva_pcm_ok_{}.raw", uuid::Uuid::new_v4()));
        let big = dir.join(format!("liva_pcm_big_{}.raw", uuid::Uuid::new_v4()));
        tokio::fs::write(&small, &[1u8; 16])
            .await
            .expect("write small");
        tokio::fs::write(&big, &[2u8; 65]).await.expect("write big");

        let ok_res = super::read_bounded_pcm_file(&small, 64).await;
        let big_res = super::read_bounded_pcm_file(&big, 64).await;

        let _ = tokio::fs::remove_file(&small).await;
        let _ = tokio::fs::remove_file(&big).await;

        assert_eq!(ok_res.expect("small must pass").len(), 16);
        assert!(big_res.is_err(), "oversized PCM must fail");
    }

    #[test]
    fn voice_temp_paths_uses_unique_uuid_filenames_inside_base_dir() {
        let base = std::path::Path::new("/tmp/liva-voice-test");
        let (in1, out1) = super::voice_temp_paths(base);
        let (in2, out2) = super::voice_temp_paths(base);

        assert_ne!(in1, in2);
        assert_ne!(out1, out2);
        assert_eq!(in1.parent(), Some(base));
        assert_eq!(out1.parent(), Some(base));
        let in_name = in1.file_name().unwrap().to_string_lossy();
        let out_name = out1.file_name().unwrap().to_string_lossy();
        assert!(in_name.starts_with("tg_voice_") && in_name.ends_with(".ogg"));
        assert!(out_name.starts_with("tg_voice_") && out_name.ends_with(".raw"));
    }

    #[tokio::test]
    async fn latest_reply_is_scoped_and_decrypted_and_ignores_other_scopes_and_legacy_table() {
        let pool = crate::db::DatabasePool::new_in_memory().expect("in-memory database");
        let crypto = crate::crypto::EncryptionEngine::new("test-key-secret");
        let scope = telegram_memory_scope("100", "100", true).expect("scope");

        let old_turn = crypto
            .encrypt("Người dùng: chao\nLIVA: cau tra loi cu")
            .expect("encrypt old");
        let latest_turn = crypto
            .encrypt("Người dùng: hom nay sao\nLIVA: cau tra loi moi nhat")
            .expect("encrypt latest");
        let local_turn = crypto
            .encrypt("Người dùng: desktop\nLIVA: bi mat desktop")
            .expect("encrypt local");
        let other_user_turn = crypto
            .encrypt("Người dùng: other\nLIVA: bi mat nguoi khac")
            .expect("encrypt other user");
        let other_chat_turn = crypto
            .encrypt("Người dùng: group\nLIVA: bi mat nhom khac")
            .expect("encrypt other chat");

        {
            let conn = pool.writer.get().expect("writer");
            conn.execute(
                "INSERT INTO turn_layer_nodes (turnId, temporal_anchor, userMsg, aiReply, createdAt) \
                 VALUES ('legacy1', 999999999, 'hi', 'legacy global reply', '2026-12-01T00:00:00Z')",
                [],
            )
            .expect("insert legacy");

            let insert_sql = "INSERT INTO vectors_meta (vec_id, type, content, domain, category, created_at) VALUES (?1, 'conversation_turn', ?2, ?3, ?4, ?5)";
            conn.execute(
                insert_sql,
                rusqlite::params![
                    "v_old",
                    old_turn,
                    scope.storage_domain(),
                    scope.storage_category(),
                    100i64
                ],
            )
            .expect("insert v_old");
            conn.execute(
                insert_sql,
                rusqlite::params![
                    "v_new",
                    latest_turn,
                    scope.storage_domain(),
                    scope.storage_category(),
                    200i64
                ],
            )
            .expect("insert v_new");
            conn.execute(
                insert_sql,
                rusqlite::params![
                    "v_local",
                    local_turn,
                    "memory_owner:local",
                    "conversation:default",
                    999i64
                ],
            )
            .expect("insert v_local");
            conn.execute(
                insert_sql,
                rusqlite::params![
                    "v_other_user",
                    other_user_turn,
                    "memory_owner:telegram:999",
                    scope.storage_category(),
                    999i64
                ],
            )
            .expect("insert v_other_user");
            conn.execute(
                insert_sql,
                rusqlite::params![
                    "v_other_chat",
                    other_chat_turn,
                    scope.storage_domain(),
                    "conversation:telegram_chat:999",
                    999i64
                ],
            )
            .expect("insert v_other_chat");
        }

        let reply = super::load_latest_reply(pool.clone(), crypto.clone(), scope)
            .await
            .expect("query succeeds");
        assert_eq!(reply.as_deref(), Some("cau tra loi moi nhat"));

        let empty_scope = telegram_memory_scope("777", "777", true).expect("empty scope");
        let none_reply = super::load_latest_reply(pool, crypto, empty_scope)
            .await
            .expect("empty scope query succeeds");
        assert_eq!(none_reply, None);
    }

    #[tokio::test]
    async fn latest_reply_fails_closed_when_ciphertext_locked() {
        let pool = crate::db::DatabasePool::new_in_memory().expect("in-memory database");
        let writer_crypto = crate::crypto::EncryptionEngine::new("correct-key-alpha");
        let wrong_crypto = crate::crypto::EncryptionEngine::new("wrong-key-beta");
        let scope = telegram_memory_scope("100", "100", true).expect("scope");
        let encrypted = writer_crypto
            .encrypt("Người dùng: test\nLIVA: secret")
            .expect("encrypt");

        pool.writer
            .get()
            .expect("writer")
            .execute(
                "INSERT INTO vectors_meta (vec_id, type, content, domain, category, created_at) \
                 VALUES ('v_locked', 'conversation_turn', ?1, ?2, ?3, 500)",
                rusqlite::params![encrypted, scope.storage_domain(), scope.storage_category()],
            )
            .expect("insert");

        let res = super::load_latest_reply(pool, wrong_crypto, scope).await;
        assert!(
            res.is_err(),
            "locked ciphertext must fail closed and never leak raw encrypted string"
        );
    }

    #[test]
    fn gen_time_budget_mac_dinh_tat_va_parse_dung() {
        use super::parse_gen_time_budget_ms;
        assert_eq!(parse_gen_time_budget_ms(None, None), None);
        assert_eq!(parse_gen_time_budget_ms(Some(""), Some("")), None);
        assert_eq!(parse_gen_time_budget_ms(Some("0"), Some("500")), None);
        assert_eq!(parse_gen_time_budget_ms(Some("abc"), Some("500")), None);
        assert_eq!(
            parse_gen_time_budget_ms(None, Some("1500")),
            Some(std::time::Duration::from_millis(1500))
        );
        assert_eq!(
            parse_gen_time_budget_ms(Some("750"), Some("1500")),
            Some(std::time::Duration::from_millis(750))
        );
    }

    #[tokio::test]
    async fn telegram_budget_tat_khong_cat_va_bat_cat_dung_han() {
        use super::collect_stream_with_budget;
        // 1. Tắt ngân sách -> nhận đủ toàn bộ token dù sinh chậm
        let (tx_off, rx_off) = tokio::sync::mpsc::channel::<String>(16);
        tokio::spawn(async move {
            for tok in ["Xin ", "chào ", "Telegram!"] {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                let msg = serde_json::json!({
                    "id": "tg1",
                    "status": "ok",
                    "data": { "token": tok, "done": false, "is_thought": false }
                })
                .to_string();
                let _ = tx_off.send(msg).await;
            }
        });
        let (full, timed_out_off) = collect_stream_with_budget(rx_off, None).await;
        assert!(!timed_out_off, "tắt ngân sách thì không bao giờ cắt");
        assert_eq!(full, "Xin chào Telegram!");

        // 2. Bật ngân sách 55 ms -> cắt đúng hạn, bỏ qua thought, trả phần đã có và đóng kênh
        let (tx_on, rx_on) = tokio::sync::mpsc::channel::<String>(16);
        let producer = tokio::spawn(async move {
            let mut stopped_by_closed_channel = false;
            // Gửi một thought chunk (phải bị bỏ qua) và 1 token thật ngay lập tức
            let _ = tx_on
                .send(
                    serde_json::json!({
                        "id": "tg2",
                        "status": "ok",
                        "data": { "token": "secret thought", "done": false, "is_thought": true }
                    })
                    .to_string(),
                )
                .await;
            let _ = tx_on
                .send(
                    serde_json::json!({
                        "id": "tg2",
                        "status": "ok",
                        "data": { "token": "Phần đầu", "done": false, "is_thought": false }
                    })
                    .to_string(),
                )
                .await;
            for idx in 0..20 {
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                let msg = serde_json::json!({
                    "id": "tg2",
                    "status": "ok",
                    "data": { "token": format!(" +{idx}"), "done": false, "is_thought": false }
                })
                .to_string();
                if tx_on.send(msg).await.is_err() {
                    stopped_by_closed_channel = true;
                    break;
                }
            }
            stopped_by_closed_channel
        });
        let (partial, timed_out_on) =
            collect_stream_with_budget(rx_on, Some(std::time::Duration::from_millis(55))).await;
        assert!(
            timed_out_on,
            "vượt ngân sách 55ms phải dừng và báo timed_out"
        );
        assert!(
            partial.starts_with("Phần đầu") && !partial.contains("secret thought"),
            "phải giữ phần văn bản hiển thị đã có và không rò thought: got={partial:?}"
        );
        assert!(
            producer.await.expect("producer join"),
            "kênh stream của lượt Telegram phải đóng để dừng producer"
        );
    }

    /// K62 (DONE WHEN): chứng minh khi lượt Telegram hết hạn, chỉ lượt Telegram bị dừng qua
    /// kênh `CompletionStream` riêng — lượt chat trên Dashboard giữ vé riêng KHÔNG bị huỷ.
    #[tokio::test]
    async fn telegram_timeout_khong_huy_luot_chat_dashboard_song_song() {
        use super::{collect_stream_with_budget, extract_visible_stream_token};
        let _cancel_lock = crate::llm::engine::CANCEL_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());

        let dashboard_ticket = crate::llm::engine::issue_turn_ticket();
        let (tg_tx, tg_rx) = tokio::sync::mpsc::channel::<String>(16);
        let (dash_tx, mut dash_rx) = tokio::sync::mpsc::channel::<String>(16);

        // Giả lập luồng sinh của lượt Telegram sử dụng CompletionStream thật của lõi.
        let tg_worker = tokio::task::spawn_blocking(move || {
            let mut stream = crate::llm::engine::CompletionStream::new(&tg_tx);
            let mut forwarded = 0usize;
            for i in 0..40 {
                let piece = format!("tg{i} ");
                let chunk = serde_json::json!({
                    "id": "tg-turn",
                    "status": "ok",
                    "data": { "token": piece, "done": false, "is_thought": false }
                });
                if !stream.forward(&piece, &chunk) {
                    return (forwarded, true);
                }
                forwarded += 1;
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            (forwarded, false)
        });

        // Hết hạn lượt Telegram sau 40 ms
        let (tg_partial, tg_timed_out) =
            collect_stream_with_budget(tg_rx, Some(std::time::Duration::from_millis(40))).await;
        assert!(tg_timed_out, "lượt Telegram phải hết hạn");
        assert!(
            !tg_partial.is_empty(),
            "lượt Telegram phải trả lại phần đã sinh trước khi hết hạn"
        );
        let (tg_forwarded, tg_stopped) = tg_worker.await.expect("tg worker join");
        assert!(
            tg_stopped && tg_forwarded < 40,
            "CompletionStream của Telegram phải dừng sớm: forwarded={tg_forwarded}"
        );

        // Kiểm chứng lượt chat Dashboard cấp vé từ trước KHÔNG hề bị huỷ và vẫn chạy trọn vẹn!
        assert!(
            !crate::llm::engine::is_ticket_cancelled(dashboard_ticket),
            "vé của lượt Dashboard KHÔNG ĐƯỢC bị huỷ khi lượt Telegram hết hạn"
        );
        let dash_worker = tokio::task::spawn_blocking(move || {
            let _scope = crate::llm::engine::adopt_turn_ticket(dashboard_ticket);
            let _guard = crate::llm::engine::GeneratingGuard::enter();
            assert!(
                !crate::llm::engine::is_cancel_requested(),
                "is_cancel_requested() của Dashboard phải vẫn là false"
            );
            let mut stream = crate::llm::engine::CompletionStream::new(&dash_tx);
            for piece in ["Chào ", "Dashboard ", "nguyên vẹn!"] {
                let chunk = serde_json::json!({
                    "id": "dash-turn",
                    "status": "ok",
                    "data": { "token": piece, "done": false, "is_thought": false }
                });
                assert!(
                    stream.forward(piece, &chunk),
                    "CompletionStream của Dashboard phải tiếp tục trả true"
                );
            }
            stream.finish(Ok(crate::llm::CompletionOutput {
                text: "Chào Dashboard nguyên vẹn!".to_string(),
                prompt_tokens: 10,
                completion_tokens: 3,
                stop_reason: crate::llm::StopReason::EndOfTurn,
                reused_prefix_tokens: 0,
                prefill_ms: None,
            }))
        });

        let mut dash_collected = String::new();
        while let Some(raw) = dash_rx.recv().await {
            if let Some(piece) = extract_visible_stream_token(&raw) {
                dash_collected.push_str(&piece);
            }
        }
        let dash_out = dash_worker
            .await
            .expect("dash worker join")
            .expect("lượt Dashboard phải hoàn tất Ok không bị huỷ");
        assert_eq!(dash_out.text, "Chào Dashboard nguyên vẹn!");
        assert_eq!(dash_collected, "Chào Dashboard nguyên vẹn!");
    }
}
