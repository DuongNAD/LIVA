//! Nối sổ sự kiện theo lượt (`turn_ledger`) vào đường thoại: sinh mã lượt,
//! ánh xạ kết quả của node `chat_completion` sang `TurnClose`, và hai hàm ghi
//! bất đồng bộ (mở/đóng lượt). Lỗi ghi chỉ cảnh báo, không làm hỏng lượt.
//!
//! `reused_prefix_tokens`, `dropped_slices` và `partial_reply` luôn để trống:
//! chưa có số đo hoặc chưa mã hoá phần trả lời dở.

use crate::db::DatabasePool as Database;
use crate::db::turn_ledger::{TurnClose, TurnOutcome, close_turn, open_turn};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// Đường vào ghi trong sổ cho node thoại.
pub const VOICE_ENTRY_PATH: &str = "voice";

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
/// Thành công → `Completed`; huỷ vì phiên đổi/ngắt lời → `Aborted`; còn lại →
/// `Error` kèm nhãn.
pub fn map_turn_result(result: &Result<TurnTokens, String>) -> (TurnOutcome, Option<String>) {
    match result {
        Ok(_) => (TurnOutcome::Completed, None),
        Err(e) => match classify_error(e) {
            "session_cancelled" | "user_cancelled" | "cancelled_before_generation" => {
                (TurnOutcome::Aborted, None)
            }
            kind => (TurnOutcome::Error, Some(kind.to_string())),
        },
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
        reused_prefix_tokens: None,
        completion_tokens,
        dropped_slices: None,
        partial_reply: None,
        err_kind,
    }
}

/// Mở lượt qua writer bất đồng bộ. Trả handle để lần đóng chờ, giữ đúng thứ tự.
pub fn spawn_open(db: &Database, turn_id: String) -> tokio::task::JoinHandle<()> {
    let db = db.clone();
    let started = now_ms();
    tokio::spawn(async move {
        if let Err(e) = db
            .spawn_writer(move |conn| open_turn(conn, &turn_id, VOICE_ENTRY_PATH, started))
            .await
        {
            tracing::warn!("Failed to open turn ledger row: {e}");
        }
    })
}

/// Đóng lượt qua writer bất đồng bộ, sau khi lần mở đã xong.
pub fn spawn_close(
    db: &Database,
    turn_id: String,
    opened: tokio::task::JoinHandle<()>,
    close: TurnClose,
) -> tokio::task::JoinHandle<()> {
    let db = db.clone();
    tokio::spawn(async move {
        let _ = opened.await;
        match db
            .spawn_writer(move |conn| close_turn(conn, &turn_id, &close))
            .await
        {
            Ok(true) => {}
            Ok(false) => tracing::warn!("Turn ledger close found no open row"),
            Err(e) => tracing::warn!("Failed to close turn ledger row: {e}"),
        }
    })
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
    fn success_is_completed() {
        assert_eq!(map_turn_result(&ok()), (TurnOutcome::Completed, None));
    }

    #[test]
    fn cancellations_are_aborted() {
        for e in [
            "LLM stream aborted: session cancelled",
            "LLM cancelled before lock",
            "LLM cancelled post-lock",
            "LLM generation cancelled: requested by user",
        ] {
            assert_eq!(
                map_turn_result(&Err(e.to_string())),
                (TurnOutcome::Aborted, None),
                "{e}"
            );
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
}
