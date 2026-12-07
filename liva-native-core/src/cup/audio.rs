//! Định tuyến âm thanh, khẩu hình, trạng thái và ngắt lời giữa Cốc (Body Link v1) và [`VoiceCoordinator`].
//!
//! Thiết kế theo `QD-M23-B6b` & `QD-CUP-SPEAKER`:
//! - **Option A ([`ActiveVoiceRoute`]):** Tại một thời điểm chỉ có một tuyến thoại hoạt động (`Desktop` hoặc
//!   `Cup { device_id, session_id }`). Khi Cốc xác thực xong, tuyến chuyển sang `Cup` bằng [`VoiceRouteLease`]
//!   (tự trả về `Desktop` qua `Drop`, không ghi đè nếu phiên mới hơn vừa thay thế).
//! - **Phân luồng ưu tiên:** Nhánh đọc TLS nhận `MIC_IN` và đẩy qua kênh giới hạn (`MIC_CHANNEL_CAPACITY = 64`)
//!   bằng `try_send` — không bao giờ làm nghẽn `PING`/`FLUSH`/`ACK_PLAYING`. Khi kênh mic tràn sẽ bỏ gói mới,
//!   tăng bộ đếm và gửi lỗi không chí mạng `ERR_BACKPRESSURE` (giới hạn tần suất log & gửi lỗi).
//! - **Nhánh ghi tách biệt:** `ctrl_rx` (`PONG`/`FLUSH`/`STATE`/`ERROR`) luôn được ưu tiên trước `media_rx`
//!   (`VISEME`/`SPEAKER_OUT`), và khi phát `FLUSH { min_turn_epoch }` sẽ rút sạch khung media có `turn_epoch < min_turn_epoch`.
//! - **Ánh xạ ACK chính xác:** `SpeakerOut.chunk_seq` mang đúng `VoiceIpcEvent::Speaker.seq_id` từ lõi
//!   (`N23b`/`N23c`), tách biệt hoàn toàn với `Envelope.seq_id` của Body Link; `AckPlaying` chuyển thẳng cặp
//!   `(turn_epoch, played_seq_id)` vào [`VoiceCoordinator::ack_playing`].
//! - **Hardware AEC (`QD-CUP-SPEAKER`):** Cốc v1 khai báo capability `"hardware_aec"` để tắt AEC3 phần mềm
//!   riêng cho phiên Cốc qua [`VoiceSessionOptions::cup`] (desktop giữ nguyên); cốc không có `"hardware_aec"` dùng
//!   `SelfEchoCanceller::push_render` nhận render từ `OP_SPEAKER_OUT` (tinh chỉnh trễ lớn ~150 ms là việc nối tiếp).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use liva_body_link::{
    BodyLinkMessage, BrainState, ErrorCode, ErrorPayload, Flush, FlushReason, HeartbeatPacket,
    MAX_SPEAKER_OUT_PAYLOAD_BYTES, MicIn, SpeakerOut, StatePayload, Viseme, VisemeCue, VisemeKind,
    pcm_f32_to_i16, pcm_i16_to_f32,
};
use serde::Serialize;
use tokio::io::{AsyncWrite, AsyncWriteExt};
use tokio::sync::futures::Notified;
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::JoinHandle;
use tracing::{debug, warn};

use crate::AppState;
use crate::webrtc::pipeline::PipelineState;
use crate::webrtc::session::VoiceSessionOptions;
use crate::webrtc::voice_coordinator::{VoiceAsyncMediaSink, VoiceCoordinator, VoiceIpcEvent};

/// Số khung `MIC_IN` tối đa đệm giữa luồng đọc TLS và tác vụ DSP/VAD (`QD-M23-B6b` #6).
pub const MIC_CHANNEL_CAPACITY: usize = 64;
/// Hàng đợi ưu tiên cho khung điều khiển (`PONG`, `STATE`, `ERROR`).
pub const CTRL_CHANNEL_CAPACITY: usize = 32;
/// Hàng đợi FIFO cho khung media (`VISEME` đi trước `SPEAKER_OUT`).
pub const MEDIA_CHANNEL_CAPACITY: usize = 128;
/// Hàng đợi sự kiện TTS/Viseme từ `VoiceCoordinator` sang `media_worker` (giữ backpressure).
pub const CUP_EVENT_CHANNEL_CAPACITY: usize = 32;
/// Chu kỳ tối thiểu giữa hai cảnh báo / khung `ERR_BACKPRESSURE` liên tiếp.
pub const BACKPRESSURE_WARN_INTERVAL: Duration = Duration::from_secs(2);

pub(crate) const MAX_SPEAKER_OUT_I16_SAMPLES: usize = (MAX_SPEAKER_OUT_PAYLOAD_BYTES - 12) / 2;

/// Tuyến thoại độc quyền đang hoạt động (`QD-M23-B6b` #1 Option A).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
#[serde(tag = "active", rename_all = "snake_case")]
pub enum ActiveVoiceRoute {
    #[default]
    Desktop,
    Cup {
        device_id: String,
        session_id: u64,
    },
}

/// Bộ điều phối tuyến thoại đang hoạt động (toàn cục cho lõi + desktop, hoặc cô lập trong test).
pub struct VoiceRouteController {
    tx: watch::Sender<ActiveVoiceRoute>,
    guard: Mutex<()>,
}

static GLOBAL_VOICE_ROUTE: OnceLock<Arc<VoiceRouteController>> = OnceLock::new();

