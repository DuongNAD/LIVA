//! Lưu trữ lịch sử hội thoại mã hoá AES-256-GCM v2 và dọn tự động theo thời hạn (K59 PR 1 / K46).
//!
//! Bất biến an ninh:
//! - Tách biệt bảng lịch sử hiển thị (`conversations`, `conversation_messages`) khỏi
//!   chỉ mục ký ức RAG (`events`, `vectors_meta`, `vec_idx`, `facts`).
//! - KHÔNG tạo bảng FTS5 plaintext cho nội dung hội thoại.
//! - KHÔNG lưu phần suy nghĩ nội bộ (`thinking`) của model (`QD-K46-0712` mục 4).
//! - Mọi trường văn bản người dùng (`title_enc`, `content_enc`) bắt buộc mã hoá
//!   `v2:` qua [`EncryptionEngine::encrypt`]; đường đọc áp dụng **fail-closed tuyệt đối**
//!   (sai khoá hoặc ciphertext hỏng luôn trả `content = ""`, `locked = true`, không bao giờ
//!   rò chuỗi `v2:...` hay dữ liệu hỏng).
//! - Lượt dọn tự động [`sweep_history_retention`] chỉ xoá lịch sử hiển thị quá hạn chưa ghim
//!   (`conversations`, `conversation_messages`) — tuyệt đối KHÔNG xoá `events`, `vectors_meta`,
//!   `vec_idx`, `facts` (`QD-K46-0712` + `QD-MEMORY-0712` mục 2).

use crate::crypto::{DEFAULT_ENCRYPTION_KEY, EncryptionEngine};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

