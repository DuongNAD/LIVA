//! K63 Show-Me-How click-through overlay live verification CLI.
//!
//! Strictly read-only: finds a UIA element in an open window via K39 (`find_uia_elements_in_window`),
//! shows the transparent click-through always-on-top overlay around it, verifies Win32 click-through
//! and no-focus-theft invariants, and exits cleanly once dismissed.
//!
//! Usage:
//!   cargo run -p liva-cua --example show_me_how_overlay -- --app notepad --exact-name "Headings" --role button --duration-ms 4000 --json

use std::time::Duration;

#[cfg(windows)]
use liva_cua::overlay::has_required_click_through_ex_style;
use liva_cua::overlay::{ShowMeOverlayController, ShowMeOverlayRequest};
use liva_cua::perception::types::UiRole;
use liva_cua::uia_finder::{
    enable_per_monitor_dpi_awareness, find_open_window, find_uia_elements_in_window,
    UiaFindOptions, UiaFindQuery,
};

fn main() {
    let _ = enable_per_monitor_dpi_awareness();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut app = String::from("notepad");
    let mut name: Option<String> = None;
    let mut exact_name: Option<String> = None;
    let mut role: Option<UiRole> = None;
    let mut duration_ms: u64 = 4_000;
    let mut hold_ms: Option<u64> = None;
    let mut json_out = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--app" | "--window" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    app = v.clone();
                }
            }
            "--name" => {
                i += 1;
                name = args.get(i).cloned();
            }
            "--exact-name" => {
                i += 1;
                exact_name = args.get(i).cloned();
            }
            "--role" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    role = match v.to_ascii_lowercase().as_str() {
                        "button" => Some(UiRole::Button),
                        "menuitem" => Some(UiRole::MenuItem),
                        "tabitem" => Some(UiRole::TabItem),
                        _ => None,
                    };
                }
            }
            "--duration-ms" => {
                i += 1;
                if let Some(v) = args.get(i).and_then(|s| s.parse::<u64>().ok()) {
                    duration_ms = v;
                }
            }
            "--hold-ms" => {
                i += 1;
                hold_ms = args.get(i).and_then(|s| s.parse::<u64>().ok());
            }
            "--json" => json_out = true,
            _ => {}
        }
        i += 1;
    }

    let (title_hints, class_hints): (Vec<&str>, Vec<&str>) = match app.to_ascii_lowercase().as_str()
    {
        "notepad" => (vec!["notepad.exe", "notepad"], vec![]),
        "settings" => (
            vec!["systemsettings.exe", "settings", "cài đặt"],
            vec!["ApplicationFrameWindow"],
        ),
        "explorer" => (vec!["explorer.exe", "file explorer"], vec!["CabinetWClass"]),
        "control" | "control-panel" => (
            vec!["control panel", "all control panel items"],
            vec!["CabinetWClass"],
        ),
        _ => (vec![app.as_str()], vec![]),
    };

    let win = match find_open_window(&title_hints, &class_hints) {
        Ok(Some(w)) => w,
        Ok(None) => {
            eprintln!("No open visible window found for app='{app}'");
            std::process::exit(2);
        }
        Err(e) => {
            eprintln!("Window lookup failed: {e}");
            std::process::exit(1);
        }
    };

    let mut query = if let Some(exact) = exact_name {
        UiaFindQuery::by_exact_name(exact)
    } else if let Some(sub) = name {
        UiaFindQuery::by_name(sub)
    } else {
        UiaFindQuery::by_role(UiRole::Button)
    };
    if let Some(r) = role {
        query = query.with_role(r);
    }

    let report = match find_uia_elements_in_window(win.hwnd, &query, &UiaFindOptions::default()) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("UIA search failed: {e}");
            std::process::exit(1);
        }
    };

    let Some(el) = report.matches.into_iter().next() else {
        eprintln!("No matching UIA element found in '{}'", win.title);
        std::process::exit(3);
    };

    let ctrl = ShowMeOverlayController::new();
    let req = ShowMeOverlayRequest::for_rect(el.bounds)
        .with_duration_ms(duration_ms)
        .with_label(el.name.clone());

    #[cfg(windows)]
    let fg_before = unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() as usize as u64
    };
    #[cfg(not(windows))]
    let fg_before: u64 = 0;

    let state = match ctrl.show(req) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Overlay show failed: {e}");
            std::process::exit(1);
        }
    };

    let (ex_style_ok, hit_center_hwnd, hit_border_hwnd, fg_unchanged) = verify_click_through(
        &state,
        el.bounds.x + el.bounds.width / 2,
        el.bounds.y + el.bounds.height / 2,
        fg_before,
    );

    if json_out {
        println!(
            "{}",
            serde_json::json!({
                "window": {
                    "hwnd": win.hwnd,
                    "title": win.title,
                    "process_name": win.process_name,
                    "bounds": win.bounds,
                },
                "element": {
                    "name": el.name,
                    "role": el.role,
                    "automation_id": el.automation_id,
                    "bounds": el.bounds,
                },
                "overlay": state,
                "verify": {
                    "ex_style_ok": ex_style_ok,
                    "hit_center_hwnd": hit_center_hwnd,
                    "hit_border_hwnd": hit_border_hwnd,
                    "center_passed_through": state.overlay_hwnd.map(|oh| hit_center_hwnd != oh).unwrap_or(true),
                    "border_passed_through": state.overlay_hwnd.map(|oh| hit_border_hwnd != oh).unwrap_or(true),
                    "fg_unchanged": fg_unchanged,
                }
            })
        );
    } else {
        println!(
            "Overlay active hwnd={:?} rect=({}, {}, {}x{}) ex_style_ok={} fg_unchanged={} center_hit={:#x} border_hit={:#x}",
            state.overlay_hwnd,
            state.overlay_rect.x,
            state.overlay_rect.y,
            state.overlay_rect.width,
            state.overlay_rect.height,
            ex_style_ok,
            fg_unchanged,
            hit_center_hwnd,
            hit_border_hwnd
        );
    }

    if let Some(ms) = hold_ms {
        std::thread::sleep(Duration::from_millis(ms));
    }
    let _ = ctrl.dismiss();
}

#[cfg(windows)]
fn verify_click_through(
    state: &liva_cua::overlay::ShowMeOverlayState,
    cx: i32,
    cy: i32,
    fg_before: u64,
) -> (bool, u64, u64, bool) {
    use windows_sys::Win32::Foundation::{HWND, POINT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowLongW, WindowFromPoint, GWL_EXSTYLE,
    };

    let Some(oh) = state.overlay_hwnd else {
        return (false, 0, 0, true);
    };
    unsafe {
        let ex_style = GetWindowLongW(oh as usize as HWND, GWL_EXSTYLE) as u32;
        let ex_ok = has_required_click_through_ex_style(ex_style);
        let hit_center = WindowFromPoint(POINT { x: cx, y: cy }) as usize as u64;
        let hit_border = WindowFromPoint(POINT {
            x: state.overlay_rect.x + 1,
            y: state.overlay_rect.y + 1,
        }) as usize as u64;
        let fg_after = GetForegroundWindow() as usize as u64;
        (
            ex_ok,
            hit_center,
            hit_border,
            fg_before == fg_after && fg_after != oh,
        )
    }
}

#[cfg(not(windows))]
fn verify_click_through(
    _state: &liva_cua::overlay::ShowMeOverlayState,
    _cx: i32,
    _cy: i32,
    _fg_before: u64,
) -> (bool, u64, u64, bool) {
    (true, 0, 0, true)
}
