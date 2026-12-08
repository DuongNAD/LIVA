//! Bộ đọc cây UIAutomation chỉ-đọc trên Windows (`IUIAutomation` / `CUIAutomation8`).
//!
//! - Khởi tạo COM trên chế độ MTA (`COINIT_MULTITHREADED`) với `SetConnectionTimeout(150 ms)`
//!   và `SetTransactionTimeout(200 ms)` (khi có `IUIAutomation2`), cộng ngân sách thời gian
//!   cứng (`UIA_CAPTURE_BUDGET_MS = 250 ms`) để không bao giờ treo khi ứng dụng đích đóng băng.
//! - **Tuyệt đối không dùng bất kỳ global hook nào (`SetWindowsHookEx`, `WH_KEYBOARD_LL`)**
//!   và **không chụp ảnh màn hình**.
//! - **Fail-closed ở lớp 1 TRƯỚC COM/UIA:** từ chối nếu không mở được tiến trình, không đọc được
//!   tên `.exe`, không kiểm tra được token, hoặc tiến trình đang chạy nâng quyền (`TokenElevation`),
//!   cũng như mọi cửa sổ vi phạm `PrivacyPolicy::check_window_allowed`.
//! - Giới hạn cứng mỗi lần duyệt: `MAX_UIA_DEPTH = 6`, `MAX_UIA_NODES = 128` node giữ lại,
//!   **và** `MAX_VISITED_UIA_NODES = 256` tổng số node đã thăm (kể cả node không tên/offscreen).

use super::policy::PrivacyPolicy;
use super::{DEFAULT_MAX_TEXT_CHARS, RawUiSnapshot, UiSnapshotProvider};
use std::time::{Duration, Instant};

pub const MAX_UIA_DEPTH: usize = 6;
pub const MAX_UIA_NODES: usize = 128;
pub const MAX_VISITED_UIA_NODES: usize = 256;
pub const UIA_CONNECTION_TIMEOUT_MS: u32 = 150;
pub const UIA_TRANSACTION_TIMEOUT_MS: u32 = 200;
pub const UIA_CAPTURE_BUDGET_MS: u64 = 250;

/// Ngân sách duyệt UIA cho lệnh đọc theo yêu cầu trực tiếp (`cua:read_window_text`, K91).
/// Các app WinUI 3 / XAML như Notepad trên Windows 11 thường lồng `Document` sâu 8–12 cấp.
pub const ON_DEMAND_MAX_UIA_DEPTH: usize = 14;
pub const ON_DEMAND_MAX_UIA_NODES: usize = 256;
pub const ON_DEMAND_MAX_VISITED_UIA_NODES: usize = 1_024;
pub const ON_DEMAND_UIA_BUDGET_MS: u64 = 1_000;

/// Tuỳ chọn giới hạn ngân sách khi duyệt cây UIA theo yêu cầu (`cua:read_window_text`).
#[derive(Debug, Clone, Copy)]
pub struct OnDemandUiaOptions {
    pub max_depth: usize,
    pub max_nodes: usize,
    pub max_visited_nodes: usize,
    pub capture_budget: Duration,
    pub max_text_chars: usize,
}

impl Default for OnDemandUiaOptions {
    fn default() -> Self {
        Self {
            max_depth: ON_DEMAND_MAX_UIA_DEPTH,
            max_nodes: ON_DEMAND_MAX_UIA_NODES,
            max_visited_nodes: ON_DEMAND_MAX_VISITED_UIA_NODES,
            capture_budget: Duration::from_millis(ON_DEMAND_UIA_BUDGET_MS),
            max_text_chars: DEFAULT_MAX_TEXT_CHARS,
        }
    }
}

/// Siêu dữ liệu cửa sổ đọc bằng Win32 thuần (CHƯA đụng COM/UIA) để kiểm hàng rào lớp 1 trước.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowTargetMetadata {
    pub hwnd: u64,
    pub pid: u32,
    pub process_name: String,
    pub window_title: String,
    /// `true` nếu tiến trình đang nâng quyền (Administrator) hoặc không mở/kiểm token được (fail-closed).
    pub elevated_or_inaccessible: bool,
}

