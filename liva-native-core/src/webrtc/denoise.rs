//! Streaming speech-enhancement pre-stage using GTCRN (ICASSP 2024), an
//! ultra-lightweight (23.7K params / 33 MMACs) causal denoiser distributed
//! as an ONNX graph by the sherpa-onnx project (MIT/Apache upstream).
//!
//! Model: `models/gtcrn_simple.onnx` — STFT-domain, single-frame streaming
//! contract verified empirically via `onnx_probe` against the upstream
//! export script (github.com/Xiaobin-Rong/gtcrn, `stream/gtcrn_stream.py`):
//! n_fft=512, hop=256, sqrt-Hann analysis+synthesis window, mono 16kHz.
//! Recurrent state (`conv_cache`/`tra_cache`/`inter_cache`) threads across
//! hops exactly like `VadEngine`'s `state`/`stateN`.
use ort::{session::Session, value::TensorRef};
use rustfft::{Fft, FftPlanner, num_complex::Complex};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const WIN: usize = 512;
const HOP: usize = 256;
const FREQ_BINS: usize = WIN / 2 + 1; // 257
const MAX_INPUT_AMP: f32 = 1.0;

// Các thừa số viết đầy đủ theo ĐÚNG shape tensor cache của GTCRN để đối chiếu
// với model — các số `1` là chiều thật (batch/nhóm), không phải phép nhân thừa.
// Vì vậy tắt `identity_op` ở đây: xoá số `1` cho "gọn" là làm mất tài liệu shape.
#[allow(clippy::identity_op)]
const CONV_CACHE_LEN: usize = 2 * 1 * 16 * 16 * 33; // [2,1,16,16,33]
#[allow(clippy::identity_op)]
const TRA_CACHE_LEN: usize = 2 * 3 * 1 * 1 * 16; // [2,3,1,1,16]
#[allow(clippy::identity_op)]
const INTER_CACHE_LEN: usize = 2 * 1 * 33 * 16; // [2,1,33,16]

/// Resolve the GTCRN model path from an optional environment override,
/// falling back to `models/gtcrn_simple.onnx` via `crate::resolve_resource_path`.
fn resolve_model_path_with(env_override: Option<&str>) -> PathBuf {
    if let Some(p) = env_override
        && !p.trim().is_empty()
    {
        return PathBuf::from(p);
    }
    crate::resolve_resource_path("models/gtcrn_simple.onnx")
}

/// Resolve the GTCRN model path: env override, else `models/gtcrn_simple.onnx`
/// resolved via `crate::resolve_resource_path` across repo, user data dir, and exe resources.
pub fn resolve_model_path() -> PathBuf {
    let env_val = std::env::var("LIVA_DENOISE_MODEL_PATH").ok();
    resolve_model_path_with(env_val.as_deref())
}

/// Build the sqrt-Hann window of length [`WIN`].
///
/// Satisfies COLA at 50% overlap (`hop = WIN / 2`) when applied on both
/// analysis and synthesis sides, matching `hann_window(512).pow(0.5)`.
fn build_sqrt_hann_window() -> Arc<[f32]> {
    (0..WIN)
        .map(|i| {
            let hann = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / WIN as f32).cos();
            hann.sqrt()
        })
        .collect::<Vec<_>>()
        .into()
}

/// Sanitize one raw input PCM sample before STFT analysis:
/// - non-finite (`NaN`, `±Inf`) → `0.0` so one bad frame cannot poison FFT/OLA/caches;
/// - out-of-range amplitudes (`|s| > 1.0`) → clamped to `[-1.0, 1.0]`;
/// - finite in-range samples in `[-1.0, 1.0]` are returned bit-for-bit unchanged.
#[inline]
fn sanitize_sample(sample: f32) -> f32 {
    if !sample.is_finite() {
        0.0
    } else {
        sample.clamp(-MAX_INPUT_AMP, MAX_INPUT_AMP)
    }
}

/// Validate a model file path before passing it to ONNX Runtime so missing,
/// directory, or zero-byte files fail fast with deterministic diagnostics.
fn validate_model_file(path: &Path) -> Result<(), String> {
    let meta = std::fs::metadata(path).map_err(|e| {
        format!(
            "Failed to load GTCRN ONNX model '{}': {}",
            path.display(),
            e
        )
    })?;
    if !meta.is_file() {
        return Err(format!(
            "Failed to load GTCRN ONNX model '{}': path is not a regular file",
            path.display()
        ));
    }
    if meta.len() == 0 {
        return Err(format!(
            "Failed to load GTCRN ONNX model '{}': model file is empty",
            path.display()
        ));
    }
    Ok(())
}

/// Model-free streaming STFT/ISTFT, overlap-add, and recurrent cache buffers.
///
/// Embedded by value in [`GtcrnDenoiser`] so zero-copy buffer layout and
/// pointer stability are preserved while allowing deterministic unit tests
/// without an ONNX weight file.
struct DenoiseDspState {
    fft: Arc<dyn Fft<f32>>,
    ifft: Arc<dyn Fft<f32>>,
    window: Arc<[f32]>, // sqrt-Hann, len WIN

    analysis_hist: Vec<f32>, // last WIN raw input samples (shifts by HOP)
    ola_buf: Vec<f32>,       // overlap-add synthesis accumulator, len WIN
    pending_in: Vec<f32>,    // sanitized samples not yet consumed into a hop
    primed: bool,            // whether analysis_hist has seen real audio

