#![allow(unused_imports, dead_code)]

//! Principal-aware command authorization and security governance for LIVA.
//!
//! Subsystems:
//! - F19: `session_mode` (Rule-of-Two 3 Session Modes)
//! - F20: `taint` (3-Lane Data Taint) & `executor_policy` (Sink Enforcement)
//! - F21: `principal` (Turn-Level Principal Identification) & `tool_pruning` (Dynamic Tool Pruning)
//! - F22: `capability` (Attenuation-Only Capabilities, 7 Monotonic Invariants, CVE-2026-32922 fix)
//! - F25: `kill_switch` (Emergency Kill Switch with Atomic Epoch Escalation)

pub mod capability;
pub mod executor_policy;
pub mod kill_switch;
pub mod principal;
pub mod session_mode;
pub mod taint;
pub mod tool_pruning;

pub use capability::{CapabilityGrant, CapabilityToken, DelegationStep};
pub use executor_policy::ExecutorPolicy;
pub use kill_switch::EmergencyKillSwitch;
pub use principal::{AuthorityTier, ContactTrustLevel, Principal, PrincipalProvenance};
pub use session_mode::{RuleOfTwoVertices, SessionMode, SessionModeGovernor};
pub use taint::{DataOrigin, DeclassificationReceipt, IntegrityLevel, Labeled, TaintFlags};
pub use tool_pruning::DynamicToolPruner;

pub use liva_core_types::{CommandPrincipal, SecurityError};

// -----------------------------------------------------------------------------
// Legacy Command Authorization Allow-Lists (Fail-Closed IPC Whitelist)
// -----------------------------------------------------------------------------

const SETUP_COMMANDS: &[&str] = &["setup:status", "setup:paths", "setup:fetch"];

const WIDGET_COMMANDS: &[&str] = &[
    "ping",
    "status",
    "audio_play_started",
    "audio_play_finished",
    "get_config",
    "get_ai_config",
    "get_voice_status",
    "get_voice_profiles",
    "get_system_status",
    "get_memory_status",
    "get_user_profile",
    "get_avatar_models",
    "llm:health_check",
    "llm:cancel",
    "chat:completion",
    "vision:capture",
    "vision:ask",
    "voice:stt_start",
    "voice:stt_chunk",
    "voice:stt_stop",
    "voice:get_settings",
    "voice:tts_speak",
    "voice:tts_stop",
    "message:draft",
    "message:confirm",
    "message:cancel",
    "message:pending",
    "messenger:status",
    "telemetry:summary",
    // U20 Passive Observation (Read-Only Status & One-Way Emergency Revoke/Purge Only;
    // granting consent remains strictly Dashboard-only)
    "consent:get",
    "consent:revoke",
    // CUA Subsystem (Read-Only Inspection, Click-Through Show-Me-How & One-Way Emergency Halt Only)
    // K63: `cua:show_me` nằm ở WIDGET_COMMANDS và DASHBOARD_COMMANDS (từ chối TauriSetup & Telegram)
    // vì chỉ đọc cây UIA (đã lọc trường mật khẩu & chặn cửa sổ LIVA/denylist) rồi vẽ khung click-xuyên-qua
    // tự tắt, tuyệt đối không tổng hợp chuột/phím hay đổi focus — cùng mức rủi ro với `cua:inspect_ui_tree`.
    "cua:list_windows",
    "cua:emergency_stop",
    "cua:get_status",
    "cua:inspect_ui_tree",
    "cua:show_me",
    "cua:list_devices",
];