/// Thống kê an toàn từ pha duyệt UIA (chỉ chứa số đếm, không chứa nội dung chữ).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UiaWalkStats {
    pub visited_nodes: usize,
    pub skipped_password_nodes: usize,
    pub skipped_offscreen_nodes: usize,
    pub skipped_sensitive_keyword_nodes: usize,
    pub truncated_by_budget: bool,
}

/// Kết quả duyệt UIA thô của một cửa sổ hợp lệ trước khi đưa qua đủ 4 lớp `PrivacyPolicy`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedWindowText {
    pub hwnd: u64,
    pub snapshot: RawUiSnapshot,
    pub uia_stats: UiaWalkStats,
}

/// Lỗi có cấu trúc của đường đọc văn bản cửa sổ chỉ-đọc (không làm lộ tiêu đề hay nội dung nhạy cảm).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowReadError {
    NoWindow,
    WindowNotFound(u64),
    WindowMinimizedOrHidden(u64),
    Blocked { reason_code: &'static str },
    Platform(String),
}

/// Bộ đếm ngân sách duyệt cây UIA (đếm **mọi** node đã thăm, giới hạn hàng đợi và thời gian).
#[derive(Debug, Clone)]
pub struct TraversalBudget {
    max_depth: usize,
    max_kept: usize,
    max_visited: usize,
    budget: Duration,
    started_at: Instant,
    visited: usize,
    kept: usize,
}

impl TraversalBudget {
    pub fn new(
        max_depth: usize,
        max_kept: usize,
        max_visited: usize,
        budget: Duration,
        started_at: Instant,
    ) -> Self {
        Self {
            max_depth,
            max_kept,
            max_visited: max_visited.max(max_kept),
            budget,
            started_at,
            visited: 0,
            kept: 0,
        }
    }

    pub fn budget_exhausted(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started_at) >= self.budget
    }

    /// Xin phép thăm node kế tiếp. Trả `false` nếu vượt trần node thăm, trần node giữ, hoặc hết giờ.
    pub fn try_visit(&mut self, now: Instant) -> bool {
        if self.kept >= self.max_kept
            || self.visited >= self.max_visited
            || self.budget_exhausted(now)
        {
            return false;
        }
        self.visited += 1;
        true
    }

    /// Ghi nhận 1 node hợp lệ đã được giữ vào snapshot.
    pub fn record_kept(&mut self) {
        self.kept += 1;
    }

    /// Kiểm tra có được đẩy thêm con vào hàng đợi BFS hay không (giới hạn tổng `visited + queued`).
    pub fn can_enqueue_child(&self, depth: usize, queued: usize, now: Instant) -> bool {
        depth < self.max_depth
            && self.kept < self.max_kept
            && self.visited.saturating_add(queued) < self.max_visited
            && !self.budget_exhausted(now)
    }

    pub fn visited(&self) -> usize {
        self.visited
    }

    pub fn kept(&self) -> usize {
        self.kept
    }
}

/// Provider UIAutomation thật trên Windows (chỉ-đọc, không hook, không chụp ảnh).
#[derive(Debug, Clone, Copy)]
pub struct WinUiaSnapshotProvider {
    pub max_depth: usize,
    pub max_nodes: usize,
    pub max_visited_nodes: usize,
    pub capture_budget: Duration,
}

impl Default for WinUiaSnapshotProvider {
    fn default() -> Self {
        Self {
            max_depth: MAX_UIA_DEPTH,
            max_nodes: MAX_UIA_NODES,
            max_visited_nodes: MAX_VISITED_UIA_NODES,
            capture_budget: Duration::from_millis(UIA_CAPTURE_BUDGET_MS),
        }
    }
}

impl UiSnapshotProvider for WinUiaSnapshotProvider {
    fn capture_foreground(
        &self,
        policy: &PrivacyPolicy,
        self_pid: u32,
    ) -> Result<Option<RawUiSnapshot>, String> {
        capture_foreground_impl(
            policy,
            self_pid,
            self.max_depth,
            self.max_nodes,
            self.max_visited_nodes,
            self.capture_budget,
        )
    }
}

