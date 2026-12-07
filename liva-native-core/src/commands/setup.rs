//! Miền `setup:` — chuẩn bị model lần đầu, cho người dùng KHÔNG có Node/Rust/Git.
//!
//! Ba lệnh (đều đã khai báo trong `SETUP_COMMANDS`):
//!
//! - `setup:status` — thiếu gì, mất năng lực gì, còn bao nhiêu byte, danh sách
//!   profile từ manifest và dung lượng trống trên ổ đĩa. Rẻ, chỉ đọc đĩa.
//! - `setup:fetch`  — tải phần thiếu theo `profile` (đẩy tiến độ theo dòng như
//!   `chat:completion`), có kiểm chỗ trống ổ đĩa trước khi tải; gửi
//!   `{ "cancel": true }` để huỷ lượt đang tải mà vẫn giữ `.dangtai` nối tiếp.
//! - `setup:paths`  — trả đường dẫn thật của thư mục model, dữ liệu và cấu hình.

use crate::{AppState, setup};
use serde::Serialize;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::Notify;

static SETUP_CANCEL_GEN: AtomicU64 = AtomicU64::new(0);
static SETUP_CANCEL_NOTIFY: std::sync::LazyLock<Notify> = std::sync::LazyLock::new(Notify::new);

pub fn owns(command: &str) -> bool {
    command.starts_with("setup:")
}

/// Phát tín hiệu huỷ mọi lượt `setup:fetch` đang chạy (giữ nguyên `.dangtai` để nối lại).
pub fn request_cancel() -> u64 {
    let generation = SETUP_CANCEL_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    SETUP_CANCEL_NOTIFY.notify_waiters();
    generation
}

/// Danh sách profile hợp lệ lấy trực tiếp từ manifest (bỏ `"none"` — nhóm thay thế
/// không tải bởi setup). Luôn ưu tiên `"minimal"` trước rồi `"full"`.
pub fn manifest_profiles(m: &setup::Manifest) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    for f in &m.files {
        let p = f.profile.trim();
        if !p.is_empty() && p != "none" {
            seen.insert(p.to_string());
        }
    }
    let mut ordered = Vec::new();
    for preferred in ["minimal", "full"] {
        if seen.remove(preferred) {
            ordered.push(preferred.to_string());
        }
    }
    ordered.extend(seen);
    if ordered.is_empty() {
        ordered.push("minimal".to_string());
    }
    ordered
}

/// Profile hợp lệ; giá trị lạ rơi về `minimal` thay vì tải nhầm 5 GB.
fn doc_profile(payload: &Value) -> String {
    match payload.get("profile").and_then(|v| v.as_str()) {
        Some("full") => "full".to_string(),
        _ => "minimal".to_string(),
    }
}

/// Tóm tắt dung lượng từng profile tính trực tiếp từ manifest + trạng thái đĩa.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProfileSummary {
    pub id: String,
    pub total_bytes: u64,
    pub missing_bytes: u64,
    pub downloadable_files: usize,
    pub missing_downloadable_files: usize,
    pub manual_files: usize,
    pub blocking: bool,
}

pub fn build_profile_summaries(
    m: &setup::Manifest,
    llm_dir: &Path,
    res_root: &Path,
) -> Vec<ProfileSummary> {
    manifest_profiles(m)
        .into_iter()
        .map(|profile_id| {
            let files = setup::for_profile(m, &profile_id);
            let total_bytes: u64 = files
                .iter()
                .filter(|f| f.url.is_some())
                .map(|f| f.bytes)
                .sum();
            let downloadable_files = files.iter().filter(|f| f.url.is_some()).count();
            let manual_files = files.iter().filter(|f| f.url.is_none()).count();
            let st = setup::status(m, &profile_id, llm_dir, res_root);
            let missing_downloadable_files = st.missing.iter().filter(|f| f.downloadable).count();
            let missing_downloadable_bytes: u64 = st
                .missing
                .iter()
                .filter(|f| f.downloadable)
                .map(|f| f.bytes)
                .sum();
            ProfileSummary {
                id: profile_id,
                total_bytes,
                missing_bytes: missing_downloadable_bytes,
                downloadable_files,
                missing_downloadable_files,
                manual_files,
                blocking: st.blocking,
            }
        })
        .collect()
}

