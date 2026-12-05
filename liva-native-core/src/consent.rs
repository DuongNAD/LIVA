//! Cổng đồng ý cho quan sát thụ động (U20, bước 1).
//!
//! ## Vì sao module này ra đời TRƯỚC phần thu thập
//!
//! Nghiệm thu U20 (`docs/99-luu-tru/bao-cao-lich-su/05-nang-cap-toan-dien.md`) đặt một thứ tự
//! **bắt buộc**: *"Cổng đồng ý và công tắc tắt phải tồn tại và hoạt động trước
//! khi viết dòng code thu thập đầu tiên."* Đây là module đó. **Chưa có một dòng
//! thu thập nào** trong repo, và cổng này tồn tại để khi có, nó không thể chạy
//! nếu người dùng chưa bật.
//!
//! Bối cảnh: "bộ nhớ thị giác" là ý tưởng đã bị công chúng ném đá khi một hãng
//! lớn làm — lý do là dữ liệu rời khỏi máy. LIVA offline trả lời được lời chê
//! đó, nhưng chỉ khi quyền kiểm soát nằm trong tay người dùng một cách **kiểm
//! chứng được**, không phải một lời hứa trong tài liệu.
//!
//! ## Hai nguyên tắc, cả hai đều có test khoá
//!
//! 1. **Fail-closed.** Thiếu file, file hỏng, JSON sai khuôn, thiếu trường —
//!    MỌI trường hợp không chắc chắn đều quy về **CHƯA đồng ý**. Cùng tinh thần
//!    với allow-list Telegram (`telegram.rs`): khi không rõ, từ chối. Một cổng
//!    riêng tư "mở khi nghi ngờ" thì không phải là cổng.
//! 2. **Thu hồi tức thì.** Nguồn sự thật là file trên đĩa, đọc lại mỗi lần hỏi.
//!    Không cache ẩn ⇒ người dùng bấm "tắt" là có hiệu lực ngay, không chờ khởi
//!    động lại. Khi có collector chạy ở hot path và cần cache, việc **vô hiệu
//!    cache khi thu hồi** là hợp đồng bắt buộc của nó — ghi lại ở đây để không ai
//!    quên.
//!
//! ## Cố ý KHÔNG dùng lại `passive/hook.rs`
//!
//! `passive/` là keylogger toàn hệ thống (WH_KEYBOARD_LL), nằm sau
//! `#[cfg(feature = "experimental")]` và **không được bật lại** — anti-cheat coi
//! hook bàn phím là gian lận và ban phần cứng. Cổng này áp cho collector TƯƠNG
//! LAI qua OS Accessibility / UIAutomation (đọc tên cửa sổ / tiến trình / cấu
//! trúc text UI, **không** chặn phím). Hai thứ độc lập hoàn toàn.

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::{Notify, broadcast};

const CONSENT_FILE_NAME: &str = "consent.json";

/// Thông điệp cảnh báo rõ ràng cho người dùng khi thu hồi không ghi được cả xuống tệp,
/// tệp đánh dấu lẫn bảng dự phòng DB (chỉ giữ chốt fail-closed trong phiên hiện tại).
pub const UNPERSISTED_REVOKE_WARNING: &str = "Thu hồi này chưa lưu được, sẽ mất khi khởi động lại";

/// Đường dẫn `consent.json` được ghim MỘT LẦN duy nhất lúc boot (cùng gốc với SQLite DB),
/// không bao giờ nhảy thư mục khi CWD hay biến môi trường đổi giữa phiên.
static PINNED_CONSENT_PATH: OnceLock<PathBuf> = OnceLock::new();

/// Đường dẫn tệp đánh dấu thu hồi chờ ghi đè lại khi khởi động (khi `consent.json` chỉ-đọc).
pub fn pending_revoke_marker_path(consent_path: &Path) -> PathBuf {
    let parent = consent_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let fname = consent_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(CONSENT_FILE_NAME);
    parent.join(format!(".{fname}.revoked.pending"))
}

/// Kiểm tra có dấu hiệu thu hồi chờ đồng bộ xuống đĩa (vẫn còn hiệu lực qua lần khởi động lại).
pub fn has_pending_revoke(consent_path: &Path) -> bool {
    pending_revoke_marker_path(consent_path).is_file()
}

/// Đọc thông báo cảnh báo đĩa nếu thu hồi chưa ghi đè được `consent.json`.
pub fn pending_disk_warning(consent_path: &Path) -> Option<String> {
    let marker = pending_revoke_marker_path(consent_path);
    if !marker.is_file() {
        return None;
    }
    let detail = std::fs::read_to_string(&marker).unwrap_or_default();
    let trimmed = detail.trim();
    if trimmed.is_empty() {
        Some("Không ghi đè được tệp consent.json (chỉ-đọc); đã khoá thu hồi an toàn và sẽ tự thử lại khi khởi động.".to_string())
    } else {
        Some(trimmed.to_string())
    }
}

/// Sự kiện phát ra mỗi khi trạng thái ghi thực tế / tạm dừng / đồng ý thay đổi,
/// giúp shell Tauri đẩy `consent:changed` tức thời tới widget & dashboard theo thứ tự FIFO duy nhất.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureStateEvent {
    #[serde(rename = "stateSeq")]
    pub state_seq: u64,
    pub granted: bool,
    pub active: bool,
    #[serde(rename = "pausedReason")]
    pub paused_reason: Option<String>,
    #[serde(rename = "diskWarning")]
    pub disk_warning: Option<String>,
}

