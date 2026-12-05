//! N23 (R1-1): lịch sử hội thoại chỉ chứa phần người dùng đã nghe khi lượt bị
//! ngắt lời.
//!
//! Đơn vị là **mệnh đề** (đơn vị của `TtsChunker`): mỗi mệnh đề đã tổng hợp
//! kèm `seq_id` của gói âm thanh CUỐI CÙNG của nó. Mệnh đề được tính là "đã
//! nghe" khi mốc đã phát >= `seq_id` cuối đó. Mốc đã phát là cận trên (gói đã
//! vào hàng đợi loa) cho tới khi client gửi `OP_ACK_PLAYING` và lõi đọc nó.
//!
//! Cờ "bị ngắt lời" lưu NGOÀI nội dung tin (`context["interrupted_turn"]`),
//! nội dung tin không chứa chữ đánh dấu nào.
//!
//! Không dùng `seq_id` quấn vòng (`u32::wrapping_add` ở đường thoại): một lượt
//! không tới 2^32 gói, và so sánh `<=` chỉ đúng trong một lượt.

use super::super::state::AgentState;
use crate::crypto::EncryptionEngine;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// Khoá trong `AgentState.context` đánh dấu lượt bị ngắt lời.
pub const INTERRUPTED_TURN_KEY: &str = "interrupted_turn";

/// Số ký tự tối đa của phần trả lời dở ghi vào `turn_ledger.partial_reply`
/// (trước khi mã hoá). Chọn tay, chưa đo. Chỉ áp cho bản ghi `partial_reply`;
/// tin `assistant` trong checkpoint/lịch sử KHÔNG bị cắt bởi hằng này (nó đã
/// bị giới hạn bởi số mệnh đề đã nghe và bởi `trim_history`).
pub const MAX_PARTIAL_REPLY_CHARS: usize = 2000;

/// Một mệnh đề đã đưa cho TTS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpokenClause {
    pub text: String,
    /// `seq_id` của gói âm thanh cuối của mệnh đề; `None` nếu chưa tổng hợp
    /// xong (chưa có gói nào để người dùng nghe trọn mệnh đề).
    pub last_seq_id: Option<u32>,
}

impl SpokenClause {
    pub fn new(text: impl Into<String>, last_seq_id: Option<u32>) -> Self {
        Self {
            text: text.into(),
            last_seq_id,
        }
    }
}

/// Kết quả của [`heard_assistant_message`].
#[derive(Debug, Clone, PartialEq)]
pub struct HeardReply {
    /// Tin `assistant` rút gọn, để ghi vào lịch sử. Không chứa chữ đánh dấu.
    pub message: Value,
    /// Số mệnh đề (k) đã nghe.
    pub clauses: usize,
}

/// Phần chữ đã nghe: các mệnh đề (theo thứ tự) có `last_seq_id <= played_upto`.
/// Dừng ở mệnh đề đầu tiên chưa nghe hết (không nhảy cóc). Mệnh đề toàn khoảng
/// trắng không tính vào k.
fn heard_parts(clauses: &[SpokenClause], played_upto: Option<u32>) -> Vec<&str> {
    let Some(played) = played_upto else {
        return Vec::new();
    };
    clauses
        .iter()
        .filter(|c| !c.text.trim().is_empty())
        .take_while(|c| c.last_seq_id.is_some_and(|s| s <= played))
        .map(|c| c.text.trim())
        .filter(|t| !t.is_empty())
        .collect()
}

/// Hàm thuần: danh sách mệnh đề kèm `seq_id` cuối và mốc đã phát → tin
/// `assistant` chứa đúng phần đã nghe. `None` khi k = 0 (không thêm tin).
pub fn heard_assistant_message(
    clauses: &[SpokenClause],
    played_upto: Option<u32>,
) -> Option<HeardReply> {
    let parts = heard_parts(clauses, played_upto);
    if parts.is_empty() {
        return None;
    }
    Some(HeardReply {
        message: json!({ "role": "assistant", "content": parts.join(" ") }),
        clauses: parts.len(),
    })
}

/// Cắt phần trả lời dở về [`MAX_PARTIAL_REPLY_CHARS`] ký tự rồi mã hoá bằng
/// cùng bộ mã hoá của DB, như `turn_ledger` dặn cho `partial_reply`. Lỗi mã
/// hoá thì trả `None`: thà không lưu còn hơn lưu plaintext.
pub fn partial_reply_for_ledger(crypto: &EncryptionEngine, text: &str) -> Option<String> {
    if text.trim().is_empty() {
        return None;
    }
    let cut: String = text.chars().take(MAX_PARTIAL_REPLY_CHARS).collect();
    crypto.encrypt(&cut).ok()
}

