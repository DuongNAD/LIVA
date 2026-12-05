//! Local voice-cloning enrollment & MOSS codec round-trip for VieNeu-TTS v3 Turbo.
//!
//! All ONNX enrollment sessions (`denoiser.onnx`, `speaker_encoder.onnx`,
//! `moss_audio_tokenizer_encode.onnx`, `moss_audio_tokenizer_decode_full.onnx`)
//! are loaded lazily on demand and dropped immediately after enrollment so ~120 MB
//! of cloning weights never sit idle in resident RAM.

use crate::tts::vieneu::fbank::{KALDI_SAMPLE_RATE, extract_kaldi_fbank_flat};
use ort::{session::Session, value::Value};
use rustfft::{FftPlanner, num_complex::Complex};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::io::Write;
use std::path::{Component, Path};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub const MAX_WAV_BYTES: usize = 10 * 1024 * 1024;
pub const MIN_SPEECH_SECS: f32 = 1.5;
pub const MAX_INPUT_SECS: f32 = 30.0;
pub const MAX_ENROLL_SPEECH_SECS: f32 = 8.0;

pub const MOSS_SAMPLE_RATE: u32 = 48_000;
pub const MOSS_DOWNSAMPLE: usize = 3_840; // 80 ms per frame @ 48 kHz (12.5 Hz)
pub const DENOISER_SAMPLE_RATE: u32 = 44_100;
pub const DENOISER_N_FFT: usize = 1_680;
pub const DENOISER_HOP: usize = 420;
pub const DENOISER_TRAILING_PAD: usize = 441;
pub const SPEAKER_EMB_DIM: usize = 192;
pub const MAX_VOICE_NAME_LEN: usize = 40;

#[derive(Debug, Clone)]
pub struct DecodedWav {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

#[derive(Debug, Clone)]
pub struct RoundtripStats {
    pub input_secs: f32,
    pub output_secs: f32,
    pub n_frames: usize,
    pub raw_encoder_frames: usize,
    pub encode_ms: f32,
    pub decode_ms: f32,
    pub rms: f32,
    pub peak: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomVoiceEntry {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub gender: String,
    #[serde(default)]
    pub region: String,
    #[serde(default = "default_custom_style")]
    pub style: String,
    pub created_at_utc: String,
    pub consent_confirmed: bool,
    pub denoised: bool,
    pub speaker_emb: Vec<f32>,
    pub codes: Vec<Vec<i64>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CustomVoicesFile {
    #[serde(default = "default_store_version")]
    pub version: u32,
    #[serde(default)]
    pub voices: BTreeMap<String, CustomVoiceEntry>,
}

fn default_custom_style() -> String {
    "tu_nhien".to_string()
}

fn default_store_version() -> u32 {
    1
}

/// Reject relative parent traversals (`..`) before touching disk.
pub fn validate_safe_input_path(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err("audio path must not be empty".to_string());
    }
    for comp in path.components() {
        if matches!(comp, Component::ParentDir) {
            return Err(format!(
                "path traversal '..' is forbidden: {}",
                path.display()
            ));
        }
    }
    Ok(())
}

/// Validate a custom voice name (1..=40 chars, printable, no path separators).
pub fn validate_voice_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("tên giọng không được để trống".to_string());
    }
    let char_count = trimmed.chars().count();
    if char_count > MAX_VOICE_NAME_LEN {
        return Err(format!(
            "tên giọng quá dài ({char_count} ký tự, tối đa {MAX_VOICE_NAME_LEN})"
        ));
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || matches!(c, '/' | '\\' | '\0'))
    {
        return Err("tên giọng chứa ký tự không hợp lệ".to_string());
    }
    Ok(trimmed.to_string())
}

/// Format UNIX timestamp as ISO-8601 UTC (`YYYY-MM-DDTHH:MM:SSZ`).
fn format_utc_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    // Howard Hinnant civil-from-days algorithm.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(month <= 2);

    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Read and validate a PCM16/PCM24/IEEE-f32 WAV file from raw bytes (<= 10 MB, 1.5..=30s).
