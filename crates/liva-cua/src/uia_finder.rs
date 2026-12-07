//! Read-only Windows UI Automation (UIA) element finder for Show-Me-How (K39 / BL-50).
//!
//! Strictly read-only:
//! - Walks the UIA ControlView tree of an already-open window (`HWND`) without sending input,
//!   clicking, moving focus, installing hooks, or drawing overlays.
//! - Skips password fields fail-closed (never records and never descends into children).
//! - Bounds every query by depth, visited-node count, result count, COM connection/transaction
//!   timeouts (`IUIAutomation2`), and an overall wall-clock budget.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::perception::types::UiRole;
use crate::types::{CuaError, CuaRect, CuaWindowInfo};
use crate::window::list_windows;

/// Default maximum tree depth for UIA BFS traversal.
/// WinUI 3 / XAML apps (Windows 11 Notepad, Settings, File Explorer) commonly nest toolbar
/// and navigation buttons 8-12 levels deep.
pub const DEFAULT_UIA_MAX_DEPTH: usize = 14;

/// Default maximum visited UIA nodes per search call.
pub const DEFAULT_UIA_MAX_VISITED: usize = 2000;

/// Default maximum matching elements returned per search call.
pub const DEFAULT_UIA_MAX_RESULTS: usize = 64;

/// Default wall-clock budget per search call (milliseconds).
pub const DEFAULT_UIA_TIMEOUT_MS: u64 = 1500;

/// Default COM UIA connection timeout (milliseconds).
pub const DEFAULT_UIA_CONNECTION_TIMEOUT_MS: u32 = 150;

/// Default COM UIA transaction timeout (milliseconds).
pub const DEFAULT_UIA_TRANSACTION_TIMEOUT_MS: u32 = 250;

/// Standard Windows UIA `CONTROLTYPE_ID` values (from `UIAutomationClient.h`).
pub mod uia_control_types {
    pub const BUTTON: i32 = 50000;
    pub const CALENDAR: i32 = 50001;
    pub const CHECK_BOX: i32 = 50002;
    pub const COMBO_BOX: i32 = 50003;
    pub const EDIT: i32 = 50004;
    pub const HYPERLINK: i32 = 50005;
    pub const IMAGE: i32 = 50006;
    pub const LIST_ITEM: i32 = 50007;
    pub const LIST: i32 = 50008;
    pub const MENU: i32 = 50009;
    pub const MENU_BAR: i32 = 50010;
    pub const MENU_ITEM: i32 = 50011;
    pub const PROGRESS_BAR: i32 = 50012;
    pub const RADIO_BUTTON: i32 = 50013;
    pub const SCROLL_BAR: i32 = 50014;
    pub const SLIDER: i32 = 50015;
    pub const SPINNER: i32 = 50016;
    pub const STATUS_BAR: i32 = 50017;
    pub const TAB: i32 = 50018;
    pub const TAB_ITEM: i32 = 50019;
    pub const TEXT: i32 = 50020;
    pub const TOOL_BAR: i32 = 50021;
    pub const TOOL_TIP: i32 = 50022;
    pub const TREE: i32 = 50023;
    pub const TREE_ITEM: i32 = 50024;
    pub const CUSTOM: i32 = 50025;
    pub const GROUP: i32 = 50026;
    pub const THUMB: i32 = 50027;
    pub const DATA_GRID: i32 = 50028;
    pub const DATA_ITEM: i32 = 50029;
    pub const DOCUMENT: i32 = 50030;
    pub const SPLIT_BUTTON: i32 = 50031;
    pub const WINDOW: i32 = 50032;
    pub const PANE: i32 = 50033;
    pub const HEADER: i32 = 50034;
    pub const HEADER_ITEM: i32 = 50035;
    pub const TABLE: i32 = 50036;
    pub const TITLE_BAR: i32 = 50037;
    pub const SEPARATOR: i32 = 50038;
    pub const APP_BAR: i32 = 50040;
}