/// Kết quả ghi đĩa khi thu hồi đồng ý: thu hồi luôn có hiệu lực fail-closed trong RAM
/// ngay cả khi tệp đĩa chỉ-đọc hoặc gặp lỗi I/O.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevokeDiskResult {
    pub state: ObservationConsent,
    pub state_seq: u64,
    pub disk_persisted: bool,
    pub marker_persisted: bool,
    pub db_backup_persisted: bool,
    pub disk_error: Option<String>,
}

/// Trạng thái runtime cho cổng đồng ý & bộ thu thập U20.
/// Tách thành struct tiêm được (`Arc<ConsentRuntimeState>`) để test chạy song song
/// hoàn toàn cách ly, không đụng biến toàn cục giữa các test.
pub struct ConsentRuntimeState {
    epoch: AtomicU64,
    /// Số thứ tự đơn điệu cho mọi thay đổi trạng thái consent (`stateSeq >= 1`), dùng chung
    /// giữa sự kiện `consent:changed` (kể cả nhánh `Lagged`) và phản hồi IPC `consent:*`
    /// để UI loại bỏ mọi gói cũ đến muộn (hợp đồng D40 <-> U20-FU).
    state_seq: AtomicU64,
    capture_active: AtomicBool,
    paused_game_mode: AtomicBool,
    /// Chốt thu hồi fail-closed trong RAM: bật `true` NGAY trước mọi I/O đĩa khi
    /// `revoke*` được gọi và chỉ tắt về `false` sau khi `grant*` ghi đĩa thành công.
    revoked_in_ram: AtomicBool,
    /// Cảnh báo lỗi lưu đĩa gần nhất giữ trong RAM (đảm bảo UI vẫn thấy cảnh báo kể cả khi
    /// tệp đánh dấu trên đĩa cũng không ghi được).
    disk_warning: RwLock<Option<String>>,
    state_tx: broadcast::Sender<CaptureStateEvent>,
    wakeup: Notify,
}

