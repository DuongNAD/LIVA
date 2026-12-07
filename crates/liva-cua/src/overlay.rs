//! Transparent, always-on-top, strictly click-through Show-Me-How highlight overlay (K63 / N75).
//!
//! Security & non-interference invariants:
//! - Draws a visual bounding frame around a target UIA rectangle (`CuaRect`) without ever sending
//!   synthetic mouse or keyboard input (`SendInput`, `mouse_event`, `keybd_event` are strictly absent).
//! - Never steals or alters window focus (`WS_EX_NOACTIVATE`, `SW_SHOWNOACTIVATE`, `WM_MOUSEACTIVATE`
//!   returns `MA_NOACTIVATE`; never calls `SetForegroundWindow` or `SetFocus`).
//! - Strictly click-through (`WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW |
//!   WS_EX_NOACTIVATE`, `LWA_COLORKEY` interior transparency, and `WM_NCHITTEST` -> `HTTRANSPARENT`)
//!   so all pointer clicks pass directly through to the application underneath.
//! - Auto-dismisses after a bounded fixed duration (`duration_ms`, clamped `[200, 30_000]`, default
//!   `5_000` ms) and supports immediate programmatic dismissal via [`ShowMeOverlayController::dismiss`].

#[cfg(windows)]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex as StdMutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tracing::{debug, warn};

use crate::types::{CuaError, CuaRect};

/// Default duration before the Show-Me-How overlay automatically dismisses (milliseconds).
pub const DEFAULT_OVERLAY_DURATION_MS: u64 = 5_000;

/// Minimum allowed auto-dismiss duration (milliseconds).
pub const MIN_OVERLAY_DURATION_MS: u64 = 200;

/// Maximum allowed auto-dismiss duration (milliseconds).
pub const MAX_OVERLAY_DURATION_MS: u64 = 30_000;

/// Default clear padding between the target element edge and the inner edge of the highlight frame.
pub const DEFAULT_OVERLAY_PADDING_PX: i32 = 4;

/// Maximum allowed padding (pixels).
pub const MAX_OVERLAY_PADDING_PX: i32 = 32;

/// Default highlight frame stroke thickness (pixels).
pub const DEFAULT_OVERLAY_BORDER_WIDTH_PX: i32 = 4;

/// Minimum highlight frame stroke thickness (pixels).
pub const MIN_OVERLAY_BORDER_WIDTH_PX: i32 = 1;

/// Maximum highlight frame stroke thickness (pixels).
pub const MAX_OVERLAY_BORDER_WIDTH_PX: i32 = 16;

/// Default frame color in Win32 GDI `COLORREF` (`0x00BBGGRR`) — bright coral-red (`#FF3B30`).
pub const DEFAULT_OVERLAY_BORDER_COLORREF: u32 = 0x0030_3BFF;

/// Chromakey color (`0x00FF00FF`, pure magenta) removed by `LWA_COLORKEY` for 100% transparent interior.
pub const OVERLAY_COLORKEY_MAGENTA: u32 = 0x00FF_00FF;

/// Required Win32 window style (`WS_POPUP`) for a borderless frameless overlay.
pub const OVERLAY_WS_POPUP: u32 = 0x8000_0000;

/// Required Win32 extended styles guaranteeing click-through, transparency, always-on-top,
/// hidden from taskbar/Alt-Tab, and never stealing keyboard/window focus:
/// `WS_EX_TOPMOST (0x0000_0008) | WS_EX_TRANSPARENT (0x0000_0020) | WS_EX_TOOLWINDOW (0x0000_0080)
///  | WS_EX_LAYERED (0x0008_0000) | WS_EX_NOACTIVATE (0x0800_0000)`.
pub const OVERLAY_EX_STYLE_TOPMOST: u32 = 0x0000_0008;
pub const OVERLAY_EX_STYLE_TRANSPARENT: u32 = 0x0000_0020;
pub const OVERLAY_EX_STYLE_TOOLWINDOW: u32 = 0x0000_0080;
pub const OVERLAY_EX_STYLE_LAYERED: u32 = 0x0008_0000;
pub const OVERLAY_EX_STYLE_NOACTIVATE: u32 = 0x0800_0000;

/// Combined mandatory Win32 extended style mask for the Show-Me-How overlay window.
pub const OVERLAY_REQUIRED_EX_STYLE: u32 = OVERLAY_EX_STYLE_TOPMOST
    | OVERLAY_EX_STYLE_TRANSPARENT
    | OVERLAY_EX_STYLE_TOOLWINDOW
    | OVERLAY_EX_STYLE_LAYERED
    | OVERLAY_EX_STYLE_NOACTIVATE;

