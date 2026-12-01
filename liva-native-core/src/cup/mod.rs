//! Cổng Body Link v1 ("Lyra trong cốc", giai đoạn 2 B6a) bên trong `liva-native-core`.
//!
//! Phạm vi B6a:
//! - Tắt mặc định (`LIVA_CUP_ENABLE` mặc định `false`: 0 socket, 0 task nền).
//! - Khi bật mà không đặt `LIVA_CUP_BIND`: mặc định bind `127.0.0.1:9443` (chỉ loopback để
//!   không mở cổng LAN ngoài ý muốn trước khi trình cài cấu hình rule firewall Q8;
//!   muốn Cốc trên Pi kết nối qua LAN thì đặt `LIVA_CUP_BIND=0.0.0.0:9443`).
//! - Vòng đời TLS 1.3 mTLS, ghép đôi SPAKE2 2 vòng + lưu mã hoá `<data_dir>/cup_trust.enc`,
//!   `cup:status` / `cup:pair_start` / `cup:pair_cancel` / `cup:unpair`.
//! - Hỗ trợ cả handle toàn cục cho `boot.rs` lẫn handle cô lập theo task (`with_scoped_handle`)
//!   để test song song không giẫm lên nhau.

pub mod server;
pub mod store;

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{OnceLock, RwLock};

use liva_body_link::DEFAULT_PORT;
use tracing::{error, warn};

use crate::crypto::EncryptionEngine;

pub use server::{
    CupConfig, CupHandle, CupServer, CupStatus, PairedDeviceSummary, PairingTicket,
    PresenceSnapshot, UnpairOutcome,
};
pub use store::{CupTrustStore, PairedDeviceEntry};

/// Biến môi trường bật/tắt máy chủ Body Link v1 trong lõi (tắt mặc định).
pub const CUP_ENABLE_ENV: &str = "LIVA_CUP_ENABLE";

/// Biến môi trường chỉ định `ip:port` lắng nghe cho Body Link (mặc định `127.0.0.1:9443`).
pub const CUP_BIND_ENV: &str = "LIVA_CUP_BIND";

/// Biến môi trường tuỳ chọn chỉ định host quảng bá trong URI QR (`liva-pair://v1?host=...`).
pub const CUP_ADVERTISE_HOST_ENV: &str = "LIVA_CUP_ADVERTISE_HOST";

static GLOBAL_CUP: OnceLock<RwLock<Option<CupHandle>>> = OnceLock::new();

tokio::task_local! {
    static SCOPED_CUP_HANDLE: Option<CupHandle>;
}

fn global_slot() -> &'static RwLock<Option<CupHandle>> {
    GLOBAL_CUP.get_or_init(|| RwLock::new(None))
}

/// Cài hoặc thay thế handle toàn cục (dùng bởi `boot.rs` khi dịch vụ nền khởi động).
pub fn install_global_handle(handle: Option<CupHandle>) {
    let mut guard = global_slot()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = handle;
}

/// Đưa handle toàn cục về `None` (dùng khi dừng dịch vụ hoặc dọn dẹp test).
pub fn reset_global_handle() {
    install_global_handle(None);
}

/// Chạy future với một handle cô lập theo Tokio task (ưu tiên cao hơn `GLOBAL_CUP` để
/// các test song song không giẫm lên nhau).
pub async fn with_scoped_handle<F, T>(handle: Option<CupHandle>, fut: F) -> T
where
    F: Future<Output = T>,
{
    SCOPED_CUP_HANDLE.scope(handle, fut).await
}

/// Trả về handle Body Link đang hoạt động (ưu tiên scope của task hiện tại rồi mới tới toàn cục).
pub fn active_handle() -> Option<CupHandle> {
    if let Ok(scoped) = SCOPED_CUP_HANDLE.try_with(Clone::clone) {
        return scoped;
    }
    global_slot()
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

fn parse_enable_flag(raw: Option<&str>) -> bool {
    let Some(s) = raw.map(str::trim).filter(|v| !v.is_empty()) else {
        return false;
    };
    match s.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => true,
        "0" | "false" | "no" | "off" => false,
        other => {
            warn!(
                "{CUP_ENABLE_ENV}=\"{other}\" không hợp lệ (dùng 1/true/yes/on hoặc 0/false/no/off); giữ mặc định tắt"
            );
            false
        }
    }
}

