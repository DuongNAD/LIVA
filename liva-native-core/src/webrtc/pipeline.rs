use crate::AppState;
use crate::agent::graph::SpokenTracker;
use crate::webrtc::frame::{OP_FLUSH, VoiceFrame, speaker_frames};
use crate::webrtc::session::{SessionAec, VoiceSessionAudio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tracing::{error, info, warn};

/// Một mốc thời gian của lượt thoại (VC-4), phát đúng **MỘT lần** mỗi lượt dưới
/// dạng sự kiện `tracing` có cấu trúc:
///
/// ```text
/// Voice turn milestone turn_epoch=7 milestone="first_token" elapsed_ms=412
/// ```
///
/// Chỉ `tracing`, không bảng DB. Không log transcript hay audio. Chi phí chỉ là
/// `Instant::elapsed()` — không khoá, không cấp phát. Bộ gom số:
/// `scripts/voice-turn-latency.mjs`.
///
/// Cố ý KHÔNG `Clone`/`Copy`: bất biến "phát đúng một lần" sống trên **một**
/// giá trị. Cho phép sao chép là tự mở đường cho một bản sao phát lại mốc.
pub(crate) struct TurnMilestone {
    /// `(turn_epoch, Instant)` — gốc thời gian của lượt, lấy lúc vào
    /// `handle_vad_end`. `None` trên đường **không có gốc lượt**
    /// (`handle_speak_text`) — khi đó `fire` không phát gì.
    origin: Option<(u64, Instant)>,
    fired: bool,
}

impl TurnMilestone {
    /// Cho đường không đo theo gốc lượt — `fire` sẽ không bao giờ phát.
    pub(crate) fn none() -> Self {
        Self {
            origin: None,
            fired: false,
        }
    }

    /// Cho một lượt thật: epoch phải là giá trị **SAU** `cancel_active_operations()`
    /// (hàm đó `session_id += 1`; ghép sai epoch thì bộ gom số loại sạch cả lượt
    /// mà không báo lỗi).
    pub(crate) fn at_turn(epoch: u64, t0: Instant) -> Self {
        Self {
            origin: Some((epoch, t0)),
            fired: false,
        }
    }

    /// Từ gốc lượt đã lọc theo epoch (`None` = đường không đo).
    pub(crate) fn from_origin(origin: Option<(u64, Instant)>) -> Self {
        Self {
            origin,
            fired: false,
        }
    }

    /// Phát mốc nếu chưa phát và có gốc lượt. Trả `true` nếu lần này phát —
    /// để unit test khẳng định hành vi "đúng một lần" mà không cần bắt log.
    pub(crate) fn fire(&mut self, name: &'static str) -> bool {
        if self.fired {
            return false;
        }
        self.fired = true;
        match self.origin {
            Some((epoch, t0)) => {
                info!(
                    turn_epoch = epoch,
                    milestone = name,
                    elapsed_ms = t0.elapsed().as_millis() as u64,
                    "Voice turn milestone"
                );
                true
            }
            None => false,
        }
    }
}

fn push_tts_token(
    filter: &mut crate::tts::AvatarSpeechFilter,
    chunker: &mut crate::tts::TtsChunker,
    token: &str,
) -> Vec<String> {
    let spoken = filter.push(token);
    if spoken.is_empty() {
        Vec::new()
    } else {
        chunker.push(&spoken)
    }
}

fn lipsync_phoneme_enabled() -> bool {
    crate::tts::viseme::lipsync_enabled_from(std::env::var("LIVA_LIPSYNC").ok().as_deref())
}

#[derive(Clone)]
pub struct VoiceOutbound {
    speaker_tx: mpsc::Sender<VoiceFrame>,
    control_tx: mpsc::Sender<VoiceFrame>,
    text_event_tx: Option<mpsc::Sender<String>>,
    speaker_backpressure_timeout: Option<Duration>,
}

impl VoiceOutbound {
    pub fn new(speaker_tx: mpsc::Sender<VoiceFrame>, control_tx: mpsc::Sender<VoiceFrame>) -> Self {
        Self {
            speaker_tx,
            control_tx,
            text_event_tx: None,
            speaker_backpressure_timeout: None,
        }
    }

    pub fn with_text_events(mut self, text_event_tx: mpsc::Sender<String>) -> Self {
        self.text_event_tx = Some(text_event_tx);
        self
    }

    /// Bật chờ có hạn khi hàng đợi loa đầy (dùng cho Cốc đọc chậm qua LAN).
    pub fn with_speaker_backpressure_timeout(mut self, timeout: Duration) -> Self {
        self.speaker_backpressure_timeout = Some(timeout);
        self
    }

    /// Fail fast on backpressure (or wait boundedly when configured) and check cancellation around the enqueue side effect.
    fn blocking_send_speaker_if_current(
        &self,
        active_session_id: &std::sync::atomic::AtomicU64,
        session_id: u64,
        frame: VoiceFrame,
    ) -> Result<(), String> {
        if active_session_id.load(std::sync::atomic::Ordering::SeqCst) != session_id {
            return Err("Session cancelled before speaker enqueue".to_string());
        }
        let permit = match self.speaker_tx.try_reserve() {
            Ok(permit) => permit,
            Err(mpsc::error::TrySendError::Closed(_)) => {
                return Err("Speaker output channel closed".to_string());
            }
            Err(mpsc::error::TrySendError::Full(_)) => {
                let Some(max_wait) = self.speaker_backpressure_timeout else {
                    return Err("Speaker output queue full; aborting real-time turn".to_string());
                };
                let deadline = Instant::now() + max_wait;
                loop {
                    if active_session_id.load(std::sync::atomic::Ordering::SeqCst) != session_id {
                        return Err("Session cancelled while waiting for speaker queue".to_string());
                    }
                    if Instant::now() >= deadline {
                        return Err(
                            "Speaker output queue full (backpressure timeout); aborting turn"
                                .to_string(),
                        );
                    }
                    std::thread::sleep(Duration::from_millis(5));
                    match self.speaker_tx.try_reserve() {
                        Ok(permit) => break permit,
                        Err(mpsc::error::TrySendError::Full(_)) => continue,
                        Err(mpsc::error::TrySendError::Closed(_)) => {
                            return Err("Speaker output channel closed".to_string());
                        }
                    }
                }
            }
        };
        if active_session_id.load(std::sync::atomic::Ordering::SeqCst) != session_id {
            return Err("Session cancelled before speaker enqueue".to_string());
        }
        permit.send(frame);
        Ok(())
    }

    async fn send_control(&self, frame: VoiceFrame) -> Result<(), String> {
        self.control_tx
            .send(frame)
            .await
            .map_err(|_| "Voice control channel closed".to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipelineState {
    Idle,
    VadStart,
    VadEnd,
    SttProcessing,
    LlmGenerating,
    TtsSpeaking,
    Interrupted,
}

#[derive(Debug)]
pub enum PipelineEvent {
    VadStart,
    /// Đoạn nói đã đủ số khung có tiếng nói (ngưỡng ngắt lời, N24).
    SpeechSustained,
    VadEnd(Vec<f32>),           // Raw audio samples
    AudioChunk(Vec<f32>),       // Streaming audio chunk during speech
    SpeculativePrefill(String), // Speculative prompt prefill at the speculative silence mark (default 4 frames = 128 ms)
    Interrupted,
    SpeakText(String),
    ResetDsp,
    /// Client báo đã phát xong gói `seq_id` của lượt `turn_epoch` (N23b).
    AckPlaying {
        turn_epoch: u32,
        seq_id: u32,
    },
    SttCompleted {
        session_id: u64,
        result: Result<Option<String>, String>,
    },
    /// R5-2: bản chép của đoạn ngắn đã kết thúc lúc `TtsSpeaking`.
    StopCheckCompleted {
        session_id: u64,
        result: Result<Option<String>, String>,
    },
    TtsSpeaking {
        session_id: u64,
    },
    LlmCompleted {
        session_id: u64,
        result: Result<(), String>,
    },
    TtsCompleted {
        session_id: u64,
        result: Result<(), String>,
    },
}

#[cfg(any(test, feature = "test-voice-hooks"))]
#[derive(Clone, Debug)]
pub struct TestTtsAudio {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub phonemes: Option<String>,
}

#[cfg(any(test, feature = "test-voice-hooks"))]
pub type TestSttHook = Arc<dyn Fn(&[f32]) -> Result<Option<String>, String> + Send + Sync>;

#[cfg(any(test, feature = "test-voice-hooks"))]
pub type TestLlmHook = Arc<dyn Fn(&str) -> Result<Vec<String>, String> + Send + Sync>;

#[cfg(any(test, feature = "test-voice-hooks"))]
pub type TestTtsHook = Arc<dyn Fn(&str) -> Result<TestTtsAudio, String> + Send + Sync>;

#[cfg(any(test, feature = "test-voice-hooks"))]
pub type TestAckHook = Arc<dyn Fn(u32, u32, bool, Option<String>) + Send + Sync>;

#[cfg(any(test, feature = "test-voice-hooks"))]
#[derive(Clone, Default)]
pub struct TestVoiceHooks {
    pub vad: Option<crate::webrtc::session::TestVadHook>,
    pub stt: Option<TestSttHook>,
    pub llm: Option<TestLlmHook>,
    pub tts: Option<TestTtsHook>,
    pub on_ack_playing: Option<TestAckHook>,
    pub tts_chunk_delay: Option<std::time::Duration>,
}

#[derive(Clone)]
pub struct WebRTCPipelineHandle {
    pub event_tx: mpsc::Sender<PipelineEvent>,
    pub state_rx: watch::Receiver<PipelineState>,
    state_events_tx: tokio::sync::broadcast::Sender<PipelineState>,
    active_session_id: Arc<std::sync::atomic::AtomicU64>,
}

impl WebRTCPipelineHandle {
    pub fn state(&self) -> PipelineState {
        *self.state_rx.borrow()
    }

    pub fn subscribe_state(&self) -> watch::Receiver<PipelineState> {
        self.state_rx.clone()
    }

    /// Đăng ký nhận tuần tự từng chuyển trạng thái (không gộp như `watch`, tránh mất `TtsSpeaking` khi câu ngắn).
    pub fn subscribe_state_transitions(&self) -> tokio::sync::broadcast::Receiver<PipelineState> {
        self.state_events_tx.subscribe()
    }

    pub fn current_turn_epoch(&self) -> u32 {
        self.active_session_id
            .load(std::sync::atomic::Ordering::SeqCst) as u32
    }

    pub fn on_vad_start(&self) -> Result<(), String> {
        self.event_tx
            .try_send(PipelineEvent::VadStart)
            .map_err(|e| format!("Failed to queue VadStart: {}", e))
    }

    /// Đoạn nói đã đủ thời lượng tiếng nói (N24): nếu `VadStart` đang chờ ở
    /// `TtsSpeaking` thì giờ mới thành ngắt lời.
    pub fn on_speech_sustained(&self) -> Result<(), String> {
        self.event_tx
            .try_send(PipelineEvent::SpeechSustained)
            .map_err(|e| format!("Failed to queue SpeechSustained: {}", e))
    }

    /// Client xác nhận đã phát xong gói `seq_id` của lượt `turn_epoch` (epoch
    /// nằm trong payload `OP_SPEAKER_OUT`). Ack của lượt cũ bị actor bỏ, vì
    /// `seq_id` đánh số lại từ 0 ở mỗi lượt (N23b).
    pub fn on_ack_playing(&self, turn_epoch: u32, seq_id: u32) -> Result<(), String> {
        self.event_tx
            .try_send(PipelineEvent::AckPlaying { turn_epoch, seq_id })
            .map_err(|e| format!("Failed to queue AckPlaying: {}", e))
    }

    pub fn on_audio_chunk(&self, chunk: Vec<f32>) -> Result<(), String> {
        self.event_tx
            .try_send(PipelineEvent::AudioChunk(chunk))
            .map_err(|e| format!("Failed to queue AudioChunk: {}", e))
    }

    pub fn on_speculative_prefill(&self, prompt: String) -> Result<(), String> {
        self.event_tx
            .try_send(PipelineEvent::SpeculativePrefill(prompt))
            .map_err(|e| format!("Failed to queue SpeculativePrefill: {}", e))
    }

    pub fn on_vad_end(&self, audio_data: Vec<f32>) -> Result<(), String> {
        self.event_tx
            .try_send(PipelineEvent::VadEnd(audio_data))
            .map_err(|e| format!("Failed to queue VadEnd: {}", e))
    }

    pub fn on_interrupted(&self) -> Result<(), String> {
        self.event_tx
            .try_send(PipelineEvent::Interrupted)
            .map_err(|e| format!("Failed to queue Interrupted: {}", e))
    }

    pub fn speak_text(&self, text: String) -> Result<(), String> {
        if text.trim().is_empty() {
            return Err("Không thể phát câu TTS rỗng".to_string());
        }
        self.event_tx
            .try_send(PipelineEvent::SpeakText(text))
            .map_err(|e| format!("Failed to queue SpeakText: {e}"))
    }

    pub fn reset_dsp(&self) -> Result<(), String> {
        self.event_tx
            .try_send(PipelineEvent::ResetDsp)
            .map_err(|e| format!("Failed to queue ResetDsp: {e}"))
    }
}

pub struct WebRTCActor {
    state: PipelineState,
    /// Token huỷ tác vụ cũ khi barge-in. TĂNG mỗi lượt VAD (xem
    /// `cancel_active_operations`) nên KHÔNG được dùng làm khoá bộ nhớ.
    session_id: u64,
    /// Khoá checkpoint hội thoại — ổn định suốt vòng đời một kết nối.
    /// Tách khỏi `session_id` vì hai thứ này có vòng đời trái ngược nhau:
    /// dùng nhầm `session_id` thì `load_checkpoint` luôn trả `None` và trợ lý
    /// mất sạch trí nhớ đa lượt.
    conversation_id: String,
    active_session_id: Arc<std::sync::atomic::AtomicU64>,
    event_rx: mpsc::Receiver<PipelineEvent>,
    event_tx: mpsc::Sender<PipelineEvent>,
    state_tx: watch::Sender<PipelineState>,
    state_events_tx: tokio::sync::broadcast::Sender<PipelineState>,

    // Background task handles
    stt_handle: Option<JoinHandle<()>>,
    llm_handle: Option<JoinHandle<()>>,
    tts_handle: Option<JoinHandle<()>>,

    state_shared: Arc<AppState>,
    outgoing: VoiceOutbound,
    session_aec: SessionAec,
    voice_session: Option<VoiceSessionAudio>,
    speculative_prompt: Option<String>,
    /// N25: cờ huỷ + bản tạm của prefill trước đang chạy.
    ahead: super::prefill_ahead::AheadScheduler,

    /// Gốc thời gian của lượt đang đo: `(turn_epoch, Instant)` lúc vào
    /// `handle_vad_end`. `None` khi chưa có lượt nào kể từ mở kết nối.
    turn_origin: Option<(u64, Instant)>,
    /// Mốc `stt_done` của lượt đang đo — phát đúng một lần.
    ms_stt_done: TurnMilestone,

    /// Ngưỡng thời lượng tiếng nói (ms) trước khi `SpeechStart` lúc `TtsSpeaking`
    /// thành ngắt lời (N24). `ZERO` = tắt ngưỡng. Actor chỉ dùng làm cờ bật/tắt
    /// và để ghi log; việc đếm khung có tiếng nằm ở `VadEngine`
    /// (`VadEvent::SpeechSustained`).
    barge_in_hold: std::time::Duration,
    /// `SpeechStart` đang chờ `SpeechSustained`: mốc thời gian + chunk đã nhận.
    pending_barge_in: Option<PendingBargeIn>,
    /// R5-2: STT cho đoạn ngắn lúc `TtsSpeaking`. `None` = dùng `AppState::stt`
    /// (`try_lock`, không chờ); test gắn bản giả qua `with_stop_stt_for_test`.
    stop_stt: Option<StopStt>,

    /// Bộ ghi mệnh đề đã gửi / đã được client xác nhận phát của lượt hiện tại
    /// (N23b). Mỗi lượt một bộ mới; đồ thị và luồng TTS giữ bản sao riêng.
    tracker: SpokenTracker,
    /// Tác vụ canh việc đồ thị của lượt bị huỷ chạy nốt móc phục hồi (ghi tin
    /// "đã nghe" vào checkpoint). Lượt sau đợi nó trước khi đọc checkpoint.
    draining_llm: Option<JoinHandle<()>>,
    #[cfg(any(test, feature = "test-voice-hooks"))]
    test_hooks: Option<TestVoiceHooks>,
}

/// STT đồng bộ cho đoạn ngắn (R5-2): mẫu → bản chép.
pub type StopStt = Arc<dyn Fn(&[f32]) -> Result<Option<String>, String> + Send + Sync>;

/// Prefill trước chờ khoá engine tối đa chừng này (≈ một khúc `n_ubatch` của lần
/// prefill trước đang bị huỷ); lượt thật giữ khoá thì bỏ, không giành.
const AHEAD_LOCK_WAIT: std::time::Duration = std::time::Duration::from_millis(400);
/// Thời gian tối đa đồ thị của lượt bị huỷ được chạy nốt trước khi bị `abort`.
/// Chọn tay, chưa đo: đồ thị tự thoát ở lần kiểm epoch kế tiếp. Chỉ áp dụng khi
/// người dùng đã nghe >= 1 mệnh đề; ack đến trễ sau khi huỷ bị bỏ nên kết quả
/// có xu hướng báo thiếu (an toàn) so với thực tế.
const LLM_DRAIN_GRACE: std::time::Duration = std::time::Duration::from_millis(1500);

/// Ghi mệnh đề vừa gửi các gói `[first_seq, next_seq)` vào `tracker` (N23b),
/// `seq_id` cuối là `next_seq - 1`; không gửi gói nào thì `None`. Gọi SAU khi
/// gửi hết gói của mệnh đề: mệnh đề bị huỷ giữa chừng thì không được ghi.
pub fn record_sent_clause(tracker: &SpokenTracker, text: &str, first_seq: u32, next_seq: u32) {
    let last = (next_seq != first_seq).then(|| next_seq.wrapping_sub(1));
    tracker.record_clause(text, last);
}

/// Đoạn nói bắt đầu lúc trợ lý đang nói, chưa đủ dài để huỷ câu trả lời.
struct PendingBargeIn {
    /// Lúc actor nhận `VadStart` (để đo độ trễ tới `OP_FLUSH`).
    started: Instant,
    chunks: Vec<Vec<f32>>,
}

impl WebRTCActor {
    /// `conversation_id` là khoá bộ nhớ hội thoại và phải GIỮ NGUYÊN suốt kết
    /// nối. Truyền lại cùng một giá trị ở lần kết nối sau thì trợ lý nhớ được
    /// hội thoại cũ.
    pub fn new(
        state_shared: Arc<AppState>,
        outgoing: VoiceOutbound,
        conversation_id: String,
        session_aec: SessionAec,
    ) -> (WebRTCPipelineHandle, Self) {
        let (event_tx, event_rx) = mpsc::channel(128);
        let (state_tx, state_rx) = watch::channel(PipelineState::Idle);
        let (state_events_tx, _) = tokio::sync::broadcast::channel(64);
        let active_session_id = Arc::new(std::sync::atomic::AtomicU64::new(0));

        let handle = WebRTCPipelineHandle {
            event_tx: event_tx.clone(),
            state_rx,
            state_events_tx: state_events_tx.clone(),
            active_session_id: Arc::clone(&active_session_id),
        };

        let actor = Self {
            state: PipelineState::Idle,
            session_id: 0,
            conversation_id,
            active_session_id,
            event_rx,
            event_tx,
            state_tx,
            state_events_tx,
            stt_handle: None,
            llm_handle: None,
            tts_handle: None,
            state_shared,
            outgoing,
            session_aec,
            voice_session: None,
            speculative_prompt: None,
            ahead: Default::default(),
            turn_origin: None,
            ms_stt_done: TurnMilestone::none(),
            barge_in_hold: crate::webrtc::vad::barge_in_min_duration(),
            pending_barge_in: None,
            stop_stt: None,
            tracker: SpokenTracker::new(),
            draining_llm: None,
            #[cfg(any(test, feature = "test-voice-hooks"))]
            test_hooks: None,
        };

        (handle, actor)
    }

    /// Đặt ngưỡng ngắt lời (ghi đè giá trị từ biến môi trường).
    pub fn with_barge_in_hold(mut self, hold: std::time::Duration) -> Self {
        self.barge_in_hold = hold;
        self
    }

    /// Chỉ dành cho test: thay STT của đoạn ngắn (R5-2) bằng bản giả.
    #[doc(hidden)]
    pub fn with_stop_stt_for_test(mut self, stt: StopStt) -> Self {
        self.stop_stt = Some(stt);
        self
    }

    /// Chỉ dành cho test: đặt bộ ghi của lượt hiện tại (test không có STT/TTS
    /// thật để điền nó qua đường production).
    #[doc(hidden)]
    pub fn with_tracker_for_test(mut self, tracker: SpokenTracker) -> Self {
        self.tracker = tracker;
        self
    }

    /// Chỉ dành cho test: đặt sẵn trạng thái (không có đường công khai nào đưa
    /// actor tới `TtsSpeaking` mà không có STT/LLM/TTS thật).
    ///
    /// Lưu ý: hàm `pub` + `#[doc(hidden)]` vì test tích hợp nằm ngoài crate nên
    /// không dùng được `cfg(test)`; không dùng trong code production.
    #[doc(hidden)]
    pub fn with_state_for_test(mut self, state: PipelineState) -> Self {
        self.state = state;
        let _ = self.state_tx.send(state);
        self
    }

    /// Attach connection-scoped DSP processors (VAD, GTCRN denoiser, AEC) to enable
    /// state reset on session/turn completion.
    pub fn with_voice_session(mut self, voice_session: VoiceSessionAudio) -> Self {
        self.voice_session = Some(voice_session);
        self
    }

    #[cfg(any(test, feature = "test-voice-hooks"))]
    #[doc(hidden)]
    pub fn with_test_hooks(mut self, hooks: TestVoiceHooks) -> Self {
        self.test_hooks = Some(hooks);
        self
    }

    /// Reset recurrent states across VAD, GTCRN Denoiser, AEC, and STT upon turn completion.
    pub fn reset_turn_dsp(&self) {
        if let Some(ref session) = self.voice_session {
            session.reset_dsp();
        } else if let Ok(mut guard) = self.session_aec.lock() {
            let Some(ref mut aec) = *guard else {
                return;
            };
            aec.reset();
        }
        if let Ok(mut stt) = self.state_shared.stt.try_lock() {
            stt.reset_stream();
        }
    }

    pub async fn run(mut self) {
        info!("WebRTCActor control loop started.");
        while let Some(event) = self.event_rx.recv().await {
            match event {
                PipelineEvent::VadStart => {
                    self.handle_vad_start().await;
                }
                PipelineEvent::SpeechSustained => {
                    self.handle_speech_sustained().await;
                }
                PipelineEvent::AudioChunk(chunk) => {
                    self.handle_audio_chunk(chunk).await;
                }
                PipelineEvent::VadEnd(audio_data) => {
                    self.handle_vad_end(audio_data).await;
                }
                PipelineEvent::SpeculativePrefill(prompt) => {
                    self.handle_speculative_prefill(prompt).await;
                }
                PipelineEvent::Interrupted => {
                    self.handle_interrupted().await;
                }
                PipelineEvent::SpeakText(text) => {
                    self.handle_speak_text(text).await;
                }
                PipelineEvent::ResetDsp => {
                    self.reset_turn_dsp();
                }
                PipelineEvent::AckPlaying { turn_epoch, seq_id } => {
                    let accepted = turn_epoch == self.session_id as u32;
                    if accepted {
                        self.tracker.mark_played(seq_id);
                    }
                    #[cfg(any(test, feature = "test-voice-hooks"))]
                    if let Some(cb) = self
                        .test_hooks
                        .as_ref()
                        .and_then(|h| h.on_ack_playing.as_ref())
                    {
                        let heard = self.tracker.heard_reply().and_then(|hr| {
                            hr.message
                                .get("content")
                                .and_then(|v| v.as_str())
                                .map(str::to_string)
                        });
                        cb(turn_epoch, seq_id, accepted, heard);
                    }
                }
                PipelineEvent::SttCompleted { session_id, result } => {
                    self.handle_stt_completed(session_id, result).await;
                }
                PipelineEvent::StopCheckCompleted { session_id, result } => {
                    self.handle_stop_check_completed(session_id, result).await;
                }
                PipelineEvent::TtsSpeaking { session_id } => {
                    self.handle_tts_speaking(session_id).await;
                }
                PipelineEvent::LlmCompleted { session_id, result } => {
                    self.handle_llm_completed(session_id, result).await;
                }
                PipelineEvent::TtsCompleted { session_id, result } => {
                    self.handle_tts_completed(session_id, result).await;
                }
            }
        }
        self.reset_turn_dsp();
        info!("WebRTCActor control loop stopped.");
    }

    fn transition_to(&mut self, new_state: PipelineState) {
        let old = self.state;
        self.state = new_state;
        let _ = self.state_tx.send(new_state);
        let _ = self.state_events_tx.send(new_state);
        info!("🔄 [State Transition] {:?} ➡️ {:?}", old, new_state);
    }

    async fn handle_vad_start(&mut self) {
        // Mốc này là lúc actor nhận sự kiện, không phải lúc VAD phát hiện:
        // các số `*_us` không tính độ trễ hàng đợi `try_send` lẫn độ trễ VAD.
        // Đánh đổi: đoạn nói ngắn hơn ngưỡng lúc đang nói (vd "dừng") bị bỏ.
        let t_start = Instant::now();
        if self.state == PipelineState::TtsSpeaking && !self.barge_in_hold.is_zero() {
            // Đang nói: chưa huỷ, chờ đoạn nói qua ngưỡng (N24).
            if self.pending_barge_in.is_none() {
                info!(
                    hold_ms = self.barge_in_hold.as_millis() as u64,
                    "🎙️ [VAD] Speech START while TTS speaking; waiting for barge-in threshold."
                );
                self.pending_barge_in = Some(PendingBargeIn {
                    started: t_start,
                    chunks: Vec::new(),
                });
            }
            return;
        }
        self.begin_speech(t_start).await;
    }

    /// VAD báo đoạn nói đã đủ thời lượng tiếng nói thật: coi là ngắt lời.
    /// Không có `VadStart` đang chờ (Idle/đã huỷ) thì bỏ qua.
    async fn handle_speech_sustained(&mut self) {
        if let Some(pending) = self.pending_barge_in.take() {
            self.begin_speech(pending.started).await;
            for buffered in pending.chunks {
                self.feed_stt_chunk(buffered);
            }
        }
    }

    /// Huỷ lượt cũ và vào `VadStart`. `t_start` là lúc nhận `SpeechStart`.
    /// Log tách `threshold_wait_us` (chờ ngưỡng) và `cancel_flush_us`
    /// (thời gian `cancel_active_operations`, gồm `OP_FLUSH`).
    async fn begin_speech(&mut self, t_start: Instant) {
        info!("🎙️ [VAD] Speech START detected.");
        let from_state = self.state;
        let t_cancel = Instant::now();
        let threshold_wait_us = t_cancel.duration_since(t_start).as_micros() as u64;
        self.ahead.cancel();
        self.cancel_active_operations().await;
        info!(
            threshold_wait_us,
            cancel_flush_us = t_cancel.elapsed().as_micros() as u64,
            speech_start_to_flush_us = t_start.elapsed().as_micros() as u64,
            from_state = ?from_state,
            turn_epoch = self.session_id,
            "Barge-in flush latency"
        );
        if let Ok(mut stt) = self.state_shared.stt.try_lock() {
            stt.reset_stream();
        }
        self.transition_to(PipelineState::VadStart);
    }

    async fn handle_audio_chunk(&mut self, chunk: Vec<f32>) {
        if chunk.is_empty() {
            return;
        }
        if let Some(mut pending) = self.pending_barge_in.take() {
            if self.state == PipelineState::TtsSpeaking {
                // Chưa đủ khung có tiếng: giữ chunk, chờ `SpeechSustained`.
                pending.chunks.push(chunk);
                self.pending_barge_in = Some(pending);
                return;
            }
            // TTS đã tự hết trong lúc chờ: đây là lượt nói thật.
            self.begin_speech(pending.started).await;
            for buffered in pending.chunks {
                self.feed_stt_chunk(buffered);
            }
        }
        if self.state != PipelineState::VadStart {
            return;
        }
        self.feed_stt_chunk(chunk);
    }

    fn feed_stt_chunk(&self, chunk: Vec<f32>) {
        let session_id = self.session_id;
        let state_shared = Arc::clone(&self.state_shared);
        let active_session_id_stt = Arc::clone(&self.active_session_id);

        tokio::task::spawn_blocking(move || {
            feed_live_stt(
                &state_shared.stt,
                &active_session_id_stt,
                session_id,
                &chunk,
            );
        });
    }

    async fn handle_speculative_prefill(&mut self, prompt: String) {
        if prompt.trim().is_empty() {
            return;
        }
        info!(
            chars = prompt.chars().count(),
            "🔮 [SpeculativePrefill] Received early prompt (partial STT)"
        );
        // N25: prefill trước (không sinh). Tắt mặc định — xem `prefill_ahead`.
        let decision = super::prefill_ahead::decide(
            super::prefill_ahead::enabled(),
            self.state == PipelineState::VadStart,
            self.draining_llm.is_some(),
            &prompt,
            self.ahead.last_started(),
        );
        if decision == super::prefill_ahead::AheadDecision::Start {
            // Bản tạm mới: huỷ lần cũ (dừng trong một khúc `n_ubatch`), làm lại.
            let cancel = self.ahead.begin(&prompt);
            self.spawn_prefill_ahead(prompt.clone(), cancel);
        }
        self.speculative_prompt = Some(prompt);
    }

    /// Prefill trước trên luồng blocking. Không bao giờ chờ khoá engine
    /// (`try_lock`) và chỉ giữ nó tới khi cờ huỷ bật + tối đa một khúc `n_ubatch`.
    fn spawn_prefill_ahead(&self, partial: String, cancel: Arc<std::sync::atomic::AtomicBool>) {
        let session_id = self.session_id;
        let state_shared = Arc::clone(&self.state_shared);
        let active = Arc::clone(&self.active_session_id);
        let conversation_id = if self.conversation_id.trim().is_empty() {
            "default".to_string()
        } else {
            self.conversation_id.clone()
        };
        tokio::spawn(async move {
            let checkpointer = crate::agent::memory::SqliteCheckpointer::new(
                Arc::new(state_shared.db.clone()),
                state_shared.crypto.clone(),
            );
            let loaded = match checkpointer.load_checkpoint(&conversation_id).await {
                Ok(Some(st)) => Some(st.messages),
                _ => None,
            };
            let messages = super::prefill_ahead::voice_turn_messages(loaded, &partial);
            let chat_messages = crate::llm::chat_messages_from_state(&messages);
            let _ = tokio::task::spawn_blocking(move || {
                let should_cancel = || {
                    cancel.load(std::sync::atomic::Ordering::SeqCst)
                        || active.load(std::sync::atomic::Ordering::SeqCst) != session_id
                };
                if should_cancel() {
                    return;
                }
                let Ok(router) = state_shared.llm.require_router() else {
                    return;
                };
                // Lần prefill trước bị huỷ có thể còn giữ khoá tới hết khúc đang
                // decode: chờ có giới hạn (thăm dò `try_lock`, không chặn), vẫn kiểm
                // cờ huỷ khi chờ. Lượt thật cũng giữ khoá thì hết hạn là bỏ.
                let deadline = std::time::Instant::now() + AHEAD_LOCK_WAIT;
                let mut llm = loop {
                    if let Ok(g) = router.try_lock() {
                        break g;
                    }
                    if should_cancel() {
                        return;
                    }
                    if std::time::Instant::now() >= deadline {
                        info!(prefill_ahead = "skip_engine_busy", "prefill_ahead");
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                };
                match llm.prefill_ahead_budgeted(&chat_messages, &should_cancel) {
                    Ok(r) => info!(
                        turn_epoch = session_id,
                        ahead_prefilled_tokens = r.prefilled_tokens,
                        ahead_prompt_tokens = r.prompt_tokens,
                        ahead_ms = r.elapsed_ms,
                        ahead_cancelled = r.cancelled,
                        "prefill_ahead"
                    ),
                    Err(e) => info!(prefill_ahead = "abort", error = %e, "prefill_ahead"),
                }
            })
            .await;
        });
    }

    async fn handle_vad_end(&mut self, audio_data: Vec<f32>) {
        // t0 của lượt là lúc VAD báo hết nói — lấy TRƯỚC khi huỷ. Còn epoch thì
        // PHẢI đọc SAU `cancel_active_operations()` vì hàm đó `session_id += 1`;
        // ghép t0 với epoch đọc trước khi huỷ thì mọi mốc sau lệch epoch và bị
        // bộ gom số loại sạch cả lượt — không lỗi, không cảnh báo (bẫy 1 VC-4).
        let turn_t0 = Instant::now();
        if audio_data.is_empty() {
            tracing::warn!("[WebRTCActor] Received empty audio_data in handle_vad_end, ignoring");
            self.pending_barge_in = None;
            return;
        }
        if let Some(pending) = self.pending_barge_in.take() {
            if self.state == PipelineState::TtsSpeaking {
                // Đoạn nói kết thúc mà chưa đủ khung có tiếng (không có
                // `SpeechSustained`): tiếng động ngắn, TTS chạy tiếp.
                info!(
                    since_start_ms = pending.started.elapsed().as_millis() as u64,
                    hold_ms = self.barge_in_hold.as_millis() as u64,
                    "🎙️ [VAD] Speech shorter than barge-in threshold; TTS continues."
                );
                self.spawn_stop_check(audio_data);
                return;
            }
        }
        info!("🎙️ [VAD] Speech END detected. Processing audio...");
        let session_id = self.cancel_active_operations().await;
        self.turn_origin = Some((session_id, turn_t0));
        self.ms_stt_done = TurnMilestone::at_turn(session_id, turn_t0);
        info!(
            turn_epoch = session_id,
            milestone = "vad_end",
            elapsed_ms = turn_t0.elapsed().as_millis() as u64,
            "Voice turn milestone"
        );
        self.transition_to(PipelineState::VadEnd);
        self.transition_to(PipelineState::SttProcessing);

        let state_shared = Arc::clone(&self.state_shared);
        let event_tx = self.event_tx.clone();
        let active_session_id_stt = Arc::clone(&self.active_session_id);
        #[cfg(any(test, feature = "test-voice-hooks"))]
        let test_stt = self.test_hooks.as_ref().and_then(|h| h.stt.clone());

        let handle = tokio::spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                if active_session_id_stt.load(std::sync::atomic::Ordering::SeqCst) != session_id {
                    return Err("STT cancelled before start".to_string());
                }
                #[cfg(any(test, feature = "test-voice-hooks"))]
                if let Some(hook) = test_stt {
                    return hook(&audio_data);
                }
                let mut manager = state_shared.stt.blocking_lock();
                if active_session_id_stt.load(std::sync::atomic::Ordering::SeqCst) != session_id {
                    return Err("STT cancelled post-lock".to_string());
                }
                manager.feed_full_utterance(&audio_data, true)
            })
            .await
            .map_err(|e| format!("STT task panicked: {}", e))
            .and_then(|r| r);

            let _ = event_tx
                .send(PipelineEvent::SttCompleted { session_id, result })
                .await;
        });

        self.stt_handle = Some(handle);
    }

    /// R5-2: một lần STT trên đoạn ngắn đã kết thúc lúc `TtsSpeaking` để biết có
    /// phải lệnh dừng không. Chỉ gọi từ nhánh "đoạn ngắn kết thúc"; không chạy
    /// lúc rảnh, không chạy trên khúc đang nói. STT bận (đang có lượt thật) thì bỏ.
    fn spawn_stop_check(&self, audio: Vec<f32>) {
        if audio.len() > super::stop_command::STOP_CHECK_MAX_SAMPLES {
            return;
        }
        let session_id = self.session_id;
        let event_tx = self.event_tx.clone();
        let injected = self.stop_stt.clone();
        let state_shared = Arc::clone(&self.state_shared);
        let active = Arc::clone(&self.active_session_id);
        tokio::spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                if active.load(std::sync::atomic::Ordering::SeqCst) != session_id {
                    return Err("stop-check cancelled".to_string());
                }
                if let Some(f) = injected {
                    return f(&audio);
                }
                let Ok(mut manager) = state_shared.stt.try_lock() else {
                    return Err("stop-check skipped: STT busy".to_string());
                };
                let r = manager.feed_full_utterance(&audio, true);
                manager.reset_stream();
                r
            })
            .await
            .map_err(|e| format!("stop-check task panicked: {}", e))
            .and_then(|r| r);
            let _ = event_tx
                .send(PipelineEvent::StopCheckCompleted { session_id, result })
                .await;
        });
    }

    async fn handle_stop_check_completed(
        &mut self,
        session_id: u64,
        result: Result<Option<String>, String>,
    ) {
        use super::stop_command::{StopCheck, classify, echoes_spoken};
        if session_id != self.session_id || self.state != PipelineState::TtsSpeaking {
            return;
        }
        let Ok(Some(text)) = result else {
            return;
        };
        if classify(&text) != StopCheck::Command {
            return;
        }
        let (clauses, _) = self.tracker.snapshot();
        let spoken: Vec<&str> = clauses.iter().map(|c| c.text.as_str()).collect();
        if echoes_spoken(&text, &spoken) {
            info!("[StopCommand] Transcript matches the clause being spoken; ignoring as echo.");
            return;
        }
        info!(
            chars = text.chars().count(),
            "🛑 [StopCommand] Short stop command while TTS speaking; interrupting."
        );
        self.handle_interrupted().await;
    }

    async fn handle_interrupted(&mut self) {
        info!("🎙️ [Pipeline] Interruption requested.");
        self.ahead.cancel();
        self.cancel_active_operations().await;
        self.reset_turn_dsp();
        self.transition_to(PipelineState::Interrupted);
        self.transition_to(PipelineState::Idle);
    }

    async fn handle_speak_text(&mut self, text: String) {
        self.ahead.cancel();
        self.cancel_active_operations().await;
        self.transition_to(PipelineState::LlmGenerating);

        let session_id = self.session_id;
        let (text_tx, text_rx) = mpsc::channel(1);
        if text_tx.send(text).await.is_err() {
            self.transition_to(PipelineState::Idle);
            return;
        }
        drop(text_tx);
        // Đường "nói thẳng một câu" KHÔNG có vad_end đứng trước → truyền
        // `None`: không phát mốc theo gốc lượt. Truyền gốc của một lượt cũ thì
        // đo được một con số vô nghĩa nhưng trông hợp lệ (bẫy 2 VC-4).
        self.tracker = SpokenTracker::new();
        self.spawn_tts_receiver(session_id, text_rx, None, self.tracker.clone());
    }

    async fn handle_stt_completed(
        &mut self,
        session_id: u64,
        result: Result<Option<String>, String>,
    ) {
        if session_id != self.session_id {
            warn!(
                "[STT] Discarding STT result for stale session {}",
                session_id
            );
            return;
        }

        // N25: bản cuối đã tới — lượt thật sắp cần khoá engine, prefill trước
        // dừng trong một khúc `n_ubatch` (mọi nhánh, kể cả STT rỗng/lỗi).
        let ahead_partial = self.ahead.last_started().map(str::to_string);
        self.ahead.cancel();
        if let (Some(p), Ok(Some(f))) = (&ahead_partial, &result) {
            let m = super::prefill_ahead::compare_partial_final(p, f);
            info!(
                turn_epoch = session_id,
                ahead_partial_is_prefix = m.partial_is_prefix,
                ahead_shared_chars = m.shared_chars,
                "prefill_ahead: so bản tạm với bản cuối"
            );
        }

        // Mốc `stt_done` — thời gian giải mã STT tính từ gốc lượt. Chỉ tới được
        // đây khi STT thuộc đúng lượt đang đo (phép kiểm epoch ở trên).
        self.ms_stt_done.fire("stt_done");

        match result {
            Ok(Some(text)) if !text.trim().is_empty() => {
                info!(chars = text.chars().count(), "🎙️ [Pipeline] Transcribed");
                self.transition_to(PipelineState::LlmGenerating);
                self.spawn_llm_and_tts(text).await;
            }
            Ok(_) => {
                info!("[STT] Completed empty transcript. Standing by.");
                self.reset_turn_dsp();
                self.transition_to(PipelineState::Idle);
            }
            Err(e) => {
                error!("[STT] Error: {}. Returning to Idle.", e);
                self.reset_turn_dsp();
                self.transition_to(PipelineState::Idle);
            }
        }
    }

    async fn spawn_llm_and_tts(&mut self, text: String) {
        let session_id = self.session_id;
        let conversation_id = if self.conversation_id.trim().is_empty() {
            "default".to_string()
        } else {
            self.conversation_id.clone()
        };
        let memory_scope =
            crate::agent::graph::ConversationMemoryScope::new("local", &conversation_id)
                .unwrap_or_else(|err| {
                    tracing::warn!(
                        conversation_id = %conversation_id,
                        error = %err,
                        "Invalid conversation scope, falling back to default"
                    );
                    crate::agent::graph::ConversationMemoryScope::default()
                });
        let event_tx = self.event_tx.clone();
        let state_clone = Arc::clone(&self.state_shared);
        let active_session_id_llm = Arc::clone(&self.active_session_id);
        let tool_event_tx = self.outgoing.text_event_tx.clone();

        let (llm_chunk_tx, llm_chunk_rx) = mpsc::channel::<String>(100);
        self.tracker = SpokenTracker::new();
        let tracker_graph = self.tracker.clone();
        let tracker_tts = self.tracker.clone();
        let draining = self.draining_llm.take();

        // Spawn LLM Task
        let state_llm = Arc::clone(&state_clone);
        let event_tx_llm = event_tx.clone();
        let active_session_id_llm_task = Arc::clone(&active_session_id_llm);
        #[cfg(any(test, feature = "test-voice-hooks"))]
        let test_llm = self.test_hooks.as_ref().and_then(|h| h.llm.clone());
        let llm_handle = tokio::spawn(async move {
            // Đợi đồ thị của lượt bị huỷ ghi xong tin "đã nghe" để lượt này
            // đọc checkpoint đã có nó.
            if let Some(d) = draining {
                let _ = d.await;
            }
            #[cfg(any(test, feature = "test-voice-hooks"))]
            if let Some(hook) = test_llm {
                let result = match hook(&text) {
                    Ok(chunks) => {
                        for chunk in chunks {
                            if active_session_id_llm_task.load(std::sync::atomic::Ordering::SeqCst)
                                != session_id
                            {
                                break;
                            }
                            if !chunk.is_empty() && llm_chunk_tx.send(chunk).await.is_err() {
                                break;
                            }
                        }
                        Ok(())
                    }
                    Err(e) => Err(e),
                };
                let _ = event_tx_llm
                    .send(PipelineEvent::LlmCompleted { session_id, result })
                    .await;
                return;
            }
            let checkpointer = Arc::new(crate::agent::memory::SqliteCheckpointer::new(
                Arc::new(state_llm.db.clone()),
                state_llm.crypto.clone(),
            ));
            // Khoá là conversation_id, KHÔNG phải session_id: session_id tăng ở
            // mỗi sự kiện VAD nên dùng nó thì không bao giờ đọc lại được gì.
            let thread_id = conversation_id;

            // Load existing checkpoint
            let loaded = checkpointer.load_checkpoint(&thread_id).await;
            let state = match loaded {
                Ok(Some(mut st)) => {
                    // Cùng hàm dựng tin với prefill trước (N25).
                    st.messages = super::prefill_ahead::voice_turn_messages(
                        Some(std::mem::take(&mut st.messages)),
                        &text,
                    );
                    st.current_node = "router".to_string();
                    st
                }
                _ => crate::agent::state::AgentState {
                    messages: super::prefill_ahead::voice_turn_messages(None, &text),
                    current_node: "router".to_string(),
                    context: std::collections::HashMap::new(),
                },
            };

            // Build and run the graph
            let mut graph = crate::agent::graph::build_pipeline_graph_with_tracker(
                Arc::clone(&state_llm),
                memory_scope,
                llm_chunk_tx,
                tool_event_tx,
                session_id,
                Arc::clone(&active_session_id_llm_task),
                tracker_graph,
            );
            graph.set_checkpointer(Arc::clone(&checkpointer), thread_id.clone());

            let run_res = graph.run(state).await;

            let result = match run_res {
                Ok(_final_state) => Ok(()),
                Err(e) => {
                    error!("Graph run error: {}", e);
                    Err(e)
                }
            };

            let _ = event_tx_llm
                .send(PipelineEvent::LlmCompleted { session_id, result })
                .await;
        });
        self.llm_handle = Some(llm_handle);

        // Đường thoại thật: chỉ đo khi gốc lượt khớp epoch hiện tại.
        let turn_origin = self.turn_origin.filter(|(epoch, _)| *epoch == session_id);
        self.spawn_tts_receiver(session_id, llm_chunk_rx, turn_origin, tracker_tts);
    }

    fn spawn_tts_receiver(
        &mut self,
        session_id: u64,
        mut text_rx: mpsc::Receiver<String>,
        turn_origin: Option<(u64, Instant)>,
        tracker: SpokenTracker,
    ) {
        // Spawn TTS Task
        let state_tts = Arc::clone(&self.state_shared);
        let event_tx_tts = self.event_tx.clone();
        let outgoing = self.outgoing.clone();
        let active_session_id_tts = Arc::clone(&self.active_session_id);
        let session_aec = Arc::clone(&self.session_aec);
        #[cfg(any(test, feature = "test-voice-hooks"))]
        let test_tts = self.test_hooks.as_ref().and_then(|h| h.tts.clone());
        #[cfg(any(test, feature = "test-voice-hooks"))]
        let test_tts_delay = self.test_hooks.as_ref().and_then(|h| h.tts_chunk_delay);
        let tts_handle = tokio::task::spawn_blocking(move || {
            let mut chunker = crate::tts::TtsChunker::new();
            let mut avatar_speech_filter = crate::tts::AvatarSpeechFilter::default();
            let mut seq_id = 0u32;
            let mut is_speaking = false;
            #[cfg(any(test, feature = "test-voice-hooks"))]
            let lipsync_phonemes = lipsync_phoneme_enabled() || test_tts.is_some();
            #[cfg(not(any(test, feature = "test-voice-hooks")))]
            let lipsync_phonemes = lipsync_phoneme_enabled();
            // Hai mốc phát muộn của lượt. Mỗi cái MỘT biến riêng: chúng bị hai
            // closure khác nhau mượn `&mut` (`run_tts` dùng first_token,
            // `process_and_send_chunk` dùng first_speaker_frame) — gộp chung thì
            // vấp E0499.
            let mut ms_first_token = TurnMilestone::from_origin(turn_origin);
            let mut ms_first_frame = TurnMilestone::from_origin(turn_origin);

            let mut process_and_send_chunk = |chunk: &str| -> Result<(), String> {
                if active_session_id_tts.load(std::sync::atomic::Ordering::SeqCst) != session_id {
                    return Err("Session cancelled".to_string());
                }
                #[cfg(any(test, feature = "test-voice-hooks"))]
                let synthesized = if let Some(ref hook) = test_tts {
                    if let Some(delay) = test_tts_delay {
                        let step = std::time::Duration::from_millis(5);
                        let mut elapsed = std::time::Duration::ZERO;
                        while elapsed < delay {
                            if active_session_id_tts.load(std::sync::atomic::Ordering::SeqCst)
                                != session_id
                            {
                                return Err("Session cancelled".to_string());
                            }
                            let d = step.min(delay.saturating_sub(elapsed));
                            std::thread::sleep(d);
                            elapsed += d;
                        }
                    }
                    let audio = hook(chunk)?;
                    (
                        audio.samples,
                        audio.sample_rate,
                        audio.phonemes,
                        "test_hook".to_string(),
                        0usize,
                    )
                } else {
                    let plan = {
                        let tts_opt = state_tts.tts.blocking_lock();
                        let tts_mgr = tts_opt.as_ref().ok_or("TTS manager not initialized")?;
                        tts_mgr.synthesis_plan(chunk)
                    };
                    let Some(plan) = plan else {
                        return Ok(());
                    };
                    let outcome = plan.synthesize(|| {
                        active_session_id_tts.load(std::sync::atomic::Ordering::SeqCst)
                            != session_id
                    })?;
                    (
                        outcome.samples,
                        outcome.sample_rate,
                        outcome.phonemes,
                        outcome.backend.as_str().to_string(),
                        outcome.fallback_count,
                    )
                };
                #[cfg(not(any(test, feature = "test-voice-hooks")))]
                let synthesized = {
                    let plan = {
                        let tts_opt = state_tts.tts.blocking_lock();
                        let tts_mgr = tts_opt.as_ref().ok_or("TTS manager not initialized")?;
                        tts_mgr.synthesis_plan(chunk)
                    };
                    let Some(plan) = plan else {
                        return Ok(());
                    };
                    let outcome = plan.synthesize(|| {
                        active_session_id_tts.load(std::sync::atomic::Ordering::SeqCst)
                            != session_id
                    })?;
                    (
                        outcome.samples,
                        outcome.sample_rate,
                        outcome.phonemes,
                        outcome.backend.as_str().to_string(),
                        outcome.fallback_count,
                    )
                };
                let (audio_samples, sample_rate, phonemes, backend_name, fallback_count) =
                    synthesized;

                if active_session_id_tts.load(std::sync::atomic::Ordering::SeqCst) != session_id {
                    return Err("Session cancelled post-inference".to_string());
                }

                // VC-8: phát timeline phoneme→viseme TRƯỚC các frame loa của
                // cùng mẩu (cùng kênh FIFO ⇒ client nhận timeline trước khi có
                // audio để áp). Kokoro fallback không có phoneme tin cậy → không
                // phát, client tự rơi về đường RMS cũ.
                if lipsync_phonemes && let Some(ref phonemes) = phonemes {
                    let duration_ms =
                        (audio_samples.len() as f64 / f64::from(sample_rate) * 1000.0) as u64;
                    let cues = crate::tts::viseme::build_viseme_timeline(phonemes, duration_ms);
                    if !cues.is_empty() {
                        let payload = serde_json::json!({
                            "turn_epoch": session_id,
                            "base_seq_id": seq_id,
                            "visemes": cues.iter()
                                .map(|c| serde_json::json!({
                                    "v": c.viseme.as_str(),
                                    "t_ms": c.t_ms,
                                }))
                                .collect::<Vec<_>>(),
                        });
                        outgoing.blocking_send_speaker_if_current(
                            &active_session_id_tts,
                            session_id,
                            VoiceFrame {
                                op_code: crate::webrtc::frame::OP_VISME,
                                seq_id,
                                payload: bytes::Bytes::from(payload.to_string()),
                            },
                        )?;
                    }
                }

                info!(
                    turn_epoch = session_id,
                    backend = backend_name.as_str(),
                    fallback_count,
                    sample_rate,
                    "TTS clause synthesized for voice stream"
                );

                // Feed the AEC (default on for Windows, off elsewhere; see
                // `DEFAULT_AEC_ENABLED` in session.rs) the same audio we're
                // about to play, so it can cancel LIVA's own voice back out
                // of the mic during barge-in — see webrtc::aec module docs.
                {
                    let mut aec_guard = session_aec
                        .lock()
                        .map_err(|_| "WebSocket AEC mutex poisoned".to_string())?;
                    if let Some(ref mut aec) = *aec_guard {
                        aec.push_render(&audio_samples, sample_rate);
                    }
                }

                if !is_speaking {
                    is_speaking = true;
                    let _ = event_tx_tts.blocking_send(PipelineEvent::TtsSpeaking { session_id });
                }

                // OP_SPEAKER_OUT payload: [turn_epoch u32 LE][sample_rate u32 LE][f32 LE PCM…]
                let first_seq = seq_id;
                for mut frame in speaker_frames(session_id as u32, sample_rate, &audio_samples) {
                    frame.seq_id = seq_id;
                    seq_id = seq_id.wrapping_add(1);
                    outgoing.blocking_send_speaker_if_current(
                        &active_session_id_tts,
                        session_id,
                        frame,
                    )?;
                    // TTFA — con số người dùng cảm nhận: frame PCM đầu tiên ra
                    // loa. Cố ý đặt ở đây chứ không ở lệnh gửi OP_VISME phía
                    // trên: timeline viseme đi trước audio và không phát ra tiếng.
                    ms_first_frame.fire("first_speaker_frame");
                }
                // Gửi hết gói của mệnh đề rồi mới ghi (N23b).
                record_sent_clause(&tracker, chunk, first_seq, seq_id);
                Ok(())
            };

            let mut run_tts = || -> Result<(), String> {
                while let Some(token) = text_rx.blocking_recv() {
                    if active_session_id_tts.load(std::sync::atomic::Ordering::SeqCst) != session_id
                    {
                        return Err("Session cancelled".to_string());
                    }
                    // Mốc `first_token`: đo tại token đầu tiên NHẬN TỪ text_rx —
                    // đúng định nghĩa "TTFT nhìn thấy" của ttft_bench. Đo sau
                    // AvatarSpeechFilter là sai: bộ lọc đệm tag điều khiển qua
                    // nhiều token thì quãng sinh tag bị cộng nhầm vào thời gian
                    // LLM. Chunk rỗng không bao giờ tới được đây
                    // (`agent/graph/pipeline.rs#send_llm_chunk_if_current` trả
                    // sớm với chunk rỗng) — phép kiểm dưới chỉ là lá chắn rẻ.
                    if !token.is_empty() {
                        ms_first_token.fire("first_token");
                    }
                    let chunks = push_tts_token(&mut avatar_speech_filter, &mut chunker, &token);
                    for chunk in chunks {
                        process_and_send_chunk(&chunk)?;
                    }
                }
                avatar_speech_filter.finish();
                if let Some(remainder) = chunker.flush() {
                    process_and_send_chunk(&remainder)?;
                }
                Ok(())
            };

            let result = run_tts();
            let _ = event_tx_tts.blocking_send(PipelineEvent::TtsCompleted { session_id, result });
        });
        self.tts_handle = Some(tts_handle);
    }

    async fn handle_tts_speaking(&mut self, session_id: u64) {
        if session_id != self.session_id {
            return;
        }
        if self.state == PipelineState::LlmGenerating {
            self.transition_to(PipelineState::TtsSpeaking);
        }
    }

    async fn handle_llm_completed(&mut self, session_id: u64, result: Result<(), String>) {
        if session_id != self.session_id {
            return;
        }
        if let Err(e) = result {
            error!("[LLM] Error: {}", e);
            self.cancel_active_operations().await;
            self.reset_turn_dsp();
            self.transition_to(PipelineState::Idle);
        }
    }

    async fn handle_tts_completed(&mut self, session_id: u64, result: Result<(), String>) {
        if session_id != self.session_id {
            return;
        }
        if let Err(e) = result {
            error!("[TTS] Error: {}", e);
        }
        self.reset_turn_dsp();
        self.transition_to(PipelineState::Idle);
    }

    /// Huỷ mọi tác vụ đang chạy của lượt cũ và **tăng `session_id`** — giá trị
    /// trả về là epoch mới, gọi ngay sau lời gọi này thì chắc chắn ghép đúng
    /// epoch sau khi huỷ (bẫy 1 VC-4: đọc epoch trước khi huỷ = lệch epoch).
    async fn cancel_active_operations(&mut self) -> u64 {
        self.speculative_prompt = None;
        self.pending_barge_in = None;
        self.session_id += 1;
        self.active_session_id
            .store(self.session_id, std::sync::atomic::Ordering::SeqCst);

        if let Some(h) = self.stt_handle.take() {
            h.abort();
        }
        if let Some(mut h) = self.llm_handle.take() {
            // Ack của lượt đã huỷ bị bỏ (epoch đã tăng) nên kết quả `heard_reply`
            // lúc này là cuối cùng. Chưa có gì được nghe (k = 0) thì móc phục hồi
            // không ghi gì: abort ngay, lượt sau không bị trễ.
            if self.tracker.heard_reply().is_none() {
                h.abort();
            } else {
                // Không `abort` ngay: abort giết đồ thị trước khi móc phục hồi
                // kịp ghi tin "đã nghe". Đồ thị tự thoát ở lần kiểm epoch kế
                // tiếp hoặc khi kênh TTS đóng; quá hạn thì mới abort. Đánh đổi:
                // lượt sau có thể trễ tối đa `LLM_DRAIN_GRACE`, chỉ ở lượt k >= 1.
                let drain = tokio::spawn(async move {
                    if tokio::time::timeout(LLM_DRAIN_GRACE, &mut h).await.is_err() {
                        h.abort();
                    }
                });
                if let Some(old) = self.draining_llm.replace(drain) {
                    old.abort();
                }
            }
        }
        if let Some(h) = self.tts_handle.take() {
            h.abort();
        }

        self.state_shared.tts_player.stop().await;

        let flush_frame = VoiceFrame {
            op_code: OP_FLUSH,
            seq_id: self.session_id as u32,
            payload: bytes::Bytes::new(),
        };
        let _ = self.outgoing.send_control(flush_frame).await;
        self.session_id
    }
}

