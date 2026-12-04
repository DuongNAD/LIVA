//! `smart_turn_eval` — đo `SmartTurnClassifier::predict` (bản Rust của Lyra)
//! trên tập kiểm công khai Smart Turn v3.2 lọc theo `language = vie` (N34 / R5-1).
//!
//! Đầu vào là file JSONL do bước trích cục bộ ngoài repo tạo ra (`QD-DATA`):
//!   `{"id":"...","wav":"wav/....wav","language":"vie","endpoint_bool":true,"synthetic":true,...}`
//! Mỗi tệp WAV là 16 kHz mono (PCM 16-bit hoặc IEEE float 32-bit).
//!
//! Cách dùng:
//!   smart_turn_eval --manifest <path.jsonl> [--model <path.onnx>] [--json <out.json>] [--limit <n>]

use liva_native_core::webrtc::turn_shadow::{SmartTurnClassifier, resolve_model_path};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

/// Ngưỡng quét cố định theo nghiệm thu N34: 0,50 tới 0,95 bước 0,05.
const THRESHOLDS: [f32; 10] = [0.50, 0.55, 0.60, 0.65, 0.70, 0.75, 0.80, 0.85, 0.90, 0.95];

/// Số tham chiếu công bố của Pipecat cho Smart Turn v3.2 CPU trên tiếng Việt
/// (`benchmarks/smart-turn-v3.2-cpu.md`, 1 004 mẫu).
const SOURCE_V32_CPU_VI_ACCURACY_PCT: f64 = 79.38;
const SOURCE_V32_CPU_VI_FP_OVER_TOTAL_PCT: f64 = 8.86;
const SOURCE_V32_CPU_VI_FN_OVER_TOTAL_PCT: f64 = 11.75;

#[derive(Debug, PartialEq, Eq)]
struct Args {
    manifest: PathBuf,
    model: Option<PathBuf>,
    json_out: Option<PathBuf>,
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct ManifestRow {
    id: String,
    wav: String,
    language: String,
    endpoint_bool: bool,
    synthetic: Option<bool>,
    #[serde(default)]
    dataset: Option<String>,
}

#[derive(Debug)]
struct Sample {
    id: String,
    wav_path: PathBuf,
    endpoint_bool: bool,
    synthetic: Option<bool>,
    dataset: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct PredictionRecord {
    id: String,
    endpoint_bool: bool,
    synthetic: Option<bool>,
    dataset: Option<String>,
    probability: f32,
    latency_ms: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
struct ConfusionMetrics {
    threshold: f32,
    total: usize,
    tp: usize,
    tn: usize,
    fp: usize,
    fn_count: usize,
    accuracy_pct: f64,
    /// Tỉ lệ dương tính giả chuẩn: FP / (FP + TN) * 100.
    fpr_cond_pct: f64,
    /// Tỉ lệ âm tính giả chuẩn: FN / (FN + TP) * 100.
    fnr_cond_pct: f64,
    /// Cột "FPR (%)" theo cách tính của bảng Pipecat v3.2: FP / total * 100.
    fp_over_total_pct: f64,
    /// Cột "FNR (%)" theo cách tính của bảng Pipecat v3.2: FN / total * 100.
    fn_over_total_pct: f64,
    precision: f64,
    recall: f64,
    f1: f64,
}

#[derive(Debug, Serialize)]
struct LatencySummary {
    n: usize,
    min_ms: f64,
    p50_ms: f64,
    p95_ms: f64,
    max_ms: f64,
    mean_ms: f64,
}

#[derive(Debug, Serialize)]
struct EvalReport {
    manifest: String,
    model_path: String,
    model_sha256: String,
    sample_count: usize,
    synthetic_true_count: usize,
    synthetic_false_count: usize,
    synthetic_unknown_count: usize,
    source_v32_cpu_vi_accuracy_pct: f64,
    source_v32_cpu_vi_fp_over_total_pct: f64,
    source_v32_cpu_vi_fn_over_total_pct: f64,
    accuracy_delta_pp: f64,
    feature_drift_suspect: bool,
    latency_ms: LatencySummary,
    at_050_all: ConfusionMetrics,
    sweep_all: Vec<ConfusionMetrics>,
    sweep_synthetic_true: Vec<ConfusionMetrics>,
    sweep_synthetic_false: Vec<ConfusionMetrics>,
}

fn parse_args<I>(args: I) -> Result<Args, String>
where
    I: IntoIterator<Item = String>,
{
    let mut iter = args.into_iter();
    let mut manifest: Option<PathBuf> = None;
    let mut model: Option<PathBuf> = None;
    let mut json_out: Option<PathBuf> = None;
    let mut limit: Option<usize> = None;

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--manifest" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "thiếu giá trị sau --manifest".to_string())?;
                manifest = Some(PathBuf::from(val));
            }
            "--model" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "thiếu giá trị sau --model".to_string())?;
                model = Some(PathBuf::from(val));
            }
            "--json" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "thiếu giá trị sau --json".to_string())?;
                json_out = Some(PathBuf::from(val));
            }
            "--limit" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "thiếu giá trị sau --limit".to_string())?;
                let parsed: usize = val
                    .parse()
                    .map_err(|e| format!("--limit không hợp lệ ({val}): {e}"))?;
                if parsed == 0 {
                    return Err("--limit phải lớn hơn 0".to_string());
                }
                limit = Some(parsed);
            }
            "-h" | "--help" => {
                return Err(
                    "Dùng: smart_turn_eval --manifest <path.jsonl> [--model <path.onnx>] [--json <out.json>] [--limit <n>]"
                        .to_string(),
                );
            }
            other => {
                return Err(format!("tham số không nhận ra: {other}"));
            }
        }
    }

    let manifest = manifest.ok_or_else(|| "thiếu tham số bắt buộc --manifest".to_string())?;
    Ok(Args {
        manifest,
        model,
        json_out,
        limit,
    })
}