    conv_cache: Vec<f32>,
    tra_cache: Vec<f32>,
    inter_cache: Vec<f32>,
    mix_buf: Vec<f32>,
}

impl DenoiseDspState {
    fn new() -> Self {
        let mut planner = FftPlanner::new();
        let fft = planner.plan_fft_forward(WIN);
        let ifft = planner.plan_fft_inverse(WIN);
        let window = build_sqrt_hann_window();

        Self {
            fft,
            ifft,
            window,
            analysis_hist: vec![0.0; WIN],
            ola_buf: vec![0.0; WIN],
            pending_in: Vec::with_capacity(HOP * 2),
            primed: false,
            conv_cache: vec![0.0; CONV_CACHE_LEN],
            tra_cache: vec![0.0; TRA_CACHE_LEN],
            inter_cache: vec![0.0; INTER_CACHE_LEN],
            mix_buf: vec![0.0; FREQ_BINS * 2],
        }
    }

    /// Create fresh streaming buffers while sharing immutable FFT plans and window.
    fn fork_session(&self) -> Self {
        Self {
            fft: Arc::clone(&self.fft),
            ifft: Arc::clone(&self.ifft),
            window: Arc::clone(&self.window),
            analysis_hist: vec![0.0; WIN],
            ola_buf: vec![0.0; WIN],
            pending_in: Vec::with_capacity(HOP * 2),
            primed: false,
            conv_cache: vec![0.0; CONV_CACHE_LEN],
            tra_cache: vec![0.0; TRA_CACHE_LEN],
            inter_cache: vec![0.0; INTER_CACHE_LEN],
            mix_buf: vec![0.0; FREQ_BINS * 2],
        }
    }

    /// Reset all recurrent/streaming state (call on session/utterance boundaries).
    fn reset(&mut self) {
        self.analysis_hist.fill(0.0);
        self.ola_buf.fill(0.0);
        self.pending_in.clear();
        self.primed = false;
        self.conv_cache.fill(0.0);
        self.tra_cache.fill(0.0);
        self.inter_cache.fill(0.0);
    }

    /// Slide the analysis window by one `HOP`, compute forward STFT, pack
    /// `[freq][re, im]` into `self.mix_buf`, and verify cache lengths.
    fn analyze_hop(&mut self) -> Result<(), String> {
        self.primed = true;

        // Slide the analysis window: drop oldest HOP, append newest HOP.
        self.analysis_hist.copy_within(HOP..WIN, 0);
        self.analysis_hist[WIN - HOP..].copy_from_slice(&self.pending_in[..HOP]);
        self.pending_in.drain(..HOP);

        // Forward STFT of the current WIN-sample analysis window.
        let mut buf: Vec<Complex<f32>> = self
            .analysis_hist
            .iter()
            .zip(self.window.iter())
            .map(|(&s, &w)| Complex::new(s * w, 0.0))
            .collect();
        self.fft.process(&mut buf);

        if buf.len() < FREQ_BINS {
            return Err(format!(
                "GTCRN STFT buffer underflow: expected at least {} bins, got {}",
                FREQ_BINS,
                buf.len()
            ));
        }
        if self.mix_buf.len() < FREQ_BINS * 2 {
            return Err(format!(
                "GTCRN mix_buf underflow: expected at least {} floats, got {}",
                FREQ_BINS * 2,
                self.mix_buf.len()
            ));
        }

        // Arrange as ONNX tensor layout (1, 257, 1, 2): [freq][re, im].
        // Reuses pre-allocated mix_buf to prevent real-time heap allocation.
        for (k, c) in buf[..FREQ_BINS].iter().enumerate() {
            self.mix_buf[k * 2] = c.re;
            self.mix_buf[k * 2 + 1] = c.im;
        }

        self.validate_caches()
    }

    fn validate_caches(&self) -> Result<(), String> {
        if self.conv_cache.len() != CONV_CACHE_LEN {
            return Err(format!(
                "GTCRN conv_cache length invalid: expected {}, got {}",
                CONV_CACHE_LEN,
                self.conv_cache.len()
            ));
        }
        if self.tra_cache.len() != TRA_CACHE_LEN {
            return Err(format!(
                "GTCRN tra_cache length invalid: expected {}, got {}",
                TRA_CACHE_LEN,
                self.tra_cache.len()
            ));
        }
        if self.inter_cache.len() != INTER_CACHE_LEN {
            return Err(format!(
                "GTCRN inter_cache length invalid: expected {}, got {}",
                INTER_CACHE_LEN,
                self.inter_cache.len()
            ));
        }
        Ok(())
    }

