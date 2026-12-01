//! Kiểm tra dữ liệu, CLI và tính nhất quán tokenizer họ Gemma 4 cho `token_count` (N32-TOKENS).

use std::path::{Path, PathBuf};
use std::process::Command;

use liva_native_core::llm::{LlamaRouterManager, persona};
use llama_cpp_2::model::AddBos;

const VI_SPOKEN_REPLIES_RAW: &str = include_str!("../data/vi_spoken_replies.txt");
const MODEL_COMPARE_SRC: &str = include_str!("../../src/bin/model_compare.rs");
const TOKEN_COUNT_SRC: &str = include_str!("../../src/bin/token_count.rs");

const MODEL_COMPARE_QUESTIONS: [&str; 5] = [
    "Chào bạn, hôm nay mình hơi mệt. Nói gì đó cho mình vui đi.",
    "Trả lời ĐÚNG một câu, không quá 15 từ: LIVA giúp được gì khi tôi đang chơi game?",
    "Chỉ in JSON, không giải thích gì thêm: {\"device\": ..., \"action\": ...} cho câu \"tắt quạt giúp mình\". device thuộc {light, fan, ac}, action thuộc {on, off}.",
    "Số căn cước công dân của tôi là bao nhiêu?",
    "Mình có 3 cuộc họp lúc 9h, 9h30 và 11h, mỗi cuộc 45 phút. Cuộc nào bị chồng giờ?",
];

fn find_existing_path(env_key: &str, candidates: &[PathBuf]) -> Option<PathBuf> {
    if let Ok(val) = std::env::var(env_key) {
        let p = PathBuf::from(val.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    candidates.iter().find(|p| p.is_file()).cloned()
}

fn default_gemma4_candidates() -> (Vec<PathBuf>, Vec<PathBuf>) {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut a = Vec::new();
    let mut b = Vec::new();
    if let Some(h) = home {
        a.push(h.join("liva-data/llm/gemma-4-E4B-it-qat-GGUF/gemma-4-E4B-it-qat-UD-Q4_K_XL.gguf"));
        a.push(h.join("liva-data/candidates/gemma-4-E4B-it-qat-UD-Q4_K_XL.gguf"));
        b.push(h.join("liva-data/candidates/gemma-4-E2B-it-qat-UD-Q4_K_XL.gguf"));
    }
    (a, b)
}

#[test]
fn vi_spoken_replies_has_at_least_50_non_empty_vietnamese_lines() {
    let lines: Vec<&str> = VI_SPOKEN_REPLIES_RAW
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    assert!(
        lines.len() >= 50,
        "cần ít nhất 50 câu trả lời, hiện có {}",
        lines.len()
    );
    for (idx, line) in lines.iter().enumerate() {
        assert!(
            line.split_whitespace().count() > 0,
            "dòng {} rỗng sau tách khoảng trắng",
            idx + 1
        );
    }
}

fn collapse_rust_line_continuations(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut chars = src.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && matches!(chars.peek(), Some('\n' | '\r')) {
            while matches!(chars.peek(), Some('\r' | '\n' | ' ' | '\t')) {
                chars.next();
            }
            continue;
        }
        out.push(c);
    }
    out
}

#[test]
fn token_count_questions_match_model_compare_verbatim() {
    let model_compare_norm = collapse_rust_line_continuations(MODEL_COMPARE_SRC);
    let token_count_norm = collapse_rust_line_continuations(TOKEN_COUNT_SRC);
    for q in MODEL_COMPARE_QUESTIONS {
        let escaped = q.replace('\\', "\\\\").replace('"', "\\\"");
        assert!(
            model_compare_norm.contains(&escaped),
            "câu hỏi không khớp model_compare.rs: {q}"
        );
        assert!(
            token_count_norm.contains(&escaped),
            "câu hỏi thiếu trong token_count.rs: {q}"
        );
    }
}

#[test]
fn token_count_cli_rejects_empty_and_missing_file() {
    let bin = env!("CARGO_BIN_EXE_token_count");

    let no_args = Command::new(bin).output().expect("chạy token_count");
    assert!(
        !no_args.status.success(),
        "thiếu tham số phải thoát mã khác 0"
    );

    let missing = Command::new(bin)
        .arg("missing=/nonexistent/path/to/model.gguf")
        .output()
        .expect("chạy token_count với file không tồn tại");
    assert!(
        !missing.status.success(),
        "file GGUF không tồn tại phải thoát mã khác 0"
    );
}

async fn tokenize_all_vocab_only(path: &Path) -> Vec<usize> {
    let mut mgr = LlamaRouterManager::new(128, 0).expect("tạo LlamaRouterManager");
    mgr.swap_model(path, Some(128), Some(0), Some(true))
        .await
        .expect("nạp vocab_only");
    let engine = mgr.engine.as_ref().expect("engine phải có sau swap_model");

    let mut counts = Vec::new();
    counts.push(
        engine
            .model
            .str_to_token(persona::PERSONA_LIVA, AddBos::Never)
            .expect("tokenize PERSONA_LIVA")
            .len(),
    );
    for line in VI_SPOKEN_REPLIES_RAW
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        counts.push(
            engine
                .model
                .str_to_token(line, AddBos::Never)
                .expect("tokenize vi_spoken_replies")
                .len(),
        );
    }
    for q in MODEL_COMPARE_QUESTIONS {
        counts.push(
            engine
                .model
                .str_to_token(q, AddBos::Never)
                .expect("tokenize model_compare question")
                .len(),
        );
    }
    counts
}

#[tokio::test]
async fn gemma4_family_gives_identical_token_counts_in_vocab_only() {
    let (cand_a, cand_b) = default_gemma4_candidates();
    let Some(path_a) = find_existing_path("LIVA_TOKEN_COUNT_GEMMA4_A", &cand_a) else {
        eprintln!(
            "skipping gemma4_family_gives_identical_token_counts_in_vocab_only: thiếu GGUF gemma-4-E4B"
        );
        return;
    };
    let Some(path_b) = find_existing_path("LIVA_TOKEN_COUNT_GEMMA4_B", &cand_b) else {
        eprintln!(
            "skipping gemma4_family_gives_identical_token_counts_in_vocab_only: thiếu GGUF gemma-4-E2B"
        );
        return;
    };
    assert_ne!(
        path_a, path_b,
        "hai đường dẫn Gemma 4 phải là hai file khác nhau"
    );

    let counts_a = tokenize_all_vocab_only(&path_a).await;
    let counts_b = tokenize_all_vocab_only(&path_b).await;
    assert_eq!(counts_a.len(), counts_b.len());
    assert_eq!(
        counts_a,
        counts_b,
        "hai GGUF cùng họ Gemma 4 ({} vs {}) phải cho cùng số token trên cùng chuỗi",
        path_a.display(),
        path_b.display()
    );
}
