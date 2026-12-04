//! Self-echo cancellation via Sonora (pure-Rust WebRTC AEC3, BSD-3-Clause).
//!
//! LIVA's own TTS voice, played on the user's speakers, can leak back into
//! their physical microphone and re-appear in the next `OP_MIC_IN` capture —
//! this is what makes barge-in transcripts noisy. The far-end reference
//! AEC3 needs is exactly the PCM we just sent as `OP_SPEAKER_OUT`, so
//! [`SelfEchoCanceller::push_render`] is fed from the same chunk emission
//! point pipeline.rs already has, resampled down to the AEC's 16kHz
//! operating rate (matching the mic/VAD/STT rate — no resampling needed on
//! the capture side). This only cancels *LIVA's own voice*; game audio
//! playing through the OS mixer isn't visible to this process and would
//! need a WASAPI loopback capture to address (out of scope here).
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use sonora::config::{EchoCanceller, TransparentModeType};
use sonora::{AudioProcessing, Config, StreamConfig};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const SAMPLE_RATE: u32 = 16000;
const FRAME_SIZE: usize = (SAMPLE_RATE / 100) as usize; // 10ms, Sonora's required frame size
const SILENCE_EPSILON: f32 = 1e-5;

pub struct SelfEchoCanceller {
    apm: AudioProcessing,
    render_queue: VecDeque<f32>,
    capture_pending: VecDeque<f32>,
    tts_queued: usize,
}

impl SelfEchoCanceller {
    /// Bounded render delay queue ceiling: 2 seconds @ 16kHz (32,000 samples).
    /// Prevents delay drift between render reference and mic capture, and eliminates memory leaks.
    pub const MAX_RENDER_QUEUE_SAMPLES: usize = 16_000 * 2;

    pub fn new() -> Self {
        let stream_config = StreamConfig::new(SAMPLE_RATE, 1);
        // Use WebRTC's HMM transparent-mode classifier instead of Legacy:
        // when no acoustic echo is present (e.g. headset), Legacy stays in
        // aggressive suppression for 6+ seconds and swallows barge-in speech,
        // while Hmm transitions in ~1.9s and preserves full linear cancellation
        // whenever real speaker-to-mic echo exists.
        let echo_canceller = EchoCanceller {
            transparent_mode: TransparentModeType::Hmm,
            ..EchoCanceller::default()
        };
        let config = Config {
            echo_canceller: Some(echo_canceller),
            ..Default::default()
        };
        let apm = AudioProcessing::builder()
            .config(config)
            .capture_config(stream_config)
            .render_config(stream_config)
            .build();

        Self {
            apm,
            render_queue: VecDeque::new(),
            capture_pending: VecDeque::new(),
            tts_queued: 0,
        }
    }

    /// Feed audio LIVA is about to play (any sample rate — TTS voices run at
    /// 22050/24000Hz) as the AEC's far-end reference. Linearly resampled to
    /// 16kHz and queued; a following `process_capture` call registers it.
    pub fn push_render(&mut self, samples: &[f32], source_rate: u32) {
        if samples.is_empty() {
            return;
        }
        // Drop any stale pure-silence loopback prefix accumulated while idle
        // so the first TTS frame aligns at sample 0 instead of sitting behind
        // unconsumed OS-mixer zeros.
        if self.tts_queued == 0
            && !self.render_queue.is_empty()
            && self.render_queue.iter().all(|&s| s.abs() < SILENCE_EPSILON)
        {
            self.render_queue.clear();
        }
        let mut pushed = 0usize;
        if source_rate == SAMPLE_RATE {
            for &s in samples {
                let sample = if s.is_finite() {
                    s.clamp(-1.0, 1.0)
                } else {
                    0.0
                };
                self.render_queue.push_back(sample);
                pushed += 1;
            }
        } else {
            let ratio = SAMPLE_RATE as f64 / source_rate as f64;
            let out_len = ((samples.len() as f64) * ratio).round() as usize;
            for i in 0..out_len {
                let src_pos = i as f64 / ratio;
                let idx = src_pos.floor() as usize;
                let frac = (src_pos - idx as f64) as f32;
                let a = samples[idx.min(samples.len() - 1)];
                let b = samples[(idx + 1).min(samples.len() - 1)];
                let interp = a + (b - a) * frac;
                let sample = if interp.is_finite() {
                    interp.clamp(-1.0, 1.0)
                } else {
                    0.0
                };
                self.render_queue.push_back(sample);
                pushed += 1;
            }
        }
        self.tts_queued = self.tts_queued.saturating_add(pushed);

        if self.render_queue.len() > Self::MAX_RENDER_QUEUE_SAMPLES {
            let overflow = self.render_queue.len() - Self::MAX_RENDER_QUEUE_SAMPLES;
            self.render_queue.drain(0..overflow);
            // `tts_queued` counts unmixed TTS samples at the tail of `render_queue`;
            // draining from the front only trims `tts_queued` if the drain reaches the tail.
            self.tts_queued = self.tts_queued.min(self.render_queue.len());
        }
    }

