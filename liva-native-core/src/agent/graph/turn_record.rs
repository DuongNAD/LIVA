//! Nối sổ sự kiện theo lượt (`turn_ledger`) vào đường thoại: sinh mã lượt,
//! ánh xạ kết quả của node `chat_completion` sang `TurnClose`, và hai hàm ghi
//! bất đồng bộ (mở/đóng lượt). Lỗi ghi chỉ cảnh báo, không làm hỏng lượt.
//!
//! `dropped_slices` luôn để trống. `partial_reply` chỉ có giá trị khi nút
//! `chat_completion` bị huỷ sau khi người dùng đã nghe >= 1 mệnh đề
//! ([`build_close_with_partial`], đã cắt độ dài và mã hoá); đường chữ
//! (`chat_close`) vẫn để trống. `reused_prefix_tokens` chỉ có ở đường chữ.

use crate::db::DatabasePool as Database;
use crate::db::turn_ledger::{ABORT_ERR_KINDS, TurnClose, TurnOutcome, close_turn, open_turn};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// Đường vào ghi trong sổ cho node thoại.
pub const VOICE_ENTRY_PATH: &str = "voice";
/// Đường vào cho chat gõ chữ (lệnh `chat:completion`).
pub const CHAT_ENTRY_PATH: &str = "chat";
/// Đường vào cho tin nhắn Telegram.
pub const TELEGRAM_ENTRY_PATH: &str = "telegram";
/// Đường vào cho API tương thích OpenAI.
pub const OPENAI_ENTRY_PATH: &str = "openai";

static TURN_COUNTER: AtomicU64 = AtomicU64::new(0);
static BOOT_NANOS: OnceLock<u128> = OnceLock::new();

/// Mã lượt duy nhất trong tiến trình (bộ đếm) và giữa các lần chạy (thời điểm
/// khởi động tính bằng nano giây + pid).
pub fn next_turn_id() -> String {
    let boot = *BOOT_NANOS.get_or_init(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    });
    let n = TURN_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{boot:x}-{:x}-{n:x}", std::process::id())
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

/// Số liệu của một lượt thành công.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnTokens {
    pub prompt: usize,
    pub completion: usize,
}

/// Phân loại lỗi của lượt thành nhãn ngắn, ổn định để ghi vào `err_kind`
/// (không chứa nội dung người dùng).
pub fn classify_error(err: &str) -> &'static str {
    if err.contains("session cancelled") {
        "session_cancelled"
    } else if err.contains("requested by user") {
        "user_cancelled"
    } else if err.contains("LLM cancelled") {
        "cancelled_before_generation"
    } else if err.contains("TTS chunk receiver closed") {
        "tts_receiver_closed"
    } else if err.contains("TTS chunk queue remained full") {
        "tts_backpressure"
    } else if err.contains(crate::llm::engine::ERR_NO_MODEL) {
        "no_model"
    } else if err.starts_with("panic") {
        "panic"
    } else {
        "generation_failed"
    }
}

/// Hàm thuần: kết quả của lượt → (lý do kết thúc, `err_kind`).
/// Thành công → `Completed`; huỷ → `Aborted` kèm nhãn lý do huỷ
/// (`session_cancelled` = đổi phiên, `user_cancelled` = ngắt lời/huỷ do người
/// dùng, `cancelled_before_generation` = huỷ trước khi sinh); còn lại → `Error`
/// kèm nhãn lỗi. `err_kind` khác rỗng không còn nghĩa là lỗi: xem `outcome`.
pub fn map_turn_result(result: &Result<TurnTokens, String>) -> (TurnOutcome, Option<String>) {
    match result {
        Ok(_) => (TurnOutcome::Completed, None),
        Err(e) => {
            let kind = classify_error(e);
            let outcome = if ABORT_ERR_KINDS.contains(&kind) {
                TurnOutcome::Aborted
            } else {
                TurnOutcome::Error
            };
            (outcome, Some(kind.to_string()))
        }
    }
}

/// Dựng dữ liệu đóng lượt. `model_id` rỗng coi như không có.
pub fn build_close(
    result: &Result<TurnTokens, String>,
    model_id: &str,
    ended_at_ms: i64,
) -> TurnClose {
    let (outcome, err_kind) = map_turn_result(result);
    let (prompt_tokens, completion_tokens) = match result {
        Ok(t) => (Some(t.prompt as i64), Some(t.completion as i64)),
        Err(_) => (None, None),
    };
    TurnClose {
        ended_at_ms,
        outcome,
        model_id: (!model_id.is_empty()).then(|| model_id.to_string()),
        prompt_tokens,
        // Chưa có nguồn: kết quả của node thoại (`TurnTokens`) chỉ mang số token
        // prompt/completion, chưa mang `reused_prefix_tokens` của `CompletionOutput`.
        reused_prefix_tokens: None,
        completion_tokens,
        // Chưa có nguồn: bộ dựng prompt chưa trả danh sách lát bị bỏ về nơi gọi.
        dropped_slices: None,
        partial_reply: None,
        err_kind,
    }
}

