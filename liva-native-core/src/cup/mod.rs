//! Cổng Body Link v1 ("Lyra trong cốc", giai đoạn 2 B6a) bên trong `liva-native-core`.
//!
//! Phạm vi B6a:
//! - Tắt mặc định (`LIVA_CUP_ENABLE` mặc định `false`: 0 socket, 0 task nền).
//! - Khi bật mà không đặt `LIVA_CUP_BIND`: mặc định bind `127.0.0.1:9443` (chỉ loopback).
//!   Trên Windows, chế độ LAN an toàn (`LIVA_CUP_BIND=lan` hoặc `lan:<port>`, hay IP Private cụ thể)
//!   chỉ cho phép giao diện mạng profile `Private`, từ chối `0.0.0.0` và mọi card `Public`, kiểm tra
//!   quy tắc tường lửa `profile=private remoteip=localsubnet edge=no`, và giữ máy không ngủ khi có
//!   phiên Cốc (`QD-C22-CUP-WIN-NET`).
//! - Vòng đời TLS 1.3 mTLS, ghép đôi SPAKE2 2 vòng + lưu mã hoá `<data_dir>/cup_trust.enc`,
//!   `cup:status` / `cup:pair_start` / `cup:pair_cancel` / `cup:unpair`.
//! - Hỗ trợ cả handle toàn cục cho `boot.rs` lẫn handle cô lập theo task (`with_scoped_handle`)
//!   để test song song không giẫm lên nhau.

pub mod announce;
pub mod audio;
#[cfg(feature = "test-voice-hooks")]
mod e2e_hooks;
pub mod mcp;
pub mod server;
pub mod store;
pub mod win_net;

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, RwLock};

use liva_body_link::DEFAULT_PORT;
use tokio::sync::broadcast;
use tracing::{error, warn};

use crate::AppState;
use crate::crypto::EncryptionEngine;

pub use announce::{
    CUP_ANNOUNCE_ENV, CupAnnounceConfig, CupAnnounceOutcome, announce_report_on_handle,
    cup_announce_enabled, cup_announce_enabled_from, sanitize_announcement_text,
    should_announce_report_level,
};
pub use audio::{
    ActiveVoiceRoute, VoiceRouteController, VoiceRouteLease, active_voice_route,
    is_cup_route_active, subscribe_voice_route,
};
pub use server::{
    CupConfig, CupHandle, CupServer, CupServerOptions, CupStatus, MicMuteTracker,
    PairedDeviceSummary, PairingTicket, PresenceSnapshot, UnpairOutcome,
};
pub use store::{CupTrustStore, PairedDeviceEntry};
pub use win_net::{
    BindRequest, CUP_FIREWALL_RULE_NAME, FirewallCommandRunner, FirewallRuleCheck,
    FirewallRuleSpec, LanBindError, ManagedFirewallGuard, NetInterface, NetshShowOutput,
    NetworkCategory, NetworkProfileProvider, UAC_CANCELLED_MARKER, disable_cup_lan_firewall,
    is_uac_cancelled_error, parse_cup_bind_request, parse_netsh_show_rule_output,
    resolve_cup_bind_addr, select_private_lan_ipv4, validate_explicit_private_bind,
};
#[cfg(windows)]
pub use win_net::{WinFirewallGuard, WinNetworkProfileProvider, WinSleepInhibitor};

/// Biến môi trường bật/tắt máy chủ Body Link v1 trong lõi (tắt mặc định).
pub const CUP_ENABLE_ENV: &str = "LIVA_CUP_ENABLE";

/// Biến môi trường chỉ định `ip:port` lắng nghe cho Body Link (mặc định `127.0.0.1:9443`).
pub const CUP_BIND_ENV: &str = "LIVA_CUP_BIND";

/// Biến môi trường tuỳ chọn chỉ định host quảng bá trong URI QR (`liva-pair://v1?host=...`).
pub const CUP_ADVERTISE_HOST_ENV: &str = "LIVA_CUP_ADVERTISE_HOST";

static GLOBAL_CUP: OnceLock<RwLock<CupRuntimeSlot>> = OnceLock::new();
static GLOBAL_CUP_STATUS_EVENTS: OnceLock<broadcast::Sender<CupStatus>> = OnceLock::new();
static GLOBAL_CUP_PUBLISH_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static GLOBAL_CUP_STATUS_SEQ: AtomicU64 = AtomicU64::new(1);

tokio::task_local! {
    static SCOPED_CUP_SLOT: CupRuntimeSlot;
}