/// Độ dài tối đa của `conversation_id` (khớp `ConversationMemoryScope`).
pub const MAX_CONVERSATION_ID_LEN: usize = 128;
/// Độ dài tối đa (theo ký tự Unicode) của tiêu đề tự rút trước khi mã hoá.
pub const MAX_TITLE_CHARS: usize = 80;
/// Số hội thoại tối đa trả về trong một trang `list_conversations`.
pub const MAX_LIST_LIMIT: usize = 100;
/// Số tin nhắn tối đa trả về trong một trang `get_conversation`.
pub const MAX_MESSAGES_LIMIT: usize = 200;
/// Số hội thoại tối đa xử lý trong mỗi batch `sweep_history_retention`.
pub const MAX_RETENTION_BATCH_LIMIT: usize = 25;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConversationSummary {
    pub conversation_id: String,
    pub channel: String,
    pub title: String,
    pub title_locked: bool,
    pub message_count: i64,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConversationMessage {
    pub message_id: String,
    pub conversation_id: String,
    pub seq: i64,
    pub role: String,
    pub content: String,
    pub locked: bool,
    pub source_event_id: Option<String>,
    pub model_id: Option<String>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConversationPage {
    pub conversations: Vec<ConversationSummary>,
    pub has_more: bool,
    pub next_cursor_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConversationDetail {
    pub conversation: ConversationSummary,
    pub messages: Vec<ConversationMessage>,
    pub has_more: bool,
    pub locked_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryRetentionSweepReport {
    pub scope_hash: String,
    pub cutoff_ms: i64,
    pub batch_limit: usize,
    pub dry_run: bool,
    pub candidates: Vec<String>,
    pub deleted_conversations: i64,
    pub deleted_messages: i64,
    pub skipped_pinned: i64,
    pub has_more: bool,
    pub wal_truncated: bool,
}

#[derive(Debug, Serialize)]
struct HistorySweepAuditCounts {
    kind: &'static str,
    conversations: i64,
    conversation_messages: i64,
    skipped_pinned: i64,
}

fn now_unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn history_sweep_scope_hash(owner_domain: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    digest.update(b"liva-history-retention-sweep-v1\0");
    digest.update(owner_domain.as_bytes());
    hex::encode(digest.finalize())
}

/// Kiểm tra và chuẩn hoá `conversation_id`: dài 1–128 ký tự thuộc `[A-Za-z0-9._:-]`.
pub fn validate_conversation_id(conversation_id: &str) -> Result<&str, rusqlite::Error> {
    let trimmed = conversation_id.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_CONVERSATION_ID_LEN
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
    {
        return Err(rusqlite::Error::InvalidParameterName(
            "conversation_id must be 1..=128 ASCII chars from [A-Za-z0-9._:-]".to_string(),
        ));
    }
    Ok(trimmed)
}

/// Chuẩn hoá `owner_id` sang `memory_owner:{owner_id}` nhất quán với `db::deletion`.
pub fn owner_domain_for(owner_id: &str) -> Result<String, rusqlite::Error> {
    let trimmed = owner_id.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_CONVERSATION_ID_LEN
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(rusqlite::Error::InvalidParameterName(
            "owner_id must be non-empty without whitespace or control chars".to_string(),
        ));
    }
    if trimmed.starts_with("memory_owner:") {
        Ok(trimmed.to_string())
    } else {
        Ok(format!("memory_owner:{trimmed}"))
    }
}

/// Kiểm tra allowlist kênh hội thoại.
pub fn validate_channel(channel: &str) -> Result<&'static str, rusqlite::Error> {
    match channel.trim().to_ascii_lowercase().as_str() {
        "widget" => Ok("widget"),
        "voice" => Ok("voice"),
        "dashboard" => Ok("dashboard"),
        "telegram" => Ok("telegram"),
        _ => Err(rusqlite::Error::InvalidParameterName(
            "channel must be one of: widget, voice, dashboard, telegram".to_string(),
        )),
    }
}

/// Kiểm tra vai trò tin nhắn (`user` hoặc `assistant`).
pub fn validate_role(role: &str) -> Result<&'static str, rusqlite::Error> {
    match role.trim() {
        "user" => Ok("user"),
        "assistant" => Ok("assistant"),
        _ => Err(rusqlite::Error::InvalidParameterName(
            "role must be 'user' or 'assistant'".to_string(),
        )),
    }
}

/// Chỉ giữ tên tệp cơ bản cho `model_id`, không bao giờ lưu đường dẫn tuyệt đối trên đĩa.
pub fn sanitize_model_id(model_id: Option<&str>) -> Option<String> {
    let raw = model_id?.trim();
    if raw.is_empty() {
        return None;
    }
    let basename = raw.rsplit(['/', '\\']).next().unwrap_or(raw).trim();
    if basename.is_empty() || basename == "." || basename == ".." {
        return None;
    }
    let cleaned: String = basename
        .chars()
        .filter(|c| !c.is_control())
        .take(128)
        .collect();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// Rút gọn tiêu đề hội thoại an toàn theo ranh giới ký tự Unicode (`<= 80` ký tự).
pub fn derive_title_preview(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return String::new();
    }
    let count = collapsed.chars().count();
    if count <= MAX_TITLE_CHARS {
        return collapsed;
    }
    let mut prefix: String = collapsed.chars().take(MAX_TITLE_CHARS - 1).collect();
    while prefix.ends_with(' ') {
        prefix.pop();
    }
    prefix.push('…');
    prefix
}

/// Trả trạng thái khoá mã hoá hiện tại mà không phát cảnh báo giả (dùng cho UI/metadata).
pub fn encryption_status(crypto: &EncryptionEngine) -> &'static str {
    let default_id = EncryptionEngine::new_rescue(DEFAULT_ENCRYPTION_KEY).key_id();
    if crypto.key_id() == default_id {
        "default_key"
    } else {
        "custom_key"
    }
}

fn encrypt_required(crypto: &EncryptionEngine, plaintext: &str) -> Result<String, rusqlite::Error> {
    let ciphertext = crypto.encrypt(plaintext).map_err(|err| {
        rusqlite::Error::ToSqlConversionFailure(Box::new(std::io::Error::other(format!(
            "history encryption failed: {err}"
        ))))
    })?;
    if !ciphertext.starts_with("v2:") {
        return Err(rusqlite::Error::ToSqlConversionFailure(Box::new(
            std::io::Error::other("history encryption invariant violated: missing v2: prefix"),
        )));
    }
    Ok(ciphertext)
}

