//! Bộ nhớ thị giác offline U20 — thu thập văn bản UIA & lưu trữ mã hoá (`QD-OWNER-2026-12-02`).
//!
//! ## Các bất biến an ninh & quyền riêng tư bắt buộc (đã chốt ở `PLAN P5` / `C34`)
//! 1. **Chỉ văn bản UIA + siêu dữ liệu cửa sổ — KHÔNG lưu ảnh màn hình.**
//! 2. **Không dùng `passive/hook.rs` / `SetWindowsHookEx` / `WH_KEYBOARD_LL`.**
//! 3. **Hàng rào 4 lớp (`policy.rs`):** chặn cửa sổ nhạy cảm trước khi gọi UIA →
//!    bỏ qua node `is_password`/`is_offscreen`/ô nhạy cảm → tẩy bí mật & PII qua
//!    `SecretScrubber::scrub` → mã hoá AES-256-GCM (`v2:`) toàn bộ tiêu đề & nội dung.
//! 4. **Không có bảng `FTS5` plaintext trên đĩa** (`store.rs`): tìm kiếm chỉ giải mã
//!    trên RAM trong cửa sổ thời gian gần đây; thu hồi xoá byte-level (`PRAGMA secure_delete = ON`
//!    + `PRAGMA wal_checkpoint(TRUNCATE)`).
//! 5. **Mặc định TẮT:** PR 1 chỉ cung cấp lõi thu thập UIA, bộ lọc quyền riêng tư và
//!    tầng lưu trữ mã hoá; vòng nền thu thập chỉ bật ở PR 2 khi người dùng cấp phép rõ ràng
//!    qua `crate::consent`.

pub mod collector;
pub mod policy;
pub mod store;
pub mod uia_win;

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Mutex;

/// Mặc định giới hạn ký tự văn bản thu mỗi lần duyệt UIA.
pub const DEFAULT_MAX_TEXT_CHARS: usize = 2_048;
/// Mặc định TTL lưu giữ cuốn chiếu: 7 ngày (`7 * 86_400` giây).
pub const DEFAULT_TTL_SECS: i64 = 7 * 86_400;
/// Mặc định trần cứng số dòng lưu trữ: 20.000 bản ghi.
pub const DEFAULT_MAX_ROWS: i64 = 20_000;
/// Mặc định trần cứng dung lượng: 50 MiB.
pub const DEFAULT_MAX_BYTES: i64 = 50 * 1024 * 1024;

/// Một phần tử đọc được từ cây UIAutomation (chỉ-đọc, không chứa bitmap/ảnh).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiElementNode {
    pub name: String,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub is_password: bool,
    #[serde(default)]
    pub is_offscreen: bool,
    #[serde(default)]
    pub control_type: String,
    #[serde(default)]
    pub automation_id: String,
}

/// Ảnh chụp cấu trúc chữ UI thô của một cửa sổ trước khi qua bộ lọc quyền riêng tư.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawUiSnapshot {
    pub pid: u32,
    pub process_name: String,
    pub window_title: String,
    pub nodes: Vec<UiElementNode>,
}

/// Bản ghi đã qua đủ 4 lớp lọc & tẩy bí mật, sẵn sàng mã hoá xuống SQLite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SanitizedObservation {
    pub process_name: String,
    pub window_title: String,
    pub ui_text: String,
    pub content_hash: String,
}

/// Bản ghi đã giải mã trên RAM trả về khi truy vấn cục bộ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredObservation {
    pub id: i64,
    pub ts_unix: i64,
    pub process_name: String,
    pub window_title: String,
    pub ui_text: String,
    pub content_hash: String,
    pub byte_len: i64,
}

/// Thống kê dung lượng hiện dùng của bảng `visual_observations`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservationStats {
    pub rows: i64,
    pub total_bytes: i64,
    pub oldest_ts_unix: Option<i64>,
    pub newest_ts_unix: Option<i64>,
}

/// Kết quả dọn theo TTL và trần dung lượng FIFO.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PruneReport {
    pub expired_deleted: i64,
    pub quota_deleted: i64,
}

/// Kết quả xoá sạch toàn bộ lịch sử quan sát (dùng cho `consent:revoke` / `consent:purge`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurgeReport {
    pub deleted_rows: i64,
    pub wal_truncated: bool,
}

/// Giao diện trừu tượng lấy snapshot UI chỉ-đọc để chạy test đa nền tảng (Windows/Linux/macOS).
pub trait UiSnapshotProvider: Send + Sync {
    /// Trả `Ok(Some(snapshot))` nếu đọc được cửa sổ hiện hành không bị chặn;
    /// `Ok(None)` nếu không có cửa sổ hoặc cửa sổ bị chặn ngay ở lớp 1 trước khi gọi UIA.
    fn capture_foreground(
        &self,
        policy: &policy::PrivacyPolicy,
        self_pid: u32,
    ) -> Result<Option<RawUiSnapshot>, String>;
}

/// Provider giả dùng cho kiểm thử đa nền tảng (không cần màn hình/UIA thật).
pub struct MockUiSnapshotProvider {
    queue: Mutex<VecDeque<Result<Option<RawUiSnapshot>, String>>>,
    calls: std::sync::atomic::AtomicUsize,
}

impl MockUiSnapshotProvider {
    pub fn new(items: Vec<RawUiSnapshot>) -> Self {
        Self {
            queue: Mutex::new(items.into_iter().map(|s| Ok(Some(s))).collect()),
            calls: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    pub fn call_count(&self) -> usize {
        self.calls.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl UiSnapshotProvider for MockUiSnapshotProvider {
    fn capture_foreground(
        &self,
        policy: &policy::PrivacyPolicy,
        self_pid: u32,
    ) -> Result<Option<RawUiSnapshot>, String> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut guard = self
            .queue
            .lock()
            .map_err(|_| "mock snapshot queue mutex poisoned".to_string())?;
        let Some(next) = guard.pop_front() else {
            return Ok(None);
        };
        match next? {
            Some(snap) => {
                if policy
                    .check_window_allowed(
                        snap.pid,
                        &snap.process_name,
                        &snap.window_title,
                        self_pid,
                    )
                    .is_err()
                {
                    return Ok(None);
                }
                Ok(Some(snap))
            }
            None => Ok(None),
        }
    }
}