pub fn read_wav_bytes(bytes: &[u8]) -> Result<DecodedWav, String> {
    if bytes.is_empty() {
        return Err("WAV rỗng".to_string());
    }
    if bytes.len() > MAX_WAV_BYTES {
        return Err(format!(
            "tệp WAV vượt quá giới hạn {} MB (thực tế: {} byte)",
            MAX_WAV_BYTES / (1024 * 1024),
            bytes.len()
        ));
    }
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("không phải định dạng RIFF/WAVE hợp lệ".to_string());
    }

    let mut pos = 12usize;
    let mut audio_format: Option<u16> = None;
    let mut channels: Option<u16> = None;
    let mut sample_rate: Option<u32> = None;
    let mut bits_per_sample: Option<u16> = None;
    let mut data_slice: Option<&[u8]> = None;

    while pos + 8 <= bytes.len() {
        let chunk_id = &bytes[pos..pos + 4];
        let chunk_size = u32::from_le_bytes(
            bytes[pos + 4..pos + 8]
                .try_into()
                .map_err(|_| "lỗi đọc kích thước chunk WAV")?,
        ) as usize;
        pos += 8;
        if pos + chunk_size > bytes.len() {
            return Err("chunk WAV bị cắt cụt".to_string());
        }
        let chunk_body = &bytes[pos..pos + chunk_size];
        if chunk_id == b"fmt " {
            if chunk_size < 16 {
                return Err("fmt chunk WAV quá ngắn".to_string());
            }
            audio_format = Some(u16::from_le_bytes([chunk_body[0], chunk_body[1]]));
            channels = Some(u16::from_le_bytes([chunk_body[2], chunk_body[3]]));
            sample_rate = Some(u32::from_le_bytes([
                chunk_body[4],
                chunk_body[5],
                chunk_body[6],
                chunk_body[7],
            ]));
            bits_per_sample = Some(u16::from_le_bytes([chunk_body[14], chunk_body[15]]));
        } else if chunk_id == b"data" {
            data_slice = Some(chunk_body);
        }
        pos += chunk_size + (chunk_size & 1);
    }

    let fmt = audio_format.ok_or("WAV thiếu chunk fmt")?;
    let ch = channels.ok_or("WAV thiếu số kênh")?;
    let sr = sample_rate.ok_or("WAV thiếu sample_rate")?;
    let bps = bits_per_sample.ok_or("WAV thiếu bits_per_sample")?;
    let data = data_slice.ok_or("WAV thiếu chunk data")?;

    if ch == 0 || ch > 8 {
        return Err(format!("số kênh WAV không hỗ trợ: {ch}"));
    }
    if !(8_000..=192_000).contains(&sr) {
        return Err(format!("tần số lấy mẫu WAV không hợp lệ: {sr} Hz"));
    }

    let bytes_per_sample = usize::from(bps / 8);
    if !matches!((fmt, bps), (1, 16) | (1, 24) | (3, 32)) || bytes_per_sample == 0 {
        return Err(format!(
            "WAV chỉ hỗ trợ PCM 16/24-bit hoặc float32 (nhận format={fmt}, bps={bps})"
        ));
    }

    let frame_stride = usize::from(ch) * bytes_per_sample;
    if frame_stride == 0 || data.len() < frame_stride {
        return Err("WAV không chứa dữ liệu mẫu âm thanh".to_string());
    }
    let n_frames = data.len() / frame_stride;
    let duration_secs = n_frames as f32 / sr as f32;
    if duration_secs < MIN_SPEECH_SECS {
        return Err(format!(
            "đoạn thu âm quá ngắn ({duration_secs:.2}s < {MIN_SPEECH_SECS:.1}s)"
        ));
    }
    if duration_secs > MAX_INPUT_SECS {
        return Err(format!(
            "đoạn thu âm quá dài ({duration_secs:.2}s > {MAX_INPUT_SECS:.0}s)"
        ));
    }

    let mut mono = Vec::with_capacity(n_frames);
    let inv_ch = 1.0 / f32::from(ch);
    for frame in data[..n_frames * frame_stride].chunks_exact(frame_stride) {
        let mut sum = 0.0f32;
        for c in 0..usize::from(ch) {
            let s = &frame[c * bytes_per_sample..(c + 1) * bytes_per_sample];
            let sample = match (fmt, bps) {
                (1, 16) => f32::from(i16::from_le_bytes([s[0], s[1]])) / 32768.0,
                (1, 24) => {
                    let sign = if s[2] & 0x80 != 0 { 0xFF } else { 0x00 };
                    let val = i32::from_le_bytes([s[0], s[1], s[2], sign]);
                    val as f32 / 8_388_608.0
                }
                (3, 32) => f32::from_le_bytes([s[0], s[1], s[2], s[3]]),
                _ => 0.0,
            };
            if !sample.is_finite() {
                return Err("WAV chứa giá trị mẫu NaN/Inf".to_string());
            }
            sum += sample.clamp(-1.0, 1.0);
        }
        mono.push(sum * inv_ch);
    }

    Ok(DecodedWav {
        samples: mono,
        sample_rate: sr,
    })
}

