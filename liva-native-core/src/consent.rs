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
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::{Notify, broadcast};

const CONSENT_FILE_NAME: &str = "consent.json";

/// Sự kiện phát ra mỗi khi trạng thái ghi thực tế / tạm dừng / đồng ý thay đổi,
/// giúp shell Tauri đẩy `consent:changed` tức thời tới widget & dashboard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureStateEvent {
    pub granted: bool,
    pub active: bool,
    #[serde(rename = "pausedReason")]
    pub paused_reason: Option<String>,
}

/// Kết quả ghi đĩa khi thu hồi đồng ý: thu hồi luôn có hiệu lực fail-closed trong RAM
/// ngay cả khi tệp đĩa chỉ-đọc hoặc gặp lỗi I/O.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevokeDiskResult {
    pub state: ObservationConsent,
    pub disk_persisted: bool,
    pub disk_error: Option<String>,
}

/// Trạng thái runtime cho cổng đồng ý & bộ thu thập U20.
/// Tách thành struct tiêm được (`Arc<ConsentRuntimeState>`) để test chạy song song
/// hoàn toàn cách ly, không đụng biến toàn cục giữa các test.
pub struct ConsentRuntimeState {
    epoch: AtomicU64,
    capture_active: AtomicBool,
    paused_game_mode: AtomicBool,
    /// Chốt thu hồi fail-closed trong RAM: bật `true` NGAY trước mọi I/O đĩa khi
    /// `revoke*` được gọi và chỉ tắt về `false` sau khi `grant*` ghi đĩa thành công.
    revoked_in_ram: AtomicBool,
    state_tx: broadcast::Sender<CaptureStateEvent>,
    wakeup: Notify,
}

impl ConsentRuntimeState {
    pub fn new() -> Self {
        let (state_tx, _) = broadcast::channel(32);
        Self {
            epoch: AtomicU64::new(0),
            capture_active: AtomicBool::new(false),
            paused_game_mode: AtomicBool::new(false),
            revoked_in_ram: AtomicBool::new(false),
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
    pub fn mark_revoked_in_ram(&self) {
        self.revoked_in_ram.store(true, Ordering::Release);
        self.capture_active.store(false, Ordering::Release);
        self.paused_game_mode.store(false, Ordering::Release);
        self.bump_epoch();
        self.emit_state(false, false, false);
    }

    /// Chỉ gọi SAU KHI `grant` ghi tệp `consent.json` thành công xuống đĩa.
    pub fn clear_revoked_and_wake(&self) {
        self.revoked_in_ram.store(false, Ordering::Release);
        self.bump_epoch();
        self.wakeup.notify_one();
    }

    pub fn emit_state(&self, granted: bool, active: bool, paused_game_mode: bool) {
        let paused_reason = if granted && paused_game_mode {
            Some("game_mode".to_string())
        } else {
            None
        };
        let _ = self.state_tx.send(CaptureStateEvent {
            granted,
            active,
            paused_reason,
        });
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

/// Đường dẫn `consent.json` dùng duy nhất [`crate::paths::data_dir()`] theo từng người dùng.
///
/// Tuyệt đối không tự dò `..` hay `../..` theo thư mục làm việc hiện hành để tránh bị tệp đặt
/// sẵn ở thư mục cha tác động.
pub fn consent_file_path() -> PathBuf {
    crate::paths::data_dir().join(CONSENT_FILE_NAME)
}

fn now_unix() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

/// Đọc trạng thái từ một file cụ thể. **Fail-closed**: mọi lỗi → `Default` (chưa
/// đồng ý). Tách khỏi [`load`] để test được mà không đụng đường dẫn thật.
pub fn load_from(path: &Path) -> ObservationConsent {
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

/// Đọc trạng thái đồng ý hiện tại (fail-closed, tính cả chốt thu hồi trong RAM).
pub fn load() -> ObservationConsent {
    load_effective_from(&consent_file_path(), &global_runtime())
}

/// Đọc thế hệ đồng ý hiện tại để phát hiện thay đổi giữa chu kỳ thu thập.
pub fn consent_epoch() -> u64 {
    global_runtime().epoch()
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
    let granted = load_effective_from(&consent_file_path(), &rt).is_capture_allowed();
    rt.update_capture_flags(granted, active, paused);
}

/// Cập nhật trạng thái tạm dừng do game mode / máy bận.
pub fn set_paused_game_mode(paused: bool) {
    let rt = global_runtime();
    let active = rt.capture_active_flag();
    let granted = load_effective_from(&consent_file_path(), &rt).is_capture_allowed();
    rt.update_capture_flags(granted, active, paused);
}

/// Có đang tạm dừng thu thập vì game mode / máy bận không.
pub fn is_paused_game_mode() -> bool {
    global_runtime().is_paused_game_mode()
}

/// Bật quan sát thụ động tại đường dẫn chỉ định với trạng thái runtime tiêm vào.
pub fn grant_at_with_runtime(
    path: &Path,
    runtime: &ConsentRuntimeState,
) -> Result<ObservationConsent, String> {
    let state = ObservationConsent {
        granted: true,
        updated_at_unix: now_unix(),
    };
    save_to(path, &state)?;
    runtime.clear_revoked_and_wake();
    Ok(state)
}

/// Bật quan sát thụ động tại đường dẫn chỉ định (dùng trạng thái runtime toàn cục).
pub fn grant_at(path: &Path) -> Result<ObservationConsent, String> {
    grant_at_with_runtime(path, &global_runtime())
}

/// Thu hồi đồng ý fail-closed tại đường dẫn chỉ định với trạng thái runtime tiêm vào:
/// đặt chốt thu hồi trong RAM + hạ `active`/`paused` + tăng epoch **TRƯỚC** khi ghi đĩa,
/// nên dù tệp đĩa chỉ-đọc hay lỗi I/O thì mọi chu kỳ collector kế tiếp vẫn bị chặn tuyệt đối.
pub fn revoke_at_with_runtime(path: &Path, runtime: &ConsentRuntimeState) -> RevokeDiskResult {
    runtime.mark_revoked_in_ram();
    let state = ObservationConsent {
        granted: false,
        updated_at_unix: now_unix(),
    };
    let disk_res = save_to(path, &state);
    runtime.bump_epoch();
    match disk_res {
        Ok(()) => RevokeDiskResult {
            state,
            disk_persisted: true,
            disk_error: None,
        },
        Err(err) => RevokeDiskResult {
            state,
            disk_persisted: false,
            disk_error: Some(err),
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

/// Bật quan sát thụ động và ghi bền vững. Trả trạng thái mới.
pub fn grant() -> Result<ObservationConsent, String> {
    let state = grant_at(&consent_file_path())?;
    tracing::info!("[Consent] quan sát thụ động ĐƯỢC BẬT bởi người dùng");
    Ok(state)
}

/// Thu hồi đồng ý và ghi bền vững (fail-closed trong RAM ngay cả khi lỗi đĩa).
pub fn revoke() -> Result<ObservationConsent, String> {
    let state = revoke_at(&consent_file_path())?;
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

/// Collector có đang THẬT SỰ chạy không (fail-closed theo `paths::data_dir()/consent.json`).
pub fn is_capture_active() -> bool {
    is_capture_active_for(&consent_file_path())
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
    fn consent_file_path_dung_duy_nhat_paths_data_dir() {
        assert_eq!(
            consent_file_path(),
            crate::paths::data_dir().join(CONSENT_FILE_NAME)
        );
    }
}