/// Cấp số thứ tự tăng đơn điệu toàn tiến trình cho mọi ảnh chụp [`CupStatus`] (chống đua RPC/event).
pub(crate) fn next_cup_status_seq() -> u64 {
    GLOBAL_CUP_STATUS_SEQ.fetch_add(1, Ordering::SeqCst)
}

pub(crate) fn lock_global_status_publish() -> MutexGuard<'static, ()> {
    GLOBAL_CUP_PUBLISH_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn global_status_events() -> &'static broadcast::Sender<CupStatus> {
    GLOBAL_CUP_STATUS_EVENTS.get_or_init(|| {
        let (tx, _) = broadcast::channel(64);
        tx
    })
}

/// Đăng ký kênh broadcast FIFO nhận mọi ảnh chụp [`CupStatus`] mới từ máy chủ Body Link toàn cục
/// (dùng bởi vỏ Tauri `liva-desktop` để phát sự kiện `"cup:status"` cho Dashboard — M38).
pub fn subscribe_cup_status() -> broadcast::Receiver<CupStatus> {
    global_status_events().subscribe()
}

pub(crate) fn publish_global_cup_status_locked(status: CupStatus) {
    let _ = global_status_events().send(status);
}

pub(crate) fn is_global_cup_server_ptr(ptr: *const server::ServerShared) -> bool {
    let guard = global_slot()
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    matches!(&*guard, CupRuntimeSlot::Running(active) if std::ptr::eq(active.server_ptr(), ptr))
}

/// Trạng thái khe chạy Body Link trong tiến trình hiện tại.
#[derive(Clone)]
enum CupRuntimeSlot {
    Disabled {
        status_seq: u64,
    },
    Running(CupHandle),
    Failed {
        bind_addr: SocketAddr,
        error: String,
        status_seq: u64,
    },
}

impl Default for CupRuntimeSlot {
    fn default() -> Self {
        Self::Disabled { status_seq: 0 }
    }
}

fn global_slot() -> &'static RwLock<CupRuntimeSlot> {
    GLOBAL_CUP.get_or_init(|| RwLock::new(CupRuntimeSlot::default()))
}

fn write_global_slot(slot: CupRuntimeSlot) {
    let mut guard = global_slot()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = slot;
}

/// Cài hoặc thay thế handle toàn cục (dùng bởi `boot.rs` khi dịch vụ nền khởi động).
pub fn install_global_handle(handle: Option<CupHandle>) {
    match handle {
        Some(h) => {
            write_global_slot(CupRuntimeSlot::Running(h.clone()));
            h.refresh_and_publish_status();
        }
        None => {
            let _pub_guard = lock_global_status_publish();
            let seq = next_cup_status_seq();
            write_global_slot(CupRuntimeSlot::Disabled { status_seq: seq });
            let mut status = CupStatus::disabled();
            status.status_seq = seq;
            publish_global_cup_status_locked(status);
        }
    }
}

/// Ghi nhận lỗi khởi động Body Link ở mức toàn cục để `cup:status` phản ánh đúng (`N14`).
pub fn install_global_startup_error(bind_addr: SocketAddr, error: String) {
    let _pub_guard = lock_global_status_publish();
    let seq = next_cup_status_seq();
    let mut status = CupStatus::failed_start(bind_addr, error.clone());
    status.status_seq = seq;
    write_global_slot(CupRuntimeSlot::Failed {
        bind_addr,
        error,
        status_seq: seq,
    });
    publish_global_cup_status_locked(status);
}

/// Đưa slot toàn cục về `Disabled` (dùng khi dừng dịch vụ hoặc dọn dẹp test).
pub fn reset_global_handle() {
    let _pub_guard = lock_global_status_publish();
    let seq = next_cup_status_seq();
    write_global_slot(CupRuntimeSlot::Disabled { status_seq: seq });
    let mut status = CupStatus::disabled();
    status.status_seq = seq;
    publish_global_cup_status_locked(status);
}

/// Chạy future với một handle cô lập theo Tokio task (ưu tiên cao hơn `GLOBAL_CUP` để
/// các test song song không giẫm lên nhau).
pub async fn with_scoped_handle<F, T>(handle: Option<CupHandle>, fut: F) -> T
where
    F: Future<Output = T>,
{
    let slot = match handle {
        Some(h) => CupRuntimeSlot::Running(h),
        None => CupRuntimeSlot::Disabled { status_seq: 0 },
    };
    SCOPED_CUP_SLOT.scope(slot, fut).await
}

/// Chạy future với trạng thái lỗi khởi động Body Link cô lập theo Tokio task (dành cho test `N14`).
pub async fn with_scoped_startup_failure<F, T>(bind_addr: SocketAddr, error: String, fut: F) -> T
where
    F: Future<Output = T>,
{
    SCOPED_CUP_SLOT
        .scope(
            CupRuntimeSlot::Failed {
                bind_addr,
                error,
                status_seq: 0,
            },
            fut,
        )
        .await
}