#[cfg(not(windows))]
fn capture_foreground_impl(
    _policy: &PrivacyPolicy,
    _self_pid: u32,
    _max_depth: usize,
    _max_nodes: usize,
    _max_visited_nodes: usize,
    _capture_budget: Duration,
) -> Result<Option<RawUiSnapshot>, String> {
    Err("Windows UIAutomation chỉ hỗ trợ trên hệ điều hành Windows".to_string())
}

/// Kiểm tra một tiến trình Windows có đang chạy nâng quyền (elevated / Administrator) hay không.
/// **Fail-closed:** nếu không mở được token hoặc không đọc được `TokenElevation`, trả `true` (chặn).
#[cfg(windows)]
pub fn is_process_handle_elevated_or_inaccessible(
    process_handle: windows::Win32::Foundation::HANDLE,
) -> bool {
    use std::ffi::c_void;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    use windows::Win32::System::Threading::OpenProcessToken;

    let mut token = HANDLE::default();
    // SAFETY: chỉ đọc token bằng quyền tối thiểu TOKEN_QUERY trên handle tiến trình hợp lệ.
    if unsafe { OpenProcessToken(process_handle, TOKEN_QUERY, &mut token) }.is_err() {
        return true;
    }

    let mut elevation = TOKEN_ELEVATION::default();
    let mut returned_len: u32 = 0;
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut TOKEN_ELEVATION as *mut c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned_len,
        )
    };
    let _ = unsafe { CloseHandle(token) };

    match ok {
        Ok(()) => elevation.TokenIsElevated != 0,
        Err(_) => true,
    }
}

