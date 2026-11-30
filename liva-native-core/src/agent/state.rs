use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

/// Số tin nhắn tối đa giữ lại trong lịch sử hội thoại, KHÔNG kể tin `system`.
/// Đặt qua `LIVA_MAX_HISTORY_MESSAGES` (mặc định 20 ≈ 10 lượt hỏi–đáp).
///
/// Đây là TRẦN: khi số tin vượt trần, `trim_messages` không cắt xuống đúng
/// `cap` mà cắt theo bậc xuống mốc thấp `cap / 2` (xem `trim_messages`), nhờ
/// đó phần đầu lịch sử đứng yên giữa hai lần cắt và KV-cache được tái dùng.
///
/// Vì sao cần: `compile_prompt` nhét TOÀN BỘ `messages` vào prompt, còn
/// `prune_kv_cache` chỉ chạy trong vòng sinh token chứ không chạy lúc prefill
/// (`llm/engine.rs`). Không cắt thì prompt sẽ vượt `n_ctx` (mặc định 4096) sau
/// vài chục lượt và `decode()` hỏng.
pub fn max_history_messages() -> usize {
    std::env::var("LIVA_MAX_HISTORY_MESSAGES")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(20)
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct AgentState {
    pub messages: Vec<Value>, // Can hold chat messages or tool calls
    pub current_node: String,
    pub context: HashMap<String, Value>,
}

impl AgentState {
    /// Cắt bớt lịch sử tại chỗ: luôn giữ tin `system` đầu tiên (persona) và
    /// cắt theo bậc (có trễ) xuống mốc thấp `cap / 2` khi vượt trần, đồng thời
    /// giữ ranh giới lượt (phần thân bắt đầu bằng tin `user`).
    ///
    /// Gọi ở hai chỗ và cả hai đều cần thiết:
    /// - trước khi dựng prompt (`agent/graph.rs`) — để prompt không vượt `n_ctx`;
    /// - sau khi thêm câu trả lời (`agent/graph.rs`) — để checkpoint ghi xuống
    ///   `agent_checkpoints` không phình vô hạn theo thời gian.
    ///
    /// Đây là chốt chặn theo SỐ TIN NHẮN, không phải theo số token. Guard cứng
    /// theo token nằm ở `LlamaRouterManager::generate_completion`.
    pub fn trim_history(&mut self) {
        trim_messages(&mut self.messages);
    }
}

/// Bản dùng được trên `Vec<Value>` trần, cho nơi chưa có `AgentState`.
pub fn trim_messages(messages: &mut Vec<Value>) {
    let cap = max_history_messages();

    let system_msg = messages
        .first()
        .filter(|m| m.get("role").and_then(|r| r.as_str()) == Some("system"))
        .cloned();
    let body_start = usize::from(system_msg.is_some());

    if messages.len() - body_start <= cap {
        return;
    }

    // Cắt theo bậc (có trễ): khi vượt trần, cắt xuống mốc THẤP `low` thay vì
    // xuống đúng `cap`. Giữa hai lần cắt, lịch sử chỉ mọc thêm ở cuối nên phần
    // đầu đứng yên — nhờ đó tiền tố token chung dài giữa hai prompt liên tiếp
    // được giữ, tránh prefill lại toàn bộ (prefill trên CPU rất đắt, xem
    // `llm/engine.rs`). `cap / 2` là lựa chọn ban đầu, CHƯA đo.
    let low = (cap / 2).max(1);
    let keep_from = messages.len().saturating_sub(low);
    let mut tail: Vec<Value> = messages[keep_from..].to_vec();

    // Giữ ranh giới lượt: phần thân (sau tin `system` nếu có) phải bắt đầu bằng
    // tin `user`. Nếu không, bỏ tiếp các tin đầu cho tới tin `user` đầu tiên;
    // nếu không còn tin `user` nào thì giữ nguyên phần đã cắt (không làm rỗng
    // lịch sử chỉ vì lý do này).
    if let Some(first_user) = tail
        .iter()
        .position(|m| m.get("role").and_then(|r| r.as_str()) == Some("user"))
    {
        if first_user > 0 {
            tail.drain(..first_user);
        }
    }

    // N26: đây là lúc DUY NHẤT kết quả công cụ cũ được rút gọn (prompt đằng nào
    // cũng đổi sau lần cắt bậc nên không mất thêm tiền tố KV). Kết quả của lượt
    // hiện tại (sau tin `user` cuối) giữ nguyên.
    let last_user = tail
        .iter()
        .rposition(|m| m.get("role").and_then(|r| r.as_str()) == Some("user"))
        .unwrap_or(0);
    for m in tail.iter_mut().take(last_user) {
        if m.get("role").and_then(|r| r.as_str()) != Some("tool") {
            continue;
        }
        if let Some(text) = m.get("content").and_then(|c| c.as_str()) {
            let shrunk = crate::llm::prompt::chat_prompt::cap_tool_result_to(
                text,
                crate::llm::prompt::chat_prompt::TRIMMED_TOOL_RESULT_CHARS,
            );
            if shrunk != text {
                m["content"] = Value::String(shrunk);
            }
        }
    }

    messages.clear();
    if let Some(sys) = system_msg {
        messages.push(sys);
    }
    messages.extend(tail);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn msgs(n: usize, with_system: bool) -> Vec<Value> {
        let mut v = Vec::new();
        if with_system {
            v.push(json!({"role": "system", "content": "persona"}));
        }
        for i in 0..n {
            v.push(json!({"role": "user", "content": format!("m{}", i)}));
        }
        v
    }

    #[test]
    fn trim_giu_nguyen_khi_chua_vuot_nguong() {
        let mut v = msgs(5, true);
        let before = v.clone();
        trim_messages(&mut v);
        assert_eq!(v, before, "dưới ngưỡng thì không được đụng vào");
    }

    #[test]
    fn trim_cat_bot_va_giu_system() {
        let mut v = msgs(50, true);
        trim_messages(&mut v);
        // cap = 20 → mốc thấp = cap / 2 = 10 tin thân.
        assert_eq!(v.len(), 11, "1 system + 10 tin thân (mốc thấp cap/2)");
        assert_eq!(v[0]["role"], "system", "tin system phải được giữ lại");
        assert_eq!(v[1]["content"], "m40", "phần thân bắt đầu từ m40");
        assert_eq!(v[10]["content"], "m49", "tin mới nhất không được mất");
    }

    #[test]
    fn trim_khong_co_system() {
        let mut v = msgs(50, false);
        trim_messages(&mut v);
        assert_eq!(v.len(), 10, "mốc thấp cap/2 = 10 tin thân");
        assert_eq!(v[0]["content"], "m40");
        assert_eq!(v[9]["content"], "m49");
    }

    #[test]
    fn trim_dung_ngay_tai_nguong() {
        let mut v = msgs(20, true);
        let before = v.clone();
        trim_messages(&mut v);
        assert_eq!(v, before, "đúng bằng ngưỡng thì chưa cắt");

        let mut v = msgs(21, true);
        trim_messages(&mut v);
        assert_eq!(v.len(), 11, "vượt 1 tin thì cắt xuống mốc thấp cap/2");
        assert_eq!(v[0]["role"], "system");
        assert_eq!(v[1]["content"], "m11", "phần thân bắt đầu từ m11");
    }

    #[test]
    fn trim_rong_va_chi_co_system() {
        let mut v: Vec<Value> = Vec::new();
        trim_messages(&mut v);
        assert!(v.is_empty(), "danh sách rỗng không được panic");

        let mut v = msgs(0, true);
        trim_messages(&mut v);
        assert_eq!(v.len(), 1, "chỉ có system thì giữ nguyên");
    }

    #[test]
    fn trim_history_tren_agent_state() {
        let mut st = AgentState {
            messages: msgs(50, true),
            current_node: "router".to_string(),
            context: HashMap::new(),
        };
        st.trim_history();
        assert_eq!(st.messages.len(), 11);
        assert_eq!(st.messages[0]["role"], "system");
        assert_eq!(st.current_node, "router", "trim không được đụng field khác");
    }

    #[test]
    fn trim_lap_lai_la_idempotent() {
        let mut v = msgs(50, true);
        trim_messages(&mut v);
        let once = v.clone();
        trim_messages(&mut v);
        assert_eq!(v, once, "gọi hai lần phải cho cùng kết quả");
    }

    /// Mô phỏng hành vi CŨ (đã bỏ): khi vượt trần thì cắt xuống ĐÚNG `cap` tin
    /// thân, không tôn trọng ranh giới lượt. Dùng để tính "số lần đổi tin đầu"
    /// mà hành vi cũ sẽ cho, làm mốc so sánh cho hành vi cắt theo bậc.
    fn old_trim(messages: &mut Vec<Value>, cap: usize) {
        let system_msg = messages
            .first()
            .filter(|m| m.get("role").and_then(|r| r.as_str()) == Some("system"))
            .cloned();
        let body_start = usize::from(system_msg.is_some());
        if messages.len() - body_start <= cap {
            return;
        }
        let keep_from = messages.len() - cap;
        let tail: Vec<Value> = messages[keep_from..].to_vec();
        messages.clear();
        if let Some(sys) = system_msg {
            messages.push(sys);
        }
        messages.extend(tail);
    }

    /// Đếm số lần nội dung tin đầu phần thân đổi trong `turns` lượt hỏi–đáp,
    /// dùng hàm cắt `trim` truyền vào. Trả về (số lần đổi, lịch sử cuối).
    fn count_first_changes(
        turns: usize,
        mut trim: impl FnMut(&mut Vec<Value>),
    ) -> (usize, Vec<Value>) {
        let mut v: Vec<Value> = vec![json!({"role": "system", "content": "persona"})];
        let body_start = 1usize;
        let mut first_content = String::new();
        let mut changes = 0usize;
        for i in 0..turns {
            v.push(json!({"role": "user", "content": format!("u{}", i)}));
            v.push(json!({"role": "assistant", "content": format!("a{}", i)}));
            trim(&mut v);
            // (c) tin `system` đầu luôn còn; (b) tin đầu phần thân luôn là `user`
            // sau MỌI lượt (kể cả các lần cắt trung gian).
            assert_eq!(v[0]["role"], "system", "mất system ở lượt {}", i);
            assert_eq!(
                v[body_start]["role"], "user",
                "phần thân không bắt đầu bằng user ở lượt {}",
                i
            );
            let cur = v[body_start]["content"].as_str().unwrap().to_string();
            if first_content.is_empty() {
                first_content = cur;
            } else if cur != first_content {
                changes += 1;
                first_content = cur;
            }
        }
        (changes, v)
    }

    #[test]
    fn trim_15_luot_doi_tan_so_doi_dau_it_hon_hanh_vi_cu() {
        // 15 lượt hỏi–đáp liên tiếp (đúng đề bài). Cắt theo bậc: tin đầu phần
        // thân đứng yên giữa hai lần cắt nên số lần đổi ít hơn hẳn hành vi cũ.
        // Mốc cũ tự tính bằng `old_trim`. Kiểm role system/user ở MỌI lượt nằm
        // trong `count_first_changes`.
        let cap = max_history_messages();
        let turns = 15usize;

        let (new_changes, v) = count_first_changes(turns, trim_messages);
        let (old_changes, _) = count_first_changes(turns, |m| old_trim(m, cap));

        assert_eq!(v[0]["role"], "system");
        assert!(
            new_changes < old_changes,
            "cắt theo bậc phải đổi tin đầu ÍT HƠN hành vi cũ: new={} old={}",
            new_changes,
            old_changes
        );
        // Chặn trên tính được: sau mỗi lần cắt còn <= cap/2 tin, cần thêm ít
        // nhất (cap - low + 1) tin mới mới cắt lần nữa.
        let low = (cap / 2).max(1);
        assert!(new_changes <= 2 * turns / (cap - low + 1) + 1);
    }

    #[test]
    fn trim_40_luot_so_lan_doi_dau_bi_chan_tren() {
        // Chuỗi dài hơn để có nhiều lần cắt; tính theo `cap`, không cứng 20.
        let cap = max_history_messages();
        let turns = 40usize;
        let (new_changes, _) = count_first_changes(turns, trim_messages);
        let (old_changes, _) = count_first_changes(turns, |m| old_trim(m, cap));
        let low = (cap / 2).max(1);
        assert!(new_changes >= 1, "phải có ít nhất một lần cắt");
        assert!(
            new_changes < old_changes,
            "new={} old={}",
            new_changes,
            old_changes
        );
        assert!(new_changes <= 2 * turns / (cap - low + 1) + 1);
    }

    #[test]
    fn trim_co_manh_hon_moc_thap_khi_user_sat_cuoi() {
        // Ca biên: cửa sổ `low` cuối cùng chứa 9 tin `assistant` rồi 1 tin
        // `user` ở sát cuối. Ranh giới lượt buộc bỏ 9 tin `assistant`, lịch sử
        // co còn đúng 1 tin (mạnh hơn mốc thấp `low = 10`).
        let mut v: Vec<Value> = Vec::new();
        for i in 0..20 {
            v.push(json!({"role": "user", "content": format!("f{}", i)}));
            v.push(json!({"role": "assistant", "content": format!("g{}", i)}));
        }
        // 9 tin `assistant` rồi 1 tin `user` ở cuối → 10 tin cuối là tail.
        for i in 0..9 {
            v.push(json!({"role": "assistant", "content": format!("x{}", i)}));
        }
        v.push(json!({"role": "user", "content": "u_last"}));
        trim_messages(&mut v);
        assert_eq!(v.len(), 1, "co mạnh hơn mốc thấp: chỉ còn 1 tin user");
        assert_eq!(v[0]["role"], "user");
        assert_eq!(v[0]["content"], "u_last");
    }

    #[test]
    fn trim_giu_ranh_gioi_luot_khi_tin_dau_khong_phai_user() {
        // Không có tin `system`; phần đuôi sau khi cắt bắt đầu bằng `assistant`
        // → phải bỏ tiếp cho tới tin `user` đầu tiên. Kiểm cả ĐỘ DÀI lẫn NỘI
        // DUNG tin đầu để chắc chắn cắt đúng vị trí.
        let mut v: Vec<Value> = Vec::new();
        for i in 0..30 {
            v.push(json!({"role": "user", "content": format!("u{}", i)}));
            v.push(json!({"role": "assistant", "content": format!("a{}", i)}));
        }
        // Thêm 1 tin `assistant` để cửa sổ giữ lại (10 tin cuối) bắt đầu bằng
        // `assistant`, buộc phải bỏ tiếp tới tin `user`.
        v.push(json!({"role": "assistant", "content": "a30"}));
        trim_messages(&mut v);
        assert_eq!(v[0]["role"], "user", "phần thân phải bắt đầu bằng user");
        assert_eq!(v.len(), 9, "bỏ 1 tin assistant đầu, còn 9 tin");
        assert_eq!(
            v[0]["content"], "u26",
            "tin user đầu tiên sau khi bỏ assistant"
        );
    }

    #[test]
    fn trim_khong_bao_gio_lam_rong_vi_ranh_gioi() {
        // Toàn `assistant`, không có `user` nào: giữ nguyên phần đã cắt, không
        // làm rỗng lịch sử chỉ vì lý do ranh giới lượt.
        let mut v: Vec<Value> = Vec::new();
        for i in 0..30 {
            v.push(json!({"role": "assistant", "content": format!("a{}", i)}));
        }
        trim_messages(&mut v);
        assert!(!v.is_empty(), "không được làm rỗng lịch sử");
        assert_eq!(v.len(), 10, "vẫn cắt xuống mốc thấp cap/2");
    }
}