fn read_manifest(path: &Path, limit: Option<usize>) -> Result<Vec<Sample>, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("không đọc được manifest {:?}: {e}", path))?;
    let base = path.parent().unwrap_or_else(|| Path::new("."));
    let mut samples = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let row: ManifestRow = serde_json::from_str(line)
            .map_err(|e| format!("manifest dòng {} không hợp lệ: {e}", idx + 1))?;
        if row.language != "vie" {
            continue;
        }
        let wav_path = base.join(&row.wav);
        if !wav_path.is_file() {
            return Err(format!(
                "manifest dòng {} thiếu tệp âm thanh {:?}",
                idx + 1,
                wav_path
            ));
        }
        samples.push(Sample {
            id: row.id,
            wav_path,
            endpoint_bool: row.endpoint_bool,
            synthetic: row.synthetic,
            dataset: row.dataset,
        });
        if let Some(max) = limit
            && samples.len() >= max
        {
            break;
        }
    }
    if samples.is_empty() {
        return Err("manifest không có mẫu language=vie nào".to_string());
    }
    Ok(samples)
}

/// Đọc WAV mono 16 kHz (PCM 16-bit `format=1` hoặc IEEE float 32-bit `format=3`).
fn read_wav_mono_16k(path: &Path) -> Result<Vec<f32>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("không đọc được {:?}: {e}", path))?;
    parse_wav_bytes(&bytes).map_err(|e| format!("{:?}: {e}", path))
}

