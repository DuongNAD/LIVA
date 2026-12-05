//! `voice_turn_replay` — phát lại danh sách file WAV 16 kHz qua [`VoiceCoordinator`]
//! để đo trọn lượt thoại (C8 `VC4B-REPLAY`) và đánh giá đánh thức (C12 `LYRA-WAKE-REPLAY`)
//! bằng đúng đường production mà không cần micro thật hay cửa sổ Tauri.
//!
//! - `--mode turn`: nạp model router đã cấu hình, giữ MỘT [`VoiceCoordinator`] xuyên suốt
//!   các clip để `turn_epoch` tăng đơn điệu (1, 2, ...), cắt WAV thành khung 32 ms (512 mẫu)
//!   cùng khoảng lặng đầu/cuối vào `ingest_mic_chunk`, và xuất log `tracing` (đủ 4 mốc
//!   `Voice turn milestone`) ra stderr để đưa thẳng vào `scripts/voice-turn-latency.mjs`.
//! - `--mode wake`: không nạp LLM, gọi `evaluate_wake_probe` cho từng clip WAV với
//!   `LIVA_WAKE_MODE` / `LIVA_WAKE_PHRASES` từ môi trường, xuất JSON thống kê trúng/nhầm
//!   và bản chép nguyên văn từ STT.

use liva_native_core::boot;
use liva_native_core::webrtc::pipeline::PipelineState;
use liva_native_core::{VoiceCoordinator, VoiceIpcEvent};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tracing::{info, warn};
use tracing_subscriber::prelude::*;