/// Filter criteria for searching UIA elements within an open window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiaFindQuery {
    /// Case-insensitive substring match against `name` (and `automation_id` if enabled).
    pub name_contains: Option<String>,
    /// Case-insensitive exact match against trimmed `name`.
    pub name_exact: Option<String>,
    /// Case-insensitive substring match specifically against `automation_id`.
    pub automation_id_contains: Option<String>,
    /// Optional semantic role filter (e.g. `UiRole::Button`, `UiRole::MenuItem`).
    pub role: Option<UiRole>,
    /// Optional raw UIA `CONTROLTYPE_ID` filter (e.g. `50000` for Button).
    pub control_type_id: Option<i32>,
    /// If true, `name_contains` also checks `automation_id` when `name` does not match.
    pub match_automation_id: bool,
    /// If true (default), exclude offscreen elements and empty/minimized bounding rectangles.
    pub only_visible_non_empty: bool,
}

impl Default for UiaFindQuery {
    fn default() -> Self {
        Self {
            name_contains: None,
            name_exact: None,
            automation_id_contains: None,
            role: None,
            control_type_id: None,
            match_automation_id: false,
            only_visible_non_empty: true,
        }
    }
}

impl UiaFindQuery {
    /// Build a query matching elements whose name contains `needle` (case-insensitive).
    pub fn by_name(needle: impl Into<String>) -> Self {
        Self {
            name_contains: Some(needle.into()),
            ..Default::default()
        }
    }

    /// Build a query matching elements with an exact trimmed name (case-insensitive).
    pub fn by_exact_name(name: impl Into<String>) -> Self {
        Self {
            name_exact: Some(name.into()),
            ..Default::default()
        }
    }

    /// Build a query matching elements by semantic `UiRole`.
    pub fn by_role(role: UiRole) -> Self {
        Self {
            role: Some(role),
            ..Default::default()
        }
    }

    /// Restrict the query to a specific semantic `UiRole`.
    pub fn with_role(mut self, role: UiRole) -> Self {
        self.role = Some(role);
        self
    }

    /// Restrict the query to a specific `automation_id` substring.
    pub fn with_automation_id(mut self, needle: impl Into<String>) -> Self {
        self.automation_id_contains = Some(needle.into());
        self
    }

    /// Allow `name_contains` to fall back to matching `automation_id`.
    pub fn also_match_automation_id(mut self, enabled: bool) -> Self {
        self.match_automation_id = enabled;
        self
    }

    /// Control whether offscreen or zero-area rectangles are skipped.
    pub fn include_offscreen_or_empty(mut self, include: bool) -> Self {
        self.only_visible_non_empty = !include;
        self
    }
}

/// Traversal budgets and COM timeouts for a read-only UIA search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiaFindOptions {
    pub max_depth: usize,
    pub max_visited: usize,
    pub max_results: usize,
    pub timeout: Duration,
    pub connection_timeout_ms: u32,
    pub transaction_timeout_ms: u32,
}

impl Default for UiaFindOptions {
    fn default() -> Self {
        Self {
            max_depth: DEFAULT_UIA_MAX_DEPTH,
            max_visited: DEFAULT_UIA_MAX_VISITED,
            max_results: DEFAULT_UIA_MAX_RESULTS,
            timeout: Duration::from_millis(DEFAULT_UIA_TIMEOUT_MS),
            connection_timeout_ms: DEFAULT_UIA_CONNECTION_TIMEOUT_MS,
            transaction_timeout_ms: DEFAULT_UIA_TRANSACTION_TIMEOUT_MS,
        }
    }
}

/// A matched UIA element and its screen-space bounding rectangle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiaFoundElement {
    pub name: String,
    pub automation_id: String,
    pub control_type_id: i32,
    pub control_type_name: String,
    pub role: UiRole,
    /// Bounding rectangle in virtual/physical screen coordinates (depends on process DPI awareness).
    pub bounds: CuaRect,
    pub is_enabled: bool,
    pub is_offscreen: bool,
    pub depth: usize,
}

/// Result of a bounded UIA search inside a single window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiaSearchReport {
    pub hwnd: u64,
    pub matches: Vec<UiaFoundElement>,
    pub visited_nodes: usize,
    pub truncated: bool,
    pub elapsed_ms: u64,
}