fn parse_wav_bytes(bytes: &[u8]) -> Result<Vec<f32>, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("không phải RIFF/WAVE".to_string());
    }
    let mut cursor = 12usize;
    let mut fmt_info: Option<(u16, u16, u32, u16)> = None;
    let mut data_slice: Option<&[u8]> = None;

    while cursor + 8 <= bytes.len() {
        let id = &bytes[cursor..cursor + 4];
        let len = u32::from_le_bytes(bytes[cursor + 4..cursor + 8].try_into().unwrap()) as usize;
        let start = cursor + 8;
        let end = start
            .checked_add(len)
            .filter(|&e| e <= bytes.len())
            .ok_or_else(|| "WAV chunk vượt kích thước file".to_string())?;
        if id == b"fmt " {
            if len < 16 {
                return Err("chunk fmt quá ngắn".to_string());
            }
            let audio_format = u16::from_le_bytes(bytes[start..start + 2].try_into().unwrap());
            let channels = u16::from_le_bytes(bytes[start + 2..start + 4].try_into().unwrap());
            let sample_rate = u32::from_le_bytes(bytes[start + 4..start + 8].try_into().unwrap());
            let bits_per_sample =
                u16::from_le_bytes(bytes[start + 14..start + 16].try_into().unwrap());
            fmt_info = Some((audio_format, channels, sample_rate, bits_per_sample));
        } else if id == b"data" {
            data_slice = Some(&bytes[start..end]);
        }
        // RIFF chunks are word-aligned (2-byte padded on odd sizes).
        cursor = end + (len % 2);
    }

    let (audio_format, channels, sample_rate, bits_per_sample) =
        fmt_info.ok_or_else(|| "thiếu chunk fmt".to_string())?;
    let data = data_slice.ok_or_else(|| "thiếu chunk data".to_string())?;
    if channels != 1 {
        return Err(format!("yêu cầu WAV mono (1 kênh), nhận {channels}"));
    }
    if sample_rate != 16_000 {
        return Err(format!("yêu cầu 16000 Hz, nhận {sample_rate} Hz"));
    }

    match (audio_format, bits_per_sample) {
        (1, 16) => {
            if !data.len().is_multiple_of(2) {
                return Err("chunk data PCM16 có độ dài lẻ".to_string());
            }
            Ok(data
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
                .collect())
        }
        (3, 32) => {
            if !data.len().is_multiple_of(4) {
                return Err("chunk data FLOAT32 không chia hết cho 4".to_string());
            }
            Ok(data
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect())
        }
        _ => Err(format!(
            "định dạng WAV chưa hỗ trợ: format={audio_format}, bits={bits_per_sample}"
        )),
    }
}

/// Phân vị nearest-rank (khớp `ttft_bench` và `voice-turn-latency.mjs`).
fn percentile_nearest_rank(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = ((p / 100.0) * sorted.len() as f64).ceil().max(1.0) as usize;
    sorted[rank.min(sorted.len()) - 1]
}

fn summarize_latencies(latencies_ms: &[f64]) -> LatencySummary {
    if latencies_ms.is_empty() {
        return LatencySummary {
            n: 0,
            min_ms: 0.0,
            p50_ms: 0.0,
            p95_ms: 0.0,
            max_ms: 0.0,
            mean_ms: 0.0,
        };
    }
    let mut sorted = latencies_ms.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mean = sorted.iter().sum::<f64>() / sorted.len() as f64;
    LatencySummary {
        n: sorted.len(),
        min_ms: sorted[0],
        p50_ms: percentile_nearest_rank(&sorted, 50.0),
        p95_ms: percentile_nearest_rank(&sorted, 95.0),
        max_ms: sorted[sorted.len() - 1],
        mean_ms: mean,
    }
}

/// Tính ma trận nhầm lẫn và các chỉ số tại ngưỡng `threshold` (`probability > threshold`).
fn compute_metrics(records: &[&PredictionRecord], threshold: f32) -> ConfusionMetrics {
    let mut tp = 0usize;
    let mut tn = 0usize;
    let mut fp = 0usize;
    let mut fn_count = 0usize;

    for r in records {
        let pred = r.probability > threshold;
        match (pred, r.endpoint_bool) {
            (true, true) => tp += 1,
            (false, false) => tn += 1,
            (true, false) => fp += 1,
            (false, true) => fn_count += 1,
        }
    }

    let total = tp + tn + fp + fn_count;
    let pct = |num: usize, den: usize| -> f64 {
        if den == 0 {
            0.0
        } else {
            (num as f64 / den as f64) * 100.0
        }
    };
    let ratio = |num: usize, den: usize| -> f64 {
        if den == 0 {
            0.0
        } else {
            num as f64 / den as f64
        }
    };

    let precision = ratio(tp, tp + fp);
    let recall = ratio(tp, tp + fn_count);
    let f1 = if precision + recall == 0.0 {
        0.0
    } else {
        2.0 * precision * recall / (precision + recall)
    };

    ConfusionMetrics {
        threshold,
        total,
        tp,
        tn,
        fp,
        fn_count,
        accuracy_pct: pct(tp + tn, total),
        fpr_cond_pct: pct(fp, fp + tn),
        fnr_cond_pct: pct(fn_count, fn_count + tp),
        fp_over_total_pct: pct(fp, total),
        fn_over_total_pct: pct(fn_count, total),
        precision,
        recall,
        f1,
    }
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("không đọc được {:?}: {e}", path))?;
    let digest = Sha256::digest(&bytes);
    Ok(hex::encode(digest))
}

