//! Dựng các lát prompt của đường chat gõ chữ, tách khỏi
//! `handle_chat_completion_scoped` để test được không cần model.
//!
//! Thiết kế A (`docs/04-ke-hoach/02-de-xuat-harness-va-prompt.md` §3.3): phần
//! đứng trước lịch sử (persona, và lược đồ tool nếu bật) phải ổn định giữa các
//! lượt để KV-cache dùng lại được; ký ức đổi theo từng câu hỏi nên đi vào lượt
//! người dùng MỚI NHẤT, SAU câu hỏi, trong một khối có thẻ bao.

use super::dynamic_prompt::{PromptSelection, PromptSlice, SlicePriority};
use super::{ChatMessage, persona};

/// Thẻ mở/đóng của khối ký ức trong lượt người dùng cuối.
pub const RECALLED_MEMORY_OPEN: &str = "<recalled_memory>";
pub const RECALLED_MEMORY_CLOSE: &str = "</recalled_memory>";

/// Trần số KÝ TỰ (không phải byte) của nội dung ký ức trong khối.
/// Chưa đo, chốt sau: cần đo độ dài ký ức thật (RAG top-k mặc định 3) trên máy
/// có model rồi mới cố định con số này.
pub const MAX_RECALLED_MEMORY_CHARS: usize = 1500;

/// Cắt `text` còn tối đa `max_chars` ký tự, luôn đúng ranh giới UTF-8.
pub fn truncate_chars(text: &str, max_chars: usize) -> &str {
    match text.char_indices().nth(max_chars) {
        Some((byte_idx, _)) => &text[..byte_idx],
        None => text,
    }
}

/// Vô hiệu hoá thẻ mở/đóng của khối ký ức (không phân biệt hoa thường) bằng
/// cách thay `<` đầu thẻ thành `&lt;` — cùng cách `persona::sanitize_untrusted`.
fn neutralize_block_tags(text: &str) -> String {
    let mut out = text.to_string();
    for tag in [RECALLED_MEMORY_CLOSE, RECALLED_MEMORY_OPEN] {
        let escaped = tag.replacen('<', "&lt;", 1);
        // `to_ascii_lowercase` giữ nguyên độ dài byte nên chỉ số khớp nhau.
        loop {
            let lower = out.to_ascii_lowercase();
            let Some(pos) = lower.find(tag) else { break };
            out.replace_range(pos..pos + tag.len(), &escaped);
        }
    }
    out
}

/// Khối ký ức: lời dặn hiện có + nội dung đã cắt trần và vô hiệu thẻ, trong thẻ bao.
pub fn recalled_memory_block(memories: &str) -> String {
    let safe = neutralize_block_tags(memories);
    let chars = safe.chars().count();
    if chars > MAX_RECALLED_MEMORY_CHARS {
        tracing::info!(
            "[Memory] Ký ức {chars} ký tự vượt trần {MAX_RECALLED_MEMORY_CHARS}, đã cắt bớt"
        );
    }
    let capped = truncate_chars(&safe, MAX_RECALLED_MEMORY_CHARS);
    format!(
        "{RECALLED_MEMORY_OPEN}\n{}\n{RECALLED_MEMORY_CLOSE}",
        crate::agent::graph::memory_system_message(capped)
    )
}

/// Nội dung lượt người dùng cuối khi có ký ức: câu gốc rồi tới khối ký ức.
/// Khối nằm SAU câu để khi lượt này thành lịch sử (ghi câu gốc), tiền tố KV
/// vẫn trùng tới hết câu người dùng.
pub fn user_turn_with_memory(memories: &str, user_text: &str) -> String {
    format!("{user_text}\n\n{}", recalled_memory_block(memories))
}