    /// Feed desktop loopback audio (e.g. from Windows WASAPI loopback capture)
    /// as an additional far-end reference for AEC3. Mixes sample-by-sample with
    /// any pending TTS render audio in the queue, saturation-clamping to [-1.0, 1.0]
    /// to avoid signal distortion in the echo canceller.
    pub fn push_loopback_render(&mut self, samples: &[f32], source_rate: u32) {
        if samples.is_empty() {
            return;
        }
        let resampled: Vec<f32> = if source_rate == SAMPLE_RATE {
            samples
                .iter()
                .map(|&s| {
                    if s.is_finite() {
                        s.clamp(-1.0, 1.0)
                    } else {
                        0.0
                    }
                })
                .collect()
        } else {
            let ratio = SAMPLE_RATE as f64 / source_rate as f64;
            let out_len = ((samples.len() as f64) * ratio).round() as usize;
            let mut res = Vec::with_capacity(out_len);
            for i in 0..out_len {
                let src_pos = i as f64 / ratio;
                let idx = src_pos.floor() as usize;
                let frac = (src_pos - idx as f64) as f32;
                let a = samples[idx.min(samples.len() - 1)];
                let b = samples[(idx + 1).min(samples.len() - 1)];
                let interp = a + (b - a) * frac;
                let val = if interp.is_finite() {
                    interp.clamp(-1.0, 1.0)
                } else {
                    0.0
                };
                res.push(val);
            }
            res
        };

        // Mix with pending TTS samples that have not yet had loopback mixed in.
        // Once tts_queued is exhausted, append new loopback samples chronologically to the FIFO queue.
        let mix_budget = self.tts_queued.min(resampled.len());
        let queue_len = self.render_queue.len();
        let mix_start = queue_len.saturating_sub(self.tts_queued);

        for (idx, &sample) in resampled.iter().enumerate() {
            if idx < mix_budget && mix_start + idx < queue_len {
                let mixed = (self.render_queue[mix_start + idx] + sample).clamp(-1.0, 1.0);
                self.render_queue[mix_start + idx] = mixed;
            } else {
                self.render_queue.push_back(sample);
            }
        }
        self.tts_queued = self.tts_queued.saturating_sub(mix_budget);

        if self.render_queue.len() > Self::MAX_RENDER_QUEUE_SAMPLES {
            let overflow = self.render_queue.len() - Self::MAX_RENDER_QUEUE_SAMPLES;
            self.render_queue.drain(0..overflow);
            // `tts_queued` counts unmixed TTS samples at the tail of `render_queue`;
            // draining from the front only trims `tts_queued` if the drain reaches the tail.
            self.tts_queued = self.tts_queued.min(self.render_queue.len());
        }
    }

    /// Feed real-time OS loopback audio from [`WasapiLoopbackCapturer`].
    ///
    /// Pure digital silence from an idle Windows output mixer is skipped:
    /// mixing zeros into queued TTS samples is a no-op that would otherwise
    /// double-decrement `tts_queued` or interleave dead zeros between paced
    /// TTS reference frames, shifting AEC3 delay out of lock. Any non-silent
    /// desktop audio (music, games, OS sounds) forwards directly to
    /// `push_loopback_render`.
    pub(crate) fn push_os_loopback_render(&mut self, samples: &[f32], source_rate: u32) {
        if samples
            .iter()
            .all(|&s| !s.is_finite() || s.abs() < SILENCE_EPSILON)
        {
            return;
        }
        self.push_loopback_render(samples, source_rate);
    }

