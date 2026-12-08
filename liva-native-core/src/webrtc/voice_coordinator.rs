//! voice_coordinator.rs — In-Process Voice and Audio Coordination
//! =============================================================
//! Replaces legacy loopback TCP WebSocket transport with a transport-agnostic
//! in-process voice coordinator for Tauri v2 native IPC Channels.
//!
//! Encapsulates WebRTCActor, Session-scoped DSP (AEC3, GTCRN, VAD), TurnAudioBuffer,
//! Smart-turn classification, WakeGate, and strongly-typed VoiceIpcEvent streaming.

use crate::AppState;
use crate::webrtc::frame::{
    OP_FLUSH, OP_SPEAKER_OUT, OP_VISME, SpeakerEpochGate, VoiceFrame, speaker_turn_epoch,
};
use crate::webrtc::pipeline::{PipelineState, VoiceOutbound, WebRTCActor, WebRTCPipelineHandle};
use crate::webrtc::session::{
    TurnAudioAction, TurnAudioBuffer, VoiceSessionAudio, VoiceSessionOptions,
};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::sync::mpsc;
use tracing::{error, info};

/// Strongly-typed IPC events streamed from native core to frontend UI via Tauri v2 Channel.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", content = "data")]
pub enum VoiceIpcEvent {
    #[serde(alias = "speaker")]
    Speaker {
        turn_epoch: u32,
        #[serde(default)]
        seq_id: u32,
        sample_rate: u32,
        samples: Vec<f32>,
    },
    #[serde(alias = "viseme")]
    Viseme {
        turn_epoch: u64,
        base_seq_id: u32,
        visemes: serde_json::Value,
    },
    #[serde(alias = "flush")]
    Flush { seq_id: u32 },
    #[serde(alias = "text_event", alias = "textevent")]
    TextEvent {
        event: String,
        payload: serde_json::Value,
    },
}

/// Response returned from `voice_wake_probe` command.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WakeProbeResponse {
    pub matched: bool,
    pub score: Option<f32>,
    pub transcript: String,
    pub tier: String,
    pub seq_id: u32,
}

enum DataMessage {
    Speaker(Option<VoiceFrame>),
    Text(Option<String>),
}

const CUP_SPEAKER_BACKPRESSURE_TIMEOUT: Duration = Duration::from_secs(15);

pub type VoiceEventSink = Arc<dyn Fn(VoiceIpcEvent) + Send + Sync>;

/// Kênh truyền media có backpressure thực sự + callback `FLUSH` tức thì cho phiên Cốc (N2/N3).
#[derive(Clone)]
pub struct VoiceAsyncMediaSink {
    pub media_tx: mpsc::Sender<VoiceIpcEvent>,
    pub on_flush: Arc<dyn Fn(u32) + Send + Sync>,
}

/// In-process Voice Coordinator managing WebRTCActor and audio pipeline.
pub struct VoiceCoordinator {
    state: Arc<AppState>,
    pipeline_handle: WebRTCPipelineHandle,
    voice_session: VoiceSessionAudio,
    turn_audio: Arc<Mutex<TurnAudioBuffer>>,
    wake_gate: Arc<Mutex<crate::wake::WakeGate>>,
    event_sink: Arc<RwLock<Option<VoiceEventSink>>>,
    actor_handle: tokio::task::JoinHandle<()>,
    forwarder_handle: tokio::task::JoinHandle<()>,
    #[cfg(any(test, feature = "test-voice-hooks"))]
    test_stt_wake: Option<crate::webrtc::pipeline::TestSttHook>,
    #[cfg(any(test, feature = "test-voice-hooks"))]
    on_wake_detected: Option<crate::webrtc::pipeline::TestWakeHitHook>,
}

impl VoiceCoordinator {
    /// Create a new VoiceCoordinator bound to the given AppState and conversation_id.
    pub async fn new(state: Arc<AppState>, conversation_id: String) -> Self {
        Self::with_options(state, conversation_id, VoiceSessionOptions::desktop(), None).await
    }

    /// Create a new VoiceCoordinator with an initial event sink callback.
    pub async fn with_event_sink(
        state: Arc<AppState>,
        conversation_id: String,
        event_sink: VoiceEventSink,
    ) -> Self {
        Self::with_options(
            state,
            conversation_id,
            VoiceSessionOptions::desktop(),
            Some(event_sink),
        )
        .await
    }

    /// Create a VoiceCoordinator with explicit session options (e.g. Cup `hardware_aec`).
    pub async fn with_options(
        state: Arc<AppState>,
        conversation_id: String,
        options: VoiceSessionOptions,
        initial_sink: Option<VoiceEventSink>,
    ) -> Self {
        Self::build_coordinator_internal(
            state,
            conversation_id,
            options,
            initial_sink,
            None,
            #[cfg(any(test, feature = "test-voice-hooks"))]
            None,
        )
        .await
    }

    /// Tạo VoiceCoordinator dùng kênh async có backpressure cho Cốc (N2/N3).
    pub async fn with_async_media_sink(
        state: Arc<AppState>,
        conversation_id: String,
        options: VoiceSessionOptions,
        async_sink: VoiceAsyncMediaSink,
    ) -> Self {
        Self::build_coordinator_internal(
            state,
            conversation_id,
            options,
            None,
            Some(async_sink),
            #[cfg(any(test, feature = "test-voice-hooks"))]
            None,
        )
        .await
    }

    #[cfg(any(test, feature = "test-voice-hooks"))]
    #[doc(hidden)]
    pub async fn with_options_and_test_hooks(
        state: Arc<AppState>,
        conversation_id: String,
        options: VoiceSessionOptions,
        initial_sink: Option<VoiceEventSink>,
        hooks: crate::webrtc::pipeline::TestVoiceHooks,
    ) -> Self {
        Self::build_coordinator_internal(
            state,
            conversation_id,
            options,
            initial_sink,
            None,
            Some(hooks),
        )
        .await
    }

    #[cfg(any(test, feature = "test-voice-hooks"))]
    #[doc(hidden)]
    pub async fn with_async_media_sink_and_test_hooks(
        state: Arc<AppState>,
        conversation_id: String,
        options: VoiceSessionOptions,
        async_sink: VoiceAsyncMediaSink,
        hooks: crate::webrtc::pipeline::TestVoiceHooks,
    ) -> Self {
        Self::build_coordinator_internal(
            state,
            conversation_id,
            options,
            None,
            Some(async_sink),
            Some(hooks),
        )
        .await
    }