impl VoiceRouteController {
    pub fn new() -> Self {
        let (tx, _) = watch::channel(ActiveVoiceRoute::Desktop);
        Self {
            tx,
            guard: Mutex::new(()),
        }
    }

    pub fn global_arc() -> Arc<Self> {
        Arc::clone(GLOBAL_VOICE_ROUTE.get_or_init(|| Arc::new(Self::new())))
    }

    pub fn global() -> &'static Self {
        GLOBAL_VOICE_ROUTE.get_or_init(|| Arc::new(Self::new()))
    }

    pub fn current(&self) -> ActiveVoiceRoute {
        self.tx.borrow().clone()
    }

    pub fn is_cup_active(&self) -> bool {
        matches!(&*self.tx.borrow(), ActiveVoiceRoute::Cup { .. })
    }

    pub fn subscribe(&self) -> watch::Receiver<ActiveVoiceRoute> {
        self.tx.subscribe()
    }

    /// Chuyển tuyến sang `Cup { device_id, session_id }` và trả về [`VoiceRouteLease`] tự hoàn lại
    /// `Desktop` khi kết thúc phiên (trừ khi một phiên mới hơn đã giành quyền trước khi lease cũ rơi).
    pub fn acquire_cup(self: &Arc<Self>, device_id: String, session_id: u64) -> VoiceRouteLease {
        let _lock = self.guard.lock().unwrap_or_else(|p| p.into_inner());
        let _ = self.tx.send_replace(ActiveVoiceRoute::Cup {
            device_id,
            session_id,
        });
        VoiceRouteLease {
            controller: Arc::clone(self),
            session_id,
        }
    }

    fn release_cup(&self, session_id: u64) {
        let _lock = self.guard.lock().unwrap_or_else(|p| p.into_inner());
        let should_reset = matches!(
            &*self.tx.borrow(),
            ActiveVoiceRoute::Cup { session_id: curr, .. } if *curr == session_id
        );
        if should_reset {
            let _ = self.tx.send_replace(ActiveVoiceRoute::Desktop);
        }
    }
}

impl Default for VoiceRouteController {
    fn default() -> Self {
        Self::new()
    }
}

/// RAII lease bảo đảm [`ActiveVoiceRoute`] trả về `Desktop` khi phiên Cốc đóng/ngắt/hết hạn.
pub struct VoiceRouteLease {
    controller: Arc<VoiceRouteController>,
    session_id: u64,
}

impl Drop for VoiceRouteLease {
    fn drop(&mut self) {
        self.controller.release_cup(self.session_id);
    }
}

pub fn active_voice_route() -> ActiveVoiceRoute {
    VoiceRouteController::global().current()
}

pub fn is_cup_route_active() -> bool {
    VoiceRouteController::global().is_cup_active()
}

pub fn subscribe_voice_route() -> watch::Receiver<ActiveVoiceRoute> {
    VoiceRouteController::global().subscribe()
}

/// Ánh xạ trạng thái `WebRTCActor` sang trạng thái dây dẫn `BrainState`.
pub fn pipeline_state_to_brain_state(state: PipelineState) -> BrainState {
    match state {
        PipelineState::Idle => BrainState::Idle,
        PipelineState::VadStart | PipelineState::VadEnd => BrainState::Listening,
        PipelineState::SttProcessing | PipelineState::LlmGenerating => BrainState::Thinking,
        PipelineState::TtsSpeaking => BrainState::Speaking,
        PipelineState::Interrupted => BrainState::Interrupted,
    }
}

fn parse_viseme_kind(raw: &str) -> VisemeKind {
    match raw.trim().to_ascii_lowercase().as_str() {
        "aa" => VisemeKind::Aa,
        "ee" => VisemeKind::Ee,
        "ih" => VisemeKind::Ih,
        "oh" => VisemeKind::Oh,
        "ou" => VisemeKind::Ou,
        _ => VisemeKind::Nil,
    }
}

/// Chuyển payload `VoiceIpcEvent::Viseme` từ lõi sang [`Viseme`] hợp chuẩn Body Link v1.
///
/// Bảo đảm bất biến của [`Viseme::validate`]: không rỗng, `visemes[0].t_ms == 0`, và `t_ms` tăng ngặt.
pub fn ipc_viseme_to_body_link(
    turn_epoch: u64,
    base_seq_id: u32,
    raw_visemes: &serde_json::Value,
) -> Option<Viseme> {
    let items = raw_visemes.as_array()?;
    let mut cues: Vec<VisemeCue> = Vec::with_capacity(items.len() + 1);
    for item in items {
        let Some(t_ms) = item.get("t_ms").and_then(|v| v.as_u64()) else {
            continue;
        };
        let kind = item
            .get("v")
            .and_then(|v| v.as_str())
            .map(parse_viseme_kind)
            .unwrap_or(VisemeKind::Nil);

        match cues.last_mut() {
            None => {
                if t_ms > 0 {
                    cues.push(VisemeCue {
                        v: VisemeKind::Nil,
                        t_ms: 0,
                    });
                }
                cues.push(VisemeCue { v: kind, t_ms });
            }
            Some(prev) => {
                if t_ms == prev.t_ms {
                    prev.v = kind;
                } else if t_ms > prev.t_ms {
                    cues.push(VisemeCue { v: kind, t_ms });
                }
            }
        }
    }

    if cues.is_empty() {
        return None;
    }

    let viseme = Viseme {
        turn_epoch: turn_epoch as u32,
        base_seq_id,
        visemes: cues,
    };
    viseme.validate().ok()?;
    Some(viseme)
}