    /// Clear all queued far-end render reference audio.
    /// Call this on barge-in / playback cancellation so unplayed audio
    /// does not bleed into the echo canceller during user speech.
    pub fn clear_render(&mut self) {
        self.render_queue.clear();
        self.tts_queued = 0;
    }

    /// Reset both render queue and capture pending buffers.
    pub fn reset(&mut self) {
        self.render_queue.clear();
        self.capture_pending.clear();
        self.tts_queued = 0;
    }

    /// Returns the number of far-end render samples currently queued.
    pub fn render_queue_len(&self) -> usize {
        self.render_queue.len()
    }

    #[cfg(test)]
    pub(crate) fn drain_render_for_test(&mut self) -> Vec<f32> {
        self.tts_queued = 0;
        self.render_queue.drain(..).collect()
    }

    /// Cancel LIVA's own voice out of a 16kHz mono mic buffer of arbitrary
    /// length. Internally reblocks to Sonora's fixed 10ms/160-sample frames;
    /// any leftover tail shorter than one frame is carried to the next call.
    pub fn process_capture(&mut self, samples: &[f32]) -> Result<Vec<f32>, String> {
        for &s in samples {
            let sanitized = if s.is_finite() {
                s.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            self.capture_pending.push_back(sanitized);
        }
        let mut out = Vec::with_capacity(samples.len());

        while self.capture_pending.len() >= FRAME_SIZE {
            let mut mic_frame = [0.0f32; FRAME_SIZE];
            for sample in &mut mic_frame {
                *sample = self.capture_pending.pop_front().unwrap_or(0.0);
            }

            // Register whatever far-end audio is queued for this tick before
            // cancelling — if nothing is playing, there's no echo to model,
            // so we simply skip the render call for this frame.
            if self.render_queue.len() >= FRAME_SIZE {
                let mut render_frame = [0.0f32; FRAME_SIZE];
                for sample in &mut render_frame {
                    *sample = self.render_queue.pop_front().unwrap_or(0.0);
                }
                // `tts_queued` tracks unmixed TTS samples at the tail of `render_queue`.
                // Clamping to `render_queue.len()` avoids double-decrementing `tts_queued`
                // when front samples were already mixed by `push_loopback_render`.
                self.tts_queued = self.tts_queued.min(self.render_queue.len());
                let mut render_out = [0.0f32; FRAME_SIZE];
                self.apm
                    .process_render_f32(&[&render_frame[..]], &mut [&mut render_out[..]])
                    .map_err(|e| format!("AEC3 process_render failed: {:?}", e))?;
            }

            let mut capture_out = [0.0f32; FRAME_SIZE];
            self.apm
                .process_capture_f32(&[&mic_frame[..]], &mut [&mut capture_out[..]])
                .map_err(|e| format!("AEC3 process_capture failed: {:?}", e))?;

            for sample in &mut capture_out {
                if !sample.is_finite() {
                    *sample = 0.0;
                } else {
                    *sample = sample.clamp(-1.0, 1.0);
                }
            }
            out.extend_from_slice(&capture_out);
        }

        Ok(out)
    }
}

/// Downmix interleaved multi-channel f32 samples to mono normalized [-1.0, 1.0].
fn downmix_f32_to_mono(data: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        data.iter()
            .map(|&s| {
                if s.is_finite() {
                    s.clamp(-1.0, 1.0)
                } else {
                    0.0
                }
            })
            .collect()
    } else {
        data.chunks_exact(channels)
            .map(|frame| {
                let sum: f32 = frame
                    .iter()
                    .map(|&s| if s.is_finite() { s } else { 0.0 })
                    .sum();
                (sum / channels as f32).clamp(-1.0, 1.0)
            })
            .collect()
    }
}

/// Downmix interleaved multi-channel i16 samples to mono f32 normalized [-1.0, 1.0].
fn downmix_i16_to_mono(data: &[i16], channels: usize) -> Vec<f32> {
    const NORM: f32 = 32768.0;
    if channels <= 1 {
        data.iter()
            .map(|&s| (s as f32 / NORM).clamp(-1.0, 1.0))
            .collect()
    } else {
        data.chunks_exact(channels)
            .map(|frame| {
                let sum: f32 = frame.iter().map(|&s| s as f32 / NORM).sum();
                (sum / channels as f32).clamp(-1.0, 1.0)
            })
            .collect()
    }
}