/// Kết quả kiểm chỗ trống trên ổ đĩa trước khi tải.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiskCheckReport {
    pub needed_llm_bytes: u64,
    pub needed_resource_bytes: u64,
    pub llm_free_bytes: Option<u64>,
    pub resource_free_bytes: Option<u64>,
    pub enough: bool,
    pub warning: Option<String>,
}

/// Tính số byte còn thiếu cần tải cho hai gốc ghi (trừ phần `.dangtai` đã có).
pub fn needed_download_bytes_split(
    m: &setup::Manifest,
    profile: &str,
    llm_dir: &Path,
    res_root: &Path,
    force: bool,
) -> (u64, u64) {
    let mut llm_bytes = 0u64;
    let mut res_bytes = 0u64;
    for f in setup::for_profile(m, profile) {
        if f.url.is_none() {
            continue;
        }
        let target = setup::target_path(f, llm_dir, res_root);
        let actual = std::fs::metadata(&target).ok().map(|md| md.len());
        let state = setup::file_state(actual, f);
        if !state.needs_download(force) {
            continue;
        }
        let part_len = std::fs::metadata(format!("{}.dangtai", target.display()))
            .ok()
            .map(|md| md.len())
            .unwrap_or(0);
        let remaining = f.bytes.saturating_sub(part_len);
        if f.llm {
            llm_bytes = llm_bytes.saturating_add(remaining);
        } else {
            res_bytes = res_bytes.saturating_add(remaining);
        }
    }
    (llm_bytes, res_bytes)
}

fn nearest_existing_dir(path: &Path) -> Option<std::path::PathBuf> {
    let mut cur = Some(path);
    while let Some(p) = cur {
        if p.exists() {
            return Some(p.to_path_buf());
        }
        cur = p.parent();
    }
    std::env::current_dir().ok()
}

#[cfg(windows)]
fn available_disk_bytes(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let dir = nearest_existing_dir(path)?;
    let wide: Vec<u16> = dir
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free_avail: u64 = 0;
    let mut total: u64 = 0;
    let mut total_free: u64 = 0;
    let ok =
        unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free_avail, &mut total, &mut total_free) };
    (ok != 0).then_some(free_avail)
}

#[cfg(unix)]
fn available_disk_bytes(path: &Path) -> Option<u64> {
    let dir = nearest_existing_dir(path)?;
    let out = std::process::Command::new("df")
        .args(["-kP"])
        .arg(&dir)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().nth(1)?;
    let cols: Vec<&str> = line.split_whitespace().collect();
    if cols.len() < 4 {
        return None;
    }
    let avail_kb: u64 = cols[3].parse().ok()?;
    Some(avail_kb.saturating_mul(1024))
}

#[cfg(not(any(windows, unix)))]
fn available_disk_bytes(_path: &Path) -> Option<u64> {
    None
}

fn same_disk_volume(a: &Path, b: &Path) -> bool {
    let (Some(da), Some(db)) = (nearest_existing_dir(a), nearest_existing_dir(b)) else {
        return true;
    };
    #[cfg(windows)]
    {
        use std::path::Component;
        let prefix = |p: &Path| {
            p.components()
                .find_map(|c| match c {
                    Component::Prefix(pre) => {
                        Some(pre.as_os_str().to_string_lossy().to_ascii_lowercase())
                    }
                    _ => None,
                })
                .unwrap_or_default()
        };
        prefix(&da) == prefix(&db)
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (std::fs::metadata(&da), std::fs::metadata(&db)) {
            (Ok(ma), Ok(mb)) => ma.dev() == mb.dev(),
            _ => true,
        }
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (da, db);
        true
    }
}

fn format_gb(bytes: u64) -> String {
    format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
}