impl Drop for WebRTCActor {
    fn drop(&mut self) {
        self.active_session_id
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.reset_turn_dsp();
        if let Some(h) = self.stt_handle.take() {
            h.abort();
        }
        if let Some(h) = self.llm_handle.take() {
            h.abort();
        }
        if let Some(h) = self.tts_handle.take() {
            h.abort();
        }
    }
}

/// Thân đồng bộ của `WebRTCActor::feed_stt_chunk` (chạy trong `spawn_blocking`).
/// Không chờ khoá STT; bỏ khúc nếu lượt đã đổi. Trả `true` nếu có chạy suy luận.
fn feed_live_stt(
    stt: &tokio::sync::Mutex<crate::stt::SttManager>,
    active_session_id: &std::sync::atomic::AtomicU64,
    session_id: u64,
    chunk: &[f32],
) -> bool {
    if active_session_id.load(std::sync::atomic::Ordering::SeqCst) != session_id {
        return false;
    }
    let Ok(mut manager) = stt.try_lock() else {
        return false;
    };
    if active_session_id.load(std::sync::atomic::Ordering::SeqCst) != session_id {
        return false;
    }
    manager.feed_live_chunk(chunk)
}

#[cfg(test)]
mod live_stt_tests {
    use super::*;
    use crate::stt::test_support::manager_with_double;
    use std::sync::atomic::AtomicU64;