/// Wrapper around cpal::Stream to allow Send on Windows WASAPI targets where
/// cpal::Stream contains raw pointers (*mut ()). Access is synchronized via Mutex.
#[allow(dead_code)]
struct SendStream(cpal::Stream);
// SAFETY: The cpal stream is owned within a Mutex and only dropped or taken when synchronized.
unsafe impl Send for SendStream {}

struct WasapiLoopbackInner {
    running: AtomicBool,
    stream: Mutex<Option<SendStream>>,
    device_name: String,
    sample_rate: u32,
    channels: u16,
}

impl Drop for WasapiLoopbackInner {
    fn drop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        if let Ok(mut guard) = self.stream.lock() {
            let _ = guard.take();
        }
    }
}

/// Active WASAPI loopback audio capturer capturing the Windows default output endpoint.
///
/// On Windows, calling `build_input_stream` on an output device configures WASAPI with
/// `AUDCLNT_STREAMFLAGS_LOOPBACK`. The captured audio (music, games, TTS) is streamed
/// directly into the AEC's far-end reference buffer via `push_loopback_render`.
#[derive(Clone)]
pub struct WasapiLoopbackCapturer {
    inner: Arc<WasapiLoopbackInner>,
}

struct SharedLoopbackManager {
    capturer: WasapiLoopbackCapturer,
    subscribers: Arc<Mutex<Vec<std::sync::Weak<Mutex<Option<SelfEchoCanceller>>>>>>,
}

static SHARED_LOOPBACK: Mutex<Option<SharedLoopbackManager>> = Mutex::new(None);

impl WasapiLoopbackCapturer {
    /// Create a stopped / idle capturer handle (useful for testing or fallback).
    pub fn new() -> Self {
        Self {
            inner: Arc::new(WasapiLoopbackInner {
                running: AtomicBool::new(false),
                stream: Mutex::new(None),
                device_name: "MockLoopback".to_string(),
                sample_rate: 16000,
                channels: 1,
            }),
        }
    }

    /// Discover the default output device and start continuous loopback capture into AEC.
    /// Reuses existing running loopback stream across sessions to avoid hardware stream leaks.
    pub fn start(aec_handle: crate::webrtc::session::SessionAec) -> Result<Self, String> {
        let mut shared_guard = SHARED_LOOPBACK.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ref manager) = *shared_guard {
            if manager.capturer.is_running() {
                let mut subs = manager
                    .subscribers
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                subs.push(Arc::downgrade(&aec_handle));
                return Ok(manager.capturer.clone());
            }
        }

        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| "No default audio output device available".to_string())?;

        let device_name = device
            .name()
            .unwrap_or_else(|_| "Default Output Device".to_string());

        let supported_config = device.default_output_config().map_err(|e| {
            format!(
                "Failed to query default output config for '{}': {}",
                device_name, e
            )
        })?;

        let sample_rate = supported_config.sample_rate().0;
        let channels = supported_config.channels() as usize;
        let sample_format = supported_config.sample_format();
        let stream_config = supported_config.config();

        let running = Arc::new(AtomicBool::new(true));
        let running_clone = Arc::clone(&running);
        let subscribers: Arc<Mutex<Vec<std::sync::Weak<Mutex<Option<SelfEchoCanceller>>>>>> =
            Arc::new(Mutex::new(vec![Arc::downgrade(&aec_handle)]));
        let subs_clone = Arc::clone(&subscribers);

        let err_fn = move |err: cpal::StreamError| {
            tracing::warn!("WASAPI loopback stream error: {err}");
        };

        let stream = match sample_format {
            cpal::SampleFormat::F32 => {
                let r = Arc::clone(&running_clone);
                let subs = Arc::clone(&subs_clone);
                device.build_input_stream(
                    &stream_config,
                    move |data: &[f32], _: &cpal::InputCallbackInfo| {
                        if !r.load(Ordering::Relaxed) {
                            return;
                        }
                        let mono = downmix_f32_to_mono(data, channels);
                        if let Ok(mut list) = subs.lock() {
                            list.retain(|weak| {
                                if let Some(strong) = weak.upgrade() {
                                    if let Ok(mut guard) = strong.lock()
                                        && let Some(ref mut echo) = *guard
                                    {
                                        echo.push_os_loopback_render(&mono, sample_rate);
                                    }
                                    true
                                } else {
                                    false
                                }
                            });
                        }
                    },
                    err_fn,
                    None,
                )
            }
            cpal::SampleFormat::I16 => {
                let r = Arc::clone(&running_clone);
                let subs = Arc::clone(&subs_clone);
                device.build_input_stream(
                    &stream_config,
                    move |data: &[i16], _: &cpal::InputCallbackInfo| {
                        if !r.load(Ordering::Relaxed) {
                            return;
                        }
                        let mono = downmix_i16_to_mono(data, channels);
                        if let Ok(mut list) = subs.lock() {
                            list.retain(|weak| {
                                if let Some(strong) = weak.upgrade() {
                                    if let Ok(mut guard) = strong.lock()
                                        && let Some(ref mut echo) = *guard
                                    {
                                        echo.push_os_loopback_render(&mono, sample_rate);
                                    }
                                    true
                                } else {
                                    false
                                }
                            });
                        }
                    },
                    err_fn,
                    None,
                )
            }
            other => {
                return Err(format!(
                    "Unsupported audio output sample format for loopback: {:?}",
                    other
                ));
            }
        }
        .map_err(|e| format!("Failed to build WASAPI loopback input stream: {}", e))?;

        stream
            .play()
            .map_err(|e| format!("Failed to start WASAPI loopback stream: {}", e))?;

        let capturer = Self {
            inner: Arc::new(WasapiLoopbackInner {
                running: AtomicBool::new(true),
                stream: Mutex::new(Some(SendStream(stream))),
                device_name,
                sample_rate,
                channels: channels as u16,
            }),
        };

        *shared_guard = Some(SharedLoopbackManager {
            capturer: capturer.clone(),
            subscribers,
        });

        Ok(capturer)
    }

    pub fn is_running(&self) -> bool {
        self.inner.running.load(Ordering::SeqCst)
    }

    pub fn stop(&self) {
        self.inner.running.store(false, Ordering::SeqCst);
        if let Ok(mut guard) = self.inner.stream.lock() {
            let _ = guard.take();
        }
        if let Ok(mut shared) = SHARED_LOOPBACK.lock() {
            *shared = None;
        }
    }

    pub fn device_name(&self) -> &str {
        &self.inner.device_name
    }

    pub fn sample_rate(&self) -> u32 {
        self.inner.sample_rate
    }

    pub fn channels(&self) -> u16 {
        self.inner.channels
    }
}

