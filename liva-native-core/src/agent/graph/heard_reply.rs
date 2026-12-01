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
}