    #[test]
    fn parakeet_live_chunks_run_no_inference_on_default_voice_path() {
        let (stt, (calls, _)) = manager_with_double();
        let stt = tokio::sync::Mutex::new(stt);
        let active = AtomicU64::new(7);
        for _ in 0..20 {
            assert!(!feed_live_stt(&stt, &active, 7, &[0.1; 512]));
        }
        assert_eq!(*calls.lock().unwrap(), 0);
    }

    #[test]
    fn stale_session_chunk_is_dropped() {
        let (stt, _) = manager_with_double();
        let stt = tokio::sync::Mutex::new(stt);
        let active = AtomicU64::new(8);
        assert!(!feed_live_stt(&stt, &active, 7, &[0.1; 512]));
    }
}

#[cfg(test)]
mod outbound_tests {
    use super::*;
    use crate::webrtc::frame::{OP_FLUSH, OP_SPEAKER_OUT};
    use bytes::Bytes;
    use std::sync::atomic::AtomicU64;
    use std::time::Duration;

    #[test]
    fn milestone_chi_phat_dung_mot_lan_moi_luot() {
        let mut ms = TurnMilestone::at_turn(7, Instant::now());
        assert!(ms.fire("first_token"), "lan dau tien phai phat");
        assert!(!ms.fire("first_token"), "lan thu hai khong duoc phat nua");
        assert!(!ms.fire("stt_done"), "doi ten moc cung khong phat lai");
    }

