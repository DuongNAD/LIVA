use liva_native_core::agent::graph::{DoKho, phan_loai_do_kho};
use liva_native_core::llm::{ExpertSwapGovernor, LlamaRouterManager, ModelRole, SwapDecision};
use std::sync::Mutex;
use std::time::Duration;

static ENV_LOCK: Mutex<()> = Mutex::new(());

/// Đặt hai biến môi trường, chạy `f`, rồi khôi phục giá trị cũ (tuần tự nhờ ENV_LOCK).
fn with_env<R>(enable: Option<&str>, disable: Option<&str>, f: impl FnOnce() -> R) -> R {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let keys = [
        "LIVA_ENABLE_EXPERT_AUTOSWAP",
        "LIVA_DISABLE_EXPERT_AUTOSWAP",
    ];
    let old: Vec<Option<std::ffi::OsString>> = keys.iter().map(std::env::var_os).collect();
    for (k, v) in keys.iter().zip([enable, disable]) {
        // SAFETY: mọi test sửa biến môi trường này đều giữ ENV_LOCK.
        unsafe {
            match v {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
    }
    let r = f();
    for (k, o) in keys.iter().zip(old) {
        unsafe {
            match o {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
    }
    r
}

#[test]
fn test_default_governor_auto_swap_is_off_without_env() {
    let on = with_env(None, None, || {
        ExpertSwapGovernor::default().auto_swap_enabled
    });
    assert!(!on, "Mặc định phải TẮT khi chưa đo được (U14)");
}

#[test]
fn test_default_governor_auto_swap_on_with_enable_env() {
    for v in ["1", "true", "TRUE"] {
        let on = with_env(Some(v), None, || {
            ExpertSwapGovernor::default().auto_swap_enabled
        });
        assert!(on, "LIVA_ENABLE_EXPERT_AUTOSWAP={v} phải bật");
    }
    let on = with_env(Some("0"), None, || {
        ExpertSwapGovernor::default().auto_swap_enabled
    });
    assert!(!on);
}

#[test]
fn test_default_governor_disable_env_wins_over_enable() {
    let on = with_env(Some("1"), Some("1"), || {
        ExpertSwapGovernor::default().auto_swap_enabled
    });
    assert!(!on, "DISABLE phải thắng ENABLE");
}

#[test]
fn test_governor_initial_state_is_router() {
    let gov = ExpertSwapGovernor::new(Duration::from_secs(120), true);
    assert_eq!(gov.current_role, ModelRole::Router);
    assert!(gov.expert_last_used_at.is_none());
    assert!(gov.auto_swap_enabled);
}

#[test]
fn test_governor_stays_on_router_for_regular_prompts() {
    let gov = ExpertSwapGovernor::new(Duration::from_secs(120), true);

    let decision = gov.evaluate_swap(DoKho::Thuong, true);
    assert_eq!(
        decision,
        SwapDecision::Stay(ModelRole::Router),
        "Prompt thông thường không được kích hoạt tráo đổi sang Expert"
    );
}

#[test]
fn test_governor_escalates_to_expert_on_complex_prompt() {
    let mut gov = ExpertSwapGovernor::new(Duration::from_secs(120), true);

    // 1. Khi không có expert model trên đĩa: phải giữ nguyên Router an toàn
    let decision = gov.evaluate_swap(DoKho::Kho, false);
    assert_eq!(
        decision,
        SwapDecision::Stay(ModelRole::Router),
        "Không có file Expert model thì không được kích hoạt tráo đổi"
    );

    // 2. Khi có file expert model trên đĩa: kích hoạt SwapToExpert
    let decision = gov.evaluate_swap(DoKho::Kho, true);
    assert_eq!(
        decision,
        SwapDecision::SwapToExpert,
        "Khi có Expert model và gặp prompt khó -> phải kích hoạt SwapToExpert"
    );

    gov.record_used(ModelRole::Expert);
    assert_eq!(gov.current_role, ModelRole::Expert);
    assert!(gov.expert_last_used_at.is_some());
}

#[test]
fn test_governor_anti_flapping_policy_keeps_expert_during_cooldown() {
    let mut gov = ExpertSwapGovernor::new(Duration::from_secs(120), true);
    gov.record_used(ModelRole::Expert);

    // Ngay sau khi ở Expert, người dùng hỏi một câu hỏi bình thường ("Cảm ơn bạn nhé")
    // Thay vì swap ngược về Router gây VRAM Thrashing, Governor giữ Expert trong 120s TTL
    let decision = gov.evaluate_swap(DoKho::Thuong, true);
    assert_eq!(
        decision,
        SwapDecision::Stay(ModelRole::Expert),
        "Chính sách chống dao động (Anti-Flapping) phải giữ Expert trong khoảng Cooldown TTL"
    );

    // Tiếp tục hỏi thêm một câu khó -> gia hạn TTL
    let decision_kho = gov.evaluate_swap(DoKho::Kho, true);
    assert_eq!(decision_kho, SwapDecision::Stay(ModelRole::Expert));
    gov.record_used(ModelRole::Expert);
}

#[test]
fn test_governor_reverts_to_router_after_cooldown_expires() {
    // Đặt cooldown ngắn 40ms để kiểm tra hoàn trả tài nguyên
    let mut gov = ExpertSwapGovernor::new(Duration::from_millis(40), true);
    gov.record_used(ModelRole::Expert);

    // Chờ 50ms (> 40ms TTL)
    std::thread::sleep(Duration::from_millis(50));

    // Sau khi hết TTL, một câu hỏi bình thường sẽ hoàn trả về Router
    let decision = gov.evaluate_swap(DoKho::Thuong, true);
    assert_eq!(
        decision,
        SwapDecision::SwapToRouter,
        "Hết Cooldown TTL mà không có prompt khó mới -> phải kích hoạt SwapToRouter"
    );

    gov.record_used(ModelRole::Router);
    assert_eq!(gov.current_role, ModelRole::Router);
    assert!(gov.expert_last_used_at.is_none());
}

#[test]
fn test_governor_disabled_when_auto_swap_is_false() {
    let gov = ExpertSwapGovernor::new(Duration::from_secs(120), false);

    let decision = gov.evaluate_swap(DoKho::Kho, true);
    assert_eq!(
        decision,
        SwapDecision::Stay(ModelRole::Router),
        "Khi tắt auto-swap thì luôn giữ nguyên role hiện tại"
    );
}

#[test]
fn test_complexity_heuristic_categorization_accuracy() {
    // 1. Các trường hợp câu hỏi phức tạp (phải phân loại DoKho::Kho)
    let complex_prompts = [
        "Viết hàm quicksort bằng Rust và phân tích độ phức tạp thời gian thuật toán từng bước?",
        "Hãy so sánh kiến trúc microservices và monolithic trong hệ thống tài chính phân tán?",
        "```rust\nfn main() { println!(\"debug this memory leak\"); }\n```\nSửa lỗi crash giúp mình với",
        "Giải thích cơ chế hoạt động của Raft consensus algorithm qua các trạng thái Leader, Follower, Candidate?",
    ];

    for prompt in complex_prompts {
        assert_eq!(
            phan_loai_do_kho(prompt),
            DoKho::Kho,
            "Prompt phải được phân loại DoKho::Kho: {prompt}"
        );
    }

    // 2. Các trường hợp câu hỏi thông thường (phải phân loại DoKho::Thuong)
    let simple_prompts = [
        "Xin chào LIVA",
        "Bật đèn phòng khách giúp mình",
        "Hôm nay trời có mưa không?",
        "Mấy giờ rồi bạn ơi?",
    ];

    for prompt in simple_prompts {
        assert_eq!(
            phan_loai_do_kho(prompt),
            DoKho::Thuong,
            "Prompt phải được phân loại DoKho::Thuong: {prompt}"
        );
    }
}

#[tokio::test]
async fn test_llama_router_manager_maybe_auto_swap_execution() {
    let mut mgr = LlamaRouterManager::new(2048, 0).expect("create manager");
    // Mặc định đã TẮT (U14a): test này kiểm tra nhánh đã bật nên bật tường minh.
    mgr.set_auto_swap_enabled(true);

    let expert_path_opt = liva_native_core::configured_expert_model_path();
    let co_expert = expert_path_opt.as_ref().is_some_and(|p| p.exists());

    let path = mgr
        .maybe_auto_swap(DoKho::Kho)
        .await
        .expect("safe execution");
    assert_eq!(path, mgr.current_model_path);

    if co_expert {
        assert_eq!(mgr.governor.current_role, ModelRole::Expert);
        assert!(mgr.governor.expert_last_used_at.is_some());

        // Lượt tiếp theo với prompt thông thường trong thời gian cooldown:
        // Phải giữ nguyên Expert model (Anti-flapping)!
        let next_path = mgr
            .maybe_auto_swap(DoKho::Thuong)
            .await
            .expect("safe execution");
        assert_eq!(next_path, mgr.current_model_path);
        assert_eq!(mgr.governor.current_role, ModelRole::Expert);
    } else {
        assert_eq!(mgr.governor.current_role, ModelRole::Router);
    }
}

// N16b: hàm thuần quyết định làm nóng lại persona sau khi tự tráo (không cần GGUF).
// Phần nối thật với `finish_auto_swap` được test trong `mod tests` của engine.rs.
mod swap_warmup {
    use liva_native_core::llm::engine::{warm_up_after_swap, warmup_enabled};
    use std::cell::Cell;

    #[test]
    fn warmup_enabled_theo_gia_tri_env() {
        assert!(warmup_enabled(None));
        assert!(warmup_enabled(Some("1")));
        assert!(warmup_enabled(Some("")));
        assert!(!warmup_enabled(Some("0")));
        assert!(!warmup_enabled(Some(" 0 ")));
    }

    fn so_lan_goi(env: Option<&str>) -> (u32, Option<Result<usize, String>>) {
        let calls = Cell::new(0u32);
        let r = warm_up_after_swap(env, || {
            calls.set(calls.get() + 1);
            Ok(42)
        });
        (calls.get(), r)
    }

    #[test]
    fn warm_up_goi_dung_mot_lan_khi_bat() {
        for env in [None, Some("1")] {
            assert_eq!(so_lan_goi(env), (1, Some(Ok(42))));
        }
    }

    #[test]
    fn warm_up_khong_goi_khi_tat_bang_env() {
        assert_eq!(so_lan_goi(Some("0")), (0, None));
    }

    #[test]
    fn loi_warm_up_duoc_tra_ve_de_nguoi_goi_chi_canh_bao() {
        let r = warm_up_after_swap(None, || Err("hỏng".to_string()));
        assert_eq!(r, Some(Err("hỏng".to_string())));
    }
}
