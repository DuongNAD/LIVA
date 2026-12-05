//! Pure-Rust Kaldi 80-bin log-mel Fbank extractor for CAM++ speaker encoding.
//!
//! Matches `kaldi-native-fbank` (`samp_freq=16000`, `frame_length_ms=25`,
//! `frame_shift_ms=10`, `n_fft=512`, `window_type="povey"`, `snip_edges=true`,
//! `remove_dc_offset=true`, `preemph_coeff=0.97`, `num_bins=80`, `low_freq=20`,
//! `high_freq=8000`, `use_log_fbank=true`, `use_power=true`).
//!
//! Do NOT reuse `crate::stt::dsp` here: STT uses Slaney mel scaling, which
//! shifts CAM++ speaker embeddings out of distribution.

use rustfft::{FftPlanner, num_complex::Complex};
use std::f64::consts::PI;

pub const KALDI_SAMPLE_RATE: u32 = 16_000;
pub const KALDI_NUM_MEL_BINS: usize = 80;
pub const KALDI_FRAME_LENGTH: usize = 400; // 25 ms @ 16 kHz
pub const KALDI_FRAME_SHIFT: usize = 160; // 10 ms @ 16 kHz
pub const KALDI_FFT_SIZE: usize = 512;
pub const KALDI_PREEMPH_COEFF: f64 = 0.97;
pub const KALDI_LOW_FREQ_HZ: f64 = 20.0;
pub const KALDI_HIGH_FREQ_HZ: f64 = 8_000.0;

#[inline]
fn hz_to_kaldi_mel(freq_hz: f64) -> f64 {
    1127.0 * (1.0 + freq_hz / 700.0).ln()
}

/// Build Kaldi triangular mel filterbank weights `[80][256]` for 512-pt FFT @ 16 kHz.
fn build_kaldi_mel_banks() -> Vec<[f64; KALDI_FFT_SIZE / 2]> {
    let num_fft_bins = KALDI_FFT_SIZE / 2; // 256
    let fft_bin_width = KALDI_SAMPLE_RATE as f64 / KALDI_FFT_SIZE as f64;
    let mel_low = hz_to_kaldi_mel(KALDI_LOW_FREQ_HZ);
    let mel_high = hz_to_kaldi_mel(KALDI_HIGH_FREQ_HZ);
    let mel_delta = (mel_high - mel_low) / (KALDI_NUM_MEL_BINS + 1) as f64;

    let mut banks = vec![[0.0f64; KALDI_FFT_SIZE / 2]; KALDI_NUM_MEL_BINS];
    for (bin, row) in banks.iter_mut().enumerate() {
        let left_mel = mel_low + bin as f64 * mel_delta;
        let center_mel = mel_low + (bin + 1) as f64 * mel_delta;
        let right_mel = mel_low + (bin + 2) as f64 * mel_delta;

        for (j, weight_slot) in row.iter_mut().enumerate().take(num_fft_bins) {
            let mel = hz_to_kaldi_mel(j as f64 * fft_bin_width);
            if mel > left_mel && mel < right_mel {
                let up = (mel - left_mel) / (center_mel - left_mel);
                let down = (right_mel - mel) / (right_mel - center_mel);
                *weight_slot = up.min(down).max(0.0);
            }
        }
    }
    banks
}

/// Build Kaldi's symmetric Povey window (`hann^0.85`, denominator `N - 1`).
fn build_povey_window() -> [f64; KALDI_FRAME_LENGTH] {
    let mut win = [0.0f64; KALDI_FRAME_LENGTH];
    let step = (2.0 * PI) / (KALDI_FRAME_LENGTH - 1) as f64;
    for (n, slot) in win.iter_mut().enumerate() {
        let hann = 0.5 - 0.5 * (step * n as f64).cos();
        *slot = hann.powf(0.85);
    }
    win
}