/// Tín hiệu `FLUSH` nguyên tử không phụ thuộc chỗ trống của `ctrl_tx` (N3).
#[derive(Debug, Default)]
pub(crate) struct FlushSignal {
    pending_epoch: AtomicU32,
    pending_reason: AtomicU8,
    notify: Notify,
}

impl FlushSignal {
    pub(crate) fn new() -> Self {
        Self {
            pending_epoch: AtomicU32::new(0),
            pending_reason: AtomicU8::new(FlushReason::BargeIn as u8),
            notify: Notify::new(),
        }
    }

    pub(crate) fn trigger(&self, min_turn_epoch: u32, reason: FlushReason) {
        self.pending_reason.store(reason as u8, Ordering::SeqCst);
        let prev = self
            .pending_epoch
            .fetch_max(min_turn_epoch, Ordering::SeqCst);
        if min_turn_epoch >= prev {
            self.notify.notify_waiters();
        }
    }

    pub(crate) fn pending_epoch(&self) -> u32 {
        self.pending_epoch.load(Ordering::SeqCst)
    }

    pub(crate) fn pending_reason(&self) -> FlushReason {
        FlushReason::try_from(self.pending_reason.load(Ordering::SeqCst))
            .unwrap_or(FlushReason::BargeIn)
    }

    pub(crate) fn notified(&self) -> Notified<'_> {
        self.notify.notified()
    }
}

/// Thông điệp điều khiển đi ra socket (luôn được ưu tiên trước media).
#[derive(Debug)]
pub(crate) enum CtrlFrame {
    Pong(HeartbeatPacket),
    State(StatePayload),
    Error(ErrorPayload),
    CloseWithError(ErrorPayload),
    Shutdown,
}

/// Thông điệp media đi ra socket (giữ nguyên thứ tự FIFO: `Viseme` trước `SpeakerOut`,
/// và `StateAfterMedia` chạy đúng sau các khung media của cùng `turn_epoch`).
#[derive(Debug)]
pub(crate) enum MediaFrame {
    Viseme(Viseme),
    SpeakerOut(SpeakerOut),
    StateAfterMedia(StatePayload),
}

impl MediaFrame {
    fn turn_epoch(&self) -> u32 {
        match self {
            Self::Viseme(v) => v.turn_epoch,
            Self::SpeakerOut(s) => s.turn_epoch,
            Self::StateAfterMedia(st) => st.turn_epoch,
        }
    }

    fn into_message(self) -> BodyLinkMessage {
        match self {
            Self::Viseme(v) => BodyLinkMessage::Viseme(v),
            Self::SpeakerOut(s) => BodyLinkMessage::SpeakerOut(s),
            Self::StateAfterMedia(st) => BodyLinkMessage::State(st),
        }
    }
}

/// Kênh ghi bất đồng bộ ưu tiên `FlushSignal` > `ctrl_rx` > media và lọc bỏ epoch cũ sau `FLUSH`.
pub(crate) struct CupSessionWriter {
    pub(crate) ctrl_tx: mpsc::Sender<CtrlFrame>,
    pub(crate) media_tx: mpsc::Sender<MediaFrame>,
    pub(crate) flush_signal: Arc<FlushSignal>,
    pub(crate) dead_rx: watch::Receiver<bool>,
    task: Option<JoinHandle<()>>,
}

impl CupSessionWriter {
    pub(crate) fn spawn<W>(
        writer: W,
        out_seq: u32,
        write_timeout: Duration,
        control_timeout: Duration,
    ) -> Self
    where
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let (ctrl_tx, ctrl_rx) = mpsc::channel(CTRL_CHANNEL_CAPACITY);
        let (media_tx, media_rx) = mpsc::channel(MEDIA_CHANNEL_CAPACITY);
        let flush_signal = Arc::new(FlushSignal::new());
        let (dead_tx, dead_rx) = watch::channel(false);

        let task = tokio::spawn(run_writer_task(
            writer,
            out_seq,
            write_timeout,
            control_timeout,
            Arc::clone(&flush_signal),
            ctrl_rx,
            media_rx,
            dead_tx,
        ));

        Self {
            ctrl_tx,
            media_tx,
            flush_signal,
            dead_rx,
            task: Some(task),
        }
    }

    pub(crate) async fn close_with_error(
        mut self,
        code: ErrorCode,
        msg: &str,
        ref_seq_id: Option<u32>,
    ) {
        let _ = self
            .ctrl_tx
            .send(CtrlFrame::CloseWithError(ErrorPayload {
                code,
                message: msg.to_string(),
                fatal: true,
                ref_seq_id,
            }))
            .await;
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
    }

    pub(crate) async fn shutdown(mut self) {
        let _ = self.ctrl_tx.send(CtrlFrame::Shutdown).await;
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
    }
}

