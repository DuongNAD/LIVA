//! Wake-word gate: hands-free "LIVA" activation for always-on listening.
//!
//! v1 strategy (`asr_prefix`): the mic stream is always VAD-gated (Silero,
//! ~negligible CPU). When speech ends while the assistant is *asleep*, the
//! utterance is transcribed once and checked for a wake phrase ("liva",
//! "hey liva", …, diacritic-insensitive). On a match the gate opens for
//! `LIVA_WAKE_WINDOW_SECS` (extended on every interaction) and the SAME
//! utterance is forwarded to the pipeline — so "Liva, nhắn tin cho Nam" works
//! in one breath. Non-matching speech (game chat, phone calls) is dropped
//! without ever reaching the LLM. A dedicated openWakeWord-style detector can
//! later replace the transcription check behind this same gate API.
//!
//! Env:
//! - `LIVA_WAKE_MODE`         = off | asr_prefix | trained_model | hybrid (default off)
//! - `LIVA_WAKE_PHRASES`      = CSV, default catches "liva" + common STT mis-hearings
//! - `LIVA_WAKE_WINDOW_SECS`  = seconds the gate stays open (default 45)
//! - `LIVA_WAKE_MODEL_PATHS`  = CSV of classifier .onnx paths (trained_model/hybrid)
//! - `LIVA_WAKE_THRESHOLD`    = per-classifier confidence cutoff (default 0.58; set 0.85 manually for opt-in `wake_lyra_best_medium.onnx`)
//!
//! ## Hybrid (recommended for bilingual vi+en)
//! `hybrid` combines both tiers with OR logic: the trained classifier scans
//! continuously (tier 1 — fast, strong on English/clearly-pronounced "liva"),
//! AND when it *misses*, the end-of-utterance transcript is still checked for
//! "liva" (tier 2 — STT, more reliable for Vietnamese, which the
//! English-centric classifier handles poorly). Whichever tier catches it opens
//! the gate, so each covers the other's weak spot. False positives stay low
//! because the classifier's precision is high and the transcript must actually
//! contain "liva".

use crate::wake_model::TrainedWakeDetector;
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeMode {
    /// Gate disabled: every utterance reaches the pipeline (push-to-talk UX).
    Off,
    /// Transcribe-and-match gate as described in the module docs.
    AsrPrefix,
    /// Continuous streaming classifier trained with the Python
    /// livekit-wakeword toolkit (see `wake_model.rs`) — scans ambient audio
    /// directly, independent of VAD/STT.
    TrainedModel,
    /// Two-tier: trained classifier (tier 1) OR transcript match (tier 2).
    /// See the module docs — best for bilingual vi+en.
    Hybrid,
}

pub struct WakeGate {
    mode: WakeMode,
    /// Cụm đánh thức đã chuẩn hoá theo từng từ (giữ nguyên ranh giới từ).
    phrases: Vec<Vec<String>>,
    window: Duration,
    awake_until: Option<Instant>,
    trained_detector: Option<TrainedWakeDetector>,
    /// Ngưỡng confidence cho classifier; giữ lại để `score_clip` nạp lười dùng
    /// đúng con số mà `from_env` đã quyết.
    model_threshold: f32,
    /// Đã thử nạp classifier chưa — chặn việc thử lại mỗi lần probe khi thiếu file.
    detector_load_attempted: bool,
}

/// Classifier mặc định cho đường streaming/probe khi `LIVA_WAKE_MODEL_PATHS` để trống.
/// Artifact v3 personalized với 24 human positive và 20 negative audio clips;
/// hash được pin trong `data/models-manifest.json` và kiểm tra trước khi ORT nạp model.
const DEFAULT_PROBE_MODEL: &str = "wake_liva_en_v3.onnx";
pub const MIN_WAKE_THRESHOLD: f32 = 0.30;
pub const MAX_WAKE_THRESHOLD: f32 = 0.95;
pub const DEFAULT_WAKE_THRESHOLD: f32 = 0.58;

/// Xác thực ngưỡng tin cậy của classifier đánh thức trong `[0.30, 0.95]`.
pub fn validate_wake_threshold(threshold: f32) -> Result<f32, String> {
    if !threshold.is_finite() || !(MIN_WAKE_THRESHOLD..=MAX_WAKE_THRESHOLD).contains(&threshold) {
        return Err(format!(
            "Ngưỡng mô hình từ đánh thức phải nằm trong khoảng {MIN_WAKE_THRESHOLD:.2}..={MAX_WAKE_THRESHOLD:.2} (nhận {threshold})"
        ));
    }
    Ok(threshold)
}

/// Đọc `/voice/wakeModelThreshold` từ file cấu hình (trả `None` nếu thiếu hoặc ngoài dải hợp lệ).
pub fn wake_threshold_from_config_at(path: &Path) -> Option<f32> {
    let raw = std::fs::read_to_string(path).ok()?;
    let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
    val.pointer("/voice/wakeModelThreshold")
        .and_then(|v| v.as_f64())
        .map(|v| v as f32)
        .filter(|&v| validate_wake_threshold(v).is_ok())
}

/// Thứ tự ưu tiên ngưỡng classifier: `LIVA_WAKE_THRESHOLD` > `liva-config.json` > `DEFAULT_WAKE_THRESHOLD`.
/// Trả `(ngưỡng hiệu lực, có bị biến môi trường khoá không)`.
pub fn resolve_wake_threshold_from(env_val: Option<&str>, config_val: Option<f32>) -> (f32, bool) {
    if let Some(raw) = env_val
        && let Ok(parsed) = raw.trim().parse::<f32>()
        && validate_wake_threshold(parsed).is_ok()
    {
        return (parsed, true);
    }
    let from_cfg = config_val
        .filter(|&v| validate_wake_threshold(v).is_ok())
        .unwrap_or(DEFAULT_WAKE_THRESHOLD);
    (from_cfg, false)
}

pub fn configured_wake_threshold() -> (f32, bool) {
    let env = std::env::var("LIVA_WAKE_THRESHOLD").ok();
    let cfg = wake_threshold_from_config_at(&crate::config_file_path());
    resolve_wake_threshold_from(env.as_deref(), cfg)
}