/// Read a WAV file from disk after path traversal & size checks.
pub fn read_wav_file(path: &Path) -> Result<DecodedWav, String> {
    validate_safe_input_path(path)?;
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("không đọc được thông tin tệp {}: {e}", path.display()))?;
    if meta.len() as usize > MAX_WAV_BYTES {
        return Err(format!(
            "tệp WAV vượt quá giới hạn {} MB ({} byte)",
            MAX_WAV_BYTES / (1024 * 1024),
            meta.len()
        ));
    }
    let bytes =
        std::fs::read(path).map_err(|e| format!("không đọc được tệp {}: {e}", path.display()))?;
    read_wav_bytes(&bytes)
}

/// Write mono `f32` audio samples in `[-1, 1]` to a PCM16 WAV file.
pub fn write_wav_pcm16(path: &Path, samples: &[f32], sample_rate: u32) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("tạo thư mục {}: {e}", parent.display()))?;
    }
    let mut f = std::io::BufWriter::new(
        std::fs::File::create(path).map_err(|e| format!("tạo tệp {}: {e}", path.display()))?,
    );
    let n = u32::try_from(samples.len()).map_err(|_| "WAV output too large")?;
    let byte_rate = sample_rate * 2;
    let data_bytes = n * 2;
    let write_all = |dst: &mut std::io::BufWriter<std::fs::File>, b: &[u8]| -> Result<(), String> {
        dst.write_all(b).map_err(|e| format!("ghi WAV: {e}"))
    };
    write_all(&mut f, b"RIFF")?;
    write_all(&mut f, &(36 + data_bytes).to_le_bytes())?;
    write_all(&mut f, b"WAVE")?;
    write_all(&mut f, b"fmt ")?;
    write_all(&mut f, &16u32.to_le_bytes())?;
    write_all(&mut f, &1u16.to_le_bytes())?;
    write_all(&mut f, &1u16.to_le_bytes())?;
    write_all(&mut f, &sample_rate.to_le_bytes())?;
    write_all(&mut f, &byte_rate.to_le_bytes())?;
    write_all(&mut f, &2u16.to_le_bytes())?;
    write_all(&mut f, &16u16.to_le_bytes())?;
    write_all(&mut f, b"data")?;
    write_all(&mut f, &data_bytes.to_le_bytes())?;
    for &s in samples {
        let clamped = if s.is_finite() {
            s.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let v = (clamped * 32767.0).round() as i16;
        write_all(&mut f, &v.to_le_bytes())?;
    }
    f.flush().map_err(|e| format!("flush WAV: {e}"))
}

/// Bandlimited Hann-windowed sinc resampler.
pub fn resample_audio(samples: &[f32], orig_sr: u32, target_sr: u32) -> Vec<f32> {
    if samples.is_empty() || orig_sr == target_sr {
        return samples.to_vec();
    }
    let ratio = target_sr as f64 / orig_sr as f64;
    let out_len = ((samples.len() as f64) * ratio).round().max(1.0) as usize;
    let cutoff = ratio.min(1.0);
    let half_width = 16.0f64 / cutoff;
    let half_taps = half_width.ceil() as isize;
    let n_in = samples.len() as isize;

    let mut out = Vec::with_capacity(out_len);
    for out_i in 0..out_len {
        let center = (out_i as f64 + 0.5) / ratio - 0.5;
        let k_start = (center.floor() as isize - half_taps).max(0);
        let k_end = (center.ceil() as isize + half_taps).min(n_in - 1);

        let mut acc = 0.0f64;
        let mut norm = 0.0f64;
        for k in k_start..=k_end {
            let d = k as f64 - center;
            if d.abs() > half_width {
                continue;
            }
            let x = cutoff * d;
            let sinc = if x.abs() < 1e-8 {
                1.0
            } else {
                (PI * x).sin() / (PI * x)
            };
            let win = 0.5 * (1.0 + (PI * d / half_width).cos());
            let w = sinc * win;
            acc += samples[k as usize] as f64 * w;
            norm += w;
        }
        out.push(if norm > 1e-12 {
            (acc / norm) as f32
        } else {
            0.0
        });
    }
    out
}