impl ConsentRuntimeState {
    pub fn new() -> Self {
        let (state_tx, _) = broadcast::channel(32);
        Self {
            epoch: AtomicU64::new(0),
            state_seq: AtomicU64::new(1),
            capture_active: AtomicBool::new(false),
            paused_game_mode: AtomicBool::new(false),
            revoked_in_ram: AtomicBool::new(false),
            disk_warning: RwLock::new(None),
            state_tx,
            wakeup: Notify::new(),
        }
    }

    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    pub fn bump_epoch(&self) -> u64 {
        self.epoch.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn state_seq(&self) -> u64 {
        self.state_seq.load(Ordering::Acquire)
    }

    pub fn next_state_seq(&self) -> u64 {
        self.state_seq.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn disk_warning(&self) -> Option<String> {
        self.disk_warning.read().ok().and_then(|g| g.clone())
    }

    pub fn set_disk_warning(&self, warning: Option<String>) {
        if let Ok(mut guard) = self.disk_warning.write() {
            *guard = warning;
        }
    }

    pub fn is_revoked_in_ram(&self) -> bool {
        self.revoked_in_ram.load(Ordering::Acquire)
    }

    pub fn is_paused_game_mode(&self) -> bool {
        self.paused_game_mode.load(Ordering::Acquire)
    }

    pub fn capture_active_flag(&self) -> bool {
        self.capture_active.load(Ordering::Acquire)
    }

    /// Cập nhật cờ `(active, paused_game_mode)` và chỉ phát sự kiện `CaptureStateEvent`
    /// khi trạng thái thực sự đổi (tránh spam kênh broadcast ở mỗi tick).
    pub fn update_capture_flags(&self, granted: bool, active: bool, paused_game_mode: bool) {
        let prev_active = self.capture_active.swap(active, Ordering::AcqRel);
        let prev_paused = self
            .paused_game_mode
            .swap(paused_game_mode, Ordering::AcqRel);
        if prev_active != active || prev_paused != paused_game_mode {
            self.emit_state(granted, active, paused_game_mode);
        }
    }

    /// Bật chốt thu hồi fail-closed trong RAM, hạ cờ active/paused và tăng epoch NGAY LẬP TỨC.
    /// Trả về đúng `state_seq` của sự kiện thu hồi vừa phát.
    pub fn mark_revoked_in_ram(&self) -> u64 {
        self.revoked_in_ram.store(true, Ordering::Release);
        self.capture_active.store(false, Ordering::Release);
        self.paused_game_mode.store(false, Ordering::Release);
        self.bump_epoch();
        self.emit_state_with_warning(false, false, false, self.disk_warning())
    }

    /// Chỉ gọi SAU KHI `grant` ghi tệp `consent.json` thành công xuống đĩa.
    /// Phát trạng thái `(granted=true, active, paused)` trên kênh FIFO TRƯỚC khi đánh thức collector
    /// để sự kiện `active: true` kế tiếp từ collector luôn đứng SAU (không thể bị đè ngược).
    /// Trả về đúng `state_seq` của sự kiện grant vừa phát.
    pub fn clear_revoked_and_wake(&self) -> u64 {
        self.revoked_in_ram.store(false, Ordering::Release);
        self.set_disk_warning(None);
        self.bump_epoch();
        let seq = self.emit_state_with_warning(
            true,
            self.capture_active_flag(),
            self.is_paused_game_mode(),
            None,
        );
        self.wakeup.notify_one();
        seq
    }

    pub fn emit_state(&self, granted: bool, active: bool, paused_game_mode: bool) -> u64 {
        self.emit_state_with_warning(granted, active, paused_game_mode, self.disk_warning())
    }

    pub fn emit_state_with_warning(
        &self,
        granted: bool,
        active: bool,
        paused_game_mode: bool,
        disk_warning: Option<String>,
    ) -> u64 {
        self.set_disk_warning(disk_warning.clone());
        let state_seq = self.next_state_seq();
        let paused_reason = if granted && paused_game_mode {
            Some("game_mode".to_string())
        } else {
            None
        };
        let _ = self.state_tx.send(CaptureStateEvent {
            state_seq,
            granted,
            active,
            paused_reason,
            disk_warning,
        });
        state_seq
    }

    pub fn subscribe_capture_state(&self) -> broadcast::Receiver<CaptureStateEvent> {
        self.state_tx.subscribe()
    }

    pub fn wakeup_notified(&self) -> tokio::sync::futures::Notified<'_> {
        self.wakeup.notified()
    }
}

impl Default for ConsentRuntimeState {
    fn default() -> Self {
        Self::new()
    }
}

static GLOBAL_RUNTIME: OnceLock<Arc<ConsentRuntimeState>> = OnceLock::new();

/// Trạng thái runtime dùng chung cho tiến trình thật.
pub fn global_runtime() -> Arc<ConsentRuntimeState> {
    Arc::clone(GLOBAL_RUNTIME.get_or_init(|| Arc::new(ConsentRuntimeState::new())))
}

/// Đăng ký nhận thông báo mọi chuyển đổi trạng thái ghi thực tế (`active`/`pausedReason`)
/// để vỏ Tauri phát `consent:changed` ngay khi collector bắt đầu/dừng/tạm dừng ghi.
pub fn subscribe_capture_state() -> broadcast::Receiver<CaptureStateEvent> {
    global_runtime().subscribe_capture_state()
}

/// Trạng thái đồng ý, đúng như ghi trên đĩa.
///
/// `updated_at_unix` giữ thời điểm QUYẾT ĐỊNH gần nhất (dù bật hay tắt) để về
/// sau audit được và để có thể yêu cầu tái xác nhận sau một khoảng thời gian.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ObservationConsent {
    /// Người dùng đã cho phép quan sát thụ động chưa.
    ///
    /// `#[derive(Default)]` cho `bool` là `false` — và đó chính là **điểm
    /// fail-closed gốc**: kể cả khi file hoàn toàn vắng mặt, `load_from` trả
    /// `Default` nên hệ thống bắt đầu ở trạng thái KHÔNG được ghi. Nếu có ngày
    /// đổi trường này sang một kiểu mà `Default` không phải "chưa đồng ý", phải
    /// viết `impl Default` tay lại cho đúng — mặc định an toàn là bất biến của
    /// module này.
    pub granted: bool,
    /// Epoch giây của lần đổi trạng thái gần nhất; `None` khi chưa từng quyết định.
    #[serde(default)]
    pub updated_at_unix: Option<u64>,
}

impl ObservationConsent {
    /// Collector TƯƠNG LAI phải hỏi đúng hàm này trước mỗi lần ghi.
    ///
    /// Đặt tên dài, tường minh có chủ đích: một `if consent.granted` trần dễ bị
    /// đọc lướt qua, còn `is_capture_allowed()` buộc người đọc thấy rõ đây là
    /// một cổng quyền riêng tư.
    pub fn is_capture_allowed(&self) -> bool {
        self.granted
    }
}

/// Kiểm tra đường dẫn tuyệt đối sạch (không rỗng, tuyệt đối, tuyệt đối không chứa `..`).
fn is_clean_absolute_path(p: &Path) -> bool {
    !p.as_os_str().is_empty()
        && p.is_absolute()
        && !p.components().any(|c| c == std::path::Component::ParentDir)
}

/// Suy ra đường dẫn tuyệt đối cho `consent.json` gắn chặt vào cùng gốc thư mục với SQLite DB.
///
/// - Chỉ chấp nhận đường dẫn DB **tuyệt đối sạch** (`is_absolute()` và không chứa `..`):
///   tuyệt đối KHÔNG gọi `current_dir().join(db_path)` để `crate::data_dir()` (vốn dò `""`/`..`/`../..`)
///   không bao giờ biến thành đường dẫn trỏ ngược ra thư mục cha hoặc `./data/consent.json` (U20-FU).
/// - Nếu DB nằm ở `<data_root>/agents/liva_core/<file>.sqlite`, `consent.json` nằm ở `<data_root>/consent.json`.
/// - Nếu người dùng chỉ định `LIVA_DB_PATH` tuyệt đối sạch ở thư mục riêng, `consent.json` đặt ngay cạnh DB (`<db_dir>/consent.json`).
/// - Mọi đường dẫn tương đối hoặc chứa `..` đều trả `None` để `pin_consent_file_path_at_boot` rơi sang
///   thư mục người dùng tuyệt đối hoặc fail-closed (`None`).
pub fn derive_consent_path_from_db(db_path: &Path) -> Option<PathBuf> {
    if !is_clean_absolute_path(db_path) {
        return None;
    }
    let db_dir = db_path.parent()?;
    let consent_dir = if db_dir.file_name().and_then(|n| n.to_str()) == Some("liva_core")
        && db_dir
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            == Some("agents")
    {
        db_dir.parent().and_then(|p| p.parent())?
    } else {
        db_dir
    };
    if !is_clean_absolute_path(consent_dir) {
        return None;
    }
    Some(consent_dir.join(CONSENT_FILE_NAME))
}

