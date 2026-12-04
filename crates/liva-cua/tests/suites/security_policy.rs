//! Comprehensive Security Policy & Sandboxing Test Suite.
//! Milestone M2: Sandboxing, Permission Modes & Emergency Kill-Switch.

use crate::test_config;
use liva_cua::mock::MockCuaDriver;
use liva_cua::types::*;
use liva_cua::CuaEngine;
use std::sync::Arc;

// ===========================================================================
// 1. Permission Mode Boundaries (Standard, Bounded, Unrestricted)
// ===========================================================================

#[tokio::test]
async fn test_standard_mode_read_only_enforcement() {
    let mock = Arc::new(MockCuaDriver::new());
    mock.insert_window(CuaWindowInfo {
        hwnd: 0x3000,
        pid: 700,
        title: "Target App".into(),
        class_name: "AppClass".into(),
        process_name: Some("app.exe".into()),
        bounds: CuaRect::new(0, 0, 600, 400),
        is_on_screen: true,
        is_minimized: false,
        z_index: 0,
        is_uwp_frame: false,
        uwp_app_pid: None,
    });

    let config = CuaConfig {
        permission_mode: PermissionMode::Standard,
        ..test_config()
    };
    let engine = CuaEngine::new_with_driver(config, mock);

    // Click must be denied in Standard (read-only) mode
    let action = CuaAction::Click {
        target_hwnd: 0x3000,
        x: Some(100),
        y: Some(100),
        button: MouseButton::Left,
        click_count: 1,
        delivery_mode: CuaDeliveryMode::Background,
    };
    let result = engine.execute_action(action).await;
    assert!(matches!(result, Err(CuaError::PermissionDenied(_))));

    // Type text must be denied in Standard mode
    let action_text = CuaAction::TypeText {
        target_hwnd: 0x3000,
        text: "Forbidden".into(),
        delivery_mode: CuaDeliveryMode::Background,
    };
    let result_text = engine.execute_action(action_text).await;
    assert!(matches!(result_text, Err(CuaError::PermissionDenied(_))));
}

#[tokio::test]
async fn test_standard_mode_blocks_all_mutating_inputs() {
    let mock = Arc::new(MockCuaDriver::new());
    mock.insert_window(CuaWindowInfo {
        hwnd: 0x1000,
        pid: 100,
        title: "Target".into(),
        class_name: "AppClass".into(),
        process_name: Some("notepad.exe".into()),
        bounds: CuaRect::new(100, 100, 800, 600),
        is_on_screen: true,
        is_minimized: false,
        z_index: 0,
        is_uwp_frame: false,
        uwp_app_pid: None,
    });

    let config = CuaConfig {
        permission_mode: PermissionMode::Standard,
        ..test_config()
    };
    let engine = CuaEngine::new_with_driver(config, mock);

    // 1. Click -> Blocked
    let click = CuaAction::Click {
        target_hwnd: 0x1000,
        x: Some(200),
        y: Some(200),
        button: MouseButton::Left,
        click_count: 1,
        delivery_mode: CuaDeliveryMode::Background,
    };
    assert!(matches!(
        engine.execute_action(click).await,
        Err(CuaError::PermissionDenied(_))
    ));

    // 2. TypeText -> Blocked
    let type_text = CuaAction::TypeText {
        target_hwnd: 0x1000,
        text: "hello".into(),
        delivery_mode: CuaDeliveryMode::Background,
    };
    assert!(matches!(
        engine.execute_action(type_text).await,
        Err(CuaError::PermissionDenied(_))
    ));

    // 3. Scroll -> Blocked
    let scroll = CuaAction::Scroll {
        target_hwnd: 0x1000,
        delta_x: 0,
        delta_y: 120,
        x: Some(200),
        y: Some(200),
    };
    assert!(matches!(
        engine.execute_action(scroll).await,
        Err(CuaError::PermissionDenied(_))
    ));

    // 4. Hotkey -> Blocked
    let hotkey = CuaAction::Hotkey {
        target_hwnd: 0x1000,
        keys: vec!["Ctrl".into(), "c".into()],
        delivery_mode: CuaDeliveryMode::Background,
    };
    assert!(matches!(
        engine.execute_action(hotkey).await,
        Err(CuaError::PermissionDenied(_))
    ));

    // 5. RestoreWindow -> Permitted (non-mutating inspection preparation)
    let restore = CuaAction::RestoreWindow {
        target_hwnd: 0x1000,
    };
    assert!(engine.execute_action(restore).await.is_ok());
}

// ===========================================================================
// 2. Process Allowlist Enforcement
// ===========================================================================