    async fn build_coordinator_internal(
        state: Arc<AppState>,
        conversation_id: String,
        options: VoiceSessionOptions,
        initial_sink: Option<VoiceEventSink>,
        async_sink: Option<VoiceAsyncMediaSink>,
        #[cfg(any(test, feature = "test-voice-hooks"))] test_hooks: Option<
            crate::webrtc::pipeline::TestVoiceHooks,
        >,
    ) -> Self {
        let (speaker_tx, speaker_rx) = mpsc::channel::<VoiceFrame>(128);
        let (control_tx, control_rx) = mpsc::channel::<VoiceFrame>(16);
        let (text_tx, text_rx) = mpsc::channel::<String>(128);

        #[allow(unused_mut)]
        let mut voice_session =
            VoiceSessionAudio::from_app_state_with_options(state.as_ref(), options).await;
        #[cfg(any(test, feature = "test-voice-hooks"))]
        if let Some(vad_hook) = test_hooks.as_ref().and_then(|h| h.vad.clone()) {
            voice_session = voice_session.with_test_vad(vad_hook);
        }

        let mut outbound = VoiceOutbound::new(speaker_tx.clone(), control_tx.clone())
            .with_text_events(text_tx.clone());
        if async_sink.is_some() {
            outbound = outbound.with_speaker_backpressure_timeout(CUP_SPEAKER_BACKPRESSURE_TIMEOUT);
        }

        let (pipeline_handle, mut actor) = WebRTCActor::new(
            state.clone(),
            outbound,
            conversation_id,
            voice_session.aec_handle(),
        );
        actor = actor.with_voice_session(voice_session.clone());
        #[cfg(any(test, feature = "test-voice-hooks"))]
        let (test_wake_factory, test_stt_wake, on_wake_detected) = match test_hooks.as_ref() {
            Some(hooks) => (
                hooks.wake_gate_factory.clone(),
                hooks.stt.clone(),
                hooks.on_wake_detected.clone(),
            ),
            None => (None, None, None),
        };
        #[cfg(any(test, feature = "test-voice-hooks"))]
        if let Some(hooks) = test_hooks {
            actor = actor.with_test_hooks(hooks);
        }
        let actor_handle = tokio::spawn(actor.run());

        let event_sink = Arc::new(RwLock::new(initial_sink));
        let forwarder_handle = spawn_event_forwarder(
            speaker_rx,
            control_rx,
            text_rx,
            Arc::clone(&event_sink),
            async_sink,
        );

        let mut turn_buffer = TurnAudioBuffer::new(1536);
        // R5-3: tắt mặc định (`LIVA_TURN_EXTEND_ENABLED`), chưa đo trên giọng thật.
        turn_buffer.set_turn_extension(
            crate::webrtc::turn_taking::turn_extend_enabled(),
            crate::webrtc::turn_taking::TURN_EXTEND_MAX_MS,
        );
        let turn_audio = Arc::new(Mutex::new(turn_buffer));
        #[cfg(any(test, feature = "test-voice-hooks"))]
        let initial_wake_gate = match test_wake_factory {
            Some(factory) => factory(),
            None => crate::wake::WakeGate::from_env(),
        };
        #[cfg(not(any(test, feature = "test-voice-hooks")))]
        let initial_wake_gate = crate::wake::WakeGate::from_env();
        let wake_gate = Arc::new(Mutex::new(initial_wake_gate));

        Self {
            state,
            pipeline_handle,
            voice_session,
            turn_audio,
            wake_gate,
            event_sink,
            actor_handle,
            forwarder_handle,
            #[cfg(any(test, feature = "test-voice-hooks"))]
            test_stt_wake,
            #[cfg(any(test, feature = "test-voice-hooks"))]
            on_wake_detected,
        }
    }

    /// Register or replace the event sink callback.
    pub fn subscribe(&self, sink: VoiceEventSink) {
        if let Ok(mut guard) = self.event_sink.write() {
            *guard = Some(sink);
        }
    }

    /// Clear the registered event sink callback.
    pub fn unsubscribe(&self) {
        if let Ok(mut guard) = self.event_sink.write() {
            *guard = None;
        }
    }

    /// Dispatch an arbitrary text event through the IPC event sink.
    pub fn send_text_event(&self, event: &str, payload: serde_json::Value) {
        self.emit_event(VoiceIpcEvent::TextEvent {
            event: event.to_string(),
            payload,
        });
    }

    /// Cập nhật nóng ngưỡng tin cậy của classifier đánh thức trên `WakeGate` đang chạy (K88 / N61).
    pub fn set_wake_threshold(&self, threshold: f32) -> Result<f32, String> {
        let mut gate = self
            .wake_gate
            .lock()
            .map_err(|_| "WakeGate lock poisoned".to_string())?;
        gate.set_model_threshold(threshold)
    }

    /// Ảnh chụp trạng thái thực tế của `WakeGate` (chế độ, có dùng ONNX classifier không, ngưỡng hiện tại).
    pub fn wake_status_snapshot(&self) -> serde_json::Value {
        match self.wake_gate.lock() {
            Ok(gate) => serde_json::json!({
                "wakeMode": gate.mode_str(),
                "wakeUsesModel": gate.uses_model(),
                "wakeModelThreshold": gate.model_threshold(),
            }),
            Err(_) => serde_json::json!({
                "wakeMode": crate::wake::configured_wake_mode_str(),
                "wakeUsesModel": false,
                "wakeModelThreshold": crate::wake::configured_wake_threshold().0,
            }),
        }
    }

    /// Helper to dispatch event to subscriber.
    fn emit_event(&self, event: VoiceIpcEvent) {
        if let Ok(guard) = self.event_sink.read() {
            if let Some(ref sink) = *guard {
                sink(event);
            }
        }
    }