/// Giải mã **fail-closed tuyệt đối** cho bảng lịch sử hội thoại mới.
///
/// Khác với `facts` (vốn cần passthrough plaintext legacy trước migration v11), các bảng
/// `conversations` và `conversation_messages` được sinh ra từ đầu với mã hoá bắt buộc:
/// mọi bản ghi không giải mã được (`AuthFailed`, `NotUtf8`, `BadFormat`, hoặc bị chèn
/// plaintext trái phép) đều trả `("", true)` để không rò ciphertext hay dữ liệu giả mạo.
fn decrypt_fail_closed(
    crypto: &EncryptionEngine,
    stored: &str,
    allow_empty: bool,
) -> (String, bool) {
    if allow_empty && stored.is_empty() {
        return (String::new(), false);
    }
    match crypto.try_decrypt(stored) {
        Ok(plain) => (plain, false),
        Err(_) => (String::new(), true),
    }
}

/// Tạo mới một hội thoại trống (hoặc đặt tiêu đề ban đầu, đã mã hoá AES-256-GCM v2).
pub fn create_conversation(
    conn: &Connection,
    crypto: &EncryptionEngine,
    owner_id: &str,
    conversation_id: Option<&str>,
    channel: &str,
    title: Option<&str>,
    now_ms: Option<i64>,
) -> Result<ConversationSummary, rusqlite::Error> {
    let owner_domain = owner_domain_for(owner_id)?;
    let channel = validate_channel(channel)?;
    let conv_id = match conversation_id {
        Some(id) => validate_conversation_id(id)?.to_string(),
        None => format!("conv_{}", uuid::Uuid::new_v4()),
    };
    let ts = now_ms.unwrap_or_else(now_unix_ms);
    let clean_title = title.map(derive_title_preview).unwrap_or_default();
    let title_enc = if clean_title.is_empty() {
        String::new()
    } else {
        encrypt_required(crypto, &clean_title)?
    };

    conn.execute(
        "INSERT INTO conversations (
             conversation_id, owner_domain, channel, title_enc,
             message_count, created_at_ms, updated_at_ms, pinned
         ) VALUES (?1, ?2, ?3, ?4, 0, ?5, ?5, 0)",
        params![conv_id, owner_domain, channel, title_enc, ts],
    )?;

    Ok(ConversationSummary {
        conversation_id: conv_id,
        channel: channel.to_string(),
        title: clean_title,
        title_locked: false,
        message_count: 0,
        created_at_ms: ts,
        updated_at_ms: ts,
        pinned: false,
    })
}

