//! K39 (BL-50) Show-Me-How read-only UIA spike example.
//!
//! Finds UIA elements by name or role inside open Notepad, Settings, and File Explorer
//! windows and prints their screen bounding rectangles and query timings.
//! Strictly read-only: sends NO input, performs NO clicks, and draws NO overlay.
//!
//! Usage examples:
//!   cargo run -p liva-cua --example show_me_how_uia
//!   cargo run -p liva-cua --example show_me_how_uia -- --app notepad --list-buttons
//!   cargo run -p liva-cua --example show_me_how_uia -- --app settings --name "Bluetooth" --role listitem
//!   cargo run -p liva-cua --example show_me_how_uia -- --app explorer --name "Back" --role button --json

use liva_cua::perception::types::UiRole;
use liva_cua::types::CuaWindowInfo;
use liva_cua::uia_finder::{
    enable_per_monitor_dpi_awareness, find_open_window, find_uia_elements_in_window, parse_ui_role,
    UiaFindOptions, UiaFindQuery, UiaSearchReport,
};
use serde::Serialize;

#[derive(Debug, Serialize)]
struct AppProbeOutput {
    app: String,
    window_hwnd: String,
    window_title: String,
    window_class: String,
    window_process: Option<String>,
    window_bounds: [i32; 4],
    query_name: Option<String>,
    query_role: Option<String>,
    visited_nodes: usize,
    truncated: bool,
    elapsed_ms: u64,
    matches_count: usize,
    matches: Vec<ElementSummary>,
}

#[derive(Debug, Serialize)]
struct ElementSummary {
    name: String,
    automation_id: String,
    control_type: String,
    role: String,
    rect: [i32; 4],
    center: [i32; 2],
    is_enabled: bool,
    depth: usize,
}

fn resolve_app_window(app: &str) -> Result<Option<CuaWindowInfo>, String> {
    match app {
        "notepad" => find_open_window(&["notepad"], &["Notepad"]).map_err(|e| e.to_string()),
        "settings" => find_open_window(&["settings", "cài đặt", "systemsettings.exe"], &[])
            .map_err(|e| e.to_string()),
        "explorer" => {
            find_open_window(&["file explorer"], &["CabinetWClass"]).map_err(|e| e.to_string())
        }
        other => find_open_window(&[other], &[]).map_err(|e| e.to_string()),
    }
}

fn summarize(
    app: &str,
    win: &CuaWindowInfo,
    query: &UiaFindQuery,
    report: &UiaSearchReport,
) -> AppProbeOutput {
    AppProbeOutput {
        app: app.to_string(),
        window_hwnd: format!("{:#x}", win.hwnd),
        window_title: win.title.clone(),
        window_class: win.class_name.clone(),
        window_process: win.process_name.clone(),
        window_bounds: [
            win.bounds.x,
            win.bounds.y,
            win.bounds.width,
            win.bounds.height,
        ],
        query_name: query
            .name_contains
            .clone()
            .or_else(|| query.name_exact.clone()),
        query_role: query.role.map(|r| format!("{r:?}")),
        visited_nodes: report.visited_nodes,
        truncated: report.truncated,
        elapsed_ms: report.elapsed_ms,
        matches_count: report.matches.len(),
        matches: report
            .matches
            .iter()
            .map(|m| {
                let (cx, cy) = m.bounds.center();
                ElementSummary {
                    name: m.name.clone(),
                    automation_id: m.automation_id.clone(),
                    control_type: format!("{}({})", m.control_type_name, m.control_type_id),
                    role: format!("{:?}", m.role),
                    rect: [m.bounds.x, m.bounds.y, m.bounds.width, m.bounds.height],
                    center: [cx, cy],
                    is_enabled: m.is_enabled,
                    depth: m.depth,
                }
            })
            .collect(),
    }
}

