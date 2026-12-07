//! Xuất dữ liệu cá nhân (JSON & Markdown) cho `memory:export_data` (K59 PR 2 / `QD-K46-0712`).
//!
//! Bất biến an ninh & denylist cứng (`K46_PLAN.md` §4.3):
//! - Chỉ xuất dữ liệu của chủ cục bộ (`owner_domain = 'memory_owner:local'`); không bao giờ đọc
//!   dữ liệu của tenant khác (`telegram:*`, `openai_api`, ...).
//! - Giải mã **fail-closed**: tin nhắn hoặc fact không mở được bằng khoá hiện tại được thay bằng
//!   [`LOCKED_PLACEHOLDER`] và đếm vào `stats.skipped_locked` — tuyệt đối KHÔNG rò chuỗi
//!   ciphertext `v2:...` hay `v1:...`.
//! - KHÔNG bao giờ đọc hay xuất: `LIVA_ENCRYPTION_KEY`, `key_id`, `facts_locked_backup`,
//!   `agent_checkpoints`, `session_events`, `audit_hash_chain`, `deletion_audit`, `vec_idx`,
//!   `PERSONA_LIVA`, cấu hình bí mật, hay đường dẫn đĩa tuyệt đối (`model_id` được lọc basename).

use crate::crypto::{EncryptionEngine, FactRead};
use crate::db::history::{sanitize_model_id, validate_conversation_id};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

pub const EXPORT_SCHEMA_VERSION: u32 = 1;
pub const LOCKED_PLACEHOLDER: &str =
    "[Nội dung đang bị khoá — không thể giải mã bằng khoá hiện tại]";

const LOCAL_OWNER_DOMAIN: &str = "memory_owner:local";
const MAX_EXPORT_CONVERSATIONS: i64 = 5_000;
const MAX_EXPORT_MESSAGES_PER_CONV: i64 = 50_000;
const MAX_EXPORT_FACTS: i64 = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    Json,
    Markdown,
}

