use liva_native_core::{
    authorize_command, handle_command_as, AppState, CommandPrincipal, VoiceCoordinator,
    VoiceIpcEvent, WakeProbeResponse,
};
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::sync::Mutex;
use tauri::menu::{MenuBuilder, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::Emitter;
use tauri::Manager;
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use tauri_plugin_notification::NotificationExt;

/// K49 (BL-26 phần 1): Khởi động cùng hệ thống mặc định TẮT; vỏ desktop tuyệt đối
/// không tự gọi `autolaunch().enable()` lúc khởi động.
pub const AUTOSTART_DEFAULT_ENABLED: bool = false;

/// K49 (BL-26 phần 1): Phím tắt toàn cục duy nhất được đăng ký bởi vỏ desktop
/// (chụp giác quan — gọi cùng luồng `vision:capture` của Widget).
pub const GLOBAL_SENSORY_SHORTCUT: &str = "Ctrl+Shift+S";

/// Sự kiện phát duy nhất tới cửa sổ `widget` khi nhấn `Ctrl+Shift+S` toàn cục.
pub const GLOBAL_SENSORY_CAPTURE_EVENT: &str = "liva:global-sensory-capture";

/// Sự kiện phát tới cửa sổ `dashboard` khi trạng thái đăng ký phím tắt toàn cục sẵn sàng.
pub const GLOBAL_SHORTCUT_STATUS_EVENT: &str = "liva:global-shortcut-status";

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GlobalShortcutStatus {
    pub shortcut: String,
    pub registered: bool,
    pub error: Option<String>,
}

impl Default for GlobalShortcutStatus {
    fn default() -> Self {
        Self {
            shortcut: GLOBAL_SENSORY_SHORTCUT.to_string(),
            registered: false,
            error: None,
        }
    }
}

pub struct GlobalShortcutStatusState(Mutex<GlobalShortcutStatus>);

impl Default for GlobalShortcutStatusState {
    fn default() -> Self {
        Self(Mutex::new(GlobalShortcutStatus::default()))
    }
}

impl GlobalShortcutStatusState {
    pub fn snapshot(&self) -> GlobalShortcutStatus {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn update(&self, status: GlobalShortcutStatus) {
        let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        *guard = status;
    }
}

/// Xây dựng phím tắt toàn cục duy nhất `Ctrl+Shift+S` (không đăng ký phím khác).
pub fn sensory_capture_shortcut() -> Shortcut {
    Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyS)
}

/// Chỉ phát sự kiện chụp giác quan đúng khi phím `Ctrl+Shift+S` được nhấn (`Pressed`),
/// bỏ qua sự kiện nhả phím (`Released`) và mọi tổ hợp khác.
pub fn should_dispatch_global_shortcut(state: ShortcutState, shortcut: &Shortcut) -> bool {
    state == ShortcutState::Pressed && *shortcut == sensory_capture_shortcut()
}

/// Quy đổi kết quả đăng ký phím tắt thành trạng thái hiển thị ở Cài đặt.
/// Xung đột phím (bị app khác giữ) chỉ trả về `registered = false` kèm thông điệp lỗi,
/// tuyệt đối không làm sập ứng dụng.
pub fn record_global_shortcut_registration_result(
    result: Result<(), String>,
) -> GlobalShortcutStatus {
    match result {
        Ok(()) => GlobalShortcutStatus {
            shortcut: GLOBAL_SENSORY_SHORTCUT.to_string(),
            registered: true,
            error: None,
        },
        Err(err) => GlobalShortcutStatus {
            shortcut: GLOBAL_SENSORY_SHORTCUT.to_string(),
            registered: false,
            error: Some(err),
        },
    }
}

/// Chỉ cửa sổ `dashboard` được đọc trạng thái phím tắt toàn cục trong Cài đặt.
pub fn authorize_dashboard_only_command(window_label: &str, command: &str) -> Result<(), String> {
    if window_label == "dashboard" {
        Ok(())
    } else {
        Err(format!(
            "Cửa sổ '{window_label}' không được phép gọi lệnh '{command}'"
        ))
    }
}

#[tauri::command]
fn get_global_shortcut_status(
    window: tauri::Window,
    state: tauri::State<'_, GlobalShortcutStatusState>,
) -> Result<GlobalShortcutStatus, String> {
    authorize_dashboard_only_command(window.label(), "get_global_shortcut_status")?;
    Ok(state.snapshot())
}

/// K64 (N60): Thông báo hệ thống khi hẹn giờ/báo thức đổ chuông — mặc định BẬT,
/// chỉ gửi khi cửa sổ Lyra không ở trước mặt và không gửi loại thông báo nào khác.
pub const TIMER_NOTIFICATION_DEFAULT_ENABLED: bool = true;

/// Tên sự kiện Tauri chuyển tiếp từ kênh broadcast `TimerFiredEvent` sang giao diện.
pub const TIMER_FIRED_EVENT: &str = "timer:fired";

const TIMER_NOTIFICATION_PREF_FILE: &str = "timer_notification.json";
const MAX_SEEN_TIMER_NOTIFICATION_IDS: usize = 256;
const LYRA_WINDOW_LABELS: &[&str] = &["dashboard", "widget", "setup"];

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TimerNotificationPref {
    pub enabled: bool,
}

/// Trạng thái bật/tắt thông báo hệ thống cho hẹn giờ/báo thức, lưu bền vào file riêng
/// trong thư mục dữ liệu ứng dụng cục bộ để không chạm `commands/config.rs`.
pub struct TimerNotificationState {
    enabled: AtomicBool,
    pref_path: Mutex<Option<std::path::PathBuf>>,
}

impl Default for TimerNotificationState {
    fn default() -> Self {
        Self {
            enabled: AtomicBool::new(TIMER_NOTIFICATION_DEFAULT_ENABLED),
            pref_path: Mutex::new(None),
        }
    }
}

impl TimerNotificationState {
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::SeqCst)
    }

    /// Gắn đường dẫn file tuỳ chọn và nạp lại giá trị đã lưu (nếu có); không có hoặc hỏng
    /// thì giữ nguyên mặc định bật (`TIMER_NOTIFICATION_DEFAULT_ENABLED`).
    pub fn attach_and_load(&self, path: Option<std::path::PathBuf>) -> bool {
        let loaded = match path.as_deref() {
            Some(p) => load_timer_notification_pref(p),
            None => TIMER_NOTIFICATION_DEFAULT_ENABLED,
        };
        {
            let mut guard = self.pref_path.lock().unwrap_or_else(|e| e.into_inner());
            *guard = path;
        }
        self.enabled.store(loaded, Ordering::SeqCst);
        loaded
    }

    /// Lưu tuỳ chọn xuống đĩa (nếu đã gắn đường dẫn) rồi cập nhật bộ nhớ.
    pub fn set_enabled(&self, enabled: bool) -> Result<bool, String> {
        let path_opt = self
            .pref_path
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(path) = path_opt {
            save_timer_notification_pref(&path, enabled)?;
        }
        self.enabled.store(enabled, Ordering::SeqCst);
        Ok(enabled)
    }
}

pub fn load_timer_notification_pref(path: &std::path::Path) -> bool {
    match std::fs::read_to_string(path) {
        Ok(raw) => match serde_json::from_str::<TimerNotificationPref>(&raw) {
            Ok(pref) => pref.enabled,
            Err(err) => {
                tracing::warn!(
                    path = %path.display(),
                    "File tuỳ chọn thông báo hẹn giờ hỏng, quay về mặc định bật: {err}"
                );
                TIMER_NOTIFICATION_DEFAULT_ENABLED
            }
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            TIMER_NOTIFICATION_DEFAULT_ENABLED
        }
        Err(err) => {
            tracing::warn!(
                path = %path.display(),
                "Không đọc được file tuỳ chọn thông báo hẹn giờ, quay về mặc định bật: {err}"
            );
            TIMER_NOTIFICATION_DEFAULT_ENABLED
        }
    }
}

pub fn save_timer_notification_pref(path: &std::path::Path, enabled: bool) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Không tạo được thư mục lưu tuỳ chọn thông báo: {e}"))?;
    }
    let payload = serde_json::to_string(&TimerNotificationPref { enabled })
        .map_err(|e| format!("Không tuần tự hoá được tuỳ chọn thông báo: {e}"))?;
    std::fs::write(path, payload)
        .map_err(|e| format!("Không ghi được tuỳ chọn thông báo hẹn giờ: {e}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowVisibilityState {
    pub visible: bool,
    pub minimized: bool,
    pub focused: bool,
}

/// Một cửa sổ Lyra chỉ được coi là đang ở trước mặt người dùng khi nó đang hiện,
/// không bị thu nhỏ và đang giữ tiêu điểm (focused).
pub fn is_window_in_foreground(state: WindowVisibilityState) -> bool {
    state.visible && !state.minimized && state.focused
}

/// Kiểm tra xem có ít nhất một cửa sổ Lyra nào đang ở trước mặt người dùng không.
pub fn is_any_window_in_foreground(windows: &[WindowVisibilityState]) -> bool {
    windows.iter().copied().any(is_window_in_foreground)
}

/// Chỉ gửi thông báo hệ thống khi người dùng đang bật tuỳ chọn VÀ không có cửa sổ Lyra
/// nào ở trước mặt.
pub fn should_send_timer_notification(enabled: bool, lyra_in_foreground: bool) -> bool {
    enabled && !lyra_in_foreground
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimerSystemNotification {
    pub timer_id: String,
    pub title: String,
    pub body: String,
}

/// Dựng tiêu đề và nội dung thông báo hệ thống từ [`liva_native_core::commands::timer::TimerFiredEvent`].
pub fn build_timer_system_notification(
    event: &liva_native_core::commands::timer::TimerFiredEvent,
) -> TimerSystemNotification {
    let clean_label: String = event
        .label
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(200)
        .collect();
    let is_alarm = event.kind == "alarm";
    let title = if is_alarm {
        "Lyra — Báo thức".to_string()
    } else {
        "Lyra — Hết giờ".to_string()
    };
    let body = if clean_label.is_empty() {
        if is_alarm {
            "Báo thức đã đến giờ.".to_string()
        } else {
            "Hẹn giờ đã kết thúc.".to_string()
        }
    } else if is_alarm {
        format!("Báo thức: {clean_label}")
    } else {
        format!("Hẹn giờ: {clean_label}")
    };
    TimerSystemNotification {
        timer_id: event.id.clone(),
        title,
        body,
    }
}

#[tauri::command]
fn get_timer_notification_enabled(
    window: tauri::Window,
    state: tauri::State<'_, TimerNotificationState>,
) -> Result<bool, String> {
    authorize_dashboard_only_command(window.label(), "get_timer_notification_enabled")?;
    Ok(state.is_enabled())
}

#[tauri::command]
fn set_timer_notification_enabled(
    window: tauri::Window,
    state: tauri::State<'_, TimerNotificationState>,
    enabled: bool,
) -> Result<bool, String> {
    authorize_dashboard_only_command(window.label(), "set_timer_notification_enabled")?;
    state.set_enabled(enabled)
}

pub const TRAY_ID: &str = "lyra-tray";
pub const TRAY_MENU_OPEN_ID: &str = "tray_open";
pub const TRAY_MENU_HIDE_ID: &str = "tray_hide";
pub const TRAY_MENU_QUIT_ID: &str = "tray_quit";
pub const TRAY_LABEL_OPEN: &str = "Mở Lyra";
pub const TRAY_LABEL_HIDE: &str = "Ẩn";
pub const TRAY_LABEL_QUIT: &str = "Thoát";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Open,
    Hide,
    Quit,
}

pub fn parse_tray_menu_id(id: &str) -> Option<TrayAction> {
    match id {
        TRAY_MENU_OPEN_ID => Some(TrayAction::Open),
        TRAY_MENU_HIDE_ID => Some(TrayAction::Hide),
        TRAY_MENU_QUIT_ID => Some(TrayAction::Quit),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosePolicy {
    HideInstead,
    AllowClose,
}

/// Đóng cửa sổ Dashboard vẫn chỉ ẩn (giữ Lyra chạy dưới tray), chỉ cho đóng hẳn
/// khi người dùng đã chọn "Thoát" từ tray.
pub fn window_close_policy(window_label: &str, is_quitting: bool) -> ClosePolicy {
    if is_quitting {
        return ClosePolicy::AllowClose;
    }
    if window_label == "dashboard" {
        ClosePolicy::HideInstead
    } else {
        ClosePolicy::AllowClose
    }
}

/// Giữ toàn bộ tác vụ nền do vỏ desktop sở hữu (dịch vụ lõi + bộ chuyển tiếp
/// sự kiện) để đường "Thoát" từ tray huỷ và đợi chúng dừng sạch trước khi rời
/// vòng lặp Tauri, không dùng kill tiến trình.
#[derive(Default)]
struct BackgroundServicesState {
    tasks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
    quitting: AtomicBool,
}

impl BackgroundServicesState {
    fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }

    /// Trả về `true` đúng một lần ở lần gọi đầu tiên (chống gọi lặp khi bấm Thoát hai lần).
    fn begin_quit(&self) -> bool {
        !self.quitting.swap(true, Ordering::SeqCst)
    }

    fn register_tasks(&self, handles: impl IntoIterator<Item = tokio::task::JoinHandle<()>>) {
        let mut guard = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
        guard.extend(handles);
    }

    fn take_tasks(&self) -> Vec<tokio::task::JoinHandle<()>> {
        let mut guard = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *guard)
    }

    async fn shutdown_registered_tasks(&self) {
        let tasks = self.take_tasks();
        if tasks.is_empty() {
            return;
        }
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            liva_native_core::boot::stop_background_services(tasks),
        )
        .await;
    }
}

struct NativeCoreState(Arc<AppState>);

#[derive(Clone)]
pub struct VoiceCoordinatorState(pub Arc<tokio::sync::Mutex<Option<Arc<VoiceCoordinator>>>>);

static VOICE_ROUTE_WATCHER: Mutex<Option<tauri::async_runtime::JoinHandle<()>>> = Mutex::new(None);

/// [Phase 5.1] LIVA Tauri Host — Multi-Window Desktop Shell (Optimized)
/// =========================================================
/// Architecture: Tauri (Rust) → WebView (liva-ui Vue.js)
///
/// Windows:
///   - widget:    Transparent overlay (3D avatar, chat bubble)
///   - dashboard: Full management UI (AI settings, avatar gallery, etc.)
///
/// Gateway: Replaced by Unified Native Engine (liva-native-core) running in-process.
///          UI communicates directly via Tauri IPC commands.

#[derive(Default)]
struct InteractiveZones {
    zones: Mutex<Vec<Rect>>,
}

#[derive(Default)]
struct EcoModeState {
    enabled: AtomicBool,
}

struct StrongholdKey(Mutex<Option<Vec<u8>>>);

#[derive(Default)]
#[allow(dead_code)]
struct StrongholdVaultLock(Mutex<()>);

static VAULT_FILE_LOCK: Mutex<()> = Mutex::new(());

#[derive(serde::Deserialize, serde::Serialize, Clone, Debug)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

fn check_cursor_in_zones(rx: f64, ry: f64, zones: &[Rect]) -> (bool, f64) {
    let mut is_inside = false;
    let mut min_distance = f64::MAX;

    for rect in zones {
        let dx = if rx < rect.x {
            rect.x - rx
        } else if rx > rect.x + rect.width {
            rx - (rect.x + rect.width)
        } else {
            0.0
        };

        let dy = if ry < rect.y {
            rect.y - ry
        } else if ry > rect.y + rect.height {
            ry - (rect.y + rect.height)
        } else {
            0.0
        };

        let dist = (dx * dx + dy * dy).sqrt();
        if dist < min_distance {
            min_distance = dist;
        }
        if dx == 0.0 && dy == 0.0 {
            is_inside = true;
        }
    }

    (is_inside, min_distance)
}

#[tauri::command]
fn toggle_ghost_mode(window: tauri::Window, enabled: bool) -> Result<(), String> {
    window
        .set_ignore_cursor_events(enabled)
        .map_err(|e| format!("Failed to set ghost mode: {}", e))
}

#[tauri::command]
fn set_eco_mode(eco_state: tauri::State<'_, EcoModeState>, enabled: bool) -> Result<(), String> {
    eco_state.enabled.store(enabled, Ordering::Relaxed);
    println!("[LIVA Tauri] Eco Mode state synchronized: {}", enabled);
    Ok(())
}

#[tauri::command]
fn update_interactive_zones(
    zones_state: tauri::State<'_, InteractiveZones>,
    zones: Vec<Rect>,
) -> Result<(), String> {
    let mut current_zones = zones_state.zones.lock().map_err(|e| e.to_string())?;
    *current_zones = zones;
    Ok(())
}

