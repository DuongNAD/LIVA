//! Phát thông báo giọng nói (TTS) ra loa Cốc ngoài lượt hội thoại — thẻ K28 (`BL-03`).
//!
//! Bắt buộc đủ cả ba điều kiện trước khi gửi bất kỳ khung `SpeakerOut` nào ra Cốc:
//! 1. Cốc đang kết nối Body Link (`active_session` đang sống);
//! 2. Người dùng đã chủ động bật tuỳ chọn (`LIVA_CUP_ANNOUNCE`, mặc định **TẮT**, fail-closed);
//! 3. Không có lượt hội thoại nào đang chạy (`VoiceCoordinator::state() == PipelineState::Idle`,
//!    cờ lượt đang chạy bằng `false`, và không có thông báo khác đang phát).
//!
//! Mỗi lần phát thông báo cấp một `turn_epoch` mới tăng đơn điệu (lớn hơn cả lượt hội thoại
//! gần nhất lẫn `FlushSignal`), không bao giờ xen vào lượt hội thoại đang diễn ra, và dừng ngay
//! nếu một lượt mới hoặc `FLUSH` xuất hiện giữa chừng.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use liva_body_link::{BrainState, SpeakerOut, StatePayload, pcm_f32_to_i16};
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

use crate::AppState;
use crate::reports::{ReportLevel, scrub_push_title, truncate_title};
use crate::webrtc::pipeline::PipelineState;
use crate::webrtc::voice_coordinator::VoiceCoordinator;

use super::audio::{
    CtrlFrame, FlushSignal, MAX_SPEAKER_OUT_I16_SAMPLES, MediaFrame, send_media_with_flush_preempt,
};
use super::server::CupHandle;

/// Biến môi trường bật/tắt đọc thông báo mức cao ra loa Cốc (mặc định **TẮT**).
pub const CUP_ANNOUNCE_ENV: &str = "LIVA_CUP_ANNOUNCE";

/// Phân tích cờ `LIVA_CUP_ANNOUNCE` theo nguyên tắc mặc định TẮT và fail-closed.
pub fn cup_announce_enabled_from(raw: Option<&str>) -> bool {
    let Some(val) = raw else {
        return false;
    };
    match val.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => true,
        "0" | "false" | "off" | "no" | "" => false,
        other => {
            warn!(
                "{CUP_ANNOUNCE_ENV}='{other}' không hợp lệ (chỉ nhận 1/true/on/yes hoặc 0/false/off/no); giữ tắt an toàn (fail-closed)"
            );
            false
        }
    }
}

/// Đọc trạng thái tuỳ chọn đọc thông báo ra loa Cốc từ môi trường (mặc định **TẮT**).
pub fn cup_announce_enabled() -> bool {
    cup_announce_enabled_from(std::env::var(CUP_ANNOUNCE_ENV).ok().as_deref())
}

/// Cấu hình đọc thông báo ra loa Cốc (mặc định `enabled = false`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CupAnnounceConfig {
    pub enabled: bool,
}

impl CupAnnounceConfig {
    pub fn from_env() -> Self {
        Self {
            enabled: cup_announce_enabled(),
        }
    }
}

/// Kết quả một lần thử đọc thông báo ra loa Cốc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CupAnnounceOutcome {
    Sent {
        device_id: String,
        turn_epoch: u32,
        chunks_sent: usize,
        samples_sent: usize,
    },
    SkippedDisabled,
    SkippedLowLevel,
    SkippedDisconnected,
    SkippedBusyTurn,
    SkippedEmptyText,
    SkippedNoTts,
    SkippedWriterClosed,
}

/// Chỉ báo cáo mức cao (`important` / `urgent`) mới đủ điều kiện đọc ra loa Cốc.
pub fn should_announce_report_level(level: ReportLevel) -> bool {
    matches!(level, ReportLevel::Important | ReportLevel::Urgent)
}

/// Chuẩn hoá câu thông báo trước khi đưa vào TTS: lọc ký tự điều khiển, cắt ngắn và che bí mật.
pub fn sanitize_announcement_text(raw: &str) -> String {
    let scrubbed = scrub_push_title(raw);
    truncate_title(&scrubbed)
}

struct InFlightGuard<'a>(&'a AtomicBool);

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Kênh nội bộ gắn với một phiên Body Link đã xác thực để đẩy thông báo ngoài lượt hội thoại.
pub(crate) struct CupAnnounceChannel {
    device_id: String,
    ctrl_tx: mpsc::Sender<CtrlFrame>,
    media_tx: mpsc::Sender<MediaFrame>,
    flush_signal: Arc<FlushSignal>,
    coordinator: Option<Arc<VoiceCoordinator>>,
    manual_turn_active: Arc<AtomicBool>,
    next_announce_epoch: Arc<AtomicU32>,
    in_flight: Arc<AtomicBool>,
}