const DASHBOARD_COMMANDS: &[&str] = &[
    "diagnostics:log_info",
    "reports:list",
    "reports:mark_read",
    "reports:refresh_learning",
    "reports:export_daily_summary",
    "ping",
    "echo",
    "status",
    "get_config",
    "update_config",
    "get_ai_config",
    "get_voice_status",
    "get_voice_profiles",
    "select_voice_profile",
    "get_system_status",
    "get_memory_status",
    "get_preflight_status",
    "get_skills_list",
    "toggle_skill",
    "toggle_all_skills",
    "get_user_profile",
    "update_user_profile",
    "get_avatar_models",
    "import_avatar_folder",
    "delete_avatar_model",
    "consent:get",
    "consent:grant",
    "consent:revoke",
    "consent:stats",
    "consent:purge",
    "integrations:list",
    "llm:embed",
    "llm:health_check",
    "llm:cancel",
    "chat:completion",
    "task_plan_chat",
    "get_memory_data",
    "memory:set_fact",
    "memory:get_fact",
    "memory:update_fact",
    "memory:preview_profile_block",
    "delete_memory_fact",
    "memory:delete_conversation",
    "memory:delete_subject",
    "memory:sweep_retention",
    "consolidate_memory",
    "reset_memory",
    "memory:search_hybrid",
    "memory:upsert_vector",
    "contacts:list",
    "contacts:upsert",
    "contacts:delete",
    "message:draft",
    "message:confirm",
    "message:cancel",
    "message:pending",
    "messenger:status",
    "get_tasks",
    "add_task",
    "delete_task",
    "update_task",
    "vision:capture",
    "vision:add_region",
    "vision:remove_region",
    "vision:get_changed_regions",
    "vision:set_config",
    "vision:ask",
    "voice:stt_start",
    "voice:stt_chunk",
    "voice:stt_stop",
    "voice:set_language",
    "voice:list_vieneu_voices",
    "voice:set_vieneu_voice",
    "voice:enroll_vieneu_voice",
    "voice:delete_vieneu_voice",
    "voice:get_settings",
    "voice:set_settings",
    "voice:tts_speak",
    "voice:tts_stop",
    "mcp:list_tools",
    "mcp_client:list_servers",
    "mcp_client:list_tools",
    "skills:list",
    "skills:search",
    "skills:signals",
    "skills:history",
    "telemetry:summary",
    // CUA Subsystem (Full Management, Inspector & Audit Ledger)
    "cua:list_windows",
    "cua:execute_action",
    "cua:emergency_stop",
    "cua:reset_emergency_stop",
    "cua:set_mode",
    "cua:get_status",
    "cua:query_audit_logs",
    "cua:inspect_ui_tree",
    "cua:show_me",
    "cua:execute_som_action",
    "cua:run_profile",
    "cua:list_devices",
    // Body Link v1 ("Lyra trong cốc") — chỉ dành cho TauriDashboard
    "cup:pair_start",
    "cup:pair_cancel",
    "cup:status",
    "cup:unpair",
];

const TELEGRAM_COMMANDS: &[&str] = &["ping", "status", "chat:completion"];

pub fn is_known_command(command: &str) -> bool {
    SETUP_COMMANDS.contains(&command)
        || WIDGET_COMMANDS.contains(&command)
        || DASHBOARD_COMMANDS.contains(&command)
        || TELEGRAM_COMMANDS.contains(&command)
}

