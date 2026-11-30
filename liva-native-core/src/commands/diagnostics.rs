//! Miền lệnh `diagnostics:*` — xuất thông tin log cục bộ (R6-5).
//!
//! Chỉ trả đường dẫn thư mục log và danh sách file; người dùng tự mở thư mục
//! và tự đính kèm. Không đọc nội dung, không có đường gửi ra mạng.

use serde_json::Value;

pub async fn handle(verb: &str) -> Result<Value, String> {
    match verb {
        "log_info" => Ok(crate::logging::log_info_json(&crate::logging::log_dir())),
        other => Err(format!("lệnh diagnostics:{other} không tồn tại")),
    }
}
