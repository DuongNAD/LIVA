//! turn_taking.rs — hằng số ngân sách trễ của cổng hết lượt.
//!
//! Trước đây file này có `ActiveTurnGate` (đọc `LIVA_TURN_SPECULATIVE_MS`, đo giờ
//! suy luận). Không có lời gọi lúc chạy nào nên đã gỡ (R5-5). Đường chạy thật nằm
//! ở `VoiceCoordinator::ingest_mic_chunk` và `VoiceSessionAudio::evaluate_turn`:
//! - Ở 6 khung im lặng (192 ms, `LIVA_VAD_PROBE_FRAMES`) hỏi Smart Turn.
//! - p > 0,92: `ImmediateCutoff`, chốt lượt ngay.
//! - 0,50 <= p <= 0,92 hoặc p < 0,50: chỉ ghi log và phát sự kiện
//!   `voice:turn_arbitration`; lượt vẫn kết thúc khi VAD đếm đủ 14 khung im lặng
//!   (448 ms, `LIVA_VAD_END_FRAMES`).
//! - R5-3 (cờ `LIVA_TURN_EXTEND_ENABLED`, tắt mặc định): nếu p < 0,50 ở lần hỏi
//!   gần nhất thì khi VAD báo hết lượt, `TurnAudioBuffer` giữ lượt thêm tối đa
//!   `TURN_EXTEND_MAX_MS`; nói tiếp thì gộp, hết hạn thì chốt như cũ.
//! - Bản STT tạm cho prefill trước lấy ở 4 khung im lặng (128 ms,
//!   `LIVA_VAD_SPECULATIVE_FRAMES`), xem `TurnAudioAction::SpeculativePrefill`.
//!
//! Chưa có số đo chuẩn (benchmark) cho thời gian suy luận ONNX; thời gian suy
//! luận được đo lúc chạy (`inference_duration_ms` trong `VoiceCoordinator`) và
//! dùng để ghi cờ `sla_met`.

/// Hạn chót (ms) của cổng hết lượt: im lặng tại khung probe cộng thời gian suy
/// luận. Chỉ dùng để ghi cờ `sla_met`, không điều khiển hành vi.
pub const SLA_DEADLINE_MS: f64 = 225.0;

/// Thời gian chờ thêm tối đa (ms) sau khi VAD báo hết tiếng nói mà lần hỏi Smart
/// Turn gần nhất trả "chưa xong" (R5-3). CHƯA ĐO: 3000 ms lấy theo trần của hai
/// hệ tham chiếu (Pipecat `stop_secs`, LiveKit `max_delay`), xem
/// `docs/04-ke-hoach/08-nghien-cuu-luot-noi-tieng-viet.md` mục 2.2 và 6. Tính từ
/// lúc VAD báo hết lượt (tức sau 14 khung im lặng), không tính 448 ms đó.
pub const TURN_EXTEND_MAX_MS: u64 = 3000;

/// Cờ `LIVA_TURN_EXTEND_ENABLED` (R5-3), MẶC ĐỊNH TẮT. Lý do: theo nguồn tham
/// chiếu, một phần câu tiếng Việt đã xong bị mô hình coi là "chưa xong" và sẽ chờ
/// tới trần thay vì 448 ms; chưa đo trên giọng thật nên chưa bật sẵn.
pub fn turn_extend_enabled() -> bool {
    crate::env_flag("LIVA_TURN_EXTEND_ENABLED", false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sla_deadline_leaves_headroom_over_default_probe() {
        // 6 khung * 32 ms = 192 ms mốc probe mặc định.
        let probe_ms = 6.0 * 32.0;
        assert_eq!(SLA_DEADLINE_MS - probe_ms, 33.0);
    }
}