pub fn authorize_command(principal: CommandPrincipal, command: &str) -> Result<(), String> {
    let allowed = match principal {
        // Bổ sung B6a (QD-BODYLINK-B6): ngay cả LocalCli không được gọi miền nhạy cảm `cup:*`
        CommandPrincipal::LocalCli => !command.starts_with("cup:"),
        CommandPrincipal::Test => true,
        CommandPrincipal::TauriSetup => SETUP_COMMANDS.contains(&command),
        CommandPrincipal::TauriWidget => WIDGET_COMMANDS.contains(&command),
        CommandPrincipal::TauriDashboard => DASHBOARD_COMMANDS.contains(&command),
        CommandPrincipal::Telegram => TELEGRAM_COMMANDS.contains(&command),
    };

    if allowed {
        Ok(())
    } else {
        Err(format!(
            "principal {principal:?} is not authorized for command '{command}'"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preflight_chi_mo_cho_dashboard_cuc_bo() {
        assert!(
            authorize_command(CommandPrincipal::TauriDashboard, "get_preflight_status").is_ok()
        );
        assert!(authorize_command(CommandPrincipal::TauriWidget, "get_preflight_status").is_err());
    }

    #[test]
    fn import_avatar_folder_chi_mo_cho_dashboard() {
        assert!(
            authorize_command(CommandPrincipal::TauriDashboard, "import_avatar_folder").is_ok()
        );
        assert!(authorize_command(CommandPrincipal::TauriWidget, "import_avatar_folder").is_err());
        assert!(authorize_command(CommandPrincipal::Telegram, "import_avatar_folder").is_err());
    }

    #[test]
    fn reports_chi_mo_cho_dashboard() {
        for cmd in [
            "reports:list",
            "reports:mark_read",
            "reports:refresh_learning",
            "reports:export_daily_summary",
        ] {
            assert!(authorize_command(CommandPrincipal::TauriDashboard, cmd).is_ok());
            assert!(authorize_command(CommandPrincipal::TauriWidget, cmd).is_err());
            assert!(authorize_command(CommandPrincipal::TauriSetup, cmd).is_err());
            assert!(authorize_command(CommandPrincipal::Telegram, cmd).is_err());
        }
    }

    #[test]
    fn xuat_log_chi_mo_cho_dashboard() {
        let cmd = "diagnostics:log_info";
        assert!(authorize_command(CommandPrincipal::TauriDashboard, cmd).is_ok());
        assert!(authorize_command(CommandPrincipal::TauriWidget, cmd).is_err());
        assert!(authorize_command(CommandPrincipal::TauriSetup, cmd).is_err());
        assert!(authorize_command(CommandPrincipal::Telegram, cmd).is_err());
    }

    #[test]
    fn toggle_skills_chi_mo_cho_dashboard() {
        for cmd in ["toggle_skill", "toggle_all_skills"] {
            assert!(authorize_command(CommandPrincipal::TauriDashboard, cmd).is_ok());
            assert!(authorize_command(CommandPrincipal::TauriWidget, cmd).is_err());
            assert!(authorize_command(CommandPrincipal::Telegram, cmd).is_err());
        }
    }

    #[test]
    fn disk_modifying_config_commands_chi_mo_cho_dashboard() {
        for cmd in [
            "update_user_profile",
            "select_voice_profile",
            "delete_avatar_model",
        ] {
            assert!(authorize_command(CommandPrincipal::TauriDashboard, cmd).is_ok());
            assert!(authorize_command(CommandPrincipal::TauriWidget, cmd).is_err());
            assert!(authorize_command(CommandPrincipal::Telegram, cmd).is_err());
        }
    }

    #[test]
    fn cua_widget_chi_duoc_doc_va_dung_khan_cap() {
        for cmd in [
            "cua:list_windows",
            "cua:get_status",
            "cua:inspect_ui_tree",
            "cua:show_me",
            "cua:list_devices",
            "cua:emergency_stop",
        ] {
            assert!(
                authorize_command(CommandPrincipal::TauriWidget, cmd).is_ok(),
                "TauriWidget must retain {cmd}"
            );
        }

        for cmd in [
            "cua:set_mode",
            "cua:execute_action",
            "cua:execute_som_action",
            "cua:run_profile",
            "cua:query_audit_logs",
            "cua:reset_emergency_stop",
        ] {
            assert!(
                authorize_command(CommandPrincipal::TauriWidget, cmd).is_err(),
                "TauriWidget must be denied {cmd}"
            );
        }

        for cmd in [
            "cua:list_windows",
            "cua:execute_action",
            "cua:emergency_stop",
            "cua:reset_emergency_stop",
            "cua:set_mode",
            "cua:get_status",
            "cua:query_audit_logs",
            "cua:inspect_ui_tree",
            "cua:show_me",
            "cua:execute_som_action",
            "cua:run_profile",
            "cua:list_devices",
        ] {
            assert!(
                authorize_command(CommandPrincipal::TauriDashboard, cmd).is_ok(),
                "TauriDashboard must be allowed {cmd}"
            );
        }

        assert!(
            authorize_command(CommandPrincipal::TauriSetup, "cua:reset_emergency_stop").is_err()
        );
        assert!(authorize_command(CommandPrincipal::Telegram, "cua:reset_emergency_stop").is_err());
    }

    #[test]
    fn k63_cua_show_me_chi_mo_cho_widget_va_dashboard_tu_choi_setup_va_telegram() {
        assert!(is_known_command("cua:show_me"));
        assert!(
            authorize_command(CommandPrincipal::TauriWidget, "cua:show_me").is_ok(),
            "TauriWidget phải gọi được cua:show_me (chỉ-đọc + khung click-xuyên-qua)"
        );
        assert!(
            authorize_command(CommandPrincipal::TauriDashboard, "cua:show_me").is_ok(),
            "TauriDashboard phải gọi được cua:show_me"
        );
        assert!(
            authorize_command(CommandPrincipal::TauriSetup, "cua:show_me").is_err(),
            "TauriSetup phải bị từ chối cua:show_me"
        );
        assert!(
            authorize_command(CommandPrincipal::Telegram, "cua:show_me").is_err(),
            "Telegram (kênh từ xa) phải bị từ chối cua:show_me"
        );
    }

    #[test]
    fn vieneu_voice_clone_chi_mo_cho_dashboard() {
        for cmd in ["voice:enroll_vieneu_voice", "voice:delete_vieneu_voice"] {
            assert!(authorize_command(CommandPrincipal::TauriDashboard, cmd).is_ok());
            assert!(authorize_command(CommandPrincipal::TauriWidget, cmd).is_err());
            assert!(authorize_command(CommandPrincipal::TauriSetup, cmd).is_err());
            assert!(authorize_command(CommandPrincipal::Telegram, cmd).is_err());
        }
    }

    #[test]
    fn cup_chi_mo_cho_dashboard_tu_choi_widget_setup_telegram_va_local_cli() {
        let cup_cmds = [
            "cup:pair_start",
            "cup:pair_cancel",
            "cup:status",
            "cup:unpair",
        ];
        for cmd in cup_cmds {
            assert!(
                is_known_command(cmd),
                "{cmd} phải nằm trong is_known_command"
            );
            assert!(
                authorize_command(CommandPrincipal::TauriDashboard, cmd).is_ok(),
                "TauriDashboard phải được phép gọi {cmd}"
            );
            for denied in [
                CommandPrincipal::TauriWidget,
                CommandPrincipal::TauriSetup,
                CommandPrincipal::Telegram,
                CommandPrincipal::LocalCli,
            ] {
                assert!(
                    authorize_command(denied, cmd).is_err(),
                    "{denied:?} phải bị từ chối với {cmd}"
                );
            }
        }
        assert!(authorize_command(CommandPrincipal::TauriDashboard, "cup:unknown").is_err());
        assert!(authorize_command(CommandPrincipal::LocalCli, "cup:unknown").is_err());
    }

    #[test]
    fn llm_cancel_cho_widget_va_dashboard_cam_telegram_va_setup() {
        let cmd = "llm:cancel";
        assert!(
            is_known_command(cmd),
            "{cmd} phải nằm trong is_known_command"
        );
        for allowed in [
            CommandPrincipal::TauriWidget,
            CommandPrincipal::TauriDashboard,
            CommandPrincipal::LocalCli,
            CommandPrincipal::Test,
        ] {
            assert!(
                authorize_command(allowed, cmd).is_ok(),
                "{allowed:?} phải được phép gọi {cmd} (nút dừng K31)"
            );
        }
        for denied in [CommandPrincipal::TauriSetup, CommandPrincipal::Telegram] {
            assert!(
                authorize_command(denied, cmd).is_err(),
                "{denied:?} phải bị từ chối với {cmd}"
            );
        }
    }

    #[test]
    fn profile_memory_commands_chi_mo_cho_dashboard() {
        for cmd in ["memory:update_fact", "memory:preview_profile_block"] {
            assert!(
                is_known_command(cmd),
                "{cmd} phải nằm trong is_known_command"
            );
            assert!(
                authorize_command(CommandPrincipal::TauriDashboard, cmd).is_ok(),
                "TauriDashboard phải được phép gọi {cmd}"
            );
            for denied in [
                CommandPrincipal::TauriWidget,
                CommandPrincipal::TauriSetup,
                CommandPrincipal::Telegram,
            ] {
                assert!(
                    authorize_command(denied, cmd).is_err(),
                    "{denied:?} phải bị từ chối với {cmd}"
                );
            }
        }
    }

    #[test]
    fn k88_phan_quyen_voice_get_va_set_settings_an_ninh() {
        // voice:get_settings — chỉ đọc: mở cho Widget, Dashboard, LocalCli; chặn Setup & Telegram
        assert!(is_known_command("voice:get_settings"));
        for allowed in [
            CommandPrincipal::TauriWidget,
            CommandPrincipal::TauriDashboard,
            CommandPrincipal::LocalCli,
        ] {
            assert!(
                authorize_command(allowed, "voice:get_settings").is_ok(),
                "{allowed:?} phải được phép gọi voice:get_settings"
            );
        }
        for denied in [CommandPrincipal::TauriSetup, CommandPrincipal::Telegram] {
            assert!(
                authorize_command(denied, "voice:get_settings").is_err(),
                "{denied:?} phải bị từ chối với voice:get_settings"
            );
        }

        // voice:set_settings — ghi cấu hình bền: CHỈ Dashboard & LocalCli; chặn Widget, Setup, Telegram
        assert!(is_known_command("voice:set_settings"));
        for allowed in [CommandPrincipal::TauriDashboard, CommandPrincipal::LocalCli] {
            assert!(
                authorize_command(allowed, "voice:set_settings").is_ok(),
                "{allowed:?} phải được phép gọi voice:set_settings"
            );
        }
        for denied in [
            CommandPrincipal::TauriWidget,
            CommandPrincipal::TauriSetup,
            CommandPrincipal::Telegram,
        ] {
            assert!(
                authorize_command(denied, "voice:set_settings").is_err(),
                "{denied:?} phải bị từ chối với voice:set_settings (ranh giới an ninh K88)"
            );
        }
    }
}