impl ExportFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Markdown => "markdown",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Markdown => "md",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "json" => Ok(Self::Json),
            "markdown" | "md" => Ok(Self::Markdown),
            other => Err(format!(
                "Invalid export format '{other}'; expected 'json' or 'markdown'"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportScope {
    Single(String),
    All,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportRequest {
    pub format: ExportFormat,
    pub scope: ExportScope,
    pub include_facts: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExportStats {
    pub conversations: usize,
    pub messages: usize,
    pub facts: usize,
    pub skipped_locked: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExportOutput {
    pub schema_version: u32,
    pub exported_at_iso: String,
    pub format: String,
    pub filename_suggested: String,
    pub stats: ExportStats,
    pub content: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportedMessage {
    seq: i64,
    role: String,
    content: String,
    locked: bool,
    created_at_iso: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    model_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportedConversation {
    conversation_id: String,
    title: String,
    title_locked: bool,
    channel: String,
    pinned: bool,
    created_at_iso: String,
    updated_at_iso: String,
    messages: Vec<ExportedMessage>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportedFact {
    key: String,
    value: String,
    locked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    category: Option<String>,
    origin: String,
    confidence: f64,
    updated_at_iso: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct JsonExportDocument {
    schema_version: u32,
    exported_at_iso: String,
    scope: &'static str,
    stats: ExportStats,
    conversations: Vec<ExportedConversation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    facts: Option<Vec<ExportedFact>>,
}

/// Thuật toán Howard Hinnant `civil_from_days` đổi ngày từ Unix epoch sang `(năm, tháng, ngày)`.
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
}

fn decompose_utc_ms(ms: i64) -> (i64, u32, u32, u32, u32, u32) {
    let clamped = ms.max(0);
    let total_secs = clamped / 1_000;
    let days = total_secs.div_euclid(86_400);
    let sec_of_day = total_secs.rem_euclid(86_400) as u32;
    let (year, month, day) = civil_from_days(days);
    let hour = sec_of_day / 3_600;
    let min = (sec_of_day % 3_600) / 60;
    let sec = sec_of_day % 60;
    (year, month, day, hour, min, sec)
}

pub fn format_iso8601_utc(ms: i64) -> String {
    let (y, m, d, hh, mm, ss) = decompose_utc_ms(ms);
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

fn format_filename_stamp_utc(ms: i64) -> String {
    let (y, m, d, hh, mm, ss) = decompose_utc_ms(ms);
    format!("{y:04}{m:02}{d:02}-{hh:02}{mm:02}{ss:02}")
}

fn format_md_time_utc(ms: i64) -> String {
    let (y, m, d, hh, mm, _ss) = decompose_utc_ms(ms);
    format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02} UTC")
}

fn decrypt_strict_export(
    crypto: &EncryptionEngine,
    stored: &str,
    allow_empty: bool,
) -> (String, bool) {
    if allow_empty && stored.is_empty() {
        return (String::new(), false);
    }
    match crypto.try_decrypt(stored) {
        Ok(plain) => (plain, false),
        Err(_) => (LOCKED_PLACEHOLDER.to_string(), true),
    }
}

fn load_conversation_messages(
    conn: &Connection,
    crypto: &EncryptionEngine,
    conversation_id: &str,
    skipped_locked: &mut usize,
) -> Result<Vec<ExportedMessage>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT seq, role, content_enc, model_id, created_at_ms
         FROM conversation_messages
         WHERE owner_domain = ?1 AND conversation_id = ?2
         ORDER BY seq ASC
         LIMIT ?3",
    )?;
    let rows = stmt
        .query_map(
            params![
                LOCAL_OWNER_DOMAIN,
                conversation_id,
                MAX_EXPORT_MESSAGES_PER_CONV
            ],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            },
        )?
        .collect::<Result<Vec<_>, _>>()?;

    let mut out = Vec::with_capacity(rows.len());
    for (seq, role, content_enc, model_id, created_at_ms) in rows {
        let (content, locked) = decrypt_strict_export(crypto, &content_enc, false);
        if locked {
            *skipped_locked += 1;
        }
        out.push(ExportedMessage {
            seq,
            role,
            content,
            locked,
            created_at_iso: format_iso8601_utc(created_at_ms),
            model_id: sanitize_model_id(model_id.as_deref()),
        });
    }
    Ok(out)
}

fn load_exported_conversations(
    conn: &Connection,
    crypto: &EncryptionEngine,
    scope: &ExportScope,
    skipped_locked: &mut usize,
) -> Result<Vec<ExportedConversation>, String> {
    let headers: Vec<(String, String, String, i64, i64, i64)> = match scope {
        ExportScope::Single(conv_id) => {
            let valid_id = validate_conversation_id(conv_id)
                .map_err(|e| format!("Invalid conversationId: {e}"))?;
            let row = conn
                .query_row(
                    "SELECT conversation_id, channel, title_enc, created_at_ms, updated_at_ms, pinned
                     FROM conversations
                     WHERE owner_domain = ?1 AND conversation_id = ?2",
                    params![LOCAL_OWNER_DOMAIN, valid_id],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, i64>(3)?,
                            r.get::<_, i64>(4)?,
                            r.get::<_, i64>(5)?,
                        ))
                    },
                )
                .optional()
                .map_err(|e| format!("Failed to query conversation: {e}"))?;
            match row {
                Some(r) => vec![r],
                None => return Err(format!("Conversation '{valid_id}' not found")),
            }
        }
        ExportScope::All => {
            let mut stmt = conn
                .prepare(
                    "SELECT conversation_id, channel, title_enc, created_at_ms, updated_at_ms, pinned
                     FROM conversations
                     WHERE owner_domain = ?1
                     ORDER BY updated_at_ms DESC, conversation_id DESC
                     LIMIT ?2",
                )
                .map_err(|e| format!("Failed to prepare conversations export query: {e}"))?;
            stmt.query_map(params![LOCAL_OWNER_DOMAIN, MAX_EXPORT_CONVERSATIONS], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })
            .map_err(|e| format!("Failed to query conversations for export: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("Failed to read exported conversations: {e}"))?
        }
    };

    let mut result = Vec::with_capacity(headers.len());
    for (conversation_id, channel, title_enc, created_at_ms, updated_at_ms, pinned) in headers {
        let (title, title_locked) = decrypt_strict_export(crypto, &title_enc, true);
        if title_locked {
            *skipped_locked += 1;
        }
        let messages =
            load_conversation_messages(conn, crypto, &conversation_id, skipped_locked)
                .map_err(|e| format!("Failed to read messages for '{conversation_id}': {e}"))?;
        result.push(ExportedConversation {
            conversation_id,
            title,
            title_locked,
            channel,
            pinned: pinned != 0,
            created_at_iso: format_iso8601_utc(created_at_ms),
            updated_at_iso: format_iso8601_utc(updated_at_ms),
            messages,
        });
    }
    Ok(result)
}

fn load_exported_facts(
    conn: &Connection,
    crypto: &EncryptionEngine,
    skipped_locked: &mut usize,
) -> Result<Vec<ExportedFact>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT COALESCE(key, fact_id), value, category, origin, confidence, updated_at
             FROM facts
             WHERE valid_to IS NULL AND expired_at IS NULL
             ORDER BY updated_at DESC, COALESCE(key, fact_id) ASC
             LIMIT ?1",
        )
        .map_err(|e| format!("Failed to prepare facts export query: {e}"))?;
    let rows = stmt
        .query_map([MAX_EXPORT_FACTS], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, f64>(4)?,
                r.get::<_, i64>(5)?,
            ))
        })
        .map_err(|e| format!("Failed to query facts for export: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read facts for export: {e}"))?;

    let mut out = Vec::with_capacity(rows.len());
    for (key, raw_value, category, origin, confidence, updated_at) in rows {
        let (value, locked) = match crypto.read_fact(&raw_value) {
            FactRead::Ok(plain) => (plain, false),
            FactRead::Locked { .. } => {
                *skipped_locked += 1;
                (LOCKED_PLACEHOLDER.to_string(), true)
            }
        };
        out.push(ExportedFact {
            key,
            value,
            locked,
            category: category.filter(|c| !c.trim().is_empty()),
            origin,
            confidence,
            updated_at_iso: format_iso8601_utc(updated_at),
        });
    }
    Ok(out)
}