#[tauri::command]
fn open_dashboard(handle: tauri::AppHandle) -> Result<(), String> {
    if let Some(dashboard) = handle.get_webview_window("dashboard") {
        dashboard
            .show()
            .map_err(|e| format!("Failed to show dashboard: {}", e))?;
        dashboard
            .set_focus()
            .map_err(|e| format!("Failed to focus dashboard: {}", e))?;
    } else {
        // Recreate the dashboard window dynamically if closed/destroyed
        let _ = tauri::WebviewWindowBuilder::new(
            &handle,
            "dashboard",
            tauri::WebviewUrl::App("dashboard.html".into()),
        )
        .title("Lyra Dashboard")
        .decorations(false)
        .min_inner_size(900.0, 600.0)
        .inner_size(1200.0, 800.0)
        .resizable(true)
        .center()
        .build()
        .map_err(|e| format!("Failed to create dashboard window: {}", e))?;
    }
    Ok(())
}

fn show_lyra_windows(handle: &tauri::AppHandle) {
    if let Some(widget) = handle.get_webview_window("widget") {
        if let Err(e) = widget.show() {
            tracing::warn!("Không hiện được cửa sổ widget từ tray: {e}");
        }
    }
    if let Err(e) = open_dashboard(handle.clone()) {
        tracing::warn!("Không mở được Dashboard từ tray: {e}");
    }
}

fn hide_lyra_windows(handle: &tauri::AppHandle) {
    for label in ["dashboard", "widget", "setup"] {
        if let Some(window) = handle.get_webview_window(label) {
            if let Err(e) = window.hide() {
                tracing::warn!("Không ẩn được cửa sổ '{label}' từ tray: {e}");
            }
        }
    }
}

/// Tắt sạch lõi (`boot::stop_background_services`, dừng voice/TTS/watcher) rồi
/// gọi `app.exit(0)` theo vòng đời chuẩn của Tauri thay vì kill tiến trình.
fn request_graceful_quit(handle: &tauri::AppHandle) {
    let bg_state = handle.state::<BackgroundServicesState>();
    if !bg_state.begin_quit() {
        return;
    }

    tracing::info!("[LIVA Tauri] Tray Quit requested — starting graceful shutdown...");
    hide_lyra_windows(handle);

    let app_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        if let Ok(mut watcher) = VOICE_ROUTE_WATCHER.lock() {
            if let Some(task) = watcher.take() {
                task.abort();
            }
        }

        let coordinator_state = app_handle.state::<VoiceCoordinatorState>();
        {
            let mut coord_guard = coordinator_state.0.lock().await;
            let _ = coord_guard.take();
        }

        let core_state = app_handle.state::<NativeCoreState>().0.clone();
        core_state.tts_player.stop().await;
        if let Ok(mut tts_guard) =
            tokio::time::timeout(std::time::Duration::from_millis(500), core_state.tts.lock()).await
        {
            if let Some(ref mut tts_mgr) = *tts_guard {
                tts_mgr.stop().await;
            }
        }

        let bg_state = app_handle.state::<BackgroundServicesState>();
        bg_state.shutdown_registered_tasks().await;

        let _ = app_handle.remove_tray_by_id(TRAY_ID);
        tracing::info!("[LIVA Tauri] Core background services stopped; exiting cleanly.");
        app_handle.exit(0);
    });
}

fn handle_tray_menu_event(handle: &tauri::AppHandle, menu_id: &str) {
    match parse_tray_menu_id(menu_id) {
        Some(TrayAction::Open) => show_lyra_windows(handle),
        Some(TrayAction::Hide) => hide_lyra_windows(handle),
        Some(TrayAction::Quit) => request_graceful_quit(handle),
        None => tracing::debug!("Bỏ qua mục menu tray không rõ: {menu_id}"),
    }
}

fn setup_system_tray(handle: &tauri::AppHandle) -> Result<(), String> {
    let open_item = MenuItem::with_id(
        handle,
        TRAY_MENU_OPEN_ID,
        TRAY_LABEL_OPEN,
        true,
        None::<&str>,
    )
    .map_err(|e| format!("Không tạo được mục tray '{TRAY_LABEL_OPEN}': {e}"))?;
    let hide_item = MenuItem::with_id(
        handle,
        TRAY_MENU_HIDE_ID,
        TRAY_LABEL_HIDE,
        true,
        None::<&str>,
    )
    .map_err(|e| format!("Không tạo được mục tray '{TRAY_LABEL_HIDE}': {e}"))?;
    let sep = PredefinedMenuItem::separator(handle)
        .map_err(|e| format!("Không tạo được đường ngăn menu tray: {e}"))?;
    let quit_item = MenuItem::with_id(
        handle,
        TRAY_MENU_QUIT_ID,
        TRAY_LABEL_QUIT,
        true,
        None::<&str>,
    )
    .map_err(|e| format!("Không tạo được mục tray '{TRAY_LABEL_QUIT}': {e}"))?;

    let menu = MenuBuilder::new(handle)
        .items(&[&open_item, &hide_item, &sep, &quit_item])
        .build()
        .map_err(|e| format!("Không dựng được menu tray: {e}"))?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Lyra")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            handle_tray_menu_event(app, event.id().as_ref());
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            ) {
                show_lyra_windows(tray.app_handle());
            }
        });

    if let Some(icon) = handle.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    builder
        .build(handle)
        .map_err(|e| format!("Không khởi tạo được biểu tượng system tray: {e}"))?;

    Ok(())
}

/// Mở cửa sổ chuẩn bị model (`setup.html`). Idempotent: đã mở thì đưa lên trước.
fn mo_cua_so_setup(handle: &tauri::AppHandle) -> Result<(), String> {
    if let Some(w) = handle.get_webview_window("setup") {
        let _ = w.show();
        return w.set_focus().map_err(|e| e.to_string());
    }
    tauri::WebviewWindowBuilder::new(handle, "setup", tauri::WebviewUrl::App("setup.html".into()))
        .title("Lyra — Chuẩn bị lần đầu")
        .inner_size(680.0, 620.0)
        .resizable(true)
        .center()
        .build()
        .map(|_| ())
        .map_err(|e| format!("Không mở được cửa sổ thiết lập: {e}"))
}

#[tauri::command]
fn open_setup(handle: tauri::AppHandle) -> Result<(), String> {
    mo_cua_so_setup(&handle)
}