/// Như [`build_close`] nhưng kèm phần trả lời dở ĐÃ cắt độ dài và mã hoá
/// (`heard_reply::partial_reply_for_ledger`). Người gọi không được truyền
/// plaintext vào đây.
pub fn build_close_with_partial(
    result: &Result<TurnTokens, String>,
    model_id: &str,
    ended_at_ms: i64,
    partial_reply_encrypted: Option<String>,
) -> TurnClose {
    let mut close = build_close(result, model_id, ended_at_ms);
    close.partial_reply = partial_reply_encrypted;
    close
}

/// Mở lượt qua writer bất đồng bộ. Trả handle để lần đóng chờ, giữ đúng thứ tự.
pub fn spawn_open(db: &Database, turn_id: String) -> tokio::task::JoinHandle<()> {
    spawn_open_with_path(db, turn_id, VOICE_ENTRY_PATH)
}

/// Như [`spawn_open`] nhưng ghi đường vào do người gọi chọn.
pub fn spawn_open_with_path(
    db: &Database,
    turn_id: String,
    entry_path: &'static str,
) -> tokio::task::JoinHandle<()> {
    let db = db.clone();
    let started = now_ms();
    tokio::spawn(async move {
        if let Err(e) = db
            .spawn_writer(move |conn| open_turn(conn, &turn_id, entry_path, started))
            .await
        {
            tracing::warn!("Failed to open turn ledger row: {e}");
        }
    })
}

/// Đóng lượt qua writer bất đồng bộ, sau khi lần mở đã xong.
/// Thử lại tối đa 5 lần khi gặp lỗi khoá tạm thời (`locked`/`busy`) từ reader đồng thời.
pub fn spawn_close(
    db: &Database,
    turn_id: String,
    opened: tokio::task::JoinHandle<()>,
    close: TurnClose,
) -> tokio::task::JoinHandle<()> {
    let db = db.clone();
    let close = std::sync::Arc::new(close);
    tokio::spawn(async move {
        let _ = opened.await;
        const MAX_ATTEMPTS: usize = 5;
        for attempt in 0..MAX_ATTEMPTS {
            let tid = turn_id.clone();
            let close_ref = std::sync::Arc::clone(&close);
            match db
                .spawn_writer(move |conn| close_turn(conn, &tid, &close_ref))
                .await
            {
                Ok(true) => return,
                Ok(false) => {
                    tracing::warn!("Turn ledger close found no open row");
                    return;
                }
                Err(e) => {
                    let lower = e.to_string().to_ascii_lowercase();
                    let transient = lower.contains("locked") || lower.contains("busy");
                    if transient && attempt + 1 < MAX_ATTEMPTS {
                        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                        continue;
                    }
                    tracing::warn!("Failed to close turn ledger row: {e}");
                    return;
                }
            }
        }
    })
}

/// Cập nhật lại dòng `turn_ledger` của một lượt đã đóng `completed` (hoặc đang mở)
/// thành `aborted` / `session_cancelled` kèm `partial_reply` đã mã hoá khi người dùng
/// ngắt lời trong lúc TTS vẫn đang phát sau khi LLM đã sinh xong (N23 post-LLM).
///
/// Chờ `close_handle` (nếu có) để đảm bảo `spawn_open`/`spawn_close` hoàn tất trước,
/// giữ nguyên `model_id` và thống kê token. Trả `Ok(true)` nếu có dòng được cập nhật.
pub async fn reconcile_completed_turn_interrupted(
    db: &Database,
    turn_id: &str,
    close_handle: Option<tokio::task::JoinHandle<()>>,
    partial_reply_encrypted: Option<String>,
) -> Result<bool, String> {
    if let Some(h) = close_handle {
        let _ = h.await;
    }
    const MAX_ATTEMPTS: usize = 5;
    let ended_at = now_ms();
    for attempt in 0..MAX_ATTEMPTS {
        let tid = turn_id.to_string();
        let partial = partial_reply_encrypted.clone();
        match db
            .spawn_writer(move |conn| {
                let n = conn.execute(
                    "UPDATE turn_ledger \
                     SET outcome = ?2, err_kind = ?3, partial_reply = ?4, \
                         ended_at = COALESCE(ended_at, ?5) \
                     WHERE turn_id = ?1 AND (outcome = 'completed' OR ended_at IS NULL)",
                    rusqlite::params![
                        tid,
                        TurnOutcome::Aborted.as_str(),
                        "session_cancelled",
                        partial,
                        ended_at,
                    ],
                )?;
                Ok(n > 0)
            })
            .await
        {
            Ok(updated) => return Ok(updated),
            Err(e) => {
                let lower = e.to_string().to_ascii_lowercase();
                let transient = lower.contains("locked") || lower.contains("busy");
                if transient && attempt + 1 < MAX_ATTEMPTS {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                    continue;
                }
                return Err(format!(
                    "Failed to reconcile interrupted turn ledger row: {e}"
                ));
            }
        }
    }
    Ok(false)
}