/// Hàm thuần xác định vị trí tuyệt đối của `consent.json` theo thư mục dữ liệu từng người dùng.
///
/// Tuyệt đối KHÔNG gọi `paths::data_dir()` (vốn dò `""`, `".."`, `"../.."` theo CWD) và **bỏ hẳn
/// fallback tương đối `data/consent.json`** (U20-FU): nếu mọi biến môi trường đều trống, tương đối
/// hoặc chứa `..` thì trả `None` (fail-closed, không tự đọc từ CWD).
pub fn resolve_consent_file_path(
    user_home: Option<&Path>,
    xdg_data_home: Option<&Path>,
    unix_home: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(home) = user_home.filter(|p| is_clean_absolute_path(p)) {
        return Some(home.join("data").join(CONSENT_FILE_NAME));
    }
    if let Some(xdg) = xdg_data_home.filter(|p| is_clean_absolute_path(p)) {
        return Some(
            xdg.join(crate::paths::APP_DATA_DIR_NAME)
                .join("data")
                .join(CONSENT_FILE_NAME),
        );
    }
    if let Some(home) = unix_home.filter(|p| is_clean_absolute_path(p)) {
        return Some(
            home.join(".local")
                .join("share")
                .join(crate::paths::APP_DATA_DIR_NAME)
                .join("data")
                .join(CONSENT_FILE_NAME),
        );
    }
    None
}

/// Ghim đường dẫn `consent.json` MỘT LẦN lúc boot (cùng gốc với DB nếu chạy DB trên đĩa,
/// hoặc theo thư mục dữ liệu người dùng nếu chạy in-memory). Không bao giờ đổi lại khi CWD đổi.
pub fn pin_consent_file_path_at_boot(db_path: &Path, in_memory: bool) -> Option<PathBuf> {
    if let Some(existing) = PINNED_CONSENT_PATH.get() {
        return Some(existing.clone());
    }
    let resolved = if !in_memory {
        derive_consent_path_from_db(db_path)
    } else {
        None
    }
    .or_else(resolve_consent_file_path_from_env);

    if let Some(ref p) = resolved {
        let _ = PINNED_CONSENT_PATH.set(p.clone());
    }
    PINNED_CONSENT_PATH.get().cloned().or(resolved)
}

fn resolve_consent_file_path_from_env() -> Option<PathBuf> {
    let user_home = crate::paths::user_home_dir();
    let xdg_data_home = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let unix_home = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    resolve_consent_file_path(
        user_home.as_deref(),
        xdg_data_home.as_deref(),
        unix_home.as_deref(),
    )
}

/// Đường dẫn `consent.json` tuyệt đối đã ghim lúc boot (hoặc suy từ thư mục người dùng).
/// Trả `None` (fail-closed) nếu không xác định được thư mục tuyệt đối nào — không bao giờ rơi về `./data/consent.json`.
pub fn consent_file_path() -> Option<PathBuf> {
    PINNED_CONSENT_PATH
        .get()
        .cloned()
        .or_else(resolve_consent_file_path_from_env)
}

fn now_unix() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

/// Đọc trạng thái từ một file cụ thể. **Fail-closed**: mọi lỗi hoặc sự hiện diện của tệp đánh dấu
/// thu hồi chờ đồng bộ (`.consent.json.revoked.pending`) → `Default` (chưa đồng ý).
pub fn load_from(path: &Path) -> ObservationConsent {
    if has_pending_revoke(path) {
        return ObservationConsent::default();
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return ObservationConsent::default();
    };
    // JSON hỏng, thiếu trường, sai kiểu — đều quy về chưa đồng ý. KHÔNG được
    // "granted một phần" hay lấy giá trị đoán được: nghi ngờ thì đóng.
    serde_json::from_str(&text).unwrap_or_default()
}

/// Đọc trạng thái hiệu lực có tính cả chốt thu hồi fail-closed trong RAM.
pub fn load_effective_from(path: &Path, runtime: &ConsentRuntimeState) -> ObservationConsent {
    let mut state = load_from(path);
    if runtime.is_revoked_in_ram() {
        state.granted = false;
    }
    state
}

/// Kiểm tra có được phép thu thập ở thời điểm hiện tại hay không (kết hợp chốt RAM + đĩa).
pub fn is_effectively_allowed_for_with_runtime(path: &Path, runtime: &ConsentRuntimeState) -> bool {
    !runtime.is_revoked_in_ram() && load_from(path).is_capture_allowed()
}