impl CupAnnounceChannel {
    pub(crate) fn new(
        device_id: String,
        ctrl_tx: mpsc::Sender<CtrlFrame>,
        media_tx: mpsc::Sender<MediaFrame>,
        flush_signal: Arc<FlushSignal>,
        coordinator: Option<Arc<VoiceCoordinator>>,
    ) -> Self {
        Self {
            device_id,
            ctrl_tx,
            media_tx,
            flush_signal,
            coordinator,
            manual_turn_active: Arc::new(AtomicBool::new(false)),
            next_announce_epoch: Arc::new(AtomicU32::new(0)),
            in_flight: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(crate) fn set_manual_turn_active(&self, active: bool) {
        self.manual_turn_active.store(active, Ordering::SeqCst);
    }

    /// Trả `true` khi đang có bất kỳ lượt hội thoại nào hoạt động trên phiên Cốc này.
    pub(crate) fn is_conversation_active(&self) -> bool {
        if self.manual_turn_active.load(Ordering::SeqCst) {
            return true;
        }
        if let Some(ref coord) = self.coordinator
            && coord.state() != PipelineState::Idle
        {
            return true;
        }
        false
    }

    /// Cấp một `turn_epoch` mới lớn hơn hẳn lượt hội thoại, `FlushSignal` và thông báo trước đó.
    fn allocate_turn_epoch(&self) -> u32 {
        let coord_epoch = self
            .coordinator
            .as_ref()
            .map(|c| c.current_turn_epoch())
            .unwrap_or(0);
        let floor = coord_epoch.max(self.flush_signal.pending_epoch());
        loop {
            let prev = self.next_announce_epoch.load(Ordering::SeqCst);
            let next = prev.max(floor).saturating_add(1).max(1);
            if self
                .next_announce_epoch
                .compare_exchange_weak(prev, next, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                return next;
            }
        }
    }

    /// Đẩy PCM đã tổng hợp ra loa Cốc qua `CupSessionWriter` với `turn_epoch` mới, tuyệt đối không
    /// chen vào lượt hội thoại đang chạy.
    pub(crate) async fn send_pcm(
        &self,
        samples: &[f32],
        sample_rate: u32,
        detail: Option<String>,
    ) -> CupAnnounceOutcome {
        if samples.is_empty() || sample_rate == 0 {
            return CupAnnounceOutcome::SkippedEmptyText;
        }
        if self.ctrl_tx.is_closed() || self.media_tx.is_closed() {
            return CupAnnounceOutcome::SkippedWriterClosed;
        }
        if self.is_conversation_active() {
            return CupAnnounceOutcome::SkippedBusyTurn;
        }
        if self
            .in_flight
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return CupAnnounceOutcome::SkippedBusyTurn;
        }
        let _guard = InFlightGuard(self.in_flight.as_ref());

        // Kiểm tra lại sau khi giữ khoá `in_flight` để đóng cửa sổ tranh chấp.
        if self.is_conversation_active() {
            return CupAnnounceOutcome::SkippedBusyTurn;
        }

        let turn_epoch = self.allocate_turn_epoch();
        let i16_samples = pcm_f32_to_i16(samples);
        if i16_samples.is_empty() {
            return CupAnnounceOutcome::SkippedEmptyText;
        }

        if self
            .ctrl_tx
            .send(CtrlFrame::State(StatePayload {
                state: BrainState::Speaking,
                turn_epoch,
                detail,
            }))
            .await
            .is_err()
        {
            return CupAnnounceOutcome::SkippedWriterClosed;
        }

        let mut chunks_sent = 0usize;
        let mut samples_sent = 0usize;
        for (idx, chunk) in i16_samples.chunks(MAX_SPEAKER_OUT_I16_SAMPLES).enumerate() {
            if self.is_conversation_active() || self.flush_signal.pending_epoch() > turn_epoch {
                debug!(
                    device_id = %self.device_id,
                    turn_epoch,
                    chunks_sent,
                    "Dừng đọc thông báo Cốc giữa chừng vì có lượt hội thoại mới hoặc FLUSH"
                );
                break;
            }
            let msg = SpeakerOut {
                turn_epoch,
                chunk_seq: idx as u32,
                sample_rate,
                samples: chunk.to_vec(),
            };
            if !send_media_with_flush_preempt(
                &self.media_tx,
                &self.flush_signal,
                MediaFrame::SpeakerOut(msg),
            )
            .await
            {
                return CupAnnounceOutcome::SkippedWriterClosed;
            }
            chunks_sent += 1;
            samples_sent += chunk.len();
        }

        if !self.is_conversation_active() && self.flush_signal.pending_epoch() <= turn_epoch {
            // Đẩy `Idle` qua hàng đợi media FIFO để bảo đảm mọi khung `SpeakerOut` đã ra dây
            // trước khi Cốc chuyển về `Idle`, đồng thời tự bị lọc bỏ nếu `FLUSH` chen ngang.
            let _ = send_media_with_flush_preempt(
                &self.media_tx,
                &self.flush_signal,
                MediaFrame::StateAfterMedia(StatePayload {
                    state: BrainState::Idle,
                    turn_epoch,
                    detail: None,
                }),
            )
            .await;
        }

        if chunks_sent == 0 {
            return CupAnnounceOutcome::SkippedBusyTurn;
        }

        info!(
            device_id = %self.device_id,
            turn_epoch,
            chunks_sent,
            samples_sent,
            sample_rate,
            "Đã phát thông báo ngoài lượt hội thoại ra loa Cốc"
        );
        CupAnnounceOutcome::Sent {
            device_id: self.device_id.clone(),
            turn_epoch,
            chunks_sent,
            samples_sent,
        }
    }
}

/// Tổng hợp TTS không chặn pipeline thoại (dùng `try_lock()` trên `state.tts`).
pub(crate) async fn synthesize_tts_for_announce(
    state: &Arc<AppState>,
    text: &str,
) -> Result<(Vec<f32>, u32), CupAnnounceOutcome> {
    let plan = {
        let Ok(guard) = state.tts.try_lock() else {
            return Err(CupAnnounceOutcome::SkippedBusyTurn);
        };
        let Some(ref manager) = *guard else {
            return Err(CupAnnounceOutcome::SkippedNoTts);
        };
        manager.synthesis_plan(text)
    };
    let Some(plan) = plan else {
        return Err(CupAnnounceOutcome::SkippedEmptyText);
    };

    let outcome = tokio::task::spawn_blocking(move || plan.synthesize(|| false))
        .await
        .map_err(|_| CupAnnounceOutcome::SkippedNoTts)?
        .map_err(|err| {
            warn!("Tổng hợp TTS cho thông báo Cốc thất bại: {err}");
            CupAnnounceOutcome::SkippedNoTts
        })?;

    if outcome.samples.is_empty() || outcome.sample_rate == 0 {
        return Err(CupAnnounceOutcome::SkippedNoTts);
    }
    Ok((outcome.samples, outcome.sample_rate))
}

/// Đọc một mục báo cáo N22 ra loa Cốc với bộ tổng hợp TTS tiêm vào (dùng cho test tích hợp
/// `liva-body-sim` không cần model ONNX).
pub async fn announce_report_on_handle<F>(
    handle: &CupHandle,
    level: ReportLevel,
    title: &str,
    cfg: CupAnnounceConfig,
    synthesize: F,
) -> CupAnnounceOutcome
where
    F: FnOnce(&str) -> Result<(Vec<f32>, u32), String> + Send + 'static,
{
    if !should_announce_report_level(level) {
        return CupAnnounceOutcome::SkippedLowLevel;
    }
    let clean = sanitize_announcement_text(title);
    if clean.is_empty() {
        return CupAnnounceOutcome::SkippedEmptyText;
    }
    handle
        .announce_text_with_synthesizer(&clean, cfg, synthesize)
        .await
}

/// Gọi từ `reports::record_with_transport`: chỉ spawn tác vụ đọc ra loa Cốc khi:
/// - mức báo cáo là `important` hoặc `urgent`;
/// - `LIVA_CUP_ANNOUNCE` đang BẬT (mặc định TẮT -> thoát ngay, 0 task);
/// - có `CupHandle` đang hoạt động và đang kết nối.
pub(crate) fn spawn_report_announce_if_eligible(
    state: Arc<AppState>,
    level: ReportLevel,
    scrubbed_title: String,
) {
    if !should_announce_report_level(level) {
        return;
    }
    let cfg = CupAnnounceConfig::from_env();
    if !cfg.enabled {
        return;
    }
    let Some(handle) = super::active_handle() else {
        return;
    };
    if !handle.status().connected {
        return;
    }
    let Ok(rt) = tokio::runtime::Handle::try_current() else {
        return;
    };
    rt.spawn(async move {
        let outcome = handle.announce_text(&state, &scrubbed_title, cfg).await;
        debug!(?outcome, "Kết quả đọc báo cáo N22 ra loa Cốc");
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cup_announce_mac_dinh_tat_va_fail_closed() {
        assert!(!cup_announce_enabled_from(None));
        assert!(!cup_announce_enabled_from(Some("")));
        assert!(!cup_announce_enabled_from(Some("0")));
        assert!(!cup_announce_enabled_from(Some("false")));
        assert!(!cup_announce_enabled_from(Some("off")));
        assert!(!cup_announce_enabled_from(Some("no")));
        assert!(!cup_announce_enabled_from(Some("invalid_value")));
        assert!(cup_announce_enabled_from(Some("1")));
        assert!(cup_announce_enabled_from(Some("true")));
        assert!(cup_announce_enabled_from(Some("ON")));
        assert!(cup_announce_enabled_from(Some("Yes")));
        assert!(!CupAnnounceConfig::default().enabled);
    }

    #[test]
    fn chi_doc_bao_cao_muc_important_va_urgent() {
        assert!(!should_announce_report_level(ReportLevel::Info));
        assert!(should_announce_report_level(ReportLevel::Important));
        assert!(should_announce_report_level(ReportLevel::Urgent));
    }

    #[test]
    fn sanitize_che_bi_mat_truoc_khi_doc_ra_loa() {
        let clean = sanitize_announcement_text(
            "Cảnh báo Bearer secret_token_1234567890 và sk-abcdefghijklmnop123456",
        );
        assert!(!clean.contains("secret_token_1234567890"));
        assert!(!clean.contains("sk-abcdefghijklmnop123456"));
        assert!(clean.contains("[REDACTED]"));
    }
}