    /// Validate ONNX output slices, copy recurrent caches in-place (zero reallocation),
    /// and unpack complex enhanced frequency bins.
    fn apply_onnx_outputs(
        &mut self,
        enh_data: &[f32],
        conv_out: &[f32],
        tra_out: &[f32],
        inter_out: &[f32],
    ) -> Result<Vec<Complex<f32>>, String> {
        if conv_out.len() != self.conv_cache.len() {
            return Err(format!(
                "GTCRN conv_cache_out slice length mismatch: expected {}, got {}",
                self.conv_cache.len(),
                conv_out.len()
            ));
        }
        if tra_out.len() != self.tra_cache.len() {
            return Err(format!(
                "GTCRN tra_cache_out slice length mismatch: expected {}, got {}",
                self.tra_cache.len(),
                tra_out.len()
            ));
        }
        if inter_out.len() != self.inter_cache.len() {
            return Err(format!(
                "GTCRN inter_cache_out slice length mismatch: expected {}, got {}",
                self.inter_cache.len(),
                inter_out.len()
            ));
        }
        if enh_data.len() < FREQ_BINS * 2 {
            return Err(format!(
                "GTCRN enh output slice length insufficient: expected at least {}, got {}",
                FREQ_BINS * 2,
                enh_data.len()
            ));
        }

        self.conv_cache.copy_from_slice(conv_out);
        self.tra_cache.copy_from_slice(tra_out);
        self.inter_cache.copy_from_slice(inter_out);

        let mut enh_bins = Vec::with_capacity(FREQ_BINS);
        for k in 0..FREQ_BINS {
            enh_bins.push(Complex::new(enh_data[k * 2], enh_data[k * 2 + 1]));
        }
        Ok(enh_bins)
    }

    /// ISTFT + sqrt-Hann synthesis window + overlap-add for one enhanced frame.
    fn synthesize_hop(
        &mut self,
        enh_bins: &[Complex<f32>],
        out: &mut Vec<f32>,
    ) -> Result<(), String> {
        if enh_bins.len() < FREQ_BINS {
            return Err(format!(
                "GTCRN run_frame returned insufficient frequency bins: expected at least {}, got {}",
                FREQ_BINS,
                enh_bins.len()
            ));
        }

        // ISTFT: rebuild the full conjugate-symmetric spectrum, inverse
        // FFT, re-window (sqrt-Hann synthesis side), overlap-add.
        let mut full = vec![Complex::new(0.0f32, 0.0f32); WIN];
        full[..FREQ_BINS].copy_from_slice(&enh_bins[..FREQ_BINS]);
        for k in 1..(WIN / 2) {
            full[WIN - k] = enh_bins[k].conj();
        }
        self.ifft.process(&mut full);
        let inv_scale = 1.0 / WIN as f32;

        for ((o, f), &w) in self.ola_buf.iter_mut().zip(&full).zip(self.window.iter()) {
            *o += f.re * inv_scale * w;
        }

        out.extend_from_slice(&self.ola_buf[0..HOP]);
        self.ola_buf.copy_within(HOP..WIN, 0);
        self.ola_buf[WIN - HOP..].fill(0.0);
        Ok(())
    }

    /// Stream samples through sanitize → STFT → `enhance_frame` → ISTFT/OLA.
    fn process_audio_with<F>(
        &mut self,
        samples: &[f32],
        mut enhance_frame: F,
    ) -> Result<Vec<f32>, String>
    where
        F: FnMut(&mut Self) -> Result<Vec<Complex<f32>>, String>,
    {
        self.pending_in
            .extend(samples.iter().copied().map(sanitize_sample));
        let mut out = Vec::new();

        while self.pending_in.len() >= HOP {
            self.analyze_hop()?;
            let enh_bins = enhance_frame(self)?;
            self.synthesize_hop(&enh_bins, &mut out)?;
        }

        Ok(out)
    }
}

pub struct GtcrnDenoiser {
    /// Shared model runner; recurrent/STFT buffers below belong to one audio
    /// stream. ONNX inference is serialized, matching the old global mutex.
    session: Arc<Mutex<Session>>,
    dsp: DenoiseDspState,
}

impl GtcrnDenoiser {
    pub fn new<P: AsRef<Path>>(model_path: P) -> Result<Self, String> {
        let path = model_path.as_ref();
        validate_model_file(path)?;

        let session = Session::builder()
            .map_err(|e| format!("Failed to create SessionBuilder: {}", e))?
            .with_intra_threads(1)
            .map_err(|e| format!("Failed to configure intra threads: {}", e))?
            .commit_from_file(path)
            .map_err(|e| format!("Failed to load GTCRN ONNX model: {}", e))?;

        Ok(Self {
            session: Arc::new(Mutex::new(session)),
            dsp: DenoiseDspState::new(),
        })
    }

    /// Create fresh streaming buffers while sharing the loaded model, FFT plans,
    /// and immutable window with another WebSocket session.
    pub fn fork_session(&self) -> Self {
        Self {
            session: Arc::clone(&self.session),
            dsp: self.dsp.fork_session(),
        }
    }

    /// Reset all recurrent/streaming state (call on session/utterance boundaries).
    pub fn reset(&mut self) {
        self.dsp.reset();
    }

    /// Push raw 16kHz mono PCM and get back the denoised samples produced so
    /// far (may be shorter than the input while the ~32ms analysis window
    /// primes, then tracks 1:1 in steady state).
    pub fn process_audio(&mut self, samples: &[f32]) -> Result<Vec<f32>, String> {
        let session = Arc::clone(&self.session);
        self.dsp
            .process_audio_with(samples, |dsp| run_onnx_frame(&session, dsp))
    }
}