/// Trim leading/trailing silence (with 100 ms margin) and cap to `MAX_ENROLL_SPEECH_SECS` (8s).
pub fn trim_and_cap_speech(samples: &[f32], sample_rate: u32) -> Result<Vec<f32>, String> {
    if samples.is_empty() || sample_rate == 0 {
        return Err("dữ liệu âm thanh rỗng".to_string());
    }
    let frame_len = ((sample_rate as f32) * 0.02).round().max(1.0) as usize;
    let peak = samples.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
    if peak < 1e-5 {
        return Err("file thu âm gần như im lặng hoàn toàn".to_string());
    }

    let rms_thresh = (peak * 0.025).max(0.002);
    let mut first_active_frame = None;
    let mut last_active_frame = None;
    let n_frames = samples.len().div_ceil(frame_len);
    for idx in 0..n_frames {
        let start = idx * frame_len;
        let end = (start + frame_len).min(samples.len());
        let slice = &samples[start..end];
        let rms = (slice.iter().map(|s| s * s).sum::<f32>() / slice.len() as f32).sqrt();
        if rms >= rms_thresh {
            if first_active_frame.is_none() {
                first_active_frame = Some(idx);
            }
            last_active_frame = Some(idx);
        }
    }

    let Some(first_f) = first_active_frame else {
        return Err("không phát hiện được tiếng nói rõ trong đoạn âm thanh".to_string());
    };
    let last_f = last_active_frame.unwrap_or(first_f);
    let margin = ((sample_rate as f32) * 0.1).round() as usize;
    let start_sample = (first_f * frame_len).saturating_sub(margin);
    let end_sample = (((last_f + 1) * frame_len) + margin).min(samples.len());
    let max_samples = (MAX_ENROLL_SPEECH_SECS * sample_rate as f32).round() as usize;
    let capped_end = end_sample.min(start_sample.saturating_add(max_samples));
    let trimmed = &samples[start_sample..capped_end];

    let trimmed_secs = trimmed.len() as f32 / sample_rate as f32;
    if trimmed_secs < MIN_SPEECH_SECS {
        return Err(format!(
            "sau khi cắt khoảng lặng chỉ còn {trimmed_secs:.2}s tiếng nói (cần >= {MIN_SPEECH_SECS:.1}s)"
        ));
    }
    Ok(trimmed.to_vec())
}

/// Truncate encoder codes strictly to `n_frames = n_padded_samples / 3840` (issue #198 fix:
/// removes the extra trailing pad frame carrying codebook-0 = 455).
pub fn truncate_moss_pad_frame(
    mut codes: Vec<Vec<i64>>,
    n_padded_samples: usize,
) -> Result<Vec<Vec<i64>>, String> {
    if n_padded_samples == 0 || !n_padded_samples.is_multiple_of(MOSS_DOWNSAMPLE) {
        return Err(format!(
            "n_padded_samples ({n_padded_samples}) must be a positive multiple of {MOSS_DOWNSAMPLE}"
        ));
    }
    let expected_frames = n_padded_samples / MOSS_DOWNSAMPLE;
    if codes.len() < expected_frames {
        return Err(format!(
            "MOSS encoder returned {} frames, fewer than expected {}",
            codes.len(),
            expected_frames
        ));
    }
    codes.truncate(expected_frames);
    Ok(codes)
}

fn load_ort_session(path: &Path, intra_threads: usize) -> Result<Session, String> {
    if !path.is_file() {
        return Err(format!("thiếu tệp ONNX: {}", path.display()));
    }
    Session::builder()
        .map_err(|e| e.to_string())?
        .with_intra_threads(intra_threads.max(1))
        .map_err(|e| e.to_string())?
        .with_inter_threads(1)
        .map_err(|e| e.to_string())?
        .commit_from_file(path)
        .map_err(|e| format!("lỗi nạp {}: {e}", path.display()))
}

fn denoiser_periodic_hann() -> Vec<f64> {
    let n_fft = DENOISER_N_FFT as f64;
    (0..DENOISER_N_FFT)
        .map(|n| 0.5 - 0.5 * (2.0 * PI * n as f64 / n_fft).cos())
        .collect()
}

fn reflect_pad_denoiser(x: &[f32]) -> Vec<f64> {
    let pad = DENOISER_N_FFT / 2; // 840
    let n = x.len();
    let reflect_idx = |mut idx: isize| -> usize {
        if n <= 1 {
            return 0;
        }
        let max = (n - 1) as isize;
        while idx < 0 || idx > max {
            if idx < 0 {
                idx = -idx;
            }
            if idx > max {
                idx = 2 * max - idx;
            }
        }
        idx as usize
    };
    let mut padded = Vec::with_capacity(n + 2 * pad);
    for i in -(pad as isize)..(n as isize + pad as isize) {
        padded.push(x[reflect_idx(i)] as f64);
    }
    padded
}