pub fn configured_wake_mode_str() -> &'static str {
    match std::env::var("LIVA_WAKE_MODE")
        .unwrap_or_default()
        .to_lowercase()
        .as_str()
    {
        "asr_prefix" | "asr" | "on" => "asr_prefix",
        "trained_model" | "trained" | "model" => "trained_model",
        "hybrid" | "both" => "hybrid",
        _ => "off",
    }
}

/// Classifier tuỳ chọn (opt-in qua `LIVA_WAKE_MODEL_PATHS`; người dùng phải tự đặt
/// `LIVA_WAKE_THRESHOLD=0.85`, mã không tự đổi ngưỡng từ mặc định 0,58):
/// artifact C28c (`Hey Lyra` medium bổ sung hard-negative nhạc MUSAN, đặc trưng ACAV100M
/// `CC-BY-NC-SA`, `url: null`, chỉ dùng cục bộ không phân phối công khai theo QD-C17/QD-C28C).
/// KHÔNG bật làm mặc định vì nhạc nền `musan_music` vẫn đo được 1,00 FPPH ở 0,85 (trên đích 0,50;
/// tiếng Việt 0,00 FPPH trên 4,889 h).
pub const OPT_IN_LYRA_MEDIUM_MODEL: &str = "wake_lyra_best_medium.onnx";
pub const OPT_IN_LYRA_MEDIUM_THRESHOLD: f32 = 0.85;
/// Cụm đánh thức mặc định (C16, từ kết quả thực nghiệm C12): gồm tên hiển thị Lyra,
/// các cách Parakeet-TDT-0.6B-v3 thường chép lệch trên giọng bản ngữ (`hey lira`,
/// `hai lyra`, `hey laira`, `laira`, `lire`), cụm hai từ tiếng Việt (`lyra oi`,
/// `chao lyra`), và `hey liva` để tương thích ngược. Nhờ so khớp theo ranh giới từ,
/// các cụm 1 từ như `lyra`/`laira` không còn đánh thức nhầm trên `Lý ra`/`Lại ra`.
const DEFAULT_WAKE_PHRASES: &str =
    "hey lyra,lyra,hey lira,hai lyra,hey laira,laira,lire,lyra oi,chao lyra,hey liva";

/// Minimum target audio samples for one-shot clip evaluation in `score_clip`.
/// openWakeWord requires at least 16 embeddings (196 mel frames = 31,360 samples = 1.96s).
/// Clips shorter than 2.5s (40,000 samples @ 16kHz) are padded with leading silence
/// up to 40,000 samples to match the native streaming ring buffer duration.
pub const WAKE_PAD_TARGET_SAMPLES: usize = 40_000;

enum DetectorLoadOutcome {
    Loaded(TrainedWakeDetector),
    Missing { target: String },
    LoadError { target: String, reason: String },
}

/// Verify a resolver-produced model path without weakening the shared
/// traversal guard. Tauri dev may return `../../models/file.onnx`; the parent
/// becomes the trust root and only the basename is resolved inside that root.
fn verify_default_probe_candidate(
    candidate: &Path,
    expected_sha256: &str,
) -> Result<PathBuf, String> {
    let trust_root = candidate.parent().ok_or_else(|| {
        format!(
            "Wake classifier không có thư mục cha: {}",
            candidate.display()
        )
    })?;
    let file_name = candidate.file_name().ok_or_else(|| {
        format!(
            "Wake classifier không có tên file hợp lệ: {}",
            candidate.display()
        )
    })?;
    crate::artifact_trust::verify_trusted_file(trust_root, Path::new(file_name), expected_sha256)
}