#[tokio::test]
async fn test_bounded_mode_process_allowlist_matching() {
    let mock = Arc::new(MockCuaDriver::new());
    mock.insert_window(CuaWindowInfo {
        hwnd: 0x2001,
        pid: 201,
        title: "Notepad".into(),
        class_name: "Notepad".into(),
        process_name: Some("NOTEPAD.EXE".into()), // Test uppercase normalization
        bounds: CuaRect::new(100, 100, 800, 600),
        is_on_screen: true,
        is_minimized: false,
        z_index: 0,
        is_uwp_frame: false,
        uwp_app_pid: None,
    });
    mock.insert_window(CuaWindowInfo {
        hwnd: 0x2002,
        pid: 202,
        title: "Malicious App".into(),
        class_name: "HackerClass".into(),
        process_name: Some("trojan.exe".into()),
        bounds: CuaRect::new(100, 100, 800, 600),
        is_on_screen: true,
        is_minimized: false,
        z_index: 0,
        is_uwp_frame: false,
        uwp_app_pid: None,
    });

    let config = CuaConfig {
        permission_mode: PermissionMode::Bounded,
        process_allowlist: vec!["notepad.exe".into(), "calc.exe".into()],
        ..Default::default()
    };
    let engine = CuaEngine::new_with_driver(config, mock);

    // Notepad is allowed
    let allowed_click = CuaAction::Click {
        target_hwnd: 0x2001,
        x: Some(200),
        y: Some(200),
        button: MouseButton::Left,
        click_count: 1,
        delivery_mode: CuaDeliveryMode::Background,
    };
    assert!(engine.execute_action(allowed_click).await.is_ok());

    // Trojan is blocked
    let denied_click = CuaAction::Click {
        target_hwnd: 0x2002,
        x: Some(200),
        y: Some(200),
        button: MouseButton::Left,
        click_count: 1,
        delivery_mode: CuaDeliveryMode::Background,
    };
    let res = engine.execute_action(denied_click).await;
    assert!(matches!(res, Err(CuaError::PermissionDenied(_))));
}

// ===========================================================================
// 3. Protected Window Denylist Enforcement
// ===========================================================================

#[tokio::test]
async fn test_denylist_takes_precedence_over_allowlist() {
    let mock = Arc::new(MockCuaDriver::new());
    // Inadvertently allowlisted Taskmgr
    mock.insert_window(CuaWindowInfo {
        hwnd: 0x3001,
        pid: 301,
        title: "Task Manager".into(),
        class_name: "TaskManagerWindow".into(),
        process_name: Some("taskmgr.exe".into()),
        bounds: CuaRect::new(100, 100, 800, 600),
        is_on_screen: true,
        is_minimized: false,
        z_index: 0,
        is_uwp_frame: false,
        uwp_app_pid: None,
    });

    let config = CuaConfig {
        permission_mode: PermissionMode::Bounded,
        process_allowlist: vec!["taskmgr.exe".into()], // Accidental allowlisting!
        ..Default::default()
    };
    let engine = CuaEngine::new_with_driver(config, mock);

    let action = CuaAction::Click {
        target_hwnd: 0x3001,
        x: Some(200),
        y: Some(200),
        button: MouseButton::Left,
        click_count: 1,
        delivery_mode: CuaDeliveryMode::Background,
    };

    // Denylist MUST take precedence and block it!
    let res = engine.execute_action(action).await;
    assert!(matches!(res, Err(CuaError::PermissionDenied(_))));
}

#[tokio::test]
async fn test_protected_window_classes_denylist() {
    let mock = Arc::new(MockCuaDriver::new());
    // Windows Taskbar
    mock.insert_window(CuaWindowInfo {
        hwnd: 0x4001,
        pid: 50,
        title: "".into(),
        class_name: "Shell_TrayWnd".into(),
        process_name: Some("explorer.exe".into()),
        bounds: CuaRect::new(0, 1040, 1920, 40),
        is_on_screen: true,
        is_minimized: false,
        z_index: 0,
        is_uwp_frame: false,
        uwp_app_pid: None,
    });

    let config = CuaConfig {
        permission_mode: PermissionMode::Bounded,
        process_allowlist: vec!["explorer.exe".into()],
        ..Default::default()
    };
    let engine = CuaEngine::new_with_driver(config, mock);

    let action = CuaAction::Click {
        target_hwnd: 0x4001,
        x: Some(10),
        y: Some(1050),
        button: MouseButton::Left,
        click_count: 1,
        delivery_mode: CuaDeliveryMode::Background,
    };

    let res = engine.execute_action(action).await;
    assert!(matches!(res, Err(CuaError::PermissionDenied(_))));
}

// ===========================================================================
// 4. Dangerous Hotkey Filtering
// ===========================================================================