/// Denoise mono waveform via `denoiser.onnx` (resemble-enhance STFT/iSTFT @ 44.1 kHz).
pub fn denoise_audio_with_onnx(
    model_dir: &Path,
    samples: &[f32],
    sample_rate: u32,
    intra_threads: usize,
) -> Result<DecodedWav, String> {
    let wav_44k = resample_audio(samples, sample_rate, DENOISER_SAMPLE_RATE);
    let orig_len = wav_44k.len();
    let abs_max = wav_44k
        .iter()
        .map(|s| s.abs())
        .fold(0.0f32, f32::max)
        .max(1e-7);

    let mut w: Vec<f32> = wav_44k.iter().map(|&s| s / abs_max).collect();
    w.resize(orig_len + DENOISER_TRAILING_PAD, 0.0);
    let peak_norm = w.iter().map(|s| s.abs()).fold(0.0f32, f32::max) + 1e-7;
    for s in w.iter_mut() {
        *s /= peak_norm;
    }

    let padded = reflect_pad_denoiser(&w);
    let n_total = 1 + (padded.len() - DENOISER_N_FFT) / DENOISER_HOP;
    if n_total <= 1 {
        return Err("audio too short for denoiser STFT".to_string());
    }
    let t_frames = n_total - 1; // drop last frame per upstream _stft
    let n_freq = DENOISER_N_FFT / 2 + 1; // 841

    let window = denoiser_periodic_hann();
    let mut planner = FftPlanner::<f64>::new();
    let fft = planner.plan_fft_forward(DENOISER_N_FFT);
    let ifft = planner.plan_fft_inverse(DENOISER_N_FFT);

    let mut mag = vec![0.0f32; n_freq * t_frames];
    let mut cos_arr = vec![0.0f32; n_freq * t_frames];
    let mut sin_arr = vec![0.0f32; n_freq * t_frames];
    let mut fft_buf = vec![Complex::new(0.0f64, 0.0f64); DENOISER_N_FFT];

    for t in 0..t_frames {
        let start = t * DENOISER_HOP;
        for (i, slot) in fft_buf.iter_mut().enumerate() {
            *slot = Complex::new(padded[start + i] * window[i], 0.0);
        }
        fft.process(&mut fft_buf);
        for (f, c) in fft_buf.iter().enumerate().take(n_freq) {
            let re = c.re;
            let im = c.im;
            let m = (re * re + im * im).sqrt();
            let phi = im.atan2(re);
            let idx = f * t_frames + t;
            mag[idx] = m as f32;
            cos_arr[idx] = phi.cos() as f32;
            sin_arr[idx] = phi.sin() as f32;
        }
    }

    let mut sess = load_ort_session(&model_dir.join("denoiser.onnx"), intra_threads)?;
    let inputs = ort::inputs![
        "mag" => Value::from_array((vec![1usize, n_freq, t_frames], mag)).map_err(|e| e.to_string())?,
        "cos" => Value::from_array((vec![1usize, n_freq, t_frames], cos_arr)).map_err(|e| e.to_string())?,
        "sin" => Value::from_array((vec![1usize, n_freq, t_frames], sin_arr)).map_err(|e| e.to_string())?,
    ];
    let out = sess
        .run(inputs)
        .map_err(|e| format!("denoiser run failed: {e}"))?;

    let extract_spec = |name: &str| -> Result<Vec<f32>, String> {
        let v = out
            .get(name)
            .ok_or_else(|| format!("denoiser missing '{name}'"))?;
        let (shape, data) = v.try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
        if shape.len() != 3 || shape[1] as usize != n_freq || shape[2] as usize != t_frames {
            return Err(format!("denoiser '{name}' unexpected shape {shape:?}"));
        }
        Ok(data.to_vec())
    };
    let sep_mag = extract_spec("sep_mag")?;
    let sep_cos = extract_spec("sep_cos")?;
    let sep_sin = extract_spec("sep_sin")?;
    drop(out);
    drop(sess);

    // Replicate-pad last frame (T -> T+1) & WOLA iSTFT.
    let t_istft = t_frames + 1;
    let siglen = DENOISER_N_FFT + DENOISER_HOP * (t_istft - 1);
    let mut recon = vec![0.0f64; siglen];
    let mut wsum = vec![0.0f64; siglen];
    let inv_n = 1.0 / DENOISER_N_FFT as f64;

    for t in 0..t_istft {
        let src_t = t.min(t_frames - 1);
        for f in 0..n_freq {
            let idx = f * t_frames + src_t;
            let m = sep_mag[idx] as f64;
            let c = Complex::new(m * sep_cos[idx] as f64, m * sep_sin[idx] as f64);
            fft_buf[f] = c;
            if f > 0 && f < n_freq - 1 {
                fft_buf[DENOISER_N_FFT - f] = c.conj();
            }
        }
        ifft.process(&mut fft_buf);
        let start = t * DENOISER_HOP;
        for (i, (&c, &win)) in fft_buf.iter().zip(window.iter()).enumerate() {
            let sample = c.re * inv_n * win;
            recon[start + i] += sample;
            wsum[start + i] += win * win;
        }
    }

    let pad = DENOISER_N_FFT / 2;
    let unpadded_end = (siglen - pad).min(pad + w.len());
    let mut clean = Vec::with_capacity(orig_len);
    for i in pad..pad + orig_len {
        let val = if i < unpadded_end {
            recon[i] / wsum[i].max(1e-11)
        } else {
            0.0
        };
        clean.push((val as f32) * abs_max);
    }

    Ok(DecodedWav {
        samples: clean,
        sample_rate: DENOISER_SAMPLE_RATE,
    })
}