    /// Đường `handle_speak_text` (nói thẳng, không có vad_end đứng trước) truyền
    /// gốc lượt `None` — mốc không bao giờ được phát, kẻo đo từ gốc của một lượt
    /// cũ ra con số vô nghĩa nhưng trông hợp lệ.
    #[test]
    fn milestone_khong_co_goc_luot_thi_khong_phat() {
        let mut ms = TurnMilestone::none();
        assert!(!ms.fire("first_token"));
        assert!(!ms.fire("first_speaker_frame"));
    }

    /// Gốc đã lọc theo epoch (`from_origin`) hành xử như gốc thật khi có giá trị,
    /// và im lặng khi `None`.
    #[test]
    fn milestone_tu_goc_da_loc_theo_epoch() {
        let mut ms = TurnMilestone::from_origin(Some((9, Instant::now())));
        assert!(ms.fire("first_speaker_frame"));
        assert!(!TurnMilestone::from_origin(None).fire("first_speaker_frame"));
    }

    fn frame(op_code: u8) -> VoiceFrame {
        VoiceFrame {
            op_code,
            seq_id: 0,
            payload: Bytes::new(),
        }
    }

    #[test]
    fn cau_tra_loi_truc_tiep_duoc_xep_vao_actor_tts() {
        let (event_tx, mut event_rx) = mpsc::channel(1);
        let (_state_tx, state_rx) = watch::channel(PipelineState::Idle);
        let (state_events_tx, _) = tokio::sync::broadcast::channel(8);
        let handle = WebRTCPipelineHandle {
            event_tx,
            state_rx,
            state_events_tx,
            active_session_id: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        };

        handle
            .speak_text("Bạn muốn nhắn bằng Messenger hay Telegram?".to_string())
            .unwrap();

        assert!(matches!(
            event_rx.try_recv(),
            Ok(PipelineEvent::SpeakText(text))
                if text == "Bạn muốn nhắn bằng Messenger hay Telegram?"
        ));
    }

