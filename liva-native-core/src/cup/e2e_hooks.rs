#![cfg(feature = "test-voice-hooks")]

//! Hook giọng nói giả định cho bài chạy E2E cục bộ (`scripts/e2e-cup-local.mjs`).
//!
//! CHỈ được biên dịch khi bật feature không mặc định `test-voice-hooks` và CHỈ kích hoạt
//! khi biến môi trường `LIVA_CUP_TEST_VOICE_HOOKS` = `1`/`true`. Không bao giờ tồn tại
//! trong build mặc định hoặc release (`QD-M23-B6b` mục 2).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::webrtc::pipeline::{TestTtsAudio, TestVoiceHooks};
use crate::webrtc::session::TestVadHook;
use crate::webrtc::vad::VadEvent;

const ENV_ENABLE_HOOKS: &str = "LIVA_CUP_TEST_VOICE_HOOKS";
const ENV_TTS_DELAY_MS: &str = "LIVA_CUP_TEST_TTS_DELAY_MS";
const DEFAULT_TTS_DELAY_MS: u64 = 150;
const MAX_TTS_DELAY_MS: u64 = 2_000;

static PROCESS_T0: OnceLock<Instant> = OnceLock::new();

fn parse_truthy_value(val: Option<&str>) -> bool {
    let Some(val) = val else {
        return false;
    };
    matches!(
        val.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn emit_e2e_event(payload: serde_json::Value) {
    let ts_ms = PROCESS_T0.get_or_init(Instant::now).elapsed().as_millis() as u64;
    let mut obj = match payload {
        serde_json::Value::Object(m) => m,
        other => {
            let mut m = serde_json::Map::new();
            m.insert("value".to_string(), other);
            m
        }
    };
    obj.insert("ts_ms".to_string(), json!(ts_ms));
    eprintln!("[CUP_E2E_EVENT] {}", serde_json::Value::Object(obj));
}

fn compute_rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
    (sum_sq / samples.len() as f64).sqrt() as f32
}

fn build_e2e_vad_hook() -> TestVadHook {
    let chunk_count = Arc::new(AtomicU64::new(0));
    let logged_speech_rms = Arc::new(AtomicBool::new(false));
    let in_speech = Arc::new(AtomicBool::new(false));
    let speech_chunks = Arc::new(AtomicU32::new(0));
    let silence_chunks = Arc::new(AtomicU32::new(0));
    let sustained_emitted = Arc::new(AtomicBool::new(false));

    Arc::new(move |samples: &[f32]| {
        let rms = compute_rms(samples);
        let chunk = chunk_count.fetch_add(1, Ordering::SeqCst) + 1;

        if chunk == 1 || (rms >= 0.05 && !logged_speech_rms.swap(true, Ordering::SeqCst)) {
            emit_e2e_event(json!({
                "event": "mic_in_received",
                "chunk": chunk,
                "rms": (rms * 10_000.0).round() / 10_000.0,
                "samples": samples.len(),
            }));
        }

        if rms >= 0.06 {
            silence_chunks.store(0, Ordering::SeqCst);
            let n_speech = speech_chunks.fetch_add(1, Ordering::SeqCst) + 1;
            let mut events = Vec::new();
            if !in_speech.swap(true, Ordering::SeqCst) {
                sustained_emitted.store(false, Ordering::SeqCst);
                emit_e2e_event(json!({
                    "event": "vad_speech_start",
                    "chunk": chunk,
                    "rms": (rms * 10_000.0).round() / 10_000.0,
                }));
                events.push((VadEvent::SpeechStart, 0.99));
            }
            if n_speech >= 4 && !sustained_emitted.swap(true, Ordering::SeqCst) {
                emit_e2e_event(json!({
                    "event": "vad_speech_sustained",
                    "chunk": chunk,
                    "speech_chunks": n_speech,
                    "rms": (rms * 10_000.0).round() / 10_000.0,
                }));
                events.push((VadEvent::SpeechSustained { speech_frames: 8 }, 0.99));
            }
            events
        } else if rms < 0.025 {
            if in_speech.load(Ordering::SeqCst) {
                let sil = silence_chunks.fetch_add(1, Ordering::SeqCst) + 1;
                if sil >= 3 {
                    in_speech.store(false, Ordering::SeqCst);
                    speech_chunks.store(0, Ordering::SeqCst);
                    silence_chunks.store(0, Ordering::SeqCst);
                    sustained_emitted.store(false, Ordering::SeqCst);
                    emit_e2e_event(json!({
                        "event": "vad_speech_end",
                        "chunk": chunk,
                    }));
                    return vec![(VadEvent::SpeechEnd, 0.99)];
                }
            }
            Vec::new()
        } else {
            Vec::new()
        }
    })
}

/// Tạo [`TestVoiceHooks`] từ cặp giá trị cấu hình thô (dùng lại bởi [`maybe_from_env`] và unit test).
fn build_from_values(
    enable_val: Option<&str>,
    tts_delay_val: Option<&str>,
) -> Option<TestVoiceHooks> {
    if !parse_truthy_value(enable_val) {
        return None;
    }

    let tts_delay_ms = tts_delay_val
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_TTS_DELAY_MS)
        .min(MAX_TTS_DELAY_MS);

    let stt_turn = Arc::new(AtomicU32::new(0));
    let llm_turn = Arc::new(AtomicU32::new(0));

    Some(TestVoiceHooks {
        vad: Some(build_e2e_vad_hook()),
        stt: Some(Arc::new(move |audio: &[f32]| {
            let turn = stt_turn.fetch_add(1, Ordering::SeqCst) + 1;
            emit_e2e_event(json!({
                "event": "stt_done",
                "turn": turn,
                "samples": audio.len(),
            }));
            let transcript = if turn == 1 {
                "xin chào lyra".to_string()
            } else {
                "kể chuyện dài giúp mình".to_string()
            };
            Ok(Some(transcript))
        })),
        llm: Some(Arc::new(move |_prompt: &str| {
            let turn = llm_turn.fetch_add(1, Ordering::SeqCst) + 1;
            emit_e2e_event(json!({
                "event": "llm_done",
                "turn": turn,
            }));
            if turn == 1 {
                Ok(vec![
                    "Xin chào bạn, mình là Lyra trong cốc đây.".to_string(),
                ])
            } else {
                Ok((1..=12)
                    .map(|idx| format!("Mệnh đề số {idx} của câu chuyện dài."))
                    .collect())
            }
        })),
        tts: Some(Arc::new(move |text: &str| {
            emit_e2e_event(json!({
                "event": "tts_done",
                "chars": text.len(),
            }));
            Ok(TestTtsAudio {
                samples: vec![0.20; 3_600],
                sample_rate: 24_000,
                phonemes: Some("maoi".to_string()),
            })
        })),
        on_ack_playing: Some(Arc::new(move |epoch, seq_id, accepted, heard| {
            emit_e2e_event(json!({
                "event": "ack_playing",
                "turn_epoch": epoch,
                "seq_id": seq_id,
                "accepted": accepted,
                "heard_reply": heard,
            }));
        })),
        tts_chunk_delay: (tts_delay_ms > 0).then(|| Duration::from_millis(tts_delay_ms)),
        wake_gate_factory: None,
        on_wake_detected: None,
    })
}