/// Ghi trạng thái ra một file cụ thể theo kiểu nguyên tử (ghi tệp tạm cùng thư mục → `sync_all` →
/// đổi tên nguyên tử thay thế tệp đích), tạo thư mục cha nếu cần.
pub fn save_to(path: &Path, state: &ObservationConsent) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("không tạo được thư mục {}: {e}", parent.display()))?;
    let text = serde_json::to_string_pretty(state)
        .map_err(|e| format!("không tuần tự hoá được trạng thái đồng ý: {e}"))?;

    let tmp_name = format!(
        ".{}.{}.{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("consent.json"),
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    );
    let tmp_path = parent.join(tmp_name);

    {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
            .map_err(|e| format!("không tạo được tệp tạm {}: {e}", tmp_path.display()))?;
        if let Err(e) = f.write_all(text.as_bytes()).and_then(|()| f.sync_all()) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(format!(
                "không ghi được tệp tạm {}: {e}",
                tmp_path.display()
            ));
        }
    }

    if let Err(e) = atomic_replace_file(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("không ghi nguyên tử được {}: {e}", path.display()));
    }
    Ok(())
}

#[cfg(not(windows))]
fn atomic_replace_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    // Trên Unix nếu tệp đích là chỉ-đọc do người dùng chủ động khoá quyền ghi tệp (0444),
    // vẫn kiểm tra metadata readonly để giữ tính nhất quán với kiểm thử tệp chỉ-đọc.
    if let Ok(meta) = std::fs::metadata(dst)
        && meta.permissions().readonly()
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "tệp đích đang ở chế độ chỉ-đọc",
        ));
    }
    std::fs::rename(src, dst)
}

#[cfg(windows)]
fn atomic_replace_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };

    if let Ok(meta) = std::fs::metadata(dst)
        && meta.permissions().readonly()
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "tệp đích đang ở chế độ chỉ-đọc",
        ));
    }

    let src_wide: Vec<u16> = src
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let dst_wide: Vec<u16> = dst
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: cả hai con trỏ đều là chuỗi UTF-16 kết thúc bằng NUL hợp lệ trên stack/heap.
    let ok = unsafe {
        MoveFileExW(
            src_wide.as_ptr(),
            dst_wide.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Đọc trạng thái đồng ý hiện tại (fail-closed, tính cả chốt thu hồi trong RAM và khi không có đường dẫn tuyệt đối).
pub fn load() -> ObservationConsent {
    let Some(path) = consent_file_path() else {
        return ObservationConsent::default();
    };
    load_effective_from(&path, &global_runtime())
}

/// Đọc thế hệ đồng ý hiện tại để phát hiện thay đổi giữa chu kỳ thu thập.
pub fn consent_epoch() -> u64 {
    global_runtime().epoch()
}

/// Đọc số thứ tự trạng thái đơn điệu (`stateSeq`) của runtime toàn cục.
pub fn state_seq() -> u64 {
    global_runtime().state_seq()
}

/// Tăng thế hệ đồng ý và trả về giá trị mới.
pub fn bump_epoch() -> u64 {
    global_runtime().bump_epoch()
}

/// Cập nhật trạng thái đang ghi thực tế của luồng collector (chỉ module
/// `visual_memory::collector` gọi; mặc định luôn `false`).
pub fn set_capture_active(active: bool) {
    let rt = global_runtime();
    let paused = rt.is_paused_game_mode();
    let granted = consent_file_path()
        .map(|p| load_effective_from(&p, &rt).is_capture_allowed())
        .unwrap_or(false);
    rt.update_capture_flags(granted, active, paused);
}

/// Cập nhật trạng thái tạm dừng do game mode / máy bận.
pub fn set_paused_game_mode(paused: bool) {
    let rt = global_runtime();
    let active = rt.capture_active_flag();
    let granted = consent_file_path()
        .map(|p| load_effective_from(&p, &rt).is_capture_allowed())
        .unwrap_or(false);
    rt.update_capture_flags(granted, active, paused);
}

/// Có đang tạm dừng thu thập vì game mode / máy bận không.
pub fn is_paused_game_mode() -> bool {
    global_runtime().is_paused_game_mode()
}

/// Bật quan sát thụ động tại đường dẫn chỉ định và trả kèm đúng `state_seq` của sự kiện grant.
pub fn grant_at_with_runtime_seq(
    path: &Path,
    runtime: &ConsentRuntimeState,
) -> Result<(ObservationConsent, u64), String> {
    let state = ObservationConsent {
        granted: true,
        updated_at_unix: now_unix(),
    };
    save_to(path, &state)?;
    let _ = std::fs::remove_file(pending_revoke_marker_path(path));
    let seq = runtime.clear_revoked_and_wake();
    Ok((state, seq))
}

/// Bật quan sát thụ động tại đường dẫn chỉ định với trạng thái runtime tiêm vào.
pub fn grant_at_with_runtime(
    path: &Path,
    runtime: &ConsentRuntimeState,
) -> Result<ObservationConsent, String> {
    grant_at_with_runtime_seq(path, runtime).map(|(state, _)| state)
}

/// Bật quan sát thụ động tại đường dẫn chỉ định (dùng trạng thái runtime toàn cục).
pub fn grant_at(path: &Path) -> Result<ObservationConsent, String> {
    grant_at_with_runtime(path, &global_runtime())
}

fn persist_pending_revoke_marker(consent_path: &Path, reason: &str) -> Result<(), String> {
    let marker = pending_revoke_marker_path(consent_path);
    if let Some(parent) = marker.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| {
            format!(
                "không tạo được thư mục cho tệp đánh dấu {}: {e}",
                marker.display()
            )
        })?;
    }
    let body = format!(
        "Đã tắt quan sát và xoá dữ liệu, nhưng không ghi đè được {}: {reason}",
        consent_path.display()
    );
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&marker)
        .map_err(|e| format!("không mở được tệp đánh dấu {}: {e}", marker.display()))?;
    f.write_all(body.as_bytes())
        .and_then(|()| f.sync_all())
        .map_err(|e| format!("không ghi được tệp đánh dấu {}: {e}", marker.display()))
}

