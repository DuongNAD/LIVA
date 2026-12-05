//! CLI khảo sát hiệu năng & round-trip cho VieNeu-TTS v3 Turbo.
//!
//! Chế độ tổng hợp (mặc định):
//!   cargo run --release --bin vieneu_probe
//!   cargo run --release --bin vieneu_probe -- "câu 1" "câu 2"
//!
//! Chế độ round-trip MOSS + enrollment probe (`U17b`):
//!   cargo run --release --bin vieneu_probe -- --roundtrip-wav in.wav [--model-dir dir] [--out out.wav] [--enroll-check]

use std::path::{Path, PathBuf};
use std::time::Instant;

use liva_native_core::tts::vieneu::VieNeuVoice;
use liva_native_core::tts::vieneu::enroll::{
    denoise_audio_with_onnx, extract_speaker_embedding, read_wav_file, roundtrip_moss_wav,
    write_wav_pcm16,
};

fn resolve_dir(override_dir: Option<&str>) -> PathBuf {
    if let Some(dir) = override_dir {
        return PathBuf::from(dir);
    }
    let rel =
        std::env::var("LIVA_VIENEU_MODEL_DIR").unwrap_or_else(|_| "models/vieneu".to_string());
    for prefix in ["", "..", "../.."] {
        let p = PathBuf::from(prefix).join(&rel);
        if p.join("config.json").exists() {
            return p;
        }
    }
    PathBuf::from(rel)
}

fn run_roundtrip_cli(args: &[String]) -> i32 {
    let mut wav_in: Option<String> = None;
    let mut wav_out = "m30_roundtrip_out.wav".to_string();
    let mut model_override: Option<String> = None;
    let mut enroll_check = false;

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--roundtrip-wav" => {
                i += 1;
                wav_in = args.get(i).cloned();
            }
            "--out" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    wav_out = v.clone();
                }
            }
            "--model-dir" => {
                i += 1;
                model_override = args.get(i).cloned();
            }
            "--enroll-check" => enroll_check = true,
            other => {
                eprintln!("Unknown flag in --roundtrip-wav mode: {other}");
                return 2;
            }
        }
        i += 1;
    }

    let Some(in_path) = wav_in else {
        eprintln!("--roundtrip-wav requires an input WAV path");
        return 2;
    };
    let dir = resolve_dir(model_override.as_deref());
    let in_p = Path::new(&in_path);
    let out_p = Path::new(&wav_out);

    match roundtrip_moss_wav(&dir, in_p, out_p, 2) {
        Ok(stats) => {
            println!(
                "ROUNDTRIP OK: in={:.2}s out={:.2}s frames={} (raw_enc={}) encode={:.1}ms decode={:.1}ms rms={:.4} peak={:.4} -> {}",
                stats.input_secs,
                stats.output_secs,
                stats.n_frames,
                stats.raw_encoder_frames,
                stats.encode_ms,
                stats.decode_ms,
                stats.rms,
                stats.peak,
                out_p.display()
            );
        }
        Err(e) => {
            eprintln!("ROUNDTRIP FAILED: {e}");
            return 1;
        }
    }

    if enroll_check {
        let decoded = match read_wav_file(in_p) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("ENROLL READ FAILED: {e}");
                return 1;
            }
        };
        let t_den = Instant::now();
        let clean = match denoise_audio_with_onnx(&dir, &decoded.samples, decoded.sample_rate, 2) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("DENOISER FAILED: {e}");
                return 1;
            }
        };
        let den_ms = t_den.elapsed().as_secs_f32() * 1000.0;
        let t_spk = Instant::now();
        match extract_speaker_embedding(&dir, &clean.samples, clean.sample_rate, 2) {
            Ok(emb) => {
                let spk_ms = t_spk.elapsed().as_secs_f32() * 1000.0;
                let l2: f32 = emb.iter().map(|x| x * x).sum::<f32>().sqrt();
                println!(
                    "ENROLL CHECK OK: denoise={:.1}ms speaker_enc={:.1}ms emb_dim={} l2_norm={:.4} first4={:?}",
                    den_ms,
                    spk_ms,
                    emb.len(),
                    l2,
                    &emb[..4.min(emb.len())]
                );
            }
            Err(e) => {
                eprintln!("SPEAKER ENCODER FAILED: {e}");
                return 1;
            }
        }
    }

    0
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--roundtrip-wav") {
        std::process::exit(run_roundtrip_cli(&args));
    }

    if std::env::var("LIVA_VIENEU_SEED").is_err() {
        unsafe { std::env::set_var("LIVA_VIENEU_SEED", "42") };
    }

    let dir = resolve_dir(None);
    println!("Loading VieNeu-TTS from {:?} ...", dir);
    let voice = std::env::var("LIVA_VIENEU_VOICE").ok();
    let t0 = Instant::now();
    let mut engine = match VieNeuVoice::load(&dir, voice.as_deref()) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("FAILED to load VieNeu: {}", e);
            std::process::exit(1);
        }
    };
    println!(
        "Loaded voice '{}' in {:.2}s (sample_rate {} Hz)",
        engine.voice_name(),
        t0.elapsed().as_secs_f32(),
        engine.sample_rate()
    );

    let default_cases = vec![
        (
            "vi".to_string(),
            "docs/99-luu-tru/bao-cao-lich-su/vieneu_poc_samples/rust_out_vi.wav".to_string(),
            "Xin chào, tôi là LIVA, trợ lý ảo của bạn. Hôm nay tôi có thể giúp gì cho bạn?"
                .to_string(),
        ),
        (
            "en_codeswitch".to_string(),
            "docs/99-luu-tru/bao-cao-lich-su/vieneu_poc_samples/rust_out_en_codeswitch.wav"
                .to_string(),
            "Được rồi, tôi sẽ mở file report của bạn và chạy build ngay bây giờ.".to_string(),
        ),
    ];
    let cases: Vec<(String, String, String)> = if args.is_empty() {
        default_cases
    } else {
        args.iter()
            .enumerate()
            .map(|(i, text)| {
                (
                    format!("arg{i}"),
                    format!(
                        "docs/99-luu-tru/bao-cao-lich-su/vieneu_poc_samples/rust_out_arg{i}.wav"
                    ),
                    text.clone(),
                )
            })
            .collect()
    };

    let sr = engine.sample_rate();
    for (tag, out, text) in cases {
        let t = Instant::now();
        match engine.synthesize(&text) {
            Ok((samples, _phonemes)) => {
                let dur = samples.len() as f32 / sr as f32;
                let wall = t.elapsed().as_secs_f32();
                let rtf = if dur > 0.0 { wall / dur } else { f32::NAN };
                match write_wav_pcm16(Path::new(&out), &samples, sr) {
                    Ok(()) => println!(
                        "[{}] {} ky tu, {} samples, {:.2}s audio, {:.2}s wall, RTF {:.3} -> {}",
                        tag,
                        text.chars().count(),
                        samples.len(),
                        dur,
                        wall,
                        rtf,
                        out
                    ),
                    Err(e) => eprintln!("[{}] write wav failed: {}", tag, e),
                }
            }
            Err(e) => eprintln!("[{}] synth failed: {}", tag, e),
        }
    }
    println!("Done.");
}