fn run_onnx_frame(
    session_arc: &Arc<Mutex<Session>>,
    dsp: &mut DenoiseDspState,
) -> Result<Vec<Complex<f32>>, String> {
    // Borrow recurrent state and spectrum tensors directly via TensorRef views,
    // eliminating 67.5KB heap allocation churn (conv_cache.clone()) per hop.
    let mix_ref = TensorRef::from_array_view(([1usize, FREQ_BINS, 1, 2], dsp.mix_buf.as_slice()))
        .map_err(|e| e.to_string())?;
    let conv_ref = TensorRef::from_array_view(([2usize, 1, 16, 16, 33], dsp.conv_cache.as_slice()))
        .map_err(|e| e.to_string())?;
    let tra_ref = TensorRef::from_array_view(([2usize, 3, 1, 1, 16], dsp.tra_cache.as_slice()))
        .map_err(|e| e.to_string())?;
    let inter_ref = TensorRef::from_array_view(([2usize, 1, 33, 16], dsp.inter_cache.as_slice()))
        .map_err(|e| e.to_string())?;

    let inputs = ort::inputs![
        "mix" => mix_ref,
        "conv_cache" => conv_ref,
        "tra_cache" => tra_ref,
        "inter_cache" => inter_ref,
    ];

    let mut session = session_arc
        .lock()
        .map_err(|_| "GTCRN ONNX session mutex poisoned".to_string())?;
    let outputs = session
        .run(inputs)
        .map_err(|e| format!("GTCRN ONNX run failed: {}", e))?;

    let (_, enh_data) = outputs
        .get("enh")
        .ok_or_else(|| "Missing 'enh' output".to_string())?
        .try_extract_tensor::<f32>()
        .map_err(|e| format!("Failed to extract 'enh': {}", e))?;

    let (_, conv_out) = outputs
        .get("conv_cache_out")
        .ok_or_else(|| "Missing 'conv_cache_out' output".to_string())?
        .try_extract_tensor::<f32>()
        .map_err(|e| e.to_string())?;
    let (_, tra_out) = outputs
        .get("tra_cache_out")
        .ok_or_else(|| "Missing 'tra_cache_out' output".to_string())?
        .try_extract_tensor::<f32>()
        .map_err(|e| e.to_string())?;
    let (_, inter_out) = outputs
        .get("inter_cache_out")
        .ok_or_else(|| "Missing 'inter_cache_out' output".to_string())?
        .try_extract_tensor::<f32>()
        .map_err(|e| e.to_string())?;

    dsp.apply_onnx_outputs(enh_data, conv_out, tra_out, inter_out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model_path_for_test() -> Option<PathBuf> {
        let p = resolve_model_path();
        if p.exists() { Some(p) } else { None }
    }

    fn passthrough_bins(dsp: &mut DenoiseDspState) -> Result<Vec<Complex<f32>>, String> {
        let mut bins = Vec::with_capacity(FREQ_BINS);
        for k in 0..FREQ_BINS {
            bins.push(Complex::new(dsp.mix_buf[k * 2], dsp.mix_buf[k * 2 + 1]));
        }
        Ok(bins)
    }

    fn unique_temp_path(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "liva_k21_denoise_{}_{}.onnx",
            label,
            uuid::Uuid::new_v4()
        ))
    }

    // -------------------------------------------------------------------------
    // Pure model-free DSP, state, bounds, and load-error tests (always run in CI)
    // -------------------------------------------------------------------------

    #[test]
    fn resolve_model_path_with_handles_override_and_blank_fallback() {
        assert_eq!(
            resolve_model_path_with(Some("custom/path/gtcrn.onnx")),
            PathBuf::from("custom/path/gtcrn.onnx")
        );

        let fallback_none = resolve_model_path_with(None);
        let fallback_empty = resolve_model_path_with(Some(""));
        let fallback_ws = resolve_model_path_with(Some("   \t\n "));
        assert_eq!(fallback_none, fallback_empty);
        assert_eq!(fallback_none, fallback_ws);
        assert!(
            fallback_none.ends_with(Path::new("models").join("gtcrn_simple.onnx")),
            "unexpected fallback path: {}",
            fallback_none.display()
        );
    }

    #[test]
    fn sqrt_hann_window_satisfies_cola_at_half_overlap() {
        let w = build_sqrt_hann_window();
        assert_eq!(w.len(), WIN);
        assert!(w.iter().all(|v| v.is_finite() && *v >= 0.0));
        assert_eq!(w[0], 0.0);
        assert!((w[WIN / 2] - 1.0).abs() < 1e-6);

        for k in 1..(WIN / 2) {
            assert!(
                (w[k] - w[WIN - k]).abs() < 1e-6,
                "window symmetry violated at bin {k}"
            );
        }
        for i in 0..HOP {
            let cola = w[i] * w[i] + w[i + HOP] * w[i + HOP];
            assert!(
                (cola - 1.0).abs() < 1e-6,
                "COLA violated at offset {i}: got {cola}"
            );
        }
    }

    #[test]
    fn sanitize_sample_preserves_valid_pcm_and_neutralizes_adversarial_floats() {
        for &valid in &[-1.0f32, -0.75, -0.0, 0.0, f32::MIN_POSITIVE, 0.25, 1.0] {
            assert_eq!(
                sanitize_sample(valid).to_bits(),
                valid.to_bits(),
                "valid PCM sample {valid:?} must remain bit-for-bit identical"
            );
        }

        assert_eq!(sanitize_sample(f32::NAN), 0.0);
        assert_eq!(sanitize_sample(f32::INFINITY), 0.0);
        assert_eq!(sanitize_sample(f32::NEG_INFINITY), 0.0);

        assert_eq!(sanitize_sample(1.0001), 1.0);
        assert_eq!(sanitize_sample(50.0), 1.0);
        assert_eq!(sanitize_sample(f32::MAX), 1.0);
        assert_eq!(sanitize_sample(-1.0001), -1.0);
        assert_eq!(sanitize_sample(-50.0), -1.0);
        assert_eq!(sanitize_sample(f32::MIN), -1.0);
    }

    #[test]
    fn pure_stft_istft_ola_reconstructs_signal_and_is_chunk_invariant() {
        let n = HOP * 10;
        let input: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / 16000.0;
                0.45 * (2.0 * std::f32::consts::PI * 440.0 * t).sin()
                    + 0.25 * (2.0 * std::f32::consts::PI * 1320.0 * t).cos()
            })
            .collect();

        let mut dsp_burst = DenoiseDspState::new();
        let out_burst = dsp_burst
            .process_audio_with(&input, passthrough_bins)
            .expect("burst STFT/ISTFT");
        assert_eq!(out_burst.len(), n);

        // After the 1-hop overlap-add priming latency, COLA identity reconstruction
        // must match the original input delayed by HOP samples.
        let mut max_err = 0.0f32;
        for i in HOP..(n - HOP) {
            let err = (out_burst[i + HOP] - input[i]).abs();
            if err > max_err {
                max_err = err;
            }
        }
        assert!(
            max_err < 1e-5,
            "STFT->ISTFT+OLA reconstruction error too large: {max_err}"
        );

        // Feeding the same audio in irregular sub-hop chunks must yield bit-identical output.
        let mut dsp_stream = DenoiseDspState::new();
        let mut out_stream = Vec::new();
        let odd_sizes = [7, 13, 31, 77, 128, 255, 300, 1, 19, 64];
        let mut pos = 0usize;
        let mut idx = 0usize;
        while pos < input.len() {
            let step = odd_sizes[idx % odd_sizes.len()].min(input.len() - pos);
            let chunk_out = dsp_stream
                .process_audio_with(&input[pos..pos + step], passthrough_bins)
                .expect("stream chunk");
            out_stream.extend_from_slice(&chunk_out);
            pos += step;
            idx += 1;
        }
        assert_eq!(out_stream.len(), out_burst.len());
        for (k, (&a, &b)) in out_burst.iter().zip(&out_stream).enumerate() {
            assert_eq!(
                a.to_bits(),
                b.to_bits(),
                "chunking divergence at sample {k}: burst={a} stream={b}"
            );
        }
    }

    #[test]
    fn pure_stft_concentrates_pure_tone_energy_at_expected_bin() {
        let target_bin = 16usize; // 16 * 16000 / 512 = 500 Hz
        let tone: Vec<f32> = (0..WIN)
            .map(|i| (2.0 * std::f32::consts::PI * target_bin as f32 * i as f32 / WIN as f32).cos())
            .collect();

        let mut dsp = DenoiseDspState::new();
        let mut peak_bin = 0usize;
        let mut peak_mag = -1.0f32;
        let _ = dsp
            .process_audio_with(&tone, |state| {
                peak_bin = 0;
                peak_mag = -1.0;
                for k in 0..FREQ_BINS {
                    let re = state.mix_buf[k * 2];
                    let im = state.mix_buf[k * 2 + 1];
                    let mag = (re * re + im * im).sqrt();
                    if mag > peak_mag {
                        peak_mag = mag;
                        peak_bin = k;
                    }
                }
                passthrough_bins(state)
            })
            .expect("tone STFT");

        assert_eq!(peak_bin, target_bin);
        assert!(
            peak_mag > 100.0,
            "expected strong spectral peak, got {peak_mag}"
        );
    }

    #[test]
    fn pure_dsp_sanitizes_nan_inf_and_extreme_clipping_without_poisoning_following_hops() {
        let mut dsp = DenoiseDspState::new();

        let mut hostile = vec![0.2f32; HOP * 2];
        hostile[0] = f32::NAN;
        hostile[17] = f32::INFINITY;
        hostile[42] = f32::NEG_INFINITY;
        hostile[99] = 50.0;
        hostile[150] = -1.0e30;
        hostile[255] = f32::MAX;

        let out_hostile = dsp
            .process_audio_with(&hostile, passthrough_bins)
            .expect("hostile audio must not error");
        assert_eq!(out_hostile.len(), HOP * 2);
        assert!(
            out_hostile.iter().all(|s| s.is_finite() && s.abs() <= 1.05),
            "hostile input leaked non-finite or unbounded sample into output"
        );

        // Following clean hops must recover completely with finite, accurate samples.
        let clean: Vec<f32> = (0..HOP * 4)
            .map(|i| 0.3 * (2.0 * std::f32::consts::PI * 300.0 * i as f32 / 16000.0).sin())
            .collect();
        let out_clean = dsp
            .process_audio_with(&clean, passthrough_bins)
            .expect("clean recovery hops");
        assert!(out_clean.iter().all(|s| s.is_finite()));
        for i in (HOP * 2)..(HOP * 3) {
            assert!(
                (out_clean[i] - clean[i - HOP]).abs() < 1e-5,
                "post-hostile recovery diverged at sample {i}"
            );
        }
    }

    #[test]
    fn pure_dsp_reset_and_fork_session_isolate_and_clear_all_buffers() {
        let mut source = DenoiseDspState::new();
        let conv_ptr = source.conv_cache.as_ptr();
        let tra_ptr = source.tra_cache.as_ptr();
        let inter_ptr = source.inter_cache.as_ptr();
        let mix_ptr = source.mix_buf.as_ptr();

        let _ = source
            .process_audio_with(&vec![0.25f32; HOP * 2 + 19], |state| {
                state.conv_cache[0] = 1.5;
                state.tra_cache[0] = -2.5;
                state.inter_cache[0] = 3.5;
                passthrough_bins(state)
            })
            .expect("prime source dsp");

        assert!(source.primed);
        assert_eq!(source.pending_in.len(), 19);
        assert!(source.analysis_hist.iter().any(|&v| v != 0.0));
        assert!(source.ola_buf.iter().any(|&v| v != 0.0));

        // fork_session shares immutable plans/window and resets all mutable buffers.
        let fork = source.fork_session();
        assert!(Arc::ptr_eq(&source.window, &fork.window));
        assert!(source.primed, "fork must not mutate source");
        assert!(!fork.primed);
        assert!(fork.pending_in.is_empty());
        assert!(fork.analysis_hist.iter().all(|&v| v == 0.0));
        assert!(fork.ola_buf.iter().all(|&v| v == 0.0));
        assert!(fork.conv_cache.iter().all(|&v| v == 0.0));
        assert!(fork.tra_cache.iter().all(|&v| v == 0.0));
        assert!(fork.inter_cache.iter().all(|&v| v == 0.0));
        assert_ne!(source.conv_cache.as_ptr(), fork.conv_cache.as_ptr());

        // reset clears all mutable buffers in place without reallocating caches.
        source.reset();
        assert!(!source.primed);
        assert!(source.pending_in.is_empty());
        assert!(source.analysis_hist.iter().all(|&v| v == 0.0));
        assert!(source.ola_buf.iter().all(|&v| v == 0.0));
        assert!(source.conv_cache.iter().all(|&v| v == 0.0));
        assert!(source.tra_cache.iter().all(|&v| v == 0.0));
        assert!(source.inter_cache.iter().all(|&v| v == 0.0));
        assert_eq!(source.conv_cache.as_ptr(), conv_ptr);
        assert_eq!(source.tra_cache.as_ptr(), tra_ptr);
        assert_eq!(source.inter_cache.as_ptr(), inter_ptr);
        assert_eq!(source.mix_buf.as_ptr(), mix_ptr);
    }

    #[test]
    fn pure_dsp_zero_reallocation_and_output_validation_guards() {
        let mut dsp = DenoiseDspState::new();
        let conv_ptr = dsp.conv_cache.as_ptr();
        let tra_ptr = dsp.tra_cache.as_ptr();
        let inter_ptr = dsp.inter_cache.as_ptr();
        let mix_ptr = dsp.mix_buf.as_ptr();

        // Happy-path apply_onnx_outputs copies caches in-place and unpacks FREQ_BINS.
        let enh_raw: Vec<f32> = (0..(FREQ_BINS * 2)).map(|i| i as f32 * 0.01).collect();
        let conv_in = vec![0.5f32; CONV_CACHE_LEN];
        let tra_in = vec![-0.25f32; TRA_CACHE_LEN];
        let inter_in = vec![0.125f32; INTER_CACHE_LEN];
        let bins = dsp
            .apply_onnx_outputs(&enh_raw, &conv_in, &tra_in, &inter_in)
            .expect("valid ONNX outputs");
        assert_eq!(bins.len(), FREQ_BINS);
        assert_eq!(bins[3], Complex::new(enh_raw[6], enh_raw[7]));
        assert_eq!(dsp.conv_cache[0], 0.5);
        assert_eq!(dsp.tra_cache[0], -0.25);
        assert_eq!(dsp.inter_cache[0], 0.125);
        assert_eq!(dsp.conv_cache.as_ptr(), conv_ptr);
        assert_eq!(dsp.tra_cache.as_ptr(), tra_ptr);
        assert_eq!(dsp.inter_cache.as_ptr(), inter_ptr);
        assert_eq!(dsp.mix_buf.as_ptr(), mix_ptr);

        // Mismatch guards on apply_onnx_outputs
        assert!(
            dsp.apply_onnx_outputs(&enh_raw, &conv_in[..1], &tra_in, &inter_in)
                .unwrap_err()
                .contains("conv_cache_out")
        );
        assert!(
            dsp.apply_onnx_outputs(&enh_raw, &conv_in, &tra_in[..1], &inter_in)
                .unwrap_err()
                .contains("tra_cache_out")
        );
        assert!(
            dsp.apply_onnx_outputs(&enh_raw, &conv_in, &tra_in, &inter_in[..1])
                .unwrap_err()
                .contains("inter_cache_out")
        );
        assert!(
            dsp.apply_onnx_outputs(&enh_raw[..4], &conv_in, &tra_in, &inter_in)
                .unwrap_err()
                .contains("enh output")
        );

        // Insufficient bins guard in synthesize_hop
        let mut out = Vec::new();
        assert!(
            dsp.synthesize_hop(&[Complex::new(0.0, 0.0); 4], &mut out)
                .unwrap_err()
                .contains("insufficient frequency bins")
        );

        // Empty and sub-hop input produce no output and no error
        assert!(
            dsp.process_audio_with(&[], passthrough_bins)
                .expect("empty")
                .is_empty()
        );
        assert!(
            dsp.process_audio_with(&[0.1f32; HOP - 1], passthrough_bins)
                .expect("sub-hop")
                .is_empty()
        );

        // Runner error propagates cleanly
        let err = dsp
            .process_audio_with(&[0.1f32; 1], |_| Err("injected runner error".to_string()))
            .unwrap_err();
        assert!(err.contains("injected runner error"));

        // Corrupt buffer length guards on analyze_hop / validate_caches
        let mut bad_mix = DenoiseDspState::new();
        bad_mix.mix_buf.truncate(10);
        assert!(
            bad_mix
                .process_audio_with(&vec![0.0f32; HOP], passthrough_bins)
                .unwrap_err()
                .contains("mix_buf underflow")
        );

        let mut bad_conv = DenoiseDspState::new();
        bad_conv.conv_cache.pop();
        assert!(
            bad_conv
                .validate_caches()
                .unwrap_err()
                .contains("conv_cache")
        );

        let mut bad_tra = DenoiseDspState::new();
        bad_tra.tra_cache.pop();
        assert!(bad_tra.validate_caches().unwrap_err().contains("tra_cache"));

        let mut bad_inter = DenoiseDspState::new();
        bad_inter.inter_cache.pop();
        assert!(
            bad_inter
                .validate_caches()
                .unwrap_err()
                .contains("inter_cache")
        );
    }

    #[test]
    fn new_rejects_missing_directory_empty_and_corrupt_model_files() {
        // 1. Missing file
        let missing = unique_temp_path("missing");
        let err_missing = match GtcrnDenoiser::new(&missing) {
            Ok(_) => panic!("missing model file must fail"),
            Err(e) => e,
        };
        assert!(
            err_missing.contains("Failed to load GTCRN ONNX model"),
            "unexpected missing-file error: {err_missing}"
        );

        // 2. Directory path (not a regular file)
        let dir_path = std::env::temp_dir();
        let err_dir = match GtcrnDenoiser::new(&dir_path) {
            Ok(_) => panic!("directory path must fail"),
            Err(e) => e,
        };
        assert!(
            err_dir.contains("not a regular file"),
            "unexpected directory error: {err_dir}"
        );

        // 3. Empty (0-byte) file
        let empty = unique_temp_path("empty");
        std::fs::write(&empty, b"").expect("write empty temp file");
        let err_empty = match GtcrnDenoiser::new(&empty) {
            Ok(_) => {
                let _ = std::fs::remove_file(&empty);
                panic!("empty model file must fail");
            }
            Err(e) => e,
        };
        let _ = std::fs::remove_file(&empty);
        assert!(
            err_empty.contains("empty"),
            "unexpected empty-file error: {err_empty}"
        );

        // 4. Corrupted / invalid ONNX bytes
        let corrupt = unique_temp_path("corrupt");
        std::fs::write(&corrupt, b"NOT_A_VALID_ONNX_PROTOBUF_PAYLOAD_1234567890")
            .expect("write corrupt temp file");
        let err_corrupt = match GtcrnDenoiser::new(&corrupt) {
            Ok(_) => {
                let _ = std::fs::remove_file(&corrupt);
                panic!("corrupt model file must fail");
            }
            Err(e) => e,
        };
        let _ = std::fs::remove_file(&corrupt);
        assert!(
            err_corrupt.contains("Failed to load GTCRN ONNX model"),
            "unexpected corrupt-file error: {err_corrupt}"
        );
    }

    // -------------------------------------------------------------------------
    // End-to-end model-backed tests (run automatically when gtcrn_simple.onnx exists)
    // -------------------------------------------------------------------------

    #[test]
    fn denoiser_preserves_length_and_produces_finite_output() {
        let Some(path) = model_path_for_test() else {
            eprintln!("skip: gtcrn_simple.onnx not present");
            return;
        };
        let mut denoiser = GtcrnDenoiser::new(&path).expect("load GTCRN model");

        // 0.5s of synthetic "noisy" audio: a tone plus broadband noise.
        let n: usize = 8000;
        let samples: Vec<f32> = (0..n as u32)
            .map(|i| {
                let t = i as f32 / 16000.0;
                let tone = 0.3 * (2.0 * std::f32::consts::PI * 220.0 * t).sin();
                let noise = ((i.wrapping_mul(2654435761u32)) % 1000) as f32 / 1000.0 - 0.5;
                tone + 0.2 * noise
            })
            .collect();

        let mut total_out = 0usize;
        for chunk in samples.chunks(320) {
            let out = denoiser.process_audio(chunk).expect("process_audio");
            assert!(
                out.iter().all(|s| s.is_finite()),
                "non-finite sample in output"
            );
            total_out += out.len();
        }

        // Steady-state output tracks input 1:1 hop-for-hop; only the initial
        // ~1 window (512 samples) of algorithmic latency is missing.
        assert!(
            total_out + WIN >= n,
            "expected output length close to input length ({} vs {})",
            total_out,
            n
        );
    }

    #[test]
    fn reset_clears_all_streaming_state() {
        let Some(path) = model_path_for_test() else {
            eprintln!("skip: gtcrn_simple.onnx not present");
            return;
        };
        let mut denoiser = GtcrnDenoiser::new(&path).expect("load GTCRN model");
        let samples = vec![0.1f32; 4000];
        let _ = denoiser.process_audio(&samples).expect("process_audio");
        denoiser.reset();
        assert!(denoiser.dsp.conv_cache.iter().all(|&v| v == 0.0));
        assert!(denoiser.dsp.tra_cache.iter().all(|&v| v == 0.0));
        assert!(denoiser.dsp.inter_cache.iter().all(|&v| v == 0.0));
        assert_eq!(denoiser.dsp.analysis_hist, vec![0.0; WIN]);
        assert!(!denoiser.dsp.primed);
    }

    #[test]
    fn fork_session_starts_with_independent_stream_state() {
        let Some(path) = model_path_for_test() else {
            eprintln!("skip: gtcrn_simple.onnx not present");
            return;
        };
        let mut source = GtcrnDenoiser::new(&path).expect("load GTCRN model");
        let _ = source
            .process_audio(&vec![0.1f32; HOP * 2 + 17])
            .expect("prime source session");
        assert!(source.dsp.primed);
        assert!(!source.dsp.pending_in.is_empty());

        let fork = source.fork_session();

        assert!(
            Arc::ptr_eq(&source.session, &fork.session),
            "forks should reuse the loaded ONNX model"
        );
        assert!(source.dsp.primed, "fork must not reset the source session");
        assert!(
            !fork.dsp.primed,
            "fork must start before the first audio hop"
        );
        assert!(fork.dsp.pending_in.is_empty());
        assert!(fork.dsp.conv_cache.iter().all(|&value| value == 0.0));
        assert!(fork.dsp.tra_cache.iter().all(|&value| value == 0.0));
        assert!(fork.dsp.inter_cache.iter().all(|&value| value == 0.0));
    }

    #[test]
    fn denoiser_zero_copy_cache_evolution() {
        let Some(path) = model_path_for_test() else {
            eprintln!("skip: gtcrn_simple.onnx not present");
            return;
        };
        let mut denoiser = GtcrnDenoiser::new(&path).expect("load GTCRN model");

        // Verify initial cache capacities and zero-filled states
        assert_eq!(denoiser.dsp.conv_cache.len(), CONV_CACHE_LEN);
        assert_eq!(denoiser.dsp.tra_cache.len(), TRA_CACHE_LEN);
        assert_eq!(denoiser.dsp.inter_cache.len(), INTER_CACHE_LEN);
        assert_eq!(denoiser.dsp.mix_buf.len(), FREQ_BINS * 2);

        let initial_conv_ptr = denoiser.dsp.conv_cache.as_ptr();
        let initial_tra_ptr = denoiser.dsp.tra_cache.as_ptr();
        let initial_inter_ptr = denoiser.dsp.inter_cache.as_ptr();
        let initial_mix_ptr = denoiser.dsp.mix_buf.as_ptr();

        // Feed multiple hops of non-zero signal
        let signal: Vec<f32> = (0..HOP * 4)
            .map(|i| (i as f32 * 0.05).sin() * 0.4)
            .collect();
        let out = denoiser.process_audio(&signal).expect("process_audio");
        assert!(!out.is_empty());

        // Assert memory buffer pointers remained stable (zero re-allocations)
        assert_eq!(
            denoiser.dsp.conv_cache.as_ptr(),
            initial_conv_ptr,
            "conv_cache must not reallocate"
        );
        assert_eq!(
            denoiser.dsp.tra_cache.as_ptr(),
            initial_tra_ptr,
            "tra_cache must not reallocate"
        );
        assert_eq!(
            denoiser.dsp.inter_cache.as_ptr(),
            initial_inter_ptr,
            "inter_cache must not reallocate"
        );
        assert_eq!(
            denoiser.dsp.mix_buf.as_ptr(),
            initial_mix_ptr,
            "mix_buf must not reallocate"
        );

        // Verify recurrent states evolved and contain non-zero weights from audio
        let conv_has_signal = denoiser.dsp.conv_cache.iter().any(|&v| v != 0.0);
        let tra_has_signal = denoiser.dsp.tra_cache.iter().any(|&v| v != 0.0);
        assert!(
            conv_has_signal,
            "conv_cache should accumulate recurrent state"
        );
        assert!(
            tra_has_signal,
            "tra_cache should accumulate recurrent state"
        );
    }

    #[test]
    fn denoiser_handles_abnormal_and_adversarial_inputs_zero_panic() {
        let Some(path) = model_path_for_test() else {
            eprintln!("skip: gtcrn_simple.onnx not present");
            return;
        };
        let mut denoiser = GtcrnDenoiser::new(&path).expect("load GTCRN model");

        // 1. Empty input slice
        let out_empty = denoiser.process_audio(&[]).expect("empty input");
        assert!(out_empty.is_empty());

        // 2. Partial input slice (< HOP)
        let out_partial = denoiser
            .process_audio(&[0.1f32; 100])
            .expect("partial input");
        assert!(out_partial.is_empty());

        // 3. Sub-hop chunks streaming incrementally
        for _ in 0..50 {
            let res = denoiser.process_audio(&[0.05f32; 7]);
            assert!(res.is_ok());
        }

        // 4. Large burst chunk (e.g. 16000 samples = 1s)
        let burst = vec![0.02f32; 16000];
        let res_burst = denoiser.process_audio(&burst);
        assert!(res_burst.is_ok());

        // 5. Corrupted floats (NaN, Inf, -Inf)
        let mut weird_samples = vec![0.0f32; HOP * 2];
        weird_samples[10] = f32::NAN;
        weird_samples[20] = f32::INFINITY;
        weird_samples[30] = f32::NEG_INFINITY;
        weird_samples[40] = f32::MIN_POSITIVE;
        let out_weird = denoiser
            .process_audio(&weird_samples)
            .expect("Denoiser must not panic on NaN or Inf samples");
        assert!(
            out_weird.iter().all(|s| s.is_finite()),
            "Denoiser output must stay finite on NaN/Inf inputs"
        );
    }
}