impl Drop for CupSessionWriter {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_writer_task<W>(
    mut writer: W,
    mut out_seq: u32,
    write_timeout: Duration,
    control_timeout: Duration,
    flush_signal: Arc<FlushSignal>,
    mut ctrl_rx: mpsc::Receiver<CtrlFrame>,
    mut media_rx: mpsc::Receiver<MediaFrame>,
    dead_tx: watch::Sender<bool>,
) where
    W: AsyncWrite + Unpin + Send + 'static,
{
    let mut min_valid_epoch: u32 = 0;
    let mut pending_media: VecDeque<MediaFrame> = VecDeque::new();
    let mut ctrl_open = true;
    let mut media_open = true;

    loop {
        let pending_flush = flush_signal.pending_epoch();
        if pending_flush > min_valid_epoch {
            min_valid_epoch = pending_flush;
            let reason = flush_signal.pending_reason();
            purge_stale_media(
                min_valid_epoch,
                &mut media_rx,
                &mut pending_media,
                &mut media_open,
            );
            if super::server::write_message_with_timeout(
                &mut writer,
                &mut out_seq,
                &BodyLinkMessage::Flush(Flush {
                    min_turn_epoch: min_valid_epoch,
                    reason,
                }),
                write_timeout,
            )
            .await
            .is_err()
            {
                break;
            }
            continue;
        }

        if ctrl_open
            && let Some(ctrl) = next_ready_ctrl(
                flush_signal.as_ref(),
                min_valid_epoch,
                &mut ctrl_rx,
                &mut media_rx,
                &mut pending_media,
                &mut ctrl_open,
                &mut media_open,
            )
            .await
        {
            match handle_ctrl_frame(
                ctrl,
                &mut writer,
                &mut out_seq,
                write_timeout,
                control_timeout,
            )
            .await
            {
                WriterStep::Continue => continue,
                WriterStep::Close => break,
            }
        }
        if !ctrl_open {
            break;
        }
        if flush_signal.pending_epoch() > min_valid_epoch {
            continue;
        }
        if let Some(media) = pending_media.pop_front() {
            if media.turn_epoch() >= min_valid_epoch
                && super::server::write_message_with_timeout(
                    &mut writer,
                    &mut out_seq,
                    &media.into_message(),
                    write_timeout,
                )
                .await
                .is_err()
            {
                break;
            }
        } else if !media_open {
            // Chỉ còn `ctrl_rx` + `flush_signal`: đợi lệnh điều khiển hoặc FLUSH tiếp theo.
            let flush_notified = flush_signal.notified();
            tokio::pin!(flush_notified);
            flush_notified.as_mut().enable();
            if flush_signal.pending_epoch() > min_valid_epoch {
                continue;
            }
            tokio::select! {
                biased;
                _ = &mut flush_notified => continue,
                maybe_ctrl = ctrl_rx.recv() => {
                    match maybe_ctrl {
                        Some(ctrl) => {
                            if matches!(
                                handle_ctrl_frame(
                                    ctrl,
                                    &mut writer,
                                    &mut out_seq,
                                    write_timeout,
                                    control_timeout,
                                )
                                .await,
                                WriterStep::Close
                            ) {
                                break;
                            }
                        }
                        None => break,
                    }
                }
            }
        }
    }

    let _ = dead_tx.send(true);
}

enum WriterStep {
    Continue,
    Close,
}

async fn next_ready_ctrl(
    flush_signal: &FlushSignal,
    min_valid_epoch: u32,
    ctrl_rx: &mut mpsc::Receiver<CtrlFrame>,
    media_rx: &mut mpsc::Receiver<MediaFrame>,
    pending_media: &mut VecDeque<MediaFrame>,
    ctrl_open: &mut bool,
    media_open: &mut bool,
) -> Option<CtrlFrame> {
    if !*ctrl_open {
        return None;
    }
    if flush_signal.pending_epoch() > min_valid_epoch {
        return None;
    }
    if let Ok(ctrl) = ctrl_rx.try_recv() {
        return Some(ctrl);
    }
    if !pending_media.is_empty() || !*media_open {
        return None;
    }

    let flush_notified = flush_signal.notified();
    tokio::pin!(flush_notified);
    flush_notified.as_mut().enable();
    if flush_signal.pending_epoch() > min_valid_epoch {
        return None;
    }

    tokio::select! {
        biased;
        _ = &mut flush_notified => None,
        maybe_ctrl = ctrl_rx.recv() => {
            if maybe_ctrl.is_none() {
                *ctrl_open = false;
            }
            maybe_ctrl
        }
        maybe_media = media_rx.recv(), if *media_open => {
            match maybe_media {
                Some(frame) => {
                    pending_media.push_back(frame);
                }
                None => {
                    *media_open = false;
                }
            }
            None
        }
    }
}

async fn handle_ctrl_frame<W: AsyncWrite + Unpin>(
    ctrl: CtrlFrame,
    writer: &mut W,
    out_seq: &mut u32,
    write_timeout: Duration,
    control_timeout: Duration,
) -> WriterStep {
    match ctrl {
        CtrlFrame::Pong(hb) => {
            if super::server::write_message_with_timeout(
                writer,
                out_seq,
                &BodyLinkMessage::Pong(hb),
                write_timeout,
            )
            .await
            .is_err()
            {
                return WriterStep::Close;
            }
            WriterStep::Continue
        }
        CtrlFrame::State(st) => {
            if super::server::write_message_with_timeout(
                writer,
                out_seq,
                &BodyLinkMessage::State(st),
                write_timeout,
            )
            .await
            .is_err()
            {
                return WriterStep::Close;
            }
            WriterStep::Continue
        }
        CtrlFrame::Error(err) => {
            if super::server::write_message_with_timeout(
                writer,
                out_seq,
                &BodyLinkMessage::Error(err),
                write_timeout,
            )
            .await
            .is_err()
            {
                return WriterStep::Close;
            }
            WriterStep::Continue
        }
        CtrlFrame::CloseWithError(err) => {
            let _ = tokio::time::timeout(
                control_timeout,
                super::server::write_message(writer, out_seq, &BodyLinkMessage::Error(err)),
            )
            .await;
            let _ = tokio::time::timeout(control_timeout, writer.shutdown()).await;
            WriterStep::Close
        }
        CtrlFrame::Shutdown => {
            let _ = tokio::time::timeout(control_timeout, writer.shutdown()).await;
            WriterStep::Close
        }
    }
}

fn purge_stale_media(
    min_valid_epoch: u32,
    media_rx: &mut mpsc::Receiver<MediaFrame>,
    pending_media: &mut VecDeque<MediaFrame>,
    media_open: &mut bool,
) {
    pending_media.retain(|f| f.turn_epoch() >= min_valid_epoch);
    while *media_open {
        match media_rx.try_recv() {
            Ok(frame) => {
                if frame.turn_epoch() >= min_valid_epoch {
                    pending_media.push_back(frame);
                }
            }
            Err(mpsc::error::TryRecvError::Empty) => break,
            Err(mpsc::error::TryRecvError::Disconnected) => {
                *media_open = false;
                break;
            }
        }
    }
}

pub(crate) async fn send_media_with_flush_preempt(
    media_tx: &mpsc::Sender<MediaFrame>,
    flush_signal: &FlushSignal,
    frame: MediaFrame,
) -> bool {
    let frame_epoch = frame.turn_epoch();
    loop {
        let flush_notified = flush_signal.notified();
        tokio::pin!(flush_notified);
        flush_notified.as_mut().enable();
        if flush_signal.pending_epoch() > frame_epoch {
            return true;
        }
        tokio::select! {
            biased;
            _ = &mut flush_notified => continue,
            permit = media_tx.reserve() => {
                match permit {
                    Ok(permit) => {
                        if flush_signal.pending_epoch() <= frame_epoch {
                            permit.send(frame);
                        }
                        return true;
                    }
                    Err(_) => return false,
                }
            }
        }
    }
}

/// Phiên định tuyến âm thanh đang gắn với một kết nối Cốc đã xác thực.
pub(crate) struct CupAudioSession {
    device_id: String,
    session_id: u64,
    coordinator: Arc<VoiceCoordinator>,
    mic_tx: mpsc::Sender<(u32, Vec<f32>)>,
    ctrl_tx: mpsc::Sender<CtrlFrame>,
    client_flush_pending: Arc<AtomicBool>,
    dropped_mic_chunks: Arc<AtomicU64>,
    last_backpressure_at: Option<Instant>,
    media_worker: JoinHandle<()>,
    mic_worker: JoinHandle<()>,
    state_worker: JoinHandle<()>,
    _route_lease: VoiceRouteLease,
}

impl CupAudioSession {
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn start(
        app_state: Arc<AppState>,
        device_id: String,
        session_id: u64,
        hello_capabilities: &[String],
        route_lease: VoiceRouteLease,
        ctrl_tx: mpsc::Sender<CtrlFrame>,
        media_tx: mpsc::Sender<MediaFrame>,
        flush_signal: Arc<FlushSignal>,
        dropped_mic_chunks: Arc<AtomicU64>,
        #[cfg(any(test, feature = "test-voice-hooks"))] test_hooks: Option<
            crate::webrtc::pipeline::TestVoiceHooks,
        >,
        #[cfg(any(test, feature = "test-voice-hooks"))] test_mic_delay: Option<Duration>,
        #[cfg(any(test, feature = "test-voice-hooks"))] test_default_aec_on: bool,
    ) -> Self {
        let hardware_aec = hello_capabilities.iter().any(|cap| cap == "hardware_aec");
        #[allow(unused_mut)]
        let mut options = VoiceSessionOptions::cup(hardware_aec);
        #[cfg(any(test, feature = "test-voice-hooks"))]
        if !hardware_aec && test_default_aec_on {
            options.aec_override = Some(true);
        }

        let client_flush_pending = Arc::new(AtomicBool::new(false));
        let sink_flush_flag = Arc::clone(&client_flush_pending);
        let flush_trigger = Arc::clone(&flush_signal);
        let (cup_event_tx, mut cup_event_rx) =
            mpsc::channel::<VoiceIpcEvent>(CUP_EVENT_CHANNEL_CAPACITY);
        let on_flush: Arc<dyn Fn(u32) + Send + Sync> = Arc::new(move |seq_id| {
            let reason = if sink_flush_flag.swap(false, Ordering::SeqCst) {
                FlushReason::UserStop
            } else {
                FlushReason::BargeIn
            };
            flush_trigger.trigger(seq_id, reason);
        });
        let async_sink = VoiceAsyncMediaSink {
            media_tx: cup_event_tx,
            on_flush,
        };

        let conversation_id = format!("cup-{device_id}");
        #[cfg(any(test, feature = "test-voice-hooks"))]
        let coordinator = match test_hooks {
            Some(hooks) => Arc::new(
                VoiceCoordinator::with_async_media_sink_and_test_hooks(
                    app_state,
                    conversation_id,
                    options,
                    async_sink,
                    hooks,
                )
                .await,
            ),
            None => Arc::new(
                VoiceCoordinator::with_async_media_sink(
                    app_state,
                    conversation_id,
                    options,
                    async_sink,
                )
                .await,
            ),
        };
        #[cfg(not(any(test, feature = "test-voice-hooks")))]
        let coordinator = Arc::new(
            VoiceCoordinator::with_async_media_sink(
                app_state,
                conversation_id,
                options,
                async_sink,
            )
            .await,
        );

        let worker_media_tx = media_tx;
        let worker_flush_signal = Arc::clone(&flush_signal);
        let media_worker = tokio::spawn(async move {
            while let Some(evt) = cup_event_rx.recv().await {
                match evt {
                    VoiceIpcEvent::Viseme {
                        turn_epoch,
                        base_seq_id,
                        visemes,
                    } => {
                        if let Some(viseme) =
                            ipc_viseme_to_body_link(turn_epoch, base_seq_id, &visemes)
                            && !send_media_with_flush_preempt(
                                &worker_media_tx,
                                &worker_flush_signal,
                                MediaFrame::Viseme(viseme),
                            )
                            .await
                        {
                            break;
                        }
                    }
                    VoiceIpcEvent::Speaker {
                        turn_epoch,
                        seq_id,
                        sample_rate,
                        samples,
                    } => {
                        if samples.is_empty() || sample_rate == 0 {
                            continue;
                        }
                        let i16_samples = pcm_f32_to_i16(&samples);
                        for chunk in i16_samples.chunks(MAX_SPEAKER_OUT_I16_SAMPLES) {
                            let msg = SpeakerOut {
                                turn_epoch,
                                // Bảo toàn đúng `seq_id` của lõi (`N23b`/`N23c`), tách khỏi `Envelope.seq_id`.
                                chunk_seq: seq_id,
                                sample_rate,
                                samples: chunk.to_vec(),
                            };
                            if !send_media_with_flush_preempt(
                                &worker_media_tx,
                                &worker_flush_signal,
                                MediaFrame::SpeakerOut(msg),
                            )
                            .await
                            {
                                return;
                            }
                        }
                    }
                    VoiceIpcEvent::Flush { .. } | VoiceIpcEvent::TextEvent { .. } => {}
                }
            }
        });

        let (mic_tx, mut mic_rx) = mpsc::channel::<(u32, Vec<f32>)>(MIC_CHANNEL_CAPACITY);
        let mic_coordinator = Arc::clone(&coordinator);
        let mic_device_id = device_id.clone();
        let mic_worker = tokio::spawn(async move {
            while let Some((seq_id, samples)) = mic_rx.recv().await {
                #[cfg(any(test, feature = "test-voice-hooks"))]
                if let Some(delay) = test_mic_delay {
                    tokio::time::sleep(delay).await;
                }
                if let Err(err) = mic_coordinator.ingest_mic_chunk(seq_id, samples).await {
                    warn!(
                        device_id = %mic_device_id,
                        session_id,
                        seq_id,
                        "lỗi xử lý khung MIC_IN của Cốc: {err}"
                    );
                }
            }
        });

        let state_coordinator = Arc::clone(&coordinator);
        let state_ctrl_tx = ctrl_tx.clone();
        let state_worker = tokio::spawn(async move {
            let mut rx = state_coordinator.subscribe_state_transitions();
            let mut last_sent = pipeline_state_to_brain_state(state_coordinator.state());
            loop {
                let next_state = match rx.recv().await {
                    Ok(s) => s,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        state_coordinator.state()
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                };
                let brain = pipeline_state_to_brain_state(next_state);
                if brain == last_sent {
                    continue;
                }
                last_sent = brain;
                let payload = StatePayload {
                    state: brain,
                    turn_epoch: state_coordinator.current_turn_epoch(),
                    detail: None,
                };
                if state_ctrl_tx.send(CtrlFrame::State(payload)).await.is_err() {
                    break;
                }
            }
        });

        Self {
            device_id,
            session_id,
            coordinator,
            mic_tx,
            ctrl_tx,
            client_flush_pending,
            dropped_mic_chunks,
            last_backpressure_at: None,
            media_worker,
            mic_worker,
            state_worker,
            _route_lease: route_lease,
        }
    }