#[cfg(windows)]
fn capture_foreground_impl(
    policy: &PrivacyPolicy,
    self_pid: u32,
    max_depth: usize,
    max_nodes: usize,
    max_visited_nodes: usize,
    capture_budget: Duration,
) -> Result<Option<RawUiSnapshot>, String> {
    use super::UiElementNode;
    use std::collections::VecDeque;
    use windows::Win32::Foundation::{CloseHandle, HWND, RPC_E_CHANGED_MODE};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomation2, IUIAutomationElement, IUIAutomationTreeWalker,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    };
    use windows::core::{Interface, PWSTR};

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: chỉ gọi CoUninitialize khi chính luồng này đã CoInitializeEx thành công.
                unsafe { CoUninitialize() };
            }
        }
    }

    let started_at = Instant::now();

    // 1. Lấy cửa sổ hiện hành & metadata tiến trình (không cần COM, rẻ < 0.1 ms).
    // SAFETY: lời gọi Win32 thuần chỉ-đọc trên HWND hiện hành.
    let hwnd: HWND = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return Ok(None);
    }

    let mut pid: u32 = 0;
    // SAFETY: con trỏ `pid` hợp lệ trên stack.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 {
        return Ok(None);
    }

    let window_title = {
        // SAFETY: đọc độ dài và tiêu đề cửa sổ vào buffer UTF-16 có kiểm giới hạn.
        let len = unsafe { GetWindowTextLengthW(hwnd) };
        if len <= 0 {
            String::new()
        } else {
            let mut buf = vec![0u16; (len as usize) + 2];
            let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
            String::from_utf16_lossy(&buf[..copied.max(0) as usize])
        }
    };

    // Fail-closed: nếu không mở được tiến trình (vd. tiến trình nâng quyền / PPL), không đọc được
    // tên .exe, hoặc tiến trình đang elevated thì bỏ qua ngay, không chạm COM/UIA.
    let process_name = {
        // SAFETY: chỉ xin quyền tối thiểu PROCESS_QUERY_LIMITED_INFORMATION.
        let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
        else {
            return Ok(None);
        };
        let elevated = is_process_handle_elevated_or_inaccessible(handle);
        if elevated {
            let _ = unsafe { CloseHandle(handle) };
            return Ok(None);
        }
        let mut buf = vec![0u16; 512];
        let mut size = buf.len() as u32;
        let ok = unsafe {
            QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut size,
            )
        };
        let _ = unsafe { CloseHandle(handle) };
        if ok.is_err() || size == 0 {
            return Ok(None);
        }
        let full = String::from_utf16_lossy(&buf[..size as usize]);
        let base = super::policy::normalize_process_basename(&full);
        if base.is_empty() {
            return Ok(None);
        }
        base
    };

    // 2. Hàng rào lớp 1 TRƯỚC khi khởi tạo UIA: cửa sổ nhạy cảm có 0 lời gọi COM/UIA.
    if policy
        .check_window_allowed(pid, &process_name, &window_title, self_pid)
        .is_err()
    {
        return Ok(None);
    }

    // 3. Khởi tạo COM MTA + IUIAutomation với timeout kết nối + giao dịch.
    // SAFETY: quản lý vòng đời COM bằng ComGuard RAII.
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let should_uninit = if hr.is_ok() {
        true
    } else if hr == RPC_E_CHANGED_MODE {
        false
    } else {
        return Err(format!("CoInitializeEx(MTA) thất bại: {hr:?}"));
    };
    let _com_guard = ComGuard(should_uninit);

    // SAFETY: tạo đối tượng chuẩn hệ điều hành CUIAutomation trong tiến trình.
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| format!("CoCreateInstance(CUIAutomation) thất bại: {e}"))?;

    if let Ok(auto2) = automation.cast::<IUIAutomation2>() {
        // SAFETY: đặt timeout kết nối + giao dịch để chống treo khi app đích không phản hồi.
        let _ = unsafe { auto2.SetConnectionTimeout(UIA_CONNECTION_TIMEOUT_MS) };
        let _ = unsafe { auto2.SetTransactionTimeout(UIA_TRANSACTION_TIMEOUT_MS) };
    }

    // SAFETY: lấy phần tử gốc của cửa sổ hiện hành; nếu cửa sổ vừa đóng thì trả Ok(None).
    let Ok(root) = (unsafe { automation.ElementFromHandle(hwnd) }) else {
        return Ok(None);
    };
    // SAFETY: lấy ControlViewWalker chỉ-đọc.
    let walker: IUIAutomationTreeWalker = unsafe { automation.ControlViewWalker() }
        .map_err(|e| format!("ControlViewWalker thất bại: {e}"))?;

    // 4. Duyệt BFS có trần cứng cho MỌI node đã thăm, số node giữ lại, và ngân sách thời gian.
    let mut budget = TraversalBudget::new(
        max_depth,
        max_nodes,
        max_visited_nodes,
        capture_budget,
        started_at,
    );
    let mut nodes: Vec<UiElementNode> = Vec::new();
    let mut queue: VecDeque<(IUIAutomationElement, usize)> = VecDeque::new();
    queue.push_back((root, 0));

    while let Some((elem, depth)) = queue.pop_front() {
        if !budget.try_visit(Instant::now()) {
            break;
        }
        // SAFETY: các getter Current* đều chỉ-đọc trên đối tượng COM hợp lệ.
        let is_password = unsafe { elem.CurrentIsPassword() }
            .map(|b| b.as_bool())
            .unwrap_or(true); // fail-closed: nếu không đọc được thuộc tính mật khẩu thì coi là mật khẩu.
        let is_offscreen = unsafe { elem.CurrentIsOffscreen() }
            .map(|b| b.as_bool())
            .unwrap_or(false);

        if is_password {
            // Không lưu và không đi sâu xuống con của phần tử mật khẩu.
            continue;
        }

        if !is_offscreen {
            let name = unsafe { elem.CurrentName() }
                .map(|b| b.to_string())
                .unwrap_or_default();
            let automation_id = unsafe { elem.CurrentAutomationId() }
                .map(|b| b.to_string())
                .unwrap_or_default();
            let control_type = unsafe { elem.CurrentControlType() }
                .map(|ct| format!("{:?}", ct.0))
                .unwrap_or_default();

            let candidate = UiElementNode {
                name,
                value: None,
                is_password: false,
                is_offscreen: false,
                control_type,
                automation_id,
            };
            if !candidate.name.trim().is_empty() && !super::policy::is_sensitive_node(&candidate) {
                nodes.push(candidate);
                budget.record_kept();
            }
        }

        if budget.can_enqueue_child(depth, queue.len(), Instant::now()) {
            if let Ok(mut child) = unsafe { walker.GetFirstChildElement(&elem) } {
                loop {
                    if !budget.can_enqueue_child(depth, queue.len(), Instant::now()) {
                        break;
                    }
                    queue.push_back((child.clone(), depth + 1));
                    if !budget.can_enqueue_child(depth, queue.len(), Instant::now()) {
                        break;
                    }
                    match unsafe { walker.GetNextSiblingElement(&child) } {
                        Ok(next) => child = next,
                        Err(_) => break,
                    }
                }
            }
        }
    }

    Ok(Some(RawUiSnapshot {
        pid,
        process_name,
        window_title,
        nodes,
    }))
}