    /// Ingest a microphone audio chunk (16kHz mono PCM f32) into the voice pipeline.
    pub async fn ingest_mic_chunk(&self, _seq_id: u32, samples: Vec<f32>) -> Result<(), String> {
        if samples.is_empty() {
            return Ok(());
        }

        let voice_session_capture = self.voice_session.clone();
        let samples_vec = samples;
        let (events, cleaned_samples) =
            tokio::task::spawn_blocking(move || voice_session_capture.process_mic(samples_vec))
                .await
                .map_err(|e| format!("Audio pipeline task panicked: {e}"))??;

        if let Ok(mut gate) = self.wake_gate.lock() {
            if let Some((name, score)) = gate.check_streaming(&cleaned_samples) {
                info!(
                    "Wake word detected (streaming classifier): {} ({:.3})",
                    name, score
                );
                #[cfg(any(test, feature = "test-voice-hooks"))]
                if let Some(hook) = self.on_wake_detected.as_ref() {
                    hook(&name, score);
                }
            }
        }

        let vad_events = events
            .into_iter()
            .map(|(event, _confidence)| event)
            .collect::<Vec<_>>();
        let actions = {
            let mut turn_guard = self
                .turn_audio
                .lock()
                .map_err(|_| "TurnAudioBuffer lock poisoned".to_string())?;
            turn_guard.ingest(&cleaned_samples, &vad_events)
        };

        // N24: đoạn nói đủ khung có tiếng. Gửi SAU khi `Started` (cùng chunk) đã
        // thành `on_vad_start`, nên đặt trước vòng lặp sẽ sai thứ tự; actor bỏ
        // qua nếu không có `VadStart` đang chờ.
        let sustained = vad_events
            .iter()
            .any(|e| matches!(e, crate::webrtc::vad::VadEvent::SpeechSustained { .. }));

        // N24: lúc Lyra đang nói và có ngưỡng ngắt lời, TTS còn phát tiếp nếu chỉ
        // là tiếng động ngắn; giữ tham chiếu AEC tới khi `SpeechSustained` xác
        // nhận ngắt lời thật (xoá sau vòng lặp).
        let tts_speaking_with_hold = self.pipeline_handle.state() == PipelineState::TtsSpeaking
            && !crate::webrtc::vad::barge_in_min_duration().is_zero();

        for action in actions {
            match action {
                TurnAudioAction::Started => {
                    if !tts_speaking_with_hold {
                        self.voice_session.clear_aec_render();
                    }
                    let is_awake = self.wake_gate.lock().map(|g| g.is_awake()).unwrap_or(true);
                    if is_awake {
                        if let Err(e) = self.pipeline_handle.on_vad_start() {
                            error!("Failed on_vad_start: {e}");
                        }
                    }
                }
                TurnAudioAction::SpeculativePrefill {
                    silence_frames,
                    audio,
                } => {
                    let silence_duration_ms = (silence_frames as u64) * 32;
                    info!(
                        "[smart-turn:adaptive] Speculative early token flush at {}ms mark ({} samples)",
                        silence_duration_ms,
                        audio.len()
                    );
                    self.emit_event(VoiceIpcEvent::TextEvent {
                        event: "voice:turn_arbitration".to_string(),
                        payload: serde_json::json!({
                            "stage": "speculative_prefill",
                            "confidence_score": 0.0,
                            "silence_duration_ms": silence_duration_ms,
                            "is_turn_complete": false
                        }),
                    });

                    let state_stt = self.state.clone();
                    let pipeline_handle = self.pipeline_handle.clone();
                    let audio_for_spec = audio.clone();

                    tokio::spawn(async move {
                        let partial = tokio::task::spawn_blocking(move || {
                            let mut stt = match state_stt.stt.try_lock() {
                                Ok(m) => m,
                                Err(_) => return None,
                            };
                            stt.feed_full_utterance(&audio_for_spec, false)
                                .ok()
                                .flatten()
                        })
                        .await
                        .ok()
                        .flatten();

                        if let Some(prompt) = partial {
                            if !prompt.trim().is_empty() {
                                let _ = pipeline_handle.on_speculative_prefill(prompt);
                            }
                        }
                    });
                }
                TurnAudioAction::SpeechResumed => {
                    if let Err(e) = self.pipeline_handle.on_cancel_prefill_ahead() {
                        error!("Failed on_cancel_prefill_ahead: {e}");
                    }
                }
                TurnAudioAction::SilenceProbe {
                    consecutive_silence_frames,
                    audio,
                } => {
                    let voice_session_turn = self.voice_session.clone();
                    let audio_for_turn = audio.clone();
                    let probe_start = std::time::Instant::now();

                    let decision = tokio::task::spawn_blocking(move || {
                        voice_session_turn.evaluate_turn(&audio_for_turn)
                    })
                    .await
                    .ok()
                    .flatten();

                    // R5-3: nhớ kết quả "chưa xong" để `TurnAudioBuffer` giữ lượt khi
                    // VAD báo hết tiếng nói (chỉ có tác dụng khi cờ bật).
                    let incomplete = matches!(
                        decision,
                        Some(Ok(
                            crate::webrtc::turn_shadow::AdaptiveTurnDecision::Incomplete { .. }
                        ))
                    );
                    if let Ok(mut turn_guard) = self.turn_audio.lock() {
                        turn_guard.note_turn_incomplete(incomplete);
                    }

                    let inference_duration_ms = probe_start.elapsed().as_secs_f64() * 1000.0;
                    let silence_duration_ms = (consecutive_silence_frames as u64) * 32;
                    let t_gate_ms = (silence_duration_ms as f64) + inference_duration_ms;
                    let sla_met = t_gate_ms <= crate::webrtc::turn_taking::SLA_DEADLINE_MS;

                    match decision {
                        Some(Ok(
                            crate::webrtc::turn_shadow::AdaptiveTurnDecision::ImmediateCutoff {
                                probability,
                            },
                        )) => {
                            info!(
                                "[smart-turn:adaptive] early cutoff at frame {} (p={:.3} > 0.92, silence: ~{}ms, T_gate: {:.2}ms, SLA: {})",
                                consecutive_silence_frames,
                                probability,
                                silence_duration_ms,
                                t_gate_ms,
                                if sla_met { "PASS" } else { "EXCEEDED" }
                            );

                            self.emit_event(VoiceIpcEvent::TextEvent {
                                event: "voice:turn_arbitration".to_string(),
                                payload: serde_json::json!({
                                    "stage": "stage_1_fast",
                                    "confidence_score": probability,
                                    "silence_duration_ms": silence_duration_ms,
                                    "inference_duration_ms": inference_duration_ms,
                                    "t_gate_ms": t_gate_ms,
                                    "sla_met": sla_met,
                                    "is_turn_complete": true
                                }),
                            });

                            let speech_audio = {
                                let mut turn_guard = self
                                    .turn_audio
                                    .lock()
                                    .map_err(|_| "TurnAudioBuffer lock poisoned".to_string())?;
                                turn_guard.force_end().unwrap_or(audio)
                            };
                            self.voice_session.force_vad_speech_end();

                            let (is_awake, uses_stt) = if let Ok(gate) = self.wake_gate.lock() {
                                (gate.is_awake(), gate.uses_stt_confirm())
                            } else {
                                (true, false)
                            };

                            if is_awake {
                                if let Ok(mut gate) = self.wake_gate.lock() {
                                    gate.note_activity();
                                }
                                if let Err(e) = self.pipeline_handle.on_vad_end(speech_audio) {
                                    error!("Failed on_vad_end in Stage 1 Fast Cutoff: {e}");
                                }
                            } else if uses_stt {
                                let state_wake = self.state.clone();
                                let audio_for_stt = speech_audio.clone();
                                #[cfg(any(test, feature = "test-voice-hooks"))]
                                let stt_hook = self.test_stt_wake.clone();
                                let transcript = tokio::task::spawn_blocking(move || {
                                    #[cfg(any(test, feature = "test-voice-hooks"))]
                                    if let Some(hook) = stt_hook {
                                        return hook(&audio_for_stt);
                                    }
                                    let mut stt = state_wake.stt.blocking_lock();
                                    stt.transcribe_for_wake(&audio_for_stt)
                                })
                                .await;

                                if let Ok(Ok(Some(text))) = transcript {
                                    let woken = self
                                        .wake_gate
                                        .lock()
                                        .map(|mut g| g.try_wake(&text))
                                        .unwrap_or(false);
                                    if woken {
                                        info!(
                                            chars = text.chars().count(),
                                            "Wake word detected (tier-2 STT)"
                                        );
                                        if let Err(e) =
                                            self.pipeline_handle.on_vad_end(speech_audio)
                                        {
                                            error!("Failed on_vad_end: {e}");
                                        }
                                    }
                                }
                            }
                        }
                        Some(Ok(
                            crate::webrtc::turn_shadow::AdaptiveTurnDecision::HesitationWait {
                                probability,
                            },
                        )) => {
                            info!(
                                "[smart-turn:adaptive] model says hesitation at frame {} (p={:.3}); only logged, turn still ends when VAD counts 14 frames",
                                consecutive_silence_frames, probability
                            );
                            self.emit_event(VoiceIpcEvent::TextEvent {
                                event: "voice:turn_arbitration".to_string(),
                                payload: serde_json::json!({
                                    "stage": "stage_2_hold",
                                    "confidence_score": probability,
                                    "silence_duration_ms": silence_duration_ms,
                                    "inference_duration_ms": inference_duration_ms,
                                    "t_gate_ms": t_gate_ms,
                                    "sla_met": sla_met,
                                    "is_turn_complete": false
                                }),
                            });
                        }
                        Some(Ok(
                            crate::webrtc::turn_shadow::AdaptiveTurnDecision::Incomplete {
                                probability,
                            },
                        )) => {
                            info!(
                                "[smart-turn:adaptive] model says incomplete utterance (p={:.3} < 0.50); only logged, turn still ends when VAD counts 14 frames",
                                probability
                            );
                            self.emit_event(VoiceIpcEvent::TextEvent {
                                event: "voice:turn_arbitration".to_string(),
                                payload: serde_json::json!({
                                    "stage": "stage_2_hold",
                                    "confidence_score": probability,
                                    "silence_duration_ms": silence_duration_ms,
                                    "inference_duration_ms": inference_duration_ms,
                                    "t_gate_ms": t_gate_ms,
                                    "sla_met": sla_met,
                                    "is_turn_complete": false
                                }),
                            });
                        }
                        _ => {}
                    }
                }
                TurnAudioAction::Ended(speech_audio) => {
                    if speech_audio.is_empty() {
                        continue;
                    }
                    let silence_duration_ms = 14u64 * 32;
                    info!(
                        "[smart-turn:adaptive] VAD silence timeout at frame 14 (~{}ms)",
                        silence_duration_ms
                    );
                    self.emit_event(VoiceIpcEvent::TextEvent {
                        event: "voice:turn_arbitration".to_string(),
                        payload: serde_json::json!({
                            "stage": "stage_3_timeout",
                            "confidence_score": 0.0,
                            "silence_duration_ms": silence_duration_ms,
                            "inference_duration_ms": 0.0,
                            "t_gate_ms": silence_duration_ms as f64,
                            "sla_met": false,
                            "is_turn_complete": true
                        }),
                    });

                    let (is_awake, uses_stt) = if let Ok(gate) = self.wake_gate.lock() {
                        (gate.is_awake(), gate.uses_stt_confirm())
                    } else {
                        (true, false)
                    };

                    if is_awake {
                        if let Ok(mut gate) = self.wake_gate.lock() {
                            gate.note_activity();
                        }
                        if let Err(e) = self.pipeline_handle.on_vad_end(speech_audio) {
                            error!("Failed on_vad_end in Stage 3 Timeout: {e}");
                        }
                    } else if uses_stt {
                        let state_wake = self.state.clone();
                        let audio_for_stt = speech_audio.clone();
                        #[cfg(any(test, feature = "test-voice-hooks"))]
                        let stt_hook = self.test_stt_wake.clone();
                        let transcript = tokio::task::spawn_blocking(move || {
                            #[cfg(any(test, feature = "test-voice-hooks"))]
                            if let Some(hook) = stt_hook {
                                return hook(&audio_for_stt);
                            }
                            let mut stt = state_wake.stt.blocking_lock();
                            stt.transcribe_for_wake(&audio_for_stt)
                        })
                        .await;

                        if let Ok(Ok(Some(text))) = transcript {
                            let woken = self
                                .wake_gate
                                .lock()
                                .map(|mut g| g.try_wake(&text))
                                .unwrap_or(false);
                            if woken {
                                info!(
                                    chars = text.chars().count(),
                                    "Wake word detected (tier-2 STT)"
                                );
                                if let Err(e) = self.pipeline_handle.on_vad_end(speech_audio) {
                                    error!("Failed on_vad_end: {e}");
                                }
                            }
                        }
                    }
                }
            }
        }

        if sustained && tts_speaking_with_hold {
            self.voice_session.clear_aec_render();
        }
        if sustained && let Err(e) = self.pipeline_handle.on_speech_sustained() {
            error!("Failed on_speech_sustained: {e}");
        }

        Ok(())
    }