/// Extract `(T, 80)` Kaldi log-mel Fbank features from 16 kHz mono audio (`[-1, 1]`).
pub fn extract_kaldi_fbank(
    wav_16k: &[f32],
    mean_norm: bool,
) -> Result<Vec<[f32; KALDI_NUM_MEL_BINS]>, String> {
    if wav_16k.len() < KALDI_FRAME_LENGTH {
        return Err(format!(
            "Audio too short for Kaldi fbank: got {} samples @ 16 kHz, need >= {}",
            wav_16k.len(),
            KALDI_FRAME_LENGTH
        ));
    }
    if wav_16k.iter().any(|x| !x.is_finite()) {
        return Err("Audio waveform contains non-finite sample".to_string());
    }

    let num_frames = 1 + (wav_16k.len() - KALDI_FRAME_LENGTH) / KALDI_FRAME_SHIFT;
    let window = build_povey_window();
    let mel_banks = build_kaldi_mel_banks();

    let mut planner = FftPlanner::<f64>::new();
    let fft = planner.plan_fft_forward(KALDI_FFT_SIZE);

    let mut features = Vec::with_capacity(num_frames);
    let mut frame = [0.0f64; KALDI_FRAME_LENGTH];
    let mut fft_buf = vec![Complex::new(0.0f64, 0.0f64); KALDI_FFT_SIZE];
    let mut power = [0.0f64; KALDI_FFT_SIZE / 2];

    for frame_idx in 0..num_frames {
        let start = frame_idx * KALDI_FRAME_SHIFT;
        let slice = &wav_16k[start..start + KALDI_FRAME_LENGTH];

        let mut sum = 0.0f64;
        for (dst, &src) in frame.iter_mut().zip(slice.iter()) {
            let v = src as f64;
            *dst = v;
            sum += v;
        }
        let dc = sum / KALDI_FRAME_LENGTH as f64;
        for x in frame.iter_mut() {
            *x -= dc;
        }

        // Kaldi preemphasis with edge replication: s[i] - 0.97*s[i-1], s[0]*(1-0.97).
        for i in (1..KALDI_FRAME_LENGTH).rev() {
            frame[i] -= KALDI_PREEMPH_COEFF * frame[i - 1];
        }
        frame[0] *= 1.0 - KALDI_PREEMPH_COEFF;

        for (i, c) in fft_buf.iter_mut().enumerate() {
            *c = if i < KALDI_FRAME_LENGTH {
                Complex::new(frame[i] * window[i], 0.0)
            } else {
                Complex::new(0.0, 0.0)
            };
        }
        fft.process(&mut fft_buf);

        for j in 0..(KALDI_FFT_SIZE / 2) {
            power[j] = fft_buf[j].norm_sqr();
        }

        let mut mel_frame = [0.0f32; KALDI_NUM_MEL_BINS];
        for (bin, weights) in mel_banks.iter().enumerate() {
            let mut energy = 0.0f64;
            for j in 0..(KALDI_FFT_SIZE / 2) {
                energy += power[j] * weights[j];
            }
            mel_frame[bin] = energy.max(f32::EPSILON as f64).ln() as f32;
        }
        features.push(mel_frame);
    }

    if mean_norm && !features.is_empty() {
        let inv_t = 1.0f64 / features.len() as f64;
        for bin in 0..KALDI_NUM_MEL_BINS {
            let mean = features.iter().map(|row| row[bin] as f64).sum::<f64>() * inv_t;
            let mean32 = mean as f32;
            for row in features.iter_mut() {
                row[bin] -= mean32;
            }
        }
    }

    Ok(features)
}

/// Flatten `(T, 80)` Kaldi Fbank output into row-major `[T, 80]` values for ORT tensor `[1, T, 80]`.
pub fn extract_kaldi_fbank_flat(
    wav_16k: &[f32],
    mean_norm: bool,
) -> Result<(usize, Vec<f32>), String> {
    let frames = extract_kaldi_fbank(wav_16k, mean_norm)?;
    let num_frames = frames.len();
    let mut flat = Vec::with_capacity(num_frames * KALDI_NUM_MEL_BINS);
    for frame in frames {
        flat.extend_from_slice(&frame);
    }
    Ok((num_frames, flat))
}