/// Maps a Windows UIA `CONTROLTYPE_ID` to LIVA's semantic `UiRole` and human-readable label.
pub const fn map_uia_control_type(control_type_id: i32) -> (UiRole, &'static str) {
    use uia_control_types::*;
    match control_type_id {
        BUTTON => (UiRole::Button, "Button"),
        SPLIT_BUTTON => (UiRole::Button, "SplitButton"),
        CHECK_BOX => (UiRole::CheckBox, "CheckBox"),
        COMBO_BOX => (UiRole::ComboBox, "ComboBox"),
        EDIT => (UiRole::Edit, "Edit"),
        DOCUMENT => (UiRole::Edit, "Document"),
        HYPERLINK => (UiRole::Hyperlink, "Hyperlink"),
        IMAGE => (UiRole::Image, "Image"),
        LIST_ITEM => (UiRole::ListItem, "ListItem"),
        TREE_ITEM => (UiRole::ListItem, "TreeItem"),
        DATA_ITEM => (UiRole::ListItem, "DataItem"),
        LIST => (UiRole::ListBox, "List"),
        TREE => (UiRole::ListBox, "Tree"),
        DATA_GRID => (UiRole::ListBox, "DataGrid"),
        TABLE => (UiRole::ListBox, "Table"),
        MENU_ITEM => (UiRole::MenuItem, "MenuItem"),
        MENU => (UiRole::Group, "Menu"),
        MENU_BAR => (UiRole::Group, "MenuBar"),
        PROGRESS_BAR => (UiRole::ProgressBar, "ProgressBar"),
        RADIO_BUTTON => (UiRole::RadioButton, "RadioButton"),
        SCROLL_BAR => (UiRole::ScrollBar, "ScrollBar"),
        SLIDER => (UiRole::Slider, "Slider"),
        TAB_ITEM => (UiRole::TabItem, "TabItem"),
        TAB => (UiRole::Group, "Tab"),
        TEXT => (UiRole::Text, "Text"),
        WINDOW => (UiRole::Window, "Window"),
        PANE => (UiRole::Pane, "Pane"),
        GROUP | TOOL_BAR | APP_BAR | TITLE_BAR | STATUS_BAR | HEADER | HEADER_ITEM => {
            (UiRole::Group, "Group")
        }
        _ => (UiRole::Custom, "Custom"),
    }
}

/// Parses a role name string (case-insensitive) into `UiRole`.
pub fn parse_ui_role(raw: &str) -> Option<UiRole> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "button" | "btn" | "splitbutton" | "split_button" => Some(UiRole::Button),
        "edit" | "input" | "textbox" | "document" => Some(UiRole::Edit),
        "text" | "label" => Some(UiRole::Text),
        "checkbox" | "check_box" => Some(UiRole::CheckBox),
        "radio" | "radiobutton" | "radio_button" => Some(UiRole::RadioButton),
        "combobox" | "combo_box" | "dropdown" => Some(UiRole::ComboBox),
        "listbox" | "list_box" | "list" | "tree" => Some(UiRole::ListBox),
        "listitem" | "list_item" | "treeitem" | "tree_item" => Some(UiRole::ListItem),
        "menuitem" | "menu_item" => Some(UiRole::MenuItem),
        "tabitem" | "tab_item" | "tab" => Some(UiRole::TabItem),
        "scrollbar" | "scroll_bar" => Some(UiRole::ScrollBar),
        "slider" => Some(UiRole::Slider),
        "hyperlink" | "link" => Some(UiRole::Hyperlink),
        "image" | "img" => Some(UiRole::Image),
        "progressbar" | "progress_bar" => Some(UiRole::ProgressBar),
        "window" => Some(UiRole::Window),
        "dialog" => Some(UiRole::Dialog),
        "pane" => Some(UiRole::Pane),
        "group" | "toolbar" | "menubar" => Some(UiRole::Group),
        "custom" => Some(UiRole::Custom),
        _ => None,
    }
}