/// Thử ghi đè lại `consent.json` khi khởi động nếu còn dấu hiệu thu hồi chờ đồng bộ từ phiên trước
/// (chỉ kiểm tệp đánh dấu trên đĩa). Dùng [`reconcile_pending_revoke_with_db`] khi có DB để kiểm
/// cả bảng dự phòng SQLite `visual_consent_guard`.
pub fn reconcile_pending_revoke_at(path: &Path, runtime: &ConsentRuntimeState) -> Option<String> {
    if !has_pending_revoke(path) {
        return None;
    }
    reconcile_pending_revoke_inner(path, runtime, None)
}

/// Đồng bộ lại thu hồi tồn đọng lúc khởi động bằng cả tệp đánh dấu lẫn bảng dự phòng SQLite
/// `visual_consent_guard`. Nếu bất kỳ nguồn nào báo còn thu hồi tồn đọng: khoá RAM fail-closed
/// NGAY LẬP TỨC, thử ghi lại `consent.json`, và chỉ xoá dấu vết khi ghi thành công.
pub fn reconcile_pending_revoke_with_db(
    path: Option<&Path>,
    runtime: &ConsentRuntimeState,
    db: &crate::db::DatabasePool,
) -> Option<String> {
    let db_reason = db
        .writer
        .get()
        .ok()
        .and_then(|conn| crate::visual_memory::store::read_db_pending_revoke(&conn).ok())
        .flatten();
    let marker_pending = path.is_some_and(has_pending_revoke);

    if !marker_pending && db_reason.is_none() {
        return None;
    }
    let Some(p) = path else {
        runtime.mark_revoked_in_ram();
        let warning = db_reason.unwrap_or_else(|| UNPERSISTED_REVOKE_WARNING.to_string());
        runtime.emit_state_with_warning(false, false, false, Some(warning.clone()));
        return Some(warning);
    };
    reconcile_pending_revoke_inner(p, runtime, Some(db))
}

fn reconcile_pending_revoke_inner(
    path: &Path,
    runtime: &ConsentRuntimeState,
    db: Option<&crate::db::DatabasePool>,
) -> Option<String> {
    runtime.mark_revoked_in_ram();
    let state = ObservationConsent {
        granted: false,
        updated_at_unix: now_unix(),
    };
    match save_to(path, &state) {
        Ok(()) => {
            let _ = std::fs::remove_file(pending_revoke_marker_path(path));
            if let Some(pool) = db
                && let Ok(conn) = pool.writer.get()
            {
                let _ = crate::visual_memory::store::clear_db_pending_revoke(&conn);
            }
            runtime.emit_state_with_warning(false, false, false, None);
            tracing::info!(
                "[Consent] đã tự đồng bộ lại thu hồi tồn đọng xuống {}",
                path.display()
            );
            None
        }
        Err(err) => {
            let marker_ok = persist_pending_revoke_marker(path, &err).is_ok();
            let db_has_backup = db
                .and_then(|pool| pool.writer.get().ok())
                .and_then(|conn| crate::visual_memory::store::read_db_pending_revoke(&conn).ok())
                .flatten()
                .is_some();
            let warning = if marker_ok {
                pending_disk_warning(path).unwrap_or(err)
            } else if db_has_backup {
                format!(
                    "Không ghi được {} và tệp đánh dấu (chỉ-đọc), nhưng đã giữ chốt thu hồi an toàn trong cơ sở dữ liệu cục bộ: {err}",
                    path.display()
                )
            } else {
                format!("{UNPERSISTED_REVOKE_WARNING} ({err})")
            };
            runtime.emit_state_with_warning(false, false, false, Some(warning.clone()));
            tracing::warn!(
                "[Consent] thu hồi tồn đọng vẫn chưa ghi được xuống {} khi khởi động (tiếp tục khoá fail-closed): {warning}",
                path.display()
            );
            Some(warning)
        }
    }
}

