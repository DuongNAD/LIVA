use crate::AppState;
use crate::webrtc::aec::{SelfEchoCanceller, WasapiLoopbackCapturer};
use crate::webrtc::denoise::GtcrnDenoiser;
use crate::webrtc::turn_shadow::{AdaptiveTurnDecision, SmartTurnClassifier};
use crate::webrtc::vad::{VadEngine, VadEvent};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

pub type SessionAec = Arc<Mutex<Option<SelfEchoCanceller>>>;
type MicProcessingResult = (Vec<(VadEvent, f32)>, Vec<f32>);

#[cfg(any(test, feature = "test-voice-hooks"))]
pub type TestVadHook = Arc<dyn Fn(&[f32]) -> Vec<(VadEvent, f32)> + Send + Sync>;

/// Tuỳ chọn âm thanh cho một phiên `VoiceSessionAudio`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoiceSessionOptions {
    /// `Some(true)` ép bật AEC3 phần mềm; `Some(false)` ép tắt (ví dụ Cốc khai báo `hardware_aec`);
    /// `None` kế thừa cấu hình `state.aec` của tiến trình.
    pub aec_override: Option<bool>,
    /// Bật thu loopback WASAPI cục bộ trên Windows để làm tín hiệu tham chiếu cho AEC3.
    /// `true` với phiên desktop; `false` với phiên Cốc vì loa Cốc nằm từ xa qua LAN.
    pub enable_wasapi_loopback: bool,
}

impl VoiceSessionOptions {
    pub const fn desktop() -> Self {
        Self {
            aec_override: None,
            enable_wasapi_loopback: true,
        }
    }