fn ensure_conversation_owned_in_tx(
    tx: &rusqlite::Transaction<'_>,
    crypto: &EncryptionEngine,
    owner_domain: &str,
    conversation_id: &str,
    channel: &str,
    candidate_title_text: Option<&str>,
    ts: i64,
) -> Result<(), rusqlite::Error> {
    let existing: Option<(String, String)> = tx
        .query_row(
            "SELECT owner_domain, title_enc FROM conversations WHERE conversation_id = ?1",
            [conversation_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;

    match existing {
        Some((existing_owner, existing_title_enc)) => {
            if existing_owner != owner_domain {
                return Err(rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CONSTRAINT),
                    Some("conversation_id already belongs to a different owner_domain".to_string()),
                ));
            }
            if existing_title_enc.is_empty()
                && let Some(text) = candidate_title_text
            {
                let preview = derive_title_preview(text);
                if !preview.is_empty() {
                    let title_enc = encrypt_required(crypto, &preview)?;
                    tx.execute(
                        "UPDATE conversations SET title_enc = ?1
                         WHERE conversation_id = ?2 AND owner_domain = ?3",
                        params![title_enc, conversation_id, owner_domain],
                    )?;
                }
            }
        }
        None => {
            let title_enc = match candidate_title_text {
                Some(text) => {
                    let preview = derive_title_preview(text);
                    if preview.is_empty() {
                        String::new()
                    } else {
                        encrypt_required(crypto, &preview)?
                    }
                }
                None => String::new(),
            };
            tx.execute(
                "INSERT INTO conversations (
                     conversation_id, owner_domain, channel, title_enc,
                     message_count, created_at_ms, updated_at_ms, pinned
                 ) VALUES (?1, ?2, ?3, ?4, 0, ?5, ?5, 0)",
                params![conversation_id, owner_domain, channel, title_enc, ts],
            )?;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn insert_message_in_tx(
    tx: &rusqlite::Transaction<'_>,
    crypto: &EncryptionEngine,
    owner_domain: &str,
    conversation_id: &str,
    role: &'static str,
    content: &str,
    source_event_id: Option<&str>,
    model_id: Option<String>,
    ts: i64,
) -> Result<ConversationMessage, rusqlite::Error> {
    let next_seq: i64 = tx.query_row(
        "SELECT COALESCE(MAX(seq), 0) + 1 FROM conversation_messages WHERE conversation_id = ?1",
        [conversation_id],
        |row| row.get(0),
    )?;
    let message_id = format!("msg_{}", uuid::Uuid::new_v4());
    let content_enc = encrypt_required(crypto, content)?;
    let clean_source_event = source_event_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    tx.execute(
        "INSERT INTO conversation_messages (
             message_id, conversation_id, owner_domain, seq, role,
             content_enc, source_event_id, model_id, created_at_ms
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            message_id,
            conversation_id,
            owner_domain,
            next_seq,
            role,
            content_enc,
            clean_source_event,
            model_id,
            ts,
        ],
    )?;

    tx.execute(
        "UPDATE conversations
         SET message_count = message_count + 1,
             updated_at_ms = CASE WHEN ?1 > updated_at_ms THEN ?1 ELSE updated_at_ms END
         WHERE conversation_id = ?2 AND owner_domain = ?3",
        params![ts, conversation_id, owner_domain],
    )?;

    Ok(ConversationMessage {
        message_id,
        conversation_id: conversation_id.to_string(),
        seq: next_seq,
        role: role.to_string(),
        content: content.to_string(),
        locked: false,
        source_event_id: clean_source_event,
        model_id,
        created_at_ms: ts,
    })
}

/// Ghi thêm một tin nhắn (`user` hoặc `assistant`) vào hội thoại với mã hoá bắt buộc `v2:`.
///
/// Tự tạo dòng `conversations` nếu chưa có; từ chối nếu `conversation_id` thuộc `owner_domain` khác.
#[allow(clippy::too_many_arguments)]
pub fn append_message(
    conn: &Connection,
    crypto: &EncryptionEngine,
    owner_id: &str,
    conversation_id: &str,
    channel: &str,
    role: &str,
    content: &str,
    source_event_id: Option<&str>,
    model_id: Option<&str>,
    now_ms: Option<i64>,
) -> Result<ConversationMessage, rusqlite::Error> {
    let owner_domain = owner_domain_for(owner_id)?;
    let conversation_id = validate_conversation_id(conversation_id)?;
    let channel = validate_channel(channel)?;
    let role = validate_role(role)?;
    let model_id = sanitize_model_id(model_id);
    let ts = now_ms.unwrap_or_else(now_unix_ms);

    let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let candidate_title = if role == "user" { Some(content) } else { None };
    ensure_conversation_owned_in_tx(
        &tx,
        crypto,
        &owner_domain,
        conversation_id,
        channel,
        candidate_title,
        ts,
    )?;
    let msg = insert_message_in_tx(
        &tx,
        crypto,
        &owner_domain,
        conversation_id,
        role,
        content,
        source_event_id,
        model_id,
        ts,
    )?;
    tx.commit()?;
    Ok(msg)
}

/// Ghi nguyên tử cặp lượt `(user, assistant)` trong một transaction `IMMEDIATE`.
///
/// Dùng cho đường lưu lượt ở PR 3a (`persist_turn_scoped`): không bao giờ lưu `thinking`
/// (`QD-K46-0712` mục 4), không phụ thuộc `state.embedder`.
#[allow(clippy::too_many_arguments)]
pub fn append_turn_pair(
    conn: &Connection,
    crypto: &EncryptionEngine,
    owner_id: &str,
    conversation_id: &str,
    channel: &str,
    user_content: &str,
    assistant_content: &str,
    source_event_id: Option<&str>,
    model_id: Option<&str>,
    now_ms: Option<i64>,
) -> Result<(ConversationMessage, ConversationMessage), rusqlite::Error> {
    let owner_domain = owner_domain_for(owner_id)?;
    let conversation_id = validate_conversation_id(conversation_id)?;
    let channel = validate_channel(channel)?;
    let model_id = sanitize_model_id(model_id);
    let ts = now_ms.unwrap_or_else(now_unix_ms);

    let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    ensure_conversation_owned_in_tx(
        &tx,
        crypto,
        &owner_domain,
        conversation_id,
        channel,
        Some(user_content),
        ts,
    )?;
    let user_msg = insert_message_in_tx(
        &tx,
        crypto,
        &owner_domain,
        conversation_id,
        "user",
        user_content,
        source_event_id,
        None,
        ts,
    )?;
    let assistant_msg = insert_message_in_tx(
        &tx,
        crypto,
        &owner_domain,
        conversation_id,
        "assistant",
        assistant_content,
        source_event_id,
        model_id,
        ts,
    )?;
    tx.commit()?;
    Ok((user_msg, assistant_msg))
}

/// Đặt hoặc bỏ ghim một hội thoại. Hội thoại được ghim (`pinned = true`) không bị
/// [`sweep_history_retention`] dọn tự động (`QD-K46-0712` mục 2).
pub fn set_conversation_pinned(
    conn: &Connection,
    owner_id: &str,
    conversation_id: &str,
    pinned: bool,
) -> Result<bool, rusqlite::Error> {
    let owner_domain = owner_domain_for(owner_id)?;
    let conversation_id = validate_conversation_id(conversation_id)?;
    let updated = conn.execute(
        "UPDATE conversations SET pinned = ?1
         WHERE owner_domain = ?2 AND conversation_id = ?3",
        params![i64::from(pinned), owner_domain, conversation_id],
    )?;
    Ok(updated > 0)
}

/// Liệt kê hội thoại thuộc đúng `owner_domain`, mới nhất trước, có phân trang cursor.
pub fn list_conversations(
    conn: &Connection,
    crypto: &EncryptionEngine,
    owner_id: &str,
    limit: usize,
    before_updated_at_ms: Option<i64>,
    channel: Option<&str>,
) -> Result<ConversationPage, rusqlite::Error> {
    let owner_domain = owner_domain_for(owner_id)?;
    let limit = limit.clamp(1, MAX_LIST_LIMIT);
    let channel_filter = match channel {
        Some(ch) if !ch.trim().is_empty() => Some(validate_channel(ch)?),
        _ => None,
    };
    let fetch_limit = (limit + 1) as i64;

    let mut stmt = conn.prepare(
        "SELECT conversation_id, channel, title_enc, message_count,
                created_at_ms, updated_at_ms, pinned
         FROM conversations
         WHERE owner_domain = ?1
           AND (?2 IS NULL OR updated_at_ms < ?2)
           AND (?3 IS NULL OR channel = ?3)
         ORDER BY updated_at_ms DESC, conversation_id DESC
         LIMIT ?4",
    )?;
    let rows = stmt
        .query_map(
            params![
                owner_domain,
                before_updated_at_ms,
                channel_filter,
                fetch_limit
            ],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, i64>(6)?,
                ))
            },
        )?
        .collect::<Result<Vec<_>, _>>()?;

    let has_more = rows.len() > limit;
    let mut conversations = Vec::with_capacity(rows.len().min(limit));
    for (conversation_id, ch, title_enc, message_count, created_at_ms, updated_at_ms, pinned) in
        rows.into_iter().take(limit)
    {
        let (title, title_locked) = decrypt_fail_closed(crypto, &title_enc, true);
        conversations.push(ConversationSummary {
            conversation_id,
            channel: ch,
            title,
            title_locked,
            message_count,
            created_at_ms,
            updated_at_ms,
            pinned: pinned != 0,
        });
    }
    let next_cursor_ms = if has_more {
        conversations.last().map(|c| c.updated_at_ms)
    } else {
        None
    };
    Ok(ConversationPage {
        conversations,
        has_more,
        next_cursor_ms,
    })
}