/// Pure matching predicate evaluating whether `elem` satisfies `query`.
pub fn matches_uia_query(elem: &UiaFoundElement, query: &UiaFindQuery) -> bool {
    if query.only_visible_non_empty
        && (elem.is_offscreen || elem.bounds.is_empty() || elem.bounds.is_minimized_sentinel())
    {
        return false;
    }

    if let Some(expected_role) = query.role {
        if elem.role != expected_role {
            return false;
        }
    }

    if let Some(expected_ct) = query.control_type_id {
        if elem.control_type_id != expected_ct {
            return false;
        }
    }

    if let Some(ref exact) = query.name_exact {
        let needle = exact.trim().to_lowercase();
        if elem.name.trim().to_lowercase() != needle {
            return false;
        }
    }

    if let Some(ref substr) = query.name_contains {
        let needle = substr.trim().to_lowercase();
        if !needle.is_empty() {
            let name_match = elem.name.to_lowercase().contains(&needle);
            let auto_id_match =
                query.match_automation_id && elem.automation_id.to_lowercase().contains(&needle);
            if !name_match && !auto_id_match {
                return false;
            }
        }
    }

    if let Some(ref auto_needle) = query.automation_id_contains {
        let needle = auto_needle.trim().to_lowercase();
        if !needle.is_empty() && !elem.automation_id.to_lowercase().contains(&needle) {
            return false;
        }
    }

    true
}

/// Filters a slice of UIA elements according to `query`, capped at `max_results`.
pub fn filter_uia_elements(
    elements: &[UiaFoundElement],
    query: &UiaFindQuery,
    max_results: usize,
) -> Vec<UiaFoundElement> {
    if max_results == 0 {
        return Vec::new();
    }
    elements
        .iter()
        .filter(|elem| matches_uia_query(elem, query))
        .take(max_results)
        .cloned()
        .collect()
}

/// Selects the topmost non-minimized matching window from a window list by process name,
/// class name, or title substring (case-insensitive).
pub fn select_window_by_hint<'a>(
    windows: &'a [CuaWindowInfo],
    title_or_process_hints: &[&str],
    class_hints: &[&str],
) -> Option<&'a CuaWindowInfo> {
    let norm_hints: Vec<String> = title_or_process_hints
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let norm_classes: Vec<String> = class_hints
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    windows.iter().find(|w| {
        if w.is_minimized || !w.is_on_screen || w.bounds.is_empty() {
            return false;
        }
        let class_lc = w.class_name.to_lowercase();
        if !norm_classes.is_empty() && norm_classes.contains(&class_lc) {
            return true;
        }
        let title_lc = w.title.to_lowercase();
        let proc_lc = w.process_name.as_deref().unwrap_or_default().to_lowercase();
        norm_hints
            .iter()
            .any(|h| title_lc.contains(h) || proc_lc.contains(h))
    })
}

/// Finds an open, visible top-level window matching any title/process or class hint.
pub fn find_open_window(
    title_or_process_hints: &[&str],
    class_hints: &[&str],
) -> Result<Option<CuaWindowInfo>, CuaError> {
    let windows = list_windows(None).map_err(|e| CuaError::Win32Error(e.to_string()))?;
    Ok(select_window_by_hint(&windows, title_or_process_hints, class_hints).cloned())
}

/// Requests Per-Monitor-V2 DPI awareness for the current process so UIA bounding rectangles
/// match physical desktop pixels 1-to-1 on high-DPI displays. Safe to call multiple times.
pub fn enable_per_monitor_dpi_awareness() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::HiDpi::{
            SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        // SAFETY: standard Win32 process-level DPI awareness opt-in; returns 0 if already set.
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) != 0 }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Convenience helper: finds the first matching UIA element in `hwnd` and returns its screen `CuaRect`.
pub fn find_first_uia_element_rect(
    hwnd: u64,
    query: &UiaFindQuery,
) -> Result<Option<CuaRect>, CuaError> {
    let opts = UiaFindOptions {
        max_results: 1,
        ..Default::default()
    };
    let report = find_uia_elements_in_window(hwnd, query, &opts)?;
    Ok(report.matches.into_iter().next().map(|el| el.bounds))
}

/// Searches the live read-only UIA ControlView tree of an open window (`hwnd`) and returns
/// all elements matching `query` along with their screen rectangles and traversal statistics.
pub fn find_uia_elements_in_window(
    hwnd: u64,
    query: &UiaFindQuery,
    options: &UiaFindOptions,
) -> Result<UiaSearchReport, CuaError> {
    #[cfg(windows)]
    {
        find_uia_elements_win(hwnd, query, options)
    }

    #[cfg(not(windows))]
    {
        let _ = (hwnd, query, options);
        Err(CuaError::Win32Error(
            "Windows UIAutomation chỉ hỗ trợ trên hệ điều hành Windows".to_string(),
        ))
    }
}

