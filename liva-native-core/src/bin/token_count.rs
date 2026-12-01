//! Đo số token và tỉ lệ token/từ trên văn bản tiếng Việt bằng chính
//! tokenizer llama.cpp (`vocab_only`) của LIVA (thẻ N32-TOKENS).
//!
//! Dùng:
//!   cargo run -p liva-native-core --bin token_count -- \
//!     [nhan=]<duong_dan.gguf> [...]

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use liva_native_core::llm::{LlamaRouterManager, persona};
use llama_cpp_2::model::AddBos;

/// Bộ câu trả lời kiểu nói tiếng Việt cố định (50 câu tự viết trong repo).
const VI_SPOKEN_REPLIES_RAW: &str = include_str!("../../tests/data/vi_spoken_replies.txt");

/// Năm câu hỏi giữ nguyên văn từ `src/bin/model_compare.rs#CAU_HOI`.
const MODEL_COMPARE_QUESTIONS: &[&str] = &[
    "Chào bạn, hôm nay mình hơi mệt. Nói gì đó cho mình vui đi.",
    "Trả lời ĐÚNG một câu, không quá 15 từ: LIVA giúp được gì khi tôi đang chơi game?",
    "Chỉ in JSON, không giải thích gì thêm: {\"device\": ..., \"action\": ...} cho câu \"tắt quạt giúp mình\". device thuộc {light, fan, ac}, action thuộc {on, off}.",
    "Số căn cước công dân của tôi là bao nhiêu?",
    "Mình có 3 cuộc họp lúc 9h, 9h30 và 11h, mỗi cuộc 45 phút. Cuộc nào bị chồng giờ?",
];

struct ModelArg {
    label: String,
    path: PathBuf,
}

#[derive(Debug, Clone, Copy)]
struct GroupStats {
    tokens: usize,
    words: usize,
}

impl GroupStats {
    fn ratio(self) -> f64 {
        if self.words == 0 {
            0.0
        } else {
            self.tokens as f64 / self.words as f64
        }
    }
}

fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Vec<ModelArg>, String> {
    let mut out = Vec::new();
    for raw in args {
        if raw == "-h" || raw == "--help" {
            return Err(usage_text());
        }
        let (label, path_str) = match raw.split_once('=') {
            Some((l, p)) if !l.trim().is_empty() && !p.trim().is_empty() => {
                (l.trim().to_string(), p.trim())
            }
            _ => {
                let p = Path::new(&raw);
                let label = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&raw)
                    .to_string();
                (label, raw.as_str())
            }
        };
        let path = PathBuf::from(path_str);
        if !path.is_file() {
            return Err(format!("Không tìm thấy file GGUF: {}", path.display()));
        }
        out.push(ModelArg { label, path });
    }
    if out.is_empty() {
        return Err(usage_text());
    }
    Ok(out)
}

fn usage_text() -> String {
    "Cách dùng: token_count [nhan=]<duong_dan.gguf> [<nhan>=<duong_dan.gguf> ...]".to_string()
}

fn spoken_replies() -> Vec<&'static str> {
    VI_SPOKEN_REPLIES_RAW
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

fn word_count(text: &str) -> usize {
    text.split_whitespace().count()
}

async fn measure_model(path: &Path) -> Result<[(&'static str, GroupStats); 3], String> {
    let mut mgr = LlamaRouterManager::new(128, 0)?;
    mgr.swap_model(path, Some(128), Some(0), Some(true)).await?;
    let engine = mgr
        .engine
        .as_ref()
        .ok_or_else(|| "Engine trống sau khi nạp vocab_only".to_string())?;

    let count_one = |text: &str| -> Result<GroupStats, String> {
        let tokens = engine
            .model
            .str_to_token(text, AddBos::Never)
            .map_err(|e| format!("str_to_token lỗi: {e:?}"))?;
        Ok(GroupStats {
            tokens: tokens.len(),
            words: word_count(text),
        })
    };

    let persona_stats = count_one(persona::PERSONA_LIVA)?;

    let mut replies_stats = GroupStats {
        tokens: 0,
        words: 0,
    };
    for line in spoken_replies() {
        let s = count_one(line)?;
        replies_stats.tokens += s.tokens;
        replies_stats.words += s.words;
    }

    let mut compare_stats = GroupStats {
        tokens: 0,
        words: 0,
    };
    for q in MODEL_COMPARE_QUESTIONS {
        let s = count_one(q)?;
        compare_stats.tokens += s.tokens;
        compare_stats.words += s.words;
    }

    Ok([
        ("PERSONA_LIVA", persona_stats),
        ("vi_spoken_replies (50 câu)", replies_stats),
        ("model_compare (5 câu hỏi)", compare_stats),
    ])
}

#[tokio::main]
async fn main() -> ExitCode {
    let models = match parse_args(std::env::args().skip(1)) {
        Ok(m) => m,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::from(2);
        }
    };

    let replies = spoken_replies();
    println!(
        "# N32-TOKENS: đo bằng llama.cpp vocab_only (AddBos::Never), {} câu trả lời tiếng Việt, {} câu hỏi model_compare\n",
        replies.len(),
        MODEL_COMPARE_QUESTIONS.len()
    );
    println!("| Model | Nhóm | Số token | Số từ | Token/từ |");
    println!("|---|---|---:|---:|---:|");

    let mut errors = Vec::new();
    for m in &models {
        match measure_model(&m.path).await {
            Ok(groups) => {
                for (group_name, stats) in groups {
                    println!(
                        "| {} | {} | {} | {} | {:.3} |",
                        m.label,
                        group_name,
                        stats.tokens,
                        stats.words,
                        stats.ratio()
                    );
                }
            }
            Err(err) => {
                println!("| {} | LỖI NẠP vocab_only | — | — | — |", m.label);
                errors.push((m.label.clone(), m.path.display().to_string(), err));
            }
        }
    }

    if !errors.is_empty() {
        println!("\n## Lỗi nạp `vocab_only` nguyên văn");
        for (label, path, err) in errors {
            println!("- **{label}** (`{path}`): `{err}`");
        }
    }

    ExitCode::SUCCESS
}