/// Đọc chi tiết một hội thoại thuộc đúng `owner_domain` kèm trang tin nhắn gần nhất theo `seq ASC`.
///
/// Bản ghi không giải mã được trả về `content = ""`, `locked = true` và được cộng vào `locked_count`.
pub fn get_conversation(
    conn: &Connection,
    crypto: &EncryptionEngine,
    owner_id: &str,
    conversation_id: &str,
    limit: usize,
    before_seq: Option<i64>,
) -> Result<Option<ConversationDetail>, rusqlite::Error> {
    let owner_domain = owner_domain_for(owner_id)?;
    let conversation_id = validate_conversation_id(conversation_id)?;
    let limit = limit.clamp(1, MAX_MESSAGES_LIMIT);
    let fetch_limit = (limit + 1) as i64;

    let header: Option<(String, String, i64, i64, i64, i64)> = conn
        .query_row(
            "SELECT channel, title_enc, message_count, created_at_ms, updated_at_ms, pinned
             FROM conversations
             WHERE owner_domain = ?1 AND conversation_id = ?2",
            params![owner_domain, conversation_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .optional()?;

    let Some((channel, title_enc, message_count, created_at_ms, updated_at_ms, pinned)) = header
    else {
        return Ok(None);
    };
    let (title, title_locked) = decrypt_fail_closed(crypto, &title_enc, true);
    let conversation = ConversationSummary {
        conversation_id: conversation_id.to_string(),
        channel,
        title,
        title_locked,
        message_count,
        created_at_ms,
        updated_at_ms,
        pinned: pinned != 0,
    };

    let mut stmt = conn.prepare(
        "SELECT message_id, seq, role, content_enc, source_event_id, model_id, created_at_ms
         FROM conversation_messages
         WHERE owner_domain = ?1
           AND conversation_id = ?2
           AND (?3 IS NULL OR seq < ?3)
         ORDER BY seq DESC
         LIMIT ?4",
    )?;
    let mut rows = stmt
        .query_map(
            params![owner_domain, conversation_id, before_seq, fetch_limit],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, i64>(6)?,
                ))
            },
        )?
        .collect::<Result<Vec<_>, _>>()?;

    let has_more = rows.len() > limit;
    rows.truncate(limit);
    rows.reverse();

    let mut locked_count: i64 = 0;
    let mut messages = Vec::with_capacity(rows.len());
    for (message_id, seq, role, content_enc, source_event_id, model_id, msg_created_at_ms) in rows {
        let (content, locked) = decrypt_fail_closed(crypto, &content_enc, false);
        if locked {
            locked_count += 1;
        }
        messages.push(ConversationMessage {
            message_id,
            conversation_id: conversation_id.to_string(),
            seq,
            role,
            content,
            locked,
            source_event_id,
            model_id,
            created_at_ms: msg_created_at_ms,
        });
    }

    Ok(Some(ConversationDetail {
        conversation,
        messages,
        has_more,
        locked_count,
    }))
}