fn print_human(out: &AppProbeOutput) {
    println!(
        "=== APP: {} | HWND={} | Title=\"{}\" | Class={} | WindowRect=({}, {}, {}x{}) ===",
        out.app,
        out.window_hwnd,
        out.window_title,
        out.window_class,
        out.window_bounds[0],
        out.window_bounds[1],
        out.window_bounds[2],
        out.window_bounds[3]
    );
    println!(
        "Query(name={:?}, role={:?}) -> {} matches | visited={} | truncated={} | elapsed={} ms",
        out.query_name,
        out.query_role,
        out.matches_count,
        out.visited_nodes,
        out.truncated,
        out.elapsed_ms
    );
    for (i, m) in out.matches.iter().enumerate() {
        println!(
            "  [{:02}] name={:?} id={:?} type={} role={} rect=({}, {}, {}x{}) center=({}, {}) enabled={} depth={}",
            i + 1,
            m.name,
            m.automation_id,
            m.control_type,
            m.role,
            m.rect[0],
            m.rect[1],
            m.rect[2],
            m.rect[3],
            m.center[0],
            m.center[1],
            m.is_enabled,
            m.depth
        );
    }
}

fn main() {
    enable_per_monitor_dpi_awareness();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut apps: Vec<String> = Vec::new();
    let mut name_filter: Option<String> = None;
    let mut exact_name: Option<String> = None;
    let mut role_filter: Option<UiRole> = None;
    let mut auto_id_filter: Option<String> = None;
    let mut max_results: usize = 32;
    let mut json_output = false;
    let mut list_buttons = false;

    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            "--app" if idx + 1 < args.len() => {
                let val = args[idx + 1].to_ascii_lowercase();
                if val == "all" {
                    apps = vec![
                        "notepad".to_string(),
                        "settings".to_string(),
                        "explorer".to_string(),
                    ];
                } else {
                    apps.push(val);
                }
                idx += 2;
            }
            "--name" if idx + 1 < args.len() => {
                name_filter = Some(args[idx + 1].clone());
                idx += 2;
            }
            "--exact-name" if idx + 1 < args.len() => {
                exact_name = Some(args[idx + 1].clone());
                idx += 2;
            }
            "--role" if idx + 1 < args.len() => {
                role_filter = parse_ui_role(&args[idx + 1]);
                if role_filter.is_none() {
                    eprintln!("Unknown --role value: {}", args[idx + 1]);
                    std::process::exit(2);
                }
                idx += 2;
            }
            "--automation-id" if idx + 1 < args.len() => {
                auto_id_filter = Some(args[idx + 1].clone());
                idx += 2;
            }
            "--max-results" if idx + 1 < args.len() => {
                max_results = args[idx + 1].parse().unwrap_or(32);
                idx += 2;
            }
            "--list-buttons" => {
                list_buttons = true;
                idx += 1;
            }
            "--json" => {
                json_output = true;
                idx += 1;
            }
            other => {
                eprintln!("Unknown argument: {other}");
                std::process::exit(2);
            }
        }
    }

    if apps.is_empty() {
        apps = vec![
            "notepad".to_string(),
            "settings".to_string(),
            "explorer".to_string(),
        ];
    }

    let has_text_filter = name_filter.is_some() || exact_name.is_some() || auto_id_filter.is_some();
    let effective_role = if list_buttons {
        Some(UiRole::Button)
    } else if has_text_filter {
        role_filter
    } else {
        role_filter.or(Some(UiRole::Button))
    };

    let query = UiaFindQuery {
        name_contains: name_filter,
        name_exact: exact_name,
        automation_id_contains: auto_id_filter,
        role: effective_role,
        control_type_id: None,
        match_automation_id: false,
        only_visible_non_empty: true,
    };

    let options = UiaFindOptions {
        max_results,
        ..Default::default()
    };

    let mut outputs: Vec<AppProbeOutput> = Vec::new();
    for app in &apps {
        match resolve_app_window(app) {
            Ok(Some(win)) => match find_uia_elements_in_window(win.hwnd, &query, &options) {
                Ok(report) => outputs.push(summarize(app, &win, &query, &report)),
                Err(e) => eprintln!("[{app}] UIA search error on hwnd={:#x}: {e}", win.hwnd),
            },
            Ok(None) => {
                if !json_output {
                    println!("=== APP: {app} | NOT OPEN (skip) ===");
                }
            }
            Err(e) => eprintln!("[{app}] Window lookup error: {e}"),
        }
    }

    if json_output {
        println!(
            "{}",
            serde_json::to_string_pretty(&outputs).unwrap_or_else(|_| "[]".to_string())
        );
    } else {
        for out in &outputs {
            print_human(out);
        }
    }
}
