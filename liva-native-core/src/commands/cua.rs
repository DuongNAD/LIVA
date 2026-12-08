//! Miền lệnh `cua:*` — Desktop Automation, Window Inspection, Kill-Switch & Audit.
//!
//! Exposes native CUA capabilities to Tauri IPC with fail-closed authorization,
//! structured JSON serialization, and machine-readable error mapping.

use crate::AppState;
use crate::visual_memory::DEFAULT_MAX_TEXT_CHARS;
use crate::visual_memory::policy::{DetailedPolicyDecision, PrivacyPolicy};
use crate::visual_memory::uia_win::{
    CapturedWindowText, OnDemandUiaOptions, WindowReadError, WindowTargetMetadata,
    read_window_metadata, walk_window_uia_text,
};
use liva_cua::audit::{AuditQueryFilter, CuaAuditStore, SecurityVerdict};
use liva_cua::execution::{ExecutionProfile, ProfileAction, ProfilePlan};
use liva_cua::overlay::{
    ShowMeOverlayRequest, clamp_overlay_border_width_px, clamp_overlay_duration_ms,
    clamp_overlay_padding_px,
};
use liva_cua::perception::types::UiRole;
use liva_cua::security::SELF_LIVA_PROCESS_DENYLIST;
use liva_cua::types::{
    CuaAction, CuaDeliveryMode, CuaError, CuaWindowInfo, MouseButton, PermissionMode,
    WindowStateVerdict,
};
use liva_cua::uia_finder::{
    UiaFindOptions, UiaFindQuery, UiaSearchReport, enable_per_monitor_dpi_awareness,
    find_open_window, find_uia_elements_in_window,
};
use serde_json::{Value, json};
use std::sync::Arc;

/// Maps a `CuaError` into a structured, machine-readable JSON string.
pub fn map_cua_error(err: CuaError) -> String {
    json!({
        "error": {
            "code": err.error_code(),
            "message": err.to_string(),
            "subsystem": "cua"
        }
    })
    .to_string()
}

/// Helper for invalid request parameters.
pub fn map_invalid_param(msg: &str) -> String {
    json!({
        "error": {
            "code": "invalid_parameter",
            "message": msg,
            "subsystem": "cua"
        }
    })
    .to_string()
}

/// Dispatches a CUA domain command verb.
pub async fn handle(state: Arc<AppState>, verb: &str, payload: Value) -> Result<Value, String> {
    match verb {
        "list_windows" => list_windows(state, payload).await,
        "execute_action" => execute_action(state, payload).await,
        "emergency_stop" => emergency_stop(state, payload).await,
        "reset_emergency_stop" => reset_emergency_stop(state).await,
        "set_mode" => set_mode(state, payload).await,
        "get_status" => get_status(state).await,
        "query_audit_logs" => query_audit_logs(state, payload).await,
        "inspect_ui_tree" => inspect_ui_tree(state, payload).await,
        "show_me" => show_me(state, payload).await,
        "read_window_text" => read_window_text(state, payload).await,
        "execute_som_action" => execute_som_action(state, payload).await,
        "run_profile" => run_profile(state, payload).await,
        "list_devices" => list_devices(state, payload).await,
        _ => Err(format!("Unknown command: cua:{verb}")),
    }
}

async fn list_windows(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let filter_pid = payload
        .get("filter_pid")
        .and_then(|v| v.as_u64())
        .map(|p| p as u32);

    let windows = state
        .cua
        .list_windows(filter_pid)
        .await
        .map_err(map_cua_error)?;

    Ok(json!({ "windows": windows }))
}

async fn execute_action(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    // Accepts either wrapped { "action": { ... } } or flattened action object
    let action_value = match payload.get("action") {
        Some(v) if v.is_object() => v.clone(),
        _ => payload,
    };
    let action: CuaAction = serde_json::from_value(action_value)
        .map_err(|e| map_invalid_param(&format!("Failed to parse CuaAction: {e}")))?;

    let result = state
        .cua
        .execute_action(action)
        .await
        .map_err(map_cua_error)?;

    Ok(json!({ "result": result }))
}

async fn emergency_stop(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    if payload
        .get("reset")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return Err(map_invalid_param(
            "Resetting emergency halt is not allowed via 'cua:emergency_stop'; use 'cua:reset_emergency_stop' from Dashboard",
        ));
    }

    let start = std::time::Instant::now();
    state.cua.trigger_emergency_halt().map_err(map_cua_error)?;
    let latency_ms = start.elapsed().as_millis() as u64;

    Ok(json!({
        "halted": true,
        "latency_ms": latency_ms
    }))
}

async fn reset_emergency_stop(state: Arc<AppState>) -> Result<Value, String> {
    state.cua.reset_emergency_halt().map_err(map_cua_error)?;
    Ok(json!({
        "halted": false,
        "reset": true
    }))
}

async fn set_mode(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let mode_str = payload
        .get("mode")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            map_invalid_param(
                "Missing 'mode' field (expected 'Standard', 'Bounded', or 'Unrestricted')",
            )
        })?;

    let mode = match mode_str.to_ascii_lowercase().as_str() {
        "standard" => PermissionMode::Standard,
        "bounded" => PermissionMode::Bounded,
        "unrestricted" => PermissionMode::Unrestricted,
        other => {
            return Err(map_invalid_param(&format!(
                "Invalid permission mode: '{other}'"
            )));
        }
    };

    state
        .cua
        .set_permission_mode(mode)
        .await
        .map_err(map_cua_error)?;

    if let Some(allowlist_arr) = payload.get("allowlist").and_then(|v| v.as_array()) {
        let new_allowlist: Vec<String> = allowlist_arr
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect();
        state
            .cua
            .security_governor
            .set_allowlist(new_allowlist.clone());
        return Ok(json!({
            "mode": mode,
            "allowlist": new_allowlist,
            "updated": true
        }));
    }

    Ok(json!({
        "mode": mode,
        "updated": true
    }))
}