#[derive(Debug, Default)]
struct TrackerInner {
    clauses: Vec<SpokenClause>,
    played_upto: Option<u32>,
    /// Lý do huỷ lượt thoại (N13j): `Some(true)` = ngắt lời bằng giọng (`barge_in`),
    /// `Some(false)` = huỷ không phải ngắt lời (`session_cancelled`), `None` = chưa đánh dấu.
    /// Chỉ ghi lần đầu khi actor huỷ lượt cũ.
    barge_in_cancel: Option<bool>,
    /// Luồng TTS đã tổng hợp và phát hết toàn bộ mệnh đề của lượt.
    tts_finished: bool,
    /// Nút `chat_completion` (hoặc `vision`) đã trả `Ok` và lưu bản trả lời
    /// đầy đủ vào checkpoint; dùng để đồng bộ lại nếu người dùng ngắt lời trong
    /// lúc TTS vẫn đang phát sau khi LLM đã sinh xong (N23 post-LLM).
    full_reply_saved: bool,
    completed_turn_id: Option<String>,
    completed_turn_close: Option<tokio::task::JoinHandle<()>>,
}

/// Bộ ghi dùng chung giữa nơi phát (đường thoại) và đồ thị: nơi phát ghi
/// mệnh đề đã tổng hợp và mốc đã phát; đồ thị đọc khi lượt bị huỷ. Bản mặc
/// định rỗng ⇒ k = 0 ⇒ hành vi như trước N23.
#[derive(Debug, Clone, Default)]
pub struct SpokenTracker {
    inner: Arc<Mutex<TrackerInner>>,
}

impl SpokenTracker {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, TrackerInner> {
        // Mutex bị nhiễm độc chỉ vì một luồng khác panic; dữ liệu vẫn dùng được.
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn record_clause(&self, text: impl Into<String>, last_seq_id: Option<u32>) {
        self.lock()
            .clauses
            .push(SpokenClause::new(text, last_seq_id));
    }

    /// Nâng mốc đã phát (chỉ tăng, không lùi).
    pub fn mark_played(&self, seq_id: u32) {
        let mut g = self.lock();
        g.played_upto = Some(g.played_upto.map_or(seq_id, |p| p.max(seq_id)));
    }

    pub fn snapshot(&self) -> (Vec<SpokenClause>, Option<u32>) {
        let g = self.lock();
        (g.clauses.clone(), g.played_upto)
    }

    /// Tin `assistant` của phần đã nghe, nếu k >= 1.
    pub fn heard_reply(&self) -> Option<HeardReply> {
        let (clauses, played) = self.snapshot();
        heard_assistant_message(&clauses, played)
    }

    /// Đánh dấu lý do huỷ lượt (chỉ ghi lần đầu; các lần sau giữ nguyên).
    pub fn mark_cancel_reason(&self, is_barge_in: bool) {
        self.lock().barge_in_cancel.get_or_insert(is_barge_in);
    }

    /// Lượt này bị huỷ do ngắt lời bằng giọng (`true`) hay lý do khác (`false`).
    pub fn is_barge_in_cancel(&self) -> bool {
        self.lock().barge_in_cancel.unwrap_or(false)
    }
    /// Đánh dấu luồng TTS đã tổng hợp xong toàn bộ mệnh đề của lượt.
    pub fn mark_tts_finished(&self) {
        self.lock().tts_finished = true;
    }

    /// Ghi nhận đồ thị đã hoàn tất nút sinh và lưu bản trả lời đầy đủ vào checkpoint.
    pub fn record_turn_completed(
        &self,
        turn_id: Option<String>,
        close_handle: Option<tokio::task::JoinHandle<()>>,
    ) {
        let mut g = self.lock();
        g.full_reply_saved = true;
        g.completed_turn_id = turn_id;
        g.completed_turn_close = close_handle;
    }

    /// Trả `true` nếu lượt này đã hoàn tất nút sinh (và lưu bản trả lời đầy đủ vào checkpoint).
    pub fn was_full_reply_saved(&self) -> bool {
        self.lock().full_reply_saved
    }