impl WakeGate {
    pub fn from_env() -> Self {
        let mode = match std::env::var("LIVA_WAKE_MODE")
            .unwrap_or_default()
            .to_lowercase()
            .as_str()
        {
            "asr_prefix" | "asr" | "on" => WakeMode::AsrPrefix,
            "trained_model" | "trained" | "model" => WakeMode::TrainedModel,
            "hybrid" | "both" => WakeMode::Hybrid,
            _ => WakeMode::Off,
        };
        let phrases_raw =
            std::env::var("LIVA_WAKE_PHRASES").unwrap_or_else(|_| DEFAULT_WAKE_PHRASES.to_string());
        let window_secs = std::env::var("LIVA_WAKE_WINDOW_SECS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(45u64);
        let paths_raw = std::env::var("LIVA_WAKE_MODEL_PATHS").unwrap_or_default();
        let threshold = Self::model_threshold_from_env();
        let default_candidate =
            crate::resolve_resource_path(&format!("models/{}", DEFAULT_PROBE_MODEL));

        Self::from_config(
            mode,
            &phrases_raw,
            window_secs,
            &paths_raw,
            threshold,
            &default_candidate,
        )
    }

    /// Khởi tạo `WakeGate` từ cấu hình truyền tường minh (không đọc biến môi trường),
    /// dùng cho kiểm thử đường đánh thức qua Cốc song song an toàn (`K9 CUP-WAKE-PATH`).
    pub fn from_explicit_config(
        requested_mode: WakeMode,
        phrases_raw: &str,
        window_secs: u64,
        paths_raw: &str,
        threshold: f32,
    ) -> Self {
        let phrases = if phrases_raw.trim().is_empty() {
            DEFAULT_WAKE_PHRASES
        } else {
            phrases_raw
        };
        let default_candidate =
            crate::resolve_resource_path(&format!("models/{}", DEFAULT_PROBE_MODEL));
        Self::from_config(
            requested_mode,
            phrases,
            window_secs,
            paths_raw,
            threshold,
            &default_candidate,
        )
    }

    /// Trả `true` nếu mô hình ONNX classifier đã nạp thật vào RAM (không bị lùi về `AsrPrefix`).
    pub fn is_trained_detector_loaded(&self) -> bool {
        self.trained_detector.is_some()
    }

    fn from_config(
        requested_mode: WakeMode,
        phrases_raw: &str,
        window_secs: u64,
        paths_raw: &str,
        threshold: f32,
        default_candidate: &Path,
    ) -> Self {
        let phrases = parse_wake_phrases(phrases_raw);
        let (mode, trained_detector, detector_load_attempted) = if matches!(
            requested_mode,
            WakeMode::TrainedModel | WakeMode::Hybrid
        ) {
            match Self::load_trained_detector_from(paths_raw, threshold, default_candidate) {
                DetectorLoadOutcome::Loaded(d) => (requested_mode, Some(d), true),
                DetectorLoadOutcome::Missing { target } => {
                    tracing::warn!(
                        "LIVA_WAKE_MODE={:?} thiếu file classifier '{}' (model cục bộ không phân phối công khai) — tự lùi về asr_prefix (STT)",
                        requested_mode,
                        target
                    );
                    (WakeMode::AsrPrefix, None, true)
                }
                DetectorLoadOutcome::LoadError { target, reason } => {
                    tracing::error!(
                        "LIVA_WAKE_MODE={:?} không nạp được classifier '{}' ({}) — tự lùi về asr_prefix (STT)",
                        requested_mode,
                        target,
                        reason
                    );
                    (WakeMode::AsrPrefix, None, true)
                }
            }
        } else {
            // Mode Off/AsrPrefix: đường probe của widget không dùng classifier
            // (C30b), chỉ dựa vào STT. `score_clip` vẫn nạp lười nếu caller gọi
            // trực tiếp (vd. benchmark / stress test classifier).
            (requested_mode, None, false)
        };

        Self {
            mode,
            phrases,
            window: Duration::from_secs(window_secs),
            awake_until: None,
            trained_detector,
            model_threshold: threshold,
            detector_load_attempted,
        }
    }

    /// Khởi tạo `WakeGate` theo mode cố định cho unit test (không đọc env, không chạm đĩa).
    #[cfg(test)]
    pub(crate) fn for_mode_for_test(mode: WakeMode, model_threshold: f32) -> Self {
        Self {
            mode,
            phrases: parse_wake_phrases(DEFAULT_WAKE_PHRASES),
            window: Duration::from_secs(45),
            awake_until: None,
            trained_detector: None,
            model_threshold,
            detector_load_attempted: true,
        }
    }

    /// Ngưỡng confidence của classifier (`LIVA_WAKE_THRESHOLD` > `liva-config.json` > mặc định 0,58).
    pub fn model_threshold(&self) -> f32 {
        self.model_threshold
    }

    /// Cập nhật nóng ngưỡng confidence của cả `WakeGate` lẫn `TrainedWakeDetector` đang nạp.
    pub fn set_model_threshold(&mut self, threshold: f32) -> Result<f32, String> {
        let valid = validate_wake_threshold(threshold)?;
        if let Some(ref mut detector) = self.trained_detector {
            detector.set_threshold(valid)?;
        }
        self.model_threshold = valid;
        Ok(valid)
    }

    /// Tên chuỗi chế độ đánh thức hiện tại để trả trạng thái trung thực lên UI.
    pub fn mode_str(&self) -> &'static str {
        match self.mode {
            WakeMode::Off => "off",
            WakeMode::AsrPrefix => "asr_prefix",
            WakeMode::TrainedModel => "trained_model",
            WakeMode::Hybrid => "hybrid",
        }
    }

    fn model_threshold_from_env() -> f32 {
        configured_wake_threshold().0
    }

    /// Nạp classifier theo `LIVA_WAKE_MODEL_PATHS`; để trống thì thử
    /// [`DEFAULT_PROBE_MODEL`] ở các vị trí `models/` quen thuộc.
    fn load_trained_detector_from(
        paths_raw: &str,
        threshold: f32,
        default_candidate: &Path,
    ) -> DetectorLoadOutcome {
        let configured: Vec<String> = paths_raw
            .split(',')
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect();

        let mut paths = Vec::new();
        if !configured.is_empty() {
            let mut missing = Vec::new();
            for p in configured {
                if Path::new(&p).is_file() {
                    paths.push(p);
                } else {
                    missing.push(p);
                }
            }
            if paths.is_empty() {
                return DetectorLoadOutcome::Missing {
                    target: missing.join(", "),
                };
            }
            if !missing.is_empty() {
                tracing::warn!(
                    "Bỏ qua file wake classifier không tồn tại: {}",
                    missing.join(", ")
                );
            }
        } else {
            // BẮT BUỘC qua `resolve_resource_path`: `tauri dev` chạy core với cwd
            // `liva-desktop/src-tauri`, không phải gốc repo, nên `models/...`
            // trần sẽ trượt. Đúng lỗi đã làm Piper biến mất khỏi danh sách TTS
            // hôm 27/07/2026 — triệu chứng đọc như thiếu model, thực ra là cwd.
            let manifest_path = format!("models/{DEFAULT_PROBE_MODEL}");
            if !default_candidate.exists() {
                return DetectorLoadOutcome::Missing {
                    target: manifest_path,
                };
            }
            let verified = crate::artifact_trust::embedded_file_hash(&manifest_path).and_then(
                |expected_hash| verify_default_probe_candidate(default_candidate, &expected_hash),
            );
            match verified {
                Ok(path) => paths.push(path.to_string_lossy().into_owned()),
                Err(reason) => {
                    return DetectorLoadOutcome::LoadError {
                        target: default_candidate.display().to_string(),
                        reason,
                    };
                }
            }
        }

        match TrainedWakeDetector::new(&paths, threshold) {
            Ok(d) => {
                tracing::info!("Wake classifier đã nạp: {}", paths.join(", "));
                DetectorLoadOutcome::Loaded(d)
            }
            Err(e) => DetectorLoadOutcome::LoadError {
                target: paths.join(", "),
                reason: e.to_string(),
            },
        }
    }

