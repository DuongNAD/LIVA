//! N25: quyết định prefill trước từ bản STT tạm — không cần model.

use liva_native_core::llm::engine::{
    AHEAD_MARK_MAX_AGE, AheadMark, ahead_reuse_gain, merge_ahead_mark,
};
use liva_native_core::webrtc::prefill_ahead::{
    AheadDecision, AheadScheduler, SkipReason, compare_partial_final, decide, enabled_from,
    voice_turn_messages,
};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[test]
fn mac_dinh_tat_va_chi_bat_khi_dat_bien() {
    assert!(!enabled_from(None));
    assert!(enabled_from(Some("on")));
}

#[test]
fn chi_bat_dau_khi_dang_nghe_va_ban_tam_doi() {
    let p1 = "mở nhạc cho tôi";
    assert_eq!(decide(true, true, false, p1, None), AheadDecision::Start);
    assert_eq!(
        decide(true, true, false, p1, Some(p1)),
        AheadDecision::Skip(SkipReason::Unchanged)
    );
    assert_eq!(
        decide(true, false, false, p1, None),
        AheadDecision::Skip(SkipReason::NotListening)
    );
    assert_eq!(
        decide(false, true, false, p1, None),
        AheadDecision::Skip(SkipReason::Disabled)
    );
}

#[test]
fn nguoi_dung_noi_tiep_huy_lan_cu_roi_lam_lai() {
    let mut s = AheadScheduler::default();
    let first = s.begin("mở nhạc cho tôi");
    // STT tạm mới tới: quyết định Start, begin huỷ cờ cũ.
    assert_eq!(
        decide(
            true,
            true,
            false,
            "mở nhạc cho tôi nghe bài",
            s.last_started()
        ),
        AheadDecision::Start
    );
    let second = s.begin("mở nhạc cho tôi nghe bài");
    assert!(first.load(Ordering::SeqCst));
    assert!(!second.load(Ordering::SeqCst));
    // Bản cuối tới: huỷ nốt.
    s.cancel();
    assert!(second.load(Ordering::SeqCst));
}

#[test]
fn ban_tam_khac_ban_cuoi_chi_phan_chung_duoc_dung() {
    let m = compare_partial_final("bật đèn phòng khách", "bật đèn phòng ngủ");
    assert!(!m.partial_is_prefix);
    assert_eq!(m.shared_chars, "bật đèn phòng ".chars().count());
    // Tin dựng từ bản cuối, không lẫn bản tạm.
    let msgs = voice_turn_messages(None, "bật đèn phòng ngủ");
    assert_eq!(msgs.last().unwrap()["content"], "bật đèn phòng ngủ");
}

#[test]
fn so_token_dung_lai_nho_prefill_truoc() {
    let mark = AheadMark {
        baseline_reused: 100,
        end_len: 180,
        at: Instant::now(),
    };
    // Lượt thật khớp hết phần đã prefill trước.
    assert_eq!(ahead_reuse_gain(mark, 180), 80);
    // Bản cuối lệch sớm: chỉ phần chung.
    assert_eq!(ahead_reuse_gain(mark, 150), 50);
    // Lệch ngay trong phần vốn đã có: không có lợi.
    assert_eq!(ahead_reuse_gain(mark, 90), 0);
    // Không vượt quá chỗ prefill trước kết thúc (bị huỷ giữa chừng).
    assert_eq!(ahead_reuse_gain(mark, 500), 80);
}

#[test]
fn prefill_truoc_nhieu_lan_giu_moc_dau() {
    let t0 = Instant::now();
    let first = merge_ahead_mark(None, 100, 180, t0);
    // Lần 2: phần chung với KV lần 1 để lại là 180 — không được ghi đè mốc đầu.
    let second = merge_ahead_mark(Some(first), 170, 220, t0 + Duration::from_secs(1));
    assert_eq!(second.baseline_reused, 100);
    assert_eq!(second.end_len, 220);
    assert_eq!(ahead_reuse_gain(second, 220), 120);
}

#[test]
fn dau_vet_qua_cu_bat_dau_lai() {
    let t0 = Instant::now();
    let old = merge_ahead_mark(None, 100, 180, t0);
    let later = t0 + AHEAD_MARK_MAX_AGE + Duration::from_secs(1);
    let fresh = merge_ahead_mark(Some(old), 30, 90, later);
    assert_eq!(fresh.baseline_reused, 30);
}