    /// Evaluate candidate utterance for wake-word activation (widget probe).
    ///
    /// C30b: chỉ chạy tầng 1 (ONNX classifier `score_clip`) khi `WakeGate::uses_model()`
    /// là `true` (`WakeMode::TrainedModel | WakeMode::Hybrid`). Ở `WakeMode::AsrPrefix`
    /// và `WakeMode::Off`, bỏ hẳn `score_clip` để vừa không cho classifier tự kích hoạt
    /// vượt qua STT (nguyên nhân 21.96 FPPH trên nhạc nền đo ở C30), vừa tránh nạp lười
    /// file `.onnx` và tốn CPU khi người dùng chọn chế độ chỉ dùng STT/tắt.
    pub async fn evaluate_wake_probe(
        &self,
        seq_id: u32,
        samples: Vec<f32>,
    ) -> Result<WakeProbeResponse, String> {
        let state_probe = self.state.clone();
        Self::evaluate_wake_probe_with(
            &self.wake_gate,
            |evt| self.emit_event(evt),
            seq_id,
            samples,
            |gate, audio| gate.score_clip(audio),
            move |audio_for_stt| async move {
                let transcript = tokio::task::spawn_blocking(move || {
                    let mut stt = state_probe.stt.blocking_lock();
                    stt.transcribe_for_wake(&audio_for_stt)
                })
                .await;

                match transcript {
                    Ok(Ok(Some(text))) => Some(text),
                    _ => None,
                }
            },
        )
        .await
    }