/// Extract normalized 192-d speaker embedding via `speaker_encoder.onnx` (CAM++, lazy load/drop).
pub fn extract_speaker_embedding(
    model_dir: &Path,
    samples: &[f32],
    sample_rate: u32,
    intra_threads: usize,
) -> Result<Vec<f32>, String> {
    let wav_16k = resample_audio(samples, sample_rate, KALDI_SAMPLE_RATE);
    let (n_frames, flat_fbank) = extract_kaldi_fbank_flat(&wav_16k, true)?;

    let mut sess = load_ort_session(&model_dir.join("speaker_encoder.onnx"), intra_threads)?;
    let inputs = ort::inputs![
        "input" => Value::from_array((vec![1usize, n_frames, 80], flat_fbank)).map_err(|e| e.to_string())?,
    ];
    let out = sess
        .run(inputs)
        .map_err(|e| format!("speaker_encoder run failed: {e}"))?;
    let val = out
        .get("output")
        .ok_or("speaker_encoder missing 'output' tensor")?;
    let (_, data) = val.try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
    if data.len() != SPEAKER_EMB_DIM {
        return Err(format!(
            "speaker_encoder expected {SPEAKER_EMB_DIM}-d output, got {}",
            data.len()
        ));
    }
    let emb = data.to_vec();
    if emb.iter().any(|x| !x.is_finite()) || emb.iter().all(|&x| x == 0.0) {
        return Err("speaker_encoder returned invalid/zero embedding".to_string());
    }
    Ok(emb)
}

/// Encode reference audio into MOSS RVQ codes `(T_frames, 16)` and drop the encoder session.
pub fn encode_moss_ref_codes(
    model_dir: &Path,
    samples: &[f32],
    sample_rate: u32,
    intra_threads: usize,
) -> Result<(Vec<Vec<i64>>, usize), String> {
    let mut wav_48k = resample_audio(samples, sample_rate, MOSS_SAMPLE_RATE);
    if wav_48k.is_empty() {
        return Err("audio empty after resampling to 48 kHz".to_string());
    }
    let rem = wav_48k.len() % MOSS_DOWNSAMPLE;
    if rem != 0 {
        wav_48k.resize(wav_48k.len() + (MOSS_DOWNSAMPLE - rem), 0.0);
    }
    let n_padded = wav_48k.len();
    let mut stereo = Vec::with_capacity(2 * n_padded);
    stereo.extend_from_slice(&wav_48k);
    stereo.extend_from_slice(&wav_48k);

    let mut sess = load_ort_session(
        &model_dir.join("moss_audio_tokenizer_encode.onnx"),
        intra_threads,
    )?;
    let inputs = ort::inputs![
        "waveform" => Value::from_array((vec![1usize, 2, n_padded], stereo)).map_err(|e| e.to_string())?,
        "input_lengths" => Value::from_array((vec![1usize], vec![n_padded as i32])).map_err(|e| e.to_string())?,
    ];
    let out = sess
        .run(inputs)
        .map_err(|e| format!("moss encode run failed: {e}"))?;
    let val = out
        .get("audio_codes")
        .ok_or("moss encode missing 'audio_codes' output")?;
    let (shape, data) = val.try_extract_tensor::<i32>().map_err(|e| e.to_string())?;
    if shape.len() != 3 || shape[2] != 16 {
        return Err(format!("moss encode unexpected shape {shape:?}"));
    }
    let raw_frames = usize::try_from(shape[1]).map_err(|_| "negative encoder frames")?;
    let mut frames = Vec::with_capacity(raw_frames);
    for t in 0..raw_frames {
        let base = t * 16;
        let row: Vec<i64> = data[base..base + 16]
            .iter()
            .map(|&v| i64::from(v))
            .collect();
        frames.push(row);
    }
    drop(out);
    drop(sess);

    let truncated = truncate_moss_pad_frame(frames, n_padded)?;
    Ok((truncated, raw_frames))
}

