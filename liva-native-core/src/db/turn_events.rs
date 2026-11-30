//! Sự kiện theo lượt (`turn_events`): mỗi lần `ExecPolicy` trả `ask` ghi một
//! dòng "hỏi", và khi có kết cục (đồng ý / từ chối / hết hạn) ghi một dòng
//! "quyết định" cùng `ask_id` và `turn_id`.
//!
//! Mỗi dòng "hỏi" mang `expires_at` riêng (do loại câu hỏi quyết định, không có
//! TTL chung). [`expire_open_asks`] đóng các câu hỏi quá hạn thành `expired`;
//! nó được gọi mỗi khi ghi câu hỏi mới và một lần lúc khởi động, nên không phụ
//! thuộc việc UI có gọi gì hay không.
//!
//! Chỉ lưu tên tool; không lưu tham số thô hay nội dung người dùng.

use rusqlite::{Connection, OptionalExtension, params};

/// Kết cục của một câu hỏi xác nhận. Chuỗi khớp ràng buộc CHECK của bảng.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskDecision {
    Approved,
    Denied,
    Expired,
}

impl AskDecision {
    pub fn as_str(self) -> &'static str {
        match self {
            AskDecision::Approved => "approved",
            AskDecision::Denied => "denied",
            AskDecision::Expired => "expired",
        }
    }
}

/// Ghi sự kiện "hỏi" cho `turn_id`/`tool`, hết hạn lúc `expires_at_ms`; trả
/// `ask_id` mới để nối quyết định.
pub fn record_ask(
    conn: &Connection,
    turn_id: &str,
    tool: &str,
    ts_ms: i64,
    expires_at_ms: i64,
) -> Result<String, rusqlite::Error> {
    let ask_id = uuid::Uuid::new_v4().to_string();
    record_ask_with_id(conn, turn_id, tool, &ask_id, ts_ms, expires_at_ms)?;
    Ok(ask_id)
}

/// Như [`record_ask`] nhưng `ask_id` do bên gọi đặt (ví dụ `draft_id` của outbox,
/// để xác nhận/hủy/hết hạn của bản nháp nối được về câu hỏi). Gọi lại với cùng
/// `ask_id` và cùng `turn_id` là no-op; cùng `ask_id` mà khác `turn_id` cũng
/// không ghi đè nhưng được `warn` (không im lặng).
///
/// Trước khi ghi, đóng các câu hỏi cũ đã quá hạn (xem [`expire_open_asks`]).
pub fn record_ask_with_id(
    conn: &Connection,
    turn_id: &str,
    tool: &str,
    ask_id: &str,
    ts_ms: i64,
    expires_at_ms: i64,
) -> Result<(), rusqlite::Error> {
    expire_open_asks(conn, ts_ms)?;
    let n = conn.execute(
        "INSERT OR IGNORE INTO turn_events (turn_id, ts, kind, tool, decision, ask_id, expires_at) \
         VALUES (?1, ?2, 'ask', ?3, NULL, ?4, ?5)",
        params![turn_id, ts_ms, tool, ask_id, expires_at_ms],
    )?;
    if n == 0 {
        let cu: Option<String> = conn
            .query_row(
                "SELECT turn_id FROM turn_events WHERE ask_id = ?1 AND kind = 'ask'",
                [ask_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(cu) = cu.filter(|cu| cu != turn_id) {
            tracing::warn!(
                "turn_events: ask_id '{ask_id}' đã gắn lượt '{cu}', bỏ qua lần ghi cho lượt '{turn_id}'"
            );
        }
    }
    Ok(())
}

/// Ghi sự kiện "quyết định" cho câu hỏi `ask_id`. Trả `false` nếu không có câu
/// hỏi đó hoặc nó đã có quyết định (mỗi câu hỏi chỉ được quyết một lần).
pub fn record_decision(
    conn: &Connection,
    ask_id: &str,
    decision: AskDecision,
    ts_ms: i64,
) -> Result<bool, rusqlite::Error> {
    let ask: Option<(String, String)> = conn
        .query_row(
            "SELECT turn_id, tool FROM turn_events WHERE ask_id = ?1 AND kind = 'ask'",
            [ask_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((turn_id, tool)) = ask else {
        return Ok(false);
    };
    let n = conn.execute(
        "INSERT OR IGNORE INTO turn_events (turn_id, ts, kind, tool, decision, ask_id) \
         VALUES (?1, ?2, 'decision', ?3, ?4, ?5)",
        params![turn_id, ts_ms, tool, decision.as_str(), ask_id],
    )?;
    Ok(n > 0)
}

/// Đánh `expired` mọi câu hỏi chưa có quyết định mà `expires_at` đã đến
/// (`expires_at <= now_ms`); trả số câu hỏi được đóng.
pub fn expire_open_asks(conn: &Connection, now_ms: i64) -> Result<usize, rusqlite::Error> {
    conn.execute(
        "INSERT OR IGNORE INTO turn_events (turn_id, ts, kind, tool, decision, ask_id) \
         SELECT a.turn_id, ?1, 'decision', a.tool, 'expired', a.ask_id \
         FROM turn_events a \
         WHERE a.kind = 'ask' AND a.expires_at <= ?1 AND NOT EXISTS ( \
             SELECT 1 FROM turn_events d WHERE d.ask_id = a.ask_id AND d.kind = 'decision')",
        params![now_ms],
    )
}
