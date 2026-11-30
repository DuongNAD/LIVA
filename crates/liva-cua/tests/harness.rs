//! Consolidated Integration Test Harness for crates/liva-cua.
//! Respects sequential execution: cargo test -j 2 -p liva-cua -- --test-threads 2.

/// Cấu hình dùng riêng cho test: allowlist mặc định của bản phát hành chỉ có tên tiến
/// trình thật, còn các test dùng mock cần thêm những tên giả (`test.exe`, `app.exe`…).
pub fn test_config() -> liva_cua::types::CuaConfig {
    let mut config = liva_cua::types::CuaConfig::default();
    for name in [
        "test.exe",
        "test2.exe",
        "app.exe",
        "app2.exe",
        "bank.exe",
        "low.exe",
        "med.exe",
        "high.exe",
        "sys.exe",
        "storm.exe",
    ] {
        config.process_allowlist.push(name.to_string());
    }
    config
}

#[path = "suites/coordinate_math.rs"]
pub mod coordinate_math;

#[path = "suites/state_guards.rs"]
pub mod state_guards;

#[path = "suites/scroll_recovery.rs"]
pub mod scroll_recovery;

#[path = "suites/emergency_halt.rs"]
pub mod emergency_halt;

#[path = "suites/security_policy.rs"]
pub mod security_policy;

#[path = "suites/uipi_tests.rs"]
pub mod uipi_tests;

#[path = "suites/live_win32.rs"]
pub mod live_win32;

#[path = "suites/challenge_1_coordinate_guards.rs"]
pub mod challenge_1_coordinate_guards;

#[path = "suites/challenger2_adversarial.rs"]
pub mod challenger2_adversarial;

#[path = "suites/audit_tests.rs"]
pub mod audit_tests;

#[path = "suites/cua_m2_challenger2_tests.rs"]
pub mod cua_m2_challenger2_tests;

#[path = "suites/cua_m2_challenger_1.rs"]
pub mod cua_m2_challenger_1;

#[path = "suites/system1_router_tests.rs"]
pub mod system1_router_tests;

#[path = "suites/cua_m3_challenger2_tests.rs"]
pub mod cua_m3_challenger2_tests;

#[path = "suites/cua_m3_challenger_1.rs"]
pub mod cua_m3_challenger_1;

#[path = "suites/cua_m4_challenger2_tests.rs"]
pub mod cua_m4_challenger2_tests;

#[path = "suites/cua_lock_poison_stress.rs"]
pub mod cua_lock_poison_stress;

#[path = "suites/dispatch_actions.rs"]
pub mod dispatch_actions;

#[path = "suites/cua_m3_pointer_safety_challenge.rs"]
pub mod cua_m3_pointer_safety_challenge;

#[path = "suites/cua_m3_challenger_empirical.rs"]
pub mod cua_m3_challenger_empirical;

#[path = "perception_tests.rs"]
pub mod perception_tests;

#[path = "suites/cua_m1_perception_adversarial.rs"]
pub mod cua_m1_perception_adversarial;

#[path = "execution_profile_tests.rs"]
pub mod execution_profile_tests;

#[path = "suites/cua_m2_execution_adversarial.rs"]
pub mod cua_m2_execution_adversarial;

#[path = "adb_driver_tests.rs"]
pub mod adb_driver_tests;