/// Hàm thuần kiểm chỗ trống ổ đĩa (test được trên mọi nền tảng không phụ thuộc ổ thật).
pub fn evaluate_disk_space(
    needed_llm_bytes: u64,
    needed_resource_bytes: u64,
    llm_free_bytes: Option<u64>,
    resource_free_bytes: Option<u64>,
    same_volume: bool,
) -> DiskCheckReport {
    let mut enough = true;
    let mut warning = None;

    if same_volume {
        let total_needed = needed_llm_bytes.saturating_add(needed_resource_bytes);
        let free = llm_free_bytes.or(resource_free_bytes);
        if let Some(avail) = free
            && total_needed > avail
        {
            enough = false;
            warning = Some(format!(
                "Không đủ chỗ trống trên ổ đĩa: cần khoảng {}, hiện chỉ còn {} trống.",
                format_gb(total_needed),
                format_gb(avail)
            ));
        }
    } else {
        let mut errs = Vec::new();
        if let Some(avail) = llm_free_bytes
            && needed_llm_bytes > avail
        {
            enough = false;
            errs.push(format!(
                "ổ chứa model LLM cần {}, còn {}",
                format_gb(needed_llm_bytes),
                format_gb(avail)
            ));
        }
        if let Some(avail) = resource_free_bytes
            && needed_resource_bytes > avail
        {
            enough = false;
            errs.push(format!(
                "ổ dữ liệu ứng dụng cần {}, còn {}",
                format_gb(needed_resource_bytes),
                format_gb(avail)
            ));
        }
        if !errs.is_empty() {
            warning = Some(format!(
                "Không đủ chỗ trống trên ổ đĩa: {}.",
                errs.join("; ")
            ));
        }
    }

    DiskCheckReport {
        needed_llm_bytes,
        needed_resource_bytes,
        llm_free_bytes,
        resource_free_bytes,
        enough,
        warning,
    }
}

pub fn check_disk_space_for_profile(
    m: &setup::Manifest,
    profile: &str,
    llm_dir: &Path,
    res_root: &Path,
    force: bool,
) -> DiskCheckReport {
    let (needed_llm, needed_res) =
        needed_download_bytes_split(m, profile, llm_dir, res_root, force);
    let free_llm = available_disk_bytes(llm_dir);
    let free_res = available_disk_bytes(res_root);
    let same_vol = same_disk_volume(llm_dir, res_root);
    evaluate_disk_space(needed_llm, needed_res, free_llm, free_res, same_vol)
}

/// Chạy một tác vụ async với khả năng huỷ khi `SETUP_CANCEL_GEN` tăng lên.
async fn run_cancellable<T, F>(start_gen: u64, fut: F) -> Result<T, ()>
where
    F: std::future::Future<Output = T>,
{
    tokio::pin!(fut);
    loop {
        if SETUP_CANCEL_GEN.load(Ordering::SeqCst) != start_gen {
            return Err(());
        }
        let notified = SETUP_CANCEL_NOTIFY.notified();
        if SETUP_CANCEL_GEN.load(Ordering::SeqCst) != start_gen {
            return Err(());
        }
        tokio::select! {
            res = &mut fut => return Ok(res),
            _ = notified => {
                if SETUP_CANCEL_GEN.load(Ordering::SeqCst) != start_gen {
                    return Err(());
                }
            }
        }
    }
}

/// Hai gốc ghi: GGUF theo config (`ai.localModelsDir`), còn lại theo gốc tài nguyên.
fn goc_ghi() -> (std::path::PathBuf, std::path::PathBuf) {
    (crate::configured_models_dir(), crate::resource_write_root())
}

