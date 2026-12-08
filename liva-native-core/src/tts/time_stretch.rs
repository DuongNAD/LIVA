//! Biến đổi tốc độ thời gian (time-scale modification) giữ nguyên cao độ bằng
//! thuật toán **WSOLA (Waveform Similarity Overlap-Add)** thuần Rust (0 crate mới).
//!
//! Dùng làm hậu xử lý tốc độ cho backend autoregressive không có `length_scale`
//! (VieNeu-TTS 48 kHz). Khi `speed ≈ 1.0`, bỏ qua hoàn toàn (0 biến đổi mẫu gốc).

use super::clamp_tts_speed;

/// Thay đổi tốc độ phát của chuỗi mẫu mono `f32` (`[-1.0, 1.0]`) theo hệ số `speed`
/// (`0.75..=1.50`) mà giữ nguyên cao độ (pitch).
///
/// - `speed > 1.0`: nói nhanh hơn (đầu ra ngắn lại xấp xỉ `len / speed`).
/// - `speed < 1.0`: nói chậm hơn (đầu ra dài ra xấp xỉ `len / speed`).
/// - `(speed - 1.0).abs() < 1e-3`: trả nguyên bản không biến đổi.
pub fn wsola_time_stretch(samples: &[f32], sample_rate: u32, speed: f32) -> Vec<f32> {
    if samples.is_empty() || sample_rate == 0 || !speed.is_finite() {
        return samples.to_vec();
    }
    let clamped = clamp_tts_speed(speed);
    if (clamped - 1.0).abs() < 1e-3 {
        return samples.to_vec();
    }

    // Cửa sổ Hann ~20 ms (luôn là số chẵn để chồng 50% có tổng trọng số = 1.0).
    let raw_win = ((sample_rate as f32) * 0.020).round() as usize;
    let win = (raw_win.clamp(64, 2048) / 2) * 2;
    let hop_out = win / 2;
    if samples.len() < win + hop_out {
        return samples.to_vec();
    }

    // Biên tìm kiếm tương đồng ±10 ms để căn pha sóng, tránh vỡ thanh điệu.
    let search_delta = (((sample_rate as f32) * 0.010).round() as usize).clamp(16, hop_out);
    let hann: Vec<f32> = (0..win)
        .map(|i| {
            let phase = (2.0 * std::f32::consts::PI * (i as f32)) / (win as f32);
            0.5 * (1.0 - phase.cos())
        })
        .collect();

    let expected_out = ((samples.len() as f64) / (clamped as f64)).ceil() as usize + win;
    let mut out = vec![0.0_f32; expected_out];
    let mut norm = vec![0.0_f32; expected_out];

    // Ghi khung đầu tiên từ đầu tín hiệu.
    for i in 0..win {
        out[i] += samples[i] * hann[i];
        norm[i] += hann[i];
    }

    let mut out_pos = hop_out;
    let mut prev_in_pos = 0usize;
    let mut nominal_in = (hop_out as f64) * (clamped as f64);

    while (nominal_in as usize) + win <= samples.len() && out_pos + win <= out.len() {
        // Mẫu tham chiếu lý tưởng là đoạn nối tiếp tự nhiên ngay sau nửa đầu khung trước.
        let natural_ref = (prev_in_pos + hop_out).min(samples.len().saturating_sub(hop_out));
        let center = nominal_in.round() as usize;
        let lo = center.saturating_sub(search_delta);
        let hi = (center + search_delta).min(samples.len() - win);

        let mut best_pos = center.min(samples.len() - win);
        let mut best_score = f32::NEG_INFINITY;

        // Giảm bước quét xuống 2 mẫu với sample_rate >= 32 kHz để nhanh ~2× mà độ lệch pha < 0.04 ms.
        let stride = if sample_rate >= 32_000 { 2 } else { 1 };
        let mut cand = lo;
        while cand <= hi {
            let mut dot = 0.0_f32;
            let mut energy_cand = 0.0_f32;
            let mut i = 0;
            while i < hop_out {
                let r = samples[natural_ref + i];
                let c = samples[cand + i];
                dot += r * c;
                energy_cand += c * c;
                i += stride;
            }
            let score = dot / (energy_cand.sqrt() + 1e-6);
            if score > best_score {
                best_score = score;
                best_pos = cand;
            }
            cand += stride;
        }

        for i in 0..win {
            out[out_pos + i] += samples[best_pos + i] * hann[i];
            norm[out_pos + i] += hann[i];
        }

        prev_in_pos = best_pos;
        out_pos += hop_out;
        nominal_in += (hop_out as f64) * (clamped as f64);
    }

    let final_len = (out_pos + hop_out).min(out.len());
    out.truncate(final_len);
    for (s, w) in out.iter_mut().zip(norm.iter().take(final_len)) {
        if *w > 1e-4 {
            *s /= *w;
        }
        *s = if s.is_finite() {
            s.clamp(-1.0, 1.0)
        } else {
            0.0
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine_wave(freq_hz: f32, sample_rate: u32, secs: f32) -> Vec<f32> {
        let n = (sample_rate as f32 * secs) as usize;
        (0..n)
            .map(|i| {
                let t = (i as f32) / (sample_rate as f32);
                0.6 * (2.0 * std::f32::consts::PI * freq_hz * t).sin()
            })
            .collect()
    }

    fn estimate_freq_hz(samples: &[f32], sample_rate: u32) -> f32 {
        // Bỏ 5% đầu/đuôi để tránh hiệu ứng biên rồi đếm lần cắt 0 hướng lên.
        let trim = samples.len() / 20;
        let mid = &samples[trim..samples.len().saturating_sub(trim)];
        let crossings = mid.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        (crossings as f32) / (mid.len() as f32 / sample_rate as f32)
    }

    #[test]
    fn speed_1_0_tra_nguyen_ban_khong_sai_khac() {
        let src = sine_wave(440.0, 48_000, 0.25);
        let out = wsola_time_stretch(&src, 48_000, 1.0);
        assert_eq!(out, src);
    }

    #[test]
    fn tang_va_giam_toc_do_doi_thoi_luong_va_giu_nguyen_cao_do() {
        let sr = 48_000;
        let src = sine_wave(440.0, sr, 1.0);

        let fast = wsola_time_stretch(&src, sr, 1.25);
        let fast_secs = fast.len() as f32 / sr as f32;
        assert!(
            (0.75..=0.85).contains(&fast_secs),
            "1.25x phải rút xuống ~0.80s, được {fast_secs:.3}s"
        );
        assert!(
            fast.iter()
                .all(|s| s.is_finite() && (-1.0..=1.0).contains(s))
        );
        let fast_freq = estimate_freq_hz(&fast, sr);
        assert!(
            (418.0..=462.0).contains(&fast_freq),
            "cao độ 440Hz ở 1.25x bị lệch: {fast_freq:.1}Hz"
        );

        let slow = wsola_time_stretch(&src, sr, 0.80);
        let slow_secs = slow.len() as f32 / sr as f32;
        assert!(
            (1.18..=1.32).contains(&slow_secs),
            "0.80x phải kéo dài ~1.25s, được {slow_secs:.3}s"
        );
        assert!(
            slow.iter()
                .all(|s| s.is_finite() && (-1.0..=1.0).contains(s))
        );
        let slow_freq = estimate_freq_hz(&slow, sr);
        assert!(
            (418.0..=462.0).contains(&slow_freq),
            "cao độ 440Hz ở 0.80x bị lệch: {slow_freq:.1}Hz"
        );
    }
}