#[tokio::test]
async fn test_bounded_mode_dangerous_hotkeys_filter() {
    let mock = Arc::new(MockCuaDriver::new());
    mock.insert_window(CuaWindowInfo {
        hwnd: 0x4000,
        pid: 800,
        title: "Target App 2".into(),
        class_name: "AppClass2".into(),
        process_name: Some("app2.exe".into()),
        bounds: CuaRect::new(0, 0, 600, 400),
        is_on_screen: true,
        is_minimized: false,
        z_index: 0,
        is_uwp_frame: false,
        uwp_app_pid: None,
    });

    let config = CuaConfig {
        permission_mode: PermissionMode::Bounded,
        ..test_config()
    };
    let engine = CuaEngine::new_with_driver(config, mock);

    // Alt+F4 dangerous hotkey
    let alt_f4 = CuaAction::Hotkey {
        target_hwnd: 0x4000,
        keys: vec!["Alt".into(), "F4".into()],
        delivery_mode: CuaDeliveryMode::Background,
    };
    assert!(matches!(
        engine.execute_action(alt_f4).await,
        Err(CuaError::DangerousHotkeyRejected(_))
    ));

    // Ctrl+Alt+Delete dangerous hotkey
    let cad = CuaAction::Hotkey {
        target_hwnd: 0x4000,
        keys: vec!["Ctrl".into(), "Alt".into(), "Delete".into()],
        delivery_mode: CuaDeliveryMode::Background,
    };
    assert!(matches!(
        engine.execute_action(cad).await,
        Err(CuaError::DangerousHotkeyRejected(_))
    ));

    // Safe hotkey (Ctrl+C) permitted
    let ctrl_c = CuaAction::Hotkey {
        target_hwnd: 0x4000,
        keys: vec!["Ctrl".into(), "c".into()],
        delivery_mode: CuaDeliveryMode::Background,
    };
    assert!(engine.execute_action(ctrl_c).await.is_ok());
}

#[tokio::test]
async fn test_dangerous_hotkeys_exhaustive_matrix() {
    let mock = Arc::new(MockCuaDriver::new());
    mock.insert_window(CuaWindowInfo {
        hwnd: 0x5001,
        pid: 501,
        title: "Target".into(),
        class_name: "AppClass".into(),
        process_name: Some("notepad.exe".into()),
        bounds: CuaRect::new(100, 100, 800, 600),
        is_on_screen: true,
        is_minimized: false,
        z_index: 0,
        is_uwp_frame: false,
        uwp_app_pid: None,
    });

    let config = CuaConfig {
        permission_mode: PermissionMode::Bounded,
        process_allowlist: vec!["notepad.exe".into()],
        ..Default::default()
    };
    let engine = CuaEngine::new_with_driver(config, mock);

    let dangerous_cases = vec![
        vec!["Win", "L"],
        vec!["windows", "l"],
        vec!["Ctrl", "Alt", "Del"],
        vec!["control", "menu", "delete"],
        vec!["Win", "R"],
        vec!["WIN", "r"],
        vec!["Win", "X"],
        vec!["Ctrl", "Shift", "Esc"],
        vec!["ctrl", "shift", "escape"],
        vec!["Alt", "F4"],
    ];

    for keys in dangerous_cases {
        let action = CuaAction::Hotkey {
            target_hwnd: 0x5001,
            keys: keys.into_iter().map(String::from).collect(),
            delivery_mode: CuaDeliveryMode::Background,
        };
        let res = engine.execute_action(action).await;
        assert!(
            matches!(res, Err(CuaError::DangerousHotkeyRejected(_))),
            "Failed to reject dangerous hotkey"
        );
    }

    // Legitimate hotkeys must succeed
    let safe_cases = vec![
        vec!["Ctrl", "c"],
        vec!["Ctrl", "v"],
        vec!["Ctrl", "z"],
        vec!["Ctrl", "a"],
        vec!["Alt", "Tab"],
    ];

    for keys in safe_cases {
        let action = CuaAction::Hotkey {
            target_hwnd: 0x5001,
            keys: keys.into_iter().map(String::from).collect(),
            delivery_mode: CuaDeliveryMode::Background,
        };
        assert!(engine.execute_action(action).await.is_ok());
    }
}

// ===========================================================================
// 5. Client Coordinate Containment
// ===========================================================================

