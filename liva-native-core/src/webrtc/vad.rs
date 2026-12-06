use ort::{session::Session, value::Value};
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VadEvent {
    SpeechStart,
    SpeechEnd,
    SilenceProbe {
        consecutive_silence_frames: usize,
    },
    SpeculativeProbe {
        consecutive_silence_frames: usize,
    },
    /// Đoạn nói hiện tại đã đủ `VadConfig::sustained_speech_frames` khung có
    /// tiếng nói (cộng dồn, xác suất >= `threshold`). Phát đúng một lần mỗi đoạn.
    SpeechSustained {
        speech_frames: usize,
    },
    /// N25: người dùng nói tiếp sau một khoảng lặng đã bắn `SpeculativeProbe`
    /// trong cùng lượt nói (không qua `SpeechEnd`), báo huỷ prefill trước đang chạy.
    SpeechResumed,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stage0Metrics {
    pub rms_energy: f32,
    pub zcr: f32,
    pub is_active: bool,
}

/// Compute Root Mean Square (RMS) energy over PCM f32 samples (<10µs compute).
pub fn compute_rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f32 = samples.iter().map(|&s| s * s).sum();
    (sum_sq / samples.len() as f32).sqrt()
}

/// Compute Zero-Crossing Rate (ZCR) over PCM f32 samples (<10µs compute).
pub fn compute_zcr(samples: &[f32]) -> f32 {
    if samples.len() <= 1 {
        return 0.0;
    }
    let mut crossings = 0usize;
    let mut prev_sign = samples[0] >= 0.0;
    for &s in &samples[1..] {
        let sign = s >= 0.0;
        if sign != prev_sign {
            crossings += 1;
            prev_sign = sign;
        }
    }
    crossings as f32 / (samples.len() - 1) as f32
}