fn current_slot() -> CupRuntimeSlot {
    if let Ok(scoped) = SCOPED_CUP_SLOT.try_with(Clone::clone) {
        return scoped;
    }
    global_slot()
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// Trả về handle Body Link đang hoạt động (ưu tiên scope của task hiện tại rồi mới tới toàn cục).
pub fn active_handle() -> Option<CupHandle> {
    match current_slot() {
        CupRuntimeSlot::Running(h) => Some(h),
        CupRuntimeSlot::Disabled { .. } | CupRuntimeSlot::Failed { .. } => None,
    }
}

/// Trả về handle hoặc thông báo lỗi cụ thể nếu khởi động Body Link thất bại (`N14`).
pub fn active_handle_or_err() -> Result<CupHandle, String> {
    match current_slot() {
        CupRuntimeSlot::Running(h) => Ok(h),
        CupRuntimeSlot::Failed {
            bind_addr, error, ..
        } => Err(format!(
            "Body Link server đã bật nhưng khởi động tại {bind_addr} thất bại: {error}"
        )),
        CupRuntimeSlot::Disabled { .. } => {
            Err("Body Link server chưa bật (đặt LIVA_CUP_ENABLE=1 để bật)".to_string())
        }
    }
}

/// Trả về trạng thái đầy đủ của Body Link (gồm cả trường hợp bật nhưng khởi động lỗi `N14`).
/// Giữ tương thích `CupStatus::disabled()` (`status_seq = 0`) cho caller/test kiểm tra trước M38.
pub fn active_status() -> CupStatus {
    match current_slot() {
        CupRuntimeSlot::Running(h) => h.status(),
        CupRuntimeSlot::Failed {
            bind_addr, error, ..
        } => CupStatus::failed_start(bind_addr, error),
        CupRuntimeSlot::Disabled { .. } => CupStatus::disabled(),
    }
}

/// Trả về ảnh chụp trạng thái Body Link kèm `status_seq` đơn điệu cho RPC `cup:status`
/// và phục hồi `Lagged` trên vỏ Tauri (`M38`) — không bao giờ tụt `status_seq` về `0`
/// sau khi đã chuyển sang `Disabled` hoặc `Failed`.
pub fn active_status_snapshot() -> CupStatus {
    match current_slot() {
        CupRuntimeSlot::Running(h) => h.status(),
        CupRuntimeSlot::Failed {
            bind_addr,
            error,
            status_seq,
        } => {
            let mut status = CupStatus::failed_start(bind_addr, error);
            status.status_seq = status_seq;
            status
        }
        CupRuntimeSlot::Disabled { status_seq } => {
            let mut status = CupStatus::disabled();
            status.status_seq = status_seq;
            status
        }
    }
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

/// Phân giải địa chỉ bind Body Link với một [`NetworkProfileProvider`] và chính sách `private_only`.
///
/// - Khi `LIVA_CUP_ENABLE` tắt/rỗng/vắng → `Ok(None)` (0 socket, 0 task nền).
/// - Khi bật mà `LIVA_CUP_BIND` trống → `Ok(Some(127.0.0.1:9443))`.
/// - Khi `private_only == true` (mặc định trên Windows): chấp nhận `lan`/`lan:<port>` hoặc IP LAN
///   thuộc card `Private`; từ chối `0.0.0.0`, `[::]` và mọi card `Public` (fail-closed).
pub fn configured_bind_addr_with_provider(
    enable_var: Option<&str>,
    bind_var: Option<&str>,
    provider: &dyn NetworkProfileProvider,
    private_only: bool,
) -> Result<Option<SocketAddr>, LanBindError> {
    if !parse_enable_flag(enable_var) {
        return Ok(None);
    }
    resolve_cup_bind_addr(bind_var, provider, private_only).map(Some)
}

/// Phân giải địa chỉ bind Body Link thuần không cần OS provider (dùng cho test và kiểm cú pháp).
///
/// Ở chế độ Private-only trên Windows, `0.0.0.0` / `[::]` và mọi giá trị không hợp lệ đều trả
/// `None` (fail-closed). Với `LIVA_CUP_BIND=lan`, hãy dùng [`configured_bind_addr`] hoặc
/// [`configured_bind_addr_with_provider`].
pub fn configured_bind_addr_from(
    enable_var: Option<&str>,
    bind_var: Option<&str>,
) -> Option<SocketAddr> {
    let provider = win_net::UnsupportedNetworkProfileProvider;
    match configured_bind_addr_with_provider(enable_var, bind_var, &provider, cfg!(windows)) {
        Ok(opt) => opt,
        Err(err) => {
            warn!("{err}; tắt Body Link server");
            None
        }
    }
}

/// Đọc cấu hình Body Link từ biến môi trường (`LIVA_CUP_ENABLE`, `LIVA_CUP_BIND`).
///
/// Khi `LIVA_CUP_ENABLE` bật nhưng địa chỉ bind vi phạm chính sách Private-only (ví dụ Wi-Fi đang
/// ở chế độ `Public` hoặc đặt `0.0.0.0:9443` trên Windows), ghi rõ lý do vào trạng thái khởi động
/// toàn cục để `cup:status` hiển thị cho người dùng và không mở bất kỳ socket nào.
pub fn configured_bind_addr() -> Option<SocketAddr> {
    let enable = std::env::var(CUP_ENABLE_ENV).ok();
    let bind = std::env::var(CUP_BIND_ENV).ok();
    let provider = win_net::default_network_profile_provider();
    match configured_bind_addr_with_provider(
        enable.as_deref(),
        bind.as_deref(),
        provider.as_ref(),
        cfg!(windows),
    ) {
        Ok(opt) => opt,
        Err(err) => {
            let msg = err.to_string();
            warn!("{msg}; không mở socket Body Link");
            let fallback_port = match parse_cup_bind_request(bind.as_deref()) {
                Ok(BindRequest::Lan { port }) => port,
                Ok(BindRequest::Loopback(a)) | Ok(BindRequest::Explicit(a)) if a.port() > 0 => {
                    a.port()
                }
                _ => DEFAULT_PORT,
            };
            install_global_startup_error(
                SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), fallback_port),
                msg,
            );
            None
        }
    }
}

