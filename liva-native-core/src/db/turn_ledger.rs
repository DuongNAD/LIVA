//! Sổ sự kiện theo lượt (`turn_ledger`): mỗi lượt chat/thoại có một dòng, mở
//! lúc bắt đầu và đóng lúc kết thúc. Lượt còn mở khi tiến trình chết được
//! `repair_open_turns` đóng lại thành `interrupted` lúc khởi động.

use rusqlite::{Connection, params};

/// Lý do kết thúc lượt. Chuỗi trả về khớp ràng buộc CHECK của bảng.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnOutcome {
    Completed,
    Aborted,
    Error,
    MaxTokens,
    Interrupted,
}

impl TurnOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            TurnOutcome::Completed => "completed",
            TurnOutcome::Aborted => "aborted",
            TurnOutcome::Error => "error",
            TurnOutcome::MaxTokens => "max_tokens",
            TurnOutcome::Interrupted => "interrupted",
        }
    }
}

/// Dữ liệu ghi khi đóng lượt.
#[derive(Debug, Clone)]
pub struct TurnClose {
    pub ended_at_ms: i64,
    pub outcome: TurnOutcome,
    pub model_id: Option<String>,
    pub prompt_tokens: Option<i64>,
    pub reused_prefix_tokens: Option<i64>,
    pub completion_tokens: Option<i64>,
    /// Mảng JSON (chuỗi) các lát ngữ cảnh bị bỏ.
    pub dropped_slices: Option<String>,
    /// Câu trả lời dở, lưu NGUYÊN VĂN (plaintext). Khi nối dây phải cắt độ dài
    /// hoặc mã hoá trước khi ghi.
    pub partial_reply: Option<String>,
    /// Nhãn ngắn, ổn định. Với `outcome = 'error'` là nhãn lỗi; với
    /// `outcome = 'aborted'` là lý do huỷ thuộc [`ABORT_ERR_KINDS`] (hoặc `None`
    /// khi nơi gọi chưa biết lý do, ví dụ guard bị drop). Vì vậy `err_kind` khác
    /// rỗng KHÔNG còn đồng nghĩa với lỗi: truy vấn "lượt lỗi" phải lọc theo
    /// `outcome`, không theo `err_kind IS NOT NULL`.
    pub err_kind: Option<String>,
}

/// Tập đóng các lý do huỷ ghi vào `err_kind` của lượt `aborted`:
/// đổi phiên (`session_cancelled`), người dùng huỷ (`user_cancelled` qua
/// `request_cancel`), bị huỷ trước khi bắt đầu sinh
/// (`cancelled_before_generation`), và ngắt lời bằng giọng (`barge_in`).
pub const ABORT_ERR_KINDS: [&str; 4] = [
    "session_cancelled",
    "user_cancelled",
    "cancelled_before_generation",
    "barge_in",
];

/// Mở một lượt mới (`ended_at` NULL).
///
/// `turn_id` trùng một dòng đã có sẽ trả lỗi khoá chính (INSERT thường); nơi
/// gọi phải xử lý lỗi này để không làm hỏng lượt.
pub fn open_turn(
    conn: &Connection,
    turn_id: &str,
    entry_path: &str,
    started_at_ms: i64,
) -> Result<(), rusqlite::Error> {
    conn.execute(
        "INSERT INTO turn_ledger (turn_id, entry_path, started_at) \
         VALUES (?1, ?2, ?3)",
        params![turn_id, entry_path, started_at_ms],
    )?;
    Ok(())
}

/// Đóng lượt đang mở. Trả `false` nếu không có lượt mở với id đó (không ghi đè).
pub fn close_turn(
    conn: &Connection,
    turn_id: &str,
    close: &TurnClose,
) -> Result<bool, rusqlite::Error> {
    let n = conn.execute(
        "UPDATE turn_ledger SET ended_at = ?2, outcome = ?3, model_id = ?4, \
         prompt_tokens = ?5, reused_prefix_tokens = ?6, completion_tokens = ?7, \
         dropped_slices = ?8, partial_reply = ?9, err_kind = ?10 \
         WHERE turn_id = ?1 AND ended_at IS NULL",
        params![
            turn_id,
            close.ended_at_ms,
            close.outcome.as_str(),
            close.model_id,
            close.prompt_tokens,
            close.reused_prefix_tokens,
            close.completion_tokens,
            close.dropped_slices,
            close.partial_reply,
            close.err_kind,
        ],
    )?;
    Ok(n > 0)
}

/// Đóng MỌI lượt còn mở thành `interrupted` với `ended_at = now_ms`; trả số lượt
/// đã sửa. Không xoá, không cắt gì. Chỉ gọi một lần lúc khởi động (boot.rs),
/// trước mọi lượt của tiến trình này.
pub fn repair_open_turns(conn: &Connection, now_ms: i64) -> Result<usize, rusqlite::Error> {
    conn.execute(
        "UPDATE turn_ledger SET ended_at = ?1, outcome = 'interrupted' \
         WHERE ended_at IS NULL",
        params![now_ms],
    )
}
