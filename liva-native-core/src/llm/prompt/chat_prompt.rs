//! Dựng các lát prompt của đường chat gõ chữ, tách khỏi
//! `handle_chat_completion_scoped` để test được không cần model.
//!
//! Thiết kế A (`docs/04-ke-hoach/02-de-xuat-harness-va-prompt.md` §3.3): phần
//! đứng trước lịch sử (persona, và lược đồ tool nếu bật) phải ổn định giữa các
//! lượt để KV-cache dùng lại được; ký ức đổi theo từng câu hỏi nên đi vào lượt
//! người dùng MỚI NHẤT, SAU câu hỏi, trong một khối có thẻ bao.

use super::dynamic_prompt::{PromptSelection, PromptSlice, SlicePriority};
use super::profile_block::{USER_PROFILE_CLOSE, USER_PROFILE_OPEN};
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

/// Trần số KÝ TỰ của một kết quả công cụ khi CHÈN vào lịch sử (N26, R1-4).
/// Đã chốt sau khi đo thực nghiệm ở K7 (`gemma-4-E4B` tokenizer `vocab_only`, `n_ctx = 4096`,
/// `PERSONA_LIVA = 568` token, 101 lần gọi thật `NativeMcpServer`: 46 ghi chú vault, 31 tài liệu
/// `docs/`, 18 truy vấn `search_vault`, 6 công cụ có cấu trúc):
/// - Toàn bộ công cụ ngắn/có cấu trúc (`7–165` ký tự, `44` token) và `52,2%` ghi chú vault giữ nguyên văn;
/// - Tải tối đa mỗi kết quả bị chặn ở `p90 = 620` / `max = 687` token (`15,1%–16,8%` của `n_ctx = 4096`),
///   đủ chỗ cho 3 lượt công cụ liên tiếp cộng persona + ký ức + câu trả lời trong `4096` token
///   (ở `2000` ký tự `max = 895` token làm 3 lượt vượt `4096`; ở `3000` ký tự `max = 1365` làm 2 lượt vượt).
pub const MAX_TOOL_RESULT_CHARS: usize = 1500;

/// Trần (số ký tự) mà kết quả công cụ CŨ bị rút xuống khi `trim_messages` cắt bậc (N26, R1-4).
/// Đã chốt sau khi đo thực nghiệm ở K7 (`gemma-4-E4B` tokenizer `vocab_only`):
/// `300` ký tự chiếm `p50 = 142` / `p90 = 154` / `max = 172` token (`3,8%–4,2%` của `n_ctx = 4096`),
/// giữ đủ tiêu đề/đường dẫn/mở đầu kết quả cũ mà 5 kết quả cũ còn lại trong cửa sổ cắt bậc vẫn
/// nằm dưới `860` token (`21%` của `n_ctx`). Chỉ dùng ở lần cắt bậc, không bao giờ giữa hai lượt.
pub const TRIMMED_TOOL_RESULT_CHARS: usize = 300;

/// Dấu nối vào cuối nội dung đã bị cắt.
pub const TOOL_RESULT_TRUNCATED_MARK: &str = "[…đã cắt bớt kết quả công cụ]";

/// Cắt `text` còn tối đa `max_chars` ký tự (đúng ranh giới UTF-8) và nối dấu
/// đã cắt nếu có cắt. Nội dung không dài hơn trần thì trả nguyên văn.
pub fn cap_tool_result_to(text: &str, max_chars: usize) -> String {
    let kept = truncate_chars(text, max_chars);
    if kept.len() == text.len() {
        return text.to_string();
    }
    format!("{kept}\n{TOOL_RESULT_TRUNCATED_MARK}")
}

/// Áp `MAX_TOOL_RESULT_CHARS` lúc chèn kết quả công cụ vào lịch sử.
pub fn cap_tool_result(text: &str) -> String {
    cap_tool_result_to(text, MAX_TOOL_RESULT_CHARS)
}

/// Vô hiệu hoá thẻ mở/đóng của khối ký ức và khối hồ sơ (không phân biệt hoa thường) bằng
/// cách thay `<` đầu thẻ thành `&lt;` — cùng cách `persona::sanitize_untrusted`.
pub(crate) fn neutralize_block_tags(text: &str) -> String {
    let mut out = text.to_string();
    for tag in [
        RECALLED_MEMORY_CLOSE,
        RECALLED_MEMORY_OPEN,
        USER_PROFILE_CLOSE,
        USER_PROFILE_OPEN,
    ] {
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
    let mut capped = truncate_chars(&safe, MAX_RECALLED_MEMORY_CHARS);
    if capped.len() < safe.len() {
        // Có cắt: lùi về ranh giới dòng (mục) gần nhất để không cắt giữa một sự thật.
        // Nếu phần giữ lại không có dòng nào (một mục dài duy nhất) thì giữ cắt cứng.
        let at_boundary = safe[capped.len()..].starts_with('\n');
        if !at_boundary && let Some(pos) = capped.rfind('\n') {
            capped = &capped[..pos];
        }
    }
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
    build_chat_prompt_slices_with_profile(
        raw_messages,
        latest_user_idx,
        memories,
        tools_schema,
        None,
    )
}

/// Dựng lát prompt cho một lượt chat kèm khối hồ sơ người dùng `p2_user_profile` (`seq = 2`).
///
/// - Khối `p2_user_profile` nằm ở phần hệ thống cố định ngay sau `p0_core_persona` (`seq = 0`)
///   và `p1_active_tool_schemas` (`seq = 1`), TRƯỚC lịch sử `turn_0..turn_{k-1}` (`seq = 11..`):
///   khi hồ sơ không đổi, toàn bộ tiền tố `[p0 + p1 + p2_user_profile + lịch sử]` khớp 100%
///   từng byte để KV-cache tái sử dụng trọn vẹn.
/// - Tách ngân sách hoàn toàn khỏi `MAX_RECALLED_MEMORY_CHARS = 1500` của `<recalled_memory>`.
/// - Giữ hàm [`build_chat_prompt_slices`] tương thích ngược cho mọi nơi gọi chưa truyền hồ sơ (`chờ #41`).
pub fn build_chat_prompt_slices_with_profile(
    raw_messages: Vec<ChatMessage>,
    latest_user_idx: usize,
    memories: Option<&str>,
    tools_schema: Option<String>,
    user_profile: Option<&str>,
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

    if let Some(profile) = user_profile
        && !profile.trim().is_empty()
    {
        slices.push(PromptSlice::new(
            "p2_user_profile",
            SlicePriority::P1_BaseCapabilities,
            2,
            ChatMessage {
                role: "system".to_string(),
                content: profile.to_string(),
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

    #[test]
    fn khoi_ky_uc_cat_o_ranh_gioi_muc_khong_cat_giua_su_that() {
        let head = "- [Tri thức] A quan_he B";
        let long = "€".repeat(MAX_RECALLED_MEMORY_CHARS);
        let block = recalled_memory_block(&format!("{head}\n{head}\n- {long}"));
        assert!(block.contains(head));
        assert!(!block.contains('€'), "mục dài phải bị bỏ nguyên mục");
    }
}