    /// Trả `true` chỉ khi TTS đã phát xong toàn bộ mệnh đề VÀ mọi mệnh đề không
    /// rỗng đều đã có `last_seq_id <= played_upto`.
    pub fn all_clauses_heard(&self) -> bool {
        let g = self.lock();
        if !g.tts_finished {
            return false;
        }
        let non_empty_count = g
            .clauses
            .iter()
            .filter(|c| !c.text.trim().is_empty())
            .count();
        if non_empty_count == 0 {
            return false;
        }
        heard_parts(&g.clauses, g.played_upto).len() == non_empty_count
    }

    /// Lấy một lần `turn_id` và `JoinHandle` đóng sổ của lượt đã hoàn tất nút sinh.
    pub(crate) fn take_completed_turn_meta(
        &self,
    ) -> (Option<String>, Option<tokio::task::JoinHandle<()>>) {
        let mut g = self.lock();
        (g.completed_turn_id.take(), g.completed_turn_close.take())
    }
}

/// Hàm thuần (N23 post-LLM): đồng bộ lại `AgentState` đã lưu checkpoint khi LLM
/// sinh xong sớm nhưng người dùng ngắt lời lúc TTS vẫn đang phát.
///
/// - Nếu người dùng đã nghe đủ mọi mệnh đề (`all_clauses_heard`) hoặc nút sinh
///   chưa từng lưu bản đầy đủ (`!was_full_reply_saved`): giữ nguyên, trả `false`.
/// - Nếu đã nghe `k >= 1` mệnh đề: thay tin `assistant` cuối bằng đúng `k` mệnh
///   đề đã nghe và gắn `context["interrupted_turn"] = {"clauses": k}` (không thêm
///   chữ đánh dấu vào `content`).
/// - Nếu `k == 0`: gỡ tin `assistant` chưa nghe khỏi cuối `messages` và xoá cờ
///   `interrupted_turn`.
pub fn reconcile_interrupted_state(state: &mut AgentState, tracker: &SpokenTracker) -> bool {
    if !tracker.was_full_reply_saved() || tracker.all_clauses_heard() {
        return false;
    }

    let last_is_assistant = state
        .messages
        .last()
        .and_then(|m| m.get("role"))
        .and_then(|r| r.as_str())
        == Some("assistant");

    match (last_is_assistant, tracker.heard_reply()) {
        (true, Some(heard)) => {
            if let Some(last) = state.messages.last_mut() {
                *last = heard.message;
            }
            state.context.insert(
                INTERRUPTED_TURN_KEY.to_string(),
                json!({ "clauses": heard.clauses }),
            );
            state.trim_history();
            state.current_node = "__END__".to_string();
            true
        }
        (true, None) => {
            state.messages.pop();
            state.context.remove(INTERRUPTED_TURN_KEY);
            state.current_node = "__END__".to_string();
            true
        }
        (false, Some(heard)) => {
            state.messages.push(heard.message);
            state.context.insert(
                INTERRUPTED_TURN_KEY.to_string(),
                json!({ "clauses": heard.clauses }),
            );
            state.trim_history();
            state.current_node = "__END__".to_string();
            true
        }
        (false, None) => false,
    }
}

/// Tải checkpoint của `thread_id`, áp [`reconcile_interrupted_state`] và lưu lại
/// nếu có thay đổi.
pub async fn reconcile_interrupted_checkpoint(
    cp: &super::super::memory::SqliteCheckpointer,
    thread_id: &str,
    tracker: &SpokenTracker,
) -> Result<bool, String> {
    if !tracker.was_full_reply_saved() || tracker.all_clauses_heard() {
        return Ok(false);
    }
    let Some(mut saved) = cp.load_checkpoint(thread_id).await? else {
        return Ok(false);
    };
    if !reconcile_interrupted_state(&mut saved, tracker) {
        return Ok(false);
    }
    cp.save_checkpoint(thread_id, &saved).await?;
    Ok(true)
}

/// Đồng bộ cả checkpoint hội thoại lẫn dòng `turn_ledger` (với `partial_reply`
/// cắt độ dài và mã hoá) khi lượt bị ngắt lời trong lúc TTS phát sau khi LLM đã
/// sinh xong.
pub async fn reconcile_interrupted_turn(
    state_shared: &crate::AppState,
    thread_id: &str,
    tracker: &SpokenTracker,
) -> Result<bool, String> {
    if !tracker.was_full_reply_saved() || tracker.all_clauses_heard() {
        return Ok(false);
    }
    let cp = super::super::memory::SqliteCheckpointer::new(
        Arc::new(state_shared.db.clone()),
        state_shared.crypto.clone(),
    );
    let cp_updated = reconcile_interrupted_checkpoint(&cp, thread_id, tracker).await?;

    let (turn_id, close_handle) = tracker.take_completed_turn_meta();
    let ledger_updated = if let Some(tid) = turn_id {
        let partial_encrypted = tracker
            .heard_reply()
            .and_then(|h| {
                h.message
                    .get("content")
                    .and_then(|c| c.as_str())
                    .map(str::to_string)
            })
            .and_then(|text| partial_reply_for_ledger(&state_shared.crypto, &text));
        super::turn_record::reconcile_completed_turn_interrupted(
            &state_shared.db,
            &tid,
            close_handle,
            partial_encrypted,
            // Cùng luật với `ChatTurnGuard` khi bị huỷ (N13j): ngắt lời bằng giọng
            // ghi `barge_in`, lý do khác ghi `session_cancelled`.
            if tracker.is_barge_in_cancel() {
                "barge_in"
            } else {
                "session_cancelled"
            },
        )
        .await?
    } else {
        false
    };

    Ok(cp_updated || ledger_updated)
}

/// Móc phục hồi cho `StateGraph::set_error_recovery`: nút trả `Err` (lượt bị
/// huỷ) mà người dùng đã nghe k >= 1 mệnh đề thì state lưu checkpoint có thêm
/// tin `assistant` gồm đúng k mệnh đề; k = 0 thì không đổi gì (`None`).
pub fn interrupted_turn_recovery(
    tracker: SpokenTracker,
) -> impl Fn(AgentState, &str) -> Option<AgentState> + Send + Sync + 'static {
    move |mut state: AgentState, _err: &str| {
        let heard = tracker.heard_reply()?;
        state.messages.push(heard.message);
        state.context.insert(
            INTERRUPTED_TURN_KEY.to_string(),
            json!({ "clauses": heard.clauses }),
        );
        state.trim_history();
        state.current_node = "__END__".to_string();
        Some(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dung_o_menh_de_dau_tien_chua_nghe() {
        let c = vec![
            SpokenClause::new("a", Some(1)),
            SpokenClause::new("b", Some(9)),
            SpokenClause::new("c", Some(3)),
        ];
        let r = heard_assistant_message(&c, Some(5)).unwrap();
        assert_eq!(r.clauses, 1, "không nhảy cóc qua mệnh đề b");
        assert_eq!(r.message["content"], "a");
    }

    #[test]
    fn menh_de_trong_chua_xong_khong_chan_cac_menh_de_sau() {
        let c = vec![
            SpokenClause::new("a", Some(1)),
            SpokenClause::new("  ", None),
            SpokenClause::new("b", Some(2)),
        ];
        let r = heard_assistant_message(&c, Some(5)).unwrap();
        assert_eq!(r.clauses, 2);
        assert_eq!(r.message["content"], "a b");
    }

    #[test]
    fn mark_played_chi_tang() {
        let t = SpokenTracker::new();
        t.mark_played(7);
        t.mark_played(3);
        assert_eq!(t.snapshot().1, Some(7));
    }

    #[test]
    fn partial_reply_cat_do_dai_va_ma_hoa() {
        let crypto = EncryptionEngine::new("n23-partial-reply-test-key-32-by");
        let dai = "ê".repeat(MAX_PARTIAL_REPLY_CHARS + 50);
        let enc = partial_reply_for_ledger(&crypto, &dai).expect("mã hoá được");
        assert!(enc.starts_with("v2:"), "phải là bản mã, không plaintext");
        let plain = crypto.try_decrypt(&enc).expect("giải mã được");
        assert_eq!(plain.chars().count(), MAX_PARTIAL_REPLY_CHARS);
        assert!(partial_reply_for_ledger(&crypto, "  ").is_none());
    }

    #[test]
    fn cancel_reason_defaults_to_false_and_first_mark_wins() {
        let default_tracker = SpokenTracker::new();
        assert!(!default_tracker.is_barge_in_cancel());

        let barge_in_tracker = SpokenTracker::new();
        barge_in_tracker.mark_cancel_reason(true);
        barge_in_tracker.mark_cancel_reason(false);
        assert!(barge_in_tracker.is_barge_in_cancel());

        let session_tracker = SpokenTracker::new();
        session_tracker.mark_cancel_reason(false);
        session_tracker.mark_cancel_reason(true);
        assert!(!session_tracker.is_barge_in_cancel());
    }

    #[test]
    fn reconcile_state_cat_ve_dung_k_menh_de_va_go_khi_k_bang_0() {
        let mut st = AgentState {
            messages: vec![
                json!({"role": "user", "content": "kể chuyện cổ tích"}),
                json!({"role": "assistant", "content": "Câu một. Câu hai. Câu ba."}),
            ],
            current_node: "__END__".to_string(),
            context: Default::default(),
        };

        // Chưa lưu bản đầy đủ -> no-op
        let unsaved = SpokenTracker::new();
        unsaved.record_clause("Câu một.", Some(1));
        assert!(!reconcile_interrupted_state(&mut st, &unsaved));
        assert_eq!(st.messages[1]["content"], "Câu một. Câu hai. Câu ba.");

        // Đã lưu bản đầy đủ, TTS đã tổng hợp 3 mệnh đề, người dùng mới nghe 1 mệnh đề (k=1)
        let t_k1 = SpokenTracker::new();
        t_k1.record_clause("Câu một.", Some(1));
        t_k1.record_clause("Câu hai.", Some(4));
        t_k1.record_clause("Câu ba.", Some(8));
        t_k1.mark_tts_finished();
        t_k1.mark_played(1);
        t_k1.record_turn_completed(None, None);
        assert!(!t_k1.all_clauses_heard());
        assert!(reconcile_interrupted_state(&mut st, &t_k1));
        assert_eq!(st.messages.len(), 2);
        assert_eq!(st.messages[1]["content"], "Câu một.");
        assert_eq!(st.context[INTERRUPTED_TURN_KEY]["clauses"], 1);
        assert!(st.messages[1].get("interrupted").is_none());

        // k = 0 -> gỡ tin assistant chưa nghe và bỏ cờ interrupted_turn
        let mut st_k0 = AgentState {
            messages: vec![
                json!({"role": "user", "content": "kể chuyện"}),
                json!({"role": "assistant", "content": "Câu một. Câu hai."}),
            ],
            current_node: "__END__".to_string(),
            context: Default::default(),
        };
        let t_k0 = SpokenTracker::new();
        t_k0.record_clause("Câu một.", Some(1));
        t_k0.record_turn_completed(None, None);
        assert!(reconcile_interrupted_state(&mut st_k0, &t_k0));
        assert_eq!(st_k0.messages.len(), 1);
        assert_eq!(st_k0.messages[0]["role"], "user");
        assert!(!st_k0.context.contains_key(INTERRUPTED_TURN_KEY));
    }

    #[test]
    fn reconcile_state_giu_nguyen_khi_da_nghe_du_va_cat_khi_tts_chua_xong() {
        // TTS chưa kết thúc mệnh đề cuối -> dù đã ack 2 mệnh đề đầu vẫn phải cắt (chưa nghe hết)
        let t_partial_tts = SpokenTracker::new();
        t_partial_tts.record_clause("Câu một.", Some(1));
        t_partial_tts.record_clause("Câu hai.", Some(4));
        t_partial_tts.mark_played(4);
        t_partial_tts.record_turn_completed(None, None);
        assert!(!t_partial_tts.all_clauses_heard());

        let mut st = AgentState {
            messages: vec![
                json!({"role": "user", "content": "kể tiếp"}),
                json!({"role": "assistant", "content": "Câu một. Câu hai. Câu ba."}),
            ],
            current_node: "__END__".to_string(),
            context: Default::default(),
        };
        assert!(reconcile_interrupted_state(&mut st, &t_partial_tts));
        assert_eq!(st.messages[1]["content"], "Câu một. Câu hai.");
        assert_eq!(st.context[INTERRUPTED_TURN_KEY]["clauses"], 2);

        // TTS đã kết thúc đủ 3 mệnh đề và client đã ack tới seq cuối -> giữ nguyên toàn bộ
        let t_all = SpokenTracker::new();
        t_all.record_clause("Câu một.", Some(1));
        t_all.record_clause("Câu hai.", Some(4));
        t_all.record_clause("Câu ba.", Some(8));
        t_all.mark_tts_finished();
        t_all.mark_played(8);
        t_all.record_turn_completed(None, None);
        assert!(t_all.all_clauses_heard());

        let mut st_full = AgentState {
            messages: vec![
                json!({"role": "user", "content": "kể tiếp"}),
                json!({"role": "assistant", "content": "Câu một. Câu hai. Câu ba."}),
            ],
            current_node: "__END__".to_string(),
            context: Default::default(),
        };
        assert!(!reconcile_interrupted_state(&mut st_full, &t_all));
        assert_eq!(st_full.messages[1]["content"], "Câu một. Câu hai. Câu ba.");
        assert!(!st_full.context.contains_key(INTERRUPTED_TURN_KEY));
    }
}
