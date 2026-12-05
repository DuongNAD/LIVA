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
use super::{RawUiSnapshot, UiSnapshotProvider};
use std::time::{Duration, Instant};

pub const MAX_UIA_DEPTH: usize = 6;
pub const MAX_UIA_NODES: usize = 128;
pub const MAX_VISITED_UIA_NODES: usize = 256;
pub const UIA_CONNECTION_TIMEOUT_MS: u32 = 150;
pub const UIA_TRANSACTION_TIMEOUT_MS: u32 = 200;
pub const UIA_CAPTURE_BUDGET_MS: u64 = 250;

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