/// Phân giải địa chỉ bind Body Link từ giá trị env (tách thuần để unit test không đụng env).
///
/// - Khi `LIVA_CUP_ENABLE` tắt/rỗng/vắng → `None` (0 socket, 0 task nền).
/// - Khi bật mà `LIVA_CUP_BIND` trống → `Some(127.0.0.1:9443)` (fail-closed không mở LAN tự động).
/// - Khi `LIVA_CUP_BIND` có giá trị sai cú pháp `ip:port` → cảnh báo và trả `None` (fail-closed).
pub fn configured_bind_addr_from(
    enable_var: Option<&str>,
    bind_var: Option<&str>,
) -> Option<SocketAddr> {
    if !parse_enable_flag(enable_var) {
        return None;
    }
    let trimmed = bind_var.map(str::trim).filter(|s| !s.is_empty());
    match trimmed {
        None => Some(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            DEFAULT_PORT,
        )),
        Some(raw) => match raw.parse::<SocketAddr>() {
            Ok(addr) => Some(addr),
            Err(err) => {
                warn!(
                    "{CUP_BIND_ENV}=\"{raw}\" không phải SocketAddr ip:port hợp lệ ({err}); tắt Body Link server"
                );
                None
            }
        },
    }
}

/// Đọc cấu hình Body Link từ biến môi trường (`LIVA_CUP_ENABLE`, `LIVA_CUP_BIND`).
pub fn configured_bind_addr() -> Option<SocketAddr> {
    let enable = std::env::var(CUP_ENABLE_ENV).ok();
    let bind = std::env::var(CUP_BIND_ENV).ok();
    configured_bind_addr_from(enable.as_deref(), bind.as_deref())
}

struct GlobalCupGuard {
    _server: CupServer,
}

impl Drop for GlobalCupGuard {
    fn drop(&mut self) {
        reset_global_handle();
    }
}

/// Khởi chạy máy chủ Body Link toàn cục cho `boot::spawn_background_services` và tự dọn
/// sạch `GLOBAL_CUP` + listener khi task bị `boot::stop_background_services` huỷ.
pub async fn serve_global_until_cancelled(bind_addr: SocketAddr, crypto: EncryptionEngine) {
    let cfg = CupConfig::for_bind(bind_addr);
    let server = match CupServer::start(cfg, crypto).await {
        Ok(srv) => srv,
        Err(err) => {
            error!("Không khởi động được LIVA Body Link server: {err}");
            return;
        }
    };
    install_global_handle(Some(server.handle()));
    let _guard = GlobalCupGuard { _server: server };
    std::future::pending::<()>().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use zeroize::Zeroizing;

    #[test]
    fn configured_bind_addr_from_defaults_and_validation() {
        assert_eq!(configured_bind_addr_from(None, None), None);
        assert_eq!(configured_bind_addr_from(Some("0"), None), None);
        assert_eq!(
            configured_bind_addr_from(Some("false"), Some("0.0.0.0:9443")),
            None
        );
        assert_eq!(configured_bind_addr_from(Some("maybe"), None), None);

        let default_loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), DEFAULT_PORT);
        assert_eq!(
            configured_bind_addr_from(Some("1"), None),
            Some(default_loopback)
        );
        assert_eq!(
            configured_bind_addr_from(Some("true"), Some("   ")),
            Some(default_loopback)
        );

        let lan: SocketAddr = "0.0.0.0:9443".parse().unwrap();
        assert_eq!(
            configured_bind_addr_from(Some("on"), Some("0.0.0.0:9443")),
            Some(lan)
        );
        assert_eq!(
            configured_bind_addr_from(Some("1"), Some("not-an-addr")),
            None
        );
    }

    #[test]
    fn pairing_ticket_debug_redacts_code_and_qr() {
        let ticket = PairingTicket {
            code: Zeroizing::new("123-456".to_string()),
            qr_uri: Zeroizing::new(
                "liva-pair://v1?host=127.0.0.1&port=9443&fp=aa&code=123456".to_string(),
            ),
            expires_in_secs: 120,
            server_fingerprint: "aa".repeat(32),
            bind_addr: "127.0.0.1:9443".to_string(),
        };
        let debug = format!("{ticket:?}");
        assert!(!debug.contains("123-456"));
        assert!(!debug.contains("123456"));
        assert!(!debug.contains("liva-pair://"));
        assert!(debug.contains("[REDACTED]"));
    }
}