#[tokio::test]
async fn test_client_coordinate_containment_and_title_bar_exclusion() {
    let mock = Arc::new(MockCuaDriver::new());
    // Window bounds: [100, 100, 800, 600].
    // Client area starts at [108, 130, 784, 562].
    // Title bar region: y in [100..130).
    mock.insert_window(CuaWindowInfo {
        hwnd: 0x6001,
        pid: 601,
        title: "Target Window".into(),
        class_name: "AppClass".into(),
        process_name: Some("notepad.exe".into()),
        bounds: CuaRect::new(100, 100, 800, 600),
        is_on_screen: true,
        is_minimized: false,
        z_index: 0,
        is_uwp_frame: false,
        uwp_app_pid: None,
    });

    let config = CuaConfig {
        permission_mode: PermissionMode::Bounded,
        process_allowlist: vec!["notepad.exe".into()],
        ..Default::default()
    };
    let engine = CuaEngine::new_with_driver(config, mock);

    // 1. Inside client area: (200, 200) -> Allowed
    let inside_client = CuaAction::Click {
        target_hwnd: 0x6001,
        x: Some(200),
        y: Some(200),
        button: MouseButton::Left,
        click_count: 1,
        delivery_mode: CuaDeliveryMode::Background,
    };
    assert!(engine.execute_action(inside_client).await.is_ok());

    // 2. Title bar click: (200, 115) -> Rejected
    let title_bar_click = CuaAction::Click {
        target_hwnd: 0x6001,
        x: Some(200),
        y: Some(115),
        button: MouseButton::Left,
        click_count: 1,
        delivery_mode: CuaDeliveryMode::Background,
    };
    assert!(matches!(
        engine.execute_action(title_bar_click).await,
        Err(CuaError::CoordinateOutOfBounds { x: 200, y: 115 })
    ));

    // 3. Close button click: (885, 110) -> Rejected
    let close_button_click = CuaAction::Click {
        target_hwnd: 0x6001,
        x: Some(885),
        y: Some(110),
        button: MouseButton::Left,
        click_count: 1,
        delivery_mode: CuaDeliveryMode::Background,
    };
    assert!(matches!(
        engine.execute_action(close_button_click).await,
        Err(CuaError::CoordinateOutOfBounds { x: 885, y: 110 })
    ));

    // 4. Outside window bounds: (50, 50) -> Rejected
    let outside_bounds = CuaAction::Click {
        target_hwnd: 0x6001,
        x: Some(50),
        y: Some(50),
        button: MouseButton::Left,
        click_count: 1,
        delivery_mode: CuaDeliveryMode::Background,
    };
    assert!(matches!(
        engine.execute_action(outside_bounds).await,
        Err(CuaError::CoordinateOutOfBounds { x: 50, y: 50 })
    ));
}

// ===========================================================================
// 6. Engine-Level UIPI Enforcement Across All Actions
// ===========================================================================

#[tokio::test]
async fn test_engine_level_uipi_blocks_scroll_and_hotkey() {
    let mock = Arc::new(MockCuaDriver::new());
    mock.insert_window(CuaWindowInfo {
        hwnd: 0x7001,
        pid: 701,
        title: "Elevated Admin Console".into(),
        class_name: "AdminClass".into(),
        process_name: Some("notepad.exe".into()),
        bounds: CuaRect::new(100, 100, 800, 600),
        is_on_screen: true,
        is_minimized: false,
        z_index: 0,
        is_uwp_frame: false,
        uwp_app_pid: None,
    });

    let config = CuaConfig {
        permission_mode: PermissionMode::Bounded,
        process_allowlist: vec!["notepad.exe".into()],
        ..Default::default()
    };
    let engine = CuaEngine::new_with_driver(config, mock);

    // Set target window to High integrity RID (0x3000), agent is Medium (0x2000)
    engine.security_governor.set_simulated_agent_rid(0x2000);
    engine.security_governor.set_simulated_uipi(0x7001, 0x3000);

    // 1. Scroll must be blocked by UIPI
    let scroll = CuaAction::Scroll {
        target_hwnd: 0x7001,
        delta_x: 0,
        delta_y: 120,
        x: Some(200),
        y: Some(200),
    };
    let scroll_res = engine.execute_action(scroll).await;
    assert!(matches!(scroll_res, Err(CuaError::UipiBlocked(_))));

    // 2. Hotkey must be blocked by UIPI
    let hotkey = CuaAction::Hotkey {
        target_hwnd: 0x7001,
        keys: vec!["Ctrl".into(), "c".into()],
        delivery_mode: CuaDeliveryMode::Background,
    };
    let hotkey_res = engine.execute_action(hotkey).await;
    assert!(matches!(hotkey_res, Err(CuaError::UipiBlocked(_))));

    // 3. MoveCursor must be blocked by UIPI
    let move_cursor = CuaAction::MoveCursor {
        target_hwnd: 0x7001,
        x: 200,
        y: 200,
        delivery_mode: CuaDeliveryMode::Background,
    };
    let move_res = engine.execute_action(move_cursor).await;
    assert!(matches!(move_res, Err(CuaError::UipiBlocked(_))));
}

