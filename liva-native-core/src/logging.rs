//! Log cục bộ ghi ra file xoay vòng (R6-5).
//!
//! - Thư mục: `<data_dir>/logs` (dựng qua `paths`), không phụ thuộc working dir.
//! - Giới hạn: mỗi file tối đa [`MAX_LOG_FILE_BYTES`], giữ tối đa
//!   [`MAX_LOG_FILES`] file (`liva.log` là file hiện tại, `liva.1.log` … cũ dần).
//! - Mặc định chỉ mức `info` trở lên (xem `tracing_env_filter`). Code trong crate
//!   không được `info!`/`warn!` nội dung hội thoại hay khoá.
//! - KHÔNG có đường nào tự gửi log ra ngoài: module này chỉ dùng `std::fs`.
//!   Người dùng tự lấy file qua lệnh `diagnostics:log_info` (chỉ cửa sổ dashboard).
//!
//! Tự viết writer (không thêm `tracing-appender`) vì cần giới hạn theo số file
//! có tên cố định và không muốn thêm dependency cho ~100 dòng.

use serde_json::{Value, json};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Dung lượng tối đa một file log. Chưa đo, chốt sau khi có log thật từ người thử.
pub const MAX_LOG_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// Số file log tối đa (gồm file hiện tại). Chưa đo, chốt sau.
pub const MAX_LOG_FILES: usize = 5;
/// Tên thư mục log dưới thư mục dữ liệu.
pub const LOG_DIR_NAME: &str = "logs";
const LOG_PREFIX: &str = "liva";

/// Thư mục log mặc định của người dùng.
pub fn log_dir() -> PathBuf {
    crate::paths::data_dir().join(LOG_DIR_NAME)
}

fn file_name(index: usize) -> String {
    if index == 0 {
        format!("{LOG_PREFIX}.log")
    } else {
        format!("{LOG_PREFIX}.{index}.log")
    }
}

struct Inner {
    dir: PathBuf,
    max_bytes: u64,
    max_files: usize,
    file: Option<File>,
    written: u64,
}

impl Inner {
    fn open_current(&mut self) -> io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let path = self.dir.join(file_name(0));
        let f = OpenOptions::new().create(true).append(true).open(&path)?;
        self.written = f.metadata().map(|m| m.len()).unwrap_or(0);
        self.file = Some(f);
        Ok(())
    }

    fn rotate(&mut self) -> io::Result<()> {
        self.file = None;
        let last = self.max_files.saturating_sub(1);
        // Xoá file cũ nhất rồi dời lần lượt: n-1 → bỏ, n-2 → n-1, … 0 → 1.
        let _ = std::fs::remove_file(self.dir.join(file_name(last)));
        for i in (0..last).rev() {
            let from = self.dir.join(file_name(i));
            if from.exists() {
                if last == 0 {
                    break;
                }
                let _ = std::fs::rename(&from, self.dir.join(file_name(i + 1)));
            }
        }
        self.open_current()
    }

    fn write(&mut self, buf: &[u8]) -> io::Result<()> {
        if self.file.is_none() {
            self.open_current()?;
        }
        if self.written > 0 && self.written + buf.len() as u64 > self.max_bytes {
            self.rotate()?;
        }
        if let Some(f) = self.file.as_mut() {
            f.write_all(buf)?;
            self.written += buf.len() as u64;
        }
        Ok(())
    }
}

/// Writer xoay vòng, clone rẻ, dùng làm `MakeWriter` của tracing.
#[derive(Clone)]
pub struct RotatingLog(Arc<Mutex<Inner>>);

impl RotatingLog {
    pub fn new(dir: PathBuf, max_bytes: u64, max_files: usize) -> Self {
        Self(Arc::new(Mutex::new(Inner {
            dir,
            max_bytes: max_bytes.max(1),
            max_files: max_files.max(1),
            file: None,
            written: 0,
        })))
    }

    /// Writer với giới hạn mặc định ở thư mục log của người dùng.
    pub fn default_location() -> Self {
        Self::new(log_dir(), MAX_LOG_FILE_BYTES, MAX_LOG_FILES)
    }
}

impl Write for RotatingLog {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // Lỗi đĩa không được làm sập hay nghẽn tiến trình chỉ vì log.
        if let Ok(mut g) = self.0.lock() {
            let _ = g.write(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Ok(mut g) = self.0.lock()
            && let Some(f) = g.file.as_mut()
        {
            let _ = f.flush();
        }
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for RotatingLog {
    type Writer = RotatingLog;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// Liệt kê file log trong `dir` (tên + dung lượng), chỉ các tên do module này tạo.
pub fn list_log_files(dir: &Path, max_files: usize) -> Vec<(String, u64)> {
    (0..max_files)
        .filter_map(|i| {
            let name = file_name(i);
            let len = std::fs::metadata(dir.join(&name)).ok()?.len();
            Some((name, len))
        })
        .collect()
}

/// Dữ liệu cho lệnh `diagnostics:log_info`: chỉ đường dẫn và dung lượng, không
/// đọc nội dung log, không gửi đi đâu.
pub fn log_info_json(dir: &Path) -> Value {
    let files: Vec<Value> = list_log_files(dir, MAX_LOG_FILES)
        .into_iter()
        .map(|(name, bytes)| json!({ "name": name, "bytes": bytes }))
        .collect();
    json!({
        "dir": dir.to_string_lossy(),
        "files": files,
        "maxFileBytes": MAX_LOG_FILE_BYTES,
        "maxFiles": MAX_LOG_FILES,
        "autoUpload": false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("liva-log-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn xoay_vong_theo_gioi_han_dung_luong_va_so_file() {
        let dir = temp_dir("rot");
        let mut w = RotatingLog::new(dir.clone(), 100, 3);
        for _ in 0..50 {
            w.write_all(&[b'a'; 30]).unwrap();
        }
        let files = list_log_files(&dir, 10);
        assert_eq!(files.len(), 3, "đúng 3 file: {files:?}");
        for (name, len) in &files {
            assert!(*len <= 100, "{name} vượt giới hạn: {len}");
        }
        assert!(files.iter().any(|(n, _)| n == "liva.log"));
        assert!(files.iter().any(|(n, _)| n == "liva.2.log"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn log_info_khong_co_noi_dung_va_khong_tu_gui() {
        let dir = temp_dir("info");
        let mut w = RotatingLog::new(dir.clone(), 100, 3);
        w.write_all(b"bi mat").unwrap();
        let v = log_info_json(&dir);
        assert_eq!(v["autoUpload"], false);
        assert!(!v.to_string().contains("bi mat"));
        assert_eq!(v["files"][0]["name"], "liva.log");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