    pub(crate) fn has_aec(&self) -> bool {
        self.coordinator.has_aec()
    }

    pub(crate) fn coordinator(&self) -> Arc<VoiceCoordinator> {
        Arc::clone(&self.coordinator)
    }

    /// Đẩy khung `MIC_IN` vào hàng đợi giới hạn 64 gói mà KHÔNG chặn luồng đọc TLS.
    pub(crate) fn on_mic_in(&mut self, env_seq_id: u32, mic: MicIn) {
        let samples = pcm_i16_to_f32(&mic.samples);
        match self.mic_tx.try_send((env_seq_id, samples)) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) => {
                let total_dropped = self.dropped_mic_chunks.fetch_add(1, Ordering::Relaxed) + 1;
                let now = Instant::now();
                let should_notify = self
                    .last_backpressure_at
                    .is_none_or(|prev| now.duration_since(prev) >= BACKPRESSURE_WARN_INTERVAL);
                if should_notify {
                    self.last_backpressure_at = Some(now);
                    warn!(
                        device_id = %self.device_id,
                        session_id = self.session_id,
                        dropped = total_dropped,
                        cap = MIC_CHANNEL_CAPACITY,
                        "kênh mic Body Link đầy; bỏ khung MIC_IN mới để giữ luồng điều khiển"
                    );
                    let _ = self.ctrl_tx.try_send(CtrlFrame::Error(ErrorPayload {
                        code: ErrorCode::ErrBackpressure,
                        message: "kênh âm thanh micro đang quá tải; một số gói mới nhất đã bị bỏ"
                            .to_string(),
                        fatal: false,
                        ref_seq_id: Some(env_seq_id),
                    }));
                }
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                debug!(
                    device_id = %self.device_id,
                    session_id = self.session_id,
                    "mic worker đã đóng khi nhận MIC_IN"
                );
            }
        }
    }

    pub(crate) fn on_ack_playing(&self, ack: liva_body_link::AckPlaying) {
        if let Err(err) = self
            .coordinator
            .ack_playing(ack.turn_epoch, ack.played_seq_id)
        {
            debug!(
                device_id = %self.device_id,
                session_id = self.session_id,
                turn_epoch = ack.turn_epoch,
                played_seq_id = ack.played_seq_id,
                "không thể xếp hàng ACK_PLAYING: {err}"
            );
        }
    }

    pub(crate) fn on_client_flush(&self, _flush: Flush) {
        self.client_flush_pending.store(true, Ordering::SeqCst);
        if let Err(err) = self.coordinator.interrupt() {
            debug!(
                device_id = %self.device_id,
                session_id = self.session_id,
                "không thể xếp hàng interrupt từ FLUSH của Cốc: {err}"
            );
        }
    }
}