#[tokio::test]
async fn test_liva_desktop_blocked_in_all_modes() {
    use liva_cua::security::KERNEL_PROCESS_DENYLIST;
    assert!(KERNEL_PROCESS_DENYLIST.contains(&"liva-desktop.exe"));
    assert!(KERNEL_PROCESS_DENYLIST.contains(&"liva-native-core.exe"));

    let mock = Arc::new(MockCuaDriver::new());
    for (idx, proc_name) in ["liva-desktop.exe", "liva-native-core.exe"]
        .iter()
        .enumerate()
    {
        let hwnd = 0x8100 + idx as u64;
        mock.insert_window(CuaWindowInfo {
            hwnd,
            pid: 810 + idx as u32,
            title: "LIVA".into(),
            class_name: "TauriWindow".into(),
            process_name: Some((*proc_name).into()),
            bounds: CuaRect::new(100, 100, 800, 600),
            is_on_screen: true,
            is_minimized: false,
            z_index: 0,
            is_uwp_frame: false,
            uwp_app_pid: None,
        });

        for mode in [
            PermissionMode::Standard,
            PermissionMode::Bounded,
            PermissionMode::Unrestricted,
        ] {
            let engine = CuaEngine::new_with_driver(
                CuaConfig {
                    permission_mode: mode,
                    process_allowlist: vec![(*proc_name).into()],
                    kill_switch_enabled: false,
                    ..Default::default()
                },
                mock.clone(),
            );
            let res = engine
                .execute_action(CuaAction::BringToFront { target_hwnd: hwnd })
                .await;
            assert!(
                matches!(res, Err(CuaError::PermissionDenied(_))),
                "{proc_name} must be denied in {mode:?}"
            );
        }
    }
}

#[tokio::test]
async fn test_standard_mode_enforces_protected_denylist() {
    let mock = Arc::new(MockCuaDriver::new());
    for (idx, (proc_name, class_name, title)) in [
        ("consent.exe", "#32770", "User Account Control"),
        ("bitwarden.exe", "Chrome_WidgetWin_1", "Bitwarden"),
        ("lsass.exe", "Hidden", "LSA"),
        ("liva-desktop.exe", "TauriWindow", "LIVA Dashboard"),
    ]
    .iter()
    .enumerate()
    {
        let hwnd = 0x8200 + idx as u64;
        mock.insert_window(CuaWindowInfo {
            hwnd,
            pid: 820 + idx as u32,
            title: (*title).into(),
            class_name: (*class_name).into(),
            process_name: Some((*proc_name).into()),
            bounds: CuaRect::new(0, 0, 800, 600),
            is_on_screen: true,
            is_minimized: false,
            z_index: 0,
            is_uwp_frame: false,
            uwp_app_pid: None,
        });

        let engine = CuaEngine::new_with_driver(
            CuaConfig {
                permission_mode: PermissionMode::Standard,
                kill_switch_enabled: false,
                ..Default::default()
            },
            mock.clone(),
        );
        for action in [
            CuaAction::BringToFront { target_hwnd: hwnd },
            CuaAction::RestoreWindow { target_hwnd: hwnd },
        ] {
            assert!(
                matches!(
                    engine.execute_action(action).await,
                    Err(CuaError::PermissionDenied(_))
                ),
                "Standard mode must deny protected window {proc_name}"
            );
        }
    }

    // Normal allowlisted/non-protected app (notepad.exe) remains permitted for RestoreWindow in Standard
    mock.insert_window(CuaWindowInfo {
        hwnd: 0x8299,
        pid: 899,
        title: "Notepad".into(),
        class_name: "Notepad".into(),
        process_name: Some("notepad.exe".into()),
        bounds: CuaRect::new(100, 100, 800, 600),
        is_on_screen: true,
        is_minimized: false,
        z_index: 0,
        is_uwp_frame: false,
        uwp_app_pid: None,
    });
    let engine = CuaEngine::new_with_driver(
        CuaConfig {
            permission_mode: PermissionMode::Standard,
            kill_switch_enabled: false,
            ..Default::default()
        },
        mock,
    );
    assert!(engine
        .execute_action(CuaAction::RestoreWindow {
            target_hwnd: 0x8299
        })
        .await
        .is_ok());
}