/// Thu hồi đồng ý fail-closed tại đường dẫn chỉ định với trạng thái runtime tiêm vào:
/// đặt chốt thu hồi trong RAM + hạ `active`/`paused` + tăng epoch **TRƯỚC** khi ghi đĩa,
/// đồng thời ghi tệp đánh dấu `.consent.json.revoked.pending` nếu tệp chính bị chỉ-đọc.
/// Nếu cả tệp chính lẫn tệp đánh dấu đều lỗi, cảnh báo rõ `UNPERSISTED_REVOKE_WARNING`
/// (cho phép tầng lệnh lưu tiếp vào bảng dự phòng DB `visual_consent_guard`).
pub fn revoke_at_with_runtime(path: &Path, runtime: &ConsentRuntimeState) -> RevokeDiskResult {
    let base_seq = runtime.mark_revoked_in_ram();
    let state = ObservationConsent {
        granted: false,
        updated_at_unix: now_unix(),
    };
    let disk_res = save_to(path, &state);
    runtime.bump_epoch();
    match disk_res {
        Ok(()) => {
            let _ = std::fs::remove_file(pending_revoke_marker_path(path));
            runtime.set_disk_warning(None);
            RevokeDiskResult {
                state,
                state_seq: base_seq,
                disk_persisted: true,
                marker_persisted: false,
                db_backup_persisted: false,
                disk_error: None,
            }
        }
        Err(err) => match persist_pending_revoke_marker(path, &err) {
            Ok(()) => {
                let warning = pending_disk_warning(path).unwrap_or_else(|| err.clone());
                let warn_seq =
                    runtime.emit_state_with_warning(false, false, false, Some(warning.clone()));
                RevokeDiskResult {
                    state,
                    state_seq: warn_seq,
                    disk_persisted: false,
                    marker_persisted: true,
                    db_backup_persisted: false,
                    disk_error: Some(warning),
                }
            }
            Err(marker_err) => {
                let warning = format!(
                    "{UNPERSISTED_REVOKE_WARNING} (lỗi ghi tệp: {err}; lỗi ghi dấu hiệu: {marker_err})"
                );
                let warn_seq =
                    runtime.emit_state_with_warning(false, false, false, Some(warning.clone()));
                RevokeDiskResult {
                    state,
                    state_seq: warn_seq,
                    disk_persisted: false,
                    marker_persisted: false,
                    db_backup_persisted: false,
                    disk_error: Some(warning),
                }
            }
        },
    }
}

/// Thu hồi đồng ý tại đường dẫn chỉ định (trả `Err` nếu ghi đĩa lỗi nhưng đã khoá RAM fail-closed).
pub fn revoke_at(path: &Path) -> Result<ObservationConsent, String> {
    let res = revoke_at_with_runtime(path, &global_runtime());
    if let Some(err) = res.disk_error {
        return Err(err);
    }
    Ok(res.state)
}

/// Bật quan sát thụ động và ghi bền vững, trả kèm đúng `state_seq` của sự kiện grant vừa phát.
pub fn grant_with_seq() -> Result<(ObservationConsent, u64), String> {
    let path = consent_file_path().ok_or_else(|| {
        "Không xác định được đường dẫn tuyệt đối cho consent.json (từ chối dùng đường dẫn tương đối)"
            .to_string()
    })?;
    let (state, seq) = grant_at_with_runtime_seq(&path, &global_runtime())?;
    tracing::info!("[Consent] quan sát thụ động ĐƯỢC BẬT bởi người dùng");
    Ok((state, seq))
}

/// Bật quan sát thụ động và ghi bền vững. Trả trạng thái mới.
pub fn grant() -> Result<ObservationConsent, String> {
    grant_with_seq().map(|(state, _)| state)
}

/// Thu hồi đồng ý và ghi bền vững (fail-closed trong RAM ngay cả khi lỗi đĩa hoặc thiếu đường dẫn).
pub fn revoke() -> Result<ObservationConsent, String> {
    let Some(path) = consent_file_path() else {
        let rt = global_runtime();
        rt.mark_revoked_in_ram();
        rt.emit_state_with_warning(
            false,
            false,
            false,
            Some(UNPERSISTED_REVOKE_WARNING.to_string()),
        );
        return Err(UNPERSISTED_REVOKE_WARNING.to_string());
    };
    let state = revoke_at(&path)?;
    tracing::info!("[Consent] quan sát thụ động BỊ TẮT bởi người dùng");
    Ok(state)
}

/// Collector có đang THẬT SỰ chạy cho file đồng ý chỉ định và runtime tiêm vào hay không
/// (fail-closed: nếu đã thu hồi trong RAM hoặc file trên đĩa không cho phép thì luôn trả `false`).
pub fn is_capture_active_for_with_runtime(path: &Path, runtime: &ConsentRuntimeState) -> bool {
    runtime.capture_active_flag() && is_effectively_allowed_for_with_runtime(path, runtime)
}

/// Collector có đang THẬT SỰ chạy cho file đồng ý chỉ định hay không (fail-closed).
pub fn is_capture_active_for(path: &Path) -> bool {
    is_capture_active_for_with_runtime(path, &global_runtime())
}