/// Đường thoại: gắn khối ký ức vào tin người dùng MỚI NHẤT của `messages`
/// (bản sao dùng để dựng prompt, không phải lịch sử/checkpoint). Trả `false` và
/// không đổi gì nếu không có tin người dùng nào. Tin đó vốn đã là P0 bắt buộc ở
/// `select_chat_messages` nên ngân sách không đổi; phần ký ức vượt trần bị cắt
/// có log, không bị bỏ lặng lẽ.
pub fn inject_memory_into_latest_user(messages: &mut [ChatMessage], memories: &str) -> bool {
    let Some(idx) = messages.iter().rposition(|m| m.role == "user") else {
        return false;
    };
    messages[idx].content = user_turn_with_memory(memories, &messages[idx].content);
    true
}

/// Kết quả dựng: các lát + lựa chọn cho bộ dựng ngân sách.
pub struct ChatPromptSlices {
    pub slices: Vec<PromptSlice>,
    pub selection: PromptSelection,
}

/// Dựng lát prompt cho một lượt chat.
///
/// - `raw_messages`: hội thoại gốc; `latest_user_idx` là chỉ số lượt người dùng cuối.
/// - `memories`: ký ức vừa nhớ lại, nếu có — chỉ chèn vào lượt cuối.
/// - `tools_schema`: lược đồ tool (đã định dạng), chỉ truyền khi tool-calling bật.
///
/// Các tin trong `raw_messages` (lịch sử, checkpoint) giữ nguyên câu gốc.
pub fn build_chat_prompt_slices(
    raw_messages: Vec<ChatMessage>,
    latest_user_idx: usize,
    memories: Option<&str>,
    tools_schema: Option<String>,
) -> ChatPromptSlices {
    let core_persona_content = raw_messages
        .iter()
        .find(|m| m.role == "system")
        .map(|m| m.content.clone())
        .unwrap_or_else(|| persona::PERSONA_LIVA.to_string());

    let mut slices = Vec::new();
    let mut selection = PromptSelection::default();

    slices.push(PromptSlice::new(
        "p0_core_persona",
        SlicePriority::P0_SystemCore,
        0,
        ChatMessage {
            role: "system".to_string(),
            content: core_persona_content,
        },
    ));
    selection.mandatory_ids.push("p0_core_persona".to_string());

    if let Some(content) = tools_schema {
        slices.push(PromptSlice::new(
            "p1_active_tool_schemas",
            SlicePriority::P1_BaseCapabilities,
            1,
            ChatMessage {
                role: "system".to_string(),
                content,
            },
        ));
    }

    let mut current_turn_group = Vec::new();
    let mut seq = 10;
    for (idx, mut msg) in raw_messages.into_iter().enumerate() {
        if msg.role == "system" {
            continue;
        }
        seq += 1;
        let slice_id = format!("turn_{idx}");
        if idx < latest_user_idx {
            if msg.role == "user" && !current_turn_group.is_empty() {
                selection
                    .atomic_groups
                    .push(std::mem::take(&mut current_turn_group));
            }
            current_turn_group.push(slice_id.clone());
            slices.push(PromptSlice::new(
                slice_id,
                SlicePriority::P4_DynamicContext,
                seq,
                msg,
            ));
        } else {
            if !current_turn_group.is_empty() {
                selection
                    .atomic_groups
                    .push(std::mem::take(&mut current_turn_group));
            }
            if idx == latest_user_idx
                && let Some(memories) = memories
            {
                msg.content = user_turn_with_memory(memories, &msg.content);
            }
            selection.mandatory_ids.push(slice_id.clone());
            slices.push(PromptSlice::new(
                slice_id,
                SlicePriority::P0_SystemCore,
                seq,
                msg,
            ));
        }
    }
    if !current_turn_group.is_empty() {
        selection.atomic_groups.push(current_turn_group);
    }

    ChatPromptSlices { slices, selection }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_chars_dung_ranh_gioi_utf8() {
        let s = "ệệệệ";
        assert_eq!(truncate_chars(s, 2), "ệệ");
        assert_eq!(truncate_chars(s, 10), s);
        assert_eq!(truncate_chars(s, 0), "");
    }
}