/// Parameters for displaying a Show-Me-How highlight frame around a screen rectangle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShowMeOverlayRequest {
    /// Target UI element bounding box in physical screen coordinates.
    pub target_rect: CuaRect,
    /// Auto-dismiss timeout in milliseconds (clamped to `[200, 30_000]`, default `5_000`).
    pub duration_ms: u64,
    /// Clear gap between the target element and inner edge of the border (clamped `[0, 32]`).
    pub padding_px: i32,
    /// Frame stroke thickness in pixels (clamped `[1, 16]`).
    pub border_width_px: i32,
    /// Optional GDI `COLORREF` (`0x00BBGGRR`) border color (defaults to `#FF3B30`).
    pub border_colorref: u32,
    /// Optional human-readable label (diagnostic metadata only; never steals focus or input).
    pub label: Option<String>,
}

impl ShowMeOverlayRequest {
    /// Builds a request with safe defaults for a target UI element rectangle.
    pub fn for_rect(target_rect: CuaRect) -> Self {
        Self {
            target_rect,
            duration_ms: DEFAULT_OVERLAY_DURATION_MS,
            padding_px: DEFAULT_OVERLAY_PADDING_PX,
            border_width_px: DEFAULT_OVERLAY_BORDER_WIDTH_PX,
            border_colorref: DEFAULT_OVERLAY_BORDER_COLORREF,
            label: None,
        }
    }

    pub fn with_duration_ms(mut self, duration_ms: u64) -> Self {
        self.duration_ms = clamp_overlay_duration_ms(Some(duration_ms));
        self
    }

    pub fn with_padding_px(mut self, padding_px: i32) -> Self {
        self.padding_px = clamp_overlay_padding_px(Some(padding_px));
        self
    }

    pub fn with_border_width_px(mut self, border_width_px: i32) -> Self {
        self.border_width_px = clamp_overlay_border_width_px(Some(border_width_px));
        self
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}

/// Snapshot of an active Show-Me-How highlight overlay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShowMeOverlayState {
    /// Monotonic overlay session identifier.
    pub session_id: u64,
    /// Target UI element rectangle in screen coordinates.
    pub target_rect: CuaRect,
    /// Outer screen rectangle occupied by the overlay window (including padding + border).
    pub overlay_rect: CuaRect,
    /// Effective auto-dismiss duration in milliseconds.
    pub duration_ms: u64,
    /// Effective inner padding in pixels.
    pub padding_px: i32,
    /// Effective border thickness in pixels.
    pub border_width_px: i32,
    /// Native Win32 overlay `HWND` when backed by a real Windows window (`None` in headless mode).
    pub overlay_hwnd: Option<u64>,
    /// Guaranteed click-through invariant flag (`WS_EX_TRANSPARENT` + `HTTRANSPARENT`).
    pub click_through: bool,
    /// Guaranteed non-activating / no-focus-theft invariant flag (`WS_EX_NOACTIVATE` + `SW_SHOWNOACTIVATE`).
    pub no_activate: bool,
    /// Optional diagnostic label.
    pub label: Option<String>,
}

/// Clamps an optional overlay duration to `[MIN_OVERLAY_DURATION_MS, MAX_OVERLAY_DURATION_MS]`.
pub fn clamp_overlay_duration_ms(duration_ms: Option<u64>) -> u64 {
    duration_ms
        .unwrap_or(DEFAULT_OVERLAY_DURATION_MS)
        .clamp(MIN_OVERLAY_DURATION_MS, MAX_OVERLAY_DURATION_MS)
}

/// Clamps an optional overlay padding to `[0, MAX_OVERLAY_PADDING_PX]`.
pub fn clamp_overlay_padding_px(padding_px: Option<i32>) -> i32 {
    padding_px
        .unwrap_or(DEFAULT_OVERLAY_PADDING_PX)
        .clamp(0, MAX_OVERLAY_PADDING_PX)
}

/// Clamps an optional border thickness to `[MIN_OVERLAY_BORDER_WIDTH_PX, MAX_OVERLAY_BORDER_WIDTH_PX]`.
pub fn clamp_overlay_border_width_px(border_width_px: Option<i32>) -> i32 {
    border_width_px
        .unwrap_or(DEFAULT_OVERLAY_BORDER_WIDTH_PX)
        .clamp(MIN_OVERLAY_BORDER_WIDTH_PX, MAX_OVERLAY_BORDER_WIDTH_PX)
}

