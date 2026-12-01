//! Giao diện ranh giới hệ điều hành (Luật 3 của kế hoạch `QD-CUP-P2`).
//!
//! Crate giao thức giữ interface nhỏ gọn để bản tích hợp trên Windows cài đặt thật
//! (DPAPI, Windows Firewall Private profile, `SetThreadExecutionState`), còn bản
//! macOS/Linux trả [`PlatformError::Unsupported`] rõ ràng.

use crate::error::PlatformError;

/// Lưu và đọc khoá riêng TLS cũng như bảng token thiết bị đã ghép đôi.
pub trait KeyStore: Send + Sync {
    fn load_secret(&self, key_name: &str) -> Result<Option<Vec<u8>>, PlatformError>;
    fn save_secret(&self, key_name: &str, data: &[u8]) -> Result<(), PlatformError>;
    fn delete_secret(&self, key_name: &str) -> Result<(), PlatformError>;
}

/// Quản lý rule tường lửa theo profile Private khi bật/tắt tính năng Cốc (`QD-BODYLINK` Q8).
pub trait FirewallGuard: Send + Sync {
    fn ensure_private_port_allowed(&self, port: u16) -> Result<(), PlatformError>;
    fn remove_private_port_rule(&self, port: u16) -> Result<(), PlatformError>;
}

/// Giữ máy không ngủ trong khi đang có phiên cốc hoạt động.
pub trait SleepInhibitor: Send + Sync {
    fn acquire_awake_lock(&self) -> Result<(), PlatformError>;
    fn release_awake_lock(&self) -> Result<(), PlatformError>;
}

/// Bản cài đặt mặc định cho nền tảng chưa cài API OS (ví dụ macOS/Linux theo Luật 3).
#[derive(Debug, Default, Clone, Copy)]
pub struct UnsupportedPlatform;

impl UnsupportedPlatform {
    fn unsupported(capability: &'static str) -> PlatformError {
        PlatformError::Unsupported {
            os: std::env::consts::OS,
            capability,
        }
    }
}

impl KeyStore for UnsupportedPlatform {
    fn load_secret(&self, _key_name: &str) -> Result<Option<Vec<u8>>, PlatformError> {
        Err(Self::unsupported("key_store.load_secret"))
    }

    fn save_secret(&self, _key_name: &str, _data: &[u8]) -> Result<(), PlatformError> {
        Err(Self::unsupported("key_store.save_secret"))
    }

    fn delete_secret(&self, _key_name: &str) -> Result<(), PlatformError> {
        Err(Self::unsupported("key_store.delete_secret"))
    }
}

impl FirewallGuard for UnsupportedPlatform {
    fn ensure_private_port_allowed(&self, _port: u16) -> Result<(), PlatformError> {
        Err(Self::unsupported(
            "firewall_guard.ensure_private_port_allowed",
        ))
    }

    fn remove_private_port_rule(&self, _port: u16) -> Result<(), PlatformError> {
        Err(Self::unsupported("firewall_guard.remove_private_port_rule"))
    }
}

impl SleepInhibitor for UnsupportedPlatform {
    fn acquire_awake_lock(&self) -> Result<(), PlatformError> {
        Err(Self::unsupported("sleep_inhibitor.acquire_awake_lock"))
    }

    fn release_awake_lock(&self) -> Result<(), PlatformError> {
        Err(Self::unsupported("sleep_inhibitor.release_awake_lock"))
    }
}
