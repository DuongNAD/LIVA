//! Đọc, ghi và tự tổng hợp WAV PCM 16-bit mono không bản quyền cho `liva-sim`.

use std::f32::consts::TAU;

/// Âm thanh WAV PCM `i16` mono đã giải mã.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WavAudio {
    pub sample_rate: u32,
    pub samples: Vec<i16>,
}

/// Tạo câu trả lời giả lập 1,2 giây (24 kHz mono, 3 âm tiết sóng sin hoà âm, không bản quyền).
pub fn synthesize_demo_reply_wav() -> WavAudio {
    const SAMPLE_RATE: u32 = 24_000;
    const TOTAL_SAMPLES: usize = 28_800; // 1.2s @ 24 kHz

    // Ba âm tiết giả lập khớp timeline khẩu hình (`aa`, `oh`, `ee`).
    let syllables = [
        (0.040_f32, 0.340_f32, 261.63_f32),
        (0.410_f32, 0.720_f32, 329.63_f32),
        (0.810_f32, 1.130_f32, 392.00_f32),
    ];

    let mut samples = Vec::with_capacity(TOTAL_SAMPLES);
    for idx in 0..TOTAL_SAMPLES {
        let t = idx as f32 / SAMPLE_RATE as f32;
        let mut amp = 0.0_f32;
        for &(start, end, freq) in &syllables {
            if t >= start && t <= end {
                let norm = (t - start) / (end - start);
                let env = (std::f32::consts::PI * norm).sin();
                let carrier = 0.7 * (TAU * freq * t).sin() + 0.3 * (TAU * (freq * 2.0) * t).sin();
                amp += 0.35 * env * carrier;
            }
        }
        let s = (amp.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        samples.push(s);
    }

    WavAudio {
        sample_rate: SAMPLE_RATE,
        samples,
    }
}

/// Đóng gói PCM16 mono thành tệp RIFF/WAVE chuẩn.
pub fn encode_wav_pcm16_mono(sample_rate: u32, samples: &[i16]) -> Result<Vec<u8>, String> {
    if sample_rate == 0 {
        return Err("sample_rate WAV phải > 0".to_string());
    }
    if samples.is_empty() {
        return Err("dữ liệu WAV không được rỗng".to_string());
    }
    let data_bytes = u32::try_from(samples.len() * 2).map_err(|_| "WAV quá lớn".to_string())?;
    let riff_size = 36u32
        .checked_add(data_bytes)
        .ok_or_else(|| "kích thước RIFF tràn u32".to_string())?;
    let byte_rate = sample_rate * 2;

    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");

    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample

    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    Ok(out)
}

/// Giải mã tệp RIFF/WAVE PCM 16-bit mono.
pub fn parse_wav_pcm16_mono(bytes: &[u8]) -> Result<WavAudio, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("không phải tệp RIFF/WAVE hợp lệ".to_string());
    }

    let mut offset = 12usize;
    let mut sample_rate: Option<u32> = None;
    let mut data_slice: Option<&[u8]> = None;

    while offset + 8 <= bytes.len() {
        let chunk_id = &bytes[offset..offset + 4];
        let chunk_len = u32::from_le_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]) as usize;
        let body_start = offset + 8;
        let body_end = body_start
            .checked_add(chunk_len)
            .ok_or_else(|| "chunk WAV tràn độ dài".to_string())?;
        if body_end > bytes.len() {
            return Err("chunk WAV bị cụt".to_string());
        }
        let body = &bytes[body_start..body_end];

        if chunk_id == b"fmt " {
            if body.len() < 16 {
                return Err("fmt chunk WAV quá ngắn".to_string());
            }
            let audio_format = u16::from_le_bytes([body[0], body[1]]);
            let channels = u16::from_le_bytes([body[2], body[3]]);
            let rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
            let bits_per_sample = u16::from_le_bytes([body[14], body[15]]);
            if audio_format != 1 || channels != 1 || bits_per_sample != 16 || rate == 0 {
                return Err(format!(
                    "WAV phải là PCM16 mono rate>0 (thực tế fmt={audio_format}, ch={channels}, bits={bits_per_sample}, rate={rate})"
                ));
            }
            sample_rate = Some(rate);
        } else if chunk_id == b"data" {
            data_slice = Some(body);
        }

        // RIFF pad byte khi chunk_len lẻ
        offset = body_end + (chunk_len % 2);
    }

    let rate = sample_rate.ok_or_else(|| "thiếu fmt chunk trong WAV".to_string())?;
    let data = data_slice.ok_or_else(|| "thiếu data chunk trong WAV".to_string())?;
    if data.is_empty() || !data.len().is_multiple_of(2) {
        return Err("data chunk WAV rỗng hoặc số byte lẻ".to_string());
    }
    let samples = data
        .chunks_exact(2)
        .map(|c| i16::from_le_bytes([c[0], c[1]]))
        .collect();
    Ok(WavAudio {
        sample_rate: rate,
        samples,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn round_trip_encode_va_parse_wav() {
        let synth = synthesize_demo_reply_wav();
        assert_eq!(synth.sample_rate, 24_000);
        assert_eq!(synth.samples.len(), 28_800);

        let bytes = encode_wav_pcm16_mono(synth.sample_rate, &synth.samples).unwrap();
        let parsed = parse_wav_pcm16_mono(&bytes).unwrap();
        assert_eq!(parsed, synth);
    }

    #[test]
    fn tep_sample_reply_wav_tren_dia_hop_le() {
        let wav_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("testdata")
            .join("sample_reply.wav");
        let synth = synthesize_demo_reply_wav();

        if std::env::var("LIVA_BL_REGEN_FIXTURES").as_deref() == Ok("1") {
            let raw = encode_wav_pcm16_mono(synth.sample_rate, &synth.samples).unwrap();
            std::fs::write(&wav_path, raw).expect("ghi sample_reply.wav");
        }

        let bytes = std::fs::read(&wav_path)
            .unwrap_or_else(|e| panic!("thiếu {}: {e}", wav_path.display()));
        let parsed = parse_wav_pcm16_mono(&bytes).expect("parse sample_reply.wav");
        assert_eq!(parsed.sample_rate, 24_000);
        assert_eq!(parsed.samples.len(), 28_800);
        assert_eq!(parsed, synth);
    }

    #[test]
    fn tu_choi_wav_khong_hop_le() {
        assert!(parse_wav_pcm16_mono(b"NOTWAV").is_err());

        let mut stereo = encode_wav_pcm16_mono(16_000, &[1, 2]).unwrap();
        stereo[22] = 2; // channels = 2
        assert!(parse_wav_pcm16_mono(&stereo).is_err());
    }
}