pub async fn handle(
    _state: Arc<AppState>,
    command: &str,
    payload: Value,
    tx: Option<tokio::sync::mpsc::Sender<String>>,
    req_id: Option<String>,
) -> Result<Value, String> {
    let verb = command.strip_prefix("setup:").unwrap_or(command);
    let profile = doc_profile(&payload);
    let (llm_dir, res_root) = goc_ghi();

    match verb {
        "status" => {
            let m = setup::load_manifest()?;
            let st = setup::status(&m, &profile, &llm_dir, &res_root);
            let profiles = build_profile_summaries(&m, &llm_dir, &res_root);
            let disk = check_disk_space_for_profile(&m, &profile, &llm_dir, &res_root, false);
            let mut val = serde_json::to_value(st).map_err(|e| e.to_string())?;
            if let Some(obj) = val.as_object_mut() {
                obj.insert(
                    "profiles".to_string(),
                    serde_json::to_value(profiles).map_err(|e| e.to_string())?,
                );
                obj.insert(
                    "disk".to_string(),
                    serde_json::to_value(disk).map_err(|e| e.to_string())?,
                );
            }
            Ok(val)
        }

        "fetch" => {
            if payload
                .get("cancel")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                request_cancel();
                return Ok(json!({
                    "cancelled": true,
                    "done": true,
                }));
            }

            let m = setup::load_manifest()?;
            let force = payload
                .get("force")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let ignore_disk_check = payload
                .get("ignoreDiskCheck")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);

            if !ignore_disk_check {
                let disk = check_disk_space_for_profile(&m, &profile, &llm_dir, &res_root, force);
                if !disk.enough {
                    return Err(disk.warning.unwrap_or_else(|| {
                        "Không đủ chỗ trống trên ổ đĩa để tải profile đã chọn.".to_string()
                    }));
                }
            }

            // Tiến độ đi qua `try_send`: KHÔNG chờ, nên vòng tải không bao giờ
            // bị người nhận chậm làm nghẽn. Rơi mất một khung tiến độ là vô hại;
            // khung cuối cùng của mỗi file luôn tới vì có mốc thời gian ép gửi.
            let mut lan_cuoi = std::time::Instant::now() - std::time::Duration::from_secs(1);
            let mut file_cuoi = String::new();
            let gui = |v: Value| {
                if let (Some(tx), Some(id)) = (tx.as_ref(), req_id.as_ref()) {
                    let khung = json!({ "id": id, "status": "ok", "data": v });
                    if let Ok(s) = serde_json::to_string(&khung) {
                        let _ = tx.try_send(s);
                    }
                }
            };

            let start_gen = SETUP_CANCEL_GEN.load(Ordering::SeqCst);
            let fetch_fut = setup::fetch_missing(
                &m,
                &profile,
                &llm_dir,
                &res_root,
                force,
                |p: setup::Progress| {
                    let doi_file = p.dest != file_cuoi;
                    if doi_file || lan_cuoi.elapsed() >= std::time::Duration::from_millis(300) {
                        lan_cuoi = std::time::Instant::now();
                        file_cuoi = p.dest.clone();
                        if let Ok(v) = serde_json::to_value(&p) {
                            gui(json!({ "progress": v, "done": false }));
                        }
                    }
                },
            );

            match run_cancellable(start_gen, fetch_fut).await {
                Ok(tt) => {
                    let st = setup::status(&m, &profile, &llm_dir, &res_root);
                    let ket = json!({
                        "profile": profile,
                        "cancelled": false,
                        "downloaded": tt.downloaded,
                        "failed": tt.failed,
                        "skippedManual": tt.skipped_manual,
                        "status": serde_json::to_value(&st).map_err(|e| e.to_string())?,
                        "done": true,
                    });
                    gui(ket.clone());
                    Ok(ket)
                }
                Err(()) => {
                    let st = setup::status(&m, &profile, &llm_dir, &res_root);
                    let ket = json!({
                        "profile": profile,
                        "cancelled": true,
                        "downloaded": Vec::<String>::new(),
                        "failed": Vec::<String>::new(),
                        "skippedManual": Vec::<String>::new(),
                        "status": serde_json::to_value(&st).map_err(|e| e.to_string())?,
                        "done": true,
                    });
                    gui(ket.clone());
                    Ok(ket)
                }
            }
        }

        // `paths` để hướng dẫn khắc phục sự cố nói được ĐÚNG thư mục trên máy
        // này, thay vì bắt người dùng đoán `%LOCALAPPDATA%` nghĩa là gì.
        "paths" => Ok(json!({
            "llmDir": llm_dir.display().to_string(),
            "resourceRoot": res_root.display().to_string(),
            "dataDir": crate::data_dir().display().to_string(),
            "configFile": crate::config_file_path().display().to_string(),
            "manifest": crate::resolve_resource_path(setup::MANIFEST_REL).display().to_string(),
        })),

        _ => Err(format!("Unknown setup command: {command}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nhan_dung_mien() {
        assert!(owns("setup:status"));
        assert!(owns("setup:fetch"));
        assert!(!owns("get_config"));
        assert!(!owns("chat:completion"));
    }

    /// Profile lạ phải rơi về `minimal`. Nếu không, một payload gõ sai sẽ khiến
    /// người dùng tải thêm vài GB tuỳ chọn mà không hề yêu cầu.
    #[test]
    fn profile_la_thi_ve_minimal() {
        assert_eq!(doc_profile(&json!({})), "minimal");
        assert_eq!(doc_profile(&json!({"profile": "full"})), "full");
        assert_eq!(doc_profile(&json!({"profile": "FULL"})), "minimal");
        assert_eq!(doc_profile(&json!({"profile": 7})), "minimal");
    }

    #[test]
    fn profile_summaries_lay_dung_tu_manifest_that() {
        let m = setup::load_manifest().expect("đọc manifest thật");
        let tmp = tempfile::tempdir().expect("tempdir");
        let llm_dir = tmp.path().join("llm");
        let res_root = tmp.path().join("res");

        let profiles = manifest_profiles(&m);
        assert_eq!(profiles, vec!["minimal".to_string(), "full".to_string()]);
        assert!(!profiles.iter().any(|p| p == "none"));

        let summaries = build_profile_summaries(&m, &llm_dir, &res_root);
        assert_eq!(summaries.len(), 2);

        let minimal = &summaries[0];
        let full = &summaries[1];
        assert_eq!(minimal.id, "minimal");
        assert_eq!(full.id, "full");

        let expected_minimal_bytes: u64 = setup::for_profile(&m, "minimal")
            .iter()
            .filter(|f| f.url.is_some())
            .map(|f| f.bytes)
            .sum();
        let expected_full_bytes: u64 = setup::for_profile(&m, "full")
            .iter()
            .filter(|f| f.url.is_some())
            .map(|f| f.bytes)
            .sum();

        assert_eq!(minimal.total_bytes, expected_minimal_bytes);
        assert_eq!(minimal.missing_bytes, expected_minimal_bytes);
        assert_eq!(full.total_bytes, expected_full_bytes);
        assert_eq!(full.missing_bytes, expected_full_bytes);
        assert!(full.total_bytes > minimal.total_bytes);
        assert!(full.downloadable_files > minimal.downloadable_files);
        assert!(full.manual_files > 0);
        assert!(minimal.blocking);
    }

    #[test]
    fn kiem_cho_trong_o_dia_chan_khi_thieu_va_cho_qua_khi_du() {
        // Cùng ổ: tổng 5 GB + 2 GB = 7 GB > 6 GB trống -> chặn
        let r1 = evaluate_disk_space(
            5 * 1024 * 1024 * 1024,
            2 * 1024 * 1024 * 1024,
            Some(6 * 1024 * 1024 * 1024),
            Some(6 * 1024 * 1024 * 1024),
            true,
        );
        assert!(!r1.enough);
        assert!(
            r1.warning
                .as_deref()
                .unwrap_or("")
                .contains("Không đủ chỗ trống")
        );

        // Cùng ổ: tổng 7 GB <= 10 GB trống -> đạt
        let r2 = evaluate_disk_space(
            5 * 1024 * 1024 * 1024,
            2 * 1024 * 1024 * 1024,
            Some(10 * 1024 * 1024 * 1024),
            Some(10 * 1024 * 1024 * 1024),
            true,
        );
        assert!(r2.enough);
        assert!(r2.warning.is_none());

        // Hai ổ riêng: LLM đủ (10 GB >= 5 GB), ổ dữ liệu thiếu (1 GB < 2 GB) -> chặn
        let r3 = evaluate_disk_space(
            5 * 1024 * 1024 * 1024,
            2 * 1024 * 1024 * 1024,
            Some(10 * 1024 * 1024 * 1024),
            Some(1024 * 1024 * 1024),
            false,
        );
        assert!(!r3.enough);
        assert!(r3.warning.as_deref().unwrap_or("").contains("ổ dữ liệu"));

        // Không đo được dung lượng trống -> không chặn oan
        let r4 = evaluate_disk_space(5 * 1024 * 1024 * 1024, 0, None, None, true);
        assert!(r4.enough);
    }

    #[tokio::test]
    async fn huy_tai_ngat_duoc_future_dang_chay() {
        let generation = SETUP_CANCEL_GEN.load(Ordering::SeqCst);
        let task =
            tokio::spawn(
                async move { run_cancellable(generation, std::future::pending::<()>()).await },
            );
        tokio::task::yield_now().await;
        request_cancel();
        let res = tokio::time::timeout(std::time::Duration::from_secs(2), task)
            .await
            .expect("không được treo quá 2s")
            .expect("task join");
        assert!(res.is_err(), "phải thoát nhánh bị huỷ (Err(()))");
    }

    /// K36 mục 3 (chỉ đo, không sửa thành phần profile): xác minh trên profile `minimal`,
    /// manifest chỉ gồm Nemotron (không có `stt-vi-hq` Parakeet).
    #[test]
    fn k36_minimal_khong_gom_parakeet_va_stt_co_du_nemotron() {
        let m = setup::load_manifest().expect("đọc manifest thật");
        let min_files = setup::for_profile(&m, "minimal");
        let has_nemotron = min_files
            .iter()
            .any(|f| f.group == "stt" && f.dest.contains("nemotron-asr"));
        let has_parakeet = min_files
            .iter()
            .any(|f| f.group == "stt-vi-hq" || f.dest.contains("parakeet_vi"));
        assert!(has_nemotron, "profile minimal phải có bộ file Nemotron");
        assert!(
            !has_parakeet,
            "profile minimal hiện không gồm stt-vi-hq (Parakeet thuộc profile full)"
        );

        let full_files = setup::for_profile(&m, "full");
        let full_has_parakeet = full_files.iter().any(|f| f.group == "stt-vi-hq");
        assert!(
            full_has_parakeet,
            "profile full phải có stt-vi-hq (Parakeet)"
        );
    }

    /// Thử tải thật profile `full` qua máy chủ HTTP loopback (SHA-256 thật) và dừng
    /// ngay sau file đầu tiên qua `request_cancel()` (K36 DONE WHEN, chạy sạch cả trên CI).
    #[tokio::test]
    async fn k36_full_profile_fetch_stops_cleanly_after_first_file() {
        use sha2::{Digest, Sha256};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let real_manifest = setup::load_manifest().expect("đọc manifest thật");
        let real_full = setup::for_profile(&real_manifest, "full");
        let real_dl: Vec<&setup::ModelFile> = real_full
            .iter()
            .copied()
            .filter(|f| f.url.is_some())
            .collect();
        assert_eq!(real_full.len(), 40);
        assert_eq!(real_dl.len(), 36);

        let body1 = b"k36-full-profile-file-1-payload".to_vec();
        let mut h1 = Sha256::new();
        h1.update(&body1);
        let sha1 = hex::encode(h1.finalize());

        let body2 = vec![b'B'; 64 * 1024];
        let mut h2 = Sha256::new();
        h2.update(&body2);
        let sha2 = hex::encode(h2.finalize());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");

        let b1 = body1.clone();
        let b2 = body2.clone();
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let b1 = b1.clone();
                let b2 = b2.clone();
                tokio::spawn(async move {
                    let mut req_buf = [0u8; 2048];
                    let n = sock.read(&mut req_buf).await.unwrap_or(0);
                    let req_str = String::from_utf8_lossy(&req_buf[..n]);
                    if req_str.contains("/file1") {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            b1.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(&b1).await;
                    } else {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            b2.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(&b2[..1024]).await;
                        let _ = sock.flush().await;
                        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                    }
                });
            }
        });

        let mut groups = std::collections::HashMap::new();
        groups.insert(
            "stt".to_string(),
            setup::Group {
                name: "STT".to_string(),
                required: true,
                broken: String::new(),
                note: String::new(),
            },
        );
        groups.insert(
            "stt-vi-hq".to_string(),
            setup::Group {
                name: "STT Parakeet".to_string(),
                required: false,
                broken: String::new(),
                note: String::new(),
            },
        );
        let synthetic_manifest = setup::Manifest {
            groups,
            files: vec![
                setup::ModelFile {
                    group: "stt-vi-hq".to_string(),
                    profile: "full".to_string(),
                    llm: false,
                    dest: "models/parakeet_vi_vocab.json".to_string(),
                    url: Some(format!("http://{addr}/file1")),
                    bytes: body1.len() as u64,
                    exact_size: true,
                    manual: None,
                    sha256: Some(sha1),
                },
                setup::ModelFile {
                    group: "stt-vi-hq".to_string(),
                    profile: "full".to_string(),
                    llm: false,
                    dest: "models/parakeet_vi.onnx".to_string(),
                    url: Some(format!("http://{addr}/file2")),
                    bytes: body2.len() as u64,
                    exact_size: true,
                    manual: None,
                    sha256: Some(sha2),
                },
            ],
        };

        let tmp = tempfile::tempdir().expect("tempdir");
        let llm_dir = tmp.path().join("llm");
        let res_root = tmp.path().join("res");

        // Đường production `setup::fetch_missing` vẫn PHẢI từ chối manifest loopback giả (K41 fail-closed).
        let prod_summary = setup::fetch_missing(
            &synthetic_manifest,
            "full",
            &llm_dir,
            &res_root,
            false,
            |_| {},
        )
        .await;
        assert_eq!(
            prod_summary.downloaded, 0,
            "production fetch_missing không được tải URL loopback ngoài EMBEDDED_MANIFEST"
        );
        assert_eq!(prod_summary.failed.len(), 2);

        let url1 = format!("http://{addr}/file1");
        let url2 = format!("http://{addr}/file2");
        let sha1_trust = synthetic_manifest.files[0].sha256.clone().unwrap();
        let sha2_trust = synthetic_manifest.files[1].sha256.clone().unwrap();

        let start_gen = SETUP_CANCEL_GEN.load(Ordering::SeqCst);
        let first_done = Arc::new(std::sync::Mutex::new(None::<String>));
        let first_done_ref = Arc::clone(&first_done);
        let fetch_fut = setup::fetch_missing_for_test_with_trust(
            &synthetic_manifest,
            "full",
            &llm_dir,
            &res_root,
            false,
            move |dest| match dest {
                "models/parakeet_vi_vocab.json" => {
                    Ok(crate::artifact_trust::EmbeddedDownloadSpec {
                        url: url1.clone(),
                        sha256: sha1_trust.clone(),
                    })
                }
                "models/parakeet_vi.onnx" => Ok(crate::artifact_trust::EmbeddedDownloadSpec {
                    url: url2.clone(),
                    sha256: sha2_trust.clone(),
                }),
                other => Err(format!("dest lạ ngoài manifest test: {other}")),
            },
            move |p: setup::Progress| {
                if p.index == 1 && p.total > 0 && p.downloaded >= p.total {
                    *first_done_ref.lock().unwrap() = Some(p.dest.clone());
                }
                if p.index >= 2 {
                    request_cancel();
                }
            },
        );

        let cancelled = run_cancellable(start_gen, fetch_fut).await.is_err();
        server.abort();

        assert!(cancelled, "phải huỷ sạch ngay khi bước sang file thứ 2");
        assert_eq!(
            first_done.lock().unwrap().as_deref(),
            Some("models/parakeet_vi_vocab.json")
        );
        assert!(
            res_root.join("models/parakeet_vi_vocab.json").is_file(),
            "file #1 phải đã ghi xong và khớp SHA-256"
        );
        assert!(
            !res_root.join("models/parakeet_vi.onnx").exists(),
            "file #2 chưa được đổi tên hoàn tất vì đã dừng sau file #1"
        );
    }
}