/// Decode MOSS RVQ codes `(T_frames, 16)` to mono 48 kHz PCM via `moss_audio_tokenizer_decode_full.onnx`.
pub fn decode_moss_codes(
    model_dir: &Path,
    frames: &[Vec<i64>],
    intra_threads: usize,
) -> Result<Vec<f32>, String> {
    let t = frames.len();
    if t == 0 {
        return Err("cannot decode zero MOSS frames".to_string());
    }
    let n_vq = 16usize;
    let mut flat = Vec::with_capacity(t * n_vq);
    for frame in frames {
        for q in 0..n_vq {
            flat.push(*frame.get(q).unwrap_or(&0) as i32);
        }
    }

    let mut sess = load_ort_session(
        &model_dir.join("moss_audio_tokenizer_decode_full.onnx"),
        intra_threads,
    )?;
    let inputs = ort::inputs![
        "audio_codes" => Value::from_array((vec![1usize, t, n_vq], flat)).map_err(|e| e.to_string())?,
        "audio_code_lengths" => Value::from_array((vec![1usize], vec![t as i32])).map_err(|e| e.to_string())?,
    ];
    let out = sess
        .run(inputs)
        .map_err(|e| format!("moss decode run failed: {e}"))?;
    let val = out
        .get("audio")
        .ok_or("moss decode missing 'audio' output")?;
    let (shape, data) = val.try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
    if shape.len() != 3 || shape[1] <= 0 || shape[2] <= 0 {
        return Err(format!("moss decode unexpected audio shape {shape:?}"));
    }
    let channels = shape[1] as usize;
    let samples = shape[2] as usize;
    let mut mono = vec![0.0f32; samples];
    for c in 0..channels {
        let base = c * samples;
        for (dst, &src) in mono.iter_mut().zip(&data[base..base + samples]) {
            *dst += src;
        }
    }
    let inv_c = 1.0 / channels as f32;
    for s in mono.iter_mut() {
        *s *= inv_c;
    }
    Ok(mono)
}

/// Execute real WAV round-trip (`wav -> moss_encode[:n_frames] -> moss_decode -> out.wav`).
pub fn roundtrip_moss_wav(
    model_dir: &Path,
    wav_path: &Path,
    out_wav_path: &Path,
    intra_threads: usize,
) -> Result<RoundtripStats, String> {
    let decoded = read_wav_file(wav_path)?;
    let input_secs = decoded.samples.len() as f32 / decoded.sample_rate as f32;

    let t_enc = Instant::now();
    let (codes, raw_encoder_frames) = encode_moss_ref_codes(
        model_dir,
        &decoded.samples,
        decoded.sample_rate,
        intra_threads,
    )?;
    let encode_ms = t_enc.elapsed().as_secs_f32() * 1000.0;

    let t_dec = Instant::now();
    let pcm_48k = decode_moss_codes(model_dir, &codes, intra_threads)?;
    let decode_ms = t_dec.elapsed().as_secs_f32() * 1000.0;

    write_wav_pcm16(out_wav_path, &pcm_48k, MOSS_SAMPLE_RATE)?;
    let output_secs = pcm_48k.len() as f32 / MOSS_SAMPLE_RATE as f32;
    let rms = (pcm_48k.iter().map(|s| s * s).sum::<f32>() / pcm_48k.len().max(1) as f32).sqrt();
    let peak = pcm_48k.iter().map(|s| s.abs()).fold(0.0f32, f32::max);

    Ok(RoundtripStats {
        input_secs,
        output_secs,
        n_frames: codes.len(),
        raw_encoder_frames,
        encode_ms,
        decode_ms,
        rms,
        peak,
    })
}

/// Load custom voices JSON (`<app_data>/vieneu_custom_voices.json`). Missing file -> empty store.
pub fn load_custom_voices(custom_path: &Path) -> Result<CustomVoicesFile, String> {
    if !custom_path.exists() {
        return Ok(CustomVoicesFile::default());
    }
    let raw = std::fs::read_to_string(custom_path)
        .map_err(|e| format!("không đọc được {}: {e}", custom_path.display()))?;
    serde_json::from_str::<CustomVoicesFile>(&raw)
        .map_err(|e| format!("lỗi phân tích {}: {e}", custom_path.display()))
}