/// Dữ liệu đóng lượt cho đường chữ. `out` là kết quả sinh khi có.
///
/// `partial_reply` và `dropped_slices` để trống: đường chữ chưa mã hoá/cắt
/// phần trả lời dở và chưa nhận danh sách lát bị bỏ từ bộ dựng prompt.
pub fn chat_close(
    outcome: TurnOutcome,
    err_kind: Option<&str>,
    model_id: &str,
    out: Option<&crate::llm::engine::CompletionOutput>,
) -> TurnClose {
    TurnClose {
        ended_at_ms: now_ms(),
        outcome,
        model_id: (!model_id.is_empty()).then(|| model_id.to_string()),
        prompt_tokens: out.map(|o| o.prompt_tokens as i64),
        reused_prefix_tokens: out.map(|o| o.reused_prefix_tokens as i64),
        completion_tokens: out.map(|o| o.completion_tokens as i64),
        dropped_slices: None,
        partial_reply: None,
        err_kind: err_kind.map(str::to_string),
    }
}

/// Giữ một lượt đã mở cho tới khi đóng. `finish` đóng với kết quả thật; nếu
/// guard bị drop mà chưa `finish` (nhánh `return` sót, future bị huỷ / `JoinHandle::abort`)
/// thì đóng thành `aborted` (kèm `drop_err_kind` nếu có) để dòng không treo mở.
pub struct ChatTurnGuard {
    db: Database,
    turn_id: String,
    opened: Option<tokio::task::JoinHandle<()>>,
    drop_err_kind: Option<&'static str>,
}

impl ChatTurnGuard {
    /// Mở lượt cho `entry_path` (ghi bất đồng bộ). Khi bị drop đột ngột sẽ đóng
    /// `aborted` với `err_kind` trống (đường văn bản).
    pub fn open(db: &Database, entry_path: &'static str) -> Self {
        let turn_id = next_turn_id();
        let opened = Some(spawn_open_with_path(db, turn_id.clone(), entry_path));
        Self {
            db: db.clone(),
            turn_id,
            opened,
            drop_err_kind: None,
        }
    }

    /// Mở lượt cho đường thoại với `turn_id` do `router` cấp (C31c-2).
    /// Khi tác vụ LLM bị `JoinHandle::abort()` (vd. ngắt lời lúc `k = 0`) trước
    /// khi nhánh đóng tường minh kịp chạy, `Drop` sẽ đóng dòng sổ với
    /// `outcome = 'aborted'` và `err_kind = 'session_cancelled'`.
    pub fn open_voice(db: &Database, turn_id: String) -> Self {
        let opened = Some(spawn_open(db, turn_id.clone()));
        Self {
            db: db.clone(),
            turn_id,
            opened,
            drop_err_kind: Some("session_cancelled"),
        }
    }

    /// Đóng lượt với dữ liệu đã dựng.
    pub fn finish(self, close: TurnClose) {
        let _ = self.finish_returning_handle(close);
    }

    /// Đóng lượt với dữ liệu đã dựng và trả `JoinHandle` của tác vụ đóng sổ
    /// để nhánh đồng bộ hậu-ngắt-lời (N23) có thể đợi đúng thứ tự.
    pub fn finish_returning_handle(
        mut self,
        close: TurnClose,
    ) -> Option<tokio::task::JoinHandle<()>> {
        self.opened
            .take()
            .map(|opened| spawn_close(&self.db, self.turn_id.clone(), opened, close))
    }
}