/// Validates `target_rect` and computes the outer Win32 overlay window bounds so that the
/// inner transparent opening wraps `target_rect` with `padding_px` clearance and the
/// colored border of width `border_width_px` never covers a single pixel of the target control.
pub fn compute_overlay_bounds(
    target_rect: CuaRect,
    padding_px: i32,
    border_width_px: i32,
) -> Result<CuaRect, CuaError> {
    if target_rect.is_minimized_sentinel() {
        return Err(CuaError::InvalidParameter(
            "Target element rectangle is at minimized sentinel coordinates (-32000)".into(),
        ));
    }
    if target_rect.width <= 0 || target_rect.height <= 0 {
        return Err(CuaError::InvalidParameter(format!(
            "Target element rectangle must have positive size (got {}x{})",
            target_rect.width, target_rect.height
        )));
    }
    let pad = clamp_overlay_padding_px(Some(padding_px));
    let border = clamp_overlay_border_width_px(Some(border_width_px));
    let expand = pad.saturating_add(border);
    let double_expand = expand.saturating_mul(2);

    Ok(CuaRect {
        x: target_rect.x.saturating_sub(expand),
        y: target_rect.y.saturating_sub(expand),
        width: target_rect.width.saturating_add(double_expand),
        height: target_rect.height.saturating_add(double_expand),
    })
}