/// Persist custom voices atomically (write temp file in same dir -> flush -> rename).
pub fn save_custom_voices_atomic(
    custom_path: &Path,
    store: &CustomVoicesFile,
) -> Result<(), String> {
    if let Some(parent) = custom_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("tạo thư mục {}: {e}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(store)
        .map_err(|e| format!("lỗi tuần tự hoá giọng tuỳ chỉnh: {e}"))?;
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_name = format!(
        ".{}.{}.{}.tmp",
        custom_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("vieneu_custom_voices.json"),
        pid,
        nanos
    );
    let tmp_path = custom_path.with_file_name(tmp_name);
    let mut f = std::fs::File::create(&tmp_path)
        .map_err(|e| format!("tạo tệp tạm {}: {e}", tmp_path.display()))?;
    f.write_all(json.as_bytes())
        .map_err(|e| format!("ghi tệp tạm {}: {e}", tmp_path.display()))?;
    f.sync_all()
        .map_err(|e| format!("đồng bộ tệp tạm {}: {e}", tmp_path.display()))?;
    drop(f);
    std::fs::rename(&tmp_path, custom_path).map_err(|e| {
        format!(
            "đổi tên tệp {} -> {}: {e}",
            tmp_path.display(),
            custom_path.display()
        )
    })?;
    Ok(())
}

fn check_preset_collision(model_dir: &Path, name: &str) -> Result<(), String> {
    let presets_path = model_dir.join("voices_v3_turbo.json");
    if !presets_path.exists() {
        return Ok(());
    }
    let raw = std::fs::read_to_string(&presets_path)
        .map_err(|e| format!("đọc voices_v3_turbo.json: {e}"))?;
    let val: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("phân tích voices_v3_turbo.json: {e}"))?;
    if val
        .get("presets")
        .and_then(|p| p.as_object())
        .is_some_and(|m| m.contains_key(name))
    {
        return Err(format!("tên giọng '{name}' trùng với giọng preset có sẵn"));
    }
    Ok(())
}

/// Core local voice-cloning enrollment flow (`consent_confirmed` MUST be `true`).
#[allow(clippy::too_many_arguments)]
pub fn enroll_custom_voice(
    model_dir: &Path,
    custom_path: &Path,
    name: &str,
    description: &str,
    wav_bytes: &[u8],
    consent_confirmed: bool,
    denoise: bool,
    intra_threads: usize,
) -> Result<CustomVoiceEntry, String> {
    if !consent_confirmed {
        return Err(
            "từ chối nhân bản giọng: bắt buộc xác nhận đồng ý của chủ giọng (consent_confirmed=true)"
                .to_string(),
        );
    }
    let valid_name = validate_voice_name(name)?;
    check_preset_collision(model_dir, &valid_name)?;

    let decoded = read_wav_bytes(wav_bytes)?;
    let trimmed = trim_and_cap_speech(&decoded.samples, decoded.sample_rate)?;
    let processed = if denoise {
        denoise_audio_with_onnx(model_dir, &trimmed, decoded.sample_rate, intra_threads)?
    } else {
        DecodedWav {
            samples: trimmed,
            sample_rate: decoded.sample_rate,
        }
    };

    let speaker_emb = extract_speaker_embedding(
        model_dir,
        &processed.samples,
        processed.sample_rate,
        intra_threads,
    )?;
    let (codes, _) = encode_moss_ref_codes(
        model_dir,
        &processed.samples,
        processed.sample_rate,
        intra_threads,
    )?;

    let entry = CustomVoiceEntry {
        name: valid_name.clone(),
        description: description.trim().to_string(),
        gender: String::new(),
        region: String::new(),
        style: default_custom_style(),
        created_at_utc: format_utc_now(),
        consent_confirmed: true,
        denoised: denoise,
        speaker_emb,
        codes,
    };

    let mut store = load_custom_voices(custom_path)?;
    store.voices.insert(valid_name, entry.clone());
    save_custom_voices_atomic(custom_path, &store)?;
    Ok(entry)
}

/// Delete a custom voice from `vieneu_custom_voices.json` (never touches preset voices).
pub fn delete_custom_voice_entry(custom_path: &Path, name: &str) -> Result<(), String> {
    let trimmed = validate_voice_name(name)?;
    let mut store = load_custom_voices(custom_path)?;
    if store.voices.remove(&trimmed).is_none() {
        return Err(format!("không tìm thấy giọng tuỳ chỉnh '{trimmed}'"));
    }
    save_custom_voices_atomic(custom_path, &store)
}