/// Stage 0 Instantaneous Energy & Zero-Crossing Rate (ZCR) pre-filter (<1ms compute).
pub fn compute_stage0_metrics(
    samples: &[f32],
    energy_threshold: f32,
    zcr_min: f32,
    zcr_max: f32,
) -> Stage0Metrics {
    let rms_energy = compute_rms(samples);
    let zcr = compute_zcr(samples);
    // Audio is considered active in Stage 0 if RMS energy exceeds acoustic noise floor
    // and either lies in the speech ZCR band or possesses high energy boost.
    let is_active = rms_energy >= energy_threshold
        && ((zcr >= zcr_min && zcr <= zcr_max) || rms_energy >= energy_threshold * 3.0);

    Stage0Metrics {
        rms_energy,
        zcr,
        is_active,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct VadConfig {
    pub sample_rate: i64,
    pub frame_size: usize,
    pub threshold: f32,
    pub speech_start_threshold: usize,
    pub speech_end_threshold: usize,
    pub silence_probe_threshold: Option<usize>,
    pub speculative_probe_threshold: Option<usize>,
    pub energy_threshold: f32,
    pub high_confidence_threshold: f32,
    pub fast_start_enabled: bool,
    pub zcr_min: f32,
    pub zcr_max: f32,
    /// Số khung có tiếng nói cộng dồn trong một đoạn nói để phát
    /// `VadEvent::SpeechSustained` (N24). `None` = không phát.
    pub sustained_speech_frames: Option<usize>,
}

impl Default for VadConfig {
    fn default() -> Self {
        Self {
            sample_rate: 16000,
            frame_size: 512,
            threshold: 0.5,
            speech_start_threshold: 3,
            speech_end_threshold: 45, // ~1.44s of silence at 32ms frame size
            silence_probe_threshold: None,
            speculative_probe_threshold: None,
            energy_threshold: 0.001,
            high_confidence_threshold: 0.85,
            fast_start_enabled: true,
            zcr_min: 0.01,
            zcr_max: 0.50,
            sustained_speech_frames: None,
        }
    }
}

impl VadConfig {
    /// Ultra-low latency preset (10ms frame size / 160 samples at 16kHz).
    pub fn ultra_low_latency() -> Self {
        Self {
            sample_rate: 16000,
            frame_size: 160,
            threshold: 0.5,
            speech_start_threshold: 2,
            speech_end_threshold: 22,
            silence_probe_threshold: None,
            speculative_probe_threshold: None,
            energy_threshold: 0.001,
            high_confidence_threshold: 0.85,
            fast_start_enabled: true,
            zcr_min: 0.01,
            zcr_max: 0.50,
            sustained_speech_frames: None,
        }
    }

    /// Fast responsive preset (16ms frame size / 256 samples at 16kHz).
    pub fn fast() -> Self {
        Self {
            sample_rate: 16000,
            frame_size: 256,
            threshold: 0.5,
            speech_start_threshold: 2,
            speech_end_threshold: 22,
            silence_probe_threshold: None,
            speculative_probe_threshold: None,
            energy_threshold: 0.001,
            high_confidence_threshold: 0.85,
            fast_start_enabled: true,
            zcr_min: 0.01,
            zcr_max: 0.50,
            sustained_speech_frames: None,
        }
    }

    /// Product config: `Default` values overridable via env, with Two-Stage Gate:
    /// silence probe at frame 6 (~192ms) and silence timeout at frame 14 (~448ms).
    pub fn from_env() -> Self {
        let base = Self::default();
        let get_usize = |key: &str, d: usize| {
            std::env::var(key)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(d)
        };
        let get_f32 = |key: &str, d: f32| {
            std::env::var(key)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(d)
        };
        let get_bool = |key: &str, d: bool| {
            std::env::var(key)
                .ok()
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(d)
        };

        let frame_size = get_usize("LIVA_VAD_FRAME_SIZE", base.frame_size);
        let frame_size = if matches!(frame_size, 160 | 256 | 512) {
            frame_size
        } else {
            base.frame_size
        };

        let silence_probe_threshold = if crate::env_flag("LIVA_SILENCE_PROBE_ENABLED", true) {
            Some(get_usize("LIVA_VAD_PROBE_FRAMES", 6))
        } else {
            None
        };

        let speculative_probe_threshold =
            if crate::env_flag("LIVA_SPECULATIVE_PREFILL_ENABLED", true) {
                Some(get_usize("LIVA_VAD_SPECULATIVE_FRAMES", 4))
            } else {
                None
            };

        let sample_rate =
            vad_sample_rate_from(std::env::var("LIVA_VAD_SAMPLE_RATE").ok().as_deref());
        let sample_rate_usize = usize::try_from(sample_rate).unwrap_or(16000);

        Self {
            sample_rate,
            frame_size,
            threshold: get_f32("LIVA_VAD_THRESHOLD", base.threshold),
            speech_start_threshold: get_usize("LIVA_VAD_START_FRAMES", base.speech_start_threshold),
            speech_end_threshold: get_usize("LIVA_VAD_END_FRAMES", 14),
            silence_probe_threshold,
            speculative_probe_threshold,
            energy_threshold: get_f32("LIVA_VAD_ENERGY_THRESHOLD", base.energy_threshold),
            high_confidence_threshold: get_f32(
                "LIVA_VAD_HIGH_CONFIDENCE_THRESHOLD",
                base.high_confidence_threshold,
            ),
            fast_start_enabled: get_bool("LIVA_VAD_FAST_START", base.fast_start_enabled),
            zcr_min: get_f32("LIVA_VAD_ZCR_MIN", base.zcr_min),
            zcr_max: get_f32("LIVA_VAD_ZCR_MAX", base.zcr_max),
            sustained_speech_frames: barge_in_sustained_frames(frame_size, sample_rate_usize),
        }
    }
}

/// Ngưỡng thời lượng TIẾNG NÓI THẬT (ms) của một đoạn nói lúc trợ lý đang nói
/// (`TtsSpeaking`) trước khi coi là ngắt lời (N24). Đo bằng tổng thời lượng các
/// khung VAD có xác suất >= `VadConfig::threshold` (cộng dồn), KHÔNG tính im lặng
/// debounce cuối đoạn. Đoạn kết thúc trước ngưỡng thì TTS chạy tiếp (N35 có thể
/// kiểm tra lệnh dừng ngắn sau đó).
///
/// Chốt mặc định `300 ms` (`10` khung 32 ms @ 16 kHz) từ số đo thực nghiệm trên
/// WIN1 với model thật (C31/C31b sau PR #110, C37 sau PR #73):
/// - Loa ngoài (`AEC=1`, vòng vọng 0,35× @ 30 ms): `300 ms` đạt `0/20` self-barge-in
///   echo-only và `10/10` flush (`0/10` self-barge-in, `p50 = 333,21 ms`, `p95 = 397,44 ms`),
///   trong khi `0 ms` vẫn bị `2/10` self-barge-in do xung dư đầu câu dù máy rảnh.
/// - Đường Body Link (`hardware_aec = true`, C37): `12/12` flush (`p50 = 346,82 ms`),
///   `0` khung loa cũ lọt sau `OP_FLUSH`.
/// - Tai nghe (không vọng loa): có thể đặt `LIVA_VAD_BARGE_IN_MIN_MS=0` để tắt ngưỡng
///   (`10/10` flush, `p50 = 82,37 ms`, `p95 = 113,15 ms`).
///
/// Đánh đổi: lời ngắt rất ngắn ("dừng", ~0,2 s) dưới ngưỡng sẽ không huỷ ngay
/// trong lúc đang nói mà đi qua nhánh kiểm lệnh dừng ngắn (N35) khi kết thúc đoạn.
pub const DEFAULT_BARGE_IN_MIN_MS: u64 = 300;
/// Trần trên cho `LIVA_VAD_BARGE_IN_MIN_MS` (2 giây — khớp `MAX_PENDING_BARGE_IN_SAMPLES`, SEC-A2-04).
pub const MAX_BARGE_IN_MIN_MS: u64 = 2_000;
/// Tần số lấy mẫu mặc định của VAD (Hz).
pub const DEFAULT_VAD_SAMPLE_RATE: i64 = 16_000;

/// Phân tích `LIVA_VAD_SAMPLE_RATE`; chỉ nhận `8000 | 16000 | 32000 | 48000`.
/// Giá trị `0`, âm hoặc không hợp lệ sẽ ghi `warn!` và rơi về `16000` để không
/// âm thầm tắt ngưỡng barge-in N24 (`SEC-A2-13`).
pub fn vad_sample_rate_from(raw: Option<&str>) -> i64 {
    let Some(v) = raw else {
        return DEFAULT_VAD_SAMPLE_RATE;
    };
    match v.trim().parse::<i64>() {
        Ok(sr @ (8000 | 16000 | 32000 | 48000)) => sr,
        _ => {
            tracing::warn!(
                value = %v,
                default_sr = DEFAULT_VAD_SAMPLE_RATE,
                "LIVA_VAD_SAMPLE_RATE không hợp lệ (chỉ nhận 8000/16000/32000/48000); dùng mặc định"
            );
            DEFAULT_VAD_SAMPLE_RATE
        }
    }
}

/// Đổi ngưỡng ms tường minh sang số khung VAD (làm tròn lên, tối thiểu 1);
/// trả `None` nếu `min_ms == 0` hoặc tham số khung không hợp lệ.
pub fn barge_in_sustained_frames_for_ms(
    frame_size: usize,
    sample_rate: usize,
    min_ms: u64,
) -> Option<usize> {
    if min_ms == 0 || frame_size == 0 || sample_rate == 0 {
        return None;
    }
    let ms = usize::try_from(min_ms).unwrap_or(usize::MAX);
    let frame_us = (frame_size.saturating_mul(1_000_000) / sample_rate).max(1);
    Some(ms.saturating_mul(1000).div_ceil(frame_us).max(1))
}

/// Đổi ngưỡng ms (đọc từ `LIVA_VAD_BARGE_IN_MIN_MS`) sang số khung VAD
/// (làm tròn lên, tối thiểu 1); `None` nếu tắt.
pub fn barge_in_sustained_frames(frame_size: usize, sample_rate: usize) -> Option<usize> {
    let ms = barge_in_min_duration().as_millis() as u64;
    barge_in_sustained_frames_for_ms(frame_size, sample_rate, ms)
}

/// Phân tích giá trị chuỗi của `LIVA_VAD_BARGE_IN_MIN_MS`; rỗng hoặc không hợp
/// lệ thì dùng `DEFAULT_BARGE_IN_MIN_MS`, vượt [`MAX_BARGE_IN_MIN_MS`] thì kẹp trần kèm `warn!` (SEC-A2-04).
pub fn barge_in_min_duration_from(raw: Option<&str>) -> std::time::Duration {
    let ms = match raw {
        Some(v) => v.trim().parse::<u64>().unwrap_or_else(|_| {
            tracing::warn!(
                value = %v,
                default_ms = DEFAULT_BARGE_IN_MIN_MS,
                "LIVA_VAD_BARGE_IN_MIN_MS không hợp lệ; dùng mặc định"
            );
            DEFAULT_BARGE_IN_MIN_MS
        }),
        None => DEFAULT_BARGE_IN_MIN_MS,
    };
    let clamped = if ms > MAX_BARGE_IN_MIN_MS {
        tracing::warn!(
            requested_ms = ms,
            max_ms = MAX_BARGE_IN_MIN_MS,
            "LIVA_VAD_BARGE_IN_MIN_MS vượt trần tối đa; kẹp về MAX_BARGE_IN_MIN_MS"
        );
        MAX_BARGE_IN_MIN_MS
    } else {
        ms
    };
    std::time::Duration::from_millis(clamped)
}

/// Đọc `LIVA_VAD_BARGE_IN_MIN_MS`; giá trị không hợp lệ thì dùng mặc định.
pub fn barge_in_min_duration() -> std::time::Duration {
    barge_in_min_duration_from(std::env::var("LIVA_VAD_BARGE_IN_MIN_MS").ok().as_deref())
}

/// Resolve the Silero VAD model path shared by the server and verify bins.
///
/// Priority: `LIVA_VAD_MODEL_PATH` env (honored even if missing, so the
/// caller's "not found" error names the user's explicit choice) →
/// standalone v6 model `models/silero_vad_v6.onnx` resolved via
/// `crate::resolve_resource_path` across repo, user data dir, and exe resources →
/// legacy copy bundled in the STT model dir.
pub fn resolve_model_path(stt_model_dir: &str) -> std::path::PathBuf {
    use std::path::PathBuf;
    if let Ok(p) = std::env::var("LIVA_VAD_MODEL_PATH")
        && !p.trim().is_empty()
    {
        return PathBuf::from(p);
    }
    let candidate = crate::resolve_resource_path("models/silero_vad_v6.onnx");
    if candidate.exists() {
        return candidate;
    }
    let legacy = crate::resolve_resource_path(&format!("{stt_model_dir}/silero_vad.onnx"));
    if legacy.exists() {
        return legacy;
    }
    candidate
}

/// Bộ đếm trạng thái thuần (không phụ thuộc ONNX) cho máy trạng thái debounce VAD.
#[derive(Debug, Default, Clone)]
pub(crate) struct VadDebounceState {
    consecutive_speech_frames: usize,
    consecutive_silence_frames: usize,
    is_speaking: bool,
    /// Số khung có tiếng nói cộng dồn từ `SpeechStart` của đoạn hiện tại.
    segment_speech_frames: usize,
    sustained_emitted: bool,
    /// N25: đã phát `SpeculativeProbe` trong đoạn nói hiện tại; khi người dùng nói
    /// tiếp (kể cả trùng khung với `SpeechSustained`), phải phát `SpeechResumed` để
    /// huỷ prefill trước đang chạy.
    speculative_pending: bool,
}

impl VadDebounceState {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn force_speech_end(&mut self) {
        self.reset();
    }

    pub(crate) fn step(
        &mut self,
        config: &VadConfig,
        is_speech: bool,
        confidence: f32,
        stage0: Option<&Stage0Metrics>,
    ) -> Option<VadEvent> {
        if is_speech {
            self.consecutive_speech_frames += 1;
            self.consecutive_silence_frames = 0;

            if !self.is_speaking {
                // Tier 1 Fast Trigger: High confidence (p >= 0.85) fires SpeechStart on frame 1
                let is_high_confidence =
                    config.fast_start_enabled && confidence >= config.high_confidence_threshold;

                // Tier 2 Energy Boosted Trigger: Acoustic energy surge + strong probability
                let is_energy_boosted = config.fast_start_enabled
                    && stage0.is_some_and(|m| {
                        m.rms_energy >= config.energy_threshold * 4.0 && confidence >= 0.70
                    });

                // Standard Debounce Trigger: N consecutive speech frames
                let meets_debounce =
                    self.consecutive_speech_frames >= config.speech_start_threshold;

                if is_high_confidence || is_energy_boosted || meets_debounce {
                    self.is_speaking = true;
                    self.segment_speech_frames = self.consecutive_speech_frames;
                    self.sustained_emitted = false;
                    self.speculative_pending = false;
                    return Some(VadEvent::SpeechStart);
                }
            } else {
                // Đang trong đoạn nói: cộng dồn khung có tiếng (N24).
                self.segment_speech_frames += 1;
                if let Some(need) = config.sustained_speech_frames
                    && !self.sustained_emitted
                    && self.segment_speech_frames >= need
                {
                    self.sustained_emitted = true;
                    return Some(VadEvent::SpeechSustained {
                        speech_frames: self.segment_speech_frames,
                    });
                }
                // N25: nói tiếp sau khoảng lặng đã bắn `SpeculativeProbe` → báo huỷ prefill trước.
                if self.speculative_pending {
                    self.speculative_pending = false;
                    return Some(VadEvent::SpeechResumed);
                }
            }
        } else {
            self.consecutive_silence_frames += 1;
            self.consecutive_speech_frames = 0;

            if self.is_speaking {
                if let Some(spec_frames) = config.speculative_probe_threshold
                    && self.consecutive_silence_frames == spec_frames
                {
                    self.speculative_pending = true;
                    return Some(VadEvent::SpeculativeProbe {
                        consecutive_silence_frames: self.consecutive_silence_frames,
                    });
                }

                if let Some(probe_frames) = config.silence_probe_threshold
                    && self.consecutive_silence_frames == probe_frames
                {
                    return Some(VadEvent::SilenceProbe {
                        consecutive_silence_frames: self.consecutive_silence_frames,
                    });
                }

                if self.consecutive_silence_frames >= config.speech_end_threshold {
                    self.is_speaking = false;
                    self.speculative_pending = false;
                    return Some(VadEvent::SpeechEnd);
                }
            }
        }
        None
    }
}

pub struct VadEngine {
    /// The immutable ONNX model is shared across WebSocket sessions. `Session::run`
    /// needs mutable access, so inference is serialized while recurrent state stays
    /// on each `VadEngine` fork below.
    session: Arc<Mutex<Session>>,
    config: VadConfig,
    state: Vec<f32>, // recurrent state buffer [2, 1, 128]
    /// Sliding context samples prepended before each frame per official
    /// `snakers4/silero-vad` `OnnxWrapper` contract (64 samples at 16 kHz ->
    /// `[1, 576]` for a 512-sample frame; 32 samples at 8 kHz -> `[1, 288]`).
    /// Cleared alongside `state` on `reset()` and initialized to zeros per `fork_session()`.
    context: Vec<f32>,

    // Internal audio buffering
    residual_buffer: Vec<f32>,

    // Debounce counters
    debounce: VadDebounceState,

    // Real-time telemetry metrics
    last_stage0: Option<Stage0Metrics>,
    last_confidence: f32,
}

/// Maximum capacity for the internal residual buffer (32,000 samples = 2.0s at 16kHz).
/// Prevents unbounded heap growth in case of frame consumption lag or corrupted inputs.
pub const MAX_RESIDUAL_CAPACITY: usize = 32_000;

/// Sliding context length expected by official `snakers4/silero-vad` `OnnxWrapper`
/// at 16 kHz (`64` context + `512` frame = `[1, 576]`).
pub const SILERO_CONTEXT_SAMPLES_16K: usize = 64;

/// Sliding context length expected by official `snakers4/silero-vad` `OnnxWrapper`
/// at 8 kHz (`32` context + `256` frame = `[1, 288]`).
pub const SILERO_CONTEXT_SAMPLES_8K: usize = 32;

/// Number of leading context samples required by Silero VAD v5/v6 for a given sample rate.
pub fn silero_context_samples(sample_rate: i64) -> usize {
    if sample_rate == 8000 {
        SILERO_CONTEXT_SAMPLES_8K
    } else {
        SILERO_CONTEXT_SAMPLES_16K
    }
}

/// Lấy ra đúng một khung `frame_size` mẫu từ `residual`, trả `None` nếu
/// `frame_size == 0` (tránh vòng lặp vô hạn `SEC-A2-13`) hoặc chưa đủ mẫu.
fn pop_next_frame(residual: &mut Vec<f32>, frame_size: usize) -> Option<Vec<f32>> {
    if frame_size == 0 || residual.len() < frame_size {
        return None;
    }
    Some(residual.drain(0..frame_size).collect())
}

/// Concatenate `context` before `frame` (zero-padding sub-256 frames to 256 samples
/// to preserve legacy short-frame behavior) and return `(model_input, next_context)`
/// where `next_context` holds the trailing `context.len()` samples of `model_input`.
pub(crate) fn build_silero_input_with_context(
    context: &[f32],
    frame: &[f32],
) -> (Vec<f32>, Vec<f32>) {
    let ctx_len = context.len();
    let effective_frame_len = frame.len().max(256);
    let mut input = Vec::with_capacity(ctx_len + effective_frame_len);
    input.extend_from_slice(context);
    input.extend_from_slice(frame);
    if frame.len() < 256 {
        input.resize(ctx_len + 256, 0.0);
    }
    let tail_start = input.len().saturating_sub(ctx_len);
    let next_context = input[tail_start..].to_vec();
    (input, next_context)
}

impl VadEngine {
    /// Initialize a new VAD Engine with the specified ONNX model path and config.
    pub fn new<P: AsRef<Path>>(model_path: P, config: VadConfig) -> Result<Self, String> {
        if config.frame_size == 0 {
            return Err("Invalid VAD frame_size 0 (must be > 0)".to_string());
        }
        if config.sample_rate <= 0 {
            return Err(format!(
                "Invalid VAD sample_rate {} (must be > 0)",
                config.sample_rate
            ));
        }
        if config.sample_rate == 16000 && !matches!(config.frame_size, 160 | 256 | 512) {
            return Err(format!(
                "Unsupported frame_size {} for Silero VAD at 16kHz (supported: 160, 256, 512)",
                config.frame_size
            ));
        }

        let session = Session::builder()
            .map_err(|e| format!("Failed to create SessionBuilder: {}", e))?
            .with_intra_threads(1)
            .map_err(|e| format!("Failed to configure intra threads: {}", e))?
            .with_inter_threads(1)
            .map_err(|e| format!("Failed to configure inter threads: {}", e))?
            .commit_from_file(model_path)
            .map_err(|e| format!("Failed to load VAD ONNX model: {}", e))?;

        // Initialize state to 0.0 with dimension [2, 1, 128] = 256 floats
        let state = vec![0.0f32; 2 * 128];
        let context = vec![0.0f32; silero_context_samples(config.sample_rate)];

        Ok(Self {
            session: Arc::new(Mutex::new(session)),
            config,
            state,
            context,
            residual_buffer: Vec::new(),
            debounce: VadDebounceState::default(),
            last_stage0: None,
            last_confidence: 0.0,
        })
    }

    /// Create a stream-local VAD state while reusing the already-loaded ONNX model.
    pub fn fork_session(&self) -> Self {
        Self {
            session: Arc::clone(&self.session),
            config: self.config,
            state: vec![0.0; 2 * 128],
            context: vec![0.0; silero_context_samples(self.config.sample_rate)],
            residual_buffer: Vec::new(),
            debounce: VadDebounceState::default(),
            last_stage0: None,
            last_confidence: 0.0,
        }
    }

    /// Reset recurrent states, sliding audio context, and debounce counters.
    pub fn reset(&mut self) {
        self.state.fill(0.0);
        self.context.fill(0.0);
        self.residual_buffer.clear();
        self.debounce.reset();
        self.last_stage0 = None;
        self.last_confidence = 0.0;
    }

    pub fn config(&self) -> &VadConfig {
        &self.config
    }

    pub fn is_speaking(&self) -> bool {
        self.debounce.is_speaking
    }

    pub fn last_confidence(&self) -> f32 {
        self.last_confidence
    }

    pub fn last_stage0(&self) -> Option<Stage0Metrics> {
        self.last_stage0
    }

    /// Current number of unconsumed samples in the internal residual buffer.
    pub fn residual_buffer_len(&self) -> usize {
        self.residual_buffer.len()
    }

    /// Push raw PCM samples and process any complete frames (160, 256, or 512 samples).
    /// Returns a list of VAD events triggered during processing with their confidence score.
    pub fn process_audio(&mut self, samples: &[f32]) -> Result<Vec<(VadEvent, f32)>, String> {
        let samples_to_append = if samples.len() > MAX_RESIDUAL_CAPACITY {
            &samples[samples.len() - MAX_RESIDUAL_CAPACITY..]
        } else {
            samples
        };

        let total_len = self.residual_buffer.len() + samples_to_append.len();
        if total_len > MAX_RESIDUAL_CAPACITY {
            let excess = total_len - MAX_RESIDUAL_CAPACITY;
            self.residual_buffer.drain(0..excess);
        }
        self.residual_buffer.extend_from_slice(samples_to_append);
        let mut events = Vec::new();
        let frame_size = self.config.frame_size;
        if frame_size == 0 {
            tracing::warn!("VAD frame_size == 0; bỏ qua audio để tránh vòng lặp vô hạn");
            self.residual_buffer.clear();
            return Ok(events);
        }

        while let Some(frame) = pop_next_frame(&mut self.residual_buffer, frame_size) {
            // Stage 0: Instantaneous Energy & Zero-Crossing Rate pre-filtering (<1ms)
            let stage0 = compute_stage0_metrics(
                &frame,
                self.config.energy_threshold,
                self.config.zcr_min,
                self.config.zcr_max,
            );
            self.last_stage0 = Some(stage0);

            // Stage 1: Silero VAD v6 Neural Model Inference
            let (is_speech, confidence) = match self.run_inference(&frame) {
                Ok(res) => res,
                Err(err) => {
                    self.residual_buffer.clear();
                    return Err(err);
                }
            };
            self.last_confidence = confidence;

            // Two-Tier Decision and State Machine update
            if let Some(event) =
                self.update_state_machine_with_metrics(is_speech, confidence, Some(&stage0))
            {
                events.push((event, confidence));
            }
        }

        Ok(events)
    }

    /// Execute ONNX Runtime forward pass for a single frame.
    fn run_inference(&mut self, frame: &[f32]) -> Result<(bool, f32), String> {
        let (input_with_context, next_context) =
            build_silero_input_with_context(&self.context, frame);
        let input_size = input_with_context.len();

        let inputs = ort::inputs![
            "input" => Value::from_array((vec![1, input_size], input_with_context)).map_err(|e| e.to_string())?,
            "sr" => Value::from_array((vec![1], vec![self.config.sample_rate])).map_err(|e| e.to_string())?,
            "state" => Value::from_array((vec![2, 1, 128], self.state.clone())).map_err(|e| e.to_string())?,
        ];

        let mut session = self
            .session
            .lock()
            .map_err(|_| "VAD ONNX session mutex poisoned".to_string())?;
        let outputs = session
            .run(inputs)
            .map_err(|e| format!("ONNX VAD run failed: {}", e))?;

        // 1. Extract Speech Confidence
        let output_tensor = outputs
            .get("output")
            .ok_or_else(|| "Missing output tensor".to_string())?;
        let (_, output_data) = output_tensor
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("Failed to extract output tensor: {}", e))?;
        let confidence = output_data[0];

        // 2. Extract and Update LSTM States & Sliding Context
        let state_n_tensor = outputs
            .get("stateN")
            .ok_or_else(|| "Missing stateN tensor".to_string())?;
        let (_, state_n_data) = state_n_tensor
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("Failed to extract stateN tensor: {}", e))?;

        self.state.copy_from_slice(state_n_data);
        self.context.copy_from_slice(&next_context);

        let is_speech = confidence >= self.config.threshold;
        Ok((is_speech, confidence))
    }

    /// Process the debouncing state machine with two-tier metrics.
    fn update_state_machine_with_metrics(
        &mut self,
        is_speech: bool,
        confidence: f32,
        stage0: Option<&Stage0Metrics>,
    ) -> Option<VadEvent> {
        self.debounce
            .step(&self.config, is_speech, confidence, stage0)
    }

    /// Immediately terminate speech state, clearing silence and speech counters.
    /// Used when Stage 1 Fast Cutoff triggers SpeechEnd early.
    pub fn force_speech_end(&mut self) {
        self.debounce.force_speech_end();
    }

    /// Legacy / test-facing interface for standard boolean state machine evaluation.
    pub fn test_update_state_machine(&mut self, is_speech: bool) -> Option<VadEvent> {
        self.update_state_machine_with_metrics(
            is_speech,
            if is_speech {
                self.config.threshold
            } else {
                0.0
            },
            None,
        )
    }

    /// Test-facing interface for fine-grained multi-tier evaluation.
    pub fn test_update_state_machine_with_confidence(
        &mut self,
        is_speech: bool,
        confidence: f32,
        rms_energy: f32,
    ) -> Option<VadEvent> {
        let stage0 = Stage0Metrics {
            rms_energy,
            zcr: 0.05,
            is_active: rms_energy >= self.config.energy_threshold,
        };
        self.update_state_machine_with_metrics(is_speech, confidence, Some(&stage0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage0_metrics_computes_rms_and_zcr_accurately() {
        let silence = vec![0.0f32; 160];
        let m_silence = compute_stage0_metrics(&silence, 0.001, 0.01, 0.50);
        assert_eq!(m_silence.rms_energy, 0.0);
        assert_eq!(m_silence.zcr, 0.0);
        assert!(!m_silence.is_active);

        // 1kHz sine wave at 16kHz (period = 16 samples)
        let mut sine = Vec::with_capacity(160);
        for i in 0..160 {
            let val = (2.0 * std::f32::consts::PI * i as f32 / 16.0).sin() * 0.5;
            sine.push(val);
        }
        let m_sine = compute_stage0_metrics(&sine, 0.001, 0.01, 0.50);
        assert!(m_sine.rms_energy > 0.3, "Sine RMS should be ~0.35");
        assert!(
            m_sine.zcr > 0.05 && m_sine.zcr < 0.20,
            "Sine ZCR in expected range"
        );
        assert!(m_sine.is_active);
    }

    #[test]
    fn sustained_frames_round_up_from_ms() {
        // Chỉ kiểm tra phép đổi; ms lấy từ mặc định khi biến môi trường không đặt.
        if std::env::var("LIVA_VAD_BARGE_IN_MIN_MS").is_ok() {
            return;
        }
        // 300 ms / 32 ms (512 mẫu @16 kHz) = 9,375 -> 10 khung.
        assert_eq!(barge_in_sustained_frames(512, 16000), Some(10));
        // 300 ms / 10 ms (160 mẫu) = 30 khung.
        assert_eq!(barge_in_sustained_frames(160, 16000), Some(30));
    }

    #[test]
    fn barge_in_min_duration_from_handles_default_zero_override_and_invalid() {
        assert_eq!(
            barge_in_min_duration_from(None),
            std::time::Duration::from_millis(DEFAULT_BARGE_IN_MIN_MS)
        );
        assert_eq!(
            barge_in_min_duration_from(Some("0")),
            std::time::Duration::ZERO
        );
        assert_eq!(
            barge_in_min_duration_from(Some(" 180 ")),
            std::time::Duration::from_millis(180)
        );
        for invalid in ["", "   ", "-50", "abc"] {
            assert_eq!(
                barge_in_min_duration_from(Some(invalid)),
                std::time::Duration::from_millis(DEFAULT_BARGE_IN_MIN_MS),
                "invalid value {invalid:?} must fall back to DEFAULT_BARGE_IN_MIN_MS"
            );
        }
    }

    #[test]
    fn barge_in_sustained_frames_for_ms_handles_zero_and_rounding() {
        assert_eq!(barge_in_sustained_frames_for_ms(512, 16000, 0), None);
        assert_eq!(barge_in_sustained_frames_for_ms(0, 16000, 300), None);
        assert_eq!(barge_in_sustained_frames_for_ms(512, 0, 300), None);
        // 300 ms / 32 ms = 9,375 -> 10 khung.
        assert_eq!(
            barge_in_sustained_frames_for_ms(512, 16000, DEFAULT_BARGE_IN_MIN_MS),
            Some(10)
        );
        // 300 ms / 16 ms (256 mẫu @16 kHz) = 18,75 -> 19 khung.
        assert_eq!(
            barge_in_sustained_frames_for_ms(256, 16000, DEFAULT_BARGE_IN_MIN_MS),
            Some(19)
        );
        // 300 ms / 10 ms (160 mẫu @16 kHz) = 30 khung.
        assert_eq!(
            barge_in_sustained_frames_for_ms(160, 16000, DEFAULT_BARGE_IN_MIN_MS),
            Some(30)
        );
        // Ngưỡng nhỏ khác 0 luôn làm tròn lên ít nhất 1 khung.
        assert_eq!(barge_in_sustained_frames_for_ms(512, 16000, 1), Some(1));
    }

    #[test]
    fn sec_a2_04_barge_in_min_ms_kep_tran_va_giu_mac_dinh() {
        assert_eq!(DEFAULT_BARGE_IN_MIN_MS, 300);
        assert_eq!(MAX_BARGE_IN_MIN_MS, 2_000);
        assert_eq!(
            barge_in_min_duration_from(None),
            std::time::Duration::from_millis(300)
        );
        assert_eq!(
            barge_in_min_duration_from(Some("0")),
            std::time::Duration::ZERO
        );
        assert_eq!(
            barge_in_min_duration_from(Some("2000")),
            std::time::Duration::from_millis(MAX_BARGE_IN_MIN_MS)
        );
        assert_eq!(
            barge_in_min_duration_from(Some("2001")),
            std::time::Duration::from_millis(MAX_BARGE_IN_MIN_MS)
        );
        assert_eq!(
            barge_in_min_duration_from(Some("9999999999")),
            std::time::Duration::from_millis(MAX_BARGE_IN_MIN_MS)
        );
    }

    #[test]
    fn sec_a2_13_sample_rate_va_frame_size_bang_khong_khong_tat_nguong_hay_treo() {
        // LIVA_VAD_SAMPLE_RATE=0 / âm / lạ phải rơi về 16000 -> không âm thầm tắt ngưỡng N24
        for bad in ["0", "-16000", "abc", "", "12345"] {
            let sr = vad_sample_rate_from(Some(bad));
            assert_eq!(sr, DEFAULT_VAD_SAMPLE_RATE, "bad sample_rate={bad:?}");
            assert_eq!(
                barge_in_sustained_frames_for_ms(512, sr as usize, DEFAULT_BARGE_IN_MIN_MS),
                Some(10)
            );
        }
        assert_eq!(vad_sample_rate_from(None), 16_000);
        for ok_sr in ["8000", "16000", "32000", "48000"] {
            assert_eq!(
                vad_sample_rate_from(Some(ok_sr)),
                ok_sr.parse::<i64>().unwrap()
            );
        }

        // frame_size == 0 và sample_rate <= 0 bị chặn sớm ở VadEngine::new
        let err_fs = match VadEngine::new(
            "nonexistent.onnx",
            VadConfig {
                sample_rate: 8000,
                frame_size: 0,
                ..VadConfig::default()
            },
        ) {
            Err(e) => e,
            Ok(_) => panic!("frame_size=0 phải trả lỗi"),
        };
        assert!(
            err_fs.contains("frame_size"),
            "lỗi phải nêu frame_size: {err_fs}"
        );

        let err_sr = match VadEngine::new(
            "nonexistent.onnx",
            VadConfig {
                sample_rate: 0,
                frame_size: 512,
                ..VadConfig::default()
            },
        ) {
            Err(e) => e,
            Ok(_) => panic!("sample_rate=0 phải trả lỗi"),
        };
        assert!(
            err_sr.contains("sample_rate"),
            "lỗi phải nêu sample_rate: {err_sr}"
        );

        // pop_next_frame với frame_size=0 trả None ngay (không vòng lặp vô hạn)
        let mut residual = vec![0.1f32; 512];
        assert!(pop_next_frame(&mut residual, 0).is_none());
        assert_eq!(residual.len(), 512);
    }

    #[test]
    fn speech_sustained_counts_only_speech_frames_not_trailing_silence() {
        let model_path = resolve_model_path("models/nemotron-asr");
        if !model_path.exists() {
            eprintln!("skip: Silero VAD model not present");
            return;
        }
        let config = VadConfig {
            sustained_speech_frames: Some(4),
            speech_end_threshold: 45,
            ..VadConfig::default()
        };
        let mut engine = VadEngine::new(&model_path, config).expect("load Silero VAD model");

        // Khung đầu (p=0,9) mở đoạn; 2 khung nữa vẫn dưới 4.
        assert_eq!(
            engine.test_update_state_machine_with_confidence(true, 0.9, 0.01),
            Some(VadEvent::SpeechStart)
        );
        assert_eq!(engine.test_update_state_machine(true), None);
        assert_eq!(engine.test_update_state_machine(true), None);
        // Im lặng (debounce) không được cộng dồn.
        for _ in 0..20 {
            assert_eq!(engine.test_update_state_machine(false), None);
        }
        // Khung có tiếng thứ 4 -> sustained, đúng một lần.
        assert_eq!(
            engine.test_update_state_machine(true),
            Some(VadEvent::SpeechSustained { speech_frames: 4 })
        );
        assert_eq!(engine.test_update_state_machine(true), None);
    }

    #[test]
    fn fast_start_triggers_speech_start_on_single_high_confidence_frame() {
        let model_path = resolve_model_path("models/nemotron-asr");
        if !model_path.exists() {
            eprintln!("skip: Silero VAD model not present");
            return;
        }

        let mut engine =
            VadEngine::new(&model_path, VadConfig::default()).expect("load Silero VAD model");
        assert!(!engine.is_speaking());

        // High confidence (p=0.90 >= 0.85) should trigger immediately on frame 1
        let event = engine.test_update_state_machine_with_confidence(true, 0.90, 0.01);
        assert_eq!(
            event,
            Some(VadEvent::SpeechStart),
            "Single high-confidence frame must trigger SpeechStart immediately"
        );
        assert!(engine.is_speaking());
    }

    #[test]
    fn standard_debounce_triggers_speech_start_after_n_frames() {
        let model_path = resolve_model_path("models/nemotron-asr");
        if !model_path.exists() {
            eprintln!("skip: Silero VAD model not present");
            return;
        }

        let mut engine =
            VadEngine::new(&model_path, VadConfig::default()).expect("load Silero VAD model");
        assert!(!engine.is_speaking());

        // Low confidence (p=0.55 < 0.85) requires 3 frames
        assert_eq!(
            engine.test_update_state_machine_with_confidence(true, 0.55, 0.002),
            None
        );
        assert_eq!(
            engine.test_update_state_machine_with_confidence(true, 0.55, 0.002),
            None
        );
        assert_eq!(
            engine.test_update_state_machine_with_confidence(true, 0.55, 0.002),
            Some(VadEvent::SpeechStart)
        );
        assert!(engine.is_speaking());
    }

    #[test]
    fn multi_frame_sizes_160_256_512_run_inference_successfully() {
        let model_path = resolve_model_path("models/nemotron-asr");
        if !model_path.exists() {
            eprintln!("skip: Silero VAD model not present");
            return;
        }

        // Test 160-sample (10ms) frame size
        let config_160 = VadConfig {
            frame_size: 160,
            ..VadConfig::ultra_low_latency()
        };
        let mut engine_160 =
            VadEngine::new(&model_path, config_160).expect("load 160-sample VAD engine");
        let res_160 = engine_160.process_audio(&vec![0.0f32; 160 * 3]);
        assert!(
            res_160.is_ok(),
            "160-sample frame processing failed: {:?}",
            res_160.err()
        );

        // Test 256-sample (16ms) frame size
        let config_256 = VadConfig {
            frame_size: 256,
            ..VadConfig::fast()
        };
        let mut engine_256 =
            VadEngine::new(&model_path, config_256).expect("load 256-sample VAD engine");
        let res_256 = engine_256.process_audio(&vec![0.0f32; 256 * 3]);
        assert!(res_256.is_ok(), "256-sample frame processing failed");

        // Test 512-sample (32ms) frame size
        let config_512 = VadConfig::default();
        let mut engine_512 =
            VadEngine::new(&model_path, config_512).expect("load 512-sample VAD engine");
        let res_512 = engine_512.process_audio(&vec![0.0f32; 512 * 3]);
        assert!(res_512.is_ok(), "512-sample frame processing failed");
    }

    #[test]
    fn fork_session_starts_with_independent_stream_state() {
        let model_path = resolve_model_path("models/nemotron-asr");
        if !model_path.exists() {
            eprintln!("skip: Silero VAD model not present");
            return;
        }

        let mut source =
            VadEngine::new(&model_path, VadConfig::default()).expect("load Silero VAD model");
        for _ in 0..source.config.speech_start_threshold {
            let _ = source.test_update_state_machine(true);
        }
        assert!(source.is_speaking());

        let fork = source.fork_session();

        assert!(
            Arc::ptr_eq(&source.session, &fork.session),
            "forks should reuse the loaded ONNX model"
        );
        assert!(
            source.is_speaking(),
            "fork must not reset the source session"
        );
        assert!(!fork.is_speaking(), "fork must start outside an utterance");
        assert!(fork.state.iter().all(|&value| value == 0.0));
        assert_eq!(fork.context.len(), SILERO_CONTEXT_SAMPLES_16K);
        assert!(fork.context.iter().all(|&value| value == 0.0));
        assert!(fork.residual_buffer.is_empty());
        assert_eq!(fork.debounce.consecutive_speech_frames, 0);
        assert_eq!(fork.debounce.consecutive_silence_frames, 0);
    }

    #[test]
    fn forked_sessions_can_run_shared_model_concurrently() {
        let model_path = resolve_model_path("models/nemotron-asr");
        if !model_path.exists() {
            eprintln!("skip: Silero VAD model not present");
            return;
        }

        let prototype =
            VadEngine::new(&model_path, VadConfig::default()).expect("load Silero VAD model");
        let mut session_a = prototype.fork_session();
        let mut session_b = prototype.fork_session();

        let worker_a = std::thread::spawn(move || session_a.process_audio(&vec![0.0; 512 * 4]));
        let worker_b = std::thread::spawn(move || session_b.process_audio(&vec![0.1; 512 * 4]));

        assert!(worker_a.join().expect("session A thread").is_ok());
        assert!(worker_b.join().expect("session B thread").is_ok());
        assert!(
            prototype.state.iter().all(|&value| value == 0.0),
            "session inference must not mutate the process-level prototype"
        );
        assert!(
            prototype.context.iter().all(|&value| value == 0.0),
            "session inference must not mutate the process-level prototype context"
        );
    }

    #[test]
    fn test_silence_probe_fires_at_frame_6_without_clearing_speech_state() {
        let model_path = resolve_model_path("models/nemotron-asr");
        if !model_path.exists() {
            eprintln!("skip: Silero VAD model not present");
            return;
        }

        let config = VadConfig {
            silence_probe_threshold: Some(6),
            speech_end_threshold: 14,
            ..VadConfig::default()
        };
        let mut engine = VadEngine::new(&model_path, config).expect("load Silero VAD model");

        // Fast start into speaking state
        let _ = engine.test_update_state_machine_with_confidence(true, 0.90, 0.01);
        assert!(engine.is_speaking());

        // Feed 5 frames of silence - should return None
        for _ in 1..=5 {
            let ev = engine.test_update_state_machine(false);
            assert_eq!(ev, None);
            assert!(engine.is_speaking());
        }

        // Frame 6 should trigger SilenceProbe { consecutive_silence_frames: 6 }
        let ev6 = engine.test_update_state_machine(false);
        assert_eq!(
            ev6,
            Some(VadEvent::SilenceProbe {
                consecutive_silence_frames: 6
            })
        );
        assert!(
            engine.is_speaking(),
            "Speech state must remain active on probe"
        );
    }

    #[test]
    fn test_vietnamese_hesitation_pause_bridges_across_silence_probe() {
        let model_path = resolve_model_path("models/nemotron-asr");
        if !model_path.exists() {
            eprintln!("skip: Silero VAD model not present");
            return;
        }

        let config = VadConfig {
            silence_probe_threshold: Some(6),
            speech_end_threshold: 14,
            ..VadConfig::default()
        };
        let mut engine = VadEngine::new(&model_path, config).expect("load Silero VAD model");

        // Start speaking
        let _ = engine.test_update_state_machine_with_confidence(true, 0.90, 0.01);
        assert!(engine.is_speaking());

        // Pause for 7 frames (224ms @ 32ms) - simulate hesitation particle "ờ...", "thì..."
        for f in 1..=7 {
            let ev = engine.test_update_state_machine(false);
            if f == 6 {
                assert_eq!(
                    ev,
                    Some(VadEvent::SilenceProbe {
                        consecutive_silence_frames: 6
                    })
                );
            } else {
                assert_eq!(ev, None);
            }
        }
        assert!(engine.is_speaking());

        // User speaks again
        let ev_speech = engine.test_update_state_machine_with_confidence(true, 0.80, 0.01);
        assert_eq!(
            ev_speech, None,
            "Already speaking, no new SpeechStart event"
        );
        assert!(engine.is_speaking());
        assert_eq!(engine.debounce.consecutive_silence_frames, 0);
    }

    #[test]
    fn test_stage3_timeout_fires_at_frame_14() {
        let model_path = resolve_model_path("models/nemotron-asr");
        if !model_path.exists() {
            eprintln!("skip: Silero VAD model not present");
            return;
        }

        let config = VadConfig {
            silence_probe_threshold: Some(6),
            speech_end_threshold: 14,
            ..VadConfig::default()
        };
        let mut engine = VadEngine::new(&model_path, config).expect("load Silero VAD model");

        let _ = engine.test_update_state_machine_with_confidence(true, 0.90, 0.01);
        assert!(engine.is_speaking());

        for f in 1..=13 {
            let ev = engine.test_update_state_machine(false);
            if f == 6 {
                assert_eq!(
                    ev,
                    Some(VadEvent::SilenceProbe {
                        consecutive_silence_frames: 6
                    })
                );
            } else {
                assert_eq!(ev, None);
            }
            assert!(engine.is_speaking());
        }

        // Frame 14 triggers SpeechEnd
        let ev14 = engine.test_update_state_machine(false);
        assert_eq!(ev14, Some(VadEvent::SpeechEnd));
        assert!(!engine.is_speaking());
    }

    #[test]
    fn test_force_speech_end_resets_vad_state() {
        let model_path = resolve_model_path("models/nemotron-asr");
        if !model_path.exists() {
            eprintln!("skip: Silero VAD model not present");
            return;
        }

        let config = VadConfig {
            silence_probe_threshold: Some(6),
            speech_end_threshold: 14,
            ..VadConfig::default()
        };
        let mut engine = VadEngine::new(&model_path, config).expect("load Silero VAD model");

        let _ = engine.test_update_state_machine_with_confidence(true, 0.90, 0.01);
        assert!(engine.is_speaking());

        // Reach frame 6 probe
        for _ in 1..=6 {
            let _ = engine.test_update_state_machine(false);
        }
        assert!(engine.is_speaking());
        assert_eq!(engine.debounce.consecutive_silence_frames, 6);

        // Stage 1 Fast Cutoff forces end
        engine.force_speech_end();
        assert!(!engine.is_speaking());
        assert_eq!(engine.debounce.consecutive_silence_frames, 0);

        // Subsequent silence frames should not trigger SpeechEnd
        for _ in 1..=14 {
            let ev = engine.test_update_state_machine(false);
            assert_eq!(ev, None);
        }
    }

    #[test]
    fn test_speculative_probe_fires_at_frame_4_and_silence_probe_at_frame_6() {
        let model_path = resolve_model_path("models/nemotron-asr");
        if !model_path.exists() {
            eprintln!("skip: Silero VAD model not present");
            return;
        }

        let config = VadConfig {
            speculative_probe_threshold: Some(4),
            silence_probe_threshold: Some(6),
            speech_end_threshold: 14,
            ..VadConfig::default()
        };
        let mut engine = VadEngine::new(&model_path, config).expect("load Silero VAD model");

        let _ = engine.test_update_state_machine_with_confidence(true, 0.90, 0.01);
        assert!(engine.is_speaking());

        // Frames 1-3: None
        for _ in 1..=3 {
            let ev = engine.test_update_state_machine(false);
            assert_eq!(ev, None);
            assert!(engine.is_speaking());
        }

        // Frame 4: SpeculativeProbe (128 ms mark)
        let ev4 = engine.test_update_state_machine(false);
        assert_eq!(
            ev4,
            Some(VadEvent::SpeculativeProbe {
                consecutive_silence_frames: 4
            })
        );
        assert!(engine.is_speaking());

        // Frame 5: None
        let ev5 = engine.test_update_state_machine(false);
        assert_eq!(ev5, None);
        assert!(engine.is_speaking());

        // Frame 6: SilenceProbe (~192ms mark)
        let ev6 = engine.test_update_state_machine(false);
        assert_eq!(
            ev6,
            Some(VadEvent::SilenceProbe {
                consecutive_silence_frames: 6
            })
        );
        assert!(engine.is_speaking());
    }

    #[test]
    fn vad_emits_speech_resumed_when_user_continues_after_speculative_probe() {
        let config = VadConfig {
            speculative_probe_threshold: Some(4),
            silence_probe_threshold: Some(6),
            speech_end_threshold: 14,
            sustained_speech_frames: Some(3),
            ..VadConfig::default()
        };
        let mut sm = VadDebounceState::default();

        assert_eq!(
            sm.step(&config, true, 0.90, None),
            Some(VadEvent::SpeechStart)
        );
        // Short pause (< 4 frames) followed by speech must NOT emit SpeechResumed.
        for _ in 0..3 {
            assert_eq!(sm.step(&config, false, 0.0, None), None);
        }
        assert_eq!(sm.step(&config, true, 0.90, None), None);

        // Pause reaching 4 frames emits SpeculativeProbe; speaking again hits
        // SpeechSustained on frame 3 and STILL emits SpeechResumed on frame 4!
        for _ in 0..3 {
            assert_eq!(sm.step(&config, false, 0.0, None), None);
        }
        assert_eq!(
            sm.step(&config, false, 0.0, None),
            Some(VadEvent::SpeculativeProbe {
                consecutive_silence_frames: 4
            })
        );
        assert_eq!(
            sm.step(&config, true, 0.90, None),
            Some(VadEvent::SpeechSustained { speech_frames: 3 })
        );
        assert_eq!(
            sm.step(&config, true, 0.90, None),
            Some(VadEvent::SpeechResumed)
        );
        assert_eq!(sm.step(&config, true, 0.90, None), None);
    }

    #[test]
    fn silero_context_input_shape_and_sliding_tail_16k_and_8k() {
        // 16 kHz contract: 64 context + 512 frame = 576 samples per ONNX call.
        assert_eq!(silero_context_samples(16000), SILERO_CONTEXT_SAMPLES_16K);
        let ctx0 = vec![0.0f32; SILERO_CONTEXT_SAMPLES_16K];
        let frame1: Vec<f32> = (0..512).map(|i| (i as f32 + 1.0) / 1000.0).collect();
        let (in1, ctx1) = build_silero_input_with_context(&ctx0, &frame1);
        assert_eq!(in1.len(), 64 + 512);
        assert!(in1[..64].iter().all(|&v| v == 0.0));
        assert_eq!(&in1[64..], frame1.as_slice());
        assert_eq!(ctx1.len(), 64);
        assert_eq!(ctx1.as_slice(), &frame1[512 - 64..]);

        let frame2: Vec<f32> = (0..512).map(|i| -(i as f32 + 1.0) / 1000.0).collect();
        let (in2, ctx2) = build_silero_input_with_context(&ctx1, &frame2);
        assert_eq!(in2.len(), 64 + 512);
        assert_eq!(&in2[..64], &frame1[512 - 64..]);
        assert_eq!(&in2[64..], frame2.as_slice());
        assert_eq!(ctx2.as_slice(), &frame2[512 - 64..]);

        // 8 kHz contract: 32 context + 256 frame = 288 samples.
        assert_eq!(silero_context_samples(8000), SILERO_CONTEXT_SAMPLES_8K);
        let ctx8 = vec![0.0f32; SILERO_CONTEXT_SAMPLES_8K];
        let frame8: Vec<f32> = (0..256).map(|i| i as f32 * 0.001).collect();
        let (in8, next8) = build_silero_input_with_context(&ctx8, &frame8);
        assert_eq!(in8.len(), 32 + 256);
        assert_eq!(next8.len(), 32);
        assert_eq!(next8.as_slice(), &frame8[256 - 32..]);

        // Legacy 160-sample short frame pads to 256 after the 64-sample context (= 320).
        let short_frame = vec![0.25f32; 160];
        let (in_short, next_short) = build_silero_input_with_context(&ctx1, &short_frame);
        assert_eq!(in_short.len(), 64 + 256);
        assert_eq!(&in_short[..64], ctx1.as_slice());
        assert_eq!(next_short.len(), 64);
    }

    #[test]
    fn reset_clears_silero_context_alongside_rnn_state() {
        let model_path = resolve_model_path("models/nemotron-asr");
        if !model_path.exists() {
            eprintln!("skip: Silero VAD model not present");
            return;
        }

        let mut engine =
            VadEngine::new(&model_path, VadConfig::default()).expect("load Silero VAD model");
        assert_eq!(engine.context.len(), SILERO_CONTEXT_SAMPLES_16K);
        assert!(engine.context.iter().all(|&v| v == 0.0));

        // Feed one distinct 512-sample frame so context captures its trailing 64 samples.
        let frame: Vec<f32> = (0..512).map(|i| ((i + 1) as f32) * 0.0005).collect();
        engine.process_audio(&frame).expect("process frame");
        assert_eq!(engine.context.as_slice(), &frame[512 - 64..]);
        assert!(engine.context.iter().any(|&v| v != 0.0));

        // Session boundary reset (G3.10) must zero both recurrent state and context.
        engine.reset();
        assert!(engine.state.iter().all(|&v| v == 0.0));
        assert!(engine.context.iter().all(|&v| v == 0.0));
    }
}