async fn get_status(state: Arc<AppState>) -> Result<Value, String> {
    let status = state.cua.get_status().await;
    Ok(json!({
        "mode": status.permission_mode,
        "halted": status.is_halted,
        "active_actions": status.active_actions,
        "total_actions_executed": status.total_actions_executed,
        "uptime_seconds": status.uptime_seconds
    }))
}

async fn query_audit_logs(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let limit = payload.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;
    let offset = payload.get("offset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let session_id = payload
        .get("session_id")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let action_type = payload
        .get("action_type")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let process_name = payload
        .get("process_name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let verdict_str = payload
        .get("security_verdict")
        .or_else(|| payload.get("verdict"))
        .and_then(|v| v.as_str());

    let security_verdict = match verdict_str {
        Some(v) => Some(
            v.parse::<SecurityVerdict>()
                .map_err(|e| map_invalid_param(&e))?,
        ),
        None => None,
    };

    let start_timestamp_ms = payload.get("start_timestamp_ms").and_then(|v| v.as_u64());
    let end_timestamp_ms = payload.get("end_timestamp_ms").and_then(|v| v.as_u64());

    let filter = AuditQueryFilter {
        session_id,
        action_type,
        security_verdict,
        process_name,
        start_timestamp_ms,
        end_timestamp_ms,
        limit: Some(limit),
        offset: Some(offset),
    };

    // Primary: Query SQLite WAL via spawn_blocking
    let db_res = tokio::task::spawn_blocking({
        let state = state.clone();
        let filter = filter.clone();
        move || -> Result<liva_cua::audit::AuditQueryResult, String> {
            let conn = state
                .db
                .readers
                .get()
                .map_err(|e| format!("Failed to acquire reader: {e}"))?;
            CuaAuditStore::query(&conn, &filter).map_err(|e| format!("SQLite query failed: {e}"))
        }
    })
    .await;

    match db_res {
        Ok(Ok(query_res)) => Ok(json!({
            "events": query_res.events,
            "total_matched": query_res.total_matched,
            "limit": query_res.limit,
            "offset": query_res.offset,
            "source": "sqlite_wal"
        })),
        _ => {
            // Secondary Fallback: Read from lock-free RAM ring buffer
            let recent_arcs = state.cua.audit_recorder.get_recent(limit);
            let events: Vec<liva_cua::audit::CuaAuditEvent> =
                recent_arcs.into_iter().map(|arc| (*arc).clone()).collect();
            let total = events.len();
            Ok(json!({
                "events": events,
                "total_matched": total,
                "limit": limit,
                "offset": offset,
                "source": "ring_buffer"
            }))
        }
    }
}

async fn inspect_ui_tree(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let hwnd = payload
        .get("target_hwnd")
        .or_else(|| payload.get("hwnd"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);

    let fallback_roi = payload
        .get("fallback_roi")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if fallback_roi {
        let perception = state
            .cua
            .perceive_target(hwnd, None)
            .await
            .map_err(map_cua_error)?;
        return Ok(json!({ "perception": perception }));
    }

    let tree = state
        .cua
        .inspect_ui_tree(hwnd)
        .await
        .map_err(map_cua_error)?;

    let som_elements = tree.interactive_elements();
    let som_prompt = tree.format_som_prompt();

    Ok(json!({
        "tree": tree,
        "som_elements": som_elements,
        "som_prompt": som_prompt,
        "interactive_count": tree.interactive_count,
        "total_nodes": tree.total_nodes
    }))
}

async fn execute_som_action(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let hwnd = payload
        .get("target_hwnd")
        .or_else(|| payload.get("hwnd"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);

    let som_index = payload
        .get("som_index")
        .or_else(|| payload.get("target_som_id"))
        .and_then(|v| v.as_u64())
        .map(|v| v as usize)
        .ok_or_else(|| map_invalid_param("Missing 'som_index' or 'target_som_id' parameter"))?;

    let tree = state
        .cua
        .inspect_ui_tree(hwnd)
        .await
        .map_err(map_cua_error)?;

    let action_str = payload
        .get("action")
        .and_then(|v| v.as_str())
        .unwrap_or("click");

    let delivery_mode = payload
        .get("delivery_mode")
        .and_then(|v| serde_json::from_value::<CuaDeliveryMode>(v.clone()).ok())
        .unwrap_or(CuaDeliveryMode::Background);

    let action_template = match action_str.to_ascii_lowercase().as_str() {
        "click" => {
            let button = payload
                .get("button")
                .and_then(|v| serde_json::from_value::<MouseButton>(v.clone()).ok())
                .unwrap_or(MouseButton::Left);
            let click_count = payload
                .get("click_count")
                .and_then(|v| v.as_u64())
                .unwrap_or(1) as u32;
            CuaAction::Click {
                target_hwnd: hwnd,
                x: None,
                y: None,
                button,
                click_count,
                delivery_mode,
            }
        }
        "double_click" => CuaAction::Click {
            target_hwnd: hwnd,
            x: None,
            y: None,
            button: MouseButton::Left,
            click_count: 2,
            delivery_mode,
        },
        "hover" | "move" | "move_cursor" => CuaAction::MoveCursor {
            target_hwnd: hwnd,
            x: 0,
            y: 0,
            delivery_mode,
        },
        "type" | "type_text" => {
            let text = payload
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            CuaAction::TypeText {
                target_hwnd: hwnd,
                text,
                delivery_mode,
            }
        }
        "scroll" => {
            let delta_x = payload.get("delta_x").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let delta_y = payload
                .get("delta_y")
                .and_then(|v| v.as_i64())
                .unwrap_or(-120) as i32;
            CuaAction::Scroll {
                target_hwnd: hwnd,
                delta_x,
                delta_y,
                x: None,
                y: None,
            }
        }
        _ => {
            if let Some(act) = payload.get("action_template").cloned() {
                serde_json::from_value::<CuaAction>(act)
                    .map_err(|e| map_invalid_param(&format!("Invalid action_template: {e}")))?
            } else {
                return Err(map_invalid_param(&format!(
                    "Unsupported action type: '{action_str}'"
                )));
            }
        }
    };

    let resolved_action = state
        .cua
        .resolve_som_action(&tree, som_index, action_template)
        .map_err(map_cua_error)?;

    let result = state
        .cua
        .execute_action(resolved_action.clone())
        .await
        .map_err(map_cua_error)?;

    Ok(json!({
        "result": result,
        "resolved_action": resolved_action,
        "som_index": som_index
    }))
}

async fn run_profile(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let profile_plan: Result<ProfilePlan, _> = if let Some(plan_val) = payload.get("plan").cloned()
    {
        serde_json::from_value(plan_val)
    } else {
        serde_json::from_value(payload.clone()).or_else(|_| {
            let profile_str = payload
                .get("profile")
                .and_then(|v| v.as_str())
                .unwrap_or("flash");
            let profile = match profile_str.to_ascii_lowercase().as_str() {
                "pro" => ExecutionProfile::Pro,
                _ => ExecutionProfile::Flash,
            };
            let plan_id = payload
                .get("plan_id")
                .and_then(|v| v.as_str())
                .unwrap_or("plan_default")
                .to_string();
            let session_id = payload
                .get("session_id")
                .and_then(|v| v.as_str())
                .unwrap_or("session_default")
                .to_string();
            let target_hwnd = payload
                .get("target_hwnd")
                .or_else(|| payload.get("hwnd"))
                .and_then(|v| v.as_u64());

            let steps: Vec<ProfileAction> = payload
                .get("steps")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();

            let mut plan = ProfilePlan::new(plan_id, session_id, profile);
            if let Some(hwnd) = target_hwnd {
                plan = plan.with_target_hwnd(hwnd);
            }
            plan = plan.with_steps(steps);
            Ok(plan)
        })
    };

    let plan = profile_plan
        .map_err(|e| map_invalid_param(&format!("Failed to build ProfilePlan: {e}")))?;

    let result = state
        .cua
        .run_profile_plan(plan, None)
        .await
        .map_err(map_cua_error)?;

    Ok(json!({ "result": result }))
}

async fn list_devices(state: Arc<AppState>, _payload: Value) -> Result<Value, String> {
    let windows = state.cua.list_windows(None).await.unwrap_or_default();

    let mut android_devices = Vec::new();
    if let Ok(output) = tokio::process::Command::new("adb")
        .args(["devices", "-l"])
        .output()
        .await
    {
        if output.status.success() {
            let out_str = String::from_utf8_lossy(&output.stdout);
            android_devices = liva_cua::adb::parse_adb_devices(&out_str);
        }
    }

    Ok(json!({
        "windows": windows,
        "android_devices": android_devices,
        "count": {
            "windows": windows.len(),
            "android_devices": android_devices.len()
        }
    }))
}

fn parse_show_me_role(raw: &str) -> Result<UiRole, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "button" | "splitbutton" => Ok(UiRole::Button),
        "edit" | "textfield" | "text_field" | "input" => Ok(UiRole::Edit),
        "text" | "statictext" | "label" => Ok(UiRole::Text),
        "checkbox" | "check_box" => Ok(UiRole::CheckBox),
        "radiobutton" | "radio_button" => Ok(UiRole::RadioButton),
        "combobox" | "combo_box" | "dropdown" => Ok(UiRole::ComboBox),
        "listbox" | "list_box" => Ok(UiRole::ListBox),
        "listitem" | "list_item" => Ok(UiRole::ListItem),
        "menuitem" | "menu_item" => Ok(UiRole::MenuItem),
        "tabitem" | "tab_item" | "tab" => Ok(UiRole::TabItem),
        "scrollbar" | "scroll_bar" => Ok(UiRole::ScrollBar),
        "slider" => Ok(UiRole::Slider),
        "hyperlink" | "link" => Ok(UiRole::Hyperlink),
        "image" => Ok(UiRole::Image),
        "progressbar" | "progress_bar" => Ok(UiRole::ProgressBar),
        "window" => Ok(UiRole::Window),
        "dialog" => Ok(UiRole::Dialog),
        "pane" => Ok(UiRole::Pane),
        "group" => Ok(UiRole::Group),
        "custom" => Ok(UiRole::Custom),
        other => Err(map_invalid_param(&format!(
            "Unsupported 'role' for cua:show_me: '{other}'"
        ))),
    }
}

fn show_me_window_hints(hint: &str) -> (Vec<&str>, Vec<&str>) {
    match hint.trim().to_ascii_lowercase().as_str() {
        "notepad" => (vec!["notepad.exe", "notepad"], vec![]),
        "settings" => (
            vec!["systemsettings.exe", "settings", "cài đặt"],
            vec!["ApplicationFrameWindow"],
        ),
        "explorer" | "file explorer" => {
            (vec!["explorer.exe", "file explorer"], vec!["CabinetWClass"])
        }
        "control" | "control panel" => (
            vec!["control panel", "all control panel items"],
            vec!["CabinetWClass"],
        ),
        _ => (vec![hint.trim()], vec![]),
    }
}

fn is_show_me_dismiss_request(payload: &Value) -> bool {
    if payload
        .get("dismiss")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return true;
    }
    matches!(
        payload
            .get("action")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref(),
        Some("dismiss" | "hide" | "clear" | "off")
    )
}

/// K63 (N75 bước 2): Lệnh chỉ-đọc `cua:show_me`.
///
/// Tìm phần tử UIA bằng bộ tìm chỉ-đọc K39 rồi vẽ khung nổi bật click-xuyên-qua, luôn ở trên,
/// tự tắt sau thời gian cố định hoặc tắt ngay khi gửi `{ "dismiss": true }`.
/// Tuyệt đối KHÔNG gọi `execute_action`, KHÔNG gửi sự kiện chuột/phím và KHÔNG đổi focus.
async fn show_me(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let cua = Arc::clone(&state.cua);
    show_me_with_resolver(
        &cua,
        payload,
        |hwnd_opt, hint_opt| {
            let cua_inner = Arc::clone(&cua);
            async move {
                if let Some(hwnd) = hwnd_opt {
                    match cua_inner.driver().inspect_window(hwnd).await? {
                        WindowStateVerdict::Valid {
                            hwnd,
                            pid,
                            title,
                            bounds,
                            window_info,
                        } => Ok(window_info.unwrap_or(CuaWindowInfo {
                            hwnd,
                            pid,
                            title,
                            class_name: String::new(),
                            process_name: None,
                            bounds,
                            is_on_screen: true,
                            is_minimized: false,
                            z_index: 0,
                            is_uwp_frame: false,
                            uwp_app_pid: None,
                        })),
                        WindowStateVerdict::Minimized { hwnd, .. } => {
                            Err(CuaError::WindowMinimized(hwnd))
                        }
                        WindowStateVerdict::Hidden { hwnd } => Err(CuaError::WindowHidden(hwnd)),
                        WindowStateVerdict::NotFound { hwnd } => {
                            Err(CuaError::WindowNotFound(hwnd))
                        }
                    }
                } else if let Some(hint) = hint_opt {
                    tokio::task::spawn_blocking(move || {
                        let (title_hints, class_hints) = show_me_window_hints(&hint);
                        find_open_window(&title_hints, &class_hints)?.ok_or_else(|| {
                            CuaError::InvalidParameter(format!(
                                "No open visible window matched hint '{hint}'"
                            ))
                        })
                    })
                    .await
                    .map_err(|e| {
                        CuaError::Win32Error(format!("show_me window lookup failed: {e}"))
                    })?
                } else {
                    Err(CuaError::WindowNotFound(0))
                }
            }
        },
        |hwnd, query, opts| async move {
            tokio::task::spawn_blocking(move || {
                let _ = enable_per_monitor_dpi_awareness();
                find_uia_elements_in_window(hwnd, &query, &opts)
            })
            .await
            .map_err(|e| CuaError::Win32Error(format!("show_me UIA search task failed: {e}")))?
        },
    )
    .await
}

async fn show_me_with_resolver<W, WFut, F, FFut>(
    cua: &liva_cua::CuaEngine,
    payload: Value,
    resolve_window: W,
    find_elements: F,
) -> Result<Value, String>
where
    W: FnOnce(Option<u64>, Option<String>) -> WFut,
    WFut: std::future::Future<Output = Result<CuaWindowInfo, CuaError>>,
    F: FnOnce(u64, UiaFindQuery, UiaFindOptions) -> FFut,
    FFut: std::future::Future<Output = Result<UiaSearchReport, CuaError>>,
{
    // Tắt lớp phủ luôn được phép ngay cả khi kill-switch đang kích hoạt.
    if is_show_me_dismiss_request(&payload) {
        let had_active = cua.show_me_overlay().dismiss();
        return Ok(json!({
            "shown": false,
            "dismissed": true,
            "had_active": had_active
        }));
    }

    if cua.kill_switch.is_halted() {
        return Err(map_cua_error(CuaError::EmergencyHalted));
    }

    let target_hwnd = payload
        .get("target_hwnd")
        .or_else(|| payload.get("hwnd"))
        .and_then(Value::as_u64)
        .filter(|&h| h != 0);

    let window_hint = payload
        .get("window")
        .or_else(|| payload.get("app"))
        .or_else(|| payload.get("window_title"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    if target_hwnd.is_none() && window_hint.is_none() {
        return Err(map_invalid_param(
            "Missing target window: provide 'hwnd'/'target_hwnd' or 'window'/'app' (or set 'dismiss': true)",
        ));
    }

    let raw_name = payload
        .get("name")
        .or_else(|| payload.get("button"))
        .or_else(|| payload.get("element"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let automation_id = payload
        .get("automation_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    if raw_name.is_none() && automation_id.is_none() {
        return Err(map_invalid_param(
            "Missing target element: provide 'name' (or 'button'/'element'/'automation_id')",
        ));
    }

    let exact_name = payload
        .get("exact_name")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let role = match payload.get("role").and_then(Value::as_str) {
        Some(r) if !r.trim().is_empty() => Some(parse_show_me_role(r)?),
        _ => None,
    };

    let mut query = match raw_name {
        Some(name) if exact_name => UiaFindQuery::by_exact_name(name),
        Some(name) => UiaFindQuery::by_name(name).also_match_automation_id(true),
        None => UiaFindQuery::default(),
    };
    if let Some(r) = role {
        query = query.with_role(r);
    }
    if let Some(aid) = automation_id {
        query = query.with_automation_id(aid);
    }

    let target_window = resolve_window(target_hwnd, window_hint)
        .await
        .map_err(map_cua_error)?;

    // Bảo vệ fail-closed: chặn cửa sổ LIVA, denylist hệ thống/mật khẩu, cửa sổ thu nhỏ/ẩn.
    cua.validate_show_me_target(&target_window)
        .map_err(map_cua_error)?;

    let opts = UiaFindOptions {
        max_results: 4,
        ..Default::default()
    };
    let report = find_elements(target_window.hwnd, query, opts)
        .await
        .map_err(map_cua_error)?;

    let matched = report.matches.into_iter().next().ok_or_else(|| {
        json!({
            "error": {
                "code": "element_not_found",
                "message": format!(
                    "No matching UIA element found in window '{}' (visited {} nodes in {} ms)",
                    target_window.title, report.visited_nodes, report.elapsed_ms
                ),
                "subsystem": "cua"
            }
        })
        .to_string()
    })?;

    let duration_ms = clamp_overlay_duration_ms(payload.get("duration_ms").and_then(Value::as_u64));
    let padding_px = clamp_overlay_padding_px(
        payload
            .get("padding_px")
            .and_then(Value::as_i64)
            .map(|v| v as i32),
    );
    let border_width_px = clamp_overlay_border_width_px(
        payload
            .get("border_width_px")
            .and_then(Value::as_i64)
            .map(|v| v as i32),
    );

    let overlay_req = ShowMeOverlayRequest::for_rect(matched.bounds)
        .with_duration_ms(duration_ms)
        .with_padding_px(padding_px)
        .with_border_width_px(border_width_px)
        .with_label(matched.name.clone());

    let overlay_state = cua
        .show_me_overlay()
        .show(overlay_req)
        .map_err(map_cua_error)?;

    Ok(json!({
        "shown": true,
        "dismissed": false,
        "window": {
            "hwnd": target_window.hwnd,
            "pid": target_window.pid,
            "title": target_window.title,
            "process_name": target_window.process_name,
        },
        "element": {
            "name": matched.name,
            "role": matched.role,
            "control_type_id": matched.control_type_id,
            "automation_id": matched.automation_id,
            "bounds": matched.bounds,
        },
        "overlay": {
            "session_id": overlay_state.session_id,
            "rect": overlay_state.overlay_rect,
            "duration_ms": overlay_state.duration_ms,
            "padding_px": overlay_state.padding_px,
            "border_width_px": overlay_state.border_width_px,
            "overlay_hwnd": overlay_state.overlay_hwnd,
            "click_through": overlay_state.click_through,
            "no_activate": overlay_state.no_activate,
        },
        "search": {
            "visited_nodes": report.visited_nodes,
            "elapsed_ms": report.elapsed_ms,
            "truncated": report.truncated,
        }
    }))
}

/// Trần ký tự tối thiểu / tối đa cho lệnh chỉ-đọc `cua:read_window_text` (K91 / N78).
pub const MIN_READ_WINDOW_TEXT_CHARS: usize = 64;
pub const MAX_READ_WINDOW_TEXT_CHARS: usize = 8_192;

fn map_window_blocked_error(reason_code: &'static str) -> String {
    json!({
        "error": {
            "code": "window_blocked",
            "reason": reason_code,
            "message": "Target window is blocked by LIVA 4-layer privacy policy",
            "subsystem": "cua"
        }
    })
    .to_string()
}

fn map_window_read_error(err: WindowReadError) -> String {
    match err {
        WindowReadError::NoWindow => json!({
            "error": {
                "code": "no_foreground_window",
                "message": "No active foreground window available to read",
                "subsystem": "cua"
            }
        })
        .to_string(),
        WindowReadError::WindowNotFound(hwnd) => json!({
            "error": {
                "code": "window_not_found",
                "message": format!("Target window handle {hwnd} was not found"),
                "subsystem": "cua"
            }
        })
        .to_string(),
        WindowReadError::WindowMinimizedOrHidden(hwnd) => json!({
            "error": {
                "code": "window_not_visible",
                "message": format!("Target window handle {hwnd} is minimized or hidden"),
                "subsystem": "cua"
            }
        })
        .to_string(),
        WindowReadError::Blocked { reason_code } => map_window_blocked_error(reason_code),
        WindowReadError::Platform(msg) => json!({
            "error": {
                "code": "uia_unavailable",
                "message": msg,
                "subsystem": "cua"
            }
        })
        .to_string(),
    }
}

fn build_read_window_policy(payload: &Value) -> PrivacyPolicy {
    let max_chars = payload
        .get("max_chars")
        .and_then(Value::as_u64)
        .map(|v| (v as usize).clamp(MIN_READ_WINDOW_TEXT_CHARS, MAX_READ_WINDOW_TEXT_CHARS))
        .unwrap_or(DEFAULT_MAX_TEXT_CHARS);

    let mut excluded_apps: Vec<String> = SELF_LIVA_PROCESS_DENYLIST
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    if let Some(arr) = payload.get("excluded_apps").and_then(Value::as_array) {
        for item in arr.iter().filter_map(Value::as_str) {
            let trimmed = item.trim();
            if !trimmed.is_empty() {
                excluded_apps.push(trimmed.to_string());
            }
        }
    }

    let mut excluded_title_keywords: Vec<String> = Vec::new();
    if let Some(arr) = payload
        .get("excluded_title_keywords")
        .and_then(Value::as_array)
    {
        for item in arr.iter().filter_map(Value::as_str) {
            let trimmed = item.trim();
            if !trimmed.is_empty() {
                excluded_title_keywords.push(trimmed.to_string());
            }
        }
    }

    PrivacyPolicy {
        excluded_apps,
        excluded_title_keywords,
        max_chars,
    }
}

/// K91 (N78, an ninh): Lệnh chỉ-đọc `cua:read_window_text`.
///
/// Đọc văn bản của cửa sổ đang ở trước (hoặc cửa sổ chỉ định qua `hwnd` / `window`) theo lời gọi
/// trực tiếp của người dùng, đi qua trọn vẹn 4 lớp quyền riêng tư của `visual_memory/policy.rs`:
/// - Lớp 1 chặn cửa sổ nhạy cảm / nâng quyền / tiến trình LIVA **TRƯỚC** khi gọi UIA;
/// - Lớp 2 bỏ ô mật khẩu, phần ngoài màn hình và nhãn nhạy cảm;
/// - Lớp 3 tẩy bí mật & PII bằng `SecretScrubber`;
/// - Lớp 4 chuẩn hoá tên tiến trình, cắt trần `max_chars` và băm BLAKE3.
///
/// Không có vòng nền, không lưu SQLite, không sửa cờ đồng ý U20, và log chỉ ghi độ dài + số mục lọc.
async fn read_window_text(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let cua = Arc::clone(&state.cua);
    let self_pid = std::process::id();

    read_window_text_with_provider(
        &cua,
        payload,
        self_pid,
        |hwnd_opt, hint_opt| async move {
            tokio::task::spawn_blocking(move || {
                if let Some(hwnd) = hwnd_opt {
                    read_window_metadata(Some(hwnd))
                } else if let Some(hint) = hint_opt {
                    let (title_hints, class_hints) = show_me_window_hints(&hint);
                    let matched = find_open_window(&title_hints, &class_hints)
                        .map_err(|e| WindowReadError::Platform(e.to_string()))?
                        .ok_or(WindowReadError::NoWindow)?;
                    read_window_metadata(Some(matched.hwnd))
                } else {
                    read_window_metadata(None)
                }
            })
            .await
            .map_err(|e| WindowReadError::Platform(format!("window metadata lookup failed: {e}")))?
        },
        move |meta, policy| async move {
            let options = OnDemandUiaOptions {
                max_text_chars: policy.max_chars,
                ..OnDemandUiaOptions::default()
            };
            tokio::task::spawn_blocking(move || {
                walk_window_uia_text(&meta, &policy, self_pid, &options)
            })
            .await
            .map_err(|e| WindowReadError::Platform(format!("UIA walk task failed: {e}")))?
        },
    )
    .await
}

/// Đường thực thi cốt lõi có thể tiêm provider giả cho kiểm thử tích hợp đa nền tảng (K91).
pub async fn read_window_text_with_provider<R, RFut, U, UFut>(
    cua: &liva_cua::CuaEngine,
    payload: Value,
    self_pid: u32,
    resolve_window_meta: R,
    read_uia_snapshot: U,
) -> Result<Value, String>
where
    R: FnOnce(Option<u64>, Option<String>) -> RFut,
    RFut: std::future::Future<Output = Result<WindowTargetMetadata, WindowReadError>>,
    U: FnOnce(WindowTargetMetadata, PrivacyPolicy) -> UFut,
    UFut: std::future::Future<Output = Result<CapturedWindowText, WindowReadError>>,
{
    if cua.kill_switch.is_halted() {
        return Err(map_cua_error(CuaError::EmergencyHalted));
    }

    let target_hwnd = payload
        .get("target_hwnd")
        .or_else(|| payload.get("hwnd"))
        .and_then(Value::as_u64)
        .filter(|&h| h != 0);

    let window_hint = payload
        .get("window")
        .or_else(|| payload.get("app"))
        .or_else(|| payload.get("window_title"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    if target_hwnd.is_some() && window_hint.is_some() {
        return Err(map_invalid_param(
            "Provide either 'hwnd'/'target_hwnd' or 'window'/'app', not both",
        ));
    }

    let policy = build_read_window_policy(&payload);

    // Bước 1: chỉ đọc siêu dữ liệu cửa sổ (chưa gọi UIA).
    let meta = resolve_window_meta(target_hwnd, window_hint)
        .await
        .map_err(map_window_read_error)?;

    // Bước 2: hàng rào lớp 1 TRƯỚC khi gọi UIA — cửa sổ nhạy cảm có đúng 0 lượt gọi UIA.
    if meta.elevated_or_inaccessible {
        tracing::info!(
            target: "liva_cua::read_window_text",
            blocked = true,
            reason_code = "elevated_or_inaccessible",
            "cua:read_window_text blocked before UIA"
        );
        return Err(map_window_blocked_error("elevated_or_inaccessible"));
    }
    if let Err(reason) =
        policy.check_window_allowed(meta.pid, &meta.process_name, &meta.window_title, self_pid)
    {
        let code = reason.code();
        tracing::info!(
            target: "liva_cua::read_window_text",
            blocked = true,
            reason_code = code,
            "cua:read_window_text blocked before UIA"
        );
        return Err(map_window_blocked_error(code));
    }

    // Bước 3: chỉ duyệt UIA sau khi đã qua lớp 1.
    let captured = read_uia_snapshot(meta.clone(), policy.clone())
        .await
        .map_err(map_window_read_error)?;

    // Bước 4: đi qua trọn vẹn 4 lớp trong `visual_memory/policy.rs` (không sao chép logic).
    let (observation, policy_stats) =
        match policy.evaluate_and_sanitize_with_stats(&captured.snapshot, self_pid) {
            DetailedPolicyDecision::Blocked(reason) => {
                let code = reason.code();
                tracing::info!(
                    target: "liva_cua::read_window_text",
                    blocked = true,
                    reason_code = code,
                    "cua:read_window_text blocked by privacy policy"
                );
                return Err(map_window_blocked_error(code));
            }
            DetailedPolicyDecision::Allowed { observation, stats } => (observation, stats),
        };

    let password_nodes_skipped = captured
        .uia_stats
        .skipped_password_nodes
        .saturating_add(policy_stats.password_nodes_skipped);
    let offscreen_nodes_skipped = captured
        .uia_stats
        .skipped_offscreen_nodes
        .saturating_add(policy_stats.offscreen_nodes_skipped);
    let sensitive_keyword_nodes_skipped = captured
        .uia_stats
        .skipped_sensitive_keyword_nodes
        .saturating_add(policy_stats.sensitive_keyword_nodes_skipped);
    let filtered_items = password_nodes_skipped
        .saturating_add(offscreen_nodes_skipped)
        .saturating_add(sensitive_keyword_nodes_skipped);
    let total_nodes = policy_stats.total_nodes.saturating_add(
        captured
            .uia_stats
            .skipped_password_nodes
            .saturating_add(captured.uia_stats.skipped_offscreen_nodes)
            .saturating_add(captured.uia_stats.skipped_sensitive_keyword_nodes),
    );
    let truncated = policy_stats.truncated || captured.uia_stats.truncated_by_budget;

    // Quy tắc bảo mật log K91: chỉ ghi độ dài chữ và số mục bị lọc/tẩy, tuyệt đối không ghi nội dung.
    tracing::info!(
        target: "liva_cua::read_window_text",
        text_chars = policy_stats.output_chars,
        filtered_items = filtered_items,
        redacted_items = policy_stats.redacted_items,
        truncated = truncated,
        "cua:read_window_text completed"
    );

    Ok(json!({
        "window": {
            "hwnd": captured.hwnd,
            "pid": captured.snapshot.pid,
            "process_name": observation.process_name,
            "title": observation.window_title,
        },
        "text": observation.ui_text,
        "content_hash": observation.content_hash,
        "stats": {
            "text_chars": policy_stats.output_chars,
            "total_nodes": total_nodes,
            "visited_nodes": captured.uia_stats.visited_nodes,
            "filtered_items": filtered_items,
            "password_nodes_skipped": password_nodes_skipped,
            "offscreen_nodes_skipped": offscreen_nodes_skipped,
            "sensitive_keyword_nodes_skipped": sensitive_keyword_nodes_skipped,
            "redacted_items": policy_stats.redacted_items,
            "truncated": truncated,
        },
        "persisted": false,
    }))
}

#[cfg(test)]
mod k63_show_me_tests {
    use super::*;
    use liva_cua::mock::MockCuaDriver;
    use liva_cua::overlay::ShowMeOverlayController;
    use liva_cua::types::{CuaConfig, CuaRect};
    use liva_cua::uia_finder::UiaFoundElement;

    fn make_mock_engine(mode: PermissionMode) -> (liva_cua::CuaEngine, Arc<MockCuaDriver>) {
        let driver = Arc::new(MockCuaDriver::new());
        let cfg = CuaConfig {
            permission_mode: mode,
            kill_switch_enabled: false,
            audit_logging_enabled: false,
            ..Default::default()
        };
        let engine = liva_cua::CuaEngine::new_with_driver(cfg, driver.clone())
            .with_show_me_overlay(Arc::new(ShowMeOverlayController::new_headless()));
        (engine, driver)
    }

    fn sample_notepad_window() -> CuaWindowInfo {
        CuaWindowInfo {
            hwnd: 0x123456,
            pid: 4242,
            title: "Untitled - Notepad".into(),
            class_name: "Notepad".into(),
            process_name: Some("notepad.exe".into()),
            bounds: CuaRect {
                x: 100,
                y: 100,
                width: 900,
                height: 600,
            },
            is_on_screen: true,
            is_minimized: false,
            z_index: 0,
            is_uwp_frame: false,
            uwp_app_pid: None,
        }
    }

    fn sample_button_report(hwnd: u64) -> UiaSearchReport {
        UiaSearchReport {
            hwnd,
            visited_nodes: 18,
            truncated: false,
            elapsed_ms: 42,
            matches: vec![UiaFoundElement {
                name: "Headings".into(),
                automation_id: String::new(),
                control_type_id: 50000,
                control_type_name: "Button".into(),
                role: UiRole::Button,
                bounds: CuaRect {
                    x: 530,
                    y: 460,
                    width: 56,
                    height: 32,
                },
                depth: 4,
                is_enabled: true,
                is_offscreen: false,
            }],
        }
    }

    #[tokio::test]
    async fn k63_show_me_khong_sinh_su_kien_chuot_hay_phim_va_tat_duoc() {
        // Hoạt động ngay cả ở chế độ chỉ-đọc PermissionMode::Standard
        let (engine, driver) = make_mock_engine(PermissionMode::Standard);

        let res = show_me_with_resolver(
            &engine,
            json!({
                "window": "notepad",
                "name": "Headings",
                "role": "button",
                "duration_ms": 10_000
            }),
            |_hwnd, _hint| async { Ok(sample_notepad_window()) },
            |hwnd, query, _opts| async move {
                assert_eq!(query.role, Some(UiRole::Button));
                assert_eq!(query.name_contains.as_deref(), Some("Headings"));
                Ok(sample_button_report(hwnd))
            },
        )
        .await
        .expect("cua:show_me must succeed");

        assert_eq!(res["shown"], json!(true));
        assert_eq!(res["dismissed"], json!(false));
        assert_eq!(res["overlay"]["click_through"], json!(true));
        assert_eq!(res["overlay"]["no_activate"], json!(true));
        assert_eq!(res["element"]["name"], json!("Headings"));
        assert!(engine.show_me_overlay().is_active());

        // Bất biến an ninh K63: KHÔNG BAO GIỜ sinh bất kỳ sự kiện chuột, phím hay đổi focus nào!
        assert!(
            driver.get_dispatched_actions().is_empty(),
            "cua:show_me tuyệt đối không được gọi driver dispatch_action (recorded={:?})",
            driver.get_dispatched_actions()
        );
        assert!(
            driver.get_typed_characters().is_empty(),
            "cua:show_me tuyệt đối không được gõ phím nào"
        );
        assert_eq!(
            engine.get_status().await.total_actions_executed,
            0,
            "total_actions_executed phải giữ nguyên 0 sau cua:show_me"
        );

        // Gọi lệnh tắt `{ "dismiss": true }` đóng ngay lớp phủ
        let off = show_me_with_resolver(
            &engine,
            json!({ "dismiss": true }),
            |_h, _w| async { unreachable!("dismiss must not inspect windows") },
            |_h, _q, _o| async { unreachable!("dismiss must not walk UIA") },
        )
        .await
        .expect("dismiss must succeed");
        assert_eq!(off["shown"], json!(false));
        assert_eq!(off["dismissed"], json!(true));
        assert_eq!(off["had_active"], json!(true));
        assert!(!engine.show_me_overlay().is_active());
        assert!(driver.get_dispatched_actions().is_empty());
    }

    #[tokio::test]
    async fn k63_show_me_tu_choi_cua_so_liva_va_denylist_bao_ve() {
        let (engine, driver) = make_mock_engine(PermissionMode::Bounded);

        // 1. Cửa sổ của chính LIVA bị từ chối fail-closed
        let mut liva_win = sample_notepad_window();
        liva_win.pid = std::process::id();
        liva_win.process_name = Some("liva-desktop.exe".into());
        let err_self = show_me_with_resolver(
            &engine,
            json!({ "window": "lyra", "name": "Settings" }),
            |_, _| async { Ok(liva_win) },
            |_, _, _| async { unreachable!("self window must be blocked before UIA") },
        )
        .await
        .expect_err("self LIVA window must be rejected");
        assert!(err_self.contains("permission_denied"));
        assert!(!engine.show_me_overlay().is_active());

        // 2. Cửa sổ trong denylist bảo vệ (password vault / UAC) bị từ chối fail-closed
        let mut vault_win = sample_notepad_window();
        vault_win.process_name = Some("keepass.exe".into());
        vault_win.title = "KeePass Password Safe".into();
        let err_vault = show_me_with_resolver(
            &engine,
            json!({ "window": "keepass", "name": "Copy" }),
            |_, _| async { Ok(vault_win) },
            |_, _, _| async { unreachable!("protected vault must be blocked before UIA") },
        )
        .await
        .expect_err("password vault window must be rejected");
        assert!(
            err_vault.contains("permission_denied"),
            "unexpected protected vault error: {err_vault}"
        );
        assert!(!engine.show_me_overlay().is_active());
        assert!(driver.get_dispatched_actions().is_empty());
    }

    #[tokio::test]
    async fn k63_show_me_chan_khi_emergency_halt_nhung_van_cho_dismiss() {
        let (engine, _driver) = make_mock_engine(PermissionMode::Bounded);
        engine.trigger_emergency_halt().expect("halt");

        let err = show_me_with_resolver(
            &engine,
            json!({ "window": "notepad", "name": "File" }),
            |_, _| async { Ok(sample_notepad_window()) },
            |h, _, _| async move { Ok(sample_button_report(h)) },
        )
        .await
        .expect_err("emergency halt must block new overlay");
        assert!(err.contains("emergency_halt"));

        // dismiss vẫn luôn chạy được khi halt
        let off = show_me_with_resolver(
            &engine,
            json!({ "dismiss": true }),
            |_, _| async { unreachable!() },
            |_, _, _| async { unreachable!() },
        )
        .await
        .expect("dismiss while halted must still succeed");
        assert_eq!(off["dismissed"], json!(true));
    }

    fn create_test_app_state() -> Arc<AppState> {
        let pool = crate::db::DatabasePool::new_in_memory().expect("in-memory db");
        Arc::new(AppState {
            db: pool,
            crypto: crate::crypto::EncryptionEngine::new("00000000000000000000000000000000"),
            stt: tokio::sync::Mutex::new(crate::stt::SttManager::new(".")),
            tts: tokio::sync::Mutex::new(None),
            tts_player: crate::tts::audio::TtsAudioPlayer::new(None),
            llm: AppState::mock_llm(),
            vad: tokio::sync::Mutex::new(None),
            denoiser: tokio::sync::Mutex::new(None),
            turn_shadow: tokio::sync::Mutex::new(None),
            aec: tokio::sync::Mutex::new(None),
            mcp_server: Arc::new(crate::mcp::server::NativeMcpServer::new("test_vault")),
            vision: tokio::sync::Mutex::new(crate::vision::VisionManager::new(
                Arc::new(crate::vision::capture::MockScreenCapturer::new(
                    64,
                    64,
                    crate::vision::capture::PixelFormat::Rgba,
                )),
                crate::vision::VisionConfig::default(),
            )),
            embedder: AppState::empty_embedder(),
            active_recall: Arc::new(crate::active_recall::ActiveRecallManager::new()),
            cua: AppState::mock_cua(),
        })
    }

    #[tokio::test]
    async fn k63_show_me_tu_choi_principal_khong_duoc_phep_qua_handle_command_as() {
        let state = create_test_app_state();
        // Telegram và TauriSetup đều bị từ chối ngay ở cổng phân quyền trước khi vào handler
        let err_tg = crate::handle_command_as(
            liva_core_types::CommandPrincipal::Telegram,
            state.clone(),
            "cua:show_me",
            json!({ "dismiss": true }),
            None,
            None,
        )
        .await
        .expect_err("Telegram must be denied cua:show_me");
        assert!(
            err_tg.contains("not authorized"),
            "unexpected Telegram error: {err_tg}"
        );

        let err_setup = crate::handle_command_as(
            liva_core_types::CommandPrincipal::TauriSetup,
            state.clone(),
            "cua:show_me",
            json!({ "dismiss": true }),
            None,
            None,
        )
        .await
        .expect_err("TauriSetup must be denied cua:show_me");
        assert!(
            err_setup.contains("not authorized"),
            "unexpected TauriSetup error: {err_setup}"
        );

        // TauriWidget và TauriDashboard được phép gọi dismiss (không tạo cửa sổ Win32 hay input)
        let ok_widget = crate::handle_command_as(
            liva_core_types::CommandPrincipal::TauriWidget,
            state.clone(),
            "cua:show_me",
            json!({ "dismiss": true }),
            None,
            None,
        )
        .await
        .expect("TauriWidget must be allowed cua:show_me");
        assert_eq!(ok_widget["dismissed"], json!(true));

        let ok_dash = crate::handle_command_as(
            liva_core_types::CommandPrincipal::TauriDashboard,
            state,
            "cua:show_me",
            json!({ "dismiss": true }),
            None,
            None,
        )
        .await
        .expect("TauriDashboard must be allowed cua:show_me");
        assert_eq!(ok_dash["dismissed"], json!(true));
    }

    #[test]
    fn k63_show_me_khong_nam_trong_native_autoexec_va_khong_goi_execute_action() {
        let tool_calling_src = include_str!("../llm/tool_calling.rs");
        assert!(
            !tool_calling_src.contains("show_me"),
            "K63 không được nối cua:show_me vào tool của LLM hay NATIVE_AUTOEXEC"
        );

        let cua_cmd_src = include_str!("cua.rs");
        let show_me_section = cua_cmd_src
            .split("async fn show_me(")
            .nth(1)
            .expect("show_me function")
            .split("#[cfg(test)]")
            .next()
            .expect("show_me production body");
        for forbidden in [
            "execute_action",
            "dispatch_action",
            "SendInput",
            "SetForegroundWindow",
            "SetFocus",
        ] {
            assert!(
                !show_me_section.contains(forbidden),
                "cua:show_me production path must never reference {forbidden}"
            );
        }
    }
}