const EXPECTED_SAMPLE_RATE: u32 = 16_000;
const CHUNK_SAMPLES: usize = 512; // 32 ms @ 16 kHz

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReplayMode {
    Turn,
    Wake,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Args {
    mode: ReplayMode,
    manifest: Option<PathBuf>,
    wavs: Vec<PathBuf>,
    limit: Option<usize>,
    lang: Option<String>,
    lead_silence_ms: u64,
    silence_ms: u64,
    turn_timeout_secs: u64,
    output: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
struct ManifestRow {
    audio: String,
    #[serde(default, alias = "transcription")]
    transcript: Option<String>,
    #[serde(default)]
    expected_wake: Option<bool>,
    #[serde(default)]
    label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ClipSpec {
    audio: PathBuf,
    reference: Option<String>,
    expected_wake: Option<bool>,
    label: Option<String>,
}

#[derive(Debug, Serialize)]
struct TurnClipOutcome {
    index: usize,
    audio: String,
    duration_secs: f64,
    triggered_pipeline: bool,
    completed: bool,
    timed_out: bool,
    elapsed_ms: u64,
    speaker_frames: usize,
    final_state: String,
}

#[derive(Debug, Serialize)]
struct TurnReplayReport {
    mode: &'static str,
    clips_total: usize,
    clips_triggered: usize,
    clips_completed: usize,
    clips_timed_out: usize,
    outcomes: Vec<TurnClipOutcome>,
}

#[derive(Debug, Serialize)]
struct WakeClipOutcome {
    index: usize,
    audio: String,
    label: Option<String>,
    reference: Option<String>,
    duration_secs: f64,
    expected_wake: Option<bool>,
    matched: bool,
    tier: String,
    score: Option<f32>,
    transcript: String,
    elapsed_ms: u64,
}

#[derive(Debug, Serialize)]
struct WakeReplaySummary {
    mode: &'static str,
    wake_mode_env: String,
    wake_phrases_env: String,
    clips_total: usize,
    matched_total: usize,
    positives_expected: usize,
    true_positives: usize,
    false_negatives: usize,
    negatives_expected: usize,
    false_positives: usize,
    true_negatives: usize,
    outcomes: Vec<WakeClipOutcome>,
}

fn usage() -> &'static str {
    "Cách dùng:\n  voice_turn_replay --mode <turn|wake> (--manifest <file.jsonl> | --wav <file.wav>...) [tùy chọn]\n\nTùy chọn:\n  --mode <turn|wake>         Chế độ chạy: turn (C8 VAD->STT->LLM->TTS) hoặc wake (C12 WakeGate)\n  --manifest <path.jsonl>    File JSONL chứa {\"audio\":\"...\", \"transcript\"?:..., \"expected_wake\"?:bool}\n  --wav <path.wav>           Đường dẫn WAV 16 kHz mono/stereo (có thể lặp nhiều lần)\n  --limit <N>                Giới hạn số clip đầu tiên\n  --lang <code>              Đặt ngôn ngữ STT/TTS (vd: vi, en)\n  --lead-silence-ms <ms>     Khoảng lặng dẫn đầu mỗi clip ở mode turn (mặc định 160)\n  --silence-ms <ms>          Khoảng lặng cuối mỗi clip ở mode turn (mặc định 1500)\n  --turn-timeout-secs <s >   Giới hạn đợi mỗi lượt ở mode turn (mặc định 120)\n  --output <path.json>       Ghi báo cáo JSON ra file\n  -h, --help                 In hướng dẫn rồi thoát 0\n"
}

fn parse_args_from<I, S>(iter: I) -> Result<Option<Args>, String>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let raw: Vec<String> = iter.into_iter().map(Into::into).collect();
    if raw.iter().any(|a| a == "-h" || a == "--help") {
        return Ok(None);
    }

    let mut mode: Option<ReplayMode> = None;
    let mut manifest: Option<PathBuf> = None;
    let mut wavs: Vec<PathBuf> = Vec::new();
    let mut limit: Option<usize> = None;
    let mut lang: Option<String> = None;
    let mut lead_silence_ms: u64 = 160;
    let mut silence_ms: u64 = 1500;
    let mut turn_timeout_secs: u64 = 120;
    let mut output: Option<PathBuf> = None;

    let mut i = 0usize;
    while i < raw.len() {
        let flag = raw[i].as_str();
        let next_val = |idx: &mut usize, name: &str| -> Result<String, String> {
            *idx += 1;
            raw.get(*idx)
                .cloned()
                .ok_or_else(|| format!("Thiếu giá trị cho {name}"))
        };
        match flag {
            "--mode" => {
                let v = next_val(&mut i, "--mode")?;
                mode = Some(match v.as_str() {
                    "turn" => ReplayMode::Turn,
                    "wake" => ReplayMode::Wake,
                    other => {
                        return Err(format!(
                            "Giá trị --mode không hợp lệ: '{other}' (chỉ nhận 'turn' hoặc 'wake')"
                        ));
                    }
                });
            }
            "--manifest" => manifest = Some(PathBuf::from(next_val(&mut i, "--manifest")?)),
            "--wav" => wavs.push(PathBuf::from(next_val(&mut i, "--wav")?)),
            "--limit" => {
                let v = next_val(&mut i, "--limit")?;
                let parsed = v
                    .parse::<usize>()
                    .map_err(|e| format!("--limit không phải số nguyên dương: {e}"))?;
                if parsed == 0 {
                    return Err("--limit phải >= 1".to_string());
                }
                limit = Some(parsed);
            }
            "--lang" => lang = Some(next_val(&mut i, "--lang")?),
            "--lead-silence-ms" => {
                let v = next_val(&mut i, "--lead-silence-ms")?;
                lead_silence_ms = v
                    .parse::<u64>()
                    .map_err(|e| format!("--lead-silence-ms không hợp lệ: {e}"))?;
            }
            "--silence-ms" => {
                let v = next_val(&mut i, "--silence-ms")?;
                silence_ms = v
                    .parse::<u64>()
                    .map_err(|e| format!("--silence-ms không hợp lệ: {e}"))?;
            }
            "--turn-timeout-secs" => {
                let v = next_val(&mut i, "--turn-timeout-secs")?;
                let parsed = v
                    .parse::<u64>()
                    .map_err(|e| format!("--turn-timeout-secs không hợp lệ: {e}"))?;
                if parsed == 0 {
                    return Err("--turn-timeout-secs phải >= 1".to_string());
                }
                turn_timeout_secs = parsed;
            }
            "--output" => output = Some(PathBuf::from(next_val(&mut i, "--output")?)),
            other => return Err(format!("Tham số không hợp lệ: {other}")),
        }
        i += 1;
    }

    let mode = mode.ok_or_else(|| "Thiếu tham số bắt buộc --mode <turn|wake>".to_string())?;
    if manifest.is_none() && wavs.is_empty() {
        return Err("Cần ít nhất --manifest <file.jsonl> hoặc --wav <file.wav>".to_string());
    }

    Ok(Some(Args {
        mode,
        manifest,
        wavs,
        limit,
        lang,
        lead_silence_ms,
        silence_ms,
        turn_timeout_secs,
        output,
    }))
}

fn load_clips(args: &Args) -> Result<Vec<ClipSpec>, String> {
    let mut clips = Vec::new();
    if let Some(ref manifest_path) = args.manifest {
        let raw = std::fs::read_to_string(manifest_path)
            .map_err(|e| format!("Không đọc được manifest {:?}: {e}", manifest_path))?;
        let base = manifest_path.parent().unwrap_or_else(|| Path::new("."));
        for (line_idx, line) in raw.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let row: ManifestRow = serde_json::from_str(trimmed)
                .map_err(|e| format!("Manifest dòng {} lỗi JSON: {e}", line_idx + 1))?;
            let audio_path = {
                let p = PathBuf::from(&row.audio);
                if p.is_absolute() { p } else { base.join(p) }
            };
            if !audio_path.is_file() {
                return Err(format!(
                    "Manifest dòng {} thiếu file audio {:?}",
                    line_idx + 1,
                    audio_path
                ));
            }
            clips.push(ClipSpec {
                audio: audio_path,
                reference: row.transcript,
                expected_wake: row.expected_wake,
                label: row.label,
            });
            if args.limit.is_some_and(|max| clips.len() >= max) {
                break;
            }
        }
    }

    for wav in &args.wavs {
        if args.limit.is_some_and(|max| clips.len() >= max) {
            break;
        }
        if !wav.is_file() {
            return Err(format!("Không thấy file WAV {:?}", wav));
        }
        clips.push(ClipSpec {
            audio: wav.clone(),
            reference: None,
            expected_wake: None,
            label: None,
        });
    }

    if clips.is_empty() {
        return Err("Danh sách clip rỗng".to_string());
    }
    Ok(clips)
}