fn render_markdown(
    exported_at_iso: &str,
    conversations: &[ExportedConversation],
    facts: Option<&[ExportedFact]>,
    stats: &ExportStats,
) -> String {
    let mut md = String::new();
    let _ = writeln!(md, "# Xuất dữ liệu cá nhân Lyra");
    let _ = writeln!(md);
    let _ = writeln!(md, "- **Thời điểm xuất (UTC):** `{exported_at_iso}`");
    let _ = writeln!(md, "- **Số hội thoại:** {}", stats.conversations);
    let _ = writeln!(md, "- **Số tin nhắn:** {}", stats.messages);
    if facts.is_some() {
        let _ = writeln!(md, "- **Số ký ức (facts):** {}", stats.facts);
    }
    if stats.skipped_locked > 0 {
        let _ = writeln!(
            md,
            "- **Bản ghi đang bị khoá (không giải mã được bằng khoá hiện tại):** {}",
            stats.skipped_locked
        );
    }
    let _ = writeln!(md);

    for conv in conversations {
        let heading = if conv.title.trim().is_empty() {
            conv.conversation_id.as_str()
        } else {
            conv.title.as_str()
        };
        let _ = writeln!(md, "## {heading}");
        let _ = writeln!(md);
        let _ = writeln!(
            md,
            "- **Mã hội thoại:** `{}` | **Kênh:** `{}` | **Tạo lúc:** `{}` | **Cập nhật:** `{}`{}",
            conv.conversation_id,
            conv.channel,
            conv.created_at_iso,
            conv.updated_at_iso,
            if conv.pinned { " | **Đã ghim**" } else { "" }
        );
        let _ = writeln!(md);
        for msg in &conv.messages {
            let speaker = if msg.role == "user" {
                "Người dùng"
            } else {
                "Lyra"
            };
            let _ = writeln!(md, "### {speaker} ({})", msg.created_at_iso);
            let _ = writeln!(md);
            let _ = writeln!(md, "{}", msg.content);
            let _ = writeln!(md);
        }
    }

    if let Some(fact_list) = facts {
        let _ = writeln!(md, "## Ký ức đã nhớ");
        let _ = writeln!(md);
        if fact_list.is_empty() {
            let _ = writeln!(md, "_Chưa có ký ức hoạt động nào._");
        } else {
            for fact in fact_list {
                let cat = fact
                    .category
                    .as_deref()
                    .map(|c| format!(" [{c}]"))
                    .unwrap_or_default();
                let _ = writeln!(
                    md,
                    "- **{}**{} ({}, `{}`): {}",
                    fact.key, cat, fact.origin, fact.updated_at_iso, fact.value
                );
            }
        }
        let _ = writeln!(md);
    }

    // Tham chiếu nhẹ để giữ hàm định dạng thân thiện nếu cần về sau.
    let _ = format_md_time_utc;
    md
}

/// Thực hiện xuất dữ liệu cá nhân theo hợp đồng `memory:export_data` (thuần đọc SQLite, fail-closed).
pub fn export_personal_data(
    conn: &Connection,
    crypto: &EncryptionEngine,
    request: &ExportRequest,
    now_ms: Option<i64>,
) -> Result<ExportOutput, String> {
    let ts_ms = now_ms.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64
    });
    let exported_at_iso = format_iso8601_utc(ts_ms);
    let stamp = format_filename_stamp_utc(ts_ms);

    let mut skipped_locked = 0usize;
    let conversations =
        load_exported_conversations(conn, crypto, &request.scope, &mut skipped_locked)?;
    let facts = if request.include_facts {
        Some(load_exported_facts(conn, crypto, &mut skipped_locked)?)
    } else {
        None
    };

    let msg_count: usize = conversations.iter().map(|c| c.messages.len()).sum();
    let fact_count = facts.as_ref().map_or(0, Vec::len);
    let stats = ExportStats {
        conversations: conversations.len(),
        messages: msg_count,
        facts: fact_count,
        skipped_locked,
    };

    let content = match request.format {
        ExportFormat::Json => {
            let doc = JsonExportDocument {
                schema_version: EXPORT_SCHEMA_VERSION,
                exported_at_iso: exported_at_iso.clone(),
                scope: match request.scope {
                    ExportScope::Single(_) => "single",
                    ExportScope::All => "all",
                },
                stats: stats.clone(),
                conversations,
                facts,
            };
            serde_json::to_string_pretty(&doc)
                .map_err(|e| format!("Serialize export JSON failed: {e}"))?
        }
        ExportFormat::Markdown => {
            render_markdown(&exported_at_iso, &conversations, facts.as_deref(), &stats)
        }
    };

    let filename_suggested = format!("liva-export-{stamp}.{}", request.format.extension());
    Ok(ExportOutput {
        schema_version: EXPORT_SCHEMA_VERSION,
        exported_at_iso,
        format: request.format.as_str().to_string(),
        filename_suggested,
        stats,
        content,
    })
}