#[tokio::test]
async fn test_press_key_sequence_blocks_dangerous_modifier_combinations() {
    let mock = Arc::new(MockCuaDriver::new());
    mock.insert_window(CuaWindowInfo {
        hwnd: 0x8300,
        pid: 830,
        title: "Notepad".into(),
        class_name: "Notepad".into(),
        process_name: Some("notepad.exe".into()),
        bounds: CuaRect::new(100, 100, 800, 600),
        is_on_screen: true,
        is_minimized: false,
        z_index: 0,
        is_uwp_frame: false,
        uwp_app_pid: None,
    });

    let engine = CuaEngine::new_with_driver(
        CuaConfig {
            permission_mode: PermissionMode::Bounded,
            process_allowlist: vec!["notepad.exe".into()],
            kill_switch_enabled: false,
            ..Default::default()
        },
        mock,
    );

    let press = |key: &str, down: bool| CuaAction::PressKey {
        target_hwnd: 0x8300,
        key: key.to_string(),
        down,
        delivery_mode: CuaDeliveryMode::Background,
    };

    // 1. Win down + r down -> DangerousHotkeyRejected; releasing Win allows 'r'
    assert!(engine.execute_action(press("Win", true)).await.is_ok());
    assert!(matches!(
        engine.execute_action(press("r", true)).await,
        Err(CuaError::DangerousHotkeyRejected(_))
    ));
    assert!(engine.execute_action(press("Win", false)).await.is_ok());
    assert!(engine.execute_action(press("r", true)).await.is_ok());
    assert!(engine.execute_action(press("r", false)).await.is_ok());

    // 2. Alt down + F4 down -> DangerousHotkeyRejected
    assert!(engine.execute_action(press("Alt", true)).await.is_ok());
    assert!(matches!(
        engine.execute_action(press("F4", true)).await,
        Err(CuaError::DangerousHotkeyRejected(_))
    ));
    assert!(engine.execute_action(press("Alt", false)).await.is_ok());

    // 3. Ctrl down + Alt down + Delete down -> DangerousHotkeyRejected
    assert!(engine.execute_action(press("Ctrl", true)).await.is_ok());
    assert!(engine.execute_action(press("Alt", true)).await.is_ok());
    assert!(matches!(
        engine.execute_action(press("Delete", true)).await,
        Err(CuaError::DangerousHotkeyRejected(_))
    ));
    assert!(engine.execute_action(press("Alt", false)).await.is_ok());
    assert!(engine.execute_action(press("Ctrl", false)).await.is_ok());
}

// ===========================================================================
// C38: LIVA Self-PID & Self-Window Protection
// ===========================================================================

#[tokio::test]
async fn c38_self_pid_window_blocked_across_all_modes_even_without_process_name() {
    let self_pid = std::process::id();
    let extra_self_pid = self_pid.saturating_add(77_777);
    let mock = Arc::new(MockCuaDriver::new());

    // 1. Self PID with process_name = None (e.g. OpenProcess failed or unnamed dialog)
    mock.insert_window(CuaWindowInfo {
        hwnd: 0xC381,
        pid: self_pid,
        title: "Xác nhận".into(),
        class_name: "#32770".into(),
        process_name: None,
        bounds: CuaRect::new(100, 100, 600, 400),
        is_on_screen: true,
        is_minimized: false,
        z_index: 0,
        is_uwp_frame: false,
        uwp_app_pid: None,
    });

    // 2. Self PID with spoofed/renamed benign executable name
    mock.insert_window(CuaWindowInfo {
        hwnd: 0xC382,
        pid: self_pid,
        title: "Renamed Binary".into(),
        class_name: "TauriWindow".into(),
        process_name: Some("notepad.exe".into()),
        bounds: CuaRect::new(100, 100, 600, 400),
        is_on_screen: true,
        is_minimized: false,
        z_index: 1,
        is_uwp_frame: false,
        uwp_app_pid: None,
    });

    // 3. UWP host wrapping self PID
    mock.insert_window(CuaWindowInfo {
        hwnd: 0xC383,
        pid: 4242,
        title: "Hosted Self".into(),
        class_name: "ApplicationFrameWindow".into(),
        process_name: Some("ApplicationFrameHost.exe".into()),
        bounds: CuaRect::new(100, 100, 600, 400),
        is_on_screen: true,
        is_minimized: false,
        z_index: 2,
        is_uwp_frame: true,
        uwp_app_pid: Some(self_pid),
    });

    // 4. Extra registered self PID
    mock.insert_window(CuaWindowInfo {
        hwnd: 0xC384,
        pid: extra_self_pid,
        title: "Helper Window".into(),
        class_name: "Helper".into(),
        process_name: Some("notepad.exe".into()),
        bounds: CuaRect::new(100, 100, 600, 400),
        is_on_screen: true,
        is_minimized: false,
        z_index: 3,
        is_uwp_frame: false,
        uwp_app_pid: None,
    });

    // 5. Legitimate external Notepad window (positive control)
    mock.insert_window(CuaWindowInfo {
        hwnd: 0xC389,
        pid: self_pid.saturating_add(12_345),
        title: "Untitled - Notepad".into(),
        class_name: "Notepad".into(),
        process_name: Some("notepad.exe".into()),
        bounds: CuaRect::new(100, 100, 600, 400),
        is_on_screen: true,
        is_minimized: false,
        z_index: 4,
        is_uwp_frame: false,
        uwp_app_pid: None,
    });

    for mode in [
        PermissionMode::Standard,
        PermissionMode::Bounded,
        PermissionMode::Unrestricted,
    ] {
        let engine = CuaEngine::new_with_driver(
            CuaConfig {
                permission_mode: mode,
                process_allowlist: vec![
                    "notepad.exe".into(),
                    "ApplicationFrameHost.exe".into(),
                    "liva-desktop.exe".into(),
                ],
                kill_switch_enabled: false,
                ..Default::default()
            },
            mock.clone(),
        );
        engine
            .security_governor
            .add_protected_self_pid(extra_self_pid);

        for self_hwnd in [0xC381_u64, 0xC382, 0xC383, 0xC384] {
            for action in [
                CuaAction::BringToFront {
                    target_hwnd: self_hwnd,
                },
                CuaAction::RestoreWindow {
                    target_hwnd: self_hwnd,
                },
                CuaAction::Click {
                    target_hwnd: self_hwnd,
                    x: Some(300),
                    y: Some(250),
                    button: MouseButton::Left,
                    click_count: 1,
                    delivery_mode: CuaDeliveryMode::Foreground,
                },
                CuaAction::TypeText {
                    target_hwnd: self_hwnd,
                    text: "\n".into(),
                    delivery_mode: CuaDeliveryMode::Foreground,
                },
                CuaAction::PressKey {
                    target_hwnd: self_hwnd,
                    key: "Enter".into(),
                    down: true,
                    delivery_mode: CuaDeliveryMode::Foreground,
                },
            ] {
                let res = engine.execute_action(action).await;
                assert!(
                    matches!(res, Err(CuaError::PermissionDenied(_))),
                    "Self-owned HWND {self_hwnd:#x} must be refused in {mode:?}, got {res:?}"
                );
            }
        }

        // Positive control: external Notepad still works for BringToFront in all modes
        // and Click in Bounded/Unrestricted modes.
        let btf_ext = engine
            .execute_action(CuaAction::BringToFront {
                target_hwnd: 0xC389,
            })
            .await;
        assert!(
            btf_ext.is_ok(),
            "External Notepad BringToFront must stay allowed in {mode:?}, got {btf_ext:?}"
        );
        if mode != PermissionMode::Standard {
            let click_ext = engine
                .execute_action(CuaAction::Click {
                    target_hwnd: 0xC389,
                    x: Some(300),
                    y: Some(250),
                    button: MouseButton::Left,
                    click_count: 1,
                    delivery_mode: CuaDeliveryMode::Background,
                })
                .await;
            assert!(
                click_ext.is_ok(),
                "External Notepad Click must stay allowed in {mode:?}, got {click_ext:?}"
            );
        }
    }
}