    #[test]
    fn avatar_control_bi_loc_truoc_khi_chia_clause_tts() {
        let mut filter = crate::tts::AvatarSpeechFilter::default();
        let mut chunker = crate::tts::TtsChunker::new();

        assert!(super::push_tts_token(&mut filter, &mut chunker, "[wa").is_empty());
        assert_eq!(
            super::push_tts_token(&mut filter, &mut chunker, "ve]Xin chào."),
            vec!["Xin chào.".to_string()]
        );
    }

    #[tokio::test]
    async fn flush_control_khong_bi_chan_boi_audio_queue_day() {
        let (speaker_tx, _speaker_rx) = mpsc::channel(1);
        let (control_tx, mut control_rx) = mpsc::channel(1);
        speaker_tx.try_send(frame(OP_SPEAKER_OUT)).unwrap();
        let outbound = VoiceOutbound::new(speaker_tx, control_tx);

        outbound.send_control(frame(OP_FLUSH)).await.unwrap();

        let flush = tokio::time::timeout(Duration::from_millis(10), control_rx.recv())
            .await
            .expect("FLUSH khong duoc cho audio queue")
            .expect("control channel phai con mo");
        assert_eq!(flush.op_code, OP_FLUSH);
    }

    /// Queue đầy phải fail-fast, không giữ blocking thread.
    ///
    /// **Bản trước là test NHẤP NHÁY — đo 29/07/2026 thấy đỏ 1/5 lần.** Nó bọc
    /// `spawn_blocking` trong `timeout(20ms)`, nên 20 ms đó phải đủ cho tokio
    /// **lên lịch** tác vụ, chạy nó, *và* trả kết quả về. Khi 491 test chạy song
    /// song trên cùng máy, chỉ riêng độ trễ lên lịch đã vượt 20 ms — lần đỏ bắt
    /// được có tổng thời gian chạy 13,2 s so với ~8 s của các lần xanh, tức máy
    /// đang tải. Đó là đua lịch trình, không phải hồi quy hành vi; và một cổng
    /// CI đỏ ngẫu nhiên ~20% thì tệ hơn không có cổng, vì nó dạy người ta bấm
    /// "chạy lại".
    ///
    /// Sửa bằng cách tách hai thứ bản cũ trộn làm một:
    /// - **Phép đo** giờ nằm *bên trong* closure, nên nó đo đúng thời gian
    ///   `blocking_send_speaker_if_current` tiêu tốn và **loại hẳn** độ trễ lên
    ///   lịch của thread pool khỏi con số.
    /// - **Hàng rào treo** bên ngoài nới rộng có chủ đích. Nó không phải phép đo:
    ///   chế độ hỏng cần bắt là chặn **vô hạn** (không ai rút queue trong test
    ///   này), nên bất kỳ hạn nào cũng bắt được — chọn rộng để không đánh đổi
    ///   độ tin cậy lấy thứ không cần.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn speaker_queue_day_fail_fast_khong_giu_blocking_thread() {
        let (speaker_tx, mut speaker_rx) = mpsc::channel(1);
        let (control_tx, _control_rx) = mpsc::channel(1);
        speaker_tx.try_send(frame(OP_SPEAKER_OUT)).unwrap();
        let outbound = VoiceOutbound::new(speaker_tx, control_tx);
        let active_epoch = Arc::new(AtomicU64::new(7));
        let active_epoch_for_send = Arc::clone(&active_epoch);

