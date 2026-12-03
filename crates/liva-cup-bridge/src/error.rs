//! Kiểu lỗi thống nhất cho tiến trình cầu nối `liva-cup-bridge`.

use std::net::SocketAddr;

use thiserror::Error;

/// Lỗi vận hành của cầu nối `liva-cup-bridge` (không bao giờ nhúng bí mật vào thông điệp).
#[derive(Debug, Error)]
pub enum BridgeError {
    #[error("địa chỉ bind {0} không phải loopback; cầu nối chỉ phép bind trên loopback")]
    NonLoopbackBind(SocketAddr),

    #[error("lỗi I/O: {0}")]
    Io(#[from] std::io::Error),

    #[error("lỗi JSON: {0}")]
    Json(#[from] serde_json::Error),

    #[error("cấu hình không hợp lệ: {0}")]
    InvalidConfig(String),

    #[error("lỗi khung Body Link: {0}")]
    Codec(String),

    #[error("lỗi TLS 1.3: {0}")]
    Tls(String),

    #[error("lỗi ghép đôi SPAKE2: {0}")]
    Pairing(String),

    #[error("vi phạm giao thức nội bộ: {0}")]
    Protocol(String),

    #[error("lỗi lưu trữ trạng thái: {0}")]
    Store(String),
}