impl Drop for ChatTurnGuard {
    fn drop(&mut self) {
        let Some(opened) = self.opened.take() else {
            return;
        };
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let (outcome, err_kind) = if std::thread::panicking() {
            (TurnOutcome::Error, Some("panic"))
        } else {
            (TurnOutcome::Aborted, self.drop_err_kind)
        };
        let close = chat_close(outcome, err_kind, "", None);
        spawn_close(&self.db, self.turn_id.clone(), opened, close);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok() -> Result<TurnTokens, String> {
        Ok(TurnTokens {
            prompt: 10,
            completion: 4,
        })
    }

    #[test]
    fn build_close_with_partial_giu_ban_ma_va_ket_qua_huy() {
        let crypto = crate::crypto::EncryptionEngine::new("n23-close-partial-test-key-32-by");
        let enc = crate::agent::graph::heard_reply::partial_reply_for_ledger(&crypto, "xin chào");
        let err: Result<TurnTokens, String> = Err("LLM stream aborted: session cancelled".into());
        let c = build_close_with_partial(&err, "m", 5, enc);
        let v = c.partial_reply.expect("có partial_reply");
        assert!(v.starts_with("v2:"), "phải là bản mã");
        assert_eq!(c.outcome, TurnOutcome::Aborted);
        assert!(build_close(&err, "m", 5).partial_reply.is_none());
    }

    #[test]
    fn success_is_completed() {
        assert_eq!(map_turn_result(&ok()), (TurnOutcome::Completed, None));
    }

    #[test]
    fn cancellations_are_aborted_with_reason_label() {
        // Đổi phiên, ngắt lời/huỷ do người dùng, huỷ trước khi sinh: ba nhãn khác nhau.
        for (e, kind) in [
            ("LLM stream aborted: session cancelled", "session_cancelled"),
            (
                "LLM stream aborted: session cancelled before vision capture",
                "session_cancelled",
            ),
            (
                "LLM generation cancelled: requested by user",
                "user_cancelled",
            ),
            (
                "Vision generation cancelled: requested by user",
                "user_cancelled",
            ),
            ("LLM cancelled before lock", "cancelled_before_generation"),
            ("LLM cancelled post-lock", "cancelled_before_generation"),
        ] {
            assert_eq!(
                map_turn_result(&Err(e.to_string())),
                (TurnOutcome::Aborted, Some(kind.to_string())),
                "{e}"
            );
            assert!(ABORT_ERR_KINDS.contains(&kind));
        }
    }

    #[test]
    fn abort_kinds_are_distinct_and_cover_the_closed_set() {
        let kinds: std::collections::BTreeSet<_> = [
            "LLM stream aborted: session cancelled",
            "LLM generation cancelled: requested by user",
            "LLM cancelled before lock",
        ]
        .iter()
        .filter_map(|e| map_turn_result(&Err(e.to_string())).1)
        .collect();
        assert_eq!(kinds.len(), ABORT_ERR_KINDS.len());
        // Lỗi thật không mang nhãn huỷ.
        let (outcome, kind) = map_turn_result(&Err("decode failed".into()));
        assert_eq!(outcome, TurnOutcome::Error);
        assert!(!ABORT_ERR_KINDS.contains(&kind.unwrap().as_str()));
    }

    #[tokio::test]
    async fn aborted_turn_keeps_err_kind_in_ledger() {
        let db = Database::new_in_memory().expect("db");
        for (e, kind) in [
            ("LLM stream aborted: session cancelled", "session_cancelled"),
            (
                "LLM generation cancelled: requested by user",
                "user_cancelled",
            ),
            ("LLM cancelled before lock", "cancelled_before_generation"),
        ] {
            let id = next_turn_id();
            let opened = spawn_open(&db, id.clone());
            let close = build_close(&Err(e.to_string()), "m", now_ms());
            spawn_close(&db, id.clone(), opened, close)
                .await
                .expect("close task");
            let row: (String, Option<String>) = db
                .spawn_writer(move |conn| {
                    conn.query_row(
                        "SELECT outcome, err_kind FROM turn_ledger WHERE turn_id = ?1",
                        [&id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                })
                .await
                .expect("query");
            assert_eq!(row, ("aborted".to_string(), Some(kind.to_string())), "{e}");
        }
    }

    #[test]
    fn other_failures_are_errors_with_kind() {
        let cases = [
            (
                "LLM stream aborted: TTS chunk receiver closed",
                "tts_receiver_closed",
            ),
            (
                "LLM stream aborted: TTS chunk queue remained full for 2000 ms",
                "tts_backpressure",
            ),
            ("No model loaded", "no_model"),
            ("panic: boom", "panic"),
            ("decode failed", "generation_failed"),
        ];
        for (e, kind) in cases {
            assert_eq!(
                map_turn_result(&Err(e.to_string())),
                (TurnOutcome::Error, Some(kind.to_string())),
                "{e}"
            );
        }
    }

    #[test]
    fn build_close_fills_tokens_and_model() {
        let c = build_close(&ok(), "m.gguf", 5);
        assert_eq!(c.outcome, TurnOutcome::Completed);
        assert_eq!(c.prompt_tokens, Some(10));
        assert_eq!(c.completion_tokens, Some(4));
        assert_eq!(c.model_id.as_deref(), Some("m.gguf"));
        assert!(c.reused_prefix_tokens.is_none() && c.dropped_slices.is_none());
        assert!(c.partial_reply.is_none());
        let c = build_close(&Err("x".into()), "", 5);
        assert_eq!(c.model_id, None);
        assert_eq!(c.prompt_tokens, None);
        assert_eq!(c.err_kind.as_deref(), Some("generation_failed"));
    }

    #[test]
    fn turn_ids_are_unique() {
        assert_ne!(next_turn_id(), next_turn_id());
    }

    #[tokio::test]
    async fn open_then_close_makes_one_row() {
        let db = Database::new_in_memory().expect("db");
        let id = next_turn_id();
        let opened = spawn_open(&db, id.clone());
        let close = build_close(&ok(), "m.gguf", now_ms());
        spawn_close(&db, id.clone(), opened, close)
            .await
            .expect("close task");
        let (n, outcome, entry): (i64, String, String) = db
            .spawn_writer(move |conn| {
                conn.query_row(
                    "SELECT COUNT(*), MAX(outcome), MAX(entry_path) \
                     FROM turn_ledger WHERE turn_id = ?1",
                    [&id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
            })
            .await
            .expect("query");
        assert_eq!(
            (n, outcome.as_str(), entry.as_str()),
            (1, "completed", "voice")
        );
    }

    #[tokio::test]
    async fn voice_guard_drop_closes_row_as_aborted_with_session_cancelled() {
        let db = Database::new_in_memory().expect("db");
        let id = next_turn_id();
        {
            let _guard = ChatTurnGuard::open_voice(&db, id.clone());
            // Drop without calling finish() — mirrors JoinHandle::abort() on k = 0 barge-in.
        }
        let mut row: Option<(Option<i64>, Option<String>, Option<String>, String)> = None;
        for _ in 0..60 {
            let id_q = id.clone();
            row = db
                .spawn_writer(move |conn| {
                    conn.query_row(
                        "SELECT ended_at, outcome, err_kind, entry_path \
                         FROM turn_ledger WHERE turn_id = ?1",
                        [&id_q],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                })
                .await
                .ok();
            if row.as_ref().is_some_and(|r| r.0.is_some()) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        let (ended_at, outcome, err_kind, entry_path) =
            row.expect("turn_ledger row must exist and close on drop");
        assert!(ended_at.is_some(), "ended_at must be populated on drop");
        assert_eq!(outcome.as_deref(), Some("aborted"));
        assert_eq!(err_kind.as_deref(), Some("session_cancelled"));
        assert_eq!(entry_path, VOICE_ENTRY_PATH);
    }

    #[tokio::test]
    async fn voice_guard_drop_during_panic_closes_as_error_panic() {
        let db = Database::new_in_memory().expect("db");
        let id = next_turn_id();
        let db_panic = db.clone();
        let id_panic = id.clone();
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _guard = ChatTurnGuard::open_voice(&db_panic, id_panic);
            panic!("simulated voice turn panic");
        }));
        assert!(res.is_err(), "panic must unwind and drop ChatTurnGuard");

        let mut row: Option<(Option<i64>, Option<String>, Option<String>)> = None;
        for _ in 0..60 {
            let id_q = id.clone();
            row = db
                .spawn_writer(move |conn| {
                    conn.query_row(
                        "SELECT ended_at, outcome, err_kind \
                         FROM turn_ledger WHERE turn_id = ?1",
                        [&id_q],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                })
                .await
                .ok();
            if row.as_ref().is_some_and(|r| r.0.is_some()) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        let (ended_at, outcome, err_kind) =
            row.expect("turn_ledger row must close as error/panic on unwind");
        assert!(ended_at.is_some());
        assert_eq!(outcome.as_deref(), Some("error"));
        assert_eq!(err_kind.as_deref(), Some("panic"));
    }
}