#[cfg(windows)]
fn find_uia_elements_win(
    hwnd: u64,
    query: &UiaFindQuery,
    options: &UiaFindOptions,
) -> Result<UiaSearchReport, CuaError> {
    use std::collections::VecDeque;
    use std::ffi::c_void;
    use std::time::Instant;
    use windows::core::Interface;
    use windows::Win32::Foundation::{HWND, RPC_E_CHANGED_MODE};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomation2, IUIAutomationElement, IUIAutomationTreeWalker,
    };

    if hwnd == 0 {
        return Err(CuaError::WindowNotFound(0));
    }

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: only uninitialize COM if this thread initialized it successfully.
                unsafe { CoUninitialize() };
            }
        }
    }

    let started = Instant::now();

    // SAFETY: initialize COM in MTA mode with RAII guard.
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let should_uninit = if hr.is_ok() {
        true
    } else if hr == RPC_E_CHANGED_MODE {
        false
    } else {
        return Err(CuaError::Win32Error(format!(
            "CoInitializeEx(MTA) failed: {hr:?}"
        )));
    };
    let _com_guard = ComGuard(should_uninit);

    // SAFETY: standard OS in-proc COM object for read-only UI Automation.
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| CuaError::Win32Error(format!("CoCreateInstance(CUIAutomation): {e}")))?;

    if let Ok(auto2) = automation.cast::<IUIAutomation2>() {
        // SAFETY: bound UIA IPC wait so hung target windows cannot stall the caller.
        let _ = unsafe { auto2.SetConnectionTimeout(options.connection_timeout_ms) };
        let _ = unsafe { auto2.SetTransactionTimeout(options.transaction_timeout_ms) };
    }

    let win_hwnd = HWND(hwnd as usize as *mut c_void);
    // SAFETY: read-only root UIA element lookup from an open HWND.
    let root = unsafe { automation.ElementFromHandle(win_hwnd) }
        .map_err(|_| CuaError::WindowNotFound(hwnd))?;

    // SAFETY: read-only ControlViewWalker.
    let walker: IUIAutomationTreeWalker = unsafe { automation.ControlViewWalker() }
        .map_err(|e| CuaError::Win32Error(format!("ControlViewWalker failed: {e}")))?;

    let mut matches: Vec<UiaFoundElement> = Vec::new();
    let mut queue: VecDeque<(IUIAutomationElement, usize)> = VecDeque::new();
    queue.push_back((root, 0));

    let mut visited_nodes: usize = 0;
    let mut truncated = false;

    while let Some((elem, depth)) = queue.pop_front() {
        if visited_nodes >= options.max_visited || started.elapsed() >= options.timeout {
            truncated = true;
            break;
        }
        visited_nodes += 1;

        // Fail-closed: if password flag cannot be read or is true, skip element & subtree.
        let is_password = unsafe { elem.CurrentIsPassword() }
            .map(|b| b.as_bool())
            .unwrap_or(true);
        if is_password {
            continue;
        }

        let is_offscreen = unsafe { elem.CurrentIsOffscreen() }
            .map(|b| b.as_bool())
            .unwrap_or(false);
        let is_enabled = unsafe { elem.CurrentIsEnabled() }
            .map(|b| b.as_bool())
            .unwrap_or(false);
        let control_type_id = unsafe { elem.CurrentControlType() }
            .map(|ct| ct.0)
            .unwrap_or(uia_control_types::CUSTOM);
        let (role, control_type_name) = map_uia_control_type(control_type_id);

        let bounds = unsafe { elem.CurrentBoundingRectangle() }
            .map(|r| CuaRect::new(r.left, r.top, r.right - r.left, r.bottom - r.top))
            .unwrap_or_default();

        let name = unsafe { elem.CurrentName() }
            .map(|b| b.to_string())
            .unwrap_or_default();
        let automation_id = unsafe { elem.CurrentAutomationId() }
            .map(|b| b.to_string())
            .unwrap_or_default();

        let candidate = UiaFoundElement {
            name,
            automation_id,
            control_type_id,
            control_type_name: control_type_name.to_string(),
            role,
            bounds,
            is_enabled,
            is_offscreen,
            depth,
        };

        if matches_uia_query(&candidate, query) {
            matches.push(candidate);
            if matches.len() >= options.max_results {
                truncated = !queue.is_empty();
                break;
            }
        }

        if depth < options.max_depth && started.elapsed() < options.timeout {
            if let Ok(mut child) = unsafe { walker.GetFirstChildElement(&elem) } {
                loop {
                    if visited_nodes.saturating_add(queue.len()) >= options.max_visited {
                        truncated = true;
                        break;
                    }
                    queue.push_back((child.clone(), depth + 1));
                    match unsafe { walker.GetNextSiblingElement(&child) } {
                        Ok(next) => child = next,
                        Err(_) => break,
                    }
                }
            }
        }
    }

    Ok(UiaSearchReport {
        hwnd,
        matches,
        visited_nodes,
        truncated,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_element(
        name: &str,
        automation_id: &str,
        control_type_id: i32,
        bounds: CuaRect,
        is_offscreen: bool,
    ) -> UiaFoundElement {
        let (role, control_type_name) = map_uia_control_type(control_type_id);
        UiaFoundElement {
            name: name.to_string(),
            automation_id: automation_id.to_string(),
            control_type_id,
            control_type_name: control_type_name.to_string(),
            role,
            bounds,
            is_enabled: true,
            is_offscreen,
            depth: 3,
        }
    }

    fn sample_window(
        hwnd: u64,
        title: &str,
        class_name: &str,
        process_name: &str,
        is_minimized: bool,
    ) -> CuaWindowInfo {
        CuaWindowInfo {
            hwnd,
            pid: 1234,
            title: title.to_string(),
            class_name: class_name.to_string(),
            process_name: Some(process_name.to_string()),
            bounds: CuaRect::new(100, 100, 1200, 800),
            is_on_screen: !is_minimized,
            is_minimized,
            z_index: 0,
            is_uwp_frame: process_name.eq_ignore_ascii_case("ApplicationFrameHost.exe"),
            uwp_app_pid: None,
        }
    }

    #[test]
    fn anh_xa_uia_control_type_sang_ui_role_chinh_xac() {
        assert_eq!(
            map_uia_control_type(uia_control_types::BUTTON),
            (UiRole::Button, "Button")
        );
        assert_eq!(
            map_uia_control_type(uia_control_types::SPLIT_BUTTON),
            (UiRole::Button, "SplitButton")
        );
        assert_eq!(
            map_uia_control_type(uia_control_types::MENU_ITEM),
            (UiRole::MenuItem, "MenuItem")
        );
        assert_eq!(
            map_uia_control_type(uia_control_types::TAB_ITEM),
            (UiRole::TabItem, "TabItem")
        );
        assert_eq!(
            map_uia_control_type(uia_control_types::EDIT),
            (UiRole::Edit, "Edit")
        );
        assert_eq!(
            map_uia_control_type(uia_control_types::TREE_ITEM),
            (UiRole::ListItem, "TreeItem")
        );
        assert_eq!(map_uia_control_type(99999), (UiRole::Custom, "Custom"));
    }

    #[test]
    fn loc_phan_tu_theo_ten_vai_tro_va_bo_offscreen_rong() {
        let elems = vec![
            sample_element(
                "File",
                "FileMenu",
                uia_control_types::MENU_ITEM,
                CuaRect::new(20, 48, 44, 28),
                false,
            ),
            sample_element(
                "Settings",
                "SettingsButton",
                uia_control_types::BUTTON,
                CuaRect::new(920, 48, 36, 36),
                false,
            ),
            sample_element(
                "Settings",
                "SettingsLabel",
                uia_control_types::TEXT,
                CuaRect::new(40, 12, 80, 20),
                false,
            ),
            sample_element(
                "Settings Hidden",
                "SettingsHidden",
                uia_control_types::BUTTON,
                CuaRect::new(920, 48, 36, 36),
                true,
            ),
            sample_element(
                "Zero Area Button",
                "ZeroBtn",
                uia_control_types::BUTTON,
                CuaRect::new(10, 10, 0, 20),
                false,
            ),
        ];

        // Tìm theo tên + vai trò Button: phải khớp đúng 1 nút hiển thị, bỏ offscreen & rỗng.
        let q = UiaFindQuery::by_name("settings").with_role(UiRole::Button);
        let found = filter_uia_elements(&elems, &q, 10);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Settings");
        assert_eq!(found[0].bounds, CuaRect::new(920, 48, 36, 36));
        assert_eq!(found[0].bounds.center(), (938, 66));

        // Tìm chính xác tên MenuItem "file" (không phân biệt hoa thường).
        let q_exact = UiaFindQuery::by_exact_name("file").with_role(UiRole::MenuItem);
        let found_exact = filter_uia_elements(&elems, &q_exact, 10);
        assert_eq!(found_exact.len(), 1);
        assert_eq!(found_exact[0].automation_id, "FileMenu");

        // Khi cho phép include_offscreen_or_empty, phải thấy thêm nút offscreen.
        let q_all = UiaFindQuery::by_name("settings")
            .with_role(UiRole::Button)
            .include_offscreen_or_empty(true);
        assert_eq!(filter_uia_elements(&elems, &q_all, 10).len(), 2);
    }

    #[test]
    fn loc_theo_automation_id_va_gioi_han_max_results() {
        let elems = vec![
            sample_element(
                "Back",
                "NavViewBackButton",
                uia_control_types::BUTTON,
                CuaRect::new(12, 12, 40, 36),
                false,
            ),
            sample_element(
                "Close",
                "CloseButton",
                uia_control_types::BUTTON,
                CuaRect::new(1160, 0, 46, 32),
                false,
            ),
        ];

        let q_id = UiaFindQuery::default()
            .with_role(UiRole::Button)
            .with_automation_id("navviewback");
        let found = filter_uia_elements(&elems, &q_id, 5);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Back");

        let q_buttons = UiaFindQuery::by_role(UiRole::Button);
        assert_eq!(filter_uia_elements(&elems, &q_buttons, 1).len(), 1);
        assert_eq!(filter_uia_elements(&elems, &q_buttons, 0).len(), 0);
    }

    #[test]
    fn chon_cua_so_theo_goi_y_bo_qua_cua_so_thu_nho() {
        let windows = vec![
            sample_window(0x1001, "Untitled - Notepad", "Notepad", "Notepad.exe", true),
            sample_window(
                0x1002,
                "notes.txt - Notepad",
                "Notepad",
                "Notepad.exe",
                false,
            ),
            sample_window(
                0x2001,
                "Settings",
                "ApplicationFrameWindow",
                "ApplicationFrameHost.exe",
                false,
            ),
            sample_window(
                0x3001,
                "Home - File Explorer",
                "CabinetWClass",
                "explorer.exe",
                false,
            ),
        ];

        let np = select_window_by_hint(&windows, &["notepad"], &["Notepad"]).unwrap();
        assert_eq!(np.hwnd, 0x1002);

        let st = select_window_by_hint(&windows, &["settings", "cài đặt"], &[]).unwrap();
        assert_eq!(st.hwnd, 0x2001);

        let ex = select_window_by_hint(&windows, &["file explorer"], &["CabinetWClass"]).unwrap();
        assert_eq!(ex.hwnd, 0x3001);
    }

    #[test]
    fn phan_tich_ten_vai_tro_parse_ui_role() {
        assert_eq!(parse_ui_role("Button"), Some(UiRole::Button));
        assert_eq!(parse_ui_role("menu_item"), Some(UiRole::MenuItem));
        assert_eq!(parse_ui_role("TabItem"), Some(UiRole::TabItem));
        assert_eq!(parse_ui_role("tree_item"), Some(UiRole::ListItem));
        assert_eq!(parse_ui_role("unknown_role_xyz"), None);
    }

    #[test]
    fn hwnd_bang_khong_tra_loi_khong_panic() {
        let res = find_uia_elements_in_window(
            0,
            &UiaFindQuery::by_role(UiRole::Button),
            &UiaFindOptions::default(),
        );
        assert!(res.is_err());
    }
}