    async fn evaluate_wake_probe_with<FScore, FStt, FutStt>(
        wake_gate: &Arc<Mutex<crate::wake::WakeGate>>,
        emit: impl Fn(VoiceIpcEvent),
        seq_id: u32,
        samples: Vec<f32>,
        mut score_clip: FScore,
        transcribe: FStt,
    ) -> Result<WakeProbeResponse, String>
    where
        FScore: FnMut(&mut crate::wake::WakeGate, &[f32]) -> Option<(String, f32)>,
        FStt: FnOnce(Vec<f32>) -> FutStt,
        FutStt: std::future::Future<Output = Option<String>>,
    {
        const WAKE_PROBE_MIN_SECS: f32 = 0.3;
        const WAKE_PROBE_MAX_SECS: f32 = 4.0;

        let duration_secs = samples.len() as f32 / 16_000.0;
        if !(WAKE_PROBE_MIN_SECS..=WAKE_PROBE_MAX_SECS).contains(&duration_secs) {
            let resp = WakeProbeResponse {
                matched: false,
                score: None,
                transcript: String::new(),
                tier: "length_rejected".to_string(),
                seq_id,
            };
            emit(VoiceIpcEvent::TextEvent {
                event: "wake_probe_rejected".to_string(),
                payload: serde_json::json!({
                    "source": "widget_probe",
                    "tier": "none",
                    "score": serde_json::Value::Null,
                    "transcript": "",
                    "seq_id": seq_id,
                }),
            });
            return Ok(resp);
        }

        let (uses_model, best_score, model_threshold) = {
            let mut gate = wake_gate
                .lock()
                .map_err(|_| "WakeGate lock poisoned".to_string())?;
            let uses_model = gate.uses_model();
            let best_score = if uses_model {
                score_clip(&mut gate, &samples)
            } else {
                None
            };
            (uses_model, best_score, gate.model_threshold())
        };

        let clip_score = if uses_model {
            best_score
                .clone()
                .filter(|(_, score)| score.is_finite() && *score > model_threshold)
        } else {
            None
        };

        let heard = if clip_score.is_some() {
            String::new()
        } else {
            transcribe(samples).await.unwrap_or_default()
        };

        let stt_matched = !heard.trim().is_empty()
            && wake_gate
                .lock()
                .map(|g| g.matches_phrase(&heard))
                .unwrap_or(false);
        let classifier_matched = uses_model && clip_score.is_some();
        let matched = classifier_matched || stt_matched;
        let tier = if classifier_matched {
            "classifier"
        } else {
            "stt"
        };
        let score = best_score.as_ref().map(|(_, s)| *s);

        if matched {
            info!("Wake word confirmed via {tier} (widget probe)");
        } else {
            info!(heard_chars = heard.chars().count(), "Wake probe rejected");
        }

        let resp = WakeProbeResponse {
            matched,
            score,
            transcript: heard.clone(),
            tier: tier.to_string(),
            seq_id,
        };

        emit(VoiceIpcEvent::TextEvent {
            event: if matched {
                "wake_word_triggered".to_string()
            } else {
                "wake_probe_rejected".to_string()
            },
            payload: serde_json::json!({
                "source": "widget_probe",
                "tier": tier,
                "score": score,
                "transcript": heard,
                "seq_id": seq_id,
            }),
        });

        Ok(resp)
    }

    /// Request immediate cancellation / barge-in cutoff.
    pub fn interrupt(&self) -> Result<(), String> {
        self.pipeline_handle.on_interrupted()
    }

    /// Client xác nhận đã phát xong gói `seq_id` của lượt `turn_epoch` (N23b).
    /// Không có lời gọi này thì không mệnh đề nào được tính là "đã nghe" và
    /// lượt bị ngắt lời không thêm tin `assistant` vào lịch sử. CHƯA CÓ nơi nào
    /// ở production gọi nó: chỗ nhận khung client (`lib.rs`/`engine.rs`, ngoài
    /// phạm vi N23b) phải chuyển khung 0x04 vào `on_client_frame`.
    pub fn ack_playing(&self, turn_epoch: u32, seq_id: u32) -> Result<(), String> {
        self.pipeline_handle.on_ack_playing(turn_epoch, seq_id)
    }

    /// Điểm vào cho khung nhận từ client: hiện chỉ xử lý `OP_ACK_PLAYING`.
    /// Trả `true` nếu là ack hợp lệ và đã xếp hàng; khung khác hoặc ack thiếu
    /// epoch → `false` (người gọi tiếp tục đường cũ).
    pub fn on_client_frame(&self, frame: &crate::webrtc::frame::VoiceFrame) -> bool {
        match crate::webrtc::frame::parse_ack_playing(frame) {
            Some((epoch, seq)) => self.ack_playing(epoch, seq).is_ok(),
            None => false,
        }
    }

    /// Speak text using the TTS synthesis pipeline.
    pub fn speak_text(&self, text: String) -> Result<(), String> {
        self.pipeline_handle.speak_text(text)
    }