        let send = tokio::task::spawn_blocking(move || {
            let bat_dau = std::time::Instant::now();
            let ket_qua = outbound.blocking_send_speaker_if_current(
                &active_epoch_for_send,
                7,
                frame(OP_SPEAKER_OUT),
            );
            (ket_qua, bat_dau.elapsed())
        });

        let (result, ton_bao_lau) = tokio::time::timeout(Duration::from_secs(10), send)
            .await
            .expect("blocking_send_speaker_if_current TREO — fail-fast da hong")
            .unwrap();

        assert!(result.is_err(), "queue day phai tra Err");
        assert!(
            ton_bao_lau < Duration::from_millis(100),
            "fail-fast ton {ton_bao_lau:?} — dang cho queue rut thay vi tra Err ngay"
        );
        let _queued_frame = speaker_rx.recv().await.expect("frame lam day queue");

        assert!(
            matches!(
                speaker_rx.try_recv(),
                Err(mpsc::error::TryRecvError::Empty | mpsc::error::TryRecvError::Disconnected)
            ),
            "khong duoc enqueue speaker cua epoch cu",
        );
    }

    #[test]
    fn speaker_epoch_cu_bi_loai_truoc_khi_enqueue() {
        let (speaker_tx, mut speaker_rx) = mpsc::channel(1);
        let (control_tx, _control_rx) = mpsc::channel(1);
        let outbound = VoiceOutbound::new(speaker_tx, control_tx);
        let active_epoch = AtomicU64::new(8);

        let result =
            outbound.blocking_send_speaker_if_current(&active_epoch, 7, frame(OP_SPEAKER_OUT));

        assert!(result.is_err());
        assert!(speaker_rx.try_recv().is_err());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn speaker_backpressure_waits_for_slow_consumer_and_cancels_on_epoch_change() {
        // 1. Khi bật `with_speaker_backpressure_timeout`, bên gửi chờ consumer rút hàng đợi thay vì bỏ gói.
        let (speaker_tx, mut speaker_rx) = mpsc::channel(1);
        let (control_tx, _control_rx) = mpsc::channel(1);
        speaker_tx.try_send(frame(OP_SPEAKER_OUT)).unwrap();
        let outbound = VoiceOutbound::new(speaker_tx, control_tx)
            .with_speaker_backpressure_timeout(Duration::from_secs(2));
        let active_epoch = Arc::new(AtomicU64::new(7));
        let epoch_sender = Arc::clone(&active_epoch);

        let send = tokio::task::spawn_blocking(move || {
            outbound.blocking_send_speaker_if_current(&epoch_sender, 7, frame(OP_SPEAKER_OUT))
        });
        tokio::time::sleep(Duration::from_millis(30)).await;
        let first = speaker_rx.recv().await.expect("first queued frame");
        assert_eq!(first.op_code, OP_SPEAKER_OUT);
        let send_res = tokio::time::timeout(Duration::from_secs(2), send)
            .await
            .expect("send completes after queue drains")
            .unwrap();
        assert!(send_res.is_ok(), "unexpected error: {send_res:?}");
        let second = speaker_rx.recv().await.expect("backpressured second frame");
        assert_eq!(second.op_code, OP_SPEAKER_OUT);

        // 2. Khi epoch tăng trong lúc đang chờ backpressure -> thoát ngay với Err.
        let (speaker_tx2, _speaker_rx2) = mpsc::channel(1);
        let (control_tx2, _control_rx2) = mpsc::channel(1);
        speaker_tx2.try_send(frame(OP_SPEAKER_OUT)).unwrap();
        let outbound2 = VoiceOutbound::new(speaker_tx2, control_tx2)
            .with_speaker_backpressure_timeout(Duration::from_secs(5));
        let epoch2 = Arc::new(AtomicU64::new(10));
        let epoch2_sender = Arc::clone(&epoch2);

        let cancel_send = tokio::task::spawn_blocking(move || {
            let started = std::time::Instant::now();
            let res = outbound2.blocking_send_speaker_if_current(
                &epoch2_sender,
                10,
                frame(OP_SPEAKER_OUT),
            );
            (res, started.elapsed())
        });
        tokio::time::sleep(Duration::from_millis(25)).await;
        epoch2.store(11, std::sync::atomic::Ordering::SeqCst);
        let (res2, elapsed) = tokio::time::timeout(Duration::from_secs(2), cancel_send)
            .await
            .expect("cancelled send must not wait for 5s timeout")
            .unwrap();
        assert!(res2.is_err());
        assert!(elapsed < Duration::from_millis(500), "took {elapsed:?}");
    }
}