    fn load_trained_detector_for_probe(threshold: f32) -> Option<TrainedWakeDetector> {
        let paths_raw = std::env::var("LIVA_WAKE_MODEL_PATHS").unwrap_or_default();
        let default_candidate =
            crate::resolve_resource_path(&format!("models/{}", DEFAULT_PROBE_MODEL));
        match Self::load_trained_detector_from(&paths_raw, threshold, &default_candidate) {
            DetectorLoadOutcome::Loaded(d) => Some(d),
            DetectorLoadOutcome::Missing { target } => {
                tracing::warn!(
                    "Không tìm thấy classifier '{}' — cổng đánh thức của widget chỉ còn dựa vào STT (asr_prefix)",
                    target
                );
                None
            }
            DetectorLoadOutcome::LoadError { target, reason } => {
                tracing::error!(
                    "Không nạp được wake classifier '{}' ({}) — cổng đánh thức của widget chỉ còn dựa vào STT (asr_prefix)",
                    target,
                    reason
                );
                None
            }
        }
    }

    /// Feed ambient 16kHz mono audio to the trained classifier (no-op in any
    /// other mode). On a hit the gate opens exactly like `try_wake` and the
    /// classifier name + score is returned for logging.
    pub fn check_streaming(&mut self, samples: &[f32]) -> Option<(String, f32)> {
        // `uses_model()` là bắt buộc: nếu caller gọi trực tiếp `score_clip`
        // (nạp lười detector cho benchmark/test) thì `trained_detector` có thể
        // tồn tại ngay cả ở mode Off/AsrPrefix. Thiếu chốt này thì quét
        // streaming sẽ tự mở gate trong chế độ không cho dùng classifier.
        if !self.uses_model() {
            return None;
        }
        let hit = self.trained_detector.as_mut()?.push_and_check(samples)?;
        self.note_activity();
        Some(hit)
    }

    /// Chấm điểm MỘT clip bằng classifier đã train — một phát, không đụng vòng
    /// đệm streaming, không mở gate. Trên đường `OP_WAKE_PROBE`
    /// (`VoiceCoordinator::evaluate_wake_probe`), hàm này chỉ được gọi khi
    /// `uses_model()` là `true` (`TrainedModel` hoặc `Hybrid`, C30b); ở `Off`
    /// và `AsrPrefix` đường probe bỏ qua classifier và chỉ dựa vào STT.
    ///
    /// Vì sao tồn tại song song với so-cụm-từ bằng STT ở chế độ dùng model:
    /// hai tầng hỏng độc lập nhau. Đường STT (`transcribe_for_wake`) **nhạy
    /// với cách clip rơi vào biên chunk** — đo 2026-07-27 trên cùng một nội
    /// dung dịch đầu 0/60/120/200/300 ms cho ra chữ / rỗng / rỗng / rỗng /
    /// chữ, tái lập y hệt qua các lần chạy. Classifier chạy trên cửa sổ mel
    /// 2,5 s nên không dính kiểu hỏng đó.
    ///
    /// Nạp lười: nếu `trained_detector` chưa sẵn sàng (vd. caller ngoài gọi
    /// trực tiếp `score_clip` trong benchmark/test), mô hình chỉ tải ở lần gọi
    /// đầu để kết nối không dùng classifier không phải trả ~70 ms + vài MB.
    pub fn score_clip(&mut self, audio: &[f32]) -> Option<(String, f32)> {
        if audio.is_empty() {
            return None;
        }

        if self.trained_detector.is_none() && !self.detector_load_attempted {
            // Chỉ thử MỘT lần. Thiếu file thì mọi probe sau đó sẽ lặp lại đúng
            // một lần mở file hỏng và một dòng log — mỗi câu nói một lần.
            self.detector_load_attempted = true;
            self.trained_detector = Self::load_trained_detector_for_probe(self.model_threshold);
        }
        let detector = self.trained_detector.as_mut()?;

        // Đệm silence đầu clip nếu audio ngắn hơn 2,5s (40.000 mẫu @ 16kHz).
        // openWakeWord yêu cầu tối thiểu 16 embeddings (196 mel frames = 31.360 mẫu = 1,96s).
        // Nếu audio ngắn hơn mức này mà không đệm, `predict_raw` trả về empty HashMap,
        // khiến `score_clip` trả về `None` (gây ngộ nhận log "không nạp được").
        // Dùng `Cow` để đảm bảo zero-allocation / zero-reallocation khi audio >= 40.000 mẫu.
        let audio_eval: Cow<[f32]> = if audio.len() < WAKE_PAD_TARGET_SAMPLES {
            let missing = WAKE_PAD_TARGET_SAMPLES - audio.len();
            let mut padded = vec![0.0f32; WAKE_PAD_TARGET_SAMPLES];
            padded[missing..].copy_from_slice(audio);
            Cow::Owned(padded)
        } else {
            Cow::Borrowed(audio)
        };

        match detector.predict_raw(&audio_eval) {
            // Trả điểm CAO NHẤT bất kể ngưỡng; nơi gọi tự so với
            // `model_threshold()`. Lọc ngay tại đây thì một lần trượt sát
            // (0,64 so với ngưỡng 0,68) và một lần trượt xa (0,02) đều ra
            // `None` y hệt nhau — mà đó lại đúng là con số cần để biết nên
            // chỉnh ngưỡng hay phải đổi cách khác.
            Ok(scores) => scores.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)),
            Err(e) => {
                tracing::error!("Wake probe classifier failed: {}", e);
                None
            }
        }
    }

    /// Kiểm tra classifier mô hình có đang không khả dụng (chưa nạp, nạp lỗi hoặc bị tắt) hay không.
    /// Trả về `true` nếu `trained_detector` là `None`.
    pub fn detector_is_none(&self) -> bool {
        self.trained_detector.is_none()
    }

    /// Kiểm tra classifier mô hình đã được nạp thành công hay chưa.
    /// Trả về `true` nếu `trained_detector` là `Some(...)`.
    pub fn detector_is_some(&self) -> bool {
        self.trained_detector.is_some()
    }

    pub fn mode(&self) -> WakeMode {
        self.mode
    }

    /// Whether this mode confirms wakes via the end-of-utterance transcript
    /// (tier 2). True for AsrPrefix and Hybrid — the caller should run STT on
    /// a while-asleep utterance and pass the text to `try_wake`.
    pub fn uses_stt_confirm(&self) -> bool {
        matches!(self.mode, WakeMode::AsrPrefix | WakeMode::Hybrid)
    }

    /// Whether this mode runs the streaming classifier (tier 1). True for
    /// TrainedModel and Hybrid.
    pub fn uses_model(&self) -> bool {
        matches!(self.mode, WakeMode::TrainedModel | WakeMode::Hybrid)
    }

    pub fn enabled(&self) -> bool {
        self.mode != WakeMode::Off
    }

    /// With the gate disabled this is always true.
    pub fn is_awake(&self) -> bool {
        match self.mode {
            WakeMode::Off => true,
            WakeMode::AsrPrefix | WakeMode::TrainedModel | WakeMode::Hybrid => {
                self.awake_until.is_some_and(|t| Instant::now() < t)
            }
        }
    }

    /// Extend the awake window (call on any user/assistant interaction).
    pub fn note_activity(&mut self) {
        if self.enabled() {
            self.awake_until = Some(Instant::now() + self.window);
        }
    }

    pub fn sleep(&mut self) {
        self.awake_until = None;
    }

    /// Check a transcript for a wake phrase within its opening words. On a
    /// match the gate opens and `true` is returned (the caller should forward
    /// the same utterance onward).
    pub fn try_wake(&mut self, transcript: &str) -> bool {
        let hit = self.matches_phrase(transcript);
        if hit {
            self.note_activity();
        }
        hit
    }

    /// So cụm từ thuần tuý — không mở gate, không phụ thuộc `mode`.
    ///
    /// Tách khỏi [`Self::try_wake`] cho đường `OP_WAKE_PROBE`: widget trình duyệt
    /// tự giữ trạng thái thức/ngủ của nó, chỉ hỏi core đúng một câu "câu này có
    /// bắt đầu bằng cụm đánh thức không?". Nếu dùng `try_wake` ở đó thì một lần widget
    /// đánh thức sẽ mở luôn gate phía server 45 giây — biến mọi tiếng nói kế tiếp
    /// trong phòng thành lượt hội thoại thật, đúng cái lỗi đang đi sửa.
    ///
    /// Mode `Off` vẫn so được: `phrases` luôn được nạp trong `from_env`, không
    /// phụ thuộc mode.
    pub fn matches_phrase(&self, transcript: &str) -> bool {
        let normalized = normalize_for_match(transcript);
        let words: Vec<&str> = normalized.split_whitespace().take(8).collect();
        if words.is_empty() {
            return false;
        }

        let matches_at = |start: usize| -> bool {
            let slice = &words[start..];
            self.phrases.iter().any(|phrase| {
                !phrase.is_empty()
                    && slice.len() >= phrase.len()
                    && slice
                        .iter()
                        .zip(phrase.iter())
                        .all(|(word, target)| *word == target.as_str())
            })
        };

        if matches_at(0) {
            return true;
        }
        // Khi câu mở đầu bằng từ đệm "hey", vẫn kiểm tiếp tại vị trí 1 để cụm đơn
        // như "lyra" khớp "Hey Lyra", nhưng giữ tuyệt đối ranh giới từ ("Hey lý ra"
        // có 2 từ ["ly", "ra"] nên không khớp cụm 1 từ ["lyra"]).
        if words.first() == Some(&"hey") && words.len() > 1 {
            return matches_at(1);
        }
        false
    }
}