/// Chuẩn hoá ký tự xuống dòng `\r\n` và `\r` (RichEdit / Win11 Notepad dùng `\r`) thành `\n`.
pub fn normalize_uia_text_line_endings(raw: &str) -> String {
    raw.replace("\r\n", "\n").replace('\r', "\n")
}

/// Đọc siêu dữ liệu Win32 thuần của cửa sổ hiện hành (`target_hwnd = None`) hoặc cửa sổ chỉ định
/// (`target_hwnd = Some(hwnd)`), **KHÔNG** khởi tạo COM hay gọi UIAutomation.
pub fn read_window_metadata(
    target_hwnd: Option<u64>,
) -> Result<WindowTargetMetadata, WindowReadError> {
    #[cfg(windows)]
    {
        read_window_metadata_win(target_hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = target_hwnd;
        Err(WindowReadError::Platform(
            "Windows UIAutomation chỉ hỗ trợ trên hệ điều hành Windows".to_string(),
        ))
    }
}

/// Duyệt cây UIAutomation chỉ-đọc cho một cửa sổ đã lấy siêu dữ liệu.
///
/// Phòng vệ nhiều lớp:
/// - Kiểm lại lớp 1 (`elevated_or_inaccessible` + `PrivacyPolicy::check_window_allowed`) **TRƯỚC** COM/UIA;
/// - Bỏ qua `IsPassword` fail-closed (không đọc chữ, không đi sâu vào con), `IsOffscreen` và nhãn nhạy cảm
///   **TRƯỚC** khi truy vấn `TextPattern`/`ValuePattern`;
/// - Tái kiểm PID và tiêu đề cửa sổ ngay sau khi duyệt xong để chặn đua TOCTOU khi đổi tab.
pub fn walk_window_uia_text(
    meta: &WindowTargetMetadata,
    policy: &PrivacyPolicy,
    self_pid: u32,
    options: &OnDemandUiaOptions,
) -> Result<CapturedWindowText, WindowReadError> {
    if meta.elevated_or_inaccessible {
        return Err(WindowReadError::Blocked {
            reason_code: "elevated_or_inaccessible",
        });
    }
    if let Err(reason) =
        policy.check_window_allowed(meta.pid, &meta.process_name, &meta.window_title, self_pid)
    {
        return Err(WindowReadError::Blocked {
            reason_code: reason.code(),
        });
    }

    #[cfg(windows)]
    {
        walk_window_uia_text_win(meta, policy, self_pid, options)
    }
    #[cfg(not(windows))]
    {
        let _ = options;
        Err(WindowReadError::Platform(
            "Windows UIAutomation chỉ hỗ trợ trên hệ điều hành Windows".to_string(),
        ))
    }
}

#[cfg(windows)]
fn read_hwnd_title_win(hwnd: windows::Win32::Foundation::HWND) -> String {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowTextLengthW, GetWindowTextW};
    // SAFETY: đọc độ dài và tiêu đề cửa sổ vào buffer UTF-16 có giới hạn kích thước.
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len as usize) + 2];
    let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..copied.max(0) as usize])
}

