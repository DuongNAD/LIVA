//! `kv_side_call_probe` — N27 bước (1) với engine thật.
//!
//! Ba kịch bản, mỗi kịch bản bắt đầu bằng `warm_up_prefix(PERSONA_LIVA)`:
//! - A: không lời gọi phụ → một lượt chat;
//! - B: lời gọi phụ bọc trong `with_kv_snapshot` → một lượt chat;
//! - C: lời gọi phụ KHÔNG bọc → một lượt chat (đối chứng: phép đo phải phân biệt được).
//!
//! In `reused_prefix_tokens`, `prompt_tokens`, `prefill_ms` của lượt chat và độ dài persona.
//!
//! Chạy: `cargo run -p liva-native-core --bin kv_side_call_probe -- --model <file.gguf> [--n-ctx 4096]`

use liva_native_core::llm::engine::{LlamaRouterManager, SwapOutcome};
use liva_native_core::llm::persona::PERSONA_LIVA;
use liva_native_core::llm::{ChatMessage, compile_prompt};
use std::path::PathBuf;

const N_CTX_MAC_DINH: usize = 4096;

fn msg(role: &str, content: &str) -> ChatMessage {
    ChatMessage {
        role: role.to_string(),
        content: content.to_string(),
    }
}

fn chat_prompt() -> Result<String, String> {
    compile_prompt(&[
        msg("system", PERSONA_LIVA),
        msg("user", "Chào Lyra, hôm nay trời đẹp quá nhỉ?"),
    ])
}

fn side_prompt() -> Result<String, String> {
    compile_prompt(&[
        msg(
            "system",
            "Bạn là bộ phân loại. Chỉ trả lời một từ: TỐT hoặc XẤU.",
        ),
        msg("user", "Câu: Tôi rất vui vì được gặp bạn."),
    ])
}

/// Sinh tối đa `max` mảnh rồi dừng bằng callback.
fn sinh(
    mgr: &mut LlamaRouterManager,
    prompt: &str,
    max: usize,
) -> Result<liva_native_core::llm::engine::CompletionOutput, String> {
    let mut n = 0usize;
    mgr.generate_completion(prompt, 0.0, 1.0, |_| {
        n += 1;
        n < max
    })
}

fn arg_value<'a>(args: &'a [String], flag: &str) -> Option<&'a String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let model = PathBuf::from(arg_value(&args, "--model").ok_or("thiếu --model")?);
    let n_ctx = match arg_value(&args, "--n-ctx") {
        Some(v) => v
            .parse::<usize>()
            .map_err(|e| format!("--n-ctx sai: {e}"))?,
        None => N_CTX_MAC_DINH,
    };
    let mut mgr = LlamaRouterManager::new(n_ctx, 0)?;
    let ngl = liva_native_core::boot::gpu_layers_mac_dinh();
    match mgr.swap_model_blocking(&model, Some(n_ctx), Some(ngl), Some(false))? {
        SwapOutcome::Target => {}
        SwapOutcome::RolledBack(l) => return Err(format!("nạp model lỗi: {l}")),
    }
    let chat = chat_prompt()?;
    let side = side_prompt()?;

    for scenario in [
        "A_khong_goi_phu",
        "B_goi_phu_co_snapshot",
        "C_goi_phu_khong_snapshot",
    ] {
        let persona = mgr.warm_up_prefix(PERSONA_LIVA)?;
        let warm_after = mgr.warm_up_token_count;
        let side_info = match scenario {
            "B_goi_phu_co_snapshot" => {
                let o = mgr.with_kv_snapshot(|m| sinh(m, &side, 6))?;
                Some((o.prompt_tokens, o.reused_prefix_tokens))
            }
            "C_goi_phu_khong_snapshot" => {
                let o = sinh(&mut mgr, &side, 6)?;
                Some((o.prompt_tokens, o.reused_prefix_tokens))
            }
            _ => None,
        };
        let last_len_before_chat = mgr.last_tokens.len();
        let t = std::time::Instant::now();
        let o = sinh(&mut mgr, &chat, 8)?;
        let wall_ms = t.elapsed().as_millis();
        println!(
            "{}",
            serde_json::json!({
                "scenario": scenario,
                "persona_tokens": persona,
                "warm_up_token_count_after_warmup": warm_after,
                "side_call": side_info.map(|(p, r)| serde_json::json!({"prompt_tokens": p, "reused_prefix_tokens": r})),
                "last_tokens_len_before_chat": last_len_before_chat,
                "chat_prompt_tokens": o.prompt_tokens,
                "chat_reused_prefix_tokens": o.reused_prefix_tokens,
                "chat_prefill_ms": o.prefill_ms,
                "chat_wall_ms": wall_ms,
                "reused_ge_persona": o.reused_prefix_tokens >= persona,
            })
        );
    }
    Ok(())
}
