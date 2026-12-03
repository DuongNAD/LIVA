//! Bộ đọc cây UIAutomation chỉ-đọc trên Windows (`IUIAutomation` / `CUIAutomation8`).
//!
//! - Khởi tạo COM trên chế độ MTA (`COINIT_MULTITHREADED`) với `SetConnectionTimeout(150 ms)`
//!   (khi có `IUIAutomation2`) để không bao giờ treo nếu ứng dụng đích đóng băng.
//! - **Tuyệt đối không dùng bất kỳ global hook nào (`SetWindowsHookEx`, `WH_KEYBOARD_LL`)**
//!   và **không chụp ảnh màn hình**.
//! - Kiểm tra lớp 1 (`PrivacyPolicy::check_window_allowed`) **trước** khi gọi
//!   `ElementFromHandle`, nên cửa sổ nhạy cảm (`1password.exe`, `"InPrivate"`, ...) có
//!   `0` lời gọi UIA.
//! - Giới hạn cứng mỗi lần duyệt: `MAX_UIA_DEPTH = 6`, `MAX_UIA_NODES = 128`.

use super::policy::PrivacyPolicy;
use super::{RawUiSnapshot, UiSnapshotProvider};

pub const MAX_UIA_DEPTH: usize = 6;
pub const MAX_UIA_NODES: usize = 128;
pub const UIA_CONNECTION_TIMEOUT_MS: u32 = 150;

/// Provider UIAutomation thật trên Windows (chỉ-đọc, không hook, không chụp ảnh).
#[derive(Debug, Clone, Copy)]
pub struct WinUiaSnapshotProvider {
    pub max_depth: usize,
    pub max_nodes: usize,
}

impl Default for WinUiaSnapshotProvider {
    fn default() -> Self {
        Self {
            max_depth: MAX_UIA_DEPTH,
            max_nodes: MAX_UIA_NODES,
        }
    }
}

impl UiSnapshotProvider for WinUiaSnapshotProvider {
    fn capture_foreground(
        &self,
        policy: &PrivacyPolicy,
        self_pid: u32,
    ) -> Result<Option<RawUiSnapshot>, String> {
        capture_foreground_impl(policy, self_pid, self.max_depth, self.max_nodes)
    }
}

#[cfg(not(windows))]
fn capture_foreground_impl(
    _policy: &PrivacyPolicy,
    _self_pid: u32,
    _max_depth: usize,
    _max_nodes: usize,
) -> Result<Option<RawUiSnapshot>, String> {
    Err("Windows UIAutomation chỉ hỗ trợ trên hệ điều hành Windows".to_string())
}

#[cfg(windows)]
fn capture_foreground_impl(
    policy: &PrivacyPolicy,
    self_pid: u32,
    max_depth: usize,
    max_nodes: usize,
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

    let process_name = if pid != 0 {
        // SAFETY: chỉ xin quyền PROCESS_QUERY_LIMITED_INFORMATION để đọc tên ảnh .exe.
        match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
            Ok(handle) => {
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
                if ok.is_ok() {
                    let full = String::from_utf16_lossy(&buf[..size as usize]);
                    super::policy::normalize_process_basename(&full)
                } else {
                    String::new()
                }
            }
            Err(_) => String::new(),
        }
    } else {
        String::new()
    };

    // 2. Hàng rào lớp 1 TRƯỚC khi khởi tạo UIA: cửa sổ nhạy cảm có 0 lời gọi COM/UIA.
    if policy
        .check_window_allowed(pid, &process_name, &window_title, self_pid)
        .is_err()
    {
        return Ok(None);
    }

    // 3. Khởi tạo COM MTA + IUIAutomation với timeout 150 ms.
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
        // SAFETY: đặt timeout kết nối 150 ms để chống treo khi app đích không phản hồi.
        let _ = unsafe { auto2.SetConnectionTimeout(UIA_CONNECTION_TIMEOUT_MS) };
    }

    // SAFETY: lấy phần tử gốc của cửa sổ hiện hành; nếu cửa sổ vừa đóng thì trả Ok(None).
    let Ok(root) = (unsafe { automation.ElementFromHandle(hwnd) }) else {
        return Ok(None);
    };
    // SAFETY: lấy ControlViewWalker chỉ-đọc.
    let walker: IUIAutomationTreeWalker = unsafe { automation.ControlViewWalker() }
        .map_err(|e| format!("ControlViewWalker thất bại: {e}"))?;

    // 4. Duyệt BFS giới hạn (max_depth, max_nodes), tuyệt đối bỏ qua is_password & is_offscreen.
    let mut nodes: Vec<UiElementNode> = Vec::new();
    let mut queue: VecDeque<(IUIAutomationElement, usize)> = VecDeque::new();
    queue.push_back((root, 0));

    while let Some((elem, depth)) = queue.pop_front() {
        if nodes.len() >= max_nodes {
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
            }
        }

        if depth < max_depth && nodes.len() < max_nodes {
            if let Ok(mut child) = unsafe { walker.GetFirstChildElement(&elem) } {
                let mut siblings_seen = 0usize;
                loop {
                    queue.push_back((child.clone(), depth + 1));
                    siblings_seen += 1;
                    if siblings_seen >= max_nodes {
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