fn print_markdown_table(title: &str, rows: &[ConfusionMetrics]) {
    println!("\n### {title}");
    if rows.first().is_some_and(|r| r.total == 0) {
        println!("*(0 mẫu)*");
        return;
    }
    println!(
        "| Ngưỡng p | N | TP | TN | FP | FN | Accuracy (%) | FPR chuẩn FP/(FP+TN) (%) | FNR chuẩn FN/(FN+TP) (%) | FP/N kiểu nguồn (%) | FN/N kiểu nguồn (%) | Precision | Recall | F1 |"
    );
    println!("|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
    for r in rows {
        println!(
            "| {:.2} | {} | {} | {} | {} | {} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {:.3} | {:.3} | {:.3} |",
            r.threshold,
            r.total,
            r.tp,
            r.tn,
            r.fp,
            r.fn_count,
            r.accuracy_pct,
            r.fpr_cond_pct,
            r.fnr_cond_pct,
            r.fp_over_total_pct,
            r.fn_over_total_pct,
            r.precision,
            r.recall,
            r.f1,
        );
    }
}

fn run(args: Args) -> Result<(), String> {
    let model_path = args.model.unwrap_or_else(resolve_model_path);
    if !model_path.is_file() {
        return Err(format!("không thấy model Smart Turn tại {:?}", model_path));
    }
    let model_sha256 = sha256_file(&model_path)?;
    let samples = read_manifest(&args.manifest, args.limit)?;
    let classifier = SmartTurnClassifier::new(&model_path)?;

    let mut records = Vec::with_capacity(samples.len());
    let mut latencies_ms = Vec::with_capacity(samples.len());

    for sample in &samples {
        let pcm = read_wav_mono_16k(&sample.wav_path)?;
        let t0 = Instant::now();
        let verdict = classifier.predict(&pcm)?;
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        latencies_ms.push(elapsed_ms);
        records.push(PredictionRecord {
            id: sample.id.clone(),
            endpoint_bool: sample.endpoint_bool,
            synthetic: sample.synthetic,
            dataset: sample.dataset.clone(),
            probability: verdict.probability,
            latency_ms: elapsed_ms,
        });
    }

    let all_refs: Vec<&PredictionRecord> = records.iter().collect();
    let syn_true_refs: Vec<&PredictionRecord> = records
        .iter()
        .filter(|r| r.synthetic == Some(true))
        .collect();
    let syn_false_refs: Vec<&PredictionRecord> = records
        .iter()
        .filter(|r| r.synthetic == Some(false))
        .collect();
    let syn_unknown_count = records.iter().filter(|r| r.synthetic.is_none()).count();

    let sweep_all: Vec<ConfusionMetrics> = THRESHOLDS
        .iter()
        .map(|&t| compute_metrics(&all_refs, t))
        .collect();
    let sweep_synthetic_true: Vec<ConfusionMetrics> = THRESHOLDS
        .iter()
        .map(|&t| compute_metrics(&syn_true_refs, t))
        .collect();
    let sweep_synthetic_false: Vec<ConfusionMetrics> = THRESHOLDS
        .iter()
        .map(|&t| compute_metrics(&syn_false_refs, t))
        .collect();

    let at_050_all = sweep_all[0];
    let accuracy_delta_pp = at_050_all.accuracy_pct - SOURCE_V32_CPU_VI_ACCURACY_PCT;
    let feature_drift_suspect = accuracy_delta_pp.abs() > 1.0;
    let latency = summarize_latencies(&latencies_ms);

    println!("# N34-SMARTTURN — SmartTurnClassifier::predict (Rust, 1 luồng) trên tập vie v3.2");
    println!(
        "- Model: `{}` (SHA-256 `{}`)",
        model_path.display(),
        model_sha256
    );
    println!(
        "- Manifest: `{}` ({} mẫu `vie`: synthetic=true {}, synthetic=false {}, null {})",
        args.manifest.display(),
        records.len(),
        syn_true_refs.len(),
        syn_false_refs.len(),
        syn_unknown_count
    );
    println!(
        "- Ngưỡng 0.50: Accuracy = {:.2}% (nguồn Pipecat v3.2 CPU: {:.2}%, chênh {:+.2} điểm phần trăm -> {})",
        at_050_all.accuracy_pct,
        SOURCE_V32_CPU_VI_ACCURACY_PCT,
        accuracy_delta_pp,
        if feature_drift_suspect {
            "NGHI VẤN lệch trích đặc trưng (> 1.0 pp)"
        } else {
            "KHỚP NGUỒN (<= 1.0 pp)"
        }
    );
    println!(
        "- Ngưỡng 0.50 FPR/FNR: chuẩn FP/(FP+TN) = {:.2}%, FN/(FN+TP) = {:.2}% | kiểu bảng nguồn FP/N = {:.2}% (nguồn {:.2}%), FN/N = {:.2}% (nguồn {:.2}%)",
        at_050_all.fpr_cond_pct,
        at_050_all.fnr_cond_pct,
        at_050_all.fp_over_total_pct,
        SOURCE_V32_CPU_VI_FP_OVER_TOTAL_PCT,
        at_050_all.fn_over_total_pct,
        SOURCE_V32_CPU_VI_FN_OVER_TOTAL_PCT
    );
    println!(
        "- Thời gian `predict` (1 luồng, gồm log-mel + ONNX): n={}, min={:.2} ms, p50={:.2} ms, p95={:.2} ms, max={:.2} ms, mean={:.2} ms",
        latency.n, latency.min_ms, latency.p50_ms, latency.p95_ms, latency.max_ms, latency.mean_ms
    );

    print_markdown_table("Toàn bộ mẫu `language = vie`", &sweep_all);
    print_markdown_table("Nhóm `synthetic = true`", &sweep_synthetic_true);
    print_markdown_table("Nhóm `synthetic = false`", &sweep_synthetic_false);

    if let Some(json_path) = args.json_out {
        let report = EvalReport {
            manifest: args.manifest.display().to_string(),
            model_path: model_path.display().to_string(),
            model_sha256,
            sample_count: records.len(),
            synthetic_true_count: syn_true_refs.len(),
            synthetic_false_count: syn_false_refs.len(),
            synthetic_unknown_count: syn_unknown_count,
            source_v32_cpu_vi_accuracy_pct: SOURCE_V32_CPU_VI_ACCURACY_PCT,
            source_v32_cpu_vi_fp_over_total_pct: SOURCE_V32_CPU_VI_FP_OVER_TOTAL_PCT,
            source_v32_cpu_vi_fn_over_total_pct: SOURCE_V32_CPU_VI_FN_OVER_TOTAL_PCT,
            accuracy_delta_pp,
            feature_drift_suspect,
            latency_ms: latency,
            at_050_all,
            sweep_all,
            sweep_synthetic_true,
            sweep_synthetic_false,
        };
        let encoded = serde_json::to_string_pretty(&report)
            .map_err(|e| format!("không tuần tự hoá JSON: {e}"))?;
        std::fs::write(&json_path, encoded)
            .map_err(|e| format!("không ghi được {:?}: {e}", json_path))?;
    }

    Ok(())
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("smart_turn_eval: {msg}");
            return ExitCode::from(2);
        }
    };
    if let Err(err) = run(args) {
        eprintln!("smart_turn_eval lỗi: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_wav(
        format_tag: u16,
        sample_rate: u32,
        channels: u16,
        bits: u16,
        payload: &[u8],
    ) -> Vec<u8> {
        let block_align = channels * (bits / 8);
        let byte_rate = sample_rate * u32::from(block_align);
        let riff_size = 4 + 8 + 16 + 8 + payload.len() as u32;
        let mut out = Vec::with_capacity((riff_size + 8) as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&riff_size.to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&format_tag.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        out.extend_from_slice(&byte_rate.to_le_bytes());
        out.extend_from_slice(&block_align.to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn parse_args_rejects_missing_manifest_and_zero_limit() {
        assert!(parse_args(Vec::<String>::new()).is_err());
        assert!(parse_args(["--manifest", "a.jsonl", "--limit", "0"].map(String::from)).is_err());
        let ok = parse_args(
            [
                "--manifest",
                "m.jsonl",
                "--model",
                "st.onnx",
                "--json",
                "out.json",
                "--limit",
                "10",
            ]
            .map(String::from),
        )
        .expect("valid args");
        assert_eq!(ok.manifest, PathBuf::from("m.jsonl"));
        assert_eq!(ok.model, Some(PathBuf::from("st.onnx")));
        assert_eq!(ok.json_out, Some(PathBuf::from("out.json")));
        assert_eq!(ok.limit, Some(10));
    }

    #[test]
    fn parse_wav_reads_pcm16_and_float32_and_rejects_wrong_rate() {
        let mut pcm_bytes = Vec::new();
        pcm_bytes.extend_from_slice(&0i16.to_le_bytes());
        pcm_bytes.extend_from_slice(&16384i16.to_le_bytes());
        let wav16 = build_wav(1, 16_000, 1, 16, &pcm_bytes);
        let samples16 = parse_wav_bytes(&wav16).expect("pcm16 mono 16k");
        assert_eq!(samples16.len(), 2);
        assert!((samples16[0] - 0.0).abs() < 1e-6);
        assert!((samples16[1] - 0.5).abs() < 1e-4);

        let mut f32_bytes = Vec::new();
        f32_bytes.extend_from_slice(&(-0.25f32).to_le_bytes());
        f32_bytes.extend_from_slice(&0.75f32.to_le_bytes());
        let wav32 = build_wav(3, 16_000, 1, 32, &f32_bytes);
        let samples32 = parse_wav_bytes(&wav32).expect("float32 mono 16k");
        assert_eq!(samples32, vec![-0.25, 0.75]);

        let bad_sr = build_wav(1, 8_000, 1, 16, &pcm_bytes);
        assert!(parse_wav_bytes(&bad_sr).is_err());

        let stereo = build_wav(1, 16_000, 2, 16, &pcm_bytes);
        assert!(parse_wav_bytes(&stereo).is_err());
    }

    #[test]
    fn compute_metrics_matches_both_conditional_and_total_rates() {
        // 4 samples: TP=1 (p=0.9, true), FN=1 (p=0.4, true), FP=1 (p=0.6, false), TN=1 (p=0.2, false)
        let recs = [
            PredictionRecord {
                id: "1".into(),
                endpoint_bool: true,
                synthetic: Some(true),
                dataset: None,
                probability: 0.9,
                latency_ms: 10.0,
            },
            PredictionRecord {
                id: "2".into(),
                endpoint_bool: true,
                synthetic: Some(true),
                dataset: None,
                probability: 0.4,
                latency_ms: 20.0,
            },
            PredictionRecord {
                id: "3".into(),
                endpoint_bool: false,
                synthetic: Some(false),
                dataset: None,
                probability: 0.6,
                latency_ms: 30.0,
            },
            PredictionRecord {
                id: "4".into(),
                endpoint_bool: false,
                synthetic: Some(false),
                dataset: None,
                probability: 0.2,
                latency_ms: 40.0,
            },
        ];
        let refs: Vec<&PredictionRecord> = recs.iter().collect();
        let m50 = compute_metrics(&refs, 0.50);
        assert_eq!((m50.tp, m50.tn, m50.fp, m50.fn_count), (1, 1, 1, 1));
        assert!((m50.accuracy_pct - 50.0).abs() < 1e-9);
        assert!((m50.fpr_cond_pct - 50.0).abs() < 1e-9);
        assert!((m50.fnr_cond_pct - 50.0).abs() < 1e-9);
        assert!((m50.fp_over_total_pct - 25.0).abs() < 1e-9);
        assert!((m50.fn_over_total_pct - 25.0).abs() < 1e-9);

        // At 0.70, record 3 (0.6) flips from FP -> TN: FP=0, TN=2, accuracy=75%
        let m70 = compute_metrics(&refs, 0.70);
        assert_eq!((m70.tp, m70.tn, m70.fp, m70.fn_count), (1, 2, 0, 1));
        assert!((m70.accuracy_pct - 75.0).abs() < 1e-9);
        assert!((m70.fpr_cond_pct - 0.0).abs() < 1e-9);
        assert!((m70.fnr_cond_pct - 50.0).abs() < 1e-9);
    }

    #[test]
    fn nearest_rank_percentiles_match_convention() {
        let vals: Vec<f64> = (1..=100).map(|x| x as f64).collect();
        let s = summarize_latencies(&vals);
        assert_eq!(s.n, 100);
        assert_eq!(s.p50_ms, 50.0);
        assert_eq!(s.p95_ms, 95.0);
        assert_eq!(s.min_ms, 1.0);
        assert_eq!(s.max_ms, 100.0);
    }
}