/// Đọc WAV RIFF/WAVE chuẩn (PCM 16-bit signed LE hoặc IEEE float 32-bit LE),
/// yêu cầu tần số lấy mẫu 16 kHz. Nếu 2 kênh thì trộn trung bình sang mono.
fn read_wav_16k_mono(path: &Path) -> Result<Vec<f32>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Không đọc được {:?}: {e}", path))?;
    decode_wav_16k_mono(&bytes, path)
}

fn decode_wav_16k_mono(bytes: &[u8], label: &Path) -> Result<Vec<f32>, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(format!("{:?} không phải file RIFF/WAVE hợp lệ", label));
    }

    let mut audio_format: Option<u16> = None;
    let mut channels: Option<u16> = None;
    let mut sample_rate: Option<u32> = None;
    let mut bits_per_sample: Option<u16> = None;
    let mut data_slice: Option<&[u8]> = None;

    let mut cursor = 12usize;
    while cursor + 8 <= bytes.len() {
        let chunk_id = &bytes[cursor..cursor + 4];
        let chunk_len = u32::from_le_bytes(
            bytes[cursor + 4..cursor + 8]
                .try_into()
                .map_err(|_| "Lỗi đọc độ dài chunk WAV")?,
        ) as usize;
        let start = cursor + 8;
        let end = start
            .checked_add(chunk_len)
            .filter(|e| *e <= bytes.len())
            .ok_or_else(|| format!("{:?} có chunk WAV vượt kích thước file", label))?;

        if chunk_id == b"fmt " {
            if chunk_len < 16 {
                return Err(format!("{:?} có fmt chunk quá ngắn ({chunk_len}B)", label));
            }
            audio_format = Some(u16::from_le_bytes([bytes[start], bytes[start + 1]]));
            channels = Some(u16::from_le_bytes([bytes[start + 2], bytes[start + 3]]));
            sample_rate = Some(u32::from_le_bytes([
                bytes[start + 4],
                bytes[start + 5],
                bytes[start + 6],
                bytes[start + 7],
            ]));
            bits_per_sample = Some(u16::from_le_bytes([bytes[start + 14], bytes[start + 15]]));
        } else if chunk_id == b"data" {
            data_slice = Some(&bytes[start..end]);
        }

        // RIFF chunk kích thước lẻ được đệm 1 byte 0.
        cursor = end + (chunk_len & 1);
    }

    let fmt = audio_format.ok_or_else(|| format!("{:?} thiếu fmt chunk", label))?;
    let ch = channels.ok_or_else(|| format!("{:?} thiếu số kênh", label))?;
    let sr = sample_rate.ok_or_else(|| format!("{:?} thiếu sample rate", label))?;
    let bps = bits_per_sample.ok_or_else(|| format!("{:?} thiếu bits_per_sample", label))?;
    let data = data_slice.ok_or_else(|| format!("{:?} thiếu data chunk", label))?;

    if sr != EXPECTED_SAMPLE_RATE {
        return Err(format!(
            "{:?} có sample rate {sr} Hz; yêu cầu {EXPECTED_SAMPLE_RATE} Hz",
            label
        ));
    }
    if ch == 0 || ch > 2 {
        return Err(format!(
            "{:?} có {ch} kênh; chỉ hỗ trợ mono (1) hoặc stereo (2)",
            label
        ));
    }

    let interleaved: Vec<f32> = match (fmt, bps) {
        (1, 16) => {
            if !data.len().is_multiple_of(2) {
                return Err(format!("{:?} có độ dài PCM16 lẻ", label));
            }
            data.chunks_exact(2)
                .map(|c| f32::from(i16::from_le_bytes([c[0], c[1]])) / 32768.0)
                .collect()
        }
        (3, 32) => {
            if !data.len().is_multiple_of(4) {
                return Err(format!(
                    "{:?} có độ dài float32 không chia hết cho 4",
                    label
                ));
            }
            data.chunks_exact(4)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect()
        }
        _ => {
            return Err(format!(
                "{:?} dùng định dạng không hỗ trợ (format={fmt}, bits={bps}; chỉ hỗ trợ PCM16 hoặc IEEE float32)",
                label
            ));
        }
    };

    let mono: Vec<f32> = if ch == 1 {
        interleaved
    } else {
        interleaved
            .chunks_exact(2)
            .map(|pair| 0.5 * (pair[0] + pair[1]))
            .collect()
    };

    if mono.is_empty() {
        return Err(format!("{:?} có 0 mẫu âm thanh", label));
    }
    Ok(mono)
}

