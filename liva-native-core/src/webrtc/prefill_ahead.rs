//! N25 (R1-3): prefill trước từ bản STT tạm — CHỈ prefill, không sinh token.
//!
//! Ý lấy từ LiveKit/Pipecat (dựng sẵn ngữ cảnh khi chưa chốt lượt), bỏ phần
//! sinh trước: sinh trước mà bản cuối khác thì phải bỏ cả câu trả lời và tốn
//! CPU gấp bội. Prefill trước thì sai cũng chỉ mất phần đuôi: lượt thật dùng
//! lại tiền tố chung qua cơ chế dùng lại KV sẵn có (`common_len`).
//!
//! Module này chỉ chứa phần quyết định thuần (không cần model):
//! khi nào bắt đầu, khi nào bỏ qua, huỷ, và ghép bản tạm với bản cuối.
//!
//! Mặc định TẮT (`LIVA_SPECULATIVE_PREFILL` chưa đặt): prefill trước tranh CPU
//! với STT cuối trên máy không GPU, mà chưa có số đo trên máy thật cho thấy
//! p50 `stt_done` → `first_token` không tăng. Bật sau khi đo.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;

/// Biến môi trường bật prefill trước (`1`/`true`/`on`/`yes`). Mặc định tắt.
pub const ENV_PREFILL_AHEAD: &str = "LIVA_SPECULATIVE_PREFILL";

/// Bản tạm ngắn hơn ngần này ký tự (sau trim) thì không đáng prefill.
pub const MIN_PARTIAL_CHARS: usize = 8;

pub fn enabled_from(env_value: Option<&str>) -> bool {
    env_value.is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "on" | "yes"
        )
    })
}