impl Drop for CupAudioSession {
    fn drop(&mut self) {
        self.coordinator.unsubscribe();
        self.media_worker.abort();
        self.mic_worker.abort();
        self.state_worker.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use liva_body_link::{pcm_f32_to_i16, pcm_i16_to_f32};

    #[test]
    fn voice_route_lease_restores_desktop_and_does_not_clobber_superseding_session() {
        let ctrl = Arc::new(VoiceRouteController::new());
        assert_eq!(ctrl.current(), ActiveVoiceRoute::Desktop);
        assert!(!ctrl.is_cup_active());

        let lease1 = ctrl.acquire_cup("cup-a".to_string(), 1);
        assert_eq!(
            ctrl.current(),
            ActiveVoiceRoute::Cup {
                device_id: "cup-a".to_string(),
                session_id: 1
            }
        );
        assert!(ctrl.is_cup_active());

        // Phiên 2 thay thế phiên 1 trước khi lease1 drop: drop lease1 không được đẩy về Desktop.
        let lease2 = ctrl.acquire_cup("cup-a".to_string(), 2);
        drop(lease1);
        assert_eq!(
            ctrl.current(),
            ActiveVoiceRoute::Cup {
                device_id: "cup-a".to_string(),
                session_id: 2
            }
        );

        drop(lease2);
        assert_eq!(ctrl.current(), ActiveVoiceRoute::Desktop);
        assert!(!ctrl.is_cup_active());
    }

    #[test]
    fn viseme_normalization_guarantees_valid_monotonic_timeline_starting_at_zero() {
        let non_zero_start = serde_json::json!([
            {"v": "aa", "t_ms": 25},
            {"v": "ee", "t_ms": 25},
            {"v": "ih", "t_ms": 10},
            {"v": "unknown_tag", "t_ms": 60}
        ]);
        let viseme =
            ipc_viseme_to_body_link(9, 4, &non_zero_start).expect("valid normalized viseme");
        assert_eq!(viseme.turn_epoch, 9);
        assert_eq!(viseme.base_seq_id, 4);
        assert_eq!(
            viseme.visemes,
            vec![
                VisemeCue {
                    v: VisemeKind::Nil,
                    t_ms: 0
                },
                VisemeCue {
                    v: VisemeKind::Ee,
                    t_ms: 25
                },
                VisemeCue {
                    v: VisemeKind::Nil,
                    t_ms: 60
                },
            ]
        );
        assert!(viseme.validate().is_ok());

        // Negative control: mảng rỗng hoặc thiếu trường hợp lệ -> None.
        assert!(ipc_viseme_to_body_link(1, 0, &serde_json::json!([])).is_none());
        assert!(ipc_viseme_to_body_link(1, 0, &serde_json::json!([{"v": "aa"}])).is_none());
    }

    #[test]
    fn pcm_conversion_handles_extremes_and_non_finite_values() {
        let f32_samples = [-1.5, -1.0, 0.0, f32::NAN, f32::INFINITY, 1.0, 1.5];
        let i16_samples = pcm_f32_to_i16(&f32_samples);
        assert_eq!(i16_samples, vec![-32768, -32768, 0, 0, 0, 32767, 32767]);

        let back = pcm_i16_to_f32(&[-32768, 0, 32767]);
        assert!((back[0] + 1.0).abs() < 1e-5);
        assert_eq!(back[1], 0.0);
        assert!(back[2] > 0.999 && back[2] <= 1.0);
    }

    #[test]
    fn pipeline_state_maps_cleanly_to_brain_state() {
        assert_eq!(
            pipeline_state_to_brain_state(PipelineState::Idle),
            BrainState::Idle
        );
        assert_eq!(
            pipeline_state_to_brain_state(PipelineState::VadStart),
            BrainState::Listening
        );
        assert_eq!(
            pipeline_state_to_brain_state(PipelineState::VadEnd),
            BrainState::Listening
        );
        assert_eq!(
            pipeline_state_to_brain_state(PipelineState::SttProcessing),
            BrainState::Thinking
        );
        assert_eq!(
            pipeline_state_to_brain_state(PipelineState::LlmGenerating),
            BrainState::Thinking
        );
        assert_eq!(
            pipeline_state_to_brain_state(PipelineState::TtsSpeaking),
            BrainState::Speaking
        );
        assert_eq!(
            pipeline_state_to_brain_state(PipelineState::Interrupted),
            BrainState::Interrupted
        );
    }

    #[tokio::test]
    async fn flush_signal_delivers_flush_and_purges_stale_media_even_when_ctrl_queue_full() {
        use bytes::BytesMut;
        use liva_body_link::decode_envelope;
        use tokio::io::AsyncReadExt;

        let (writer_side, mut reader_side) = tokio::io::duplex(64 * 1024);
        let writer = CupSessionWriter::spawn(
            writer_side,
            1,
            Duration::from_secs(2),
            Duration::from_millis(500),
        );

        // Nạp đầy 100% kênh ctrl_tx (32 chỗ): không còn chỗ cho CtrlFrame thường.
        for i in 0..CTRL_CHANNEL_CAPACITY {
            writer
                .ctrl_tx
                .try_send(CtrlFrame::State(StatePayload {
                    state: BrainState::Thinking,
                    turn_epoch: 1,
                    detail: Some(format!("fill-{i}")),
                }))
                .expect("ctrl_tx capacity");
        }
        assert!(matches!(
            writer.ctrl_tx.try_send(CtrlFrame::Pong(HeartbeatPacket {
                nonce: 1,
                timestamp_ms: 1,
            })),
            Err(mpsc::error::TrySendError::Full(_))
        ));

        // Đẩy xen kẽ gói audio epoch cũ (1) và epoch mới (2) mà không yield trước trigger.
        writer
            .media_tx
            .try_send(MediaFrame::SpeakerOut(SpeakerOut {
                turn_epoch: 1,
                chunk_seq: 10,
                sample_rate: 24_000,
                samples: vec![1; 16],
            }))
            .expect("queue stale epoch 1 frame");
        writer
            .media_tx
            .try_send(MediaFrame::SpeakerOut(SpeakerOut {
                turn_epoch: 2,
                chunk_seq: 0,
                sample_rate: 24_000,
                samples: vec![2; 16],
            }))
            .expect("queue fresh epoch 2 frame");

        // Kích FlushSignal ở epoch 2 dù ctrl_tx đang đầy 100%.
        writer.flush_signal.trigger(2, FlushReason::BargeIn);

        // Đọc luồng trước khi gọi shutdown() vì CtrlFrame::Shutdown ưu tiên cao hơn pending_media.
        let mut buf = BytesMut::new();
        let mut frames = Vec::new();
        let mut tmp = [0u8; 4096];
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut saw_epoch2_speaker = false;
        while !saw_epoch2_speaker {
            assert!(
                Instant::now() < deadline,
                "timeout waiting Flush + epoch-2 SpeakerOut; seen={frames:?}"
            );
            let n = tokio::time::timeout(Duration::from_millis(500), reader_side.read(&mut tmp))
                .await
                .expect("read flush stream")
                .expect("duplex read");
            assert!(n > 0, "unexpected EOF before epoch-2 SpeakerOut");
            buf.extend_from_slice(&tmp[..n]);
            while let Some(env) = decode_envelope(&mut buf).unwrap() {
                if matches!(
                    env.message,
                    BodyLinkMessage::SpeakerOut(ref s) if s.turn_epoch == 2 && s.chunk_seq == 0
                ) {
                    saw_epoch2_speaker = true;
                }
                frames.push(env.message);
            }
        }
        writer.shutdown().await;

        // Flush phải đi ra ĐẦU TIÊN trước cả 32 gói State đang kẹt trong ctrl_tx!
        assert!(
            matches!(
                frames.first(),
                Some(BodyLinkMessage::Flush(Flush {
                    min_turn_epoch: 2,
                    reason: FlushReason::BargeIn,
                }))
            ),
            "expected Flush first, got {:?}",
            frames.first()
        );

        let speaker_epochs: Vec<(u32, u32)> = frames
            .iter()
            .filter_map(|m| match m {
                BodyLinkMessage::SpeakerOut(s) => Some((s.turn_epoch, s.chunk_seq)),
                _ => None,
            })
            .collect();
        assert_eq!(speaker_epochs, vec![(2, 0)]);
    }

    #[tokio::test]
    async fn slow_reader_backpressure_delivers_all_speaker_frames_without_drop() {
        use bytes::BytesMut;
        use liva_body_link::decode_envelope;
        use tokio::io::AsyncReadExt;

        // Duplex nhỏ (256 byte) buộc write_all + flush chịu backpressure thật từ reader chậm.
        let (writer_side, mut reader_side) = tokio::io::duplex(256);
        let writer = CupSessionWriter::spawn(
            writer_side,
            1,
            Duration::from_secs(2),
            Duration::from_millis(500),
        );

        let total_frames = 200u32;
        let reader_task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            let mut buf = BytesMut::new();
            let mut seqs = Vec::new();
            let mut chunk = [0u8; 256];
            while seqs.len() < total_frames as usize {
                let n = reader_side.read(&mut chunk).await.unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                while let Some(env) = decode_envelope(&mut buf).unwrap() {
                    if let BodyLinkMessage::SpeakerOut(s) = env.message {
                        seqs.push(s.chunk_seq);
                    }
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            seqs
        });

        // Gửi 200 gói SPEAKER_OUT (> MEDIA_CHANNEL_CAPACITY = 128) bằng async send có backpressure.
        for seq in 0..total_frames {
            writer
                .media_tx
                .send(MediaFrame::SpeakerOut(SpeakerOut {
                    turn_epoch: 1,
                    chunk_seq: seq,
                    sample_rate: 24_000,
                    samples: vec![0; 120],
                }))
                .await
                .expect("send speaker frame");
        }

        let seqs = reader_task.await.unwrap();
        writer.shutdown().await;
        let expected: Vec<u32> = (0..total_frames).collect();
        assert_eq!(seqs, expected);
    }
}