/// Tách danh sách CSV cụm đánh thức thành dãy từ đã chuẩn hoá (giữ ranh giới từ).
fn parse_wake_phrases(csv: &str) -> Vec<Vec<String>> {
    csv.split(',')
        .map(|p| {
            normalize_for_match(p)
                .split_whitespace()
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .filter(|tokens| !tokens.is_empty())
        .collect()
}

/// Lowercase, fold Vietnamese diacritics to ASCII, drop everything but
/// letters/digits/spaces, collapse whitespace while preserving word boundaries
/// (e.g. "Lý ra hôm qua" -> "ly ra hom qua").
pub fn normalize_for_match(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        for lc in c.to_lowercase() {
            let folded = fold_vietnamese_char(lc);
            match folded {
                'a'..='z' | '0'..='9' => out.push(folded),
                _ if folded.is_alphanumeric() => out.push(folded),
                _ => out.push(' '),
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn fold_vietnamese_char(c: char) -> char {
    const TABLES: [(&str, char); 7] = [
        ("àáảãạăằắẳẵặâầấẩẫậ", 'a'),
        ("èéẻẽẹêềếểễệ", 'e'),
        ("ìíỉĩị", 'i'),
        ("òóỏõọôồốổỗộơờớởỡợ", 'o'),
        ("ùúủũụưừứửữự", 'u'),
        ("ỳýỷỹỵ", 'y'),
        ("đ", 'd'),
    ];
    for (set, base) in TABLES {
        if set.contains(c) {
            return base;
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::fs;

    fn gate(phrases: &str) -> WakeGate {
        WakeGate {
            mode: WakeMode::AsrPrefix,
            phrases: parse_wake_phrases(phrases),
            window: Duration::from_secs(45),
            awake_until: None,
            trained_detector: None,
            model_threshold: 0.68,
            detector_load_attempted: false,
        }
    }

    #[test]
    fn wakes_on_variants() {
        let mut g = gate("liva,hey liva");
        assert!(g.try_wake("Liva ơi, nhắn tin cho Nam"));
        assert!(g.is_awake());

        let mut g = gate("li va");
        assert!(g.try_wake("Lì Va bật nhạc lên"));
        let mut g = gate("liva");
        assert!(g.try_wake("hey liva what's the weather"));
    }

    #[test]
    fn ignores_unrelated_speech() {
        let mut g = gate("liva");
        assert!(!g.try_wake("cái va li của tôi đâu rồi"));
        assert!(!g.try_wake("đi ăn cơm không"));
        assert!(!g.is_awake());
    }

    #[test]
    fn window_expires() {
        let mut g = gate("liva");
        g.window = Duration::from_millis(1);
        assert!(g.try_wake("liva này"));
        std::thread::sleep(Duration::from_millis(5));
        assert!(!g.is_awake());
    }

    #[test]
    fn off_mode_is_always_awake() {
        let g = WakeGate {
            mode: WakeMode::Off,
            phrases: vec![],
            window: Duration::from_secs(45),
            awake_until: None,
            trained_detector: None,
            model_threshold: 0.68,
            detector_load_attempted: false,
        };
        assert!(g.is_awake());
        assert!(!g.enabled());
    }

    fn gate_mode(mode: WakeMode) -> WakeGate {
        WakeGate {
            mode,
            phrases: parse_wake_phrases("liva,li vao"),
            window: Duration::from_secs(45),
            awake_until: None,
            trained_detector: None,
            model_threshold: 0.68,
            detector_load_attempted: false,
        }
    }

    #[test]
    fn hybrid_uses_both_tiers() {
        let g = gate_mode(WakeMode::Hybrid);
        assert!(g.uses_model(), "hybrid must run the classifier (tier 1)");
        assert!(g.uses_stt_confirm(), "hybrid must run STT confirm (tier 2)");
        assert!(g.enabled());
    }

    #[test]
    fn tier_selection_per_mode() {
        // asr_prefix: STT only
        let a = gate_mode(WakeMode::AsrPrefix);
        assert!(a.uses_stt_confirm() && !a.uses_model());
        // trained_model: classifier only
        let t = gate_mode(WakeMode::TrainedModel);
        assert!(t.uses_model() && !t.uses_stt_confirm());
    }

    /// `matches_phrase` là đường của `OP_WAKE_PROBE`: trả lời đúng/sai mà TUYỆT
    /// ĐỐI không mở gate. Nếu nó mở, mỗi lần widget đánh thức sẽ kéo theo cửa sổ
    /// awake 45 s phía server và mọi câu nói sau đó vào thẳng LLM.
    #[test]
    fn matches_phrase_khong_mo_gate() {
        let g = gate("liva,hey liva");
        assert!(g.matches_phrase("Hey Liva bật nhạc lên"));
        assert!(!g.matches_phrase("cái va li của tôi đâu rồi"));
        assert!(!g.is_awake(), "so cum tu KHONG duoc mo gate");
    }

    /// Widget probe phải chạy được cả khi gate server tắt (mặc định) — phrases
    /// nạp trong `from_env` không phụ thuộc mode.
    #[test]
    fn matches_phrase_van_chay_khi_mode_off() {
        let g = WakeGate {
            mode: WakeMode::Off,
            phrases: parse_wake_phrases("liva"),
            window: Duration::from_secs(45),
            awake_until: None,
            trained_detector: None,
            model_threshold: 0.68,
            detector_load_attempted: false,
        };
        assert!(g.matches_phrase("liva oi"));
        assert!(!g.matches_phrase("di an com khong"));
    }

    #[test]
    fn hybrid_tier2_catches_vietnamese_mishearing() {
        // Tier-1 classifier missed (no detector here); tier-2 STT transcript
        // "li vào" matches when explicitly configured as a two-word phrase.
        let mut g = gate_mode(WakeMode::Hybrid);
        assert!(g.try_wake("li vào hôm nay thời tiết thế nào"));
        assert!(g.is_awake());
    }

    #[test]
    fn preserves_word_boundaries_for_vietnamese_homophones() {
        // C16: "Lý ra" (["ly", "ra"]) và "Lại ra" (["lai", "ra"]) gồm hai từ riêng,
        // tuyệt đối không được khớp các cụm một từ "lyra" hay "laira".
        let g = gate("lyra,laira");
        assert!(!g.matches_phrase("Lý ra hôm qua anh phải gửi bản thiết kế"));
        assert!(!g.matches_phrase("Lại ra ngoài mua cà phê nữa à?"));
        assert!(!g.matches_phrase("ly ra"));
        assert!(!g.matches_phrase("lai ra"));
        assert!(!g.matches_phrase("Hey lý ra hôm qua anh phải gửi"));
        assert!(!g.matches_phrase("Hey lại ra ngoài mua cà phê"));

        // Chỉ khớp "ly ra" khi chính cụm hai từ "ly ra" nằm trong danh sách.
        let g_explicit = gate("ly ra");
        assert!(g_explicit.matches_phrase("Lý ra hôm qua anh phải gửi bản thiết kế"));
        assert!(g_explicit.matches_phrase("ly ra"));
        assert!(!g_explicit.matches_phrase("Lyra"));
    }

    #[test]
    fn default_wake_phrases_cover_c12_variants_with_zero_vi_false_positives() {
        let g = gate(DEFAULT_WAKE_PHRASES);

        // Các trường hợp phải khớp (Lyra + biến thể Parakeet đo được ở C12 + cụm Việt 2 từ + tương thích Hey Liva)
        for pos in [
            "Hey Lyra",
            "Hey Lyra, what time is it",
            "Lyra",
            "Lyra helped me summarize this",
            "Lyra ơi, mấy giờ rồi",
            "Chào Lyra, mở nhạc giúp tôi",
            "Hey Lira, take a quick note",
            "Hai Lyra check the weather",
            "Hey Laira, are you listening",
            "Laira said a timer",
            "Lire check the weather today",
            "Hey Liva",
            "Hey Liva bật nhạc",
        ] {
            assert!(g.matches_phrase(pos), "phải khớp cụm mặc định: {pos:?}");
        }

        // Các trường hợp tuyệt đối không được khớp (gồm 20 câu âm tính C12 + từ gần âm)
        for neg in [
            "Lý ra hôm qua anh phải gửi bản thiết thế",
            "Lại ra ngoài mua cà phê nữ ạ",
            "ly ra",
            "lai ra",
            "Cho tôi một ly trà sữa ít đường",
            "Cây này mới lá ra non rất xanh",
            "Laura went to the library this morning",
            "The Italian Liro was replaced by the Euro",
            "Haura, can you review this document",
            "Hey La check the server logs please",
            "Hey, Lì Va bật nhạc",
            "Liva ơi bật nhạc",
            "Này Liva bật nhạc",
            "Tôi nghĩ Hey Lyra đang bị gọi nhầm",
            "Tôi nghĩ Hey Liva đang bị gọi nhầm",
            "Hey livable systems",
            "Liva",
        ] {
            assert!(
                !g.matches_phrase(neg),
                "không được đánh thức nhầm cho: {neg:?}"
            );
        }
    }

    #[test]
    fn default_classifier_stays_v3_and_lyra_medium_is_opt_in_pinned() {
        assert_eq!(DEFAULT_PROBE_MODEL, "wake_liva_en_v3.onnx");
        assert!((DEFAULT_WAKE_THRESHOLD - 0.58).abs() < f32::EPSILON);
        assert_eq!(OPT_IN_LYRA_MEDIUM_MODEL, "wake_lyra_best_medium.onnx");
        assert!((OPT_IN_LYRA_MEDIUM_THRESHOLD - 0.85).abs() < f32::EPSILON);
        assert_eq!(
            crate::artifact_trust::embedded_file_hash("models/wake_lyra_best_medium.onnx")
                .expect("manifest must pin opt-in wake_lyra_best_medium.onnx sha256"),
            "c0c702cdd057d29db934a81c6778961c311d690e0c494aa7772b9c322cb38f9b"
        );
    }

    #[test]
    fn load_error_logs_error_and_downgrades_to_asr_prefix() {
        use std::sync::{Arc, Mutex};
        use tracing_subscriber::fmt::MakeWriter;

        #[derive(Clone, Default)]
        struct BufWriter(Arc<Mutex<Vec<u8>>>);
        struct BufGuard(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for BufGuard {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        impl<'a> MakeWriter<'a> for BufWriter {
            type Writer = BufGuard;
            fn make_writer(&'a self) -> Self::Writer {
                BufGuard(Arc::clone(&self.0))
            }
        }

        let dir = std::env::temp_dir().join(format!(
            "liva_wake_hash_err_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let tampered_default = dir.join(DEFAULT_PROBE_MODEL);
        std::fs::write(&tampered_default, b"tampered-not-valid-v3-model")
            .expect("write tampered model");

        let buf = BufWriter::default();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::WARN)
            .with_ansi(false)
            .with_writer(buf.clone())
            .finish();

        tracing::subscriber::with_default(subscriber, || {
            let g = WakeGate::from_config(
                WakeMode::TrainedModel,
                DEFAULT_WAKE_PHRASES,
                45,
                "",
                DEFAULT_WAKE_THRESHOLD,
                &tampered_default,
            );
            assert_eq!(g.mode(), WakeMode::AsrPrefix);
            assert!(g.detector_is_none());
        });

        let _ = std::fs::remove_dir_all(&dir);
        let logs = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
        assert!(
            logs.contains("ERROR") && logs.contains(DEFAULT_PROBE_MODEL),
            "hash mismatch / ORT load failure must log ERROR naming the classifier; got:\n{logs}"
        );
    }

    #[test]
    fn missing_model_downgrades_trained_and_hybrid_to_asr_prefix_with_warn() {
        use std::sync::{Arc, Mutex};
        use tracing_subscriber::fmt::MakeWriter;

        #[derive(Clone, Default)]
        struct BufWriter(Arc<Mutex<Vec<u8>>>);
        struct BufGuard(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for BufGuard {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        impl<'a> MakeWriter<'a> for BufWriter {
            type Writer = BufGuard;
            fn make_writer(&'a self) -> Self::Writer {
                BufGuard(Arc::clone(&self.0))
            }
        }

        let buf = BufWriter::default();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::WARN)
            .with_ansi(false)
            .with_writer(buf.clone())
            .finish();

        let missing_default = PathBuf::from("__nonexistent_dir_c28b__/wake_liva_en_v3.onnx");
        let missing_custom = "__nonexistent_dir_c28b__/wake_lyra_best_medium.onnx";

        tracing::subscriber::with_default(subscriber, || {
            // 1. trained_model with missing default model -> downgrades to AsrPrefix
            let mut g_trained = WakeGate::from_config(
                WakeMode::TrainedModel,
                DEFAULT_WAKE_PHRASES,
                45,
                "",
                DEFAULT_WAKE_THRESHOLD,
                &missing_default,
            );
            assert_eq!(g_trained.mode(), WakeMode::AsrPrefix);
            assert!(g_trained.uses_stt_confirm());
            assert!(!g_trained.uses_model());
            assert!(g_trained.detector_is_none());
            assert!(g_trained.try_wake("Hey Lyra, check status"));

            // 2. hybrid with missing explicit LIVA_WAKE_MODEL_PATHS -> downgrades to AsrPrefix
            let mut g_hybrid = WakeGate::from_config(
                WakeMode::Hybrid,
                DEFAULT_WAKE_PHRASES,
                45,
                missing_custom,
                DEFAULT_WAKE_THRESHOLD,
                &missing_default,
            );
            assert_eq!(g_hybrid.mode(), WakeMode::AsrPrefix);
            assert!(g_hybrid.uses_stt_confirm());
            assert!(!g_hybrid.uses_model());
            assert!(g_hybrid.detector_is_none());
            assert!(g_hybrid.try_wake("Lyra ơi, mấy giờ rồi"));
        });

        let logs = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
        assert!(
            logs.contains("WARN") && logs.contains("models/wake_liva_en_v3.onnx"),
            "missing default model must log WARN naming models/wake_liva_en_v3.onnx; got:\n{logs}"
        );
        assert!(
            logs.contains("WARN") && logs.contains(missing_custom),
            "missing explicit model must log WARN naming missing file; got:\n{logs}"
        );
        assert!(
            !logs.contains("ERROR"),
            "missing non-distributed local model must downgrade via WARN, not ERROR; got:\n{logs}"
        );
    }

    #[test]
    fn detector_status_methods_reflect_presence() {
        let g = gate("liva");
        assert!(g.detector_is_none());
        assert!(!g.detector_is_some());
    }

    fn test_trained_detector() -> Option<TrainedWakeDetector> {
        for candidate_dir in [
            "models",
            "../models",
            "models/wake_fixtures",
            "../models/wake_fixtures",
        ] {
            let p = PathBuf::from(candidate_dir);
            for model_name in [
                "wake_liva_en_v3.onnx",
                "hey_livekit.onnx",
                "wake_liva_en_v2.onnx",
            ] {
                let model_path = p.join(model_name);
                if !model_path.exists() {
                    continue;
                }
                if let Ok(detector) = TrainedWakeDetector::new(&[&model_path], 0.5) {
                    return Some(detector);
                }
            }
        }
        None
    }

    #[test]
    fn score_clip_pads_short_audio_clips() {
        let Some(detector) = test_trained_detector() else {
            eprintln!("skip: wake models/fixtures not present");
            return;
        };

        let mut gate = WakeGate {
            mode: WakeMode::TrainedModel,
            phrases: parse_wake_phrases("hey liva"),
            window: Duration::from_secs(45),
            awake_until: None,
            trained_detector: Some(detector),
            model_threshold: 0.58,
            detector_load_attempted: true,
        };

        // 1. Clip rỗng 0s (&[]) trả về None ngay mà không cần inference
        assert!(gate.score_clip(&[]).is_none());

        // 2. Clip ngắn 0.8s (12.800 mẫu @ 16kHz)
        // Nếu không đệm, clip chỉ sinh ~80 mel frames (1 embedding < 16), predict_raw trả về empty.
        // Sau khi đệm lên 40.000 mẫu, sinh đủ 22 embeddings và trả về Some((name, score)).
        let clip_0_8s = vec![0.005f32; 12_800];
        let res_0_8s = gate.score_clip(&clip_0_8s);
        assert!(
            res_0_8s.is_some(),
            "0.8s clip (12,800 samples) phải được đệm và trả về Some score, thực tế ra None"
        );
        let (name_0_8s, score_0_8s) = res_0_8s.unwrap();
        assert!(!name_0_8s.is_empty());
        assert!((0.0..=1.0).contains(&score_0_8s));

        // 3. Clip ngắn 1.2s (19.200 mẫu @ 16kHz)
        // Nếu không đệm, clip chỉ sinh ~120 mel frames (6 embeddings < 16), predict_raw trả về empty.
        let clip_1_2s = vec![0.005f32; 19_200];
        let res_1_2s = gate.score_clip(&clip_1_2s);
        assert!(
            res_1_2s.is_some(),
            "1.2s clip (19,200 samples) phải được đệm và trả về Some score, thực tế ra None"
        );
        let (name_1_2s, score_1_2s) = res_1_2s.unwrap();
        assert!(!name_1_2s.is_empty());
        assert!((0.0..=1.0).contains(&score_1_2s));

        // 4. Clip đủ chuẩn 2.5s (40.000 mẫu) đánh giá trực tiếp
        let clip_2_5s = vec![0.005f32; 40_000];
        let res_2_5s = gate.score_clip(&clip_2_5s);
        assert!(
            res_2_5s.is_some(),
            "Clip 40.000 mẫu (2.5s) phải đánh giá thành công"
        );

        // 5. Clip dài 3.0s (48.000 mẫu) mượn slice trực tiếp (zero-reallocation)
        let clip_3_0s = vec![0.005f32; 48_000];
        let res_3_0s = gate.score_clip(&clip_3_0s);
        assert!(
            res_3_0s.is_some(),
            "Clip 48.000 mẫu (3.0s) phải đánh giá thành công"
        );
    }

    #[test]
    fn default_probe_accepts_resolver_path_after_scoping_to_parent() {
        let root = std::env::temp_dir().join(format!(
            "liva_wake_resolver_path_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(root.join("nested")).unwrap();
        let model = root.join(DEFAULT_PROBE_MODEL);
        fs::write(&model, b"trusted-wake-model").unwrap();
        let resolver_style = root.join("nested").join("..").join(DEFAULT_PROBE_MODEL);
        let expected_hash = Sha256::digest(b"trusted-wake-model")
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();

        let verified = verify_default_probe_candidate(&resolver_style, &expected_hash).unwrap();

        assert_eq!(verified, model.canonicalize().unwrap());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn k88_wake_threshold_validate_uu_tien_va_set_model_threshold() {
        assert!(validate_wake_threshold(0.30).is_ok());
        assert!(validate_wake_threshold(0.58).is_ok());
        assert!(validate_wake_threshold(0.95).is_ok());
        for bad in [0.0, 0.29, 0.96, -0.5, f32::NAN, f32::INFINITY] {
            assert!(
                validate_wake_threshold(bad).is_err(),
                "threshold={bad} phải bị từ chối"
            );
        }

        // Thứ tự ưu tiên: env > config > mặc định 0.58
        assert_eq!(
            resolve_wake_threshold_from(Some("0.85"), Some(0.42)),
            (0.85, true)
        );
        assert_eq!(resolve_wake_threshold_from(None, Some(0.42)), (0.42, false));
        assert_eq!(
            resolve_wake_threshold_from(None, None),
            (DEFAULT_WAKE_THRESHOLD, false)
        );

        // Đọc config từ đĩa
        let dir = tempfile::tempdir().expect("tempdir");
        let cfg = dir.path().join("liva-config.json");
        fs::write(&cfg, r#"{"voice":{"wakeModelThreshold":0.74}}"#).unwrap();
        assert_eq!(wake_threshold_from_config_at(&cfg), Some(0.74));

        // Cập nhật nóng trên WakeGate
        let mut gate = WakeGate::for_mode_for_test(WakeMode::Hybrid, 0.58);
        assert_eq!(gate.mode_str(), "hybrid");
        assert_eq!(gate.set_model_threshold(0.80).unwrap(), 0.80);
        assert!((gate.model_threshold() - 0.80).abs() < 1e-6);
        assert!(gate.set_model_threshold(0.10).is_err());
        assert!((gate.model_threshold() - 0.80).abs() < 1e-6);
    }
}