    /// Query the current pipeline state.
    pub fn state(&self) -> PipelineState {
        self.pipeline_handle.state()
    }

    /// Subscribe to pipeline state changes.
    pub fn subscribe_state(&self) -> tokio::sync::watch::Receiver<PipelineState> {
        self.pipeline_handle.subscribe_state()
    }

    /// Subscribe to sequential pipeline state transitions without coalescing.
    pub fn subscribe_state_transitions(&self) -> tokio::sync::broadcast::Receiver<PipelineState> {
        self.pipeline_handle.subscribe_state_transitions()
    }

    /// Query the current active turn epoch.
    pub fn current_turn_epoch(&self) -> u32 {
        self.pipeline_handle.current_turn_epoch()
    }

    /// Inspect whether software AEC3 is enabled on this coordinator's session.
    pub fn has_aec(&self) -> bool {
        self.voice_session.has_aec()
    }

    /// Reset DSP states across session.
    pub fn reset_dsp(&self) -> Result<(), String> {
        self.pipeline_handle.reset_dsp()
    }
}

impl Drop for VoiceCoordinator {
    fn drop(&mut self) {
        self.actor_handle.abort();
        self.forwarder_handle.abort();
    }
}

async fn deliver_async_media(
    media_tx: &mpsc::Sender<VoiceIpcEvent>,
    on_flush: &Arc<dyn Fn(u32) + Send + Sync>,
    control_rx: &mut mpsc::Receiver<VoiceFrame>,
    control_open: &mut bool,
    epoch_gate: &mut SpeakerEpochGate,
    event: VoiceIpcEvent,
    event_epoch: u32,
) -> bool {
    loop {
        if event_epoch < epoch_gate.minimum_epoch() {
            return true;
        }
        tokio::select! {
            biased;
            maybe_ctrl = control_rx.recv(), if *control_open => {
                match maybe_ctrl {
                    Some(frame) => {
                        if frame.op_code == OP_FLUSH {
                            epoch_gate.observe_flush(frame.seq_id);
                            on_flush(frame.seq_id);
                        }
                    }
                    None => *control_open = false,
                }
            }
            permit = media_tx.reserve() => {
                match permit {
                    Ok(permit) => {
                        if event_epoch >= epoch_gate.minimum_epoch() {
                            permit.send(event);
                        }
                        return true;
                    }
                    Err(_) => return false,
                }
            }
        }
    }
}