impl Default for WasapiLoopbackCapturer {
    fn default() -> Self {
        Self::new()
    }
}

impl Default for SelfEchoCanceller {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_capture_preserves_length_and_stays_finite() {
        let mut aec = SelfEchoCanceller::new();
        let mic: Vec<f32> = (0..1600)
            .map(|i| 0.3 * (2.0 * std::f32::consts::PI * 300.0 * i as f32 / 16000.0).sin())
            .collect();
        let out = aec.process_capture(&mic).expect("process_capture");
        assert_eq!(out.len(), 1600);
        assert!(out.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn push_render_resamples_and_does_not_panic_with_mismatched_rates() {
        let mut aec = SelfEchoCanceller::new();
        let tts_chunk: Vec<f32> = vec![0.1; 2205]; // 100ms @ 22050Hz (Piper's rate)
        aec.push_render(&tts_chunk, 22050);
        assert!(!aec.render_queue.is_empty());

        let mic: Vec<f32> = vec![0.05; 1600];
        let out = aec
            .process_capture(&mic)
            .expect("process_capture with render queued");
        assert_eq!(out.len(), 1600);
        assert!(out.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn leftover_tail_shorter_than_one_frame_is_carried_over() {
        let mut aec = SelfEchoCanceller::new();
        let first = vec![0.0f32; 100]; // < FRAME_SIZE (160)
        let out1 = aec.process_capture(&first).expect("first call");
        assert!(out1.is_empty(), "partial frame should not emit output yet");

        let second = vec![0.0f32; 100];
        let out2 = aec.process_capture(&second).expect("second call");
        assert_eq!(
            out2.len(),
            FRAME_SIZE,
            "combined 200 samples should flush one 160-frame"
        );
    }

    #[test]
    fn push_loopback_render_mixes_cleanly_with_existing_tts_render() {
        let mut aec = SelfEchoCanceller::new();
        // 1. Push TTS reference audio: 320 samples @ 0.4 amplitude
        let tts_chunk = vec![0.4f32; 320];
        aec.push_render(&tts_chunk, 16000);
        assert_eq!(aec.render_queue.len(), 320);

        // 2. Push desktop loopback audio: 320 samples @ 0.5 amplitude
        let loopback_chunk = vec![0.5f32; 320];
        aec.push_loopback_render(&loopback_chunk, 16000);
        // Queue length remains 320 because samples were mixed
        assert_eq!(aec.render_queue.len(), 320);
        // Mixed value should be 0.4 + 0.5 = 0.9
        assert!((aec.render_queue[0] - 0.9).abs() < 1e-4);

        // 3. Push new TTS + extreme loopback audio to test clamp (-1.0 to 1.0)
        let tts_chunk2 = vec![0.5f32; 160];
        aec.push_render(&tts_chunk2, 16000);
        let extreme_chunk = vec![0.8f32; 160];
        aec.push_loopback_render(&extreme_chunk, 16000);
        assert_eq!(aec.render_queue[320], 1.0, "should clamp to 1.0");

        // 4. Process capture successfully with mixed render stream
        let mic = vec![0.1f32; 320];
        let out = aec
            .process_capture(&mic)
            .expect("process_capture with mixed loopback");
        assert_eq!(out.len(), 320);
        assert!(out.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn wasapi_loopback_capturer_lifecycle() {
        let capturer = WasapiLoopbackCapturer::new();
        assert!(!capturer.is_running());
        capturer.stop();
        assert!(!capturer.is_running());
    }

    #[test]
    fn render_queue_caps_at_max_ceiling_and_discards_oldest() {
        let mut aec = SelfEchoCanceller::new();
        // Push 40,000 samples (exceeding MAX_RENDER_QUEUE_SAMPLES = 32,000)
        let large_chunk = vec![0.3f32; 40_000];
        aec.push_render(&large_chunk, 16000);

        assert_eq!(
            aec.render_queue_len(),
            SelfEchoCanceller::MAX_RENDER_QUEUE_SAMPLES
        );
        assert_eq!(aec.render_queue.len(), 32_000);
    }

    #[test]
    fn clear_render_and_reset_wipe_internal_buffers() {
        let mut aec = SelfEchoCanceller::new();
        aec.push_render(&[0.2f32; 320], 16000);
        let _ = aec.process_capture(&[0.1f32; 100]); // 100 samples < 160 leaves capture_pending
        assert_eq!(aec.render_queue_len(), 320);
        assert_eq!(aec.capture_pending.len(), 100);

        aec.clear_render();
        assert_eq!(aec.render_queue_len(), 0);
        assert_eq!(aec.capture_pending.len(), 100);

        aec.reset();
        assert_eq!(aec.render_queue_len(), 0);
        assert_eq!(aec.capture_pending.len(), 0);
    }

    #[test]
    fn nan_and_inf_audio_samples_are_sanitized_safely() {
        let mut aec = SelfEchoCanceller::new();
        let corrupted_render = vec![f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 2.5, -3.0];
        aec.push_render(&corrupted_render, 16000);

        // Verify all queued render samples are strictly finite and clamped
        for &sample in &aec.render_queue {
            assert!(sample.is_finite());
            assert!((-1.0..=1.0).contains(&sample));
        }

        // Process corrupted mic samples
        let mut corrupted_mic = vec![0.1f32; 160];
        corrupted_mic[10] = f32::NAN;
        corrupted_mic[20] = f32::INFINITY;

        let out = aec
            .process_capture(&corrupted_mic)
            .expect("process_capture");
        assert_eq!(out.len(), 160);
        for &sample in &out {
            assert!(sample.is_finite());
            assert!((-1.0..=1.0).contains(&sample));
        }
    }

    #[test]
    fn push_loopback_render_continuous_streaming_preserves_fifo_order() {
        let mut aec = SelfEchoCanceller::new();
        // Push 5 successive 160-sample chunks of desktop loopback audio without TTS render
        for i in 0..5 {
            let chunk = vec![0.1 * (i as f32 + 1.0); 160];
            aec.push_loopback_render(&chunk, 16000);
        }
        // Total samples must be 5 * 160 = 800 without overwriting chunk 0!
        assert_eq!(aec.render_queue.len(), 800);
        assert!((aec.render_queue[0] - 0.1).abs() < 1e-4);
        assert!((aec.render_queue[160] - 0.2).abs() < 1e-4);
        assert!((aec.render_queue[320] - 0.3).abs() < 1e-4);
        assert!((aec.render_queue[480] - 0.4).abs() < 1e-4);
        assert!((aec.render_queue[640] - 0.5).abs() < 1e-4);
    }

    #[test]
    fn os_loopback_silence_does_not_build_multi_second_backlog() {
        let mut aec = SelfEchoCanceller::new();
        // Simulate 2 seconds of idle Windows WASAPI loopback callbacks (10ms chunks of zeros).
        let silent_10ms = vec![0.0f32; FRAME_SIZE];
        for _ in 0..200 {
            aec.push_os_loopback_render(&silent_10ms, 16000);
        }
        assert_eq!(
            aec.render_queue_len(),
            0,
            "pure digital silence from idle OS loopback must not pollute render_queue"
        );

        // Non-silent desktop audio (e.g. music/game) must still queue normally.
        let active_10ms = vec![0.25f32; FRAME_SIZE];
        for _ in 0..10 {
            aec.push_os_loopback_render(&active_10ms, 16000);
        }
        assert_eq!(
            aec.render_queue_len(),
            FRAME_SIZE * 10,
            "non-silent OS loopback audio must not be dropped"
        );
    }

    #[test]
    fn push_render_clears_stale_idle_silence_prefix_for_immediate_alignment() {
        let mut aec = SelfEchoCanceller::new();
        // Direct loopback zeros left in render_queue while tts_queued == 0.
        aec.push_loopback_render(&vec![0.0f32; FRAME_SIZE * 2], 16000);
        assert_eq!(aec.render_queue_len(), FRAME_SIZE * 2);

        // First TTS frame must align at sample 0 instead of sitting behind stale zeros.
        let tts_frame = vec![0.42f32; 1600];
        aec.push_render(&tts_frame, 16000);
        assert_eq!(aec.render_queue_len(), 1600);
        assert!((aec.render_queue[0] - 0.42).abs() < 1e-4);
    }

    #[test]
    fn echo_only_capture_is_strongly_attenuated_under_paced_render() {
        let mut aec = SelfEchoCanceller::new();
        // 3.0s deterministic broadband far-end signal @ 16kHz (48,000 samples > 32k burst cap).
        // Broadband excitation is required for WebRTC AEC3's matched-filter delay estimator
        // (pure periodic tones have ambiguous autocorrelation).
        let mut rng: u32 = 0x1234_5678;
        let far_end: Vec<f32> = (0..48_000)
            .map(|i| {
                rng ^= rng << 13;
                rng ^= rng >> 17;
                rng ^= rng << 5;
                let white = ((rng as f32) / (u32::MAX as f32)) * 2.0 - 1.0;
                let t = i as f32 / 16_000.0;
                let env = 0.6 + 0.4 * (2.0 * std::f32::consts::PI * 3.0 * t).sin();
                (0.4 * env * white).clamp(-0.9, 0.9)
            })
            .collect();

        let delay_samples = 480usize; // 30ms acoustic room delay
        let echo_gain = 0.45f32;
        let mut render_pos = 0usize;
        let mut tail_in_energy = 0.0f64;
        let mut tail_out_energy = 0.0f64;

        // Pace render at 100ms (1600 samples) while capture runs at 32ms (512 samples).
        for chunk_idx in 0..90usize {
            let s0 = chunk_idx * 512;
            while aec.render_queue_len() < 1600 && render_pos < far_end.len() {
                let end = (render_pos + 1600).min(far_end.len());
                aec.push_render(&far_end[render_pos..end], 16000);
                render_pos = end;
            }
            let mut mic = vec![0.0f32; 512];
            for (i, sample) in mic.iter_mut().enumerate() {
                let idx = s0 + i;
                if idx >= delay_samples && idx - delay_samples < far_end.len() {
                    *sample = (echo_gain * far_end[idx - delay_samples]).clamp(-1.0, 1.0);
                }
            }
            let out = aec.process_capture(&mic).expect("process_capture");
            // Measure steady-state echo attenuation in the second half (after convergence).
            if chunk_idx >= 45 {
                tail_in_energy += mic
                    .iter()
                    .map(|&x| f64::from(x) * f64::from(x))
                    .sum::<f64>();
                tail_out_energy += out
                    .iter()
                    .map(|&x| f64::from(x) * f64::from(x))
                    .sum::<f64>();
            }
        }

        assert!(tail_in_energy > 1.0, "test echo signal must be non-trivial");
        let attenuation_db = 10.0 * (tail_in_energy / tail_out_energy.max(1e-12)).log10();
        assert!(
            attenuation_db >= 15.0,
            "paced AEC3 must strongly attenuate delayed echo (>= 15 dB), got {attenuation_db:.1} dB"
        );
    }

    #[test]
    fn multi_turn_echo_path_changes_survive_without_filter_resize_panic() {
        // Regression test for sonora-aec3 0.1.0 adaptive_fir_filter::zero_filter slice panic
        // (h[13..12]) triggered during multi-turn persistent sessions with echo-path delay shifts.
        let mut aec = SelfEchoCanceller::new();
        let mut rng: u32 = 0xCAFE_BABE;
        let delays_samples = [480usize, 80, 960, 240, 640];

        for &delay_samples in &delays_samples {
            let far_end: Vec<f32> = (0..32_000)
                .map(|_| {
                    rng ^= rng << 13;
                    rng ^= rng >> 17;
                    rng ^= rng << 5;
                    (((rng as f32) / (u32::MAX as f32)) * 2.0 - 1.0) * 0.45
                })
                .collect();
            let mut render_pos = 0usize;
            let mut total_out_samples = 0usize;
            for chunk_idx in 0..60usize {
                let s0 = chunk_idx * 512;
                while aec.render_queue_len() < 1600 && render_pos < far_end.len() {
                    let end = (render_pos + 1600).min(far_end.len());
                    aec.push_render(&far_end[render_pos..end], 16000);
                    render_pos = end;
                }
                let mut mic = vec![0.0f32; 512];
                for (i, sample) in mic.iter_mut().enumerate() {
                    let idx = s0 + i;
                    if idx >= delay_samples && idx - delay_samples < far_end.len() {
                        *sample = (0.4 * far_end[idx - delay_samples]).clamp(-1.0, 1.0);
                    }
                }
                let out = aec.process_capture(&mic).expect("process_capture");
                assert_eq!(out.len() % FRAME_SIZE, 0);
                assert!(
                    out.iter().all(|s| s.is_finite()),
                    "AEC3 output must remain finite across echo-path resets"
                );
                total_out_samples += out.len();
            }
            assert_eq!(total_out_samples, (60 * 512 / FRAME_SIZE) * FRAME_SIZE);
            aec.reset();
        }
    }

    #[test]
    fn process_capture_does_not_double_decrement_tts_queued_after_loopback_mix() {
        let mut aec = SelfEchoCanceller::new();
        // Queue 3,200 samples (200 ms) of TTS render: render_queue=3200, tts_queued=3200.
        aec.push_render(&vec![0.25f32; 3_200], 16_000);
        assert_eq!(aec.render_queue_len(), 3_200);
        assert_eq!(aec.tts_queued, 3_200);

        // Non-silent OS loopback mixes into front 1,600 samples -> 1,600 unmixed TTS tail left.
        aec.push_os_loopback_render(&vec![0.10f32; 1_600], 16_000);
        assert_eq!(aec.render_queue_len(), 3_200);
        assert_eq!(aec.tts_queued, 1_600);

        // Capture consumes 480 samples (3 x 10ms) from the already-mixed front prefix.
        // Without the min-clamp fix, `tts_queued` would be double-decremented to 1,120 and the
        // next 1,600 loopback samples would append 480 extra samples instead of mixing in place.
        let _ = aec.process_capture(&vec![0.0f32; 480]).unwrap();
        assert_eq!(aec.render_queue_len(), 2_720);
        assert_eq!(
            aec.tts_queued, 1_600,
            "consuming already-mixed front samples must not double-decrement unmixed tts_queued"
        );

        // Next 1,600 loopback samples must mix cleanly into the remaining 1,600 unmixed tail
        // without growing `render_queue`.
        aec.push_os_loopback_render(&vec![0.10f32; 1_600], 16_000);
        assert_eq!(
            aec.render_queue_len(),
            2_720,
            "loopback mixing into unmixed TTS tail must not append duplicate samples"
        );
        assert_eq!(aec.tts_queued, 0);
    }
}