/// Verifies that a Win32 extended style bitmask satisfies every mandatory click-through
/// and non-activating Show-Me-How overlay flag.
pub fn has_required_click_through_ex_style(ex_style: u32) -> bool {
    (ex_style & OVERLAY_REQUIRED_EX_STYLE) == OVERLAY_REQUIRED_EX_STYLE
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OverlayBackendMode {
    #[cfg(windows)]
    Win32,
    Headless,
}

struct ActiveSession {
    session_id: u64,
    state: ShowMeOverlayState,
    expires_at: Instant,
    dismiss_signal: Arc<(StdMutex<bool>, Condvar)>,
    #[cfg(windows)]
    win32_hwnd: Option<u64>,
    thread: Option<JoinHandle<()>>,
}

/// Manages at most one active click-through Show-Me-How highlight overlay.
///
/// Calling [`show`](Self::show) cleanly dismisses any prior overlay before rendering the new one.
/// Dropping the controller automatically dismisses any active overlay window.
pub struct ShowMeOverlayController {
    mode: OverlayBackendMode,
    generation: AtomicU64,
    active: Arc<Mutex<Option<ActiveSession>>>,
    /// Diagnostic counter tracking total overlays shown (never increments any input counter).
    shown_count: AtomicU64,
    /// Diagnostic counter tracking total dismissals (explicit or auto-timeout).
    dismissed_count: AtomicU64,
}

impl Default for ShowMeOverlayController {
    fn default() -> Self {
        Self::new()
    }
}

impl ShowMeOverlayController {
    /// Creates a controller using the native Win32 layered click-through window on Windows
    /// and a timer-backed headless state tracker on non-Windows platforms.
    pub fn new() -> Self {
        #[cfg(windows)]
        let mode = OverlayBackendMode::Win32;
        #[cfg(not(windows))]
        let mode = OverlayBackendMode::Headless;

        Self {
            mode,
            generation: AtomicU64::new(0),
            active: Arc::new(Mutex::new(None)),
            shown_count: AtomicU64::new(0),
            dismissed_count: AtomicU64::new(0),
        }
    }

    /// Creates a headless timer-backed controller that exercises the full validation,
    /// lifecycle, auto-dismiss, and explicit-dismiss state machine without spawning a Win32 window.
    /// Useful for deterministic unit tests and non-GUI environments.
    pub fn new_headless() -> Self {
        Self {
            mode: OverlayBackendMode::Headless,
            generation: AtomicU64::new(0),
            active: Arc::new(Mutex::new(None)),
            shown_count: AtomicU64::new(0),
            dismissed_count: AtomicU64::new(0),
        }
    }

    /// Displays a click-through highlight frame around `req.target_rect`.
    /// Replaces any previously active overlay cleanly.
    pub fn show(&self, req: ShowMeOverlayRequest) -> Result<ShowMeOverlayState, CuaError> {
        let duration_ms = clamp_overlay_duration_ms(Some(req.duration_ms));
        let padding_px = clamp_overlay_padding_px(Some(req.padding_px));
        let border_width_px = clamp_overlay_border_width_px(Some(req.border_width_px));
        #[cfg(windows)]
        let border_colorref = if req.border_colorref == OVERLAY_COLORKEY_MAGENTA {
            DEFAULT_OVERLAY_BORDER_COLORREF
        } else {
            req.border_colorref
        };

        let overlay_rect = compute_overlay_bounds(req.target_rect, padding_px, border_width_px)?;

        // Dismiss any previous overlay before creating the new one.
        let _ = self.dismiss();

        let session_id = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let dismiss_signal = Arc::new((StdMutex::new(false), Condvar::new()));
        let active_ref = Arc::clone(&self.active);

        match self.mode {
            #[cfg(windows)]
            OverlayBackendMode::Win32 => {
                let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<u64, String>>(1);
                let active_cleanup = Arc::clone(&active_ref);
                let hwnd_rect = overlay_rect;
                let closed_flag = Arc::new(AtomicBool::new(false));
                let closed_flag_thread = Arc::clone(&closed_flag);

                let thread = std::thread::Builder::new()
                    .name(format!("liva-show-me-overlay-{session_id}"))
                    .spawn(move || {
                        win32_impl::run_overlay_window_loop(
                            hwnd_rect,
                            duration_ms,
                            border_width_px,
                            border_colorref,
                            ready_tx,
                        );
                        closed_flag_thread.store(true, Ordering::SeqCst);
                        let mut guard = active_cleanup.lock();
                        if let Some(ref current) = *guard {
                            if current.session_id == session_id {
                                // Detach handle only if not already taken by dismiss().
                                let _ = guard.take();
                            }
                        }
                    })
                    .map_err(|e| {
                        CuaError::Win32Error(format!(
                            "Failed to spawn Show-Me-How overlay thread: {e}"
                        ))
                    })?;

                let overlay_hwnd = match ready_rx.recv_timeout(Duration::from_secs(3)) {
                    Ok(Ok(hwnd)) => hwnd,
                    Ok(Err(err_msg)) => {
                        let _ = thread.join();
                        return Err(CuaError::Win32Error(err_msg));
                    }
                    Err(e) => {
                        return Err(CuaError::Win32Error(format!(
                            "Timed out waiting for Show-Me-How overlay HWND creation: {e}"
                        )));
                    }
                };

                let state = ShowMeOverlayState {
                    session_id,
                    target_rect: req.target_rect,
                    overlay_rect,
                    duration_ms,
                    padding_px,
                    border_width_px,
                    overlay_hwnd: Some(overlay_hwnd),
                    click_through: true,
                    no_activate: true,
                    label: req.label,
                };

                if !closed_flag.load(Ordering::SeqCst) {
                    let mut guard = self.active.lock();
                    *guard = Some(ActiveSession {
                        session_id,
                        state: state.clone(),
                        expires_at: Instant::now() + Duration::from_millis(duration_ms),
                        dismiss_signal,
                        win32_hwnd: Some(overlay_hwnd),
                        thread: Some(thread),
                    });
                }

                self.shown_count.fetch_add(1, Ordering::Relaxed);
                debug!(
                    session_id,
                    hwnd = format!("{overlay_hwnd:#x}"),
                    x = overlay_rect.x,
                    y = overlay_rect.y,
                    w = overlay_rect.width,
                    h = overlay_rect.height,
                    duration_ms,
                    "Show-Me-How click-through Win32 overlay shown"
                );
                Ok(state)
            }
            OverlayBackendMode::Headless => {
                let state = ShowMeOverlayState {
                    session_id,
                    target_rect: req.target_rect,
                    overlay_rect,
                    duration_ms,
                    padding_px,
                    border_width_px,
                    overlay_hwnd: None,
                    click_through: true,
                    no_activate: true,
                    label: req.label,
                };

                let signal_thread = Arc::clone(&dismiss_signal);
                let active_cleanup = Arc::clone(&active_ref);
                let wait_dur = Duration::from_millis(duration_ms);

                let thread = std::thread::Builder::new()
                    .name(format!("liva-show-me-headless-{session_id}"))
                    .spawn(move || {
                        let (lock, cvar) = &*signal_thread;
                        let mut dismissed = lock.lock().unwrap_or_else(|e| e.into_inner());
                        let deadline = Instant::now() + wait_dur;
                        while !*dismissed {
                            let now = Instant::now();
                            if now >= deadline {
                                break;
                            }
                            let (g, res) = cvar
                                .wait_timeout(dismissed, deadline.saturating_duration_since(now))
                                .unwrap_or_else(|e| e.into_inner());
                            dismissed = g;
                            if res.timed_out() {
                                break;
                            }
                        }
                        drop(dismissed);
                        let mut guard = active_cleanup.lock();
                        if let Some(ref current) = *guard {
                            if current.session_id == session_id {
                                let _ = guard.take();
                            }
                        }
                    })
                    .map_err(|e| {
                        CuaError::Win32Error(format!(
                            "Failed to spawn Show-Me-How headless timer thread: {e}"
                        ))
                    })?;

                {
                    let mut guard = self.active.lock();
                    *guard = Some(ActiveSession {
                        session_id,
                        state: state.clone(),
                        expires_at: Instant::now() + wait_dur,
                        dismiss_signal,
                        #[cfg(windows)]
                        win32_hwnd: None,
                        thread: Some(thread),
                    });
                }

                self.shown_count.fetch_add(1, Ordering::Relaxed);
                debug!(
                    session_id,
                    x = overlay_rect.x,
                    y = overlay_rect.y,
                    w = overlay_rect.width,
                    h = overlay_rect.height,
                    duration_ms,
                    "Show-Me-How headless overlay shown"
                );
                Ok(state)
            }
        }
    }

    /// Immediately dismisses any active Show-Me-How overlay.
    /// Returns `true` if an active overlay existed and was closed, `false` otherwise.
    pub fn dismiss(&self) -> bool {
        let session = {
            let mut guard = self.active.lock();
            guard.take()
        };

        let Some(mut session) = session else {
            return false;
        };

        {
            let (lock, cvar) = &*session.dismiss_signal;
            let mut dismissed = lock.lock().unwrap_or_else(|e| e.into_inner());
            *dismissed = true;
            cvar.notify_all();
        }

        #[cfg(windows)]
        if let Some(hwnd) = session.win32_hwnd {
            win32_impl::close_overlay_window(hwnd);
        }

        if let Some(handle) = session.thread.take() {
            if std::thread::current().id() != handle.thread().id() {
                if let Err(err) = handle.join() {
                    warn!("Show-Me-How overlay thread panicked during dismiss: {err:?}");
                }
            }
        }

        self.dismissed_count.fetch_add(1, Ordering::Relaxed);
        debug!(
            session_id = session.session_id,
            "Show-Me-How overlay dismissed"
        );
        true
    }

    /// Returns a snapshot of the currently active overlay, if still open and unexpired.
    pub fn active_state(&self) -> Option<ShowMeOverlayState> {
        let guard = self.active.lock();
        guard.as_ref().and_then(|s| {
            if Instant::now() < s.expires_at {
                Some(s.state.clone())
            } else {
                None
            }
        })
    }

    /// Returns `true` if a Show-Me-How overlay is currently active.
    pub fn is_active(&self) -> bool {
        self.active_state().is_some()
    }

    /// Total number of overlays shown over this controller's lifetime.
    pub fn shown_count(&self) -> u64 {
        self.shown_count.load(Ordering::Relaxed)
    }

    /// Total number of explicit dismissals executed on this controller.
    pub fn dismissed_count(&self) -> u64 {
        self.dismissed_count.load(Ordering::Relaxed)
    }
}

impl Drop for ShowMeOverlayController {
    fn drop(&mut self) {
        let _ = self.dismiss();
    }
}

#[cfg(windows)]
mod win32_impl {
    use std::ffi::c_void;
    use std::ptr::null;
    use std::sync::mpsc::SyncSender;
    use std::sync::Once;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, PAINTSTRUCT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
        GetMessageW, GetWindowLongPtrW, IsWindow, KillTimer, PostMessageW, PostQuitMessage,
        RegisterClassExW, SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowPos,
        ShowWindow, TranslateMessage, CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA,
        HTTRANSPARENT, HWND_TOPMOST, LWA_COLORKEY, MA_NOACTIVATE, MSG, SWP_NOACTIVATE,
        SWP_SHOWWINDOW, SW_SHOWNOACTIVATE, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_MOUSEACTIVATE,
        WM_NCCREATE, WM_NCDESTROY, WM_NCHITTEST, WM_PAINT, WM_TIMER, WNDCLASSEXW,
    };

    use super::{OVERLAY_COLORKEY_MAGENTA, OVERLAY_REQUIRED_EX_STYLE, OVERLAY_WS_POPUP};
    use crate::types::CuaRect;

    const TIMER_AUTO_DISMISS_ID: usize = 0x6301;

    static REGISTER_CLASS_ONCE: Once = Once::new();

    struct OverlayPaintParams {
        border_width_px: i32,
        border_colorref: u32,
    }

    fn overlay_class_name_wide() -> Vec<u16> {
        "LivaShowMeHowOverlayWnd\0".encode_utf16().collect()
    }

    fn ensure_window_class_registered() {
        REGISTER_CLASS_ONCE.call_once(|| {
            let class_name = overlay_class_name_wide();
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(overlay_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: 0,
                hIcon: 0,
                hCursor: 0,
                hbrBackground: 0,
                lpszMenuName: null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: 0,
            };
            // SAFETY: valid WNDCLASSEXW struct with static lifetime wnd_proc and null-terminated class name.
            unsafe {
                RegisterClassExW(&wc);
            }
        });
    }

    pub(super) fn run_overlay_window_loop(
        rect: CuaRect,
        duration_ms: u64,
        border_width_px: i32,
        border_colorref: u32,
        ready_tx: SyncSender<Result<u64, String>>,
    ) {
        ensure_window_class_registered();

        let class_name = overlay_class_name_wide();
        let title: Vec<u16> = "Lyra Show-Me-How Overlay\0".encode_utf16().collect();
        let params = Box::into_raw(Box::new(OverlayPaintParams {
            border_width_px,
            border_colorref,
        }));

        // SAFETY: creating a layered, transparent, topmost, non-activating popup window owned
        // exclusively by this thread; never sends input or requests focus.
        let hwnd: HWND = unsafe {
            CreateWindowExW(
                OVERLAY_REQUIRED_EX_STYLE,
                class_name.as_ptr(),
                title.as_ptr(),
                OVERLAY_WS_POPUP,
                rect.x,
                rect.y,
                rect.width,
                rect.height,
                0,
                0,
                0,
                params as *const c_void,
            )
        };

        if hwnd == 0 {
            // Reclaim params if WM_NCCREATE never ran.
            // SAFETY: params was created via Box::into_raw above and window creation failed.
            unsafe {
                drop(Box::from_raw(params));
            }
            let _ = ready_tx.send(Err(
                "CreateWindowExW returned null HWND for Show-Me-How overlay".into(),
            ));
            return;
        }

        // SAFETY: hwnd is a valid newly created layered window belonging to this thread.
        unsafe {
            SetLayeredWindowAttributes(hwnd, OVERLAY_COLORKEY_MAGENTA, 0, LWA_COLORKEY);
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                rect.x,
                rect.y,
                rect.width,
                rect.height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            SetTimer(
                hwnd,
                TIMER_AUTO_DISMISS_ID,
                duration_ms.min(u32::MAX as u64) as u32,
                None,
            );
        }

        let _ = ready_tx.send(Ok(hwnd as usize as u64));

        // Standard Win32 message loop until WM_TIMER or explicit WM_CLOSE calls DestroyWindow -> PostQuitMessage.
        // SAFETY: standard Win32 message pump for this thread's overlay window.
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    pub(super) fn close_overlay_window(hwnd_raw: u64) {
        if hwnd_raw == 0 {
            return;
        }
        let hwnd = hwnd_raw as usize as HWND;
        // SAFETY: posts WM_CLOSE strictly to our own Show-Me-How overlay HWND (never external windows).
        unsafe {
            if IsWindow(hwnd) != 0 {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
        }
    }

    unsafe extern "system" fn overlay_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_NCCREATE => {
                let cs = lparam as *const CREATESTRUCTW;
                if !cs.is_null() {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs).lpCreateParams as isize);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_NCHITTEST => HTTRANSPARENT as LRESULT,
            WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                if hdc != 0 {
                    let mut client = RECT {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    GetClientRect(hwnd, &mut client);

                    let bg_brush = CreateSolidBrush(OVERLAY_COLORKEY_MAGENTA);
                    if bg_brush != 0 {
                        FillRect(hdc, &client, bg_brush);
                        DeleteObject(bg_brush as _);
                    }

                    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const OverlayPaintParams;
                    let (bw, colorref) = if !ptr.is_null() {
                        ((*ptr).border_width_px, (*ptr).border_colorref)
                    } else {
                        (
                            super::DEFAULT_OVERLAY_BORDER_WIDTH_PX,
                            super::DEFAULT_OVERLAY_BORDER_COLORREF,
                        )
                    };

                    let border_brush = CreateSolidBrush(colorref);
                    if border_brush != 0 {
                        let w = client.right - client.left;
                        let h = client.bottom - client.top;
                        let t = bw.clamp(1, (w.min(h) / 2).max(1));

                        let top = RECT {
                            left: client.left,
                            top: client.top,
                            right: client.right,
                            bottom: client.top + t,
                        };
                        let bottom = RECT {
                            left: client.left,
                            top: client.bottom - t,
                            right: client.right,
                            bottom: client.bottom,
                        };
                        let left = RECT {
                            left: client.left,
                            top: client.top + t,
                            right: client.left + t,
                            bottom: client.bottom - t,
                        };
                        let right = RECT {
                            left: client.right - t,
                            top: client.top + t,
                            right: client.right,
                            bottom: client.bottom - t,
                        };

                        FillRect(hdc, &top, border_brush);
                        FillRect(hdc, &bottom, border_brush);
                        FillRect(hdc, &left, border_brush);
                        FillRect(hdc, &right, border_brush);
                        DeleteObject(border_brush as _);
                    }
                }
                EndPaint(hwnd, &ps);
                0
            }
            WM_TIMER => {
                if wparam == TIMER_AUTO_DISMISS_ID {
                    KillTimer(hwnd, TIMER_AUTO_DISMISS_ID);
                    DestroyWindow(hwnd);
                    0
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                KillTimer(hwnd, TIMER_AUTO_DISMISS_ID);
                PostQuitMessage(0);
                0
            }
            WM_NCDESTROY => {
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut OverlayPaintParams;
                if !ptr.is_null() {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(ptr));
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_overlay_bounds_expands_outside_target_without_covering_pixels() {
        let target = CuaRect {
            x: 500,
            y: 300,
            width: 80,
            height: 32,
        };
        let bounds = compute_overlay_bounds(target, 4, 4).expect("valid bounds");
        assert_eq!(bounds.x, 492);
        assert_eq!(bounds.y, 292);
        assert_eq!(bounds.width, 96);
        assert_eq!(bounds.height, 48);
    }

    #[test]
    fn compute_overlay_bounds_rejects_empty_and_minimized_rects() {
        assert!(compute_overlay_bounds(
            CuaRect {
                x: 100,
                y: 100,
                width: 0,
                height: 20
            },
            4,
            4
        )
        .is_err());
        assert!(compute_overlay_bounds(
            CuaRect {
                x: -32000,
                y: -32000,
                width: 80,
                height: 30
            },
            4,
            4
        )
        .is_err());
    }

    #[test]
    fn clamp_helpers_enforce_bounds() {
        assert_eq!(clamp_overlay_duration_ms(None), DEFAULT_OVERLAY_DURATION_MS);
        assert_eq!(clamp_overlay_duration_ms(Some(10)), MIN_OVERLAY_DURATION_MS);
        assert_eq!(
            clamp_overlay_duration_ms(Some(999_999)),
            MAX_OVERLAY_DURATION_MS
        );
        assert_eq!(clamp_overlay_padding_px(Some(-5)), 0);
        assert_eq!(clamp_overlay_padding_px(Some(999)), MAX_OVERLAY_PADDING_PX);
        assert_eq!(
            clamp_overlay_border_width_px(Some(0)),
            MIN_OVERLAY_BORDER_WIDTH_PX
        );
        assert_eq!(
            clamp_overlay_border_width_px(Some(99)),
            MAX_OVERLAY_BORDER_WIDTH_PX
        );
    }

    #[test]
    fn required_ex_style_includes_click_through_and_no_activate_bits() {
        assert!(has_required_click_through_ex_style(
            OVERLAY_REQUIRED_EX_STYLE
        ));
        // Removing any single safety bit must fail the check
        for bit in [
            OVERLAY_EX_STYLE_TOPMOST,
            OVERLAY_EX_STYLE_TRANSPARENT,
            OVERLAY_EX_STYLE_TOOLWINDOW,
            OVERLAY_EX_STYLE_LAYERED,
            OVERLAY_EX_STYLE_NOACTIVATE,
        ] {
            assert!(
                !has_required_click_through_ex_style(OVERLAY_REQUIRED_EX_STYLE & !bit),
                "missing safety bit {bit:#x} must be rejected"
            );
        }
    }

    #[test]
    fn headless_overlay_auto_dismisses_and_supports_explicit_dismiss() {
        let ctrl = ShowMeOverlayController::new_headless();
        let rect = CuaRect {
            x: 200,
            y: 150,
            width: 60,
            height: 28,
        };

        // 1. Auto-dismiss after 250ms
        let state = ctrl
            .show(ShowMeOverlayRequest::for_rect(rect).with_duration_ms(250))
            .expect("show headless");
        assert!(state.click_through);
        assert!(state.no_activate);
        assert!(ctrl.is_active());

        std::thread::sleep(Duration::from_millis(450));
        assert!(
            !ctrl.is_active(),
            "overlay must auto-dismiss after duration_ms"
        );

        // 2. Explicit dismiss stops long-lived overlay immediately
        let state2 = ctrl
            .show(ShowMeOverlayRequest::for_rect(rect).with_duration_ms(20_000))
            .expect("show second headless");
        assert_eq!(state2.session_id, state.session_id + 1);
        assert!(ctrl.is_active());
        assert!(ctrl.dismiss(), "dismiss must report active overlay closed");
        assert!(!ctrl.is_active());
        assert!(
            !ctrl.dismiss(),
            "second dismiss when inactive must return false"
        );
    }

    #[test]
    fn overlay_module_contains_zero_synthetic_input_or_focus_stealing_calls() {
        let src = include_str!("overlay.rs");
        let prod = src
            .split("#[cfg(test)]")
            .next()
            .expect("overlay production code before #[cfg(test)]");
        let prod_code: String = prod
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");

        for forbidden in [
            "SendInput",
            "mouse_event",
            "keybd_event",
            "SetForegroundWindow",
            "SetFocus",
            "SetActiveWindow",
            "BringWindowToTop",
            "SetCursorPos",
            "AttachThreadInput",
        ] {
            assert!(
                !prod_code.contains(forbidden),
                "overlay.rs production code must never call {forbidden}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn win32_overlay_live_window_is_click_through_no_activate_and_dismisses_cleanly() {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowLongW, IsWindow, SendMessageW, GWL_EXSTYLE,
            HTTRANSPARENT, WM_NCHITTEST,
        };

        let ctrl = ShowMeOverlayController::new();
        let fg_before = unsafe { GetForegroundWindow() };

        let state = ctrl
            .show(
                ShowMeOverlayRequest::for_rect(CuaRect {
                    x: 120,
                    y: 120,
                    width: 80,
                    height: 36,
                })
                .with_duration_ms(10_000),
            )
            .expect("create live Win32 Show-Me-How overlay");

        let hwnd_raw = state.overlay_hwnd.expect("Win32 overlay must return HWND");
        let hwnd = hwnd_raw as usize as HWND;

        unsafe {
            assert_ne!(IsWindow(hwnd), 0, "overlay HWND must exist while active");
            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            assert!(
                has_required_click_through_ex_style(ex_style),
                "Win32 overlay GWL_EXSTYLE ({ex_style:#x}) missing required click-through/no-activate bits ({OVERLAY_REQUIRED_EX_STYLE:#x})"
            );

            let hit = SendMessageW(hwnd, WM_NCHITTEST, 0, 0);
            assert_eq!(
                hit, HTTRANSPARENT as isize,
                "WM_NCHITTEST must return HTTRANSPARENT so clicks pass straight through"
            );

            let fg_after = GetForegroundWindow();
            assert_eq!(
                fg_before, fg_after,
                "Show-Me-How overlay must NEVER steal foreground focus"
            );
            assert_ne!(
                fg_after, hwnd,
                "Show-Me-How overlay HWND must never become the foreground window"
            );

            // Kiểm tra WindowFromPoint ngay trên tâm khung và ngay trên đường viền khung:
            // cả hai điểm đều phải đi xuyên qua lớp phủ (không bao giờ trả về overlay HWND).
            use windows_sys::Win32::Foundation::POINT;
            use windows_sys::Win32::UI::WindowsAndMessaging::WindowFromPoint;
            let hit_center = WindowFromPoint(POINT { x: 160, y: 138 });
            assert_ne!(
                hit_center, hwnd,
                "WindowFromPoint at overlay center must pass through (not hit overlay HWND)"
            );
            let hit_border = WindowFromPoint(POINT {
                x: state.overlay_rect.x + 1,
                y: state.overlay_rect.y + 1,
            });
            assert_ne!(
                hit_border, hwnd,
                "WindowFromPoint on overlay border must pass through (not hit overlay HWND)"
            );
        }

        // Explicit dismiss destroys the Win32 window cleanly
        assert!(ctrl.dismiss());
        unsafe {
            assert_eq!(
                IsWindow(hwnd),
                0,
                "overlay HWND must be destroyed after dismiss()"
            );
        }
        assert!(!ctrl.is_active());

        // Auto-dismiss destroys the Win32 window after short timeout (250 ms)
        let state_auto = ctrl
            .show(
                ShowMeOverlayRequest::for_rect(CuaRect {
                    x: 160,
                    y: 160,
                    width: 64,
                    height: 28,
                })
                .with_duration_ms(250),
            )
            .expect("create short-lived Win32 overlay");
        let hwnd_auto = state_auto.overlay_hwnd.expect("auto HWND") as usize as HWND;
        std::thread::sleep(Duration::from_millis(600));
        unsafe {
            assert_eq!(
                IsWindow(hwnd_auto),
                0,
                "overlay HWND must auto-destroy after duration_ms"
            );
        }
        assert!(!ctrl.is_active());
    }
}