fn spawn_event_forwarder(
    mut speaker_rx: mpsc::Receiver<VoiceFrame>,
    mut control_rx: mpsc::Receiver<VoiceFrame>,
    mut text_rx: mpsc::Receiver<String>,
    forwarder_sink: Arc<RwLock<Option<VoiceEventSink>>>,
    async_media_sink: Option<VoiceAsyncMediaSink>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut epoch_gate = SpeakerEpochGate::default();
        let mut control_open = true;
        let mut speaker_open = true;
        let mut text_open = true;

        while control_open || speaker_open || text_open {
            tokio::select! {
                biased;

                maybe_frame = control_rx.recv(), if control_open => {
                    match maybe_frame {
                        Some(frame) => {
                            if frame.op_code == OP_FLUSH {
                                epoch_gate.observe_flush(frame.seq_id);
                                if let Some(ref async_sink) = async_media_sink {
                                    (async_sink.on_flush)(frame.seq_id);
                                } else if let Ok(guard) = forwarder_sink.read()
                                    && let Some(ref sink) = *guard
                                {
                                    sink(VoiceIpcEvent::Flush { seq_id: frame.seq_id });
                                }
                            }
                        }
                        None => control_open = false,
                    }
                }
                data = async {
                    tokio::select! {
                        frame = speaker_rx.recv(), if speaker_open => DataMessage::Speaker(frame),
                        text = text_rx.recv(), if text_open => DataMessage::Text(text),
                    }
                }, if speaker_open || text_open => match data {
                    DataMessage::Speaker(Some(frame)) => {
                        if frame.op_code == OP_SPEAKER_OUT {
                            if epoch_gate.accepts(&frame) {
                                if let Some(turn_epoch) = speaker_turn_epoch(&frame) {
                                    if frame.payload.len() >= 8 {
                                        let sample_rate = u32::from_le_bytes(
                                            frame.payload[4..8].try_into().unwrap_or([0, 0, 0, 0]),
                                        );
                                        let samples = bytemuck::cast_slice::<u8, f32>(&frame.payload[8..]).to_vec();
                                        let event = VoiceIpcEvent::Speaker {
                                            turn_epoch,
                                            seq_id: frame.seq_id,
                                            sample_rate,
                                            samples,
                                        };
                                        if let Some(ref async_sink) = async_media_sink {
                                            if !deliver_async_media(
                                                &async_sink.media_tx,
                                                &async_sink.on_flush,
                                                &mut control_rx,
                                                &mut control_open,
                                                &mut epoch_gate,
                                                event,
                                                turn_epoch,
                                            )
                                            .await
                                            {
                                                break;
                                            }
                                        } else if let Ok(guard) = forwarder_sink.read()
                                            && let Some(ref sink) = *guard
                                        {
                                            sink(event);
                                        }
                                    }
                                }
                            }
                        } else if frame.op_code == OP_VISME {
                            if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&frame.payload) {
                                let turn_epoch = val.get("turn_epoch").and_then(|v| v.as_u64()).unwrap_or(0);
                                let base_seq_id = val.get("base_seq_id").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                                let visemes = val.get("visemes").cloned().unwrap_or(serde_json::json!([]));
                                let event = VoiceIpcEvent::Viseme {
                                    turn_epoch,
                                    base_seq_id,
                                    visemes,
                                };
                                if let Some(ref async_sink) = async_media_sink {
                                    if !deliver_async_media(
                                        &async_sink.media_tx,
                                        &async_sink.on_flush,
                                        &mut control_rx,
                                        &mut control_open,
                                        &mut epoch_gate,
                                        event,
                                        turn_epoch as u32,
                                    )
                                    .await
                                    {
                                        break;
                                    }
                                } else if let Ok(guard) = forwarder_sink.read()
                                    && let Some(ref sink) = *guard
                                {
                                    sink(event);
                                }
                            }
                        }
                    }
                    DataMessage::Speaker(None) => speaker_open = false,
                    DataMessage::Text(Some(text)) => {
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                            let event = val.get("event").and_then(|v| v.as_str()).unwrap_or("text_event").to_string();
                            let payload = val.get("payload").cloned().unwrap_or(val.clone());
                            if let Ok(guard) = forwarder_sink.read() {
                                if let Some(ref sink) = *guard {
                                    sink(VoiceIpcEvent::TextEvent { event, payload });
                                }
                            }
                        }
                    }
                    DataMessage::Text(None) => text_open = false,
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_ipc_event_serialization_round_trip() {
        let speaker_event = VoiceIpcEvent::Speaker {
            turn_epoch: 42,
            seq_id: 9,
            sample_rate: 16000,
            samples: vec![0.1, -0.2, 0.3],
        };
        let json = serde_json::to_string(&speaker_event).expect("serialize speaker event");
        let deserialized: VoiceIpcEvent =
            serde_json::from_str(&json).expect("deserialize speaker event");
        assert_eq!(speaker_event, deserialized);

        let flush_event = VoiceIpcEvent::Flush { seq_id: 10 };
        let json = serde_json::to_string(&flush_event).expect("serialize flush event");
        let deserialized: VoiceIpcEvent =
            serde_json::from_str(&json).expect("deserialize flush event");
        assert_eq!(flush_event, deserialized);

        let viseme_event = VoiceIpcEvent::Viseme {
            turn_epoch: 1234,
            base_seq_id: 5,
            visemes: serde_json::json!([{"v": "aa", "t_ms": 0}]),
        };
        let json = serde_json::to_string(&viseme_event).expect("serialize viseme event");
        let deserialized: VoiceIpcEvent =
            serde_json::from_str(&json).expect("deserialize viseme event");
        assert_eq!(viseme_event, deserialized);

        let text_event = VoiceIpcEvent::TextEvent {
            event: "wake_word_triggered".to_string(),
            payload: serde_json::json!({"score": 0.98}),
        };
        let json = serde_json::to_string(&text_event).expect("serialize text event");
        let deserialized: VoiceIpcEvent =
            serde_json::from_str(&json).expect("deserialize text event");
        assert_eq!(text_event, deserialized);
    }

    #[test]
    fn voice_ipc_event_snake_case_alias_deserialization() {
        let json =
            r#"{"type":"speaker","data":{"turn_epoch":1,"sample_rate":16000,"samples":[0.5]}}"#;
        let event: VoiceIpcEvent =
            serde_json::from_str(json).expect("deserialize lower-case speaker");
        assert!(matches!(
            event,
            VoiceIpcEvent::Speaker {
                turn_epoch: 1,
                seq_id: 0,
                ..
            }
        ));

        let json_viseme =
            r#"{"type":"viseme","data":{"turn_epoch":1,"base_seq_id":0,"visemes":[]}}"#;
        let event: VoiceIpcEvent =
            serde_json::from_str(json_viseme).expect("deserialize lower-case viseme");
        assert!(matches!(event, VoiceIpcEvent::Viseme { turn_epoch: 1, .. }));

        let json_flush = r#"{"type":"flush","data":{"seq_id":99}}"#;
        let event: VoiceIpcEvent =
            serde_json::from_str(json_flush).expect("deserialize lower-case flush");
        assert!(matches!(event, VoiceIpcEvent::Flush { seq_id: 99 }));
    }

    #[tokio::test]
    async fn speaker_event_qua_sink_mang_dung_seq_id_cua_khung() {
        let (speaker_tx, speaker_rx) = mpsc::channel::<VoiceFrame>(8);
        let (control_tx, control_rx) = mpsc::channel::<VoiceFrame>(4);
        let (text_tx, text_rx) = mpsc::channel::<String>(4);

        let received = Arc::new(Mutex::new(Vec::<VoiceIpcEvent>::new()));
        let received_sink = Arc::clone(&received);
        let sink: VoiceEventSink = Arc::new(move |evt| {
            received_sink.lock().expect("lock received").push(evt);
        });
        let event_sink = Arc::new(RwLock::new(Some(sink)));

        let handle = spawn_event_forwarder(speaker_rx, control_rx, text_rx, event_sink, None);

        let make_speaker_frame = |turn_epoch: u32, seq_id: u32, sample_rate: u32, pcm: &[f32]| {
            let mut payload = Vec::with_capacity(8 + pcm.len() * 4);
            payload.extend_from_slice(&turn_epoch.to_le_bytes());
            payload.extend_from_slice(&sample_rate.to_le_bytes());
            payload.extend_from_slice(bytemuck::cast_slice::<f32, u8>(pcm));
            VoiceFrame {
                op_code: OP_SPEAKER_OUT,
                seq_id,
                payload: payload.into(),
            }
        };

        speaker_tx
            .send(make_speaker_frame(5, 11, 24_000, &[0.25, -0.5]))
            .await
            .expect("send frame 11");
        speaker_tx
            .send(make_speaker_frame(5, 12, 24_000, &[0.75]))
            .await
            .expect("send frame 12");

        drop(speaker_tx);
        drop(control_tx);
        drop(text_tx);
        handle.await.expect("forwarder join");

        let events = received.lock().expect("lock received");
        assert_eq!(
            events.as_slice(),
            &[
                VoiceIpcEvent::Speaker {
                    turn_epoch: 5,
                    seq_id: 11,
                    sample_rate: 24_000,
                    samples: vec![0.25, -0.5],
                },
                VoiceIpcEvent::Speaker {
                    turn_epoch: 5,
                    seq_id: 12,
                    sample_rate: 24_000,
                    samples: vec![0.75],
                },
            ]
        );
    }

    #[tokio::test]
    async fn wake_probe_asr_prefix_blocks_high_scoring_classifier_when_stt_misses() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let gate = Arc::new(Mutex::new(crate::wake::WakeGate::for_mode_for_test(
            crate::wake::WakeMode::AsrPrefix,
            0.58,
        )));
        let events = Arc::new(Mutex::new(Vec::<VoiceIpcEvent>::new()));
        let events_sink = Arc::clone(&events);
        let detector_calls = Arc::new(AtomicUsize::new(0));
        let detector_calls_cb = Arc::clone(&detector_calls);
        let stt_calls = Arc::new(AtomicUsize::new(0));
        let stt_calls_cb = Arc::clone(&stt_calls);

        let resp = VoiceCoordinator::evaluate_wake_probe_with(
            &gate,
            |evt| events_sink.lock().expect("events").push(evt),
            7,
            vec![0.01f32; 16_000],
            move |_gate, _audio| {
                detector_calls_cb.fetch_add(1, Ordering::SeqCst);
                Some(("wake_fake".to_string(), 0.99))
            },
            move |_audio| async move {
                stt_calls_cb.fetch_add(1, Ordering::SeqCst);
                Some("Liên quan hệ".to_string())
            },
        )
        .await
        .expect("evaluate_wake_probe_with");

        assert!(
            !resp.matched,
            "AsrPrefix phải trả matched=false khi STT không khớp dù detector giả trả 0.99"
        );
        assert_eq!(resp.tier, "stt");
        assert_eq!(resp.score, None);
        assert_eq!(resp.transcript, "Liên quan hệ");
        assert_eq!(
            detector_calls.load(Ordering::SeqCst),
            0,
            "AsrPrefix không được gọi score_clip"
        );
        assert_eq!(stt_calls.load(Ordering::SeqCst), 1);
        let evts = events.lock().expect("events");
        assert!(matches!(
            evts.as_slice(),
            [VoiceIpcEvent::TextEvent { event, .. }] if event == "wake_probe_rejected"
        ));
    }

    #[tokio::test]
    async fn wake_probe_asr_prefix_matches_when_stt_confirms_without_classifier() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let gate = Arc::new(Mutex::new(crate::wake::WakeGate::for_mode_for_test(
            crate::wake::WakeMode::AsrPrefix,
            0.58,
        )));
        let detector_calls = Arc::new(AtomicUsize::new(0));
        let detector_calls_cb = Arc::clone(&detector_calls);

        let resp = VoiceCoordinator::evaluate_wake_probe_with(
            &gate,
            |_| {},
            8,
            vec![0.01f32; 16_000],
            move |_gate, _audio| {
                detector_calls_cb.fetch_add(1, Ordering::SeqCst);
                Some(("wake_fake".to_string(), 0.99))
            },
            |_audio| async move { Some("Hey Lyra mở đèn giúp tôi".to_string()) },
        )
        .await
        .expect("evaluate_wake_probe_with");

        assert!(resp.matched);
        assert_eq!(resp.tier, "stt");
        assert_eq!(resp.score, None);
        assert_eq!(detector_calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn wake_probe_off_blocks_high_scoring_classifier_when_stt_misses() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let gate = Arc::new(Mutex::new(crate::wake::WakeGate::for_mode_for_test(
            crate::wake::WakeMode::Off,
            0.58,
        )));
        let detector_calls = Arc::new(AtomicUsize::new(0));
        let detector_calls_cb = Arc::clone(&detector_calls);

        let resp = VoiceCoordinator::evaluate_wake_probe_with(
            &gate,
            |_| {},
            9,
            vec![0.01f32; 16_000],
            move |_gate, _audio| {
                detector_calls_cb.fetch_add(1, Ordering::SeqCst);
                Some(("wake_fake".to_string(), 0.99))
            },
            |_audio| async move { Some("Nhạc nền không có từ đánh thức".to_string()) },
        )
        .await
        .expect("evaluate_wake_probe_with");

        assert!(!resp.matched);
        assert_eq!(resp.tier, "stt");
        assert_eq!(resp.score, None);
        assert_eq!(detector_calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn wake_probe_trained_model_and_hybrid_keep_classifier_short_circuit() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        for mode in [
            crate::wake::WakeMode::TrainedModel,
            crate::wake::WakeMode::Hybrid,
        ] {
            let gate = Arc::new(Mutex::new(crate::wake::WakeGate::for_mode_for_test(
                mode, 0.58,
            )));
            let detector_calls = Arc::new(AtomicUsize::new(0));
            let detector_calls_cb = Arc::clone(&detector_calls);
            let stt_calls = Arc::new(AtomicUsize::new(0));
            let stt_calls_cb = Arc::clone(&stt_calls);

            let resp = VoiceCoordinator::evaluate_wake_probe_with(
                &gate,
                |_| {},
                10,
                vec![0.01f32; 16_000],
                move |_gate, _audio| {
                    detector_calls_cb.fetch_add(1, Ordering::SeqCst);
                    Some(("wake_fake".to_string(), 0.99))
                },
                move |_audio| async move {
                    stt_calls_cb.fetch_add(1, Ordering::SeqCst);
                    Some("Liên quan hệ".to_string())
                },
            )
            .await
            .expect("evaluate_wake_probe_with");

            assert!(
                resp.matched,
                "{mode:?} phải giữ matched=true khi detector vượt ngưỡng"
            );
            assert_eq!(resp.tier, "classifier");
            assert_eq!(resp.score, Some(0.99));
            assert_eq!(detector_calls.load(Ordering::SeqCst), 1);
            assert_eq!(
                stt_calls.load(Ordering::SeqCst),
                0,
                "{mode:?} phải giữ short-circuit không chạy STT khi classifier đã khớp"
            );
        }
    }

    #[tokio::test]
    async fn k88_doi_nong_nguong_wake_tac_dong_ngay_len_probe() {
        let gate = Arc::new(Mutex::new(crate::wake::WakeGate::for_mode_for_test(
            crate::wake::WakeMode::TrainedModel,
            0.60,
        )));

        // Cùng điểm 0.70: ở ngưỡng 0.60 -> khớp classifier
        let r1 = VoiceCoordinator::evaluate_wake_probe_with(
            &gate,
            |_| {},
            1,
            vec![0.01f32; 16_000],
            |_g, _a| Some(("wake_fake".to_string(), 0.70)),
            |_a| async { None },
        )
        .await
        .expect("probe 1");
        assert!(r1.matched, "0.70 > 0.60 phải matched=true");
        assert_eq!(r1.tier, "classifier");

        // Đổi nóng ngưỡng lên 0.80 (không khởi tạo lại VoiceCoordinator) -> 0.70 bị từ chối
        gate.lock()
            .unwrap()
            .set_model_threshold(0.80)
            .expect("đổi ngưỡng nóng lên 0.80");
        let r2 = VoiceCoordinator::evaluate_wake_probe_with(
            &gate,
            |_| {},
            2,
            vec![0.01f32; 16_000],
            |_g, _a| Some(("wake_fake".to_string(), 0.70)),
            |_a| async { None },
        )
        .await
        .expect("probe 2");
        assert!(!r2.matched, "0.70 <= 0.80 phải matched=false");
    }
}