    /// Cấu hình phiên cho Cốc (`QD-CUP-SPEAKER`):
    /// - Khi Cốc v1 khai báo capability `"hardware_aec"` (dải mic/DSP XVF3800 tự triệt vọng phần cứng),
    ///   server tắt AEC3 (`aec_override = Some(false)`) cô lập riêng cho phiên Cốc, không ảnh hưởng desktop.
    /// - Khi Cốc không khai báo `"hardware_aec"`, phiên kế thừa AEC3 phần mềm nhận render từ `OP_SPEAKER_OUT`
    ///   (`SelfEchoCanceller::push_render`); tinh chỉnh trễ mạng + phát lớn (~150 ms) là việc nối tiếp sau B6b.
    pub const fn cup(hardware_aec: bool) -> Self {
        Self {
            aec_override: if hardware_aec { Some(false) } else { None },
            enable_wasapi_loopback: false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct VoiceRuntimeConfig {
    pub vad_enabled: bool,
    pub denoise_enabled: bool,
    pub turn_shadow_enabled: bool,
    pub aec_enabled: bool,
}

#[cfg(target_os = "windows")]
const DEFAULT_AEC_ENABLED: bool = true;

#[cfg(not(target_os = "windows"))]
const DEFAULT_AEC_ENABLED: bool = false;

impl VoiceRuntimeConfig {
    pub fn from_env() -> Self {
        Self {
            vad_enabled: crate::env_flag("LIVA_VAD_ENABLED", true),
            denoise_enabled: crate::env_flag("LIVA_DENOISE_ENABLED", true),
            turn_shadow_enabled: crate::env_flag(
                "LIVA_TURN_GATE_ENABLED",
                crate::env_flag("LIVA_TURN_SHADOW_ENABLED", true),
            ),
            aec_enabled: crate::env_flag("LIVA_AEC_ENABLED", DEFAULT_AEC_ENABLED),
        }
    }
}

/// Process-level voice processors loaded once and forked per WebSocket session.
pub struct VoiceRuntimeComponents {
    pub vad: Option<VadEngine>,
    pub denoiser: Option<GtcrnDenoiser>,
    pub turn_shadow: Option<SmartTurnClassifier>,
    pub aec: Option<SelfEchoCanceller>,
}

impl VoiceRuntimeComponents {
    pub fn from_env(stt_model_dir: &str) -> Self {
        Self::load(stt_model_dir, VoiceRuntimeConfig::from_env())
    }

    pub fn load(stt_model_dir: &str, config: VoiceRuntimeConfig) -> Self {
        let vad = if config.vad_enabled {
            let path = crate::webrtc::vad::resolve_model_path(stt_model_dir);
            if path.exists() {
                match VadEngine::new(&path, crate::webrtc::vad::VadConfig::from_env()) {
                    Ok(engine) => Some(engine),
                    Err(error) => {
                        tracing::warn!("Failed to initialize VadEngine: {error}");
                        None
                    }
                }
            } else {
                tracing::warn!("VAD model not found at {:?}", path);
                None
            }
        } else {
            tracing::info!("VAD disabled via LIVA_VAD_ENABLED");
            None
        };

        let denoiser = if config.denoise_enabled {
            let path = crate::webrtc::denoise::resolve_model_path();
            if path.exists() {
                match GtcrnDenoiser::new(&path) {
                    Ok(denoiser) => {
                        tracing::info!("GTCRN denoise enabled (model {:?})", path);
                        Some(denoiser)
                    }
                    Err(error) => {
                        tracing::warn!(
                            "Failed to initialize GtcrnDenoiser: {error}; running without denoise"
                        );
                        None
                    }
                }
            } else {
                tracing::warn!(
                    "GTCRN denoise model not found at {:?}; running without denoise",
                    path
                );
                None
            }
        } else {
            tracing::info!("GTCRN denoise disabled via LIVA_DENOISE_ENABLED");
            None
        };

        let turn_shadow = if config.turn_shadow_enabled {
            let path = crate::webrtc::turn_shadow::resolve_model_path();
            if path.exists() {
                match SmartTurnClassifier::new(&path) {
                    Ok(classifier) => Some(classifier),
                    Err(error) => {
                        tracing::warn!("Failed to initialize SmartTurnClassifier: {error}");
                        None
                    }
                }
            } else {
                tracing::warn!("Smart Turn model not found at {:?}", path);
                None
            }
        } else {
            None
        };

        let aec = config.aec_enabled.then(SelfEchoCanceller::new);

        Self {
            vad,
            denoiser,
            turn_shadow,
            aec,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum TurnAudioAction {
    Started,
    Ended(Vec<f32>),
    SilenceProbe {
        consecutive_silence_frames: usize,
        audio: Vec<f32>,
    },
    SpeculativePrefill {
        /// Số khung im lặng liên tiếp thật tại lúc bắn (mỗi khung 32 ms).
        silence_frames: usize,
        audio: Vec<f32>,
    },
    /// N25: người dùng nói tiếp sau `SpeculativePrefill` trong cùng lượt nói;
    /// huỷ prefill trước đang chạy (dừng chậm nhất trong một khúc) và mở lại
    /// khả năng bắn `SpeculativePrefill` cho khoảng lặng kế tiếp.
    SpeechResumed,
}

/// Assembles one utterance at chunk granularity and retains bounded idle audio
/// as historical pre-roll for the next `SpeechStart`.
pub struct TurnAudioBuffer {
    pre_roll: VecDeque<f32>,
    active: Option<Vec<f32>>,
    pre_roll_capacity: usize,
    speculative_triggered: bool,
    /// R5-3: số mẫu chờ thêm tối đa khi giữ lượt; 0 = tắt (hành vi cũ).
    extend_limit_samples: usize,
    /// Lần hỏi Smart Turn gần nhất trả "chưa xong".
    incomplete_hint: bool,
    /// Đang giữ lượt sau `SpeechEnd`: số mẫu đã chờ thêm.
    held_samples: Option<usize>,
}

impl TurnAudioBuffer {
    pub const MAX_TURN_SAMPLES: usize = 16_000 * 20; // 20 seconds @ 16kHz
    pub const MIN_TURN_SAMPLES: usize = 16_000 / 10; // 100ms @ 16kHz (1600 samples)

    pub fn new(pre_roll_capacity: usize) -> Self {
        Self {
            pre_roll: VecDeque::with_capacity(pre_roll_capacity),
            active: None,
            pre_roll_capacity,
            speculative_triggered: false,
            extend_limit_samples: 0,
            incomplete_hint: false,
            held_samples: None,
        }
    }

    /// R5-3: bật giữ lượt khi Smart Turn nói "chưa xong". `max_ms = 0` hoặc
    /// `enabled = false` là tắt, hành vi y như trước.
    pub fn set_turn_extension(&mut self, enabled: bool, max_ms: u64) {
        self.extend_limit_samples = if enabled { (max_ms as usize) * 16 } else { 0 };
        if self.extend_limit_samples == 0 {
            self.incomplete_hint = false;
        }
    }

    /// Ghi kết quả lần hỏi Smart Turn gần nhất (`true` = "chưa xong"). Mỗi lần
    /// hỏi ghi đè lần trước; không có mô hình thì gọi với `false`.
    pub fn note_turn_incomplete(&mut self, incomplete: bool) {
        self.incomplete_hint = incomplete && self.extend_limit_samples > 0;
    }

    /// Lượt đang được giữ chờ người nói tiếp (chỉ dùng cho test/telemetry).
    pub fn is_holding(&self) -> bool {
        self.held_samples.is_some()
    }

    pub fn ingest(&mut self, chunk: &[f32], events: &[VadEvent]) -> Vec<TurnAudioAction> {
        let mut actions = Vec::new();
        let mut chunk_attached = false;
        let mut hold_started_now = false;

        for event in events {
            match event {
                // Nói tiếp trong lúc giữ lượt: gộp vào cùng lượt, không phát
                // `Started` (sẽ huỷ thao tác đang chạy của lượt này, N25), nhưng
                // nếu đã bắn `SpeculativePrefill` thì phát `SpeechResumed` để
                // huỷ prefill cũ trong tối đa một khúc.
                VadEvent::SpeechStart if self.held_samples.is_some() => {
                    self.held_samples = None;
                    self.incomplete_hint = false;
                    if self.speculative_triggered {
                        self.speculative_triggered = false;
                        actions.push(TurnAudioAction::SpeechResumed);
                    }
                }
                VadEvent::SpeechResumed if self.active.is_some() && self.speculative_triggered => {
                    self.speculative_triggered = false;
                    actions.push(TurnAudioAction::SpeechResumed);
                }
                VadEvent::SpeechEnd
                    if self.active.is_some()
                        && self.held_samples.is_none()
                        && self.incomplete_hint
                        && self.extend_limit_samples > 0 =>
                {
                    if !chunk_attached && let Some(active) = self.active.as_mut() {
                        active.extend_from_slice(chunk);
                        chunk_attached = true;
                    }
                    self.held_samples = Some(0);
                    self.incomplete_hint = false;
                    hold_started_now = true;
                }
                VadEvent::SpeechStart if self.active.is_none() => {
                    self.active = Some(self.pre_roll.drain(..).collect());
                    self.speculative_triggered = false;
                    actions.push(TurnAudioAction::Started);
                }
                VadEvent::SpeculativeProbe {
                    consecutive_silence_frames,
                }
                | VadEvent::SilenceProbe {
                    consecutive_silence_frames: consecutive_silence_frames @ 4,
                } if self.active.is_some() && !self.speculative_triggered => {
                    let silence_frames = *consecutive_silence_frames;
                    self.speculative_triggered = true;
                    if !chunk_attached && let Some(active) = self.active.as_mut() {
                        active.extend_from_slice(chunk);
                        chunk_attached = true;
                    }
                    if let Some(active) = self.active.as_ref()
                        && active.len() >= Self::MIN_TURN_SAMPLES
                    {
                        actions.push(TurnAudioAction::SpeculativePrefill {
                            silence_frames,
                            audio: active.clone(),
                        });
                    }
                }
                VadEvent::SilenceProbe {
                    consecutive_silence_frames,
                } if self.active.is_some() => {
                    if !chunk_attached && let Some(active) = self.active.as_mut() {
                        active.extend_from_slice(chunk);
                        chunk_attached = true;
                    }
                    if let Some(active) = self.active.as_ref()
                        && active.len() >= Self::MIN_TURN_SAMPLES
                    {
                        actions.push(TurnAudioAction::SilenceProbe {
                            consecutive_silence_frames: *consecutive_silence_frames,
                            audio: active.clone(),
                        });
                    }
                }
                VadEvent::SpeechEnd if self.active.is_some() => {
                    self.speculative_triggered = false;
                    self.held_samples = None;
                    self.incomplete_hint = false;
                    if !chunk_attached && let Some(active) = self.active.as_mut() {
                        active.extend_from_slice(chunk);
                        chunk_attached = true;
                    }
                    if let Some(turn_data) = self.active.take() {
                        if turn_data.len() >= Self::MIN_TURN_SAMPLES {
                            actions.push(TurnAudioAction::Ended(turn_data));
                        } else if !turn_data.is_empty() {
                            self.push_pre_roll(&turn_data);
                        }
                    }
                }
                _ => {}
            }
        }

        // Đang giữ lượt: đếm thời gian chờ theo số mẫu; hết hạn thì chốt như cũ.
        if !hold_started_now && let Some(waited) = self.held_samples {
            let waited = waited + chunk.len();
            if let Some(active) = self.active.as_mut()
                && !chunk_attached
            {
                active.extend_from_slice(chunk);
                chunk_attached = true;
            }
            if waited >= self.extend_limit_samples {
                self.held_samples = None;
                self.speculative_triggered = false;
                if let Some(turn_data) = self.active.take() {
                    if turn_data.len() >= Self::MIN_TURN_SAMPLES {
                        actions.push(TurnAudioAction::Ended(turn_data));
                    } else if !turn_data.is_empty() {
                        self.push_pre_roll(&turn_data);
                    }
                }
            } else {
                self.held_samples = Some(waited);
            }
        }

        if !chunk_attached && let Some(active) = self.active.as_mut() {
            active.extend_from_slice(chunk);
            chunk_attached = true;
            if active.len() >= Self::MAX_TURN_SAMPLES {
                self.held_samples = None;
                let speech = self.active.take().unwrap_or_default();
                if speech.len() >= Self::MIN_TURN_SAMPLES {
                    actions.push(TurnAudioAction::Ended(speech));
                }
                // Silent re-arming for continuous noise / speech segmentation.
                // CRITICAL: Do NOT emit Started here, because downstream in
                // WebRTCActor::handle_vad_start, Started triggers cancel_active_operations(),
                // which would immediately abort the in-flight STT task of the 20s turn above!
                self.active = Some(Vec::new());
            }
        }
        if self.active.is_none() && !chunk_attached {
            self.push_pre_roll(chunk);
        }

        actions
    }

    pub fn ingest_event(
        &mut self,
        chunk: &[f32],
        vad_event: Option<VadEvent>,
    ) -> Option<TurnAudioAction> {
        let events = match vad_event {
            Some(ev) => vec![ev],
            None => Vec::new(),
        };
        self.ingest(chunk, &events).into_iter().next()
    }

    fn push_pre_roll(&mut self, chunk: &[f32]) {
        if self.pre_roll_capacity == 0 {
            return;
        }
        if chunk.len() >= self.pre_roll_capacity {
            self.pre_roll.clear();
            self.pre_roll.extend(
                chunk[chunk.len() - self.pre_roll_capacity..]
                    .iter()
                    .copied(),
            );
            return;
        }

        let overflow = self
            .pre_roll
            .len()
            .saturating_add(chunk.len())
            .saturating_sub(self.pre_roll_capacity);
        self.pre_roll.drain(..overflow);
        self.pre_roll.extend(chunk.iter().copied());
    }

    /// Immediately force the current turn to end and extract accumulated speech audio.
    /// Used by Stage 1 Fast Cutoff when Smart Turn confirms turn completion at the probe frame (~192ms).
    pub fn force_end(&mut self) -> Option<Vec<f32>> {
        self.speculative_triggered = false;
        self.held_samples = None;
        self.incomplete_hint = false;
        if let Some(turn_data) = self.active.take() {
            if turn_data.len() >= Self::MIN_TURN_SAMPLES {
                Some(turn_data)
            } else {
                if !turn_data.is_empty() {
                    self.push_pre_roll(&turn_data);
                }
                None
            }
        } else {
            None
        }
    }
}

/// DSP state owned by exactly one WebSocket connection.
///
/// VAD/GTCRN forks share their immutable loaded model, but all recurrent,
/// buffering, debounce, and AEC state is connection-local.
#[derive(Clone)]
pub struct VoiceSessionAudio {
    vad: Arc<Mutex<Option<VadEngine>>>,
    denoiser: Arc<Mutex<Option<GtcrnDenoiser>>>,
    turn_shadow: Arc<Mutex<Option<SmartTurnClassifier>>>,
    aec: SessionAec,
    loopback: Arc<Mutex<Option<WasapiLoopbackCapturer>>>,
    #[cfg(any(test, feature = "test-voice-hooks"))]
    test_vad: Option<TestVadHook>,
}

impl VoiceSessionAudio {
    pub fn new(
        vad: Option<VadEngine>,
        denoiser: Option<GtcrnDenoiser>,
        aec: Option<SelfEchoCanceller>,
    ) -> Self {
        Self::with_components(vad, denoiser, None, aec, None)
    }

    pub fn with_components(
        vad: Option<VadEngine>,
        denoiser: Option<GtcrnDenoiser>,
        turn_shadow: Option<SmartTurnClassifier>,
        aec: Option<SelfEchoCanceller>,
        loopback: Option<WasapiLoopbackCapturer>,
    ) -> Self {
        Self {
            vad: Arc::new(Mutex::new(vad)),
            denoiser: Arc::new(Mutex::new(denoiser)),
            turn_shadow: Arc::new(Mutex::new(turn_shadow)),
            aec: Arc::new(Mutex::new(aec)),
            loopback: Arc::new(Mutex::new(loopback)),
            #[cfg(any(test, feature = "test-voice-hooks"))]
            test_vad: None,
        }
    }

    /// Fork the process-level model holders into state owned by one desktop session.
    pub async fn from_app_state(state: &AppState) -> Self {
        Self::from_app_state_with_options(state, VoiceSessionOptions::desktop()).await
    }

    /// Fork the process-level model holders into state owned by one session with explicit AEC/loopback options.
    pub async fn from_app_state_with_options(
        state: &AppState,
        options: VoiceSessionOptions,
    ) -> Self {
        let vad = state.vad.lock().await.as_ref().map(VadEngine::fork_session);
        let denoiser = state
            .denoiser
            .lock()
            .await
            .as_ref()
            .map(GtcrnDenoiser::fork_session);
        let turn_shadow = state
            .turn_shadow
            .lock()
            .await
            .as_ref()
            .map(SmartTurnClassifier::fork_session);
        let aec = match options.aec_override {
            Some(false) => None,
            Some(true) => Some(SelfEchoCanceller::new()),
            None => state
                .aec
                .lock()
                .await
                .as_ref()
                .map(|_| SelfEchoCanceller::new()),
        };

        let aec_arc = Arc::new(Mutex::new(aec));
        let loopback = if options.enable_wasapi_loopback
            && aec_arc.lock().map(|g| g.is_some()).unwrap_or(false)
        {
            match WasapiLoopbackCapturer::start(Arc::clone(&aec_arc)) {
                Ok(capturer) => {
                    tracing::info!(
                        device = capturer.device_name(),
                        sample_rate = capturer.sample_rate(),
                        channels = capturer.channels(),
                        "WASAPI loopback audio capture active for AEC3"
                    );
                    Some(capturer)
                }
                Err(err) => {
                    tracing::warn!(
                        "Could not start WASAPI loopback capture: {err}; continuing with software TTS reference only"
                    );
                    None
                }
            }
        } else {
            None
        };

        Self {
            vad: Arc::new(Mutex::new(vad)),
            denoiser: Arc::new(Mutex::new(denoiser)),
            turn_shadow: Arc::new(Mutex::new(turn_shadow)),
            aec: aec_arc,
            loopback: Arc::new(Mutex::new(loopback)),
            #[cfg(any(test, feature = "test-voice-hooks"))]
            test_vad: None,
        }
    }

    #[cfg(any(test, feature = "test-voice-hooks"))]
    #[doc(hidden)]
    pub fn with_test_vad(mut self, hook: TestVadHook) -> Self {
        self.test_vad = Some(hook);
        self
    }

    /// Kiểm tra phiên này có đang bật AEC3 phần mềm hay không.
    pub fn has_aec(&self) -> bool {
        self.aec.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    pub fn evaluate_turn(&self, samples: &[f32]) -> Option<Result<AdaptiveTurnDecision, String>> {
        let guard = self.turn_shadow.lock().ok()?;
        guard.as_ref().map(|c| c.evaluate_turn(samples))
    }

    pub fn force_vad_speech_end(&self) {
        if let Ok(mut guard) = self.vad.lock()
            && let Some(vad) = guard.as_mut()
        {
            vad.force_speech_end();
        }
    }

    pub fn loopback_capturer(&self) -> Option<WasapiLoopbackCapturer> {
        self.loopback.lock().ok().and_then(|g| g.clone())
    }

    pub fn aec_handle(&self) -> SessionAec {
        Arc::clone(&self.aec)
    }

    pub fn reset_aec(&self) {
        if let Ok(mut guard) = self.aec.lock()
            && let Some(aec) = guard.as_mut()
        {
            aec.reset();
        }
    }

    pub fn reset_vad(&self) {
        if let Ok(mut guard) = self.vad.lock() {
            let Some(vad) = guard.as_mut() else {
                return;
            };
            vad.reset();
        }
    }

    pub fn reset_denoiser(&self) {
        if let Ok(mut guard) = self.denoiser.lock() {
            let Some(denoiser) = guard.as_mut() else {
                return;
            };
            denoiser.reset();
        }
    }

    /// Reset all DSP audio pipeline components (VAD recurrent state, GTCRN denoiser caches, and AEC render history).
    pub fn reset_dsp(&self) {
        self.reset_vad();
        self.reset_denoiser();
        self.reset_aec();
    }

    pub fn clear_aec_render(&self) {
        if let Ok(mut guard) = self.aec.lock()
            && let Some(aec) = guard.as_mut()
        {
            aec.clear_render();
        }
    }

    /// Run the synchronous capture chain. Call only from `spawn_blocking`.
    pub fn process_mic(&self, samples: Vec<f32>) -> Result<MicProcessingResult, String> {
        let mut working = samples;

        {
            let mut guard = self
                .aec
                .lock()
                .map_err(|_| "WebSocket AEC mutex poisoned".to_string())?;
            if let Some(aec) = guard.as_mut() {
                match aec.process_capture(&working) {
                    Ok(output) => working = output,
                    Err(error) => tracing::error!("AEC process_capture failed: {}", error),
                }
            }
        }

        {
            let mut guard = self
                .denoiser
                .lock()
                .map_err(|_| "WebSocket denoiser mutex poisoned".to_string())?;
            if let Some(denoiser) = guard.as_mut() {
                match denoiser.process_audio(&working) {
                    Ok(output) => working = output,
                    Err(error) => tracing::error!("GTCRN denoise failed: {}", error),
                }
            }
        }

        #[cfg(any(test, feature = "test-voice-hooks"))]
        if let Some(ref hook) = self.test_vad {
            return Ok((hook(&working), working));
        }

        let events = {
            let mut guard = self
                .vad
                .lock()
                .map_err(|_| "WebSocket VAD mutex poisoned".to_string())?;
            match guard.as_mut() {
                Some(vad) => vad.process_audio(&working)?,
                None => Vec::new(),
            }
        };

        Ok((events, working))
    }
}

#[cfg(test)]
mod tests {
    use super::{TurnAudioAction, TurnAudioBuffer, VoiceSessionAudio};
    use crate::webrtc::aec::SelfEchoCanceller;
    use crate::webrtc::vad::VadEvent;
    use std::sync::Arc;

    #[test]
    fn websocket_sessions_never_share_aec_state() {
        let session_a = VoiceSessionAudio::new(None, None, Some(SelfEchoCanceller::new()));
        let session_b = VoiceSessionAudio::new(None, None, Some(SelfEchoCanceller::new()));

        let aec_a = session_a.aec_handle();
        let aec_b = session_b.aec_handle();

        assert!(
            !Arc::ptr_eq(&aec_a, &aec_b),
            "TTS render/capture state must be owned by one WebSocket only"
        );
    }

    #[test]
    fn turn_audio_uses_historical_pre_roll_and_keeps_each_chunk_once() {
        let mut buffer = TurnAudioBuffer::new(300);
        assert!(buffer.ingest(&vec![1.0; 300], &[]).is_empty());

        let started = buffer.ingest(&vec![2.0; 800], &[VadEvent::SpeechStart]);
        assert!(matches!(started.as_slice(), [TurnAudioAction::Started]));
        assert!(buffer.ingest(&vec![3.0; 200], &[]).is_empty());

        let ended = buffer.ingest(&vec![4.0; 500], &[VadEvent::SpeechEnd]);
        let [TurnAudioAction::Ended(audio)] = ended.as_slice() else {
            panic!("SpeechEnd must emit exactly one completed turn");
        };

        // 300 pre-roll + 800 start + 200 mid + 500 end = 1800 samples (>= MIN_TURN_SAMPLES 1600)
        assert_eq!(audio.len(), 1800);
        assert_eq!(&audio[..300], &[1.0; 300]);
        assert_eq!(&audio[300..1100], &[2.0; 800]);
        assert_eq!(&audio[1100..1300], &[3.0; 200]);
        assert_eq!(&audio[1300..], &[4.0; 500]);

        assert!(buffer.ingest(&vec![5.0; 300], &[]).is_empty());
        assert!(matches!(
            buffer
                .ingest(&vec![6.0; 800], &[VadEvent::SpeechStart])
                .as_slice(),
            [TurnAudioAction::Started]
        ));
        let next_ended = buffer.ingest(&vec![7.0; 800], &[VadEvent::SpeechEnd]);
        let [TurnAudioAction::Ended(next_audio)] = next_ended.as_slice() else {
            panic!("next SpeechEnd must emit exactly one completed turn");
        };

        // 300 pre-roll + 800 start + 800 end = 1900 samples (>= MIN_TURN_SAMPLES 1600)
        assert_eq!(next_audio.len(), 1900);
        assert_eq!(&next_audio[..300], &[5.0; 300]);
        assert_eq!(&next_audio[300..1100], &[6.0; 800]);
        assert_eq!(&next_audio[1100..], &[7.0; 800]);
    }

    #[test]
    fn turn_audio_terminates_when_exceeding_max_turn_samples_ceiling() {
        let mut buffer = TurnAudioBuffer::new(1536);
        let chunk = vec![0.2f32; 1600];

        // 60 seconds of continuous speech = 600 chunks of 1600 samples = 960,000 samples.
        // Chunk 0 has SpeechStart, subsequent chunks have empty VAD events &[] (VAD stuck in speech mode).
        let mut ended_turns = Vec::new();
        let mut started_count = 0usize;

        for chunk_idx in 0..600 {
            let events = if chunk_idx == 0 {
                vec![VadEvent::SpeechStart]
            } else {
                vec![]
            };

            let actions = buffer.ingest(&chunk, &events);

            for action in actions {
                match action {
                    TurnAudioAction::Started => started_count += 1,
                    TurnAudioAction::Ended(audio) => ended_turns.push(audio),
                    TurnAudioAction::SilenceProbe { .. } => {}
                    TurnAudioAction::SpeculativePrefill { .. } => {}
                    TurnAudioAction::SpeechResumed => {}
                }
            }
        }

        // Exactly 3 turns must terminate across 60 seconds (at chunks 200, 400, 600)
        assert_eq!(
            ended_turns.len(),
            3,
            "60s continuous speech must emit exactly 3 turns"
        );
        // Silent re-arming must NOT emit Started actions on ceiling transitions (Started count remains 1)
        assert_eq!(
            started_count, 1,
            "Must only emit the initial Started action (silent re-arming emits no Started)"
        );

        let mut total_samples = 0;
        for (idx, turn) in ended_turns.iter().enumerate() {
            assert_eq!(
                turn.len(),
                TurnAudioBuffer::MAX_TURN_SAMPLES,
                "Turn {} must terminate at exactly MAX_TURN_SAMPLES (320,000 samples)",
                idx + 1
            );
            total_samples += turn.len();
        }
        assert_eq!(
            total_samples, 960_000,
            "Total samples across all 3 turns must equal 960,000 (zero sample drop)"
        );

        // Test trailing SpeechEnd with < 1600 samples:
        // Turn 4 is currently active with 0 samples.
        // Ingest a sub-minimum chunk of 800 samples (< MIN_TURN_SAMPLES = 1600) with SpeechEnd.
        let small_chunk = vec![0.3f32; 800];
        let trailing_actions = buffer.ingest(&small_chunk, &[VadEvent::SpeechEnd]);
        // Must NOT emit Ended action because 800 < MIN_TURN_SAMPLES (1600)
        assert!(
            trailing_actions.is_empty(),
            "Trailing SpeechEnd with < 1600 samples must be filtered out"
        );

        // Verify the 800 samples were recycled into pre-roll:
        // When a new SpeechStart arrives, it should recover the recycled pre-roll samples.
        let new_start = buffer.ingest(&vec![0.5f32; 1600], &[VadEvent::SpeechStart]);
        assert_eq!(new_start, vec![TurnAudioAction::Started]);
        let next_turn_actions = buffer.ingest(&vec![0.5f32; 1600], &[VadEvent::SpeechEnd]);
        assert_eq!(next_turn_actions.len(), 1);
        let TurnAudioAction::Ended(ref next_audio) = next_turn_actions[0] else {
            panic!("Expected Ended turn");
        };
        // 800 pre-roll samples + 1600 start chunk + 1600 end chunk = 4000 samples
        assert_eq!(next_audio.len(), 800 + 1600 + 1600);
        assert_eq!(&next_audio[..800], &small_chunk[..]);
    }

    #[test]
    fn turn_audio_ingest_event_convenience_helper() {
        let mut buffer = TurnAudioBuffer::new(800);
        assert!(buffer.ingest_event(&vec![1.0; 800], None).is_none());
        assert_eq!(
            buffer.ingest_event(&vec![2.0; 800], Some(VadEvent::SpeechStart)),
            Some(TurnAudioAction::Started)
        );
        let ended = buffer.ingest_event(&vec![3.0; 800], Some(VadEvent::SpeechEnd));
        let Some(TurnAudioAction::Ended(audio)) = ended else {
            panic!("Expected Ended turn from helper");
        };
        assert_eq!(audio.len(), 2400);
    }

    #[test]
    fn voice_session_audio_aec_reset_and_clear_render() {
        let session = VoiceSessionAudio::new(None, None, Some(SelfEchoCanceller::new()));
        let aec_handle = session.aec_handle();
        {
            let mut guard = aec_handle.lock().unwrap();
            let aec = guard.as_mut().unwrap();
            aec.push_render(&[0.5; 320], 16000);
            assert_eq!(aec.render_queue_len(), 320);
        }

        session.clear_aec_render();
        {
            let guard = aec_handle.lock().unwrap();
            let aec = guard.as_ref().unwrap();
            assert_eq!(aec.render_queue_len(), 0);
        }

        session.reset_aec();
    }

    #[test]
    fn test_turn_audio_buffer_silence_probe_and_force_end() {
        let mut buffer = TurnAudioBuffer::new(800);
        // Start speech
        let started = buffer.ingest(&vec![1.0; 800], &[VadEvent::SpeechStart]);
        assert_eq!(started, vec![TurnAudioAction::Started]);

        // Mid speech chunk
        let mid = buffer.ingest(&vec![2.0; 800], &[]);
        assert!(mid.is_empty());

        // Probe event at frame 6 (~192ms)
        let probe = buffer.ingest(
            &vec![0.0; 160],
            &[VadEvent::SilenceProbe {
                consecutive_silence_frames: 6,
            }],
        );
        assert_eq!(probe.len(), 1);
        let TurnAudioAction::SilenceProbe {
            consecutive_silence_frames,
            ref audio,
        } = probe[0]
        else {
            panic!("Expected SilenceProbe action");
        };
        assert_eq!(consecutive_silence_frames, 6);
        // 800 + 800 + 160 = 1760 samples
        assert_eq!(audio.len(), 1760);

        // Verify active buffer is STILL intact (not consumed by probe)
        assert!(buffer.active.is_some());

        // Stage 1 Fast Cutoff forces end
        let forced = buffer.force_end();
        assert!(forced.is_some());
        let forced_audio = forced.unwrap();
        assert_eq!(forced_audio.len(), 1760);
        assert!(buffer.active.is_none());
    }

    #[test]
    fn test_turn_audio_buffer_speculative_prefill_trigger() {
        let mut buffer = TurnAudioBuffer::new(800);
        // Start speech
        let started = buffer.ingest(&vec![1.0; 800], &[VadEvent::SpeechStart]);
        assert_eq!(started, vec![TurnAudioAction::Started]);

        // Mid speech
        let mid = buffer.ingest(&vec![2.0; 800], &[]);
        assert!(mid.is_empty());

        // At frame 4 (128 ms silence mark), SpeculativeProbe fires
        let spec = buffer.ingest(
            &vec![0.0; 160],
            &[VadEvent::SpeculativeProbe {
                consecutive_silence_frames: 4,
            }],
        );
        assert_eq!(spec.len(), 1);
        let TurnAudioAction::SpeculativePrefill {
            silence_frames,
            ref audio,
        } = spec[0]
        else {
            panic!("Expected SpeculativePrefill action at frame 4");
        };
        assert_eq!(silence_frames, 4);
        // 800 + 800 + 160 = 1760 samples
        assert_eq!(audio.len(), 1760);
        assert!(
            buffer.active.is_some(),
            "Buffer must remain active during speculative prefill"
        );

        // Next frame (frame 5) with empty events does NOT re-trigger speculative prefill
        let mid2 = buffer.ingest(&vec![0.0; 160], &[]);
        assert!(mid2.is_empty());

        // At frame 6 (~192ms mark), SilenceProbe fires
        let probe = buffer.ingest(
            &vec![0.0; 160],
            &[VadEvent::SilenceProbe {
                consecutive_silence_frames: 6,
            }],
        );
        assert_eq!(probe.len(), 1);
        assert!(matches!(
            probe[0],
            TurnAudioAction::SilenceProbe {
                consecutive_silence_frames: 6,
                ..
            }
        ));

        // Fast cutoff ends turn
        let ended = buffer.force_end();
        assert!(ended.is_some());
        assert_eq!(ended.unwrap().len(), 2080);
    }
}