/// Tạo [`TestVoiceHooks`] khi `LIVA_CUP_TEST_VOICE_HOOKS` được bật cho E2E cục bộ.
pub(crate) fn maybe_from_env() -> Option<TestVoiceHooks> {
    let enable_val = std::env::var(ENV_ENABLE_HOOKS).ok();
    let delay_val = std::env::var(ENV_TTS_DELAY_MS).ok();
    build_from_values(enable_val.as_deref(), delay_val.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_rms_handles_empty_silent_and_signal_slices() {
        assert_eq!(compute_rms(&[]), 0.0);
        assert_eq!(compute_rms(&[0.0, 0.0, 0.0]), 0.0);
        let rms = compute_rms(&[0.5, -0.5, 0.5, -0.5]);
        assert!((rms - 0.5).abs() < 1e-5, "rms={rms}");
    }

    #[test]
    fn build_from_values_is_disabled_when_unset_or_zero_and_clamps_delay() {
        assert!(build_from_values(None, None).is_none());
        assert!(build_from_values(Some("0"), None).is_none());
        assert!(build_from_values(Some("false"), Some("100")).is_none());
        let hooks = build_from_values(Some("1"), Some("999999")).expect("enabled");
        assert_eq!(
            hooks.tts_chunk_delay,
            Some(Duration::from_millis(MAX_TTS_DELAY_MS))
        );
        // Sanity check default env state is disabled unless caller exported LIVA_CUP_TEST_VOICE_HOOKS=1
        if std::env::var_os(ENV_ENABLE_HOOKS).is_none() {
            assert!(maybe_from_env().is_none());
        }
    }
}