#[cfg(windows)]
fn read_window_metadata_win(
    target_hwnd: Option<u64>,
) -> Result<WindowTargetMetadata, WindowReadError> {
    use std::ffi::c_void;
    use windows::Win32::Foundation::{CloseHandle, HWND};
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
    };
    use windows::core::PWSTR;

    let hwnd: HWND = match target_hwnd {
        Some(0) | None => {
            // SAFETY: truy vấn HWND hiện hành chỉ-đọc.
            let fg = unsafe { GetForegroundWindow() };
            if fg.0.is_null() {
                return Err(WindowReadError::NoWindow);
            }
            fg
        }
        Some(raw) => {
            let h = HWND(raw as usize as *mut c_void);
            // SAFETY: kiểm trạng thái cửa sổ chỉ-đọc trước khi đụng bất kỳ API nào khác.
            if unsafe { !IsWindow(Some(h)).as_bool() } {
                return Err(WindowReadError::WindowNotFound(raw));
            }
            if unsafe { !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() } {
                return Err(WindowReadError::WindowMinimizedOrHidden(raw));
            }
            h
        }
    };

    let hwnd_u64 = hwnd.0 as usize as u64;
    let mut pid: u32 = 0;
    // SAFETY: con trỏ `pid` hợp lệ trên stack.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 {
        return Err(if target_hwnd.is_some() {
            WindowReadError::WindowNotFound(hwnd_u64)
        } else {
            WindowReadError::NoWindow
        });
    }

    let window_title = read_hwnd_title_win(hwnd);

    // Fail-closed: nếu không mở được tiến trình (PPL / Administrator) hoặc tiến trình elevated,
    // đánh dấu `elevated_or_inaccessible = true` để lớp 1 chặn ngay trước COM/UIA.
    // SAFETY: chỉ xin quyền tối thiểu PROCESS_QUERY_LIMITED_INFORMATION.
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return Ok(WindowTargetMetadata {
            hwnd: hwnd_u64,
            pid,
            process_name: String::new(),
            window_title,
            elevated_or_inaccessible: true,
        });
    };

    let elevated = is_process_handle_elevated_or_inaccessible(handle);
    if elevated {
        let _ = unsafe { CloseHandle(handle) };
        return Ok(WindowTargetMetadata {
            hwnd: hwnd_u64,
            pid,
            process_name: String::new(),
            window_title,
            elevated_or_inaccessible: true,
        });
    }

    let mut buf = vec![0u16; 512];
    let mut size = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
    };
    let _ = unsafe { CloseHandle(handle) };

    let process_name = if ok.is_ok() && size > 0 {
        let full = String::from_utf16_lossy(&buf[..size as usize]);
        super::policy::normalize_process_basename(&full)
    } else {
        String::new()
    };

    Ok(WindowTargetMetadata {
        hwnd: hwnd_u64,
        pid,
        process_name,
        window_title,
        elevated_or_inaccessible: false,
    })
}

#[cfg(windows)]
fn extract_safe_element_text_win(
    elem: &windows::Win32::UI::Accessibility::IUIAutomationElement,
    control_type: windows::Win32::UI::Accessibility::UIA_CONTROLTYPE_ID,
    max_text_chars: usize,
) -> Option<String> {
    use windows::Win32::UI::Accessibility::{
        IUIAutomationTextPattern, IUIAutomationValuePattern, UIA_ComboBoxControlTypeId,
        UIA_CustomControlTypeId, UIA_DocumentControlTypeId, UIA_EditControlTypeId,
        UIA_TextControlTypeId, UIA_TextPatternId, UIA_ValuePatternId,
    };

    let limit = max_text_chars.clamp(64, 16_384);

    // 1. `TextPattern` ưu tiên cho vùng soạn thảo văn bản (`Document`, `Edit`, `Custom` — vd. Win11 Notepad RichEditD2DPT).
    if control_type == UIA_DocumentControlTypeId
        || control_type == UIA_EditControlTypeId
        || control_type == UIA_CustomControlTypeId
    {
        // SAFETY: truy vấn pattern chỉ-đọc trên phần tử COM hợp lệ, giới hạn ký tự ở phía UIA.
        if let Ok(text_pattern) =
            unsafe { elem.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) }
        {
            if let Ok(range) = unsafe { text_pattern.DocumentRange() } {
                if let Ok(bstr) = unsafe { range.GetText(limit as i32) } {
                    let normalized = normalize_uia_text_line_endings(&bstr.to_string());
                    if !normalized.trim().is_empty() {
                        return Some(normalized);
                    }
                }
            }
        }
    }

    // 2. `ValuePattern` dự phòng cho ô nhập thường / combobox / text control không triển khai TextPattern.
    if control_type == UIA_EditControlTypeId
        || control_type == UIA_DocumentControlTypeId
        || control_type == UIA_ComboBoxControlTypeId
        || control_type == UIA_TextControlTypeId
        || control_type == UIA_CustomControlTypeId
    {
        // SAFETY: truy vấn ValuePattern chỉ-đọc trên phần tử không-phải-mật-khẩu đã kiểm lớp 2.
        if let Ok(val_pattern) =
            unsafe { elem.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) }
        {
            if let Ok(bstr) = unsafe { val_pattern.CurrentValue() } {
                let normalized = normalize_uia_text_line_endings(&bstr.to_string());
                let trimmed = normalized.trim();
                if !trimmed.is_empty() {
                    let bounded: String = normalized.chars().take(limit).collect();
                    return Some(bounded);
                }
            }
        }
    }

    None
}

