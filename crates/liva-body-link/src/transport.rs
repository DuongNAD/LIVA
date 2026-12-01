//! Kiểm soát địa chỉ cho lớp vận chuyển (`QD-BODYLINK` Q5).

use std::net::SocketAddr;

/// Kiểm tra địa chỉ cho chế độ TCP thuần không mã hoá ở bước phát triển B3.
///
/// Theo `QD-BODYLINK` Q5, chế độ không mã hoá **chỉ được phép** trên loopback
/// (`127.0.0.1` hoặc `::1`); mọi địa chỉ khác (`0.0.0.0`, `::`, IP LAN) phải
/// bị từ chối rõ ràng.
pub fn validate_plaintext_loopback_addr(addr: SocketAddr) -> Result<SocketAddr, String> {
    if addr.ip().is_loopback() {
        Ok(addr)
    } else {
        Err(format!(
            "từ chối chế độ TCP không mã hoá trên địa chỉ ngoài loopback: {addr} (chỉ cho phép 127.0.0.1 hoặc ::1)"
        ))
    }
}