/// Collector có đang THẬT SỰ chạy không (fail-closed theo đường dẫn consent đã ghim lúc boot).
pub fn is_capture_active() -> bool {
    consent_file_path()
        .map(|p| is_capture_active_for(&p))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(ten: &str) -> PathBuf {
        std::env::temp_dir().join(format!("liva_consent_{ten}.json"))
    }

    #[test]
    fn mac_dinh_la_chua_dong_y() {
        // Điểm fail-closed gốc: không có gì được cấu hình = không được ghi.
        assert!(!ObservationConsent::default().is_capture_allowed());
    }

    #[test]
    fn thieu_file_thi_fail_closed() {
        let p = tmp("khong_ton_tai");
        let _ = std::fs::remove_file(&p);
        assert!(
            !load_from(&p).is_capture_allowed(),
            "thiếu file phải quy về CHƯA đồng ý, không được mở cổng"
        );
    }

    #[test]
    fn json_hong_thi_fail_closed() {
        let p = tmp("json_hong");
        std::fs::write(&p, "{ granted: đây không phải json").unwrap();
        assert!(
            !load_from(&p).is_capture_allowed(),
            "JSON hỏng phải quy về CHƯA đồng ý"
        );
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn json_thieu_truong_updated_van_doc_duoc() {
        // Chỉ có `granted`, thiếu `updated_at_unix` — không được coi là hỏng.
        let p = tmp("thieu_truong");
        std::fs::write(&p, r#"{"granted":true}"#).unwrap();
        let s = load_from(&p);
        assert!(s.is_capture_allowed());
        assert_eq!(s.updated_at_unix, None);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn ghi_roi_doc_lai_giu_nguyen_trang_thai() {
        let p = tmp("roundtrip");
        let goc = ObservationConsent {
            granted: true,
            updated_at_unix: Some(1_700_000_000),
        };
        save_to(&p, &goc).unwrap();
        assert_eq!(load_from(&p), goc);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn thu_hoi_ghi_de_thanh_chua_dong_y() {
        // Bật rồi tắt: file phải phản ánh trạng thái TẮT ngay, không giữ giá trị cũ.
        let p = tmp("thu_hoi");
        save_to(
            &p,
            &ObservationConsent {
                granted: true,
                updated_at_unix: Some(1),
            },
        )
        .unwrap();
        assert!(load_from(&p).is_capture_allowed());

        save_to(
            &p,
            &ObservationConsent {
                granted: false,
                updated_at_unix: Some(2),
            },
        )
        .unwrap();
        assert!(
            !load_from(&p).is_capture_allowed(),
            "thu hồi phải có hiệu lực ngay ở lần đọc kế tiếp"
        );
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn chua_co_collector_nen_khong_bao_gio_dang_ghi() {
        // Trung thực: đã cho phép KHÁC với đang ghi. Chưa có collector thì
        // "đang ghi" phải là false, kể cả khi đã bật cổng.
        assert!(!is_capture_active());
    }

    #[test]
    fn consent_file_path_dung_duy_nhat_thu_muc_tuyet_doi_khong_fallback_tuong_doi() {
        let base = std::env::temp_dir().join("liva_u20_fu_path_unit");
        let user_home = base.join("liva_user_home");
        assert_eq!(
            resolve_consent_file_path(Some(&user_home), None, None),
            Some(user_home.join("data").join(CONSENT_FILE_NAME))
        );
        let xdg = base.join("xdg_data");
        assert_eq!(
            resolve_consent_file_path(None, Some(&xdg), None),
            Some(
                xdg.join(crate::paths::APP_DATA_DIR_NAME)
                    .join("data")
                    .join(CONSENT_FILE_NAME)
            )
        );
        let unix_home = base.join("alice");
        assert_eq!(
            resolve_consent_file_path(None, None, Some(&unix_home)),
            Some(
                unix_home
                    .join(".local")
                    .join("share")
                    .join(crate::paths::APP_DATA_DIR_NAME)
                    .join("data")
                    .join(CONSENT_FILE_NAME)
            )
        );
        // U20-FU: bỏ hoàn toàn fallback tương đối `./data/consent.json` khi thiếu gốc tuyệt đối.
        assert_eq!(resolve_consent_file_path(None, None, None), None);
        assert_eq!(
            resolve_consent_file_path(Some(Path::new("relative_dir")), None, None),
            None
        );

        // Suy từ đường dẫn DB chuẩn `<data_root>/agents/liva_core/structured_memory.sqlite` -> `<data_root>/consent.json`.
        let db_std = base
            .join("data")
            .join("agents")
            .join("liva_core")
            .join("structured_memory.sqlite");
        assert_eq!(
            derive_consent_path_from_db(&db_std),
            Some(base.join("data").join(CONSENT_FILE_NAME))
        );
        // Suy từ LIVA_DB_PATH tuỳ chỉnh -> đặt ngay cạnh DB.
        let db_custom = base.join("custom_profile").join("memory.sqlite");
        assert_eq!(
            derive_consent_path_from_db(&db_custom),
            Some(base.join("custom_profile").join(CONSENT_FILE_NAME))
        );
        // Từ chối đường dẫn DB tương đối hoặc chứa `..` (chặn hồi quy `paths::data_dir()` dò `../..`).
        assert_eq!(
            derive_consent_path_from_db(Path::new(
                "data/agents/liva_core/structured_memory.sqlite"
            )),
            None
        );
        assert_eq!(
            derive_consent_path_from_db(Path::new(
                "../../data/agents/liva_core/structured_memory.sqlite"
            )),
            None
        );
        assert_eq!(
            derive_consent_path_from_db(
                &base
                    .join("parent")
                    .join("sub")
                    .join("..")
                    .join("..")
                    .join("data")
                    .join("agents")
                    .join("liva_core")
                    .join("structured_memory.sqlite")
            ),
            None
        );
        assert_eq!(
            resolve_consent_file_path(Some(&base.join("a").join("..").join("b")), None, None),
            None
        );

        // Đường dẫn thật (nếu xác định được) phải tuyệt đối và không chứa `..`.
        if let Some(p) = consent_file_path() {
            assert!(p.is_absolute(), "consent_file_path phải tuyệt đối: {p:?}");
            assert!(
                !p.components().any(|c| c == std::path::Component::ParentDir),
                "consent_file_path không được chứa '..': {p:?}"
            );
        }
    }
}