/// Dọn tự động lịch sử hiển thị quá hạn (`history.retention_days`) theo `QD-K46-0712` & `QD-MEMORY-0712`.
///
/// **Bất biến bắt buộc:**
/// - **Chỉ xoá** `conversations` và `conversation_messages` thuộc `owner_domain`, có `pinned = 0`
///   và `updated_at_ms < cutoff_ms`.
/// - **Tuyệt đối KHÔNG xoá** `events`, `vectors_meta`, `vec_idx`, `vectors_fts`, `facts`,
///   `facts_locked_backup`, `agent_checkpoints`, `evidence_log`, hay `l3_edges`.
/// - Hội thoại được ghim (`pinned = 1`) được bỏ qua và ghi vào `skipped_pinned`.
/// - Ghi 1 bản ghi kiểm toán không chứa plaintext vào `deletion_audit`, bật `PRAGMA secure_delete = ON`
///   và chạy `PRAGMA wal_checkpoint(TRUNCATE)` khi `dry_run == false`.
pub fn sweep_history_retention(
    conn: &Connection,
    owner_id: &str,
    cutoff_ms: i64,
    batch_limit: usize,
    dry_run: bool,
) -> Result<HistoryRetentionSweepReport, rusqlite::Error> {
    let owner_domain = owner_domain_for(owner_id)?;
    if cutoff_ms <= 0 {
        return Err(rusqlite::Error::InvalidParameterName(
            "cutoff_ms must be positive".to_string(),
        ));
    }
    let batch_limit = batch_limit.clamp(1, MAX_RETENTION_BATCH_LIMIT);
    let scope_hash = history_sweep_scope_hash(&owner_domain);
    let request_id = format!("hret_{}", uuid::Uuid::new_v4());
    let now = now_unix_ms();

    conn.execute_batch("PRAGMA secure_delete = ON;")?;
    let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;

    let skipped_pinned: i64 = tx.query_row(
        "SELECT COUNT(*) FROM conversations
         WHERE owner_domain = ?1 AND pinned = 1 AND updated_at_ms < ?2",
        params![owner_domain, cutoff_ms],
        |row| row.get(0),
    )?;
    let total_eligible: i64 = tx.query_row(
        "SELECT COUNT(*) FROM conversations
         WHERE owner_domain = ?1 AND pinned = 0 AND updated_at_ms < ?2",
        params![owner_domain, cutoff_ms],
        |row| row.get(0),
    )?;
    let candidates: Vec<String> = {
        let mut stmt = tx.prepare(
            "SELECT conversation_id FROM conversations
             WHERE owner_domain = ?1 AND pinned = 0 AND updated_at_ms < ?2
             ORDER BY updated_at_ms ASC, conversation_id ASC
             LIMIT ?3",
        )?;
        stmt.query_map(
            params![owner_domain, cutoff_ms, batch_limit as i64],
            |row| row.get::<_, String>(0),
        )?
        .collect::<Result<Vec<_>, _>>()?
    };
    let has_more = total_eligible > candidates.len() as i64;

    let mut total_messages: i64 = 0;
    for conv_id in &candidates {
        let msg_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM conversation_messages
             WHERE owner_domain = ?1 AND conversation_id = ?2",
            params![owner_domain, conv_id],
            |row| row.get(0),
        )?;
        total_messages += msg_count;
    }
    let total_conversations = candidates.len() as i64;

    let audit_counts = HistorySweepAuditCounts {
        kind: "history_display_retention",
        conversations: total_conversations,
        conversation_messages: total_messages,
        skipped_pinned,
    };
    let counts_json = serde_json::to_string(&audit_counts)
        .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
    tx.execute(
        "INSERT INTO deletion_audit (audit_id, scope_hash, dry_run, counts_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![request_id, scope_hash, i64::from(dry_run), counts_json, now],
    )?;

    if !dry_run {
        let mut deleted_messages_total: i64 = 0;
        let mut deleted_conversations_total: i64 = 0;
        for conv_id in &candidates {
            let msg_deleted = tx.execute(
                "DELETE FROM conversation_messages
                 WHERE owner_domain = ?1 AND conversation_id = ?2",
                params![owner_domain, conv_id],
            )? as i64;
            let conv_deleted = tx.execute(
                "DELETE FROM conversations
                 WHERE owner_domain = ?1 AND conversation_id = ?2 AND pinned = 0",
                params![owner_domain, conv_id],
            )? as i64;
            deleted_messages_total += msg_deleted;
            deleted_conversations_total += conv_deleted;
        }
        if deleted_messages_total != total_messages {
            return Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CONSTRAINT),
                Some(format!(
                    "history retention mismatch for conversation_messages: expected {total_messages}, deleted {deleted_messages_total}"
                )),
            ));
        }
        if deleted_conversations_total != total_conversations {
            return Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CONSTRAINT),
                Some(format!(
                    "history retention mismatch for conversations: expected {total_conversations}, deleted {deleted_conversations_total}"
                )),
            ));
        }
    }
    tx.commit()?;

    let wal_truncated = if dry_run || total_conversations == 0 {
        false
    } else {
        match conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        }) {
            Ok((busy, log_frames, checkpointed)) => {
                busy == 0 && (log_frames <= 0 || checkpointed == log_frames)
            }
            Err(error) => {
                tracing::warn!(%error, "history retention sweep could not truncate WAL");
                false
            }
        }
    };

    Ok(HistoryRetentionSweepReport {
        scope_hash,
        cutoff_ms,
        batch_limit,
        dry_run,
        candidates,
        deleted_conversations: total_conversations,
        deleted_messages: total_messages,
        skipped_pinned,
        has_more,
        wal_truncated,
    })
}