fn format_pipeline_state(s: PipelineState) -> &'static str {
    match s {
        PipelineState::Idle => "Idle",
        PipelineState::VadStart => "VadStart",
        PipelineState::VadEnd => "VadEnd",
        PipelineState::SttProcessing => "SttProcessing",
        PipelineState::LlmGenerating => "LlmGenerating",
        PipelineState::TtsSpeaking => "TtsSpeaking",
        PipelineState::Interrupted => "Interrupted",
    }
}

async fn run_turn_mode(args: &Args, clips: &[ClipSpec]) -> Result<String, String> {
    let boot_out =
        boot::build_app_state().map_err(|e| format!("boot::build_app_state lỗi: {e}"))?;
    let _audio_stream = boot_out.audio_stream;
    let state = boot_out.state;

    if let Some(ref lang) = args.lang {
        state.stt.lock().await.set_language(lang)?;
        if let Some(ref mut tts_mgr) = *state.tts.lock().await {
            tts_mgr.set_language(lang);
        }
    }

    info!("voice_turn_replay: đang nạp model LLM router...");
    liva_native_core::load_configured_router_model(state.clone(), false).await;

    // Giữ MỘT VoiceCoordinator duy nhất để turn_epoch tăng đơn điệu (1, 2, ...),
    // khớp hoàn toàn với scripts/voice-turn-latency.mjs.
    let speaker_frames_counter = Arc::new(AtomicUsize::new(0));
    let sink_counter = Arc::clone(&speaker_frames_counter);
    let coordinator = VoiceCoordinator::with_event_sink(
        state.clone(),
        "voice-turn-replay".to_string(),
        Arc::new(move |evt| {
            if let VoiceIpcEvent::Speaker { .. } = evt {
                sink_counter.fetch_add(1, Ordering::Relaxed);
            }
        }),
    )
    .await;

    let lead_chunks = ((args.lead_silence_ms * u64::from(EXPECTED_SAMPLE_RATE)) / 1000)
        .div_ceil(CHUNK_SAMPLES as u64) as usize;
    let tail_chunks = ((args.silence_ms * u64::from(EXPECTED_SAMPLE_RATE)) / 1000)
        .div_ceil(CHUNK_SAMPLES as u64) as usize;
    let silence_chunk = vec![0.0f32; CHUNK_SAMPLES];

    let mut seq_id = 0u32;
    let mut outcomes = Vec::with_capacity(clips.len());
    let mut clips_triggered = 0usize;
    let mut clips_completed = 0usize;
    let mut clips_timed_out = 0usize;

    for (idx, clip) in clips.iter().enumerate() {
        let samples = read_wav_16k_mono(&clip.audio)?;
        let duration_secs = samples.len() as f64 / f64::from(EXPECTED_SAMPLE_RATE);
        let frames_before = speaker_frames_counter.load(Ordering::Relaxed);
        let clip_started = Instant::now();

        info!(
            clip_index = idx,
            audio = %clip.audio.display(),
            duration_secs = format_args!("{duration_secs:.2}"),
            "voice_turn_replay: bắt đầu phát lại clip"
        );

        let mut saw_non_idle = false;

        for _ in 0..lead_chunks {
            coordinator
                .ingest_mic_chunk(seq_id, silence_chunk.clone())
                .await?;
            seq_id = seq_id.wrapping_add(1);
            if coordinator.state() != PipelineState::Idle {
                saw_non_idle = true;
            }
        }

        for chunk in samples.chunks(CHUNK_SAMPLES) {
            let mut buf = chunk.to_vec();
            if buf.len() < CHUNK_SAMPLES {
                buf.resize(CHUNK_SAMPLES, 0.0);
            }
            coordinator.ingest_mic_chunk(seq_id, buf).await?;
            seq_id = seq_id.wrapping_add(1);
            if coordinator.state() != PipelineState::Idle {
                saw_non_idle = true;
            }
        }

        for _ in 0..tail_chunks {
            let st = coordinator.state();
            if matches!(
                st,
                PipelineState::VadEnd
                    | PipelineState::SttProcessing
                    | PipelineState::LlmGenerating
                    | PipelineState::TtsSpeaking
            ) {
                saw_non_idle = true;
                break;
            }
            coordinator
                .ingest_mic_chunk(seq_id, silence_chunk.clone())
                .await?;
            seq_id = seq_id.wrapping_add(1);
            let after = coordinator.state();
            if after != PipelineState::Idle {
                saw_non_idle = true;
                if !matches!(after, PipelineState::VadStart) {
                    break;
                }
            }
        }

        // Chờ tối đa 3 giây để pipeline rời Idle nếu VAD/SmartTurn kích ở cuối đuôi lặng.
        let trigger_deadline = Instant::now() + Duration::from_secs(3);
        while !saw_non_idle && Instant::now() < trigger_deadline {
            if coordinator.state() != PipelineState::Idle {
                saw_non_idle = true;
                break;
            }
            if speaker_frames_counter.load(Ordering::Relaxed) > frames_before {
                saw_non_idle = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        let mut timed_out = false;
        let turn_deadline = Instant::now() + Duration::from_secs(args.turn_timeout_secs);
        if saw_non_idle {
            clips_triggered += 1;
            while coordinator.state() != PipelineState::Idle {
                if Instant::now() >= turn_deadline {
                    timed_out = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        } else {
            warn!(
                clip_index = idx,
                audio = %clip.audio.display(),
                "voice_turn_replay: clip không kích hoạt lượt thoại (VAD/WakeGate không mở)"
            );
        }

        let frames_delta = speaker_frames_counter
            .load(Ordering::Relaxed)
            .saturating_sub(frames_before);
        let final_state = coordinator.state();
        let completed = saw_non_idle && !timed_out && frames_delta > 0;
        if completed {
            clips_completed += 1;
        }
        if timed_out {
            clips_timed_out += 1;
            let _ = coordinator.interrupt();
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let _ = coordinator.reset_dsp();
        tokio::time::sleep(Duration::from_millis(50)).await;

        outcomes.push(TurnClipOutcome {
            index: idx,
            audio: clip.audio.display().to_string(),
            duration_secs,
            triggered_pipeline: saw_non_idle,
            completed,
            timed_out,
            elapsed_ms: clip_started.elapsed().as_millis() as u64,
            speaker_frames: frames_delta,
            final_state: format_pipeline_state(final_state).to_string(),
        });
    }

    let report = TurnReplayReport {
        mode: "turn",
        clips_total: clips.len(),
        clips_triggered,
        clips_completed,
        clips_timed_out,
        outcomes,
    };
    serde_json::to_string_pretty(&report).map_err(|e| format!("Lỗi tuần tự hóa JSON: {e}"))
}

async fn run_wake_mode(args: &Args, clips: &[ClipSpec]) -> Result<String, String> {
    let boot_out =
        boot::build_app_state().map_err(|e| format!("boot::build_app_state lỗi: {e}"))?;
    let _audio_stream = boot_out.audio_stream;
    let state = boot_out.state;

    if let Some(ref lang) = args.lang {
        state.stt.lock().await.set_language(lang)?;
    }

    let coordinator = VoiceCoordinator::new(state, "wake-replay".to_string()).await;

    let mut outcomes = Vec::with_capacity(clips.len());
    let mut matched_total = 0usize;
    let mut positives_expected = 0usize;
    let mut true_positives = 0usize;
    let mut false_negatives = 0usize;
    let mut negatives_expected = 0usize;
    let mut false_positives = 0usize;
    let mut true_negatives = 0usize;

    for (idx, clip) in clips.iter().enumerate() {
        let samples = read_wav_16k_mono(&clip.audio)?;
        let duration_secs = samples.len() as f64 / f64::from(EXPECTED_SAMPLE_RATE);
        let started = Instant::now();
        let resp = coordinator.evaluate_wake_probe(idx as u32, samples).await?;
        let elapsed_ms = started.elapsed().as_millis() as u64;

        if resp.matched {
            matched_total += 1;
        }
        match clip.expected_wake {
            Some(true) => {
                positives_expected += 1;
                if resp.matched {
                    true_positives += 1;
                } else {
                    false_negatives += 1;
                }
            }
            Some(false) => {
                negatives_expected += 1;
                if resp.matched {
                    false_positives += 1;
                } else {
                    true_negatives += 1;
                }
            }
            None => {}
        }

        outcomes.push(WakeClipOutcome {
            index: idx,
            audio: clip.audio.display().to_string(),
            label: clip.label.clone(),
            reference: clip.reference.clone(),
            duration_secs,
            expected_wake: clip.expected_wake,
            matched: resp.matched,
            tier: resp.tier,
            score: resp.score,
            transcript: resp.transcript,
            elapsed_ms,
        });
    }

    let summary = WakeReplaySummary {
        mode: "wake",
        wake_mode_env: std::env::var("LIVA_WAKE_MODE").unwrap_or_default(),
        wake_phrases_env: std::env::var("LIVA_WAKE_PHRASES").unwrap_or_default(),
        clips_total: clips.len(),
        matched_total,
        positives_expected,
        true_positives,
        false_negatives,
        negatives_expected,
        false_positives,
        true_negatives,
        outcomes,
    };
    serde_json::to_string_pretty(&summary).map_err(|e| format!("Lỗi tuần tự hóa JSON: {e}"))
}

fn main() {
    let args = match parse_args_from(std::env::args().skip(1)) {
        Ok(Some(a)) => a,
        Ok(None) => {
            print!("{}", usage());
            std::process::exit(0);
        }
        Err(msg) => {
            eprintln!("voice_turn_replay: {msg}\n\n{}", usage());
            std::process::exit(2);
        }
    };

    let clips = match load_clips(&args) {
        Ok(c) => c,
        Err(msg) => {
            eprintln!("voice_turn_replay: {msg}");
            std::process::exit(1);
        }
    };

    let subscriber = tracing_subscriber::registry()
        .with(liva_native_core::tracing_env_filter())
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(std::io::stderr),
        );
    let _ = tracing::subscriber::set_global_default(subscriber);

    // Windows chỉ cấp 1 MiB stack cho luồng `main`, trong khi khởi tạo AEC3/DSP
    // bên trong `VoiceCoordinator` cần khung stack lớn hơn (gây `0xC00000FD`
    // STATUS_STACK_OVERFLOW nếu gọi thẳng `rt.block_on` trên luồng `main`).
    const WORKER_STACK_BYTES: usize = 8 * 1024 * 1024;
    let args_for_thread = args.clone();
    let json_out = std::thread::Builder::new()
        .name("voice-turn-replay".to_string())
        .stack_size(WORKER_STACK_BYTES)
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .thread_stack_size(WORKER_STACK_BYTES)
                .enable_all()
                .build()
                .expect("Không dựng được Tokio runtime");
            rt.block_on(async {
                match args_for_thread.mode {
                    ReplayMode::Turn => run_turn_mode(&args_for_thread, &clips).await,
                    ReplayMode::Wake => run_wake_mode(&args_for_thread, &clips).await,
                }
            })
        })
        .expect("Không tạo được luồng voice-turn-replay với stack 8 MiB")
        .join()
        .unwrap_or_else(|_| Err("Luồng voice-turn-replay panic".to_string()));

    match json_out {
        Ok(text) => {
            if let Some(ref out_path) = args.output {
                if let Some(parent) = out_path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    let _ = std::fs::create_dir_all(parent);
                }
                if let Err(e) = std::fs::write(out_path, format!("{text}\n")) {
                    eprintln!("voice_turn_replay: không ghi được {:?}: {e}", out_path);
                    std::process::exit(1);
                }
            }
            println!("{text}");
        }
        Err(msg) => {
            eprintln!("voice_turn_replay: {msg}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_pcm16_wav(sample_rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
        let data_bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let byte_rate = sample_rate * u32::from(channels) * 2;
        let block_align = channels * 2;
        let riff_size = 36u32 + data_bytes.len() as u32;
        let mut out = Vec::with_capacity(44 + data_bytes.len());
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&riff_size.to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        out.extend_from_slice(&byte_rate.to_le_bytes());
        out.extend_from_slice(&block_align.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&data_bytes);
        out
    }

    #[test]
    fn parse_args_help_and_required_flags() {
        assert_eq!(parse_args_from(["--help"]).unwrap(), None);
        assert!(parse_args_from(["--wav", "a.wav"]).is_err());
        assert!(parse_args_from(["--mode", "invalid", "--wav", "a.wav"]).is_err());
        assert!(parse_args_from(["--mode", "turn"]).is_err());
        assert!(parse_args_from(["--mode", "turn", "--wav", "a.wav", "--limit", "0"]).is_err());

        let parsed = parse_args_from([
            "--mode",
            "wake",
            "--manifest",
            "m.jsonl",
            "--limit",
            "10",
            "--lang",
            "vi",
        ])
        .unwrap()
        .unwrap();
        assert_eq!(parsed.mode, ReplayMode::Wake);
        assert_eq!(parsed.manifest, Some(PathBuf::from("m.jsonl")));
        assert_eq!(parsed.limit, Some(10));
        assert_eq!(parsed.lang.as_deref(), Some("vi"));
    }

    #[test]
    fn decode_wav_accepts_16k_mono_and_stereo() {
        let wav_mono = build_pcm16_wav(16_000, 1, &[0, 16384, -16384]);
        let decoded = decode_wav_16k_mono(&wav_mono, Path::new("mono.wav")).unwrap();
        assert_eq!(decoded.len(), 3);
        assert!((decoded[1] - 0.5).abs() < 1e-4);
        assert!((decoded[2] + 0.5).abs() < 1e-4);

        let wav_stereo = build_pcm16_wav(16_000, 2, &[16384, 0, -16384, -16384]);
        let decoded_st = decode_wav_16k_mono(&wav_stereo, Path::new("stereo.wav")).unwrap();
        assert_eq!(decoded_st.len(), 2);
        assert!((decoded_st[0] - 0.25).abs() < 1e-4);
        assert!((decoded_st[1] + 0.5).abs() < 1e-4);
    }

    #[test]
    fn decode_wav_rejects_wrong_rate_and_corrupt_header() {
        let wrong_sr = build_pcm16_wav(44_100, 1, &[0, 100]);
        let err_sr = decode_wav_16k_mono(&wrong_sr, Path::new("44k.wav")).unwrap_err();
        assert!(err_sr.contains("44100"), "unexpected error: {err_sr}");

        let bad_hdr = b"NOT_A_WAV_FILE_AT_ALL";
        let err_hdr = decode_wav_16k_mono(bad_hdr, Path::new("bad.wav")).unwrap_err();
        assert!(err_hdr.contains("RIFF/WAVE"), "unexpected error: {err_hdr}");
    }
}
