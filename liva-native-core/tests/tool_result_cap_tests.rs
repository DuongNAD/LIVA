//! N26: trần độ dài kết quả công cụ lúc chèn; chỉ dọn kết quả cũ lúc cắt bậc.

use liva_native_core::agent::state::{max_history_messages, trim_messages};
use liva_native_core::llm::ChatMessage;
use liva_native_core::llm::prompt::chat_prompt::{
    MAX_TOOL_RESULT_CHARS, TOOL_RESULT_TRUNCATED_MARK, TRIMMED_TOOL_RESULT_CHARS, cap_tool_result,
};
use liva_native_core::llm::prompt::compile_gemma_prompt;
use serde_json::{Value, json};

#[test]
fn ket_qua_dai_bi_cat_dung_ranh_gioi_utf8_kem_dau() {
    let long = "ệ€".repeat(MAX_TOOL_RESULT_CHARS);
    let out = cap_tool_result(&long);
    assert!(out.ends_with(TOOL_RESULT_TRUNCATED_MARK));
    let body = out.strip_suffix(TOOL_RESULT_TRUNCATED_MARK).unwrap();
    assert_eq!(
        body.trim_end_matches('\n').chars().count(),
        MAX_TOOL_RESULT_CHARS
    );
}

#[test]
fn ket_qua_ngan_giu_nguyen_van() {
    let s = "€".repeat(MAX_TOOL_RESULT_CHARS);
    assert_eq!(cap_tool_result(&s), s);
}

fn to_prompt(messages: &[Value]) -> String {
    let msgs: Vec<ChatMessage> = messages
        .iter()
        .map(|m| ChatMessage {
            role: m["role"].as_str().unwrap().to_string(),
            content: m["content"].as_str().unwrap().to_string(),
        })
        .collect();
    compile_gemma_prompt(&msgs).unwrap()
}

#[test]
fn khong_cat_bac_thi_prompt_luot_n_cong_1_bat_dau_bang_tron_luot_n() {
    let mut h = vec![
        json!({"role": "system", "content": "PERSONA"}),
        json!({"role": "user", "content": "thời tiết?"}),
        json!({"role": "tool", "content": cap_tool_result(&"x".repeat(5000))}),
    ];
    trim_messages(&mut h);
    let prompt_n = to_prompt(&h);
    h.push(json!({"role": "assistant", "content": "nắng"}));
    h.push(json!({"role": "user", "content": "còn mai?"}));
    trim_messages(&mut h);
    let prompt_n1 = to_prompt(&h);
    assert!(prompt_n1.starts_with(&prompt_n));
}

#[test]
fn ket_qua_cu_chi_bi_rut_khi_cat_bac() {
    let cap = max_history_messages();
    let mut h = vec![json!({"role": "system", "content": "PERSONA"})];
    // Tool nằm ngay trước hai tin user cuối nên nằm trong đuôi được giữ lại.
    for i in 0..=cap {
        h.push(json!({"role": "user", "content": format!("u{i}")}));
        if i == cap - 2 {
            h.push(json!({"role": "tool", "content": "y".repeat(MAX_TOOL_RESULT_CHARS)}));
        }
    }
    trim_messages(&mut h);
    let tool = h
        .iter()
        .find(|m| m["role"] == "tool")
        .expect("tool còn trong đuôi");
    let c = tool["content"].as_str().unwrap();
    assert!(c.ends_with(TOOL_RESULT_TRUNCATED_MARK));
    assert!(c.chars().count() < TRIMMED_TOOL_RESULT_CHARS + 50);
}