pub fn enabled() -> bool {
    enabled_from(std::env::var(ENV_PREFILL_AHEAD).ok().as_deref())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    Disabled,
    /// Pipeline không ở trạng thái đang nghe (`VadStart`).
    NotListening,
    TooShort,
    /// Bản tạm (sau chuẩn hoá khoảng trắng) y hệt bản đã prefill.
    Unchanged,
    /// Lượt cũ còn đang ghi checkpoint: lịch sử chưa đủ, prompt sẽ lệch.
    PreviousTurnDraining,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AheadDecision {
    Start,
    Skip(SkipReason),
}

fn normalize(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Có nên bắt đầu (hoặc làm lại) prefill trước với bản tạm này không.
pub fn decide(
    enabled: bool,
    listening: bool,
    previous_turn_draining: bool,
    partial: &str,
    last_started: Option<&str>,
) -> AheadDecision {
    if !enabled {
        return AheadDecision::Skip(SkipReason::Disabled);
    }
    if !listening {
        return AheadDecision::Skip(SkipReason::NotListening);
    }
    if previous_turn_draining {
        return AheadDecision::Skip(SkipReason::PreviousTurnDraining);
    }
    let p = normalize(partial);
    if p.chars().count() < MIN_PARTIAL_CHARS {
        return AheadDecision::Skip(SkipReason::TooShort);
    }
    if last_started.is_some_and(|l| normalize(l) == p) {
        return AheadDecision::Skip(SkipReason::Unchanged);
    }
    AheadDecision::Start
}

/// Kết quả so bản tạm với bản cuối (chỉ để log; đúng đắn của câu trả lời do
/// prompt dựng từ bản cuối + so token trong engine quyết định).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartialMatch {
    pub shared_chars: usize,
    /// Bản tạm là tiền tố của bản cuối: toàn bộ phần user đã prefill còn dùng được.
    pub partial_is_prefix: bool,
}

pub fn compare_partial_final(partial: &str, final_text: &str) -> PartialMatch {
    let p = normalize(partial);
    let f = normalize(final_text);
    let shared_chars = p.chars().zip(f.chars()).take_while(|(a, b)| a == b).count();
    PartialMatch {
        shared_chars,
        partial_is_prefix: shared_chars == p.chars().count(),
    }
}

/// Tin của lượt thoại: checkpoint (nếu có) + câu người dùng, cắt cửa sổ. Dùng
/// chung cho lượt thật và prefill trước để ra cùng tiền tố.
pub fn voice_turn_messages(loaded: Option<Vec<Value>>, user_text: &str) -> Vec<Value> {
    let mut messages = match loaded {
        Some(m) => m,
        None => vec![serde_json::json!({
            "role": "system",
            "content": crate::llm::persona::PERSONA_LIVA
        })],
    };
    messages.push(serde_json::json!({"role": "user", "content": user_text}));
    crate::agent::state::trim_messages(&mut messages);
    messages
}

/// Giữ cờ huỷ của prefill trước đang chạy và bản tạm đã bắt đầu.
#[derive(Default)]
pub struct AheadScheduler {
    cancel: Option<Arc<AtomicBool>>,
    last_started: Option<String>,
}

impl AheadScheduler {
    pub fn last_started(&self) -> Option<&str> {
        self.last_started.as_deref()
    }

    /// Bắt đầu lần mới: huỷ lần cũ (nó dừng trong một khúc `n_ubatch`), trả cờ mới.
    pub fn begin(&mut self, partial: &str) -> Arc<AtomicBool> {
        self.cancel();
        let flag = Arc::new(AtomicBool::new(false));
        self.cancel = Some(Arc::clone(&flag));
        self.last_started = Some(partial.to_string());
        flag
    }

    /// Huỷ lần đang chạy (nếu có) và quên bản tạm: lượt thật sắp lấy khoá engine
    /// hoặc người dùng bắt đầu lượt mới.
    pub fn cancel(&mut self) {
        if let Some(flag) = self.cancel.take() {
            flag.store(true, Ordering::SeqCst);
        }
        self.last_started = None;
    }
}

impl Drop for AheadScheduler {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_mac_dinh_tat() {
        assert!(!enabled_from(None));
        assert!(!enabled_from(Some("")));
        assert!(!enabled_from(Some("0")));
        assert!(enabled_from(Some("1")));
        assert!(enabled_from(Some(" TRUE ")));
    }

    #[test]
    fn decide_cac_nhanh() {
        let d = |e, l, dr, p: &str, last| decide(e, l, dr, p, last);
        assert_eq!(
            d(false, true, false, "xin chào bạn nhé", None),
            AheadDecision::Skip(SkipReason::Disabled)
        );
        assert_eq!(
            d(true, false, false, "xin chào bạn nhé", None),
            AheadDecision::Skip(SkipReason::NotListening)
        );
        assert_eq!(
            d(true, true, true, "xin chào bạn nhé", None),
            AheadDecision::Skip(SkipReason::PreviousTurnDraining)
        );
        assert_eq!(
            d(true, true, false, "  ngắn  ", None),
            AheadDecision::Skip(SkipReason::TooShort)
        );
        assert_eq!(
            d(
                true,
                true,
                false,
                "xin chào  bạn nhé",
                Some("xin chào bạn nhé")
            ),
            AheadDecision::Skip(SkipReason::Unchanged)
        );
        assert_eq!(
            d(
                true,
                true,
                false,
                "xin chào bạn nhé hôm nay",
                Some("xin chào bạn nhé")
            ),
            AheadDecision::Start
        );
    }

    #[test]
    fn ghep_ban_tam_va_ban_cuoi() {
        let m = compare_partial_final("mở nhạc cho", "mở nhạc cho tôi nghe");
        assert!(m.partial_is_prefix);
        let m = compare_partial_final("mở nhạc chơ", "mở nhạc cho tôi nghe");
        assert!(!m.partial_is_prefix);
        assert_eq!(m.shared_chars, "mở nhạc ch".chars().count());
    }

    #[test]
    fn scheduler_huy_lan_cu_khi_bat_dau_lan_moi() {
        let mut s = AheadScheduler::default();
        let a = s.begin("câu thứ nhất");
        assert!(!a.load(Ordering::SeqCst));
        let b = s.begin("câu thứ nhất và tiếp");
        assert!(a.load(Ordering::SeqCst), "lần cũ phải bị huỷ");
        assert!(!b.load(Ordering::SeqCst));
        assert_eq!(s.last_started(), Some("câu thứ nhất và tiếp"));
        s.cancel();
        assert!(b.load(Ordering::SeqCst));
        assert_eq!(s.last_started(), None);
    }

    #[test]
    fn drop_scheduler_huy_tac_vu_dang_chay() {
        let mut s = AheadScheduler::default();
        let active = s.begin("câu tạm khi phiên sắp ngắt");
        assert!(!active.load(Ordering::SeqCst));
        drop(s);
        assert!(
            active.load(Ordering::SeqCst),
            "drop AheadScheduler phải bật cờ huỷ để không rò tác vụ spawn_blocking"
        );
    }

    #[test]
    fn tin_luot_thoai_giong_nhau_cho_tam_va_cuoi() {
        let hist = vec![
            serde_json::json!({"role":"system","content":"s"}),
            serde_json::json!({"role":"user","content":"a"}),
            serde_json::json!({"role":"assistant","content":"b"}),
        ];
        let tam = voice_turn_messages(Some(hist.clone()), "mở nhạc cho");
        let cuoi = voice_turn_messages(Some(hist), "mở nhạc cho tôi nghe");
        assert_eq!(tam[..3], cuoi[..3], "lịch sử trước câu mới phải y hệt");
        assert_eq!(cuoi.last().unwrap()["content"], "mở nhạc cho tôi nghe");
        let moi = voice_turn_messages(None, "xin chào");
        assert_eq!(moi[0]["role"], "system");
        assert_eq!(moi.len(), 2);
    }
}