/// Còn thiếu model **bắt buộc** không? `false` khi không đọc nổi danh sách —
/// một cửa sổ thiết lập bật lên vì lỗi nội bộ còn khó hiểu hơn là không bật.
fn thieu_model_bat_buoc() -> bool {
    match liva_native_core::setup::load_manifest() {
        Ok(m) => {
            let st = liva_native_core::setup::status(
                &m,
                "minimal",
                &liva_native_core::configured_models_dir(),
                &liva_native_core::resource_write_root(),
            );
            st.blocking
        }
        Err(e) => {
            tracing::warn!("Không đọc được danh sách model ({e}) — bỏ qua màn hình thiết lập");
            false
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BeMatKhoiDong {
    Setup,
    Dashboard,
}

fn chon_be_mat_khoi_dong(thieu_model_bat_buoc: bool) -> BeMatKhoiDong {
    if thieu_model_bat_buoc {
        BeMatKhoiDong::Setup
    } else {
        BeMatKhoiDong::Dashboard
    }
}

/// Nhãn salt cố định (domain-separation) khi dùng env password KHÔNG kèm
/// `LIVA_STRONGHOLD_SALT`. KHÔNG còn là bí mật (password giờ ngẫu nhiên/máy hoặc
/// do người dùng cấp) — chỉ để tách miền khoá.
const VAULT_SALT_LABEL: &[u8] = b"LIVA_STRONGHOLD_PERSISTENT_SALT_KEY";

/// Dẫn xuất khoá vault 32B từ (password, salt) bằng Argon2id.
///
/// ⚠️ KHÔNG đổi tham số Argon2 và KHÔNG bump `rust-argon2` (đang 2.1.0): vault
/// cũ được mã hoá bằng ĐÚNG `Config { variant: Argon2id, hash_length: 32,
/// ..Config::default() }` của phiên bản này. Đổi bất kỳ tham số nào = khoá tính
/// sai = KHÔNG mở lại được vault (mất API key đã lưu + hỏng đường legacy rescue).
fn derive_vault_key(password: &[u8], salt: &[u8]) -> Result<Vec<u8>, String> {
    let config = argon2::Config {
        variant: argon2::Variant::Argon2id,
        hash_length: 32,
        ..argon2::Config::default()
    };
    argon2::hash_raw(password, salt, &config).map_err(|e| format!("Argon2 fail: {}", e))
}

/// Khoá vault CŨ (hằng số hardcode công khai) — CHỈ để ĐỌC vault chưa migrate.
/// KHÔNG bao giờ là khoá GHI (song song `DEFAULT_ENCRYPTION_KEY` làm khoá phụ
/// cứu dữ liệu trong `resolve_and_rekey`). Đây là NƠI DUY NHẤT hai hằng cũ còn
/// tồn tại; xoá được ở release sau khi mọi máy dev đã migrate.
fn legacy_vault_key() -> Result<Vec<u8>, String> {
    derive_vault_key(b"LIVA_DEFAULT_SECURE_PASSWORD", VAULT_SALT_LABEL)
}

/// Fail-soft reset (quyết định người dùng): sao lưu vault + bí mật KHÔNG mở được
/// rồi để hệ thống tạo mới. Vault chứa API key NHẬP LẠI ĐƯỢC nên reset chấp nhận
/// được — KHÁC HẲN facts DB (ký ức không tái tạo → facts fail-closed + escrow).
fn fail_soft_reset_vault(dir: &std::path::Path, snapshot: &std::path::Path) {
    let stamp = std::process::id();
    if snapshot.exists() {
        let _ = std::fs::rename(snapshot, dir.join(format!("liva_vault.app.bak-{stamp}")));
    }
    let secret = dir.join(liva_native_core::keystore::VAULT_SECRET_FILE);
    if secret.exists() {
        let _ = std::fs::rename(&secret, dir.join(format!(".vault_secret.bak-{stamp}")));
    }
    liva_native_core::keystore::show_message_box(
        "Lyra — kho bí mật được đặt lại",
        "Không mở được kho API key cũ (đổi/cài lại Windows?). Kho cũ đã được sao lưu; \
         hãy nhập lại API key trong phần Cài đặt. Ký ức (facts) KHÔNG bị ảnh hưởng.",
    );
}

/// H5: thoát với DIALOG lỗi thay vì panic im lặng. Boot fail (thiếu vec0.dll,
/// DB hỏng hoặc không mở được khoá thiết bị) trước đây `.expect()` → vỏ Tauri panic mà người
/// dùng chỉ thấy "app không mở". Nay hiện MessageBox có hướng khắc phục
/// (`db_error_hint` dùng chung với gateway) rồi thoát sạch.
fn die_tauri_boot(context: &str, err: impl std::fmt::Display) -> ! {
    let e = err.to_string();
    let hint = liva_native_core::db_error_hint(&e);
    // `BootError::db` đã gắn hint vào context để gateway standalone cũng nhận
    // được. Không lặp lại cùng đoạn trong dialog Tauri.
    let suffix = if hint.is_empty() || context.contains(hint.trim()) {
        ""
    } else {
        hint
    };
    let msg = format!("Lyra không khởi động được.\n\n{context}:\n{e}{}", suffix);
    liva_native_core::keystore::show_message_box("Lyra — lỗi khởi động", &msg);
    eprintln!("{msg}");
    std::process::exit(1);
}

fn get_vault_key(app: &tauri::AppHandle) -> Result<Vec<u8>, String> {
    let key_state = app.state::<StrongholdKey>();
    let mut cached_key = key_state.0.lock().map_err(|e| e.to_string())?;
    if let Some(ref key) = *cached_key {
        return Ok(key.clone());
    }

    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    let snapshot = dir.join("liva_vault.app");

    // Env override (giữ contract cũ lenient): PASSWORD set → dùng nó; salt từ
    // LIVA_STRONGHOLD_SALT hoặc nhãn cố định. Byte-identical với hành vi cũ nên
    // ai đặt custom password mở vault thẳng, không cần migrate.
    if let Ok(pw) = std::env::var("LIVA_STRONGHOLD_PASSWORD") {
        if !pw.is_empty() {
            let salt = std::env::var("LIVA_STRONGHOLD_SALT")
                .map(|s| s.into_bytes())
                .unwrap_or_else(|_| VAULT_SALT_LABEL.to_vec());
            let key = derive_vault_key(pw.as_bytes(), &salt)?;
            *cached_key = Some(key.clone());
            return Ok(key);
        }
    }

    // Bí mật per-machine niêm phong DPAPI (BỎ hardcode). Mất DPAPI (Locked) →
    // fail-soft reset rồi sinh lại.
    let (pw, salt, generated) = match liva_native_core::keystore::load_or_create_vault_secret(&dir)
    {
        Ok(t) => t,
        Err(liva_native_core::keystore::KeyError::Locked(_)) => {
            fail_soft_reset_vault(&dir, &snapshot);
            liva_native_core::keystore::load_or_create_vault_secret(&dir)
                .map_err(|e| e.to_string())?
        }
        Err(e) => return Err(e.to_string()),
    };
    let key = derive_vault_key(&pw, &salt)?;

    // Vừa sinh .vault_secret mà snapshot ĐÃ tồn tại → vault cũ (khoá legacy).
    // Thử migrate lossless; lỗi bất kỳ → fail-soft reset (không kẹt boot).
    if generated && snapshot.exists() {
        if let Err(e) = migrate_legacy_vault(&snapshot, &key) {
            tracing::warn!("Migrate vault legacy thất bại ({e}) → reset an toàn");
            fail_soft_reset_vault(&dir, &snapshot);
        }
    }

    *cached_key = Some(key.clone());
    Ok(key)
}

/// Mở vault cũ bằng khoá legacy, chuyển toàn bộ key-value sang khoá mới —
/// crash-safe: ghi `.new` → verify round-trip đủ key → rename atomic, giữ
/// `.legacybak`. Vault legacy rỗng → nghi ngờ, bỏ (không ghi đè rỗng).
fn migrate_legacy_vault(snapshot: &std::path::Path, new_key: &[u8]) -> Result<(), String> {
    use tauri_plugin_stronghold::stronghold::Stronghold;

    let legacy = legacy_vault_key()?;
    let old = Stronghold::new(snapshot, legacy).map_err(|e| format!("mở vault legacy: {:?}", e))?;
    let client = old
        .load_client("liva_client")
        .map_err(|e| format!("load client legacy: {:?}", e))?;
    let store = client.store();
    let keys = store
        .keys()
        .map_err(|e| format!("enumerate keys: {:?}", e))?;
    if keys.is_empty() {
        return Err("vault legacy rỗng — nghi ngờ, bỏ migrate".into());
    }
    let mut pairs: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    for k in &keys {
        if let Some(v) = store.get(k).map_err(|e| format!("get: {:?}", e))? {
            pairs.push((k.clone(), v));
        }
    }

    let new_path = snapshot.with_extension("app.new");
    let _ = std::fs::remove_file(&new_path);
    {
        let newsh = Stronghold::new(&new_path, new_key.to_vec())
            .map_err(|e| format!("tạo vault mới: {:?}", e))?;
        let nc = newsh
            .create_client("liva_client")
            .map_err(|e| format!("create client mới: {:?}", e))?;
        for (k, v) in &pairs {
            nc.store()
                .insert(k.clone(), v.clone(), None)
                .map_err(|e| format!("insert mới: {:?}", e))?;
        }
        newsh
            .save()
            .map_err(|e| format!("save vault mới: {:?}", e))?;
    }
    // Verify round-trip: mở lại `.new` bằng new_key, đủ số key.
    {
        let check = Stronghold::new(&new_path, new_key.to_vec())
            .map_err(|e| format!("mở lại .new: {:?}", e))?;
        let cc = check
            .load_client("liva_client")
            .map_err(|e| format!("load .new: {:?}", e))?;
        let got = cc
            .store()
            .keys()
            .map_err(|e| format!("keys .new: {:?}", e))?;
        if got.len() != pairs.len() {
            let _ = std::fs::remove_file(&new_path);
            return Err(format!(
                "verify .new lệch số key: {} != {}",
                got.len(),
                pairs.len()
            ));
        }
    }
    // Atomic: giữ bản gốc tới phút chót.
    std::fs::rename(snapshot, snapshot.with_extension("app.legacybak"))
        .map_err(|e| e.to_string())?;
    std::fs::rename(&new_path, snapshot).map_err(|e| e.to_string())?;
    Ok(())
}

const VAULT_SECRET_KEYS: &[&str] = &[
    "ai/cloud_api_key",
    "search/tavily_api_key",
    "weather/api_key",
    "telegram/bot_token",
    "zalo/access_token",
    "zalo/app_secret",
    "email/password",
    "google/client_secret",
];
const MAX_VAULT_SECRET_BYTES: usize = 16 * 1024;

fn validate_vault_secret_key(key: &str) -> Result<(), String> {
    if !VAULT_SECRET_KEYS.contains(&key) {
        return Err("vault secret key is not allowed".to_string());
    }
    Ok(())
}

fn validate_vault_secret_input(key: &str, value: &str) -> Result<(), String> {
    validate_vault_secret_key(key)?;
    if value.is_empty() {
        return Err("vault secret value must not be empty".to_string());
    }
    if value.len() > MAX_VAULT_SECRET_BYTES {
        return Err(format!(
            "vault secret exceeds {MAX_VAULT_SECRET_BYTES} bytes"
        ));
    }
    Ok(())
}

fn read_vault_key(app: &tauri::AppHandle, key: &str) -> Result<Option<String>, String> {
    let _guard = VAULT_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    validate_vault_secret_key(key)?;
    let local_data_dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    let snapshot_path = local_data_dir.join("liva_vault.app");

    if !snapshot_path.exists() {
        return Ok(None);
    }

    let vault_key = get_vault_key(app)?;
    let stronghold =
        tauri_plugin_stronghold::stronghold::Stronghold::new(&snapshot_path, vault_key)
            .map_err(|e| format!("Failed to load Stronghold: {:?}", e))?;

    let client_name = "liva_client";
    let client = match stronghold.get_client(client_name) {
        Ok(c) => c,
        Err(_) => match stronghold.load_client(client_name) {
            Ok(c) => c,
            Err(_) => return Ok(None),
        },
    };

    match client.store().get(key.as_bytes()) {
        Ok(Some(value_bytes)) => {
            let value_str = String::from_utf8(value_bytes).map_err(|e| e.to_string())?;
            Ok(Some(value_str))
        }
        Ok(None) => Ok(None),
        Err(e) => Err(format!("Store get failed: {:?}", e)),
    }
}

fn write_vault_key(app: &tauri::AppHandle, key: &str, value: &str) -> Result<(), String> {
    let _guard = VAULT_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    validate_vault_secret_input(key, value)?;
    let local_data_dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    let snapshot_path = local_data_dir.join("liva_vault.app");

    // Ensure parent directory exists
    if let Some(parent) = snapshot_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let vault_key = get_vault_key(app)?;
    let stronghold =
        tauri_plugin_stronghold::stronghold::Stronghold::new(&snapshot_path, vault_key)
            .map_err(|e| format!("Failed to load/create Stronghold: {:?}", e))?;

    let client_name = "liva_client";
    let client = match stronghold.get_client(client_name) {
        Ok(c) => c,
        Err(_) => match stronghold.load_client(client_name) {
            Ok(c) => c,
            Err(_) => stronghold
                .create_client(client_name)
                .map_err(|e| format!("Failed to create client: {:?}", e))?,
        },
    };

    client
        .store()
        .insert(key.as_bytes().to_vec(), value.as_bytes().to_vec(), None)
        .map_err(|e| format!("Store insert failed: {:?}", e))?;

    stronghold
        .save()
        .map_err(|e| format!("Stronghold save failed: {:?}", e))?;

    Ok(())
}

fn delete_vault_key(app: &tauri::AppHandle, key: &str) -> Result<(), String> {
    let _guard = VAULT_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    validate_vault_secret_key(key)?;
    let local_data_dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    let snapshot_path = local_data_dir.join("liva_vault.app");
    if !snapshot_path.exists() {
        return Ok(());
    }

    let vault_key = get_vault_key(app)?;
    let stronghold =
        tauri_plugin_stronghold::stronghold::Stronghold::new(&snapshot_path, vault_key)
            .map_err(|e| format!("Failed to load Stronghold: {:?}", e))?;
    let client = match stronghold.get_client("liva_client") {
        Ok(client) => client,
        Err(_) => match stronghold.load_client("liva_client") {
            Ok(client) => client,
            Err(_) => return Ok(()),
        },
    };

    client
        .store()
        .delete(key.as_bytes())
        .map_err(|e| format!("Store delete failed: {:?}", e))?;
    stronghold
        .save()
        .map_err(|e| format!("Stronghold save failed: {:?}", e))
}

fn authorize_vault_window(window_label: &str) -> Result<(), String> {
    if window_label != "dashboard" {
        return Err(format!(
            "Chỉ cửa sổ dashboard được thao tác vault secret (nhận từ: {window_label})"
        ));
    }
    Ok(())
}

#[tauri::command]
fn vault_secret_present(
    window: tauri::Window,
    app: tauri::AppHandle,
    key: String,
) -> Result<bool, String> {
    authorize_vault_window(window.label())?;
    Ok(read_vault_key(&app, &key)?.is_some())
}

#[tauri::command]
fn store_vault_secret(
    window: tauri::Window,
    app: tauri::AppHandle,
    key: String,
    value: String,
) -> Result<(), String> {
    authorize_vault_window(window.label())?;
    write_vault_key(&app, &key, &value)
}

#[tauri::command]
fn delete_vault_secret(
    window: tauri::Window,
    app: tauri::AppHandle,
    key: String,
) -> Result<(), String> {
    authorize_vault_window(window.label())?;
    delete_vault_key(&app, &key)
}

fn authorize_tauri_principal(
    window_label: &str,
    command: &str,
) -> Result<CommandPrincipal, String> {
    let principal = match window_label {
        "widget" => CommandPrincipal::TauriWidget,
        "dashboard" => CommandPrincipal::TauriDashboard,
        "setup" => CommandPrincipal::TauriSetup,
        _ => {
            return Err(format!("Cửa sổ Tauri không được cấp quyền: {window_label}"));
        }
    };

    authorize_command(principal, command)?;
    Ok(principal)
}

fn route_changed_event(route: &liva_native_core::cup::ActiveVoiceRoute) -> VoiceIpcEvent {
    let payload = match route {
        liva_native_core::cup::ActiveVoiceRoute::Desktop => serde_json::json!({
            "active": "desktop",
            "device_id": serde_json::Value::Null,
        }),
        liva_native_core::cup::ActiveVoiceRoute::Cup { device_id, .. } => serde_json::json!({
            "active": "cup",
            "device_id": device_id,
        }),
    };
    VoiceIpcEvent::TextEvent {
        event: "voice:route_changed".to_string(),
        payload,
    }
}

#[tauri::command]
async fn voice_subscribe(
    window: tauri::Window,
    channel: tauri::ipc::Channel<VoiceIpcEvent>,
    coordinator_state: tauri::State<'_, VoiceCoordinatorState>,
    core_state: tauri::State<'_, NativeCoreState>,
) -> Result<(), String> {
    if window.label() != "widget" {
        return Err("Chỉ cửa sổ widget được đăng ký kênh voice".to_string());
    }
    let mut guard = coordinator_state.0.lock().await;
    let coordinator = match guard.as_ref() {
        Some(c) => c.clone(),
        None => {
            let session_id = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let conv_id = format!("widget-session-{session_id}");
            let new_coord = Arc::new(VoiceCoordinator::new(core_state.0.clone(), conv_id).await);
            *guard = Some(new_coord.clone());
            new_coord
        }
    };
    let forward_channel = channel.clone();
    coordinator.subscribe(Arc::new(move |evt| {
        if let Err(err) = forward_channel.send(evt) {
            tracing::debug!("Voice IPC channel send skipped (receiver closed or dropped): {err}");
        }
    }));

    let mut route_rx = liva_native_core::cup::subscribe_voice_route();
    let route_coord = coordinator.clone();
    let watcher_handle = tauri::async_runtime::spawn(async move {
        let initial = route_rx.borrow_and_update().clone();
        if matches!(initial, liva_native_core::cup::ActiveVoiceRoute::Cup { .. }) {
            let _ = route_coord.interrupt();
            if channel.send(route_changed_event(&initial)).is_err() {
                return;
            }
        }
        while route_rx.changed().await.is_ok() {
            let current = route_rx.borrow().clone();
            if matches!(current, liva_native_core::cup::ActiveVoiceRoute::Cup { .. }) {
                let _ = route_coord.interrupt();
            }
            if channel.send(route_changed_event(&current)).is_err() {
                break;
            }
        }
    });
    if let Ok(mut watcher_guard) = VOICE_ROUTE_WATCHER.lock() {
        if let Some(prev) = watcher_guard.replace(watcher_handle) {
            prev.abort();
        }
    }
    Ok(())
}

#[tauri::command]
async fn voice_mic_chunk(
    window: tauri::Window,
    seq_id: u32,
    samples: Vec<f32>,
    coordinator_state: tauri::State<'_, VoiceCoordinatorState>,
) -> Result<(), String> {
    if window.label() != "widget" {
        return Err("Chỉ cửa sổ widget được gửi audio chunk".to_string());
    }
    if liva_native_core::cup::is_cup_route_active() {
        return Ok(());
    }
    let guard = coordinator_state.0.lock().await;
    let coordinator = guard
        .as_ref()
        .ok_or_else(|| "VoiceCoordinator chưa sẵn sàng".to_string())?;
    coordinator.ingest_mic_chunk(seq_id, samples).await
}

#[tauri::command]
async fn voice_wake_probe(
    window: tauri::Window,
    seq_id: u32,
    samples: Vec<f32>,
    coordinator_state: tauri::State<'_, VoiceCoordinatorState>,
) -> Result<WakeProbeResponse, String> {
    if window.label() != "widget" {
        return Err("Chỉ cửa sổ widget được gọi wake probe".to_string());
    }
    if liva_native_core::cup::is_cup_route_active() {
        return Ok(WakeProbeResponse {
            matched: false,
            score: None,
            transcript: String::new(),
            tier: "cup_route_active".to_string(),
            seq_id,
        });
    }
    let guard = coordinator_state.0.lock().await;
    let coordinator = guard
        .as_ref()
        .ok_or_else(|| "VoiceCoordinator chưa sẵn sàng".to_string())?;
    coordinator.evaluate_wake_probe(seq_id, samples).await
}

#[tauri::command]
async fn voice_interrupt(
    window: tauri::Window,
    coordinator_state: tauri::State<'_, VoiceCoordinatorState>,
) -> Result<(), String> {
    if window.label() != "widget" {
        return Err("Chỉ cửa sổ widget được gọi voice interrupt".to_string());
    }
    let guard = coordinator_state.0.lock().await;
    let coordinator = guard
        .as_ref()
        .ok_or_else(|| "VoiceCoordinator chưa sẵn sàng".to_string())?;
    coordinator.interrupt()
}

/// Tên lệnh IPC đặc biệt được `native_ipc_call` chặn và chuyển thẳng tới
/// [`VoiceCoordinator::ack_playing`] mà không cần đăng ký thêm lệnh Tauri mới (N23c).
pub const VOICE_ACK_PLAYING_COMMAND: &str = "voice:ack_playing";

/// Phân tích và kiểm quyền yêu cầu `voice:ack_playing` gửi qua `native_ipc_call`.
///
/// Chỉ cửa sổ `widget` được phép gọi; `payload` phải là JSON object chứa `turn_epoch`
/// và `seq_id` dạng số nguyên không âm nằm trong phạm vi `u32`.
pub fn parse_voice_ack_playing_request(
    window_label: &str,
    payload: &serde_json::Value,
) -> Result<(u32, u32), String> {
    if window_label != "widget" {
        return Err("Chỉ cửa sổ widget được gọi voice:ack_playing".to_string());
    }
    let obj = payload
        .as_object()
        .ok_or_else(|| "Payload voice:ack_playing phải là JSON object".to_string())?;
    let parse_u32_field = |name: &str| -> Result<u32, String> {
        let val = obj
            .get(name)
            .ok_or_else(|| format!("Payload voice:ack_playing thiếu trường '{name}'"))?;
        let raw = val.as_u64().ok_or_else(|| {
            format!(
                "Trường '{name}' của voice:ack_playing phải là số nguyên không âm trong phạm vi u32"
            )
        })?;
        u32::try_from(raw).map_err(|_| {
            format!("Trường '{name}' của voice:ack_playing vượt quá giới hạn u32 ({raw})")
        })
    };
    let turn_epoch = parse_u32_field("turn_epoch")?;
    let seq_id = parse_u32_field("seq_id")?;
    Ok((turn_epoch, seq_id))
}

/// Xử lý `voice:ack_playing` trong vỏ desktop: kiểm tra cửa sổ/payload rồi chuyển
/// thẳng tới [`VoiceCoordinator::ack_playing`], không đi qua `handle_command_as`.
pub async fn dispatch_voice_ack_playing(
    window_label: &str,
    payload: &serde_json::Value,
    coordinator_state: &VoiceCoordinatorState,
) -> Result<serde_json::Value, String> {
    let (turn_epoch, seq_id) = parse_voice_ack_playing_request(window_label, payload)?;
    let guard = coordinator_state.0.lock().await;
    let coordinator = guard
        .as_ref()
        .ok_or_else(|| "VoiceCoordinator chưa sẵn sàng".to_string())?;
    coordinator.ack_playing(turn_epoch, seq_id)?;
    Ok(serde_json::json!({
        "ok": true,
        "turn_epoch": turn_epoch,
        "seq_id": seq_id,
    }))
}

/// Tên sự kiện Tauri phát tới mọi cửa sổ (widget + dashboard) khi trạng thái
/// đồng ý quan sát thụ động U20 thay đổi (`consent:grant`, `consent:revoke`, `consent:purge`).
pub const CONSENT_CHANGED_EVENT: &str = "consent:changed";

/// Tên sự kiện Tauri phát tới mọi cửa sổ (widget + dashboard) khi trạng thái Cốc Body Link
/// thay đổi (kết nối, nhận `0x22 MIC_STATUS`, ngắt kết nối, ghép đôi/gỡ ghép đôi — M38).
pub const CUP_STATUS_EVENT: &str = "cup:status";

/// Chỉ phát thêm sự kiện thống kê/xoá sau IPC cho lệnh `consent:revoke` và `consent:purge`.
/// Mọi chuyển đổi `{ granted, active, pausedReason }` đều đi qua kênh FIFO duy nhất
/// (`spawn_consent_state_forwarder`) để tránh đua giữa phản hồi `consent:grant` (`active: false`)
/// và sự kiện `active: true` từ collector nền.
pub fn should_broadcast_consent_changed(command: &str) -> bool {
    matches!(command, "consent:revoke" | "consent:purge")
}

/// Tạo payload phát bổ sung sau IPC cho thống kê xoá/cảnh báo đĩa (tuyệt đối không mang
/// `granted`/`active` để không bao giờ ghi đè trạng thái mới hơn từ kênh FIFO của collector).
pub fn post_ipc_consent_broadcast_payload(
    command: &str,
    res: &serde_json::Value,
) -> Option<serde_json::Value> {
    match command {
        "consent:purge" => Some(res.clone()),
        "consent:revoke" => Some(serde_json::json!({
            "stateSeq": res.get("stateSeq").cloned().unwrap_or(serde_json::Value::Null),
            "purgedRows": res.get("purgedRows").cloned().unwrap_or(serde_json::Value::Null),
            "walTruncated": res.get("walTruncated").cloned().unwrap_or(serde_json::Value::Null),
            "diskPersisted": res.get("diskPersisted").cloned().unwrap_or(serde_json::Value::Null),
            "markerPersisted": res.get("markerPersisted").cloned().unwrap_or(serde_json::Value::Null),
            "dbBackupPersisted": res.get("dbBackupPersisted").cloned().unwrap_or(serde_json::Value::Null),
            "diskWarning": res.get("diskWarning").cloned().unwrap_or(serde_json::Value::Null),
        })),
        _ => None,
    }
}

/// Lệnh `consent:grant` trong vỏ desktop bắt buộc đi qua hộp thoại xác nhận gốc của hệ điều hành
/// để không thể bật quan sát thụ động chỉ bằng một lời gọi JS trong WebView.
pub fn requires_native_grant_confirmation(command: &str) -> bool {
    command == "consent:grant"
}

/// Mọi lệnh miền `consent:*` không phải lệnh stream và bị chặn trên `native_ipc_call_stream`
/// để không có đường vòng nào gọi được `consent:grant` mà bỏ qua hộp thoại xác nhận gốc.
pub fn validate_stream_command(command: &str) -> Result<(), String> {
    if command.starts_with("consent:") {
        return Err(format!(
            "Lệnh '{command}' không hỗ trợ qua đường stream; hãy dùng native_ipc_call"
        ));
    }
    Ok(())
}

/// Chuyển [`liva_native_core::consent::CaptureStateEvent`] thành payload JSON phát qua sự kiện
/// Tauri `consent:changed` tới cả cửa sổ `widget` và `dashboard`.
pub fn capture_state_event_to_json(
    ev: &liva_native_core::consent::CaptureStateEvent,
) -> serde_json::Value {
    serde_json::json!({
        "stateSeq": ev.state_seq,
        "granted": ev.granted,
        "active": ev.active,
        "pausedReason": ev.paused_reason,
        "diskWarning": ev.disk_warning,
    })
}

/// Hiển thị hộp thoại xác nhận gốc (OS dialog) trước khi ghi `consent:grant`.
async fn confirm_observation_grant_native(app: &tauri::AppHandle) -> Result<bool, String> {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .message(
            "Cho phép Lyra đọc cấu trúc chữ UI cục bộ qua Windows UIAutomation \
             (tên cửa sổ, tiến trình, văn bản hiển thị)?\n\n\
             • Không chụp ảnh màn hình, không cài hook bàn phím.\n\
             • Tự chặn trình quản lý mật khẩu, cửa sổ ẩn danh/ngân hàng và ô mật khẩu.\n\
             • Dữ liệu được mã hoá AES-256-GCM cục bộ, tự tạm dừng khi chơi game.\n\
             • Bạn có thể thu hồi và xoá sạch ở mức byte bất cứ lúc nào bằng 1 cú nhấp.",
        )
        .title("Lyra — Xác nhận bật quan sát thụ động")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Cho phép quan sát".to_string(),
            "Huỷ".to_string(),
        ))
        .show(move |confirmed| {
            let _ = tx.send(confirmed);
        });
    rx.await
        .map_err(|_| "Hộp thoại xác nhận bị đóng bất thường".to_string())
}

/// Helper dùng chung kiểm quyền cửa sổ và ép hộp thoại xác nhận gốc cho `consent:grant`.
async fn authorize_and_confirm_tauri_ipc(
    window: &tauri::Window,
    command: &str,
) -> Result<CommandPrincipal, String> {
    let principal = authorize_tauri_principal(window.label(), command)?;
    if requires_native_grant_confirmation(command) {
        let confirmed = confirm_observation_grant_native(window.app_handle()).await?;
        if !confirmed {
            return Err("Người dùng đã huỷ bật quan sát thụ động".to_string());
        }
    }
    Ok(principal)
}

fn emit_post_ipc_consent_update(app: &tauri::AppHandle, command: &str, res: &serde_json::Value) {
    if let Some(payload) = post_ipc_consent_broadcast_payload(command, res) {
        let _ = app.emit(CONSENT_CHANGED_EVENT, &payload);
    }
}

/// Chụp ảnh trạng thái consent dùng cho nhánh hồi phục `RecvError::Lagged`.
///
/// **Bất biến chống race `stateSeq`:** luôn chụp `state_seq = runtime.state_seq()` (Acquire)
/// **TRƯỚC** khi đọc tệp đĩa và các cờ `active`/`paused`/`disk_warning` — và tuyệt đối không
/// tự nâng `state_seq` vượt quá `runtime.state_seq()`. Nhờ đó, nếu một chuyển đổi `active: false -> true`
/// (`state_seq = N+1`) diễn ra xen giữa, ảnh chụp vẫn chỉ mang `N` và sự kiện thật `N+1` trên kênh
/// broadcast sẽ đi qua kế tiếp mà không bao giờ bị gạt nhầm.
pub fn build_lagged_recovery_snapshot_with_hook<F>(
    runtime: &liva_native_core::consent::ConsentRuntimeState,
    consent_path: Option<&std::path::Path>,
    after_seq_hook: F,
) -> liva_native_core::consent::CaptureStateEvent
where
    F: FnOnce(),
{
    let snapshot_seq = runtime.state_seq();
    after_seq_hook();
    let state = consent_path
        .map(|p| liva_native_core::consent::load_effective_from(p, runtime))
        .unwrap_or_default();
    let active = consent_path
        .is_some_and(|p| liva_native_core::consent::is_capture_active_for_with_runtime(p, runtime));
    liva_native_core::consent::CaptureStateEvent {
        state_seq: snapshot_seq,
        granted: state.granted,
        active,
        paused_reason: if state.granted && runtime.is_paused_game_mode() {
            Some("game_mode".to_string())
        } else {
            None
        },
        disk_warning: runtime
            .disk_warning()
            .or_else(|| consent_path.and_then(liva_native_core::consent::pending_disk_warning)),
    }
}

/// Chuyển tiếp có thể kiểm thử mọi [`liva_native_core::consent::CaptureStateEvent`] từ một
/// `ConsentRuntimeState` ra hàm phát `emit_fn` theo đúng thứ tự FIFO (kèm khôi phục khi `Lagged`).
///
/// Khi kênh broadcast tràn (`RecvError::Lagged`), forwarder đăng ký lại ở đuôi kênh TRƯỚC khi
/// chụp `state_seq` và trạng thái hiện tại để không phát lại các sự kiện cũ trong hàng đợi và
/// không bao giờ làm rớt chuyển đổi thật mới hơn đến xen giữa.
pub fn spawn_consent_state_forwarder_with<F>(
    runtime: Arc<liva_native_core::consent::ConsentRuntimeState>,
    consent_path: Option<std::path::PathBuf>,
    emit_fn: F,
) -> tokio::task::JoinHandle<()>
where
    F: Fn(&'static str, serde_json::Value) + Send + Sync + 'static,
{
    let mut rx = runtime.subscribe_capture_state();
    tokio::spawn(async move {
        let mut last_emitted_seq: u64 = 0;
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    if ev.state_seq <= last_emitted_seq {
                        continue;
                    }
                    last_emitted_seq = ev.state_seq;
                    emit_fn(CONSENT_CHANGED_EVENT, capture_state_event_to_json(&ev));
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                    tracing::warn!(
                        "Kênh {CONSENT_CHANGED_EVENT} trễ {skipped} sự kiện — phát lại ảnh chụp trạng thái hiện tại"
                    );
                    rx = runtime.subscribe_capture_state();
                    let ev = build_lagged_recovery_snapshot_with_hook(
                        &runtime,
                        consent_path.as_deref(),
                        || {},
                    );
                    if ev.state_seq > last_emitted_seq {
                        last_emitted_seq = ev.state_seq;
                        emit_fn(CONSENT_CHANGED_EVENT, capture_state_event_to_json(&ev));
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    })
}

/// Chuyển tiếp mọi thay đổi trạng thái ghi thực tế (`active` / `pausedReason` / `diskWarning`)
/// từ vòng collector U20 ra sự kiện Tauri `consent:changed` cho mọi cửa sổ (`widget` + `dashboard`).
///
/// Phải đăng ký `subscribe_capture_state()` TRƯỚC khi `spawn_background_services` khởi chạy
/// collector để không bao giờ bỏ lỡ chuyển đổi `active: false -> true` ở tick đầu tiên.
fn spawn_consent_state_forwarder(handle: tauri::AppHandle) -> tokio::task::JoinHandle<()> {
    spawn_consent_state_forwarder_with(
        liva_native_core::consent::global_runtime(),
        liva_native_core::consent::consent_file_path(),
        move |event, payload| {
            if let Err(err) = handle.emit(event, &payload) {
                tracing::warn!("Không phát được sự kiện {event}: {err}");
            }
        },
    )
}

fn cup_status_to_json(status: &liva_native_core::cup::CupStatus) -> serde_json::Value {
    serde_json::to_value(status).unwrap_or(serde_json::Value::Null)
}

/// Chuyển tiếp có thể kiểm thử mọi ảnh chụp [`liva_native_core::cup::CupStatus`] ra hàm phát
/// `emit_fn` theo đúng thứ tự FIFO (kèm khôi phục khi `Lagged` bằng `snapshot_fn` — M38).
pub fn spawn_cup_status_forwarder_with<S, F>(
    mut rx: tokio::sync::broadcast::Receiver<liva_native_core::cup::CupStatus>,
    snapshot_fn: S,
    emit_fn: F,
) -> tokio::task::JoinHandle<()>
where
    S: Fn() -> liva_native_core::cup::CupStatus + Send + Sync + 'static,
    F: Fn(&'static str, serde_json::Value) + Send + Sync + 'static,
{
    tokio::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(status) => {
                    emit_fn(CUP_STATUS_EVENT, cup_status_to_json(&status));
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                    tracing::warn!(
                        "Kênh {CUP_STATUS_EVENT} trễ {skipped} sự kiện — phát lại ảnh chụp trạng thái Cốc hiện tại"
                    );
                    let status = snapshot_fn();
                    emit_fn(CUP_STATUS_EVENT, cup_status_to_json(&status));
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    })
}

/// Chuyển tiếp mọi thay đổi trạng thái Cốc Body Link (`micMuted`, kết nối, ghép đôi) từ lõi
/// ra sự kiện Tauri `cup:status` cho mọi cửa sổ (`widget` + `dashboard`).
///
/// Phải đăng ký `subscribe_cup_status()` TRƯỚC khi `spawn_background_services` khởi chạy
/// Body Link server để không bỏ lỡ trạng thái khởi động hoặc lần kết nối đầu tiên.
fn spawn_cup_status_forwarder(handle: tauri::AppHandle) -> tokio::task::JoinHandle<()> {
    let rx = liva_native_core::cup::subscribe_cup_status();
    spawn_cup_status_forwarder_with(
        rx,
        liva_native_core::cup::active_status_snapshot,
        move |event, payload| {
            if let Err(err) = handle.emit(event, &payload) {
                tracing::warn!("Không phát được sự kiện {event}: {err}");
            }
        },
    )
}

fn is_lyra_in_foreground(handle: &tauri::AppHandle) -> bool {
    let states: Vec<WindowVisibilityState> = LYRA_WINDOW_LABELS
        .iter()
        .filter_map(|label| handle.get_webview_window(label))
        .map(|w| WindowVisibilityState {
            visible: w.is_visible().unwrap_or(false),
            minimized: w.is_minimized().unwrap_or(false),
            focused: w.is_focused().unwrap_or(false),
        })
        .collect();
    is_any_window_in_foreground(&states)
}

/// Chuyển tiếp có thể kiểm thử mọi [`liva_native_core::commands::timer::TimerFiredEvent`]:
/// khử trùng lặp theo `event.id` (bảo đảm mỗi hẹn giờ đổ chuông chỉ gửi tối đa một lần),
/// đẩy sự kiện `timer:fired` ra giao diện và chỉ gọi `notify_fn` khi tuỳ chọn đang bật
/// đồng thời không có cửa sổ Lyra nào đang ở trước mặt (K64).
pub fn spawn_timer_notification_forwarder_with<E, G, F, N>(
    mut rx: tokio::sync::broadcast::Receiver<liva_native_core::commands::timer::TimerFiredEvent>,
    is_enabled_fn: E,
    is_foreground_fn: G,
    emit_fn: F,
    notify_fn: N,
) -> tokio::task::JoinHandle<()>
where
    E: Fn() -> bool + Send + Sync + 'static,
    G: Fn() -> bool + Send + Sync + 'static,
    F: Fn(&'static str, serde_json::Value) + Send + Sync + 'static,
    N: Fn(TimerSystemNotification) + Send + Sync + 'static,
{
    tokio::spawn(async move {
        let mut seen_order: VecDeque<String> =
            VecDeque::with_capacity(MAX_SEEN_TIMER_NOTIFICATION_IDS);
        let mut seen_set: HashSet<String> = HashSet::with_capacity(MAX_SEEN_TIMER_NOTIFICATION_IDS);
        loop {
            match rx.recv().await {
                Ok(event) => {
                    if !seen_set.insert(event.id.clone()) {
                        continue;
                    }
                    seen_order.push_back(event.id.clone());
                    while seen_order.len() > MAX_SEEN_TIMER_NOTIFICATION_IDS {
                        if let Some(oldest) = seen_order.pop_front() {
                            seen_set.remove(&oldest);
                        }
                    }

                    let payload = serde_json::to_value(&event).unwrap_or(serde_json::Value::Null);
                    emit_fn(TIMER_FIRED_EVENT, payload);

                    if should_send_timer_notification(is_enabled_fn(), is_foreground_fn()) {
                        notify_fn(build_timer_system_notification(&event));
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                    tracing::warn!(
                        "Kênh {TIMER_FIRED_EVENT} trễ {skipped} sự kiện — tiếp tục lắng nghe các hẹn giờ kế tiếp"
                    );
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    })
}

/// Lắng nghe kênh [`liva_native_core::commands::timer::subscribe_timer_events`] TRƯỚC khi
/// `spawn_background_services` khởi chạy vòng đếm giờ, chuyển tiếp `timer:fired` tới UI
/// và hiện thông báo hệ thống khi hẹn giờ/báo thức đổ chuông lúc cửa sổ Lyra không ở trước mặt.
/// Đây là điểm gọi duy nhất tới `tauri-plugin-notification` trong toàn bộ vỏ desktop (K64).
fn spawn_timer_notification_forwarder(handle: tauri::AppHandle) -> tokio::task::JoinHandle<()> {
    let rx = liva_native_core::commands::timer::subscribe_timer_events();
    let handle_en = handle.clone();
    let handle_fg = handle.clone();
    let handle_emit = handle.clone();
    spawn_timer_notification_forwarder_with(
        rx,
        move || handle_en.state::<TimerNotificationState>().is_enabled(),
        move || is_lyra_in_foreground(&handle_fg),
        move |event, payload| {
            if let Err(err) = handle_emit.emit(event, &payload) {
                tracing::warn!("Không phát được sự kiện {event}: {err}");
            }
        },
        move |notif| {
            if let Err(err) = handle
                .notification()
                .builder()
                .title(&notif.title)
                .body(&notif.body)
                .show()
            {
                tracing::warn!(
                    timer_id = %notif.timer_id,
                    "Không gửi được thông báo hệ thống cho hẹn giờ/báo thức: {err}"
                );
            }
        },
    )
}

/// Đồng bộ trạng thái `WakeGate` giữa `VoiceCoordinator` (nếu đã khởi tạo) với hai lệnh
/// `voice:get_settings` và `voice:set_settings` (K88 / N61 — lưu ý #1 của K70).
fn sync_post_ipc_voice_settings(
    command: &str,
    res: &mut serde_json::Value,
    coordinator: Option<&VoiceCoordinator>,
) {
    let Some(coord) = coordinator else {
        return;
    };
    if command == "voice:set_settings" {
        let env_locked = res
            .pointer("/envLocked/wakeModelThreshold")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if !env_locked {
            if let Some(threshold) = res
                .get("wakeModelThreshold")
                .and_then(|v| v.as_f64())
                .map(|v| v as f32)
            {
                if let Err(err) = coord.set_wake_threshold(threshold) {
                    tracing::warn!(
                        "Không áp nóng được wakeModelThreshold lên VoiceCoordinator: {err}"
                    );
                }
            }
        }
    }
    if matches!(command, "voice:get_settings" | "voice:set_settings") {
        let snapshot = coord.wake_status_snapshot();
        if let (Some(res_obj), Some(snap_obj)) = (res.as_object_mut(), snapshot.as_object()) {
            for (k, v) in snap_obj {
                res_obj.insert(k.clone(), v.clone());
            }
        }
    }
}

#[tauri::command]
async fn native_ipc_call(
    window: tauri::Window,
    state: tauri::State<'_, NativeCoreState>,
    coordinator_state: tauri::State<'_, VoiceCoordinatorState>,
    command: String,
    payload: serde_json::Value,
) -> Result<serde_json::Value, String> {
    if command == VOICE_ACK_PLAYING_COMMAND {
        return dispatch_voice_ack_playing(window.label(), &payload, &coordinator_state).await;
    }
    let principal = authorize_and_confirm_tauri_ipc(&window, &command).await?;
    let mut res =
        handle_command_as(principal, state.0.clone(), &command, payload, None, None).await?;
    if matches!(
        command.as_str(),
        "voice:get_settings" | "voice:set_settings"
    ) {
        let coord = coordinator_state.0.lock().await.clone();
        sync_post_ipc_voice_settings(&command, &mut res, coord.as_deref());
    }
    emit_post_ipc_consent_update(window.app_handle(), &command, &res);
    Ok(res)
}

#[tauri::command]
async fn native_ipc_call_stream(
    window: tauri::Window,
    state: tauri::State<'_, NativeCoreState>,
    command: String,
    payload: serde_json::Value,
    req_id: String,
) -> Result<serde_json::Value, String> {
    validate_stream_command(&command)?;
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(100);
    let principal = authorize_tauri_principal(window.label(), &command)?;

    let window_clone = window.clone();
    let event_name = format!("ipc-stream:{}", req_id);
    let req_id_log = req_id.clone();
    tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            match serde_json::value::RawValue::from_string(msg) {
                Ok(resp) => {
                    if let Err(err) = window_clone.emit(&event_name, &resp) {
                        tracing::warn!(
                            "Stream '{}' target window closed or unreachable ({}); terminating forwarding loop to cancel upstream generator.",
                            req_id_log,
                            err
                        );
                        break;
                    }
                }
                // Một producer ghi text thô thay vì JSON sẽ biến mất không dấu vết ở đây:
                // chunk bị bỏ, không emit gì, và UI chỉ ngồi chờ tới lúc hết giờ. Ghi log
                // để lần sau còn truy được, nhưng KHÔNG dừng vòng lặp — một chunk hỏng
                // không được phép giết cả stream.
                Err(err) => {
                    tracing::warn!(
                        "Chunk của stream '{}' không phải JSON, đã bỏ qua ({}).",
                        req_id_log,
                        err
                    );
                }
            }
        }
    });

    handle_command_as(
        principal,
        state.0.clone(),
        &command,
        payload,
        Some(tx),
        Some(req_id),
    )
    .await
}

/// Dựng [`liva_native_core::boot::Boot`] cho vỏ Tauri.
///
/// `build_app_state()` gọi `tokio::spawn` (actor LLM, `boot.rs`), mà `run()`
/// chạy trên luồng chính của một `fn main()` thường — NGOÀI mọi runtime Tokio.
/// Gọi thẳng thì app panic ngay lúc khởi động:
///
///   boot.rs:348: there is no reactor running, must be called from the
///   context of a Tokio 1.x runtime
///
/// Lõi không gặp vì nó nằm trong `#[tokio::main]`. Cùng cách với closure
/// `.setup()` bên dưới: vào ngữ cảnh runtime của Tauri trong lúc dựng. Guard
/// chỉ cần sống tới lúc `tokio::spawn` trả về; task đã spawn chạy trên worker
/// của runtime đó. Test: `tests/boot_ngoai_runtime.rs`.
pub fn build_boot() -> Result<liva_native_core::boot::Boot, liva_native_core::boot::BootError> {
    let _rt_guard = tauri::async_runtime::handle().inner().enter();
    liva_native_core::boot::build_app_state()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Without a subscriber every tracing::info!/error! from liva-native-core
    // (model autoload failures included) is silently dropped.
    //
    // Filter đọc từ `RUST_LOG` bằng chính sách dùng chung với gateway
    // (`liva_native_core::tracing_env_filter`) để hai vỏ không trôi dạt. Trước
    // đây là `.with_max_level(Level::INFO)` cứng ⇒ `RUST_LOG` vô tác dụng và
    // mọi `debug!` không bao giờ hiện. Mặc định vẫn `info`.
    let _ = tracing_subscriber::fmt()
        .with_env_filter(liva_native_core::tracing_env_filter())
        .try_init();

    // Dựng AppState bằng đường DÙNG CHUNG với gateway (`boot::build_app_state`).
    // Trước đây khối này là ~155 dòng chép gần nguyên từ
    // liva-native-core/src/main.rs, và hai bản sao đã trôi lệch — xem bảng ở
    // đầu `liva-native-core/src/boot.rs`.
    let boot = build_boot().unwrap_or_else(|e| die_tauri_boot(&e.context, e.detail));
    let liva_native_core::boot::Boot {
        state,
        escrow_hex,
        crypto_source,
        crypto_rekeyed,
        crypto_locked,
        audio_stream,
        llm_n_gpu_layers,
    } = boot;

    if let Some(hex) = &escrow_hex {
        // Vỏ Tauri không có console ⇒ escrow phải qua hộp thoại, nếu không
        // người dùng mất khoá mà không hề biết mình vừa được đưa cho một khoá.
        liva_native_core::keystore::show_message_box(
            "Lyra — SAO LƯU khoá mã hoá",
            &liva_native_core::escrow_message(hex),
        );
    }
    tracing::info!(
        "Khoá mã hoá: nguồn={}, rekey {} fact, {} bản khoá-chết",
        crypto_source,
        crypto_rekeyed,
        crypto_locked
    );

    let native_state = NativeCoreState(state);

    // Giữ OutputStream sống suốt đời tiến trình — drop nó là LIVA câm.
    if let Some(s) = audio_stream {
        std::mem::forget(s);
    }

    tauri::Builder::default()
        .manage(native_state)
        .manage(BackgroundServicesState::default())
        .manage(InteractiveZones::default())
        .manage(EcoModeState::default())
        .manage(StrongholdKey(Mutex::new(None)))
        .manage(StrongholdVaultLock::default())
        .manage(GlobalShortcutStatusState::default())
        .manage(TimerNotificationState::default())
        .manage(VoiceCoordinatorState(Arc::new(tokio::sync::Mutex::new(
            None,
        ))))
        // Plugin tauri_plugin_stronghold ĐÃ GỠ (H2): closure của nó là literal
        // hardcode salt cuối cùng trên write path, và UI KHÔNG import
        // @tauri-apps/plugin-stronghold (renderer chỉ invoke present/store/delete).
        // Vault vẫn dùng qua tauri_plugin_stronghold::stronghold::Stronghold trực
        // tiếp trong helper vault private; khoá lấy từ get_vault_key
        // (bí mật per-machine DPAPI, không còn hardcode).
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        // K64 (N60): plugin thông báo hệ thống — chỉ dùng cho hẹn giờ/báo thức khi Lyra
        // không ở trước mặt; không cấp quyền gửi thông báo tuỳ ý cho WebView.
        .plugin(tauri_plugin_notification::init())
        // K49 (BL-26 phần 1): plugin khởi động cùng hệ thống — mặc định TẮT
        // (chỉ bật/tắt theo lựa chọn tường minh của người dùng trong Cài đặt).
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        // `move`: closure setup là `'static`, nên `llm_n_gpu_layers` (lấy từ
        // `Boot`) phải được CHUYỂN vào chứ không mượn. Đây cũng là lý do bản cũ
        // tự đọc lại env trong task thay vì dùng giá trị đã parse lúc boot —
        // nay giá trị đi thẳng từ chỗ dựng LLM, không còn đường lệch.
        .setup(move |app| {
            let handle = app.handle().clone();

            // Chọn bề mặt người dùng TRƯỚC khi khởi động dịch vụ nền. Model
            // autoload có thể mất nhiều giây trên máy yếu; để đoạn này ở cuối
            // làm máy cài mới chỉ thấy Widget trong lúc boot và tưởng app hỏng.
            match chon_be_mat_khoi_dong(thieu_model_bat_buoc()) {
                BeMatKhoiDong::Setup => {
                    if let Some(dashboard) = handle.get_webview_window("dashboard") {
                        if let Err(e) = dashboard.hide() {
                            tracing::warn!("Không ẩn được Dashboard trước setup: {e}");
                        }
                    }
                    if let Err(e) = mo_cua_so_setup(&handle) {
                        tracing::error!("{e}");
                    }
                }
                BeMatKhoiDong::Dashboard => {
                    if let Err(e) = open_dashboard(handle.clone()) {
                        tracing::error!("Không mở được Dashboard: {e}");
                    }
                }
            }

            // Dịch vụ nền DÙNG CHUNG với gateway: WebSocket, tự nạp model,
            // phóng chiếu bộ nhớ, hạ lớp GPU khi chơi game, giải phóng TTS lúc
            // rảnh, bot Telegram, governor ưu tiên CPU. Danh sách sống ở
            // `liva_native_core::boot` để thêm dịch vụ mới không còn phải nhớ
            // sửa hai chỗ — trước đây app desktop THIẾU hai dịch vụ cuối.
            //
            // `ipc_tx: None` là khác biệt thật: vỏ Tauri không có stdout IPC để
            // bot Telegram ghi vào (bot vẫn chạy đủ, chỉ mất kênh phụ đó).
            let services_state = app.state::<NativeCoreState>().0.clone();
            let ready_handle = handle.clone();
            // `spawn_background_services` gọi `tokio::spawn` bên trong, nhưng
            // closure `.setup()` của Tauri chạy NGOÀI runtime Tokio — gọi trực
            // tiếp sẽ panic ngay lúc khởi động:
            //
            //   memory_consolidation.rs:41: there is no reactor running,
            //   must be called from the context of a Tokio 1.x runtime
            //
            // `main.rs` không gặp vì nó nằm trong `#[tokio::main]`. Đây đúng
            // loại khác biệt giữa hai vỏ mà `boot.rs` sinh ra để xoá, nên vào
            // ngữ cảnh runtime của Tauri thay vì nhân đôi danh sách dịch vụ.
            //
            // Guard phải sống hết closure: mọi `tokio::spawn` bên dưới đều cần
            // nó, kể cả các dịch vụ thêm về sau.
            let _rt_guard = tauri::async_runtime::handle().inner().enter();
            // K64 (N60): nạp tuỳ chọn thông báo hẹn giờ/báo thức (mặc định bật) trước khi
            // mở bộ chuyển tiếp sự kiện timer.
            let timer_pref_path = app
                .path()
                .app_local_data_dir()
                .ok()
                .map(|dir| dir.join(TIMER_NOTIFICATION_PREF_FILE));
            app.state::<TimerNotificationState>()
                .attach_and_load(timer_pref_path);

            // Đăng ký chuyển tiếp CaptureStateEvent -> consent:changed, CupStatus -> cup:status
            // và TimerFiredEvent -> timer:fired (+ thông báo hệ thống) TRƯỚC khi spawn các dịch vụ nền.
            let consent_fwd = spawn_consent_state_forwarder(handle.clone());
            let cup_fwd = spawn_cup_status_forwarder(handle.clone());
            let timer_fwd = spawn_timer_notification_forwarder(handle.clone());
            let mut services = liva_native_core::boot::spawn_background_services(
                services_state,
                liva_native_core::boot::ServiceOptions {
                    ipc_tx: None,
                    // Port 0 signifies native Tauri IPC mode (no TCP loopback WebSocket server opened)
                    on_gateway_ready: Some(Box::new(move |address| {
                        if let Err(error) = ready_handle.emit(
                            "gateway-ready",
                            serde_json::json!({
                                "port": address.port(),
                                "token": serde_json::Value::Null
                            }),
                        ) {
                            tracing::error!("Không emit được gateway-ready: {error}");
                        }
                    })),
                    llm_n_gpu_layers,
                },
            );
            services.push(consent_fwd);
            services.push(cup_fwd);
            services.push(timer_fwd);
            app.state::<BackgroundServicesState>()
                .register_tasks(services);

            if let Err(e) = setup_system_tray(&handle) {
                tracing::error!("{e}");
            }

            // K49 (BL-26 phần 1): đăng ký đúng một phím tắt toàn cục Ctrl+Shift+S
            // phía Rust (WebView không có quyền global-shortcut:*). Khởi tạo plugin
            // an toàn trong `.setup()` để nếu hệ thống không hỗ trợ hoặc phím đã bị
            // ứng dụng khác giữ thì chỉ ghi cảnh báo và báo lên Cài đặt, tuyệt đối
            // không làm chết app. Đăng ký phím chạy trên task nền sau khi event loop
            // khởi chạy để tránh deadlock `run_on_main_thread` trong `.setup()`.
            let gs_plugin = tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app_handle, shortcut, event| {
                    if should_dispatch_global_shortcut(event.state(), shortcut) {
                        if let Err(err) = app_handle.emit_to(
                            "widget",
                            GLOBAL_SENSORY_CAPTURE_EVENT,
                            serde_json::json!({ "shortcut": GLOBAL_SENSORY_SHORTCUT }),
                        ) {
                            tracing::warn!(
                                "Không phát được sự kiện {GLOBAL_SENSORY_CAPTURE_EVENT} tới widget: {err}"
                            );
                        }
                    }
                })
                .build();
            match handle.plugin(gs_plugin) {
                Ok(()) => {
                    let gs_handle = handle.clone();
                    tauri::async_runtime::spawn(async move {
                        let res = gs_handle
                            .global_shortcut()
                            .register(sensory_capture_shortcut())
                            .map_err(|e| e.to_string());
                        let status = record_global_shortcut_registration_result(res);
                        if status.registered {
                            tracing::info!(
                                "Đã đăng ký phím tắt toàn cục {}",
                                status.shortcut
                            );
                        } else {
                            tracing::warn!(
                                "Không đăng ký được phím tắt toàn cục {} (có thể bị ứng dụng khác giữ): {}",
                                status.shortcut,
                                status.error.as_deref().unwrap_or("unknown error")
                            );
                        }
                        gs_handle
                            .state::<GlobalShortcutStatusState>()
                            .update(status.clone());
                        let _ = gs_handle.emit_to(
                            "dashboard",
                            GLOBAL_SHORTCUT_STATUS_EVENT,
                            &status,
                        );
                    });
                }
                Err(err) => {
                    let status =
                        record_global_shortcut_registration_result(Err(err.to_string()));
                    tracing::warn!(
                        "Không khởi tạo được plugin phím tắt toàn cục {}: {}",
                        status.shortcut,
                        status.error.as_deref().unwrap_or("unknown error")
                    );
                    handle
                        .state::<GlobalShortcutStatusState>()
                        .update(status);
                }
            }

            // Start global cursor hit-test thread for widget window
            let handle_clone = handle.clone();
            std::thread::spawn(move || {
                let mut sleep_duration = std::time::Duration::from_millis(30);
                let mut last_ignore: Option<bool> = None;

                // Cache scale factor to prevent querying OS APIs 33 times/sec
                let mut cached_scale_factor: Option<f64> = None;
                let mut last_property_check = std::time::Instant::now();

                loop {
                    if handle_clone
                        .state::<BackgroundServicesState>()
                        .is_quitting()
                    {
                        break;
                    }
                    std::thread::sleep(sleep_duration);

                    let eco_state = handle_clone.state::<EcoModeState>();
                    let is_eco = eco_state.enabled.load(Ordering::Relaxed);

                    let widget_window = match handle_clone.get_webview_window("widget") {
                        Some(w) => w,
                        None => {
                            sleep_duration =
                                std::time::Duration::from_millis(if is_eco { 2000 } else { 1000 });
                            continue;
                        }
                    };

                    if !widget_window.is_visible().unwrap_or(false) {
                        sleep_duration =
                            std::time::Duration::from_millis(if is_eco { 2000 } else { 1000 });
                        continue;
                    }

                    let now = std::time::Instant::now();
                    // Refresh cached properties every 1000ms (or 2000ms in Eco Mode)
                    let cache_ttl_ms = if is_eco { 2000 } else { 1000 };
                    if cached_scale_factor.is_none()
                        || now.duration_since(last_property_check).as_millis() > cache_ttl_ms
                    {
                        cached_scale_factor = Some(widget_window.scale_factor().unwrap_or(1.0));
                        last_property_check = now;
                    }

                    let scale_factor = cached_scale_factor.unwrap_or(1.0);

                    let cursor_pos = match widget_window.cursor_position() {
                        Ok(pos) => pos,
                        Err(_) => {
                            sleep_duration =
                                std::time::Duration::from_millis(if is_eco { 1000 } else { 500 });
                            continue;
                        }
                    };

                    let rx = cursor_pos.x / scale_factor;
                    let ry = cursor_pos.y / scale_factor;

                    let zones_state = handle_clone.state::<InteractiveZones>();
                    let mut is_inside = false;
                    let mut min_distance = f64::MAX;

                    if let Ok(zones) = zones_state.zones.lock() {
                        if zones.is_empty() {
                            let ignore = true;
                            if last_ignore != Some(ignore) {
                                let _ = widget_window.set_ignore_cursor_events(ignore);
                                last_ignore = Some(ignore);
                            }
                            sleep_duration =
                                std::time::Duration::from_millis(if is_eco { 2000 } else { 1000 });
                            continue;
                        }
                        let (inside, dist) = check_cursor_in_zones(rx, ry, &zones);
                        is_inside = inside;
                        min_distance = dist;
                    }

                    let ignore = !is_inside;
                    if last_ignore != Some(ignore) {
                        let _ = widget_window.set_ignore_cursor_events(ignore);
                        last_ignore = Some(ignore);
                    }

                    // Adjust polling interval dynamically (scaled in Eco Mode)
                    sleep_duration = if is_inside || min_distance < 50.0 {
                        std::time::Duration::from_millis(if is_eco { 100 } else { 30 })
                    } else if min_distance < 200.0 {
                        std::time::Duration::from_millis(if is_eco { 300 } else { 100 })
                    } else {
                        std::time::Duration::from_millis(if is_eco { 1000 } else { 500 })
                    };
                }
            });

            // Lần chạy đầu của một bản CÀI: model bị gitignore và nặng ~3,7 GB
            // nên không nằm trong bộ cài. Không có màn hình này thì LIVA mở lên
            // trông như chạy bình thường nhưng không nghe, không nói, không nhớ
            // — và người dùng không có cách nào biết vì sao, vì cách sửa duy
            // nhất trước đây là một script Node trong cây mã nguồn.
            // (`liva-desktop` là edition 2021 — không có let-chains như lõi.)
            println!("✅ [LIVA Tauri] Desktop shell ready. Widget + Dashboard windows active.");
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let quitting = window
                    .app_handle()
                    .state::<BackgroundServicesState>()
                    .is_quitting();
                if window_close_policy(window.label(), quitting) == ClosePolicy::HideInstead {
                    api.prevent_close();
                    if let Err(e) = window.hide() {
                        tracing::warn!("Không ẩn được cửa sổ '{}': {e}", window.label());
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            toggle_ghost_mode,
            set_eco_mode,
            update_interactive_zones,
            open_dashboard,
            open_setup,
            vault_secret_present,
            store_vault_secret,
            delete_vault_secret,
            voice_subscribe,
            voice_mic_chunk,
            voice_wake_probe,
            voice_interrupt,
            native_ipc_call,
            native_ipc_call_stream,
            get_global_shortcut_status,
            get_timer_notification_enabled,
            set_timer_notification_enabled
        ])
        .build(tauri::generate_context!())
        .expect("[LIVA Tauri] Fatal: Failed to build application")
        .run(|app_handle, event| {
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                if !app_handle.state::<BackgroundServicesState>().is_quitting() {
                    api.prevent_exit();
                }
            }
        });
}

#[cfg(test)]
mod h2_migration_tests {
    use super::{
        authorize_tauri_principal, derive_vault_key, legacy_vault_key, migrate_legacy_vault,
        validate_vault_secret_input,
    };
    use liva_native_core::CommandPrincipal;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tauri_plugin_stronghold::stronghold::Stronghold;

    fn tmp_dir() -> std::path::PathBuf {
        static N: AtomicU64 = AtomicU64::new(0);
        let d = std::env::temp_dir().join(format!(
            "liva_vault_test_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// E2E H2: vault CŨ mã bằng cred hardcode legacy có API key → migrate sang
    /// khoá mới → API KEY CÒN NGUYÊN dưới khoá mới, bản gốc giữ ở .legacybak, và
    /// khoá legacy hết mở được. Dùng Stronghold trực tiếp (không cần Tauri runtime).
    #[test]
    fn migrate_legacy_vault_bao_toan_api_key() {
        let dir = tmp_dir();
        let snapshot = dir.join("liva_vault.app");

        // 1. Dựng vault LEGACY (khoá hardcode cũ) có 2 API key.
        {
            let old =
                Stronghold::new(&snapshot, legacy_vault_key().unwrap()).expect("tạo vault legacy");
            let c = old.create_client("liva_client").expect("create client");
            c.store()
                .insert(b"OPENAI_KEY".to_vec(), b"sk-abc123".to_vec(), None)
                .unwrap();
            c.store()
                .insert(b"ZALO_TOKEN".to_vec(), b"zalo-xyz".to_vec(), None)
                .unwrap();
            old.save().expect("save vault legacy");
        }

        // 2. Khoá MỚI (mô phỏng bí mật per-machine).
        let new_key =
            derive_vault_key(b"khoa-moi-per-machine-1234567890", b"salt-moi-16bytes").unwrap();

        // 3. Migrate.
        migrate_legacy_vault(&snapshot, &new_key).expect("migrate phải thành công");

        // 4. Mở bằng khoá MỚI → 2 API key còn nguyên.
        {
            let sh = Stronghold::new(&snapshot, new_key.clone()).expect("mở bằng khoá mới");
            let c = sh.load_client("liva_client").expect("load client mới");
            assert_eq!(
                c.store().get(b"OPENAI_KEY").unwrap(),
                Some(b"sk-abc123".to_vec()),
                "API key phải được bảo toàn qua migrate"
            );
            assert_eq!(
                c.store().get(b"ZALO_TOKEN").unwrap(),
                Some(b"zalo-xyz".to_vec())
            );
        }

        // 5. Bản gốc giữ ở .legacybak; khoá legacy KHÔNG còn mở snapshot mới.
        assert!(
            snapshot.with_extension("app.legacybak").exists(),
            "bản gốc phải được giữ ở .legacybak"
        );
        // Khoá legacy phải hết mở được: Stronghold từ chối khoá sai ngay ở new()
        // (BadFileKey) hoặc muộn nhất ở load_client — bắt cả hai.
        let legacy_fails = match Stronghold::new(&snapshot, legacy_vault_key().unwrap()) {
            Err(_) => true,
            Ok(sh) => sh.load_client("liva_client").is_err(),
        };
        assert!(
            legacy_fails,
            "khoá legacy phải hết mở được sau khi re-encrypt"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Vault legacy RỖNG → migrate NGHI NGỜ, trả Err (không ghi đè vault rỗng).
    #[test]
    fn migrate_vault_legacy_rong_thi_bo_qua() {
        let dir = tmp_dir();
        let snapshot = dir.join("liva_vault.app");
        {
            let old = Stronghold::new(&snapshot, legacy_vault_key().unwrap()).unwrap();
            old.create_client("liva_client").unwrap();
            old.save().unwrap();
        }
        let new_key =
            derive_vault_key(b"khoa-moi-1234567890123456789012", b"salt16byteslong!").unwrap();
        assert!(
            migrate_legacy_vault(&snapshot, &new_key).is_err(),
            "vault rỗng phải bị coi là nghi ngờ, không migrate"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn vault_chi_nhan_namespace_secret_da_phe_duyet() {
        for key in [
            "ai/cloud_api_key",
            "search/tavily_api_key",
            "weather/api_key",
            "telegram/bot_token",
            "zalo/access_token",
            "zalo/app_secret",
            "email/password",
            "google/client_secret",
        ] {
            validate_vault_secret_input(key, "secret").expect(key);
        }

        assert!(validate_vault_secret_input("../escape", "secret").is_err());
        assert!(validate_vault_secret_input("arbitrary/key", "secret").is_err());
        assert!(validate_vault_secret_input("ai/cloud_api_key", "").is_err());
        assert!(validate_vault_secret_input("ai/cloud_api_key", &"x".repeat(16_385)).is_err());
    }

    #[test]
    fn window_label_anh_xa_sang_principal_chinh_xac() {
        assert_eq!(
            authorize_tauri_principal("widget", "ping").unwrap(),
            CommandPrincipal::TauriWidget
        );
        assert_eq!(
            authorize_tauri_principal("dashboard", "update_config").unwrap(),
            CommandPrincipal::TauriDashboard
        );
        assert_eq!(
            authorize_tauri_principal("setup", "setup:fetch").unwrap(),
            CommandPrincipal::TauriSetup
        );
    }

    #[test]
    fn tauri_tu_choi_label_la_va_lenh_vuot_quyen() {
        assert!(authorize_tauri_principal("unknown", "ping").is_err());
        assert!(authorize_tauri_principal("widget", "update_config").is_err());
        assert!(authorize_tauri_principal("setup", "get_memory_data").is_err());
        assert!(authorize_tauri_principal("dashboard", "mcp:call_tool").is_err());
    }

    #[test]
    fn voice_clone_chi_cho_phep_cua_so_dashboard() {
        for cmd in ["voice:enroll_vieneu_voice", "voice:delete_vieneu_voice"] {
            assert_eq!(
                authorize_tauri_principal("dashboard", cmd).unwrap(),
                CommandPrincipal::TauriDashboard
            );
            for blocked in ["widget", "setup", "unknown", ""] {
                assert!(
                    authorize_tauri_principal(blocked, cmd).is_err(),
                    "label '{blocked}' phải bị chặn gọi {cmd}"
                );
            }
        }
    }

    #[test]
    fn recovery_key_khong_duoc_ghi_ra_stderr() {
        let source = include_str!("lib.rs");
        let forbidden = [
            "eprint!",
            "(\"{}\", liva_native_core::",
            "escrow_message(hex))",
        ]
        .concat();
        assert!(
            !source.contains(&forbidden),
            "recovery key chỉ được giao one-time qua local secure dialog"
        );
    }

    #[test]
    fn thieu_model_bat_buoc_chi_hien_setup() {
        assert_eq!(
            super::chon_be_mat_khoi_dong(true),
            super::BeMatKhoiDong::Setup
        );
        assert_eq!(
            super::chon_be_mat_khoi_dong(false),
            super::BeMatKhoiDong::Dashboard
        );
    }

    #[test]
    fn vault_chi_cho_phep_cua_so_dashboard() {
        super::authorize_vault_window("dashboard").expect("dashboard phải được phép");
        for label in ["widget", "setup", "", "unknown", "Dashboard"] {
            assert!(
                super::authorize_vault_window(label).is_err(),
                "label '{label}' không được phép chạm vault"
            );
        }
    }

    #[test]
    fn route_changed_event_dinh_dang_dung_cho_desktop_va_cup() {
        let cup_evt = super::route_changed_event(&liva_native_core::cup::ActiveVoiceRoute::Cup {
            device_id: "cup-1".to_string(),
            session_id: 7,
        });
        assert_eq!(
            cup_evt,
            liva_native_core::VoiceIpcEvent::TextEvent {
                event: "voice:route_changed".to_string(),
                payload: serde_json::json!({ "active": "cup", "device_id": "cup-1" }),
            }
        );

        let desktop_evt =
            super::route_changed_event(&liva_native_core::cup::ActiveVoiceRoute::Desktop);
        assert_eq!(
            desktop_evt,
            liva_native_core::VoiceIpcEvent::TextEvent {
                event: "voice:route_changed".to_string(),
                payload: serde_json::json!({ "active": "desktop", "device_id": serde_json::Value::Null }),
            }
        );
    }

    #[test]
    fn vault_commands_deu_goi_authorize_vault_window() {
        let source = include_str!("lib.rs");
        for handler in [
            "fn vault_secret_present(",
            "fn store_vault_secret(",
            "fn delete_vault_secret(",
        ] {
            let start = source.find(handler).expect(handler);
            let body = &source[start..(start + 320).min(source.len())];
            assert!(
                body.contains("window: tauri::Window")
                    && body.contains("authorize_vault_window(window.label())"),
                "handler {handler} missing Rust-side Dashboard window guard"
            );
        }
    }

    #[test]
    fn consent_changed_broadcast_chi_phat_bo_sung_cho_revoke_va_purge_khong_de_grant() {
        for cmd in ["consent:revoke", "consent:purge"] {
            assert!(
                super::should_broadcast_consent_changed(cmd),
                "{cmd} phải phát cập nhật thống kê consent:changed"
            );
        }
        for cmd in [
            "consent:grant",
            "consent:get",
            "consent:stats",
            "get_config",
            "ping",
        ] {
            assert!(
                !super::should_broadcast_consent_changed(cmd),
                "{cmd} không được phát đè trạng thái active ngoài kênh FIFO"
            );
        }

        // `consent:grant` không phát payload bổ sung (tránh đua `active: false` đè `active: true`).
        assert_eq!(
            super::post_ipc_consent_broadcast_payload(
                "consent:grant",
                &serde_json::json!({ "granted": true, "active": false })
            ),
            None
        );
        // `consent:revoke` chỉ phát thống kê xoá + cảnh báo đĩa + `stateSeq` (không mang `granted`/`active`).
        let rev_payload = super::post_ipc_consent_broadcast_payload(
            "consent:revoke",
            &serde_json::json!({
                "stateSeq": 7,
                "granted": false,
                "active": false,
                "purgedRows": 5,
                "walTruncated": true,
                "diskPersisted": false,
                "markerPersisted": false,
                "dbBackupPersisted": true,
                "diskWarning": "chỉ-đọc"
            }),
        )
        .expect("revoke phải trả payload thống kê");
        assert!(rev_payload.get("active").is_none());
        assert!(rev_payload.get("granted").is_none());
        assert_eq!(rev_payload["stateSeq"].as_u64(), Some(7));
        assert_eq!(rev_payload["purgedRows"].as_i64(), Some(5));
        assert_eq!(rev_payload["markerPersisted"].as_bool(), Some(false));
        assert_eq!(rev_payload["dbBackupPersisted"].as_bool(), Some(true));
        assert_eq!(rev_payload["diskWarning"].as_str(), Some("chỉ-đọc"));
    }

    #[test]
    fn consent_grant_bat_buoc_xac_nhan_native_va_bi_chan_tren_stream() {
        assert!(super::requires_native_grant_confirmation("consent:grant"));
        for cmd in [
            "consent:get",
            "consent:revoke",
            "consent:stats",
            "consent:purge",
            "ping",
        ] {
            assert!(
                !super::requires_native_grant_confirmation(cmd),
                "{cmd} không được bật hộp thoại grant"
            );
        }

        // Đường `native_ipc_call_stream` phải chặn mọi lệnh `consent:*` (đóng đường vòng bỏ qua dialog).
        for cmd in [
            "consent:grant",
            "consent:revoke",
            "consent:get",
            "consent:stats",
            "consent:purge",
        ] {
            assert!(
                super::validate_stream_command(cmd).is_err(),
                "đường stream phải từ chối {cmd}"
            );
        }
        assert!(super::validate_stream_command("chat:completion").is_ok());
        assert!(super::validate_stream_command("task_plan_chat").is_ok());

        // Khoá nối dây thật trong `lib.rs` (NC c1 + chặn đường vòng stream):
        let src = include_str!("lib.rs");
        let setup_start = src.find(".setup(move |app|").expect("phải có .setup");
        let setup_slice = &src[setup_start..];
        let fwd_pos = setup_slice
            .find("spawn_consent_state_forwarder(")
            .expect(".setup phải khởi động spawn_consent_state_forwarder");
        let bg_pos = setup_slice
            .find("spawn_background_services(")
            .expect(".setup phải khởi động spawn_background_services");
        assert!(
            fwd_pos < bg_pos,
            "spawn_consent_state_forwarder phải chạy TRƯỚC spawn_background_services"
        );

        let stream_start = src
            .find("async fn native_ipc_call_stream(")
            .expect("phải có native_ipc_call_stream");
        let stream_slice = &src[stream_start..];
        let val_pos = stream_slice
            .find("validate_stream_command(&command)?;")
            .expect("native_ipc_call_stream phải gọi validate_stream_command");
        let stream_core_pos = stream_slice
            .find("handle_command_as(")
            .expect("native_ipc_call_stream phải gọi handle_command_as");
        assert!(
            val_pos < stream_core_pos,
            "validate_stream_command phải chạy TRƯỚC handle_command_as trong native_ipc_call_stream"
        );

        let call_start = src
            .find("async fn native_ipc_call(")
            .expect("phải có native_ipc_call");
        let call_slice = &src[call_start..];
        let auth_confirm_pos = call_slice
            .find("authorize_and_confirm_tauri_ipc(")
            .expect("native_ipc_call phải gọi authorize_and_confirm_tauri_ipc");
        let call_core_pos = call_slice
            .find("handle_command_as(")
            .expect("native_ipc_call phải gọi handle_command_as");
        assert!(
            auth_confirm_pos < call_core_pos,
            "authorize_and_confirm_tauri_ipc phải chạy TRƯỚC handle_command_as"
        );
    }

    #[tokio::test]
    async fn consent_state_forwarder_phat_tuan_tu_grant_active_game_mode_va_revoke_khong_bi_race() {
        let rt = std::sync::Arc::new(liva_native_core::consent::ConsentRuntimeState::new());
        let tmp_consent = std::env::temp_dir().join(format!(
            "liva_desktop_fwd_{}.json",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let (tx, mut rx) =
            tokio::sync::mpsc::unbounded_channel::<(&'static str, serde_json::Value)>();
        let fwd = super::spawn_consent_state_forwarder_with(
            std::sync::Arc::clone(&rt),
            Some(tmp_consent.clone()),
            move |event, payload| {
                let _ = tx.send((event, payload));
            },
        );

        // 1. Grant -> phát (granted:true, active:false) trên kênh FIFO.
        liva_native_core::consent::grant_at_with_runtime(&tmp_consent, &rt).unwrap();
        // 2. Collector bật active -> phát (granted:true, active:true) SAU grant, không thể bị đè ngược.
        rt.update_capture_flags(true, true, false);
        // 3. Game mode -> phát (granted:true, active:false, pausedReason:"game_mode").
        rt.update_capture_flags(true, false, true);
        // 4. Revoke -> phát (granted:false, active:false).
        let _ = liva_native_core::consent::revoke_at_with_runtime(&tmp_consent, &rt);

        let mut events = Vec::new();
        for _ in 0..4 {
            let item = tokio::time::timeout(std::time::Duration::from_secs(2), rx.recv())
                .await
                .expect("forwarder phải đẩy đủ 4 sự kiện đúng hạn")
                .expect("kênh forwarder không được đóng sớm");
            events.push(item);
        }
        fwd.abort();
        let _ = std::fs::remove_file(&tmp_consent);

        let seqs: Vec<u64> = events
            .iter()
            .map(|(_, payload)| {
                payload["stateSeq"]
                    .as_u64()
                    .expect("mỗi sự kiện consent:changed phải mang stateSeq")
            })
            .collect();
        assert!(
            seqs.windows(2).all(|w| w[0] < w[1]),
            "stateSeq phải tăng nghiêm ngặt theo thứ tự FIFO: {seqs:?}"
        );

        assert_eq!(events[0].0, super::CONSENT_CHANGED_EVENT);
        assert_eq!(
            events[0].1,
            serde_json::json!({
                "stateSeq": seqs[0],
                "granted": true,
                "active": false,
                "pausedReason": null,
                "diskWarning": null,
            })
        );
        assert_eq!(
            events[1].1,
            serde_json::json!({
                "stateSeq": seqs[1],
                "granted": true,
                "active": true,
                "pausedReason": null,
                "diskWarning": null,
            })
        );
        assert_eq!(
            events[2].1,
            serde_json::json!({
                "stateSeq": seqs[2],
                "granted": true,
                "active": false,
                "pausedReason": "game_mode",
                "diskWarning": null,
            })
        );
        assert_eq!(
            events[3].1,
            serde_json::json!({
                "stateSeq": seqs[3],
                "granted": false,
                "active": false,
                "pausedReason": null,
                "diskWarning": null,
            })
        );
    }

    #[tokio::test]
    async fn cup_status_forwarder_phat_tuan_tu_va_khoi_phuc_khi_lagged_va_khoa_noi_day() {
        let (cup_tx, cup_rx) =
            tokio::sync::broadcast::channel::<liva_native_core::cup::CupStatus>(2);
        let (out_tx, mut out_rx) =
            tokio::sync::mpsc::unbounded_channel::<(&'static str, serde_json::Value)>();

        let mut latest = liva_native_core::cup::CupStatus::disabled();
        latest.enabled = true;
        latest.running = true;
        latest.connected = true;
        latest.mic_muted = Some(true);
        latest.mic_mute_seq = Some(9);
        latest.status_seq = 99;
        let fallback_snapshot = latest.clone();

        let fwd = super::spawn_cup_status_forwarder_with(
            cup_rx,
            move || fallback_snapshot.clone(),
            move |event, payload| {
                let _ = out_tx.send((event, payload));
            },
        );

        let mut s1 = liva_native_core::cup::CupStatus::disabled();
        s1.enabled = true;
        s1.running = true;
        s1.connected = true;
        s1.mic_muted = None;
        s1.status_seq = 1;
        cup_tx.send(s1).unwrap();

        let mut s2 = latest.clone();
        s2.mic_muted = Some(true);
        s2.mic_mute_seq = Some(2);
        s2.status_seq = 2;
        cup_tx.send(s2).unwrap();

        let e1 = tokio::time::timeout(std::time::Duration::from_secs(2), out_rx.recv())
            .await
            .unwrap()
            .unwrap();
        let e2 = tokio::time::timeout(std::time::Duration::from_secs(2), out_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(e1.0, super::CUP_STATUS_EVENT);
        assert_eq!(e1.1["connected"], serde_json::json!(true));
        assert_eq!(e1.1["micMuted"], serde_json::Value::Null);
        assert_eq!(e1.1["statusSeq"], serde_json::json!(1));
        assert_eq!(e2.0, super::CUP_STATUS_EVENT);
        assert_eq!(e2.1["micMuted"], serde_json::json!(true));
        assert_eq!(e2.1["micMuteSeq"], serde_json::json!(2));
        assert_eq!(e2.1["statusSeq"], serde_json::json!(2));
        fwd.abort();

        // Khoá nối dây thật trong `.setup()` trước `spawn_background_services(`
        let src = include_str!("lib.rs");
        let setup_start = src.find(".setup(move |app|").expect("phải có .setup");
        let setup_slice = &src[setup_start..];
        let cup_fwd_pos = setup_slice
            .find("spawn_cup_status_forwarder(")
            .expect(".setup phải khởi động spawn_cup_status_forwarder");
        let bg_pos = setup_slice
            .find("spawn_background_services(")
            .expect(".setup phải khởi động spawn_background_services");
        assert!(
            cup_fwd_pos < bg_pos,
            "spawn_cup_status_forwarder phải chạy TRƯỚC spawn_background_services"
        );

        // Xác nhận vỏ Tauri từ chối mọi lệnh điều khiển ngược mic cốc (`QD-BODYLINK-MUTED` #2)
        for cmd in ["cup:unmute", "cup:set_mic_muted", "cup:toggle_mute"] {
            assert!(
                super::authorize_tauri_principal("dashboard", cmd).is_err(),
                "dashboard tuyệt đối không được phép gọi {cmd}"
            );
        }
    }

    #[tokio::test]
    async fn consent_state_forwarder_phuc_hoi_snapshot_moi_nhat_khi_kenh_bi_lagged() {
        let rt = std::sync::Arc::new(liva_native_core::consent::ConsentRuntimeState::new());
        let tmp_consent = std::env::temp_dir().join(format!(
            "liva_desktop_fwd_lagged_{}.json",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let (tx, mut rx) =
            tokio::sync::mpsc::unbounded_channel::<(&'static str, serde_json::Value)>();
        let fwd = super::spawn_consent_state_forwarder_with(
            std::sync::Arc::clone(&rt),
            Some(tmp_consent.clone()),
            move |event, payload| {
                let _ = tx.send((event, payload));
            },
        );

        // Đẩy > 32 chuyển đổi liên tiếp TRƯỚC khi nhường runtime để chắc chắn gây `RecvError::Lagged`.
        liva_native_core::consent::grant_at_with_runtime(&tmp_consent, &rt).unwrap();
        for i in 0..40u32 {
            let active = i % 2 == 0;
            rt.update_capture_flags(true, active, !active);
        }
        // Khoá chỉ-đọc rồi thu hồi để trạng thái cuối cùng là fail-closed + có diskWarning.
        let mut perms = std::fs::metadata(&tmp_consent).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&tmp_consent, perms).unwrap();
        let rev = liva_native_core::consent::revoke_at_with_runtime(&tmp_consent, &rt);
        assert!(!rev.disk_persisted);
        let expected_seq = rt.state_seq();

        // Forwarder phải phục hồi từ `Lagged` bằng ảnh chụp trạng thái cuối cùng, KHÔNG phát lại các gói cũ.
        let (event, snapshot) = tokio::time::timeout(std::time::Duration::from_secs(2), rx.recv())
            .await
            .expect("forwarder phải phát ảnh chụp khôi phục sau Lagged")
            .expect("kênh forwarder không được đóng");
        assert_eq!(event, super::CONSENT_CHANGED_EVENT);
        assert_eq!(snapshot["stateSeq"].as_u64(), Some(expected_seq));
        assert_eq!(snapshot["granted"].as_bool(), Some(false));
        assert_eq!(snapshot["active"].as_bool(), Some(false));
        assert_eq!(snapshot["pausedReason"], serde_json::Value::Null);
        assert!(
            snapshot["diskWarning"]
                .as_str()
                .is_some_and(|w| !w.is_empty()),
            "snapshot khôi phục Lagged phải giữ nguyên diskWarning: {snapshot}"
        );

        // Đảm bảo không phát thêm các sự kiện cũ (<= expected_seq) bị bỏ sót trong buffer cũ.
        let extra = tokio::time::timeout(std::time::Duration::from_millis(80), rx.recv()).await;
        assert!(
            extra.is_err(),
            "không được phát lại sự kiện cũ sau khi đã khôi phục Lagged: {extra:?}"
        );

        // Một chuyển đổi mới sau Lagged vẫn phải tiếp tục đi qua bình thường với stateSeq > expected_seq.
        let mut rw = std::fs::metadata(&tmp_consent).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        rw.set_readonly(false);
        std::fs::set_permissions(&tmp_consent, rw).unwrap();
        liva_native_core::consent::grant_at_with_runtime(&tmp_consent, &rt).unwrap();
        let (_, next_ev) = tokio::time::timeout(std::time::Duration::from_secs(2), rx.recv())
            .await
            .expect("sau Lagged vẫn phải tiếp nhận sự kiện mới")
            .expect("kênh không được đóng");
        assert!(next_ev["stateSeq"].as_u64().unwrap_or(0) > expected_seq);
        assert_eq!(next_ev["granted"].as_bool(), Some(true));
        assert_eq!(next_ev["diskWarning"], serde_json::Value::Null);

        fwd.abort();
        let _ = std::fs::remove_file(&tmp_consent);
        let _ = std::fs::remove_file(liva_native_core::consent::pending_revoke_marker_path(
            &tmp_consent,
        ));
    }

    #[test]
    fn lagged_recovery_snapshot_khong_gan_seq_tuong_lai_va_khong_vut_su_kien_active_true() {
        let rt = std::sync::Arc::new(liva_native_core::consent::ConsentRuntimeState::new());
        let tmp_consent = std::env::temp_dir().join(format!(
            "liva_desktop_lagged_race_{}.json",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        liva_native_core::consent::grant_at_with_runtime(&tmp_consent, &rt).unwrap();
        let mut rx = rt.subscribe_capture_state();
        let seq_before = rt.state_seq();

        // Mô phỏng đúng Probe 2: collector chuyển `active: false -> true` (seq_after = seq_before + 1)
        // xen giữa lúc nhánh `Lagged` chụp ảnh trạng thái.
        // Vì `build_lagged_recovery_snapshot_with_hook` đọc `state_seq` TRƯỚC khi đọc state,
        // snapshot vẫn chỉ mang `seq_before`, nên sự kiện thật `ev_real (active=true, seq_after)`
        // trên kênh broadcast có `ev_real.state_seq > snapshot.state_seq` và KHÔNG BAO GIỜ bị gạt bỏ.
        let snapshot = super::build_lagged_recovery_snapshot_with_hook(
            &rt,
            Some(tmp_consent.as_path()),
            || {
                rt.update_capture_flags(true, true, false);
            },
        );
        let ev_real = rx
            .try_recv()
            .expect("chuyển đổi active=true xen giữa phải nằm trên kênh broadcast");
        assert!(ev_real.active);
        assert_eq!(snapshot.state_seq, seq_before);
        assert!(
            ev_real.state_seq > snapshot.state_seq,
            "sự kiện thật (seq={}) phải lớn hơn snapshot (seq={}) để forwarder không vứt bỏ",
            ev_real.state_seq,
            snapshot.state_seq
        );

        let _ = std::fs::remove_file(&tmp_consent);
    }
}

#[cfg(test)]
mod k33_tray_quit_tests {
    use super::{
        parse_tray_menu_id, window_close_policy, BackgroundServicesState, ClosePolicy, TrayAction,
        TRAY_LABEL_HIDE, TRAY_LABEL_OPEN, TRAY_LABEL_QUIT, TRAY_MENU_HIDE_ID, TRAY_MENU_OPEN_ID,
        TRAY_MENU_QUIT_ID,
    };
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    #[test]
    fn tray_menu_ids_parse_all_three_actions_and_reject_unknown() {
        assert_eq!(
            parse_tray_menu_id(TRAY_MENU_OPEN_ID),
            Some(TrayAction::Open)
        );
        assert_eq!(
            parse_tray_menu_id(TRAY_MENU_HIDE_ID),
            Some(TrayAction::Hide)
        );
        assert_eq!(
            parse_tray_menu_id(TRAY_MENU_QUIT_ID),
            Some(TrayAction::Quit)
        );
        assert_eq!(parse_tray_menu_id("unknown"), None);
        assert_eq!(parse_tray_menu_id(""), None);

        assert_eq!(TRAY_LABEL_OPEN, "Mở Lyra");
        assert_eq!(TRAY_LABEL_HIDE, "Ẩn");
        assert_eq!(TRAY_LABEL_QUIT, "Thoát");
    }

    #[test]
    fn dashboard_close_hides_unless_quitting_while_other_windows_allow_close() {
        assert_eq!(
            window_close_policy("dashboard", false),
            ClosePolicy::HideInstead
        );
        assert_eq!(
            window_close_policy("dashboard", true),
            ClosePolicy::AllowClose
        );
        assert_eq!(window_close_policy("setup", false), ClosePolicy::AllowClose);
        assert_eq!(
            window_close_policy("widget", false),
            ClosePolicy::AllowClose
        );
        assert_eq!(window_close_policy("widget", true), ClosePolicy::AllowClose);
    }

    #[tokio::test]
    async fn background_services_state_begin_quit_is_idempotent_and_drains_tasks() {
        let state = BackgroundServicesState::default();
        assert!(!state.is_quitting());
        assert!(state.begin_quit(), "first quit must claim shutdown");
        assert!(state.is_quitting());
        assert!(!state.begin_quit(), "duplicate quit must be ignored");

        let dropped = Arc::new(AtomicBool::new(false));
        struct DropFlag(Arc<AtomicBool>);
        impl Drop for DropFlag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }

        let (started_tx, started_rx) = tokio::sync::oneshot::channel::<()>();
        let flag_clone = Arc::clone(&dropped);
        let long_task = tokio::spawn(async move {
            let _guard = DropFlag(flag_clone);
            let _ = started_tx.send(());
            std::future::pending::<()>().await;
        });
        started_rx.await.expect("background task must start");

        state.register_tasks([long_task]);
        state.shutdown_registered_tasks().await;

        assert!(
            dropped.load(Ordering::SeqCst),
            "shutdown_registered_tasks must abort & drain background services cleanly"
        );
        assert!(
            state.take_tasks().is_empty(),
            "task registry must be empty after shutdown"
        );
    }

    #[test]
    fn setup_wires_system_tray_background_handles_and_exit_guard() {
        let src = include_str!("lib.rs");
        let prod = src
            .split("mod k33_tray_quit_tests")
            .next()
            .expect("source before k33_tray_quit_tests");
        assert!(
            prod.contains("setup_system_tray(&handle)"),
            ".setup() must initialize the system tray"
        );
        assert!(
            prod.contains(".register_tasks(services)"),
            "background service handles must be registered instead of discarded"
        );
        assert!(
            !prod.contains("let _services = liva_native_core::boot::spawn_background_services"),
            "spawn_background_services handles must not be dropped into _services"
        );
        assert!(
            prod.contains("tauri::WindowEvent::CloseRequested")
                && prod.contains("tauri::RunEvent::ExitRequested"),
            "window close hide policy and tray-resident exit guard must be wired"
        );
    }
}

#[cfg(test)]
mod k49_autostart_hotkey_tests {
    use super::*;

    #[test]
    fn k49_sensory_shortcut_chi_dung_mot_phim_ctrl_shift_s() {
        let sc = sensory_capture_shortcut();
        assert_eq!(
            sc,
            Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyS)
        );
        assert!(should_dispatch_global_shortcut(ShortcutState::Pressed, &sc));
        assert!(
            !should_dispatch_global_shortcut(ShortcutState::Released, &sc),
            "nhả phím không được kích hoạt chụp giác quan lần 2"
        );

        let other_a = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyA);
        let ctrl_s = Shortcut::new(Some(Modifiers::CONTROL), Code::KeyS);
        assert!(!should_dispatch_global_shortcut(
            ShortcutState::Pressed,
            &other_a
        ));
        assert!(!should_dispatch_global_shortcut(
            ShortcutState::Pressed,
            &ctrl_s
        ));
    }

    #[test]
    fn k49_global_shortcut_conflict_khong_lam_chet_app() {
        let ok = record_global_shortcut_registration_result(Ok(()));
        assert_eq!(ok.shortcut, GLOBAL_SENSORY_SHORTCUT);
        assert!(ok.registered);
        assert!(ok.error.is_none());

        let conflict = record_global_shortcut_registration_result(Err(
            "HotKey already registered by another application".to_string(),
        ));
        assert_eq!(conflict.shortcut, GLOBAL_SENSORY_SHORTCUT);
        assert!(!conflict.registered);
        assert!(conflict
            .error
            .as_deref()
            .unwrap_or("")
            .contains("already registered"));

        let state = GlobalShortcutStatusState::default();
        assert!(!state.snapshot().registered);
        state.update(conflict.clone());
        assert_eq!(state.snapshot(), conflict);
    }

    #[test]
    fn k49_get_global_shortcut_status_chi_cho_dashboard() {
        assert!(
            authorize_dashboard_only_command("dashboard", "get_global_shortcut_status").is_ok()
        );
        for denied in ["widget", "setup", "unknown", ""] {
            assert!(
                authorize_dashboard_only_command(denied, "get_global_shortcut_status").is_err(),
                "cửa sổ '{denied}' phải bị từ chối với get_global_shortcut_status"
            );
        }
    }

    #[test]
    fn k49_autostart_mac_dinh_tat_va_khong_tu_bat_luc_khoi_dong() {
        const {
            assert!(
                !AUTOSTART_DEFAULT_ENABLED,
                "autostart phải mặc định tắt theo yêu cầu K49"
            );
        }
        let src = include_str!("lib.rs");
        let prod = src
            .split("mod k33_tray_quit_tests")
            .next()
            .expect("source before test modules");
        let prod_code: String = prod
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            prod_code.contains("tauri_plugin_autostart::init("),
            "run() phải khởi tạo plugin tauri_plugin_autostart"
        );
        assert!(
            !prod_code.contains("autolaunch().enable("),
            "lúc khởi động tuyệt đối không được tự bật autostart"
        );
        assert!(
            prod_code.contains("tauri_plugin_global_shortcut::Builder::new()"),
            "run() phải đăng ký plugin tauri_plugin_global_shortcut an toàn trong setup"
        );
        assert!(
            !prod_code.contains(".with_shortcut("),
            "không được đăng ký phím bằng .with_shortcut() vì xung đột sẽ làm chết app khi build"
        );
    }
}

#[cfg(test)]
mod k64_timer_notify_tests {
    use super::*;
    use liva_native_core::commands::timer::TimerFiredEvent;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    fn sample_event(id: &str, kind: &str, label: &str) -> TimerFiredEvent {
        TimerFiredEvent {
            id: id.to_string(),
            kind: kind.to_string(),
            label: label.to_string(),
            fire_at_ms: 1_760_000_060_000,
            fired_at_ms: 1_760_000_060_100,
            cup_connected: false,
            cup_device_id: None,
            cup_detail: format!("timer_fired:{id}|{kind}|{label}"),
        }
    }

    fn tmp_pref_path(tag: &str) -> std::path::PathBuf {
        static N: AtomicU64 = AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "liva_k64_pref_{}_{}_{}.json",
            tag,
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ))
    }

    #[test]
    fn k64_mac_dinh_bat_va_luu_ben_tuy_chon_thong_bao() {
        const {
            assert!(
                TIMER_NOTIFICATION_DEFAULT_ENABLED,
                "thông báo hẹn giờ/báo thức phải mặc định bật theo yêu cầu K64"
            );
        }
        let path = tmp_pref_path("roundtrip");
        let _ = std::fs::remove_file(&path);

        // Chưa có file -> mặc định bật
        let st1 = TimerNotificationState::default();
        assert!(st1.is_enabled());
        assert!(st1.attach_and_load(Some(path.clone())));
        assert!(st1.is_enabled());

        // Tắt -> lưu xuống đĩa và còn tắt sau khi khởi động lại
        assert!(!st1.set_enabled(false).expect("save disabled"));
        assert!(!st1.is_enabled());

        let st2 = TimerNotificationState::default();
        assert!(!st2.attach_and_load(Some(path.clone())));
        assert!(!st2.is_enabled());

        // Bật lại -> lưu xuống đĩa và còn bật sau khi khởi động lại
        assert!(st2.set_enabled(true).expect("save enabled"));
        let st3 = TimerNotificationState::default();
        assert!(st3.attach_and_load(Some(path.clone())));

        // File hỏng -> fail-safe về mặc định bật
        std::fs::write(&path, "{not-valid-json").expect("write corrupt");
        assert!(load_timer_notification_pref(&path));

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn k64_lenh_tuy_chon_thong_bao_chi_cho_dashboard() {
        for cmd in [
            "get_timer_notification_enabled",
            "set_timer_notification_enabled",
        ] {
            assert!(authorize_dashboard_only_command("dashboard", cmd).is_ok());
            for denied in ["widget", "setup", "unknown", ""] {
                assert!(
                    authorize_dashboard_only_command(denied, cmd).is_err(),
                    "cửa sổ '{denied}' phải bị từ chối với {cmd}"
                );
            }
        }
    }

    #[test]
    fn k64_quy_tac_hien_o_truoc_mat_va_dinh_dang_thong_bao() {
        let fg_dashboard = WindowVisibilityState {
            visible: true,
            minimized: false,
            focused: true,
        };
        let minimized_dashboard = WindowVisibilityState {
            visible: true,
            minimized: true,
            focused: false,
        };
        let unfocused_widget = WindowVisibilityState {
            visible: true,
            minimized: false,
            focused: false,
        };
        let hidden_window = WindowVisibilityState {
            visible: false,
            minimized: false,
            focused: false,
        };

        assert!(is_window_in_foreground(fg_dashboard));
        assert!(!is_window_in_foreground(minimized_dashboard));
        assert!(!is_window_in_foreground(unfocused_widget));
        assert!(!is_window_in_foreground(hidden_window));

        // Widget alwaysOnTop nhưng không focus + Dashboard thu nhỏ => Lyra KHÔNG ở trước mặt
        assert!(!is_any_window_in_foreground(&[
            minimized_dashboard,
            unfocused_widget
        ]));
        assert!(is_any_window_in_foreground(&[
            fg_dashboard,
            unfocused_widget
        ]));

        // Bảng chân trị gửi thông báo
        assert!(!should_send_timer_notification(false, false));
        assert!(!should_send_timer_notification(false, true));
        assert!(!should_send_timer_notification(true, true));
        assert!(should_send_timer_notification(true, false));

        // Định dạng hẹn giờ vs báo thức & lọc ký tự điều khiển
        let t_notif = build_timer_system_notification(&sample_event("t1", "timer", "Pha trà\n\t"));
        assert_eq!(t_notif.title, "Lyra — Hết giờ");
        assert_eq!(t_notif.body, "Hẹn giờ: Pha trà");

        let a_notif = build_timer_system_notification(&sample_event("a1", "alarm", ""));
        assert_eq!(a_notif.title, "Lyra — Báo thức");
        assert_eq!(a_notif.body, "Báo thức đã đến giờ.");
    }

    #[tokio::test]
    async fn k64_tat_khong_gui_bat_o_truoc_khong_gui_bat_an_gui_dung_mot_lan() {
        let (tx, rx) = tokio::sync::broadcast::channel::<TimerFiredEvent>(16);
        let enabled = Arc::new(AtomicBool::new(false));
        let in_foreground = Arc::new(AtomicBool::new(false));
        let (ui_tx, mut ui_rx) =
            tokio::sync::mpsc::unbounded_channel::<(&'static str, serde_json::Value)>();
        let (notif_tx, mut notif_rx) =
            tokio::sync::mpsc::unbounded_channel::<TimerSystemNotification>();

        let enabled_c = Arc::clone(&enabled);
        let fg_c = Arc::clone(&in_foreground);
        let fwd = spawn_timer_notification_forwarder_with(
            rx,
            move || enabled_c.load(Ordering::SeqCst),
            move || fg_c.load(Ordering::SeqCst),
            move |ev, payload| {
                let _ = ui_tx.send((ev, payload));
            },
            move |notif| {
                let _ = notif_tx.send(notif);
            },
        );

        // 1. Tắt (enabled = false), cửa sổ ẩn -> KHÔNG gửi thông báo hệ thống (vẫn phát timer:fired ra UI)
        tx.send(sample_event("t_disabled", "timer", "Tắt thông báo"))
            .unwrap();
        let ui1 = tokio::time::timeout(std::time::Duration::from_secs(2), ui_rx.recv())
            .await
            .expect("ui event 1")
            .expect("ui payload 1");
        assert_eq!(ui1.0, TIMER_FIRED_EVENT);
        assert_eq!(ui1.1["id"], serde_json::json!("t_disabled"));
        assert!(
            notif_rx.try_recv().is_err(),
            "khi tắt thông báo thì tuyệt đối không được gửi thông báo hệ thống"
        );

        // 2. Bật (enabled = true), cửa sổ Lyra ĐANG ở trước mặt -> KHÔNG gửi thông báo hệ thống
        enabled.store(true, Ordering::SeqCst);
        in_foreground.store(true, Ordering::SeqCst);
        tx.send(sample_event("t_foreground", "alarm", "Đang nhìn Lyra"))
            .unwrap();
        let ui2 = tokio::time::timeout(std::time::Duration::from_secs(2), ui_rx.recv())
            .await
            .expect("ui event 2")
            .expect("ui payload 2");
        assert_eq!(ui2.1["id"], serde_json::json!("t_foreground"));
        assert!(
            notif_rx.try_recv().is_err(),
            "khi cửa sổ Lyra đang ở trước mặt thì không được gửi thông báo hệ thống"
        );

        // 3. Bật (enabled = true), cửa sổ Lyra ẨN/THU NHỎ -> gửi ĐÚNG MỘT LẦN (gửi trùng ID cũng không bắn lần 2)
        in_foreground.store(false, Ordering::SeqCst);
        let hidden_ev = sample_event("t_hidden_once", "timer", "Tắt bếp sau 1 phút");
        tx.send(hidden_ev.clone()).unwrap();
        tx.send(hidden_ev).unwrap();

        let ui3 = tokio::time::timeout(std::time::Duration::from_secs(2), ui_rx.recv())
            .await
            .expect("ui event 3")
            .expect("ui payload 3");
        assert_eq!(ui3.1["id"], serde_json::json!("t_hidden_once"));

        let notif = tokio::time::timeout(std::time::Duration::from_secs(2), notif_rx.recv())
            .await
            .expect("must send OS notification once")
            .expect("notif payload");
        assert_eq!(notif.timer_id, "t_hidden_once");
        assert_eq!(notif.title, "Lyra — Hết giờ");
        assert_eq!(notif.body, "Hẹn giờ: Tắt bếp sau 1 phút");

        // Cho task xử lý xong sự kiện trùng ID rồi xác nhận không có thông báo thứ 2
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        assert!(
            notif_rx.try_recv().is_err(),
            "hẹn giờ đã gửi rồi không được gửi thông báo hệ thống lần thứ 2"
        );
        assert!(
            ui_rx.try_recv().is_err(),
            "sự kiện trùng ID cũng không được phát trùng lên UI"
        );

        fwd.abort();
    }

    #[test]
    fn k64_chi_noi_plugin_thong_bao_cho_timer_va_dung_thu_tu_setup() {
        let src = include_str!("lib.rs");
        let prod = src
            .split("mod k33_tray_quit_tests")
            .next()
            .expect("source before test modules");
        let prod_code: String = prod
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");

        assert!(
            prod_code.contains(".plugin(tauri_plugin_notification::init())"),
            "run() phải khởi tạo plugin tauri_plugin_notification"
        );

        // Chỉ có đúng 1 điểm gọi `.notification()` trong toàn bộ mã production (bộ chuyển tiếp timer)
        assert_eq!(
            prod_code.matches(".notification()").count(),
            1,
            "K64 chỉ được gửi thông báo hệ thống tại đúng 1 điểm (hẹn giờ/báo thức), không gửi loại khác"
        );

        let setup_start = prod_code.find(".setup(move |app|").expect("phải có .setup");
        let setup_slice = &prod_code[setup_start..];
        let timer_fwd_pos = setup_slice
            .find("spawn_timer_notification_forwarder(")
            .expect(".setup phải khởi động spawn_timer_notification_forwarder");
        let bg_pos = setup_slice
            .find("spawn_background_services(")
            .expect(".setup phải khởi động spawn_background_services");
        assert!(
            timer_fwd_pos < bg_pos,
            "spawn_timer_notification_forwarder phải đăng ký TRƯỚC spawn_background_services"
        );
        assert!(
            setup_slice.contains("services.push(timer_fwd);"),
            "timer_fwd phải được đăng ký vào services để dừng sạch khi Thoát từ tray"
        );
    }
}

#[cfg(test)]
mod k88_voice_settings_sync_tests {
    use super::sync_post_ipc_voice_settings;
    use liva_native_core::crypto::EncryptionEngine;
    use liva_native_core::{db, stt, tts, AppState, VoiceCoordinator};
    use serde_json::json;
    use std::sync::Arc;

    fn minimal_state() -> Arc<AppState> {
        let db = db::DatabasePool::new_in_memory().expect("in-memory database");
        let stt_manager = stt::SttManager::new("non-existent-model");
        let mock_capturer = Arc::new(liva_native_core::vision::capture::MockScreenCapturer::new(
            16,
            16,
            liva_native_core::vision::capture::PixelFormat::Rgba,
        ));

        Arc::new(AppState {
            db,
            crypto: EncryptionEngine::new("00000000000000000000000000000000"),
            stt: tokio::sync::Mutex::new(stt_manager),
            tts: tokio::sync::Mutex::new(None),
            tts_player: tts::audio::TtsAudioPlayer::new(None),
            llm: AppState::mock_llm(),
            vad: tokio::sync::Mutex::new(None),
            denoiser: tokio::sync::Mutex::new(None),
            turn_shadow: tokio::sync::Mutex::new(None),
            aec: tokio::sync::Mutex::new(None),
            mcp_server: Arc::new(liva_native_core::mcp::server::NativeMcpServer::new(
                "test_vault",
            )),
            embedder: AppState::empty_embedder(),
            vision: tokio::sync::Mutex::new(liva_native_core::vision::VisionManager::new(
                mock_capturer,
                liva_native_core::vision::VisionConfig::default(),
            )),
            active_recall: Arc::new(liva_native_core::active_recall::ActiveRecallManager::new()),
            cua: AppState::mock_cua(),
        })
    }

    #[tokio::test]
    async fn k88_sync_post_ipc_cap_nhat_nong_wake_va_ton_trong_env_lock() {
        let coord = VoiceCoordinator::new(minimal_state(), "k88-sync-test".to_string()).await;

        // 1. Khi coordinator None -> không làm biến đổi kết quả.
        let mut raw = json!({ "wakeModelThreshold": 0.62 });
        sync_post_ipc_voice_settings("voice:get_settings", &mut raw, None);
        assert_eq!(raw, json!({ "wakeModelThreshold": 0.62 }));

        // 2. voice:set_settings không bị envLocked -> áp nóng lên coordinator + trả snapshot khớp.
        let mut set_res = json!({
            "success": true,
            "wakeModelThreshold": 0.74,
            "envLocked": { "wakeModelThreshold": false }
        });
        sync_post_ipc_voice_settings("voice:set_settings", &mut set_res, Some(&coord));
        let applied = set_res["wakeModelThreshold"]
            .as_f64()
            .expect("wakeModelThreshold f64");
        assert!(
            (applied - 0.74).abs() < 1e-4,
            "voice:set_settings phải cập nhật nóng ngưỡng wake lên 0.74, nhận {applied}"
        );
        assert!(set_res.get("wakeMode").and_then(|v| v.as_str()).is_some());
        assert!(set_res
            .get("wakeUsesModel")
            .and_then(|v| v.as_bool())
            .is_some());

        // 3. voice:set_settings khi envLocked=true -> KHÔNG được ghi đè ngưỡng đang chạy.
        let mut locked_res = json!({
            "success": true,
            "wakeModelThreshold": 0.42,
            "envLocked": { "wakeModelThreshold": true }
        });
        sync_post_ipc_voice_settings("voice:set_settings", &mut locked_res, Some(&coord));
        let after_locked = locked_res["wakeModelThreshold"]
            .as_f64()
            .expect("wakeModelThreshold f64");
        assert!(
            (after_locked - 0.74).abs() < 1e-4,
            "envLocked=true không được thay đổi ngưỡng runtime (phải giữ 0.74, nhận {after_locked})"
        );
    }
}