#[cfg(windows)]
fn walk_window_uia_text_win(
    meta: &WindowTargetMetadata,
    policy: &PrivacyPolicy,
    self_pid: u32,
    options: &OnDemandUiaOptions,
) -> Result<CapturedWindowText, WindowReadError> {
    use super::UiElementNode;
    use std::collections::VecDeque;
    use std::ffi::c_void;
    use windows::Win32::Foundation::{HWND, RPC_E_CHANGED_MODE};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomation2, IUIAutomationElement,
        IUIAutomationTreeWalker, UIA_CONTROLTYPE_ID,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    use windows::core::Interface;

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: chỉ gọi CoUninitialize khi chính luồng này đã CoInitializeEx thành công.
                unsafe { CoUninitialize() };
            }
        }
    }

    let started_at = Instant::now();
    let hwnd = HWND(meta.hwnd as usize as *mut c_void);

    // SAFETY: quản lý vòng đời COM MTA bằng ComGuard RAII.
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let should_uninit = if hr.is_ok() {
        true
    } else if hr == RPC_E_CHANGED_MODE {
        false
    } else {
        return Err(WindowReadError::Platform(format!(
            "CoInitializeEx(MTA) thất bại: {hr:?}"
        )));
    };
    let _com_guard = ComGuard(should_uninit);

    // SAFETY: tạo đối tượng chuẩn hệ điều hành CUIAutomation chỉ-đọc.
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| WindowReadError::Platform(format!("CoCreateInstance thất bại: {e}")))?;

    if let Ok(auto2) = automation.cast::<IUIAutomation2>() {
        // SAFETY: đặt timeout kết nối + giao dịch chống treo khi ứng dụng đích đóng băng.
        let _ = unsafe { auto2.SetConnectionTimeout(UIA_CONNECTION_TIMEOUT_MS) };
        let _ = unsafe { auto2.SetTransactionTimeout(UIA_TRANSACTION_TIMEOUT_MS) };
    }

    // SAFETY: lấy phần tử gốc cửa sổ đích chỉ-đọc; nếu cửa sổ vừa đóng trả WindowNotFound.
    let Ok(root) = (unsafe { automation.ElementFromHandle(hwnd) }) else {
        return Err(WindowReadError::WindowNotFound(meta.hwnd));
    };
    // SAFETY: lấy ControlViewWalker chỉ-đọc.
    let walker: IUIAutomationTreeWalker = unsafe { automation.ControlViewWalker() }
        .map_err(|e| WindowReadError::Platform(format!("ControlViewWalker thất bại: {e}")))?;

    let mut budget = TraversalBudget::new(
        options.max_depth,
        options.max_nodes,
        options.max_visited_nodes,
        options.capture_budget,
        started_at,
    );
    let mut nodes: Vec<UiElementNode> = Vec::new();
    let mut uia_stats = UiaWalkStats::default();
    let mut queue: VecDeque<(IUIAutomationElement, usize)> = VecDeque::new();
    queue.push_back((root, 0));

    while let Some((elem, depth)) = queue.pop_front() {
        if !budget.try_visit(Instant::now()) {
            uia_stats.truncated_by_budget = true;
            break;
        }
        // SAFETY: getter Current* đều chỉ-đọc trên đối tượng COM hợp lệ.
        let is_password = unsafe { elem.CurrentIsPassword() }
            .map(|b| b.as_bool())
            .unwrap_or(true); // fail-closed: không đọc được thuộc tính mật khẩu thì coi là mật khẩu.
        if is_password {
            uia_stats.skipped_password_nodes += 1;
            continue;
        }

        let is_offscreen = unsafe { elem.CurrentIsOffscreen() }
            .map(|b| b.as_bool())
            .unwrap_or(false);

        if is_offscreen {
            uia_stats.skipped_offscreen_nodes += 1;
        } else {
            let name = unsafe { elem.CurrentName() }
                .map(|b| b.to_string())
                .unwrap_or_default();
            let automation_id = unsafe { elem.CurrentAutomationId() }
                .map(|b| b.to_string())
                .unwrap_or_default();
            let ct = unsafe { elem.CurrentControlType() }.unwrap_or(UIA_CONTROLTYPE_ID(0));
            let control_type = format!("{:?}", ct.0);

            let mut candidate = UiElementNode {
                name,
                value: None,
                is_password: false,
                is_offscreen: false,
                control_type,
                automation_id,
            };

            // Kiểm nhãn nhạy cảm lớp 2 TRƯỚC khi truy vấn TextPattern/ValuePattern qua COM.
            // Nếu node cha là vùng mật khẩu/nhãn nhạy cảm (vd. Group "Mã OTP"/"Mật khẩu"),
            // bỏ luôn cả cây con để ô nhập liệu bên trong không bị đọc nhầm.
            if let Some(reason) = super::policy::classify_sensitive_node(&candidate) {
                match reason {
                    super::policy::SensitiveNodeReason::Password => {
                        uia_stats.skipped_password_nodes += 1;
                        continue;
                    }
                    super::policy::SensitiveNodeReason::Offscreen => {
                        uia_stats.skipped_offscreen_nodes += 1;
                    }
                    super::policy::SensitiveNodeReason::SensitiveKeyword => {
                        uia_stats.skipped_sensitive_keyword_nodes += 1;
                        continue;
                    }
                }
            } else {
                candidate.value = extract_safe_element_text_win(&elem, ct, options.max_text_chars);
                let has_name = !candidate.name.trim().is_empty();
                let has_value = candidate
                    .value
                    .as_deref()
                    .is_some_and(|v| !v.trim().is_empty());
                if has_name || has_value {
                    nodes.push(candidate);
                    budget.record_kept();
                }
            }
        }

        if budget.can_enqueue_child(depth, queue.len(), Instant::now()) {
            if let Ok(mut child) = unsafe { walker.GetFirstChildElement(&elem) } {
                loop {
                    if !budget.can_enqueue_child(depth, queue.len(), Instant::now()) {
                        uia_stats.truncated_by_budget = true;
                        break;
                    }
                    queue.push_back((child.clone(), depth + 1));
                    if !budget.can_enqueue_child(depth, queue.len(), Instant::now()) {
                        uia_stats.truncated_by_budget = true;
                        break;
                    }
                    match unsafe { walker.GetNextSiblingElement(&child) } {
                        Ok(next) => child = next,
                        Err(_) => break,
                    }
                }
            }
        }
    }
    uia_stats.visited_nodes = budget.visited();

    // Tái kiểm TOCTOU ngay sau khi duyệt xong: nếu cửa sổ đổi PID hoặc chuyển sang tab nhạy cảm
    // (ngân hàng / ẩn danh / đăng nhập) giữa lúc đang duyệt UIA thì huỷ bỏ toàn bộ kết quả ngay lập tức.
    let mut pid_after: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid_after));
    }
    if pid_after != meta.pid {
        return Err(WindowReadError::Blocked {
            reason_code: "window_pid_changed",
        });
    }
    let title_after = read_hwnd_title_win(hwnd);
    if let Err(reason) =
        policy.check_window_allowed(pid_after, &meta.process_name, &title_after, self_pid)
    {
        return Err(WindowReadError::Blocked {
            reason_code: reason.code(),
        });
    }

    Ok(CapturedWindowText {
        hwnd: meta.hwnd,
        snapshot: RawUiSnapshot {
            pid: meta.pid,
            process_name: meta.process_name.clone(),
            window_title: title_after,
            nodes,
        },
        uia_stats,
    })
}