struct GlobalCupGuard {
    _server: Option<CupServer>,
}

impl Drop for GlobalCupGuard {
    fn drop(&mut self) {
        reset_global_handle();
    }
}

/// Khởi chạy máy chủ Body Link toàn cục với cấu hình chỉ định (`serve_global_until_cancelled` uỷ quyền vào đây).
pub async fn serve_global_with_config(cfg: CupConfig, crypto: EncryptionEngine) {
    serve_global_with_options(cfg, crypto, CupServerOptions::default()).await;
}

/// Khởi chạy máy chủ Body Link toàn cục kèm [`CupServerOptions`].
pub async fn serve_global_with_options(
    cfg: CupConfig,
    crypto: EncryptionEngine,
    options: CupServerOptions,
) {
    let bind_addr = cfg.bind_addr;
    let _guard = match CupServer::start_with_options(cfg, crypto, options).await {
        Ok(srv) => {
            install_global_handle(Some(srv.handle()));
            GlobalCupGuard { _server: Some(srv) }
        }
        Err(err) => {
            error!("Không khởi động được LIVA Body Link server: {err}");
            install_global_startup_error(bind_addr, err);
            GlobalCupGuard { _server: None }
        }
    };
    std::future::pending::<()>().await;
}

/// Khởi chạy máy chủ Body Link toàn cục cho `boot::spawn_background_services` và tự dọn
/// sạch `GLOBAL_CUP` + listener khi task bị `boot::stop_background_services` huỷ.
pub async fn serve_global_until_cancelled(bind_addr: SocketAddr, crypto: EncryptionEngine) {
    serve_global_with_config(CupConfig::for_bind(bind_addr), crypto).await;
}

/// Khởi chạy máy chủ Body Link toàn cục gắn sẵn [`AppState`] để định tuyến thoại B6b.
pub async fn serve_global_with_app_state_until_cancelled(
    bind_addr: SocketAddr,
    state: Arc<AppState>,
) {
    let crypto = state.crypto.clone();
    #[cfg(feature = "test-voice-hooks")]
    let test_voice_hooks = e2e_hooks::maybe_from_env();
    serve_global_with_options(
        CupConfig::for_bind(bind_addr),
        crypto,
        CupServerOptions {
            app_state: Some(state),
            #[cfg(feature = "test-voice-hooks")]
            test_voice_hooks,
            ..CupServerOptions::default()
        },
    )
    .await;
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

        #[cfg(windows)]
        assert_eq!(
            configured_bind_addr_from(Some("on"), Some("0.0.0.0:9443")),
            None
        );
        #[cfg(not(windows))]
        {
            let lan: SocketAddr = "0.0.0.0:9443".parse().unwrap();
            assert_eq!(
                configured_bind_addr_from(Some("on"), Some("0.0.0.0:9443")),
                Some(lan)
            );
        }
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