#[tokio::test]
async fn c38_self_liva_process_names_blocked_across_windows_and_unix_paths() {
    use liva_cua::security::{extract_base_filename, is_self_liva_process_name};

    assert_eq!(
        extract_base_filename(r"C:\Program Files\LIVA\liva-desktop.exe"),
        "liva-desktop.exe"
    );
    assert_eq!(
        extract_base_filename("/usr/local/bin/liva-cup-bridge"),
        "liva-cup-bridge"
    );
    assert_eq!(extract_base_filename(r"\\\"), "");

    for path in [
        r"C:\Program Files\LIVA\liva-desktop.exe",
        r"D:\bin\LIVA-NATIVE-CORE.EXE",
        r"C:\LIVA\Lyra.exe",
        "/opt/liva/liva-cup-bridge",
        "liva-cup-bridge.exe",
    ] {
        assert!(
            is_self_liva_process_name(path),
            "{path} must be recognized as a protected LIVA process"
        );
    }
    assert!(!is_self_liva_process_name(r"C:\Windows\notepad.exe"));

    let mock = Arc::new(MockCuaDriver::new());
    for (idx, proc_path) in [
        r"C:\Program Files\LIVA\liva-desktop.exe",
        r"C:\LIVA\Lyra.exe",
        "/usr/local/bin/liva-cup-bridge",
    ]
    .iter()
    .enumerate()
    {
        let hwnd = 0xC390 + idx as u64;
        mock.insert_window(CuaWindowInfo {
            hwnd,
            pid: 99_100 + idx as u32,
            title: "Dialog".into(),
            class_name: "#32770".into(),
            process_name: Some((*proc_path).into()),
            bounds: CuaRect::new(100, 100, 600, 400),
            is_on_screen: true,
            is_minimized: false,
            z_index: idx,
            is_uwp_frame: false,
            uwp_app_pid: None,
        });

        let engine = CuaEngine::new_with_driver(
            CuaConfig {
                permission_mode: PermissionMode::Unrestricted,
                kill_switch_enabled: false,
                ..Default::default()
            },
            mock.clone(),
        );
        let res = engine
            .execute_action(CuaAction::Click {
                target_hwnd: hwnd,
                x: Some(300),
                y: Some(250),
                button: MouseButton::Left,
                click_count: 1,
                delivery_mode: CuaDeliveryMode::Background,
            })
            .await;
        assert!(
            matches!(res, Err(CuaError::PermissionDenied(_))),
            "{proc_path} must be refused in Unrestricted mode, got {res:?}"
        );
    }
}

#[tokio::test]
async fn c38_inspect_ui_tree_perceive_and_list_windows_exclude_self_pid() {
    let self_pid = std::process::id();
    let ext_pid = self_pid.saturating_add(54_321);
    let mock = Arc::new(MockCuaDriver::new());

    mock.insert_window(CuaWindowInfo {
        hwnd: 0xC3A1,
        pid: self_pid,
        title: "Lyra — Xác nhận".into(),
        class_name: "#32770".into(),
        process_name: None,
        bounds: CuaRect::new(100, 100, 500, 300),
        is_on_screen: true,
        is_minimized: false,
        z_index: 0,
        is_uwp_frame: false,
        uwp_app_pid: None,
    });
    mock.insert_window(CuaWindowInfo {
        hwnd: 0xC3A2,
        pid: ext_pid,
        title: "Notepad".into(),
        class_name: "Notepad".into(),
        process_name: Some("notepad.exe".into()),
        bounds: CuaRect::new(100, 100, 800, 600),
        is_on_screen: true,
        is_minimized: false,
        z_index: 1,
        is_uwp_frame: false,
        uwp_app_pid: None,
    });

    let engine = CuaEngine::new_with_driver(
        CuaConfig {
            permission_mode: PermissionMode::Unrestricted,
            kill_switch_enabled: false,
            ..Default::default()
        },
        mock,
    );

    let listed = engine.list_windows(None).await.expect("list_windows ok");
    assert!(
        listed.iter().all(|w| w.hwnd != 0xC3A1 && w.pid != self_pid),
        "list_windows must hide LIVA's own windows"
    );
    assert!(
        listed.iter().any(|w| w.hwnd == 0xC3A2),
        "list_windows must still expose external windows"
    );

    assert!(matches!(
        engine.inspect_ui_tree(0xC3A1).await,
        Err(CuaError::PermissionDenied(_))
    ));
    assert!(matches!(
        engine.perceive_target(0xC3A1, None).await,
        Err(CuaError::PermissionDenied(_))
    ));
    assert!(engine.inspect_ui_tree(0xC3A2).await.is_ok());
}

#[cfg(windows)]
#[tokio::test]
async fn c38_live_win32_self_hwnd_and_owned_popup_rejected_across_driver_and_input() {
    use liva_cua::input::validate_window_and_uipi;
    use liva_cua::security::ensure_hwnd_not_self_owned;
    use liva_cua::traits::CuaDriverTrait;
    use liva_cua::Win32CuaDriver;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WS_OVERLAPPEDWINDOW, WS_POPUP,
    };

    let class_name: Vec<u16> = "STATIC\0".encode_utf16().collect();
    let owner_title: Vec<u16> = "LIVA C38 Test Owner\0".encode_utf16().collect();
    let popup_title: Vec<u16> = "LIVA C38 Test Dialog\0".encode_utf16().collect();

    let owner_hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            owner_title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            200,
            120,
            0,
            0,
            0,
            std::ptr::null(),
        )
    };
    assert_ne!(owner_hwnd, 0, "CreateWindowExW owner window must succeed");

    let popup_hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            popup_title.as_ptr(),
            WS_POPUP,
            10,
            10,
            160,
            90,
            owner_hwnd,
            0,
            0,
            std::ptr::null(),
        )
    };
    assert_ne!(popup_hwnd, 0, "CreateWindowExW owned popup must succeed");

    let owner_u64 = owner_hwnd as usize as u64;
    let popup_u64 = popup_hwnd as usize as u64;

    let res = async {
        assert!(matches!(
            ensure_hwnd_not_self_owned(owner_u64),
            Err(CuaError::PermissionDenied(_))
        ));
        assert!(matches!(
            ensure_hwnd_not_self_owned(popup_u64),
            Err(CuaError::PermissionDenied(_))
        ));
        assert!(matches!(
            validate_window_and_uipi(popup_u64),
            Err(CuaError::PermissionDenied(_))
        ));

        let driver = Win32CuaDriver::new();
        assert!(matches!(
            driver
                .dispatch_action(CuaAction::Click {
                    target_hwnd: popup_u64,
                    x: Some(20),
                    y: Some(20),
                    button: MouseButton::Left,
                    click_count: 1,
                    delivery_mode: CuaDeliveryMode::Background,
                })
                .await,
            Err(CuaError::PermissionDenied(_))
        ));
        assert!(matches!(
            driver
                .dispatch_action(CuaAction::BringToFront {
                    target_hwnd: owner_u64,
                })
                .await,
            Err(CuaError::PermissionDenied(_))
        ));
        assert!(matches!(
            driver.restore_window(owner_u64).await,
            Err(CuaError::PermissionDenied(_))
        ));
        assert!(matches!(
            driver.inspect_ui_tree(popup_u64).await,
            Err(CuaError::PermissionDenied(_))
        ));
    }
    .await;

    unsafe {
        DestroyWindow(popup_hwnd);
        DestroyWindow(owner_hwnd);
    }
    res
}
