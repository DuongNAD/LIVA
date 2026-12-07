//! Máy chủ Body Link v1 (TLS 1.3 mTLS ghim vân tay + SPAKE2) bên trong `liva-native-core`.
//!
//! Bất biến bảo mật (`QD-BODYLINK` & `QD-BODYLINK-B6`):
//! - Chỉ chạy TLS 1.3 mTLS với ALPN `"liva-body-link/1"` (từ chối TLS 1.2 ở tầng verifier + rustls).
//! - Ranh giới kiểu tĩnh chống TOFU ngoài bước ghép đôi: bắt tay xong chỉ tạo được
//!   [`UnverifiedPairingPeer`]; [`VerifiedCupPeer`] chỉ sinh bên trong [`authenticate_hello`]
//!   sau khi khớp `device_id`, `ct_eq_32(fp_cup)` và `verify_auth_token`.
//! - Timeout cho bắt tay TLS, timeout cho khung đầu tiên, và trần số kết nối đồng thời (`Semaphore`).
//! - Kiểm tra TTL ở **cả** `PAIR_START` lẫn `PAIR_CONFIRM` (chỉ 1 lần thử, sai là huỷ mã ngay).
//! - Tuyệt đối không ghi mã 6 số, URI QR hoặc `device_token` / `auth_token` ra bất kỳ log nào.
//! - `PRESENCE` chỉ cập nhật trạng thái trong bộ nhớ — không kích hoạt LLM.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bytes::BytesMut;
use liva_body_link::{
    ALPN_PROTOCOL, BodyLinkMessage, BrainState, CAPABILITY_MIC_STATUS, CertFingerprint,
    ClientCertPolicy, DEFAULT_HEARTBEAT_INTERVAL_MS, DEFAULT_PAIR_TTL_SECS, DEFAULT_PORT, Envelope,
    ErrorCode, ErrorPayload, FirewallGuard, HEADER_BYTES, Hello, HelloAck, MAX_PAYLOAD_BYTES,
    MicStatusPayload, PROTOCOL_VERSION_MAJOR, PROTOCOL_VERSION_MINOR, PairStart, PairingWindow,
    PlatformError, PresencePayload, PresenceSource, PresenceState, SelfSignedIdentity,
    ServerPairingSession, SleepInhibitor, StatePayload, UnsupportedPlatform, build_server_config,
    ct_eq_32, decode_envelope, encode_envelope, extract_peer_fingerprint, format_pairing_qr_uri,
    validate_device_id, verify_auth_token,
};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, WriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, broadcast, mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio_rustls::TlsAcceptor;
use tracing::{Dispatch, debug, info, warn};
use zeroize::{Zeroize, Zeroizing};

use crate::AppState;
use crate::crypto::EncryptionEngine;
use crate::cup::announce::{
    CupAnnounceChannel, CupAnnounceConfig, CupAnnounceOutcome, sanitize_announcement_text,
    synthesize_tts_for_announce,
};
use crate::cup::audio::{CtrlFrame, CupAudioSession, CupSessionWriter, VoiceRouteController};
use crate::cup::mcp::{BodyLinkMcpClient, CUP_MCP_CAPABILITY, CUP_MCP_SERVER_NAME};
use crate::cup::store::{CupTrustStore, PairedDeviceEntry};
use crate::cup::win_net::{
    NetworkProfileProvider, default_firewall_guard, default_network_profile_provider,
    default_sleep_inhibitor, is_uac_cancelled_error, validate_explicit_private_bind,
};
use crate::mcp::client::{DynamicMcpClient, McpClientRegistry, global_registry, request_timeout};

const MAX_READ_BUFFER_BYTES: usize = HEADER_BYTES + MAX_PAYLOAD_BYTES + 4096;
const CONTROL_WRITE_TIMEOUT: Duration = Duration::from_millis(500);
const DEFAULT_SESSION_WRITE_TIMEOUT: Duration = Duration::from_secs(2);
const UNPAIR_ABORT_GRACE: Duration = Duration::from_millis(200);
const ACCEPT_BACKOFF_MIN: Duration = Duration::from_millis(100);
const ACCEPT_BACKOFF_MAX: Duration = Duration::from_millis(1000);
const ACCEPT_CONTINUE_FLOOR: Duration = Duration::from_millis(10);
const ACCEPT_WARN_INTERVAL: Duration = Duration::from_secs(1);
const DEFAULT_MAX_CONNECTIONS_PER_IP: usize = 4;
const DEFAULT_MAX_RECONNECTS_PER_DEVICE_WINDOW: usize = 5;
const DEFAULT_DEVICE_RECONNECT_WINDOW: Duration = Duration::from_secs(60);

/// Future wrapper lan truyền `tracing::Dispatch` hiện tại vào task nền (test-safe, không `unsafe`).
struct WithDispatchFuture<T> {
    dispatch: Dispatch,
    inner: Pin<Box<dyn Future<Output = T> + Send>>,
}

impl<T> WithDispatchFuture<T> {
    fn new(dispatch: Dispatch, fut: impl Future<Output = T> + Send + 'static) -> Self {
        Self {
            dispatch,
            inner: Box::pin(fut),
        }
    }
}

impl<T> Future for WithDispatchFuture<T> {
    type Output = T;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let dispatch = self.dispatch.clone();
        let inner = self.inner.as_mut();
        tracing::dispatcher::with_default(&dispatch, || inner.poll(cx))
    }
}

/// Cấu hình chạy máy chủ Body Link v1 trong lõi LIVA.
#[derive(Debug, Clone)]
pub struct CupConfig {
    pub bind_addr: SocketAddr,
    pub advertise_host: Option<String>,
    pub trust_store_path: PathBuf,
    pub tls_handshake_timeout: Duration,
    pub first_frame_timeout: Duration,
    pub pair_confirm_timeout: Duration,
    pub session_write_timeout: Duration,
    pub session_idle_timeout: Option<Duration>,
    pub pairing_ttl: Duration,
    pub max_concurrent_connections: usize,
    pub max_connections_per_ip: usize,
    pub warn_log_interval: Duration,
    pub max_reconnects_per_device_window: usize,
    pub device_reconnect_window: Duration,
    pub heartbeat_interval_ms: u64,
    /// Khi `true` và `bind_addr` không phải loopback: buộc kiểm profile mạng `Private`
    /// và bảo đảm quy tắc Windows Firewall `profile=private remoteip=localsubnet edge=no`
    /// trước khi mở socket LAN (`QD-C22-CUP-WIN-NET`).
    pub enforce_private_lan_guard: bool,
    /// Khi `true` và người dùng bấm Cancel ở UAC (`ERROR_CANCELLED`): tự hạ về loopback
    /// `127.0.0.1:<port>` và ghi rõ lý do trong `CupStatus::lan_fallback_reason`.
    pub fallback_loopback_on_uac_cancel: bool,
    pub mcp_registry: Option<Arc<McpClientRegistry>>,
    pub mcp_request_timeout: Option<Duration>,
}

/// Tuỳ chọn mở rộng khi khởi chạy [`CupServer`] (nối `AppState` để định tuyến thoại B6b).
#[derive(Default)]
pub struct CupServerOptions {
    pub app_state: Option<Arc<AppState>>,
    pub voice_route: Option<Arc<VoiceRouteController>>,
    #[cfg(any(test, feature = "test-voice-hooks"))]
    #[doc(hidden)]
    pub test_voice_hooks: Option<crate::webrtc::pipeline::TestVoiceHooks>,
    #[cfg(any(test, feature = "test-voice-hooks"))]
    #[doc(hidden)]
    pub test_mic_delay: Option<Duration>,
    #[cfg(any(test, feature = "test-voice-hooks"))]
    #[doc(hidden)]
    pub test_default_aec_on: bool,
}

impl CupConfig {
    /// Cấu hình mặc định cho một địa chỉ bind xác định, neo `cup_trust.enc` trong [`crate::data_dir()`].
    pub fn for_bind(bind_addr: SocketAddr) -> Self {
        let advertise_host = std::env::var(super::CUP_ADVERTISE_HOST_ENV)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Self {
            bind_addr,
            advertise_host,
            trust_store_path: crate::data_dir().join("cup_trust.enc"),
            tls_handshake_timeout: Duration::from_secs(5),
            first_frame_timeout: Duration::from_secs(5),
            pair_confirm_timeout: Duration::from_secs(30),
            session_write_timeout: DEFAULT_SESSION_WRITE_TIMEOUT,
            session_idle_timeout: None,
            pairing_ttl: Duration::from_secs(DEFAULT_PAIR_TTL_SECS),
            max_concurrent_connections: 8,
            max_connections_per_ip: DEFAULT_MAX_CONNECTIONS_PER_IP,
            warn_log_interval: ACCEPT_WARN_INTERVAL,
            max_reconnects_per_device_window: DEFAULT_MAX_RECONNECTS_PER_DEVICE_WINDOW,
            device_reconnect_window: DEFAULT_DEVICE_RECONNECT_WINDOW,
            heartbeat_interval_ms: DEFAULT_HEARTBEAT_INTERVAL_MS,
            enforce_private_lan_guard: cfg!(windows) && !bind_addr.ip().is_loopback(),
            fallback_loopback_on_uac_cancel: true,
            mcp_registry: None,
            mcp_request_timeout: None,
        }
    }

    /// Thời hạn đọc rảnh hiệu lực của phiên (`3 × heartbeat_interval_ms`, trừ khi cấu hình riêng).
    pub fn effective_idle_timeout(&self) -> Duration {
        self.session_idle_timeout.unwrap_or_else(|| {
            Duration::from_millis(self.heartbeat_interval_ms.saturating_mul(3).max(1))
        })
    }
}

impl Default for CupConfig {
    fn default() -> Self {
        Self::for_bind(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            DEFAULT_PORT,
        ))
    }
}

/// Vé ghép đôi trả về cho UI Dashboard (`Debug` ẩn `code` & `qr_uri` để chống rò log).
#[derive(Clone)]
pub struct PairingTicket {
    pub code: Zeroizing<String>,
    pub qr_uri: Zeroizing<String>,
    pub expires_in_secs: u64,
    pub server_fingerprint: String,
    pub bind_addr: String,
}

impl fmt::Debug for PairingTicket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairingTicket")
            .field("code", &"[REDACTED]")
            .field("qr_uri", &"[REDACTED]")
            .field("expires_in_secs", &self.expires_in_secs)
            .field("server_fingerprint", &self.server_fingerprint)
            .field("bind_addr", &self.bind_addr)
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PairedDeviceSummary {
    pub device_id: String,
    pub device_name: String,
    pub client_cert_fingerprint: String,
    pub paired_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PresenceSnapshot {
    pub state: PresenceState,
    pub source: PresenceSource,
    pub confidence: Option<f32>,
    pub timestamp_ms: u64,
}

/// Bộ theo dõi trạng thái tắt mic phần cứng trong một phiên Cốc (M38 `QD-BODYLINK-MUTED`).
///
/// - Khởi tạo ở trạng thái `None` ("không rõ", tuyệt đối KHÔNG giả định `Some(false)` là đang mở mic)
///   để tương thích ngược với cầu nối đời cũ không gửi khung `0x22 MIC_STATUS`.
/// - Chỉ chấp nhận bản tin có `seq >= 1` và `seq > last_seq`; mọi bản tin `seq` cũ hoặc trùng đều bị bỏ.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MicMuteTracker {
    mic_muted: Option<bool>,
    last_seq: u64,
}

impl MicMuteTracker {
    pub const fn new() -> Self {
        Self {
            mic_muted: None,
            last_seq: 0,
        }
    }

    pub const fn mic_muted(&self) -> Option<bool> {
        self.mic_muted
    }

    pub const fn last_seq(&self) -> Option<u64> {
        if self.last_seq == 0 {
            None
        } else {
            Some(self.last_seq)
        }
    }

    /// Áp dụng bản tin `MIC_STATUS (mic_muted, seq)`.
    /// Trả `true` nếu được chấp nhận (`seq > last_seq`), `false` nếu bị bỏ (`seq == 0` hoặc `seq <= last_seq`).
    pub fn apply(&mut self, mic_muted: bool, seq: u64) -> bool {
        if seq == 0 || seq <= self.last_seq {
            return false;
        }
        self.last_seq = seq;
        self.mic_muted = Some(mic_muted);
        true
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CupStatus {
    pub enabled: bool,
    pub running: bool,
    pub bind_addr: Option<String>,
    pub server_fingerprint: Option<String>,
    pub connected: bool,
    pub active_device_id: Option<String>,
    pub active_device_name: Option<String>,
    pub pairing_open: bool,
    pub paired_devices: Vec<PairedDeviceSummary>,
    pub last_presence: Option<PresenceSnapshot>,
    #[serde(default)]
    pub mic_muted: Option<bool>,
    #[serde(default)]
    pub mic_mute_seq: Option<u64>,
    #[serde(default)]
    pub status_seq: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub startup_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lan_fallback_reason: Option<String>,
}

impl CupStatus {
    /// Trạng thái khi tính năng Cốc chưa được bật (mặc định tắt).
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            running: false,
            bind_addr: None,
            server_fingerprint: None,
            connected: false,
            active_device_id: None,
            active_device_name: None,
            pairing_open: false,
            paired_devices: Vec::new(),
            last_presence: None,
            mic_muted: None,
            mic_mute_seq: None,
            status_seq: 0,
            startup_error: None,
            lan_fallback_reason: None,
        }
    }

    /// Trạng thái khi tính năng Cốc đã bật (`enabled: true`) nhưng khởi động thất bại (`N14`).
    pub fn failed_start(bind_addr: SocketAddr, error: String) -> Self {
        Self {
            enabled: true,
            running: false,
            bind_addr: Some(bind_addr.to_string()),
            server_fingerprint: None,
            connected: false,
            active_device_id: None,
            active_device_name: None,
            pairing_open: false,
            paired_devices: Vec::new(),
            last_presence: None,
            mic_muted: None,
            mic_mute_seq: None,
            status_seq: 0,
            startup_error: Some(error),
            lan_fallback_reason: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UnpairOutcome {
    pub removed_device_ids: Vec<String>,
    pub disconnected_active: bool,
}

/// Ranh giới kiểu chống TOFU ngoài ghép đôi (`QD-BODYLINK-B6`):
/// bắt tay TLS 1.3 chỉ sinh ra kiểu chưa xác thực này.
#[derive(Debug, Clone, Copy)]
struct UnverifiedPairingPeer {
    fp_cup: CertFingerprint,
}

/// Chỉ được tạo bởi [`authenticate_hello`] sau khi khớp `device_id`, `fp_cup` và `auth_token`.
#[derive(Debug, Clone)]
struct VerifiedCupPeer {
    device_id: String,
    device_name: String,
    fp_cup: CertFingerprint,
    token_sha256: [u8; 32],
}

struct InFlightPairing {
    generation: u64,
    cancel_tx: watch::Sender<bool>,
}

struct ClaimedPairingAttempt {
    code_digits: Zeroizing<String>,
    expires_at: Instant,
    generation: u64,
    cancel_rx: watch::Receiver<bool>,
}

struct CupPairingState {
    window: PairingWindow,
    window_open: bool,
    expires_at: Option<Instant>,
    next_generation: u64,
    in_flight: Option<InFlightPairing>,
}

impl CupPairingState {
    fn new() -> Self {
        Self {
            window: PairingWindow::new(),
            window_open: false,
            expires_at: None,
            next_generation: 0,
            in_flight: None,
        }
    }

    fn open(&mut self, ttl: Duration) -> Zeroizing<String> {
        if let Some(prev) = self.in_flight.take() {
            let _ = prev.cancel_tx.send(true);
        }
        let code = self.window.open(ttl);
        self.expires_at = Some(Instant::now() + ttl);
        self.window_open = true;
        code
    }

    fn close(&mut self) -> bool {
        let was_open = self.window_open;
        let had_in_flight = if let Some(prev) = self.in_flight.take() {
            let _ = prev.cancel_tx.send(true);
            true
        } else {
            false
        };
        self.window.close();
        self.expires_at = None;
        self.window_open = false;
        was_open || had_in_flight
    }

    fn is_open(&self, now: Instant) -> bool {
        self.window_open && self.expires_at.is_some_and(|exp| now <= exp)
    }

    fn claim_attempt(&mut self, now: Instant) -> Result<ClaimedPairingAttempt, ErrorCode> {
        self.window_open = false;
        let exp = self.expires_at.take();
        let code_digits = self.window.claim_attempt(now)?;
        if let Some(prev) = self.in_flight.take() {
            let _ = prev.cancel_tx.send(true);
        }
        self.next_generation = self.next_generation.wrapping_add(1);
        let generation = self.next_generation;
        let (cancel_tx, cancel_rx) = watch::channel(false);
        self.in_flight = Some(InFlightPairing {
            generation,
            cancel_tx,
        });
        Ok(ClaimedPairingAttempt {
            code_digits,
            expires_at: exp.unwrap_or(now),
            generation,
            cancel_rx,
        })
    }

    fn is_in_flight_active(&self, generation: u64) -> bool {
        self.in_flight
            .as_ref()
            .is_some_and(|f| f.generation == generation && !*f.cancel_tx.borrow())
    }

    fn complete_in_flight(&mut self, generation: u64) -> bool {
        if self.is_in_flight_active(generation) {
            self.in_flight = None;
            true
        } else {
            false
        }
    }

    fn clear_in_flight(&mut self, generation: u64) {
        if self
            .in_flight
            .as_ref()
            .is_some_and(|f| f.generation == generation)
        {
            self.in_flight = None;
        }
    }
}

struct InFlightPairingGuard {
    shared: Arc<ServerShared>,
    generation: u64,
}

impl Drop for InFlightPairingGuard {
    fn drop(&mut self) {
        let mut pairing = self
            .shared
            .pairing
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        pairing.clear_in_flight(self.generation);
    }
}

struct PairResultZeroizeGuard(BodyLinkMessage);

impl Drop for PairResultZeroizeGuard {
    fn drop(&mut self) {
        if let BodyLinkMessage::PairResult(ref mut r) = self.0 {
            r.device_token.zeroize();
        }
    }
}

struct WarnRateState {
    last_emit: Option<Instant>,
    suppressed: u64,
    emitted_total: u64,
    suppressed_total: u64,
}

struct WarnRateLimiter {
    interval: Duration,
    state: Mutex<WarnRateState>,
}

impl WarnRateLimiter {
    fn new(interval: Duration) -> Self {
        Self {
            interval,
            state: Mutex::new(WarnRateState {
                last_emit: None,
                suppressed: 0,
                emitted_total: 0,
                suppressed_total: 0,
            }),
        }
    }

    fn should_emit(&self, now: Instant) -> Option<u64> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let allowed = self.interval.is_zero()
            || guard
                .last_emit
                .is_none_or(|prev| now.duration_since(prev) >= self.interval);
        if allowed {
            let suppressed = guard.suppressed;
            guard.suppressed = 0;
            guard.last_emit = Some(now);
            guard.emitted_total = guard.emitted_total.saturating_add(1);
            Some(suppressed)
        } else {
            guard.suppressed = guard.suppressed.saturating_add(1);
            guard.suppressed_total = guard.suppressed_total.saturating_add(1);
            None
        }
    }

    fn stats(&self) -> (u64, u64) {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (guard.emitted_total, guard.suppressed_total)
    }
}

struct DeviceReconnectLimiter {
    max_attempts: usize,
    window: Duration,
    attempts: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl DeviceReconnectLimiter {
    fn new(max_attempts: usize, window: Duration) -> Self {
        Self {
            max_attempts,
            window,
            attempts: Mutex::new(HashMap::new()),
        }
    }

    fn check_and_record(&self, device_id: &str, now: Instant) -> bool {
        let mut map = self
            .attempts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if map.len() > 64 {
            map.retain(|_, q| {
                while let Some(&front) = q.front() {
                    if now.duration_since(front) >= self.window {
                        q.pop_front();
                    } else {
                        break;
                    }
                }
                !q.is_empty()
            });
        }
        let q = map.entry(device_id.to_string()).or_default();
        while let Some(&front) = q.front() {
            if now.duration_since(front) >= self.window {
                q.pop_front();
            } else {
                break;
            }
        }
        if q.len() >= self.max_attempts {
            return false;
        }
        q.push_back(now);
        true
    }

    fn remove(&self, target_device_id: Option<&str>) {
        let mut map = self
            .attempts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match target_device_id {
            Some(id) => {
                map.remove(id);
            }
            None => map.clear(),
        }
    }
}

struct IpConnectionGuard {
    shared: Arc<ServerShared>,
    ip: IpAddr,
}

impl Drop for IpConnectionGuard {
    fn drop(&mut self) {
        let mut map = self
            .shared
            .per_ip_connections
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(count) = map.get_mut(&self.ip) {
            if *count <= 1 {
                map.remove(&self.ip);
            } else {
                *count -= 1;
            }
        }
    }
}

struct ConnectionPermits {
    _global: OwnedSemaphorePermit,
    _per_ip: IpConnectionGuard,
}

fn try_acquire_ip_connection(shared: &Arc<ServerShared>, ip: IpAddr) -> Option<IpConnectionGuard> {
    let mut map = shared
        .per_ip_connections
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let curr = map.get(&ip).copied().unwrap_or(0);
    if curr >= shared.config.max_connections_per_ip {
        return None;
    }
    map.insert(ip, curr + 1);
    Some(IpConnectionGuard {
        shared: Arc::clone(shared),
        ip,
    })
}

struct ActiveSessionHandle {
    session_id: u64,
    device_id: String,
    device_name: String,
    has_aec: Option<bool>,
    mic_mute: MicMuteTracker,
    announce: Option<Arc<CupAnnounceChannel>>,
    disconnect_tx: watch::Sender<Option<(ErrorCode, &'static str)>>,
    abort_handle: tokio::task::AbortHandle,
}

fn kick_session(sess: ActiveSessionHandle, code: ErrorCode, reason: &'static str) {
    let _ = sess.disconnect_tx.send(Some((code, reason)));
    let abort_handle = sess.abort_handle;
    match tokio::runtime::Handle::try_current() {
        Ok(rt) => {
            rt.spawn(async move {
                tokio::time::sleep(UNPAIR_ABORT_GRACE).await;
                abort_handle.abort();
            });
        }
        Err(_) => {
            abort_handle.abort();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AcceptErrorAction {
    Continue,
    Backoff,
}

pub(crate) fn classify_accept_error(err: &std::io::Error) -> AcceptErrorAction {
    if err.kind() == std::io::ErrorKind::OutOfMemory {
        return AcceptErrorAction::Backoff;
    }
    match err.raw_os_error() {
        #[cfg(unix)]
        Some(23 | 24 | 12 | 55 | 105) => AcceptErrorAction::Backoff,
        #[cfg(windows)]
        Some(10024 | 10055 | 14 | 8) => AcceptErrorAction::Backoff,
        _ => AcceptErrorAction::Continue,
    }
}

trait AcceptSource: Send + 'static {
    type Stream: Send + 'static;
    fn accept_next(
        &mut self,
    ) -> Pin<Box<dyn Future<Output = std::io::Result<(Self::Stream, SocketAddr)>> + Send + '_>>;
}

impl AcceptSource for TcpListener {
    type Stream = TcpStream;

    fn accept_next(
        &mut self,
    ) -> Pin<Box<dyn Future<Output = std::io::Result<(Self::Stream, SocketAddr)>> + Send + '_>>
    {
        Box::pin(self.accept())
    }
}

struct ListenerAliveGuard {
    shared: Arc<ServerShared>,
}

impl Drop for ListenerAliveGuard {
    fn drop(&mut self) {
        self.shared.listener_alive.store(false, Ordering::SeqCst);
        emit_status_snapshot(&self.shared);
    }
}

struct SessionCleanupGuard {
    shared: Arc<ServerShared>,
    session_id: u64,
    awake_acquired: bool,
    mcp_cleanup: Option<(Arc<McpClientRegistry>, Arc<BodyLinkMcpClient>)>,
    mcp_init_abort: Option<tokio::task::AbortHandle>,
    mcp_mux_abort: Option<tokio::task::AbortHandle>,
}

impl Drop for SessionCleanupGuard {
    fn drop(&mut self) {
        if let Some(abort) = self.mcp_init_abort.take() {
            abort.abort();
        }
        if let Some(abort) = self.mcp_mux_abort.take() {
            abort.abort();
        }
        if let Some((registry, client)) = self.mcp_cleanup.take() {
            client.mark_closed();
            registry.unregister_dynamic(CUP_MCP_SERVER_NAME, self.session_id);
            if let Ok(rt) = tokio::runtime::Handle::try_current() {
                rt.spawn(async move {
                    client.close_now("phiên cốc đã đóng").await;
                });
            }
        }
        let cleared = {
            let mut active = self
                .shared
                .active_session
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(curr) = active.as_ref()
                && curr.session_id == self.session_id
            {
                *active = None;
                true
            } else {
                false
            }
        };
        if self.awake_acquired
            && let Err(err) = self.shared.sleep_inhibitor.release_awake_lock()
        {
            warn!("không giải phóng được awake lock khi đóng phiên Body Link: {err}");
        }
        if cleared {
            emit_status_snapshot(&self.shared);
        }
    }
}

/// Chuẩn hoá và kiểm an toàn host quảng bá trong URI QR ghép đôi (`N8`).
///
/// Chặn địa chỉ không xác định (`0.0.0.0`, `::`), ký tự điều khiển / chèn tham số URI,
/// hậu tố `:port`, và bọc ngoặc vuông `[...]` cho địa chỉ IPv6.
pub fn resolve_qr_host(
    host_override: Option<&str>,
    advertise_host: Option<&str>,
    local_addr: SocketAddr,
) -> Result<String, String> {
    let chosen = host_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| advertise_host.map(str::trim).filter(|s| !s.is_empty()));

    let candidate = match chosen {
        Some(raw) => raw.to_string(),
        None => local_addr.ip().to_string(),
    };

    if candidate.is_empty()
        || candidate.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(c, '?' | '&' | '#' | '/' | '\\' | '@' | '%' | '=')
        })
    {
        return Err("host quảng bá QR chứa ký tự không hợp lệ".to_string());
    }

    let ip_str = candidate
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(candidate.as_str());
    if let Ok(ip) = ip_str.parse::<IpAddr>() {
        if ip.is_unspecified() {
            return Err(format!(
                "không thể quảng bá địa chỉ không xác định '{ip}' trong mã QR; hãy truyền host cụ thể hoặc đặt LIVA_CUP_ADVERTISE_HOST"
            ));
        }
        return Ok(match ip {
            IpAddr::V4(v4) => v4.to_string(),
            IpAddr::V6(v6) => format!("[{v6}]"),
        });
    }

    if candidate.contains(':') || candidate.contains('[') || candidate.contains(']') {
        return Err(
            "host quảng bá QR không hợp lệ (không đính kèm cổng hoặc dấu ngoặc ngoài IPv6)"
                .to_string(),
        );
    }
    if candidate.len() > 253
        || candidate.starts_with('.')
        || candidate.ends_with('.')
        || candidate.contains("..")
    {
        return Err("tên miền quảng bá QR không hợp lệ".to_string());
    }
    let valid_labels = candidate.split('.').all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    });
    if !valid_labels {
        return Err("tên miền quảng bá QR chứa ký tự không hợp lệ".to_string());
    }
    Ok(candidate)
}

struct PairedDevicesState {
    entries: HashMap<String, PairedDeviceEntry>,
    dirty: bool,
    revision: u64,
}

#[cfg(test)]
type SaveHook = Arc<dyn Fn() + Send + Sync>;

pub(crate) struct ServerShared {
    config: CupConfig,
    local_addr: SocketAddr,
    identity: SelfSignedIdentity,
    store: CupTrustStore,
    pairing: Mutex<CupPairingState>,
    paired_devices: Mutex<PairedDevicesState>,
    active_session: Mutex<Option<ActiveSessionHandle>>,
    last_presence: Mutex<Option<PresenceSnapshot>>,
    next_session_id: AtomicU64,
    status_seq: AtomicU64,
    status_emit_lock: Mutex<()>,
    status_tx: broadcast::Sender<CupStatus>,
    listener_alive: AtomicBool,
    conn_semaphore: Arc<Semaphore>,
    per_ip_connections: Mutex<HashMap<IpAddr, usize>>,
    warn_limiter: WarnRateLimiter,
    reconnect_limiter: DeviceReconnectLimiter,
    store_io_lock: Arc<Mutex<()>>,
    shutdown_tx: watch::Sender<bool>,
    sleep_inhibitor: Arc<dyn SleepInhibitor>,
    sleep_unsupported_logged: AtomicBool,
    lan_fallback_reason: Option<String>,
    #[cfg(test)]
    save_hook: Mutex<Option<SaveHook>>,
    app_state: Option<Arc<AppState>>,
    voice_route: Arc<VoiceRouteController>,
    dropped_mic_chunks: Arc<AtomicU64>,
    #[cfg(any(test, feature = "test-voice-hooks"))]
    test_voice_hooks: Option<crate::webrtc::pipeline::TestVoiceHooks>,
    #[cfg(any(test, feature = "test-voice-hooks"))]
    test_mic_delay: Option<Duration>,
    #[cfg(any(test, feature = "test-voice-hooks"))]
    test_default_aec_on: bool,
}

/// Handle điều khiển vòng đời/ghép đôi/trạng thái cho thực thể máy chủ Cốc đang chạy.
#[derive(Clone)]
pub struct CupHandle {
    shared: Arc<ServerShared>,
}

impl fmt::Debug for CupHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CupHandle")
            .field("local_addr", &self.shared.local_addr)
            .field(
                "server_fingerprint",
                &self.shared.identity.fingerprint_hex(),
            )
            .finish()
    }
}

fn build_status_snapshot(shared: &ServerShared) -> CupStatus {
    let pairing_open = {
        let pairing = shared
            .pairing
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        pairing.is_open(Instant::now())
    };
    let (connected, active_device_id, active_device_name, mic_muted, mic_mute_seq) = {
        let active = shared
            .active_session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match active.as_ref() {
            Some(s) => (
                true,
                Some(s.device_id.clone()),
                Some(s.device_name.clone()),
                s.mic_mute.mic_muted(),
                s.mic_mute.last_seq(),
            ),
            None => (false, None, None, None, None),
        }
    };
    let mut paired_devices: Vec<PairedDeviceSummary> = {
        let paired = shared
            .paired_devices
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        paired
            .entries
            .values()
            .map(|entry| PairedDeviceSummary {
                device_id: entry.record.device_id.clone(),
                device_name: entry.record.device_name.clone(),
                client_cert_fingerprint: liva_body_link::fingerprint_to_hex(
                    &entry.record.client_cert_sha256,
                ),
                paired_at_ms: entry.paired_at_ms,
            })
            .collect()
    };
    paired_devices.sort_by(|a, b| a.device_id.cmp(&b.device_id));
    let last_presence = shared
        .last_presence
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();

    CupStatus {
        enabled: true,
        running: shared.listener_alive.load(Ordering::SeqCst) && !*shared.shutdown_tx.borrow(),
        bind_addr: Some(shared.local_addr.to_string()),
        server_fingerprint: Some(shared.identity.fingerprint_hex()),
        connected,
        active_device_id,
        active_device_name,
        pairing_open,
        paired_devices,
        last_presence,
        mic_muted,
        mic_mute_seq,
        status_seq: shared.status_seq.load(Ordering::SeqCst),
        startup_error: None,
        lan_fallback_reason: shared.lan_fallback_reason.clone(),
    }
}

fn emit_status_snapshot(shared: &ServerShared) {
    // Tuần tự hoá toàn bộ đọc trạng thái + tăng status_seq + gửi broadcast (M1) để:
    // 1. CupHandle::status() không bao giờ đọc phải ảnh chụp rách (trạng thái cũ + status_seq mới);
    // 2. Các luồng đồng thời không gửi status_seq ngược thứ tự lên kênh broadcast.
    let _emit_guard = shared
        .status_emit_lock
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let is_global = super::is_global_cup_server_ptr(shared as *const ServerShared);
    let _global_pub = is_global.then(super::lock_global_status_publish);
    let seq = super::next_cup_status_seq();
    shared.status_seq.store(seq, Ordering::SeqCst);
    let mut snapshot = build_status_snapshot(shared);
    snapshot.status_seq = seq;
    let _ = shared.status_tx.send(snapshot.clone());
    if is_global {
        super::publish_global_cup_status_locked(snapshot);
    }
}

impl CupHandle {
    pub(crate) fn server_ptr(&self) -> *const ServerShared {
        Arc::as_ptr(&self.shared)
    }

    pub(crate) fn refresh_and_publish_status(&self) {
        emit_status_snapshot(&self.shared);
    }

    /// Đăng ký kênh broadcast FIFO nhận mọi cập nhật [`CupStatus`] từ thực thể máy chủ Cốc này (M38).
    pub fn subscribe_status(&self) -> broadcast::Receiver<CupStatus> {
        self.shared.status_tx.subscribe()
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.shared.local_addr
    }

    pub fn voice_route_controller(&self) -> Arc<VoiceRouteController> {
        Arc::clone(&self.shared.voice_route)
    }

    pub fn active_session_has_aec(&self) -> Option<bool> {
        let active = self.shared.active_session.lock().expect("active mutex");
        active.as_ref().and_then(|s| s.has_aec)
    }

    pub fn dropped_mic_chunks(&self) -> u64 {
        self.shared.dropped_mic_chunks.load(Ordering::Relaxed)
    }

    pub fn server_fingerprint(&self) -> CertFingerprint {
        self.shared.identity.fingerprint()
    }

    pub fn server_fingerprint_hex(&self) -> String {
        self.shared.identity.fingerprint_hex()
    }

    #[doc(hidden)]
    pub fn warn_rate_stats(&self) -> (u64, u64) {
        self.shared.warn_limiter.stats()
    }

    pub fn status(&self) -> CupStatus {
        let _emit_guard = self
            .shared
            .status_emit_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        build_status_snapshot(&self.shared)
    }

    /// Mở cửa sổ ghép đôi SPAKE2 (TTL mặc định 120 s, chỉ 1 lần thử) và tạo mã 6 số + URI QR.
    pub fn pair_start(&self, host_override: Option<&str>) -> Result<PairingTicket, String> {
        // Kiểm tra & chuẩn hoá host trước khi mở cửa sổ ghép đôi để lỗi nhập không mở TTL vô ích (N8).
        let host = resolve_qr_host(
            host_override,
            self.shared.config.advertise_host.as_deref(),
            self.shared.local_addr,
        )?;
        let ttl = self.shared.config.pairing_ttl;
        let code = {
            let mut pairing = self.shared.pairing.lock().expect("pairing mutex");
            pairing.open(ttl)
        };
        let fp = self.shared.identity.fingerprint();
        let qr_uri = Zeroizing::new(
            format_pairing_qr_uri(&host, self.shared.local_addr.port(), &fp, &code)
                .map_err(|e| format!("không tạo được URI QR ghép đôi: {e}"))?,
        );
        emit_status_snapshot(&self.shared);
        Ok(PairingTicket {
            code,
            qr_uri,
            expires_in_secs: ttl.as_secs().max(1),
            server_fingerprint: self.shared.identity.fingerprint_hex(),
            bind_addr: self.shared.local_addr.to_string(),
        })
    }

    /// Đóng ngay cửa sổ ghép đôi đang mở và huỷ lượt ghép SPAKE2 đang diễn ra (nếu có).
    pub fn pair_cancel(&self) -> bool {
        let was_open = {
            let mut pairing = self.shared.pairing.lock().expect("pairing mutex");
            pairing.close()
        };
        if was_open {
            emit_status_snapshot(&self.shared);
        }
        was_open
    }

    fn unpair_in_memory(&self, target_device_id: Option<&str>) -> (Vec<String>, bool, bool) {
        let (removed_device_ids, needs_save) = {
            let mut paired = self.shared.paired_devices.lock().expect("paired mutex");
            let mut removed = Vec::new();
            match target_device_id {
                Some(id) => {
                    if paired.entries.remove(id).is_some() {
                        removed.push(id.to_string());
                    }
                }
                None => {
                    removed.extend(paired.entries.keys().cloned());
                    removed.sort();
                    paired.entries.clear();
                }
            }
            if !removed.is_empty() {
                paired.dirty = true;
                paired.revision = paired.revision.wrapping_add(1);
            }
            (removed, paired.dirty)
        };
        self.shared.reconnect_limiter.remove(target_device_id);

        let kicked = {
            let mut active = self.shared.active_session.lock().expect("active mutex");
            let matches = active.as_ref().is_some_and(|sess| match target_device_id {
                Some(target) => sess.device_id == target,
                None => true,
            });
            if matches { active.take() } else { None }
        };
        let disconnected_active = if let Some(sess) = kicked {
            kick_session(
                sess,
                ErrorCode::ErrUnauthorized,
                "thiết bị vừa bị gỡ ghép đôi (unpair)",
            );
            true
        } else {
            false
        };
        (removed_device_ids, disconnected_active, needs_save)
    }

    /// Gỡ ghép đôi thiết bị (`Some(id)` hoặc tất cả nếu `None`):
    /// xoá khỏi `paired_devices` trong RAM trước (`R1`), ngắt ngay phiên đang hoạt động,
    /// rồi mới lưu `cup_trust.enc` với cờ bẩn `dirty` (`N4`, không giữ `paired_devices` mutex khi `fsync`).
    ///
    /// Lưu ý: lịch sử hội thoại `cup-{device_id}` trong SQLite được **giữ nguyên**, không tự động xoá.
    pub fn unpair(&self, target_device_id: Option<&str>) -> Result<UnpairOutcome, String> {
        let (removed_device_ids, disconnected_active, needs_save) =
            self.unpair_in_memory(target_device_id);

        if needs_save {
            persist_dirty_paired_devices(&self.shared)?;
        }

        info!(
            removed_count = removed_device_ids.len(),
            disconnected_active, "đã thực thi cup:unpair"
        );
        Ok(UnpairOutcome {
            removed_device_ids,
            disconnected_active,
        })
    }

    /// Phiên bản bất đồng bộ của [`CupHandle::unpair`] dùng `tokio::task::spawn_blocking`
    /// để không chặn luồng worker async và không giữ `std::sync::Mutex` trong lúc `fsync` (`N13`).
    ///
    /// Lưu ý: lịch sử hội thoại `cup-{device_id}` trong SQLite được **giữ nguyên**, không tự động xoá.
    pub async fn unpair_async(
        &self,
        target_device_id: Option<&str>,
    ) -> Result<UnpairOutcome, String> {
        let (removed_device_ids, disconnected_active, needs_save) =
            self.unpair_in_memory(target_device_id);

        if needs_save {
            let shared = Arc::clone(&self.shared);
            tokio::task::spawn_blocking(move || persist_dirty_paired_devices(&shared))
                .await
                .map_err(|e| format!("tác vụ lưu cup_trust.enc bị gián đoạn: {e}"))??;
        }

        info!(
            removed_count = removed_device_ids.len(),
            disconnected_active, "đã thực thi cup:unpair"
        );
        emit_status_snapshot(&self.shared);
        Ok(UnpairOutcome {
            removed_device_ids,
            disconnected_active,
        })
    }

    fn active_announce_channel(&self) -> Option<Arc<CupAnnounceChannel>> {
        let active = self
            .shared
            .active_session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        active.as_ref().and_then(|s| s.announce.clone())
    }

    /// Đánh dấu thủ công trạng thái lượt hội thoại đang chạy trên phiên Cốc hiện tại
    /// (phục vụ kiểm thử hoặc bộ điều phối bên ngoài chặn chen thông báo ngoài lượt — K28).
    pub fn set_turn_active_override(&self, active: bool) -> bool {
        if let Some(ch) = self.active_announce_channel() {
            ch.set_manual_turn_active(active);
            true
        } else {
            false
        }
    }

    /// Phát trực tiếp PCM đã tổng hợp ra loa Cốc **ngoài lượt hội thoại** (K28 / BL-03).
    /// Bắt buộc đủ 3 điều kiện: `cfg.enabled`, Cốc đang nối, và không có lượt hội thoại nào đang chạy.
    pub async fn announce_pcm(
        &self,
        samples: &[f32],
        sample_rate: u32,
        detail: Option<String>,
        cfg: CupAnnounceConfig,
    ) -> CupAnnounceOutcome {
        if !cfg.enabled {
            return CupAnnounceOutcome::SkippedDisabled;
        }
        let Some(ch) = self.active_announce_channel() else {
            return CupAnnounceOutcome::SkippedDisconnected;
        };
        ch.send_pcm(samples, sample_rate, detail).await
    }

    /// Phát một câu thông báo ra loa Cốc ngoài lượt hội thoại bằng TTS sẵn có trong [`AppState`].
    pub async fn announce_text(
        &self,
        state: &Arc<AppState>,
        text: &str,
        cfg: CupAnnounceConfig,
    ) -> CupAnnounceOutcome {
        if !cfg.enabled {
            return CupAnnounceOutcome::SkippedDisabled;
        }
        let clean = sanitize_announcement_text(text);
        if clean.is_empty() {
            return CupAnnounceOutcome::SkippedEmptyText;
        }
        let Some(ch) = self.active_announce_channel() else {
            return CupAnnounceOutcome::SkippedDisconnected;
        };
        if ch.is_conversation_active() {
            return CupAnnounceOutcome::SkippedBusyTurn;
        }
        let (samples, sample_rate) = match synthesize_tts_for_announce(state, &clean).await {
            Ok(pcm) => pcm,
            Err(outcome) => return outcome,
        };
        ch.send_pcm(&samples, sample_rate, Some("cup_announce".to_string()))
            .await
    }

    /// Phiên bản tiêm bộ tổng hợp TTS (dùng trong test tích hợp `liva-body-sim` không cần ONNX).
    /// Kiểm tra đủ 3 điều kiện TRƯỚC khi tổng hợp và kiểm tra lại bận lượt SAU khi tổng hợp (chống TOCTOU).
    pub async fn announce_text_with_synthesizer<F>(
        &self,
        text: &str,
        cfg: CupAnnounceConfig,
        synthesize: F,
    ) -> CupAnnounceOutcome
    where
        F: FnOnce(&str) -> Result<(Vec<f32>, u32), String> + Send + 'static,
    {
        if !cfg.enabled {
            return CupAnnounceOutcome::SkippedDisabled;
        }
        let clean = sanitize_announcement_text(text);
        if clean.is_empty() {
            return CupAnnounceOutcome::SkippedEmptyText;
        }
        let Some(ch) = self.active_announce_channel() else {
            return CupAnnounceOutcome::SkippedDisconnected;
        };
        if ch.is_conversation_active() {
            return CupAnnounceOutcome::SkippedBusyTurn;
        }
        let (samples, sample_rate) = match synthesize(&clean) {
            Ok(pcm) => pcm,
            Err(_) => return CupAnnounceOutcome::SkippedNoTts,
        };
        ch.send_pcm(&samples, sample_rate, Some("cup_announce".to_string()))
            .await
    }

    /// Yêu cầu dừng listener và mọi kết nối đang mở.
    pub fn request_shutdown(&self) {
        let _ = self.shared.shutdown_tx.send_replace(true);
        let kicked = {
            let mut active = self.shared.active_session.lock().expect("active mutex");
            active.take()
        };
        if let Some(sess) = kicked {
            kick_session(
                sess,
                ErrorCode::ErrSessionSuperseded,
                "máy chủ LIVA Body Link đang tắt",
            );
        }
        emit_status_snapshot(&self.shared);
    }
}

async fn run_accept_loop<A, F, Fut>(
    mut source: A,
    shared: Arc<ServerShared>,
    mut shutdown_rx: watch::Receiver<bool>,
    mut on_accept: F,
) where
    A: AcceptSource,
    F: FnMut(A::Stream, SocketAddr, ConnectionPermits, Arc<ServerShared>) -> Fut,
    Fut: Future<Output = ()> + Send + 'static,
{
    let _alive_guard = ListenerAliveGuard {
        shared: Arc::clone(&shared),
    };
    let dispatch = tracing::dispatcher::get_default(|d| d.clone());
    let mut backoff = ACCEPT_BACKOFF_MIN;

    loop {
        tokio::select! {
            biased;
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    break;
                }
            }
            accept_res = source.accept_next() => {
                match accept_res {
                    Ok((stream, peer_addr)) => {
                        backoff = ACCEPT_BACKOFF_MIN;
                        let Ok(global_permit) = Arc::clone(&shared.conn_semaphore).try_acquire_owned() else {
                            if let Some(suppressed) = shared.warn_limiter.should_emit(Instant::now()) {
                                warn!(%peer_addr, suppressed, "vượt trần kết nối đồng thời Body Link; đóng TCP sớm");
                            }
                            drop(stream);
                            continue;
                        };
                        let Some(ip_permit) = try_acquire_ip_connection(&shared, peer_addr.ip()) else {
                            if let Some(suppressed) = shared.warn_limiter.should_emit(Instant::now()) {
                                warn!(%peer_addr, suppressed, "vượt trần kết nối theo IP Body Link; đóng TCP sớm");
                            }
                            drop(global_permit);
                            drop(stream);
                            continue;
                        };
                        let permits = ConnectionPermits {
                            _global: global_permit,
                            _per_ip: ip_permit,
                        };
                        let fut = on_accept(stream, peer_addr, permits, Arc::clone(&shared));
                        tokio::spawn(WithDispatchFuture::new(dispatch.clone(), fut));
                    }
                    Err(e) => {
                        if let Some(suppressed) = shared.warn_limiter.should_emit(Instant::now()) {
                            warn!(suppressed, "lỗi accept Body Link listener (giữ nguyên listener): {e}");
                        }

                        let wait = match classify_accept_error(&e) {
                            AcceptErrorAction::Backoff => {
                                let w = backoff;
                                backoff = (backoff * 2).min(ACCEPT_BACKOFF_MAX);
                                w
                            }
                            AcceptErrorAction::Continue => ACCEPT_CONTINUE_FLOOR,
                        };
                        tokio::select! {
                            biased;
                            changed = shutdown_rx.changed() => {
                                if changed.is_err() || *shutdown_rx.borrow() {
                                    break;
                                }
                            }
                            _ = tokio::time::sleep(wait) => {}
                        }
                    }
                }
            }
        }
    }
}

/// Máy chủ TLS 1.3 Body Link v1 sở hữu listener background task.
pub struct CupServer {
    handle: CupHandle,
    accept_task: Option<JoinHandle<()>>,
}

impl CupServer {
    /// Khởi động máy chủ Body Link v1 TLS 1.3 trên [`CupConfig::bind_addr`] với adapter OS mặc định.
    pub async fn start(cfg: CupConfig, crypto: EncryptionEngine) -> Result<Self, String> {
        Self::start_with_options(cfg, crypto, CupServerOptions::default()).await
    }

    /// Khởi động máy chủ Body Link v1 TLS 1.3 kèm [`CupServerOptions`] (nối `AppState` B6b)
    /// và adapter OS mặc định (tường lửa Private LAN + `SleepInhibitor` C22).
    pub async fn start_with_options(
        cfg: CupConfig,
        crypto: EncryptionEngine,
        options: CupServerOptions,
    ) -> Result<Self, String> {
        let firewall: Arc<dyn FirewallGuard> =
            if !cfg.bind_addr.ip().is_loopback() && cfg.enforce_private_lan_guard {
                default_firewall_guard()
                    .map_err(|e| format!("không khởi tạo được FirewallGuard Body Link: {e}"))?
            } else {
                Arc::new(UnsupportedPlatform)
            };
        let sleep_inhibitor = default_sleep_inhibitor();
        let net_provider = default_network_profile_provider();
        Self::start_with_platform_and_options(
            cfg,
            crypto,
            firewall,
            sleep_inhibitor,
            net_provider,
            options,
        )
        .await
    }

    /// Khởi động máy chủ Body Link v1 với các adapter nền tảng tiêm vào (dùng cho test tích hợp
    /// mô phỏng UAC Cancel, profile mạng Public/Private và kiểm đếm `SleepInhibitor`).
    pub async fn start_with_platform(
        cfg: CupConfig,
        crypto: EncryptionEngine,
        firewall: Arc<dyn FirewallGuard>,
        sleep_inhibitor: Arc<dyn SleepInhibitor>,
        net_provider: Arc<dyn NetworkProfileProvider>,
    ) -> Result<Self, String> {
        Self::start_with_platform_and_options(
            cfg,
            crypto,
            firewall,
            sleep_inhibitor,
            net_provider,
            CupServerOptions::default(),
        )
        .await
    }

    /// Khởi động máy chủ Body Link v1 với cả adapter nền tảng C22 và [`CupServerOptions`] B6b.
    pub async fn start_with_platform_and_options(
        cfg: CupConfig,
        crypto: EncryptionEngine,
        firewall: Arc<dyn FirewallGuard>,
        sleep_inhibitor: Arc<dyn SleepInhibitor>,
        net_provider: Arc<dyn NetworkProfileProvider>,
        options: CupServerOptions,
    ) -> Result<Self, String> {
        if cfg.max_concurrent_connections == 0 {
            return Err("max_concurrent_connections phải >= 1".to_string());
        }
        if cfg.max_connections_per_ip == 0 {
            return Err("max_connections_per_ip phải >= 1".to_string());
        }
        if cfg.max_reconnects_per_device_window == 0 {
            return Err("max_reconnects_per_device_window phải >= 1".to_string());
        }

        let mut effective_bind_addr = cfg.bind_addr;
        let mut lan_fallback_reason: Option<String> = None;

        if !cfg.bind_addr.ip().is_loopback() && cfg.enforce_private_lan_guard {
            validate_explicit_private_bind(cfg.bind_addr, net_provider.as_ref())
                .map_err(|e| e.to_string())?;

            match firewall.ensure_private_port_allowed(cfg.bind_addr.port()) {
                Ok(()) => {}
                Err(err) if is_uac_cancelled_error(&err) && cfg.fallback_loopback_on_uac_cancel => {
                    let reason = err.to_string();
                    let fallback =
                        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), cfg.bind_addr.port());
                    warn!(
                        requested = %cfg.bind_addr,
                        %fallback,
                        "Người dùng bấm Cancel ở hộp thoại UAC tường lửa Body Link; giữ máy chủ ở loopback: {reason}"
                    );
                    effective_bind_addr = fallback;
                    lan_fallback_reason = Some(reason);
                }
                Err(err) => {
                    return Err(format!(
                        "không mở được quy tắc tường lửa Private LAN cho Body Link (từ chối mở socket LAN): {err}"
                    ));
                }
            }
        }

        let trust_path = cfg.trust_store_path.clone();
        let (store, identity, paired_devices) =
            tokio::task::spawn_blocking(move || CupTrustStore::load_or_init(trust_path, crypto))
                .await
                .map_err(|e| format!("tác vụ nạp cup_trust.enc bị gián đoạn: {e}"))??;

        let tls_cfg = build_server_config(&identity, ClientCertPolicy::AnySelfSignedWithKeyProof)
            .map_err(|e| format!("không dựng được cấu hình TLS 1.3 Body Link: {e}"))?;
        let acceptor = TlsAcceptor::from(tls_cfg);

        let listener = TcpListener::bind(effective_bind_addr)
            .await
            .map_err(|e| format!("không bind được Body Link tại {effective_bind_addr}: {e}"))?;
        let local_addr = listener
            .local_addr()
            .map_err(|e| format!("không lấy được local_addr Body Link: {e}"))?;

        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let (status_tx, _) = broadcast::channel(64);
        let voice_route = options
            .voice_route
            .unwrap_or_else(VoiceRouteController::global_arc);
        let shared = Arc::new(ServerShared {
            conn_semaphore: Arc::new(Semaphore::new(cfg.max_concurrent_connections)),
            per_ip_connections: Mutex::new(HashMap::new()),
            warn_limiter: WarnRateLimiter::new(cfg.warn_log_interval),
            reconnect_limiter: DeviceReconnectLimiter::new(
                cfg.max_reconnects_per_device_window,
                cfg.device_reconnect_window,
            ),
            store_io_lock: Arc::new(Mutex::new(())),
            #[cfg(test)]
            save_hook: Mutex::new(None),
            config: cfg,
            local_addr,
            identity,
            store,
            pairing: Mutex::new(CupPairingState::new()),
            paired_devices: Mutex::new(PairedDevicesState {
                entries: paired_devices,
                dirty: false,
                revision: 0,
            }),
            active_session: Mutex::new(None),
            last_presence: Mutex::new(None),
            next_session_id: AtomicU64::new(1),
            status_seq: AtomicU64::new(crate::cup::next_cup_status_seq()),
            status_emit_lock: Mutex::new(()),
            status_tx,
            listener_alive: AtomicBool::new(true),
            shutdown_tx,
            sleep_inhibitor,
            sleep_unsupported_logged: AtomicBool::new(false),
            lan_fallback_reason,
            app_state: options.app_state,
            voice_route,
            dropped_mic_chunks: Arc::new(AtomicU64::new(0)),
            #[cfg(any(test, feature = "test-voice-hooks"))]
            test_voice_hooks: options.test_voice_hooks,
            #[cfg(any(test, feature = "test-voice-hooks"))]
            test_mic_delay: options.test_mic_delay,
            #[cfg(any(test, feature = "test-voice-hooks"))]
            test_default_aec_on: options.test_default_aec_on,
        });

        let dispatch = tracing::dispatcher::get_default(|d| d.clone());
        let accept_shared = Arc::clone(&shared);
        let accept_task = tokio::spawn(WithDispatchFuture::new(dispatch, async move {
            run_accept_loop(
                listener,
                accept_shared,
                shutdown_rx,
                move |tcp, peer_addr, permit, conn_shared| {
                    let conn_acceptor = acceptor.clone();
                    let log_shared = Arc::clone(&conn_shared);
                    async move {
                        let _permit = permit;
                        let _ = tcp.set_nodelay(true);
                        if let Err(err) =
                            handle_tls_connection(tcp, peer_addr, conn_acceptor, conn_shared).await
                            && let Some(suppressed) =
                                log_shared.warn_limiter.should_emit(Instant::now())
                        {
                            warn!(%peer_addr, suppressed, "phiên Body Link kết thúc: {err}");
                        }
                    }
                },
            )
            .await;
        }));

        info!(
            %local_addr,
            server_fp = %shared.identity.fingerprint_hex(),
            "LIVA Body Link server (TLS 1.3) đã khởi động"
        );
        Ok(Self {
            handle: CupHandle { shared },
            accept_task: Some(accept_task),
        })
    }

    pub fn handle(&self) -> CupHandle {
        self.handle.clone()
    }

    /// Dừng sạch server và đợi listener thoát.
    pub async fn shutdown(mut self) {
        self.handle.request_shutdown();
        if let Some(task) = self.accept_task.take() {
            task.abort();
            let _ = task.await;
        }
    }
}

impl Drop for CupServer {
    fn drop(&mut self) {
        self.handle.request_shutdown();
        if let Some(task) = self.accept_task.take() {
            task.abort();
        }
    }
}

#[cfg(test)]
fn run_save_hook(shared: &ServerShared) {
    let hook = shared
        .save_hook
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    if let Some(cb) = hook {
        cb();
    }
}

fn persist_dirty_paired_devices(shared: &ServerShared) -> Result<(), String> {
    let _io_guard = shared
        .store_io_lock
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let (snapshot, snap_rev) = {
        let paired = shared.paired_devices.lock().expect("paired mutex");
        if !paired.dirty {
            return Ok(());
        }
        (paired.entries.clone(), paired.revision)
    };
    #[cfg(test)]
    run_save_hook(shared);
    shared.store.save(&shared.identity, &snapshot)?;
    let mut paired = shared.paired_devices.lock().expect("paired mutex");
    if paired.revision == snap_rev {
        paired.dirty = false;
    }
    Ok(())
}

enum PairingCommitError {
    Cancelled,
    SaveFailed(String),
}

fn commit_pairing_blocking(
    shared: &ServerShared,
    generation: u64,
    entry: PairedDeviceEntry,
) -> Result<(), PairingCommitError> {
    let dev_id = entry.record.device_id.clone();
    let _io_guard = shared
        .store_io_lock
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    {
        let pairing = shared.pairing.lock().expect("pairing mutex");
        if !pairing.is_in_flight_active(generation) {
            return Err(PairingCommitError::Cancelled);
        }
    }
    let (snapshot, base_rev) = {
        let paired = shared.paired_devices.lock().expect("paired mutex");
        let mut snap = paired.entries.clone();
        snap.insert(dev_id.clone(), entry.clone());
        (snap, paired.revision)
    };

    #[cfg(test)]
    run_save_hook(shared);
    {
        let pairing = shared.pairing.lock().expect("pairing mutex");
        if !pairing.is_in_flight_active(generation) {
            return Err(PairingCommitError::Cancelled);
        }
    }

    shared
        .store
        .save(&shared.identity, &snapshot)
        .map_err(PairingCommitError::SaveFailed)?;

    enum CommitResolution {
        CommittedClean,
        ReconcileAndSave(HashMap<String, PairedDeviceEntry>, u64),
        CancelledRollback(HashMap<String, PairedDeviceEntry>, u64),
    }

    let resolution = {
        let mut pairing = shared.pairing.lock().expect("pairing mutex");
        let mut paired = shared.paired_devices.lock().expect("paired mutex");
        if !pairing.complete_in_flight(generation) {
            paired.dirty = true;
            CommitResolution::CancelledRollback(paired.entries.clone(), paired.revision)
        } else {
            let rev_changed = paired.revision != base_rev;
            paired.entries.insert(dev_id, entry);
            paired.revision = paired.revision.wrapping_add(1);
            if !rev_changed && !paired.dirty {
                paired.dirty = false;
                CommitResolution::CommittedClean
            } else {
                paired.dirty = true;
                CommitResolution::ReconcileAndSave(paired.entries.clone(), paired.revision)
            }
        }
    };

    match resolution {
        CommitResolution::CommittedClean => Ok(()),
        CommitResolution::ReconcileAndSave(reconciled, rev) => {
            shared
                .store
                .save(&shared.identity, &reconciled)
                .map_err(PairingCommitError::SaveFailed)?;
            let mut paired = shared.paired_devices.lock().expect("paired mutex");
            if paired.revision == rev {
                paired.dirty = false;
            }
            Ok(())
        }
        CommitResolution::CancelledRollback(rollback, rev) => {
            if shared.store.save(&shared.identity, &rollback).is_ok() {
                let mut paired = shared.paired_devices.lock().expect("paired mutex");
                if paired.revision == rev {
                    paired.dirty = false;
                }
            }
            Err(PairingCommitError::Cancelled)
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

async fn handle_tls_connection(
    tcp: TcpStream,
    peer_addr: SocketAddr,
    acceptor: TlsAcceptor,
    shared: Arc<ServerShared>,
) -> Result<(), String> {
    let tls_stream =
        match tokio::time::timeout(shared.config.tls_handshake_timeout, acceptor.accept(tcp)).await
        {
            Ok(Ok(stream)) => stream,
            Ok(Err(e)) => {
                if let Some(suppressed) = shared.warn_limiter.should_emit(Instant::now()) {
                    warn!(%peer_addr, suppressed, "từ chối bắt tay TLS 1.3: {e}");
                }
                return Ok(());
            }
            Err(_) => {
                if let Some(suppressed) = shared.warn_limiter.should_emit(Instant::now()) {
                    warn!(%peer_addr, suppressed, "quá hạn bắt tay TLS 1.3 Body Link");
                }
                return Ok(());
            }
        };

    if tls_stream.get_ref().1.alpn_protocol() != Some(ALPN_PROTOCOL) {
        if let Some(suppressed) = shared.warn_limiter.should_emit(Instant::now()) {
            warn!(
                %peer_addr,
                suppressed,
                alpn = ?tls_stream.get_ref().1.alpn_protocol().map(|a| String::from_utf8_lossy(a).into_owned()),
                "từ chối kết nối TLS thiếu hoặc sai ALPN liva-body-link/1"
            );
        }
        return Ok(());
    }

    let fp_cup = match extract_peer_fingerprint(tls_stream.get_ref().1.peer_certificates()) {
        Ok(fp) => fp,
        Err(e) => {
            if let Some(suppressed) = shared.warn_limiter.should_emit(Instant::now()) {
                warn!(%peer_addr, suppressed, "thiếu chứng chỉ client hợp lệ: {e}");
            }
            return Ok(());
        }
    };
    let peer = UnverifiedPairingPeer { fp_cup };

    let (mut reader, mut writer) = tokio::io::split(tls_stream);
    let mut read_buf = BytesMut::with_capacity(8192);
    let mut out_seq = 0u32;

    let first_res = tokio::time::timeout(
        shared.config.first_frame_timeout,
        read_envelope(&mut reader, &mut read_buf),
    )
    .await;

    let first_env = match first_res {
        Ok(Ok(Some(env))) => env,
        Ok(Ok(None)) => return Ok(()),
        Ok(Err(e)) => {
            if let Some(suppressed) = shared.warn_limiter.should_emit(Instant::now()) {
                warn!(%peer_addr, suppressed, "lỗi khung đầu Body Link: {e}");
            }
            send_error_and_close(
                &mut writer,
                &mut out_seq,
                ErrorCode::ErrInvalidFrame,
                "khung đầu Body Link không hợp lệ hoặc vượt giới hạn cho phép",
                None,
            )
            .await;
            return Ok(());
        }
        Err(_) => {
            send_error_and_close(
                &mut writer,
                &mut out_seq,
                ErrorCode::ErrHandshakeRequired,
                "quá hạn chờ khung đầu tiên (HELLO hoặc PAIR_START)",
                None,
            )
            .await;
            return Ok(());
        }
    };

    match first_env.message {
        BodyLinkMessage::PairStart(start) => {
            handle_pairing_connection(
                &mut reader,
                &mut writer,
                &mut read_buf,
                &mut out_seq,
                peer,
                start,
                first_env.seq_id,
                &shared,
            )
            .await
        }
        BodyLinkMessage::Hello(mut hello) => {
            let auth_res = authenticate_hello(&shared, peer, &hello);
            hello.auth_token.zeroize();
            let verified = match auth_res {
                Ok(v) => v,
                Err((code, msg)) => {
                    if let Some(suppressed) = shared.warn_limiter.should_emit(Instant::now()) {
                        warn!(%peer_addr, suppressed, ?code, "từ chối xác thực HELLO Body Link");
                    }
                    send_error_and_close(
                        &mut writer,
                        &mut out_seq,
                        code,
                        msg,
                        Some(first_env.seq_id),
                    )
                    .await;
                    return Ok(());
                }
            };
            if !shared
                .reconnect_limiter
                .check_and_record(&verified.device_id, Instant::now())
            {
                if let Some(suppressed) = shared.warn_limiter.should_emit(Instant::now()) {
                    warn!(
                        %peer_addr,
                        device_id = %verified.device_id,
                        suppressed,
                        "từ chối kết nối lại Body Link do vượt tần suất cho phép"
                    );
                }
                send_error_and_close(
                    &mut writer,
                    &mut out_seq,
                    ErrorCode::ErrBackpressure,
                    "thiết bị kết nối lại quá nhanh; vui lòng chờ trước khi thử lại",
                    Some(first_env.seq_id),
                )
                .await;
                return Ok(());
            }
            let hello_capabilities = hello.capabilities;
            let (abort_tx, abort_rx) = oneshot::channel();
            let dispatch = tracing::dispatcher::get_default(|d| d.clone());
            let sess_shared = Arc::clone(&shared);
            let seq_id = first_env.seq_id;
            let join = tokio::spawn(WithDispatchFuture::new(dispatch, async move {
                let Ok(abort_handle) = abort_rx.await else {
                    return Ok(());
                };
                run_authenticated_session(
                    reader,
                    writer,
                    read_buf,
                    out_seq,
                    peer_addr,
                    verified,
                    hello_capabilities,
                    seq_id,
                    sess_shared,
                    abort_handle,
                )
                .await
            }));
            let _ = abort_tx.send(join.abort_handle());
            match join.await {
                Ok(res) => res,
                Err(_) => Ok(()),
            }
        }
        _ => {
            send_error_and_close(
                &mut writer,
                &mut out_seq,
                ErrorCode::ErrHandshakeRequired,
                "khung đầu tiên bắt buộc phải là HELLO hoặc PAIR_START",
                Some(first_env.seq_id),
            )
            .await;
            Ok(())
        }
    }
}

fn authenticate_hello(
    shared: &ServerShared,
    peer: UnverifiedPairingPeer,
    hello: &Hello,
) -> Result<VerifiedCupPeer, (ErrorCode, &'static str)> {
    if hello.protocol_major != PROTOCOL_VERSION_MAJOR {
        return Err((
            ErrorCode::ErrUnsupportedVersion,
            "phiên bản giao thức HELLO không được hỗ trợ",
        ));
    }
    if validate_device_id(&hello.device_id).is_err() {
        return Err((
            ErrorCode::ErrInvalidFrame,
            "device_id trong HELLO không hợp lệ hoặc vượt quá 64 ký tự",
        ));
    }
    let paired = shared.paired_devices.lock().expect("paired mutex");
    if let Some(entry) = paired.entries.get(&hello.device_id) {
        let token_ok = verify_auth_token(&hello.auth_token, &entry.record.token_sha256);
        let fp_ok = ct_eq_32(&peer.fp_cup, &entry.record.client_cert_sha256);
        if token_ok && fp_ok {
            return Ok(VerifiedCupPeer {
                device_id: entry.record.device_id.clone(),
                device_name: entry.record.device_name.clone(),
                fp_cup: peer.fp_cup,
                token_sha256: entry.record.token_sha256,
            });
        }
    } else {
        // Giữ thời gian kiểm tra tương đồng khi device_id lạ.
        let _ = verify_auth_token(&hello.auth_token, &[0u8; 32]);
    }
    Err((
        ErrorCode::ErrUnauthorized,
        "thiết bị chưa ghép đôi, sai auth_token hoặc lệch vân tay chứng chỉ TLS",
    ))
}

#[allow(clippy::too_many_arguments)]
async fn handle_pairing_connection<S: AsyncRead + AsyncWrite + Unpin>(
    reader: &mut tokio::io::ReadHalf<S>,
    writer: &mut WriteHalf<S>,
    read_buf: &mut BytesMut,
    out_seq: &mut u32,
    peer: UnverifiedPairingPeer,
    start: PairStart,
    start_seq_id: u32,
    shared: &Arc<ServerShared>,
) -> Result<(), String> {
    if start.protocol_major != PROTOCOL_VERSION_MAJOR {
        send_error_and_close(
            writer,
            out_seq,
            ErrorCode::ErrUnsupportedVersion,
            "phiên bản giao thức ghép đôi không được hỗ trợ",
            Some(start_seq_id),
        )
        .await;
        return Ok(());
    }
    if validate_device_id(&start.device_id).is_err() {
        send_error_and_close(
            writer,
            out_seq,
            ErrorCode::ErrInvalidFrame,
            "device_id trong PAIR_START không hợp lệ hoặc vượt quá 64 ký tự",
            Some(start_seq_id),
        )
        .await;
        return Ok(());
    }

    let claim = {
        let mut pairing = shared.pairing.lock().expect("pairing mutex");
        pairing.claim_attempt(Instant::now())
    };
    let ClaimedPairingAttempt {
        code_digits,
        expires_at,
        generation,
        mut cancel_rx,
    } = match claim {
        Ok(pair) => pair,
        Err(code) => {
            let msg = match code {
                ErrorCode::ErrPairDisabled => "cửa sổ ghép đôi chưa được mở trên LIVA",
                _ => "mã ghép đôi đã hết hạn hoặc bị huỷ sau lần thử trước",
            };
            send_error_and_close(writer, out_seq, code, msg, Some(start_seq_id)).await;
            return Ok(());
        }
    };
    let _in_flight_guard = InFlightPairingGuard {
        shared: Arc::clone(shared),
        generation,
    };

    let respond_res = ServerPairingSession::respond(
        &code_digits,
        peer.fp_cup,
        shared.identity.fingerprint(),
        &start,
    );
    drop(code_digits);
    let (session, challenge) = match respond_res {
        Ok(pair) => pair,
        Err(err) => {
            if let Some(suppressed) = shared.warn_limiter.should_emit(Instant::now()) {
                warn!(suppressed, "lỗi vòng 1 SPAKE2 Body Link: {err}");
            }
            send_error_and_close(
                writer,
                out_seq,
                ErrorCode::ErrPairInvalid,
                "thông điệp ghép đôi SPAKE2 không hợp lệ",
                Some(start_seq_id),
            )
            .await;
            return Ok(());
        }
    };

    write_message_with_timeout(
        writer,
        out_seq,
        &BodyLinkMessage::PairChallenge(challenge),
        shared.config.session_write_timeout,
    )
    .await?;

    let Some(remaining) = expires_at.checked_duration_since(Instant::now()) else {
        send_error_and_close(
            writer,
            out_seq,
            ErrorCode::ErrPairLocked,
            "cửa sổ ghép đôi đã hết hạn trước bước PAIR_CONFIRM",
            None,
        )
        .await;
        return Ok(());
    };
    let confirm_wait = remaining.min(shared.config.pair_confirm_timeout);

    let confirm_env = if *cancel_rx.borrow() {
        send_error_and_close(
            writer,
            out_seq,
            ErrorCode::ErrPairDisabled,
            "lượt ghép đôi đã bị huỷ bởi người dùng",
            None,
        )
        .await;
        return Ok(());
    } else {
        tokio::select! {
            biased;
            _ = cancel_rx.changed() => {
                send_error_and_close(
                    writer,
                    out_seq,
                    ErrorCode::ErrPairDisabled,
                    "lượt ghép đôi đã bị huỷ bởi người dùng",
                    None,
                )
                .await;
                return Ok(());
            }
            res = tokio::time::timeout(confirm_wait, read_envelope(reader, read_buf)) => {
                match res {
                    Ok(Ok(Some(env))) => env,
                    Ok(Ok(None)) => return Ok(()),
                    Ok(Err(e)) => {
                        if let Some(suppressed) = shared.warn_limiter.should_emit(Instant::now()) {
                            warn!(suppressed, "lỗi đọc PAIR_CONFIRM Body Link: {e}");
                        }
                        send_error_and_close(
                            writer,
                            out_seq,
                            ErrorCode::ErrInvalidFrame,
                            "khung PAIR_CONFIRM không hợp lệ",
                            None,
                        )
                        .await;
                        return Ok(());
                    }
                    Err(_) => {
                        send_error_and_close(
                            writer,
                            out_seq,
                            ErrorCode::ErrPairLocked,
                            "quá hạn chờ PAIR_CONFIRM; mã ghép đôi đã bị huỷ",
                            None,
                        )
                        .await;
                        return Ok(());
                    }
                }
            }
        }
    };

    if *cancel_rx.borrow() {
        send_error_and_close(
            writer,
            out_seq,
            ErrorCode::ErrPairDisabled,
            "lượt ghép đôi đã bị huỷ bởi người dùng",
            Some(confirm_env.seq_id),
        )
        .await;
        return Ok(());
    }

    if Instant::now() > expires_at {
        send_error_and_close(
            writer,
            out_seq,
            ErrorCode::ErrPairLocked,
            "mã ghép đôi đã hết TTL khi nhận PAIR_CONFIRM",
            Some(confirm_env.seq_id),
        )
        .await;
        return Ok(());
    }

    let confirm = match confirm_env.message {
        BodyLinkMessage::PairConfirm(c) => c,
        _ => {
            send_error_and_close(
                writer,
                out_seq,
                ErrorCode::ErrPairInvalid,
                "chờ PAIR_CONFIRM ở vòng 2 SPAKE2",
                Some(confirm_env.seq_id),
            )
            .await;
            return Ok(());
        }
    };

    match session.verify_confirm(&confirm) {
        Ok((record, mut result)) => {
            let dev_id = record.device_id.clone();
            let entry = PairedDeviceEntry {
                record,
                paired_at_ms: now_ms(),
            };
            let shared_save = Arc::clone(shared);
            let commit_join = tokio::task::spawn_blocking(move || {
                commit_pairing_blocking(&shared_save, generation, entry)
            })
            .await;
            match commit_join {
                Ok(Ok(())) => {}
                Ok(Err(PairingCommitError::Cancelled)) => {
                    result.device_token.zeroize();
                    send_error_and_close(
                        writer,
                        out_seq,
                        ErrorCode::ErrPairDisabled,
                        "lượt ghép đôi đã bị huỷ bởi người dùng",
                        Some(confirm_env.seq_id),
                    )
                    .await;
                    return Ok(());
                }
                Ok(Err(PairingCommitError::SaveFailed(err))) => {
                    result.device_token.zeroize();
                    if let Some(suppressed) = shared.warn_limiter.should_emit(Instant::now()) {
                        warn!(
                            device_id = %dev_id,
                            suppressed,
                            "lỗi lưu kho tin cậy Body Link khi ghép đôi: {err}"
                        );
                    }
                    send_error_and_close(
                        writer,
                        out_seq,
                        ErrorCode::ErrInternal,
                        "không thể lưu trạng thái ghép đôi trên máy chủ",
                        Some(confirm_env.seq_id),
                    )
                    .await;
                    return Ok(());
                }
                Err(err) => {
                    result.device_token.zeroize();
                    if let Some(suppressed) = shared.warn_limiter.should_emit(Instant::now()) {
                        warn!(
                            device_id = %dev_id,
                            suppressed,
                            "tác vụ lưu kho tin cậy Body Link bị gián đoạn: {err}"
                        );
                    }
                    send_error_and_close(
                        writer,
                        out_seq,
                        ErrorCode::ErrInternal,
                        "lỗi nội bộ khi lưu trạng thái ghép đôi",
                        Some(confirm_env.seq_id),
                    )
                    .await;
                    return Ok(());
                }
            }

            // N6: ghép đôi lại cùng device_id phải ngắt phiên đang chạy để thu hồi thông tin xác thực cũ.
            let kicked = {
                let mut active = shared.active_session.lock().expect("active mutex");
                if active.as_ref().is_some_and(|sess| sess.device_id == dev_id) {
                    active.take()
                } else {
                    None
                }
            };
            if let Some(sess) = kicked {
                kick_session(
                    sess,
                    ErrorCode::ErrSessionSuperseded,
                    "thiết bị vừa được ghép đôi lại với thông tin xác thực mới",
                );
            }
            shared.reconnect_limiter.remove(Some(&dev_id));

            let write_res = {
                let msg_guard = PairResultZeroizeGuard(BodyLinkMessage::PairResult(result));
                write_message_with_timeout(
                    writer,
                    out_seq,
                    &msg_guard.0,
                    shared.config.session_write_timeout,
                )
                .await
            };
            write_res?;
            let _ = tokio::time::timeout(CONTROL_WRITE_TIMEOUT, writer.shutdown()).await;
            info!(device_id = %result_device_id(&start.device_id), "ghép đôi SPAKE2 thành công");
            emit_status_snapshot(shared);
            Ok(())
        }
        Err(liva_body_link::PairingError::ConfirmMismatch) => {
            send_error_and_close(
                writer,
                out_seq,
                ErrorCode::ErrPairLocked,
                "sai mã ghép đôi 6 số hoặc lệch vân tay chứng chỉ TLS; mã đã bị huỷ",
                Some(confirm_env.seq_id),
            )
            .await;
            Ok(())
        }
        Err(err) => {
            if let Some(suppressed) = shared.warn_limiter.should_emit(Instant::now()) {
                warn!(suppressed, "lỗi xác nhận SPAKE2 Body Link: {err}");
            }
            send_error_and_close(
                writer,
                out_seq,
                ErrorCode::ErrPairInvalid,
                "xác nhận ghép đôi SPAKE2 không hợp lệ",
                Some(confirm_env.seq_id),
            )
            .await;
            Ok(())
        }
    }
}

fn result_device_id(id: &str) -> &str {
    id.trim()
}

#[allow(clippy::too_many_arguments)]
async fn run_authenticated_session<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
    mut reader: tokio::io::ReadHalf<S>,
    mut writer: WriteHalf<S>,
    mut read_buf: BytesMut,
    mut out_seq: u32,
    peer_addr: SocketAddr,
    peer: VerifiedCupPeer,
    hello_capabilities: Vec<String>,
    hello_seq_id: u32,
    shared: Arc<ServerShared>,
    abort_handle: tokio::task::AbortHandle,
) -> Result<(), String> {
    let session_id = shared.next_session_id.fetch_add(1, Ordering::SeqCst);
    let (disconnect_tx, mut disconnect_rx) =
        watch::channel::<Option<(ErrorCode, &'static str)>>(None);

    enum SessionInstall {
        Installed(Option<ActiveSessionHandle>),
        DeviceBusy,
        Revoked,
    }

    let install = {
        let mut active = shared.active_session.lock().expect("active mutex");
        // Thứ tự khoá active_session -> paired_devices (R1): không đường nào giữ paired_devices khi lấy active_session.
        let still_paired = {
            let paired = shared.paired_devices.lock().expect("paired mutex");
            paired.entries.get(&peer.device_id).is_some_and(|entry| {
                ct_eq_32(&peer.fp_cup, &entry.record.client_cert_sha256)
                    && ct_eq_32(&peer.token_sha256, &entry.record.token_sha256)
            })
        };
        if !still_paired {
            SessionInstall::Revoked
        } else if let Some(prev) = active.as_ref()
            && prev.device_id != peer.device_id
        {
            SessionInstall::DeviceBusy
        } else {
            let prev = active.take();
            *active = Some(ActiveSessionHandle {
                session_id,
                device_id: peer.device_id.clone(),
                device_name: peer.device_name.clone(),
                has_aec: None,
                mic_mute: MicMuteTracker::new(),
                announce: None,
                disconnect_tx,
                abort_handle,
            });
            SessionInstall::Installed(prev)
        }
    };

    let previous_to_kick = match install {
        SessionInstall::Installed(prev) => prev,
        SessionInstall::Revoked => {
            send_error_and_close(
                &mut writer,
                &mut out_seq,
                ErrorCode::ErrUnauthorized,
                "thiết bị đã bị gỡ ghép đôi trước khi thiết lập phiên",
                Some(hello_seq_id),
            )
            .await;
            return Ok(());
        }
        SessionInstall::DeviceBusy => {
            send_error_and_close(
                &mut writer,
                &mut out_seq,
                ErrorCode::ErrDeviceBusy,
                "LIVA đang kết nối với một thiết bị Cốc khác (QD-BODYLINK Q2)",
                Some(hello_seq_id),
            )
            .await;
            return Ok(());
        }
    };

    // Giữ máy không ngủ TRƯỚC khi ngắt phiên cũ cùng device_id để refcount đi 1 -> 2 -> 1 mượt mà,
    // không có khoảng hở hệ điều hành tự ngủ giữa lúc Cốc kết nối lại (`QD-C22-CUP-WIN-NET`).
    let awake_acquired = match shared.sleep_inhibitor.acquire_awake_lock() {
        Ok(()) => true,
        Err(PlatformError::Unsupported { .. }) => {
            if !shared
                .sleep_unsupported_logged
                .swap(true, Ordering::Relaxed)
            {
                debug!(
                    "SleepInhibitor chưa hỗ trợ trên nền tảng này; tiếp tục phiên Body Link bình thường"
                );
            }
            false
        }
        Err(err) => {
            warn!("không giữ được awake lock cho phiên Body Link: {err}");
            false
        }
    };

    let cup_supports_mcp = hello_capabilities.iter().any(|c| c == CUP_MCP_CAPABILITY);
    let mcp_registry = shared
        .config
        .mcp_registry
        .clone()
        .unwrap_or_else(global_registry);
    let (mcp_out_tx, mut mcp_out_rx) = mpsc::channel::<BodyLinkMessage>(64);
    let mcp_client = if cup_supports_mcp {
        let timeout = shared
            .config
            .mcp_request_timeout
            .unwrap_or_else(request_timeout);
        Some(Arc::new(BodyLinkMcpClient::new(
            peer.device_id.clone(),
            mcp_out_tx,
            timeout,
        )))
    } else {
        None
    };

    // Bảo đảm active_session, awake lock & dynamic MCP được giải phóng cả khi return sớm, panic hay bị abort (B2/B7).
    let mut _cleanup_guard = SessionCleanupGuard {
        shared: Arc::clone(&shared),
        session_id,
        awake_acquired,
        mcp_cleanup: mcp_client
            .as_ref()
            .map(|c| (Arc::clone(&mcp_registry), Arc::clone(c))),
        mcp_init_abort: None,
        mcp_mux_abort: None,
    };

    if let Some(prev) = previous_to_kick {
        kick_session(
            prev,
            ErrorCode::ErrSessionSuperseded,
            "kết nối mới cùng device_id vừa thay thế phiên này",
        );
    }

    info!(%peer_addr, device_id = %peer.device_id, session_id, cup_supports_mcp, "cốc đã kết nối Body Link");
    emit_status_snapshot(&shared);

    let route_lease = shared.app_state.as_ref().map(|_| {
        shared
            .voice_route
            .acquire_cup(peer.device_id.clone(), session_id)
    });

    let write_timeout = shared.config.session_write_timeout;
    let mut capabilities = vec![
        "presence_v1".to_string(),
        "pairing_v1".to_string(),
        "heartbeat_v1".to_string(),
        CAPABILITY_MIC_STATUS.to_string(),
    ];
    if shared.app_state.is_some() {
        capabilities.push("audio_s16le".to_string());
        capabilities.push("viseme_v1".to_string());
    }
    if cup_supports_mcp {
        capabilities.push(CUP_MCP_CAPABILITY.to_string());
    }
    let hello_ack = BodyLinkMessage::HelloAck(HelloAck {
        protocol_major: PROTOCOL_VERSION_MAJOR,
        protocol_minor: PROTOCOL_VERSION_MINOR,
        server_id: "liva-native-core".to_string(),
        heartbeat_interval_ms: shared.config.heartbeat_interval_ms,
        max_payload_bytes: MAX_PAYLOAD_BYTES as u32,
        capabilities,
    });
    if write_message_with_timeout(&mut writer, &mut out_seq, &hello_ack, write_timeout)
        .await
        .is_err()
    {
        warn!(device_id = %peer.device_id, session_id, "quá hạn hoặc lỗi ghi HELLO_ACK");
        return Ok(());
    }
    if write_message_with_timeout(
        &mut writer,
        &mut out_seq,
        &BodyLinkMessage::State(StatePayload {
            state: BrainState::Idle,
            turn_epoch: 0,
            detail: Some("ready".to_string()),
        }),
        write_timeout,
    )
    .await
    .is_err()
    {
        warn!(device_id = %peer.device_id, session_id, "quá hạn hoặc lỗi ghi STATE ban đầu");
        return Ok(());
    }

    let (writer_handle, mut mcp_mux_dead, mcp_mux_task) = if mcp_client.is_some() {
        let (cup_writer_side, mut cup_reader_side) = tokio::io::duplex(MAX_READ_BUFFER_BYTES);
        let (mux_dead_tx, mux_dead_rx) = watch::channel(false);
        let mux_device = peer.device_id.clone();
        let dispatch = tracing::dispatcher::get_default(|d| d.clone());
        let mux_task = tokio::spawn(WithDispatchFuture::new(dispatch, async move {
            let mut real_writer = writer;
            let mut real_seq = out_seq;
            let mut mux_buf = BytesMut::with_capacity(4096);
            let mut mcp_open = true;
            loop {
                tokio::select! {
                    biased;
                    cup_res = read_envelope(&mut cup_reader_side, &mut mux_buf) => {
                        match cup_res {
                            Ok(Some(env)) => {
                                if write_message_with_timeout(
                                    &mut real_writer,
                                    &mut real_seq,
                                    &env.message,
                                    write_timeout,
                                )
                                .await
                                .is_err()
                                {
                                    warn!(device_id = %mux_device, session_id, "lỗi ghi khung từ CupSessionWriter lên Body Link");
                                    let _ = mux_dead_tx.send(true);
                                    break;
                                }
                            }
                            Ok(None) | Err(_) => break,
                        }
                    }
                    maybe_mcp = mcp_out_rx.recv(), if mcp_open => {
                        match maybe_mcp {
                            Some(mcp_msg) => {
                                if write_message_with_timeout(
                                    &mut real_writer,
                                    &mut real_seq,
                                    &mcp_msg,
                                    write_timeout,
                                )
                                .await
                                .is_err()
                                {
                                    warn!(device_id = %mux_device, session_id, "quá hạn hoặc lỗi ghi MCP_MESSAGE lên Body Link");
                                    let _ = mux_dead_tx.send(true);
                                    break;
                                }
                            }
                            None => {
                                mcp_open = false;
                            }
                        }
                    }
                }
            }
            let _ = tokio::time::timeout(CONTROL_WRITE_TIMEOUT, real_writer.shutdown()).await;
        }));
        let handle = CupSessionWriter::spawn(
            cup_writer_side,
            out_seq,
            write_timeout,
            CONTROL_WRITE_TIMEOUT,
        );
        _cleanup_guard.mcp_mux_abort = Some(mux_task.abort_handle());
        (handle, Some(mux_dead_rx), Some(mux_task))
    } else {
        let handle = CupSessionWriter::spawn(writer, out_seq, write_timeout, CONTROL_WRITE_TIMEOUT);
        (handle, None, None)
    };
    let ctrl_tx = writer_handle.ctrl_tx.clone();
    let media_tx = writer_handle.media_tx.clone();
    let flush_signal = Arc::clone(&writer_handle.flush_signal);
    let mut writer_dead = writer_handle.dead_rx.clone();

    let mut audio_session = match (shared.app_state.as_ref(), route_lease) {
        (Some(app_state), Some(lease)) => {
            let sess = CupAudioSession::start(
                Arc::clone(app_state),
                peer.device_id.clone(),
                session_id,
                &hello_capabilities,
                lease,
                ctrl_tx.clone(),
                media_tx.clone(),
                Arc::clone(&flush_signal),
                Arc::clone(&shared.dropped_mic_chunks),
                #[cfg(any(test, feature = "test-voice-hooks"))]
                shared.test_voice_hooks.clone(),
                #[cfg(any(test, feature = "test-voice-hooks"))]
                shared.test_mic_delay,
                #[cfg(any(test, feature = "test-voice-hooks"))]
                shared.test_default_aec_on,
            )
            .await;
            let aec_flag = sess.has_aec();
            let mut active = shared.active_session.lock().expect("active mutex");
            if let Some(curr) = active.as_mut()
                && curr.session_id == session_id
            {
                curr.has_aec = Some(aec_flag);
            }
            Some(sess)
        }
        _ => None,
    };

    // Gắn kênh phát thông báo ngoài lượt hội thoại (K28 / BL-03) vào phiên đang hoạt động.
    {
        let announce_channel = Arc::new(CupAnnounceChannel::new(
            peer.device_id.clone(),
            ctrl_tx.clone(),
            media_tx,
            flush_signal,
            audio_session.as_ref().map(|s| s.coordinator()),
        ));
        let mut active = shared.active_session.lock().expect("active mutex");
        if let Some(curr) = active.as_mut()
            && curr.session_id == session_id
        {
            curr.announce = Some(announce_channel);
        }
    }

    if let Some(ref client) = mcp_client {
        let init_client = Arc::clone(client);
        let init_registry = Arc::clone(&mcp_registry);
        let init_device = peer.device_id.clone();
        let dispatch = tracing::dispatcher::get_default(|d| d.clone());
        let init_task = tokio::spawn(WithDispatchFuture::new(dispatch, async move {
            match init_client.initialize_and_discover().await {
                Ok(tools) => {
                    if !init_client.is_closed() {
                        let dyn_client: Arc<dyn DynamicMcpClient> = init_client;
                        init_registry.register_dynamic(
                            CUP_MCP_SERVER_NAME,
                            session_id,
                            dyn_client,
                            tools,
                        );
                    }
                }
                Err(err) => {
                    warn!(
                        device_id = %init_device,
                        session_id,
                        "MCP Body Link handshake/discovery thất bại: {err}"
                    );
                }
            }
        }));
        _cleanup_guard.mcp_init_abort = Some(init_task.abort_handle());
    }

    enum CloseAction {
        Shutdown,
        CloseWithError {
            code: ErrorCode,
            message: String,
            ref_seq_id: Option<u32>,
        },
        WriterDead,
    }

    let mut shutdown_rx = shared.shutdown_tx.subscribe();
    let mut disconnect_open = true;
    let idle_timeout = shared.config.effective_idle_timeout();
    let mut idle_deadline = tokio::time::Instant::now() + idle_timeout;

    let close_action = loop {
        if *shutdown_rx.borrow() {
            break CloseAction::Shutdown;
        }
        if *writer_dead.borrow() || mcp_mux_dead.as_ref().is_some_and(|rx| *rx.borrow()) {
            break CloseAction::WriterDead;
        }
        let disconnect_reason = *disconnect_rx.borrow();
        if let Some((code, msg)) = disconnect_reason {
            break CloseAction::CloseWithError {
                code,
                message: msg.to_string(),
                ref_seq_id: None,
            };
        }

        tokio::select! {
            biased;
            res = disconnect_rx.changed(), if disconnect_open => {
                match res {
                    Ok(()) => {
                        let reason = *disconnect_rx.borrow();
                        if let Some((code, msg)) = reason {
                            break CloseAction::CloseWithError {
                                code,
                                message: msg.to_string(),
                                ref_seq_id: None,
                            };
                        }
                    }
                    Err(_) => {
                        disconnect_open = false;
                    }
                }
            }
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    break CloseAction::Shutdown;
                }
            }
            changed = writer_dead.changed() => {
                if changed.is_err() || *writer_dead.borrow() {
                    warn!(device_id = %peer.device_id, session_id, "luồng ghi Body Link đã dừng");
                    break CloseAction::WriterDead;
                }
            }
            changed = async {
                match mcp_mux_dead.as_mut() {
                    Some(rx) => rx.changed().await,
                    None => std::future::pending().await,
                }
            } => {
                if changed.is_err() || mcp_mux_dead.as_ref().is_some_and(|rx| *rx.borrow()) {
                    warn!(device_id = %peer.device_id, session_id, "luồng ghi mux Body Link/MCP đã dừng");
                    break CloseAction::WriterDead;
                }
            }
            _ = tokio::time::sleep_until(idle_deadline) => {
                warn!(
                    device_id = %peer.device_id,
                    session_id,
                    idle_ms = idle_timeout.as_millis() as u64,
                    "phiên Body Link quá hạn không có hoạt động (idle timeout N3)"
                );
                break CloseAction::CloseWithError {
                    code: ErrorCode::ErrHeartbeatTimeout,
                    message: "phiên Body Link quá hạn không có hoạt động (heartbeat idle timeout)".to_string(),
                    ref_seq_id: None,
                };
            }
            frame_res = read_envelope(&mut reader, &mut read_buf) => {
                match frame_res {
                    Ok(Some(env)) => {
                        idle_deadline = tokio::time::Instant::now() + idle_timeout;
                        match env.message {
                            BodyLinkMessage::Ping(hb) => {
                                if let Err(err) = ctrl_tx.try_send(CtrlFrame::Pong(hb)) {
                                    warn!(device_id = %peer.device_id, session_id, "hàng đợi điều khiển đầy/đóng khi ghi PONG: {err}");
                                    if matches!(err, tokio::sync::mpsc::error::TrySendError::Closed(_)) {
                                        break CloseAction::WriterDead;
                                    }
                                }
                            }
                            BodyLinkMessage::Pong(_) => {}
                            BodyLinkMessage::Presence(PresencePayload { state, source, confidence, timestamp_ms }) => {
                                // QD-BODYLINK Q3: PRESENCE chỉ cập nhật trạng thái; không kích LLM.
                                *shared.last_presence.lock().expect("presence mutex") = Some(PresenceSnapshot {
                                    state,
                                    source,
                                    confidence,
                                    timestamp_ms,
                                });
                                emit_status_snapshot(&shared);
                            }
                            BodyLinkMessage::MicStatus(MicStatusPayload { mic_muted, seq }) => {
                                // M38 (`QD-BODYLINK-MUTED`): lõi chỉ đọc & phát trạng thái tắt mic,
                                // bỏ mọi bản tin có `seq` cũ hoặc trùng (`seq <= last_seq`).
                                let accepted = {
                                    let mut active = shared
                                        .active_session
                                        .lock()
                                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                                    if let Some(curr) = active.as_mut()
                                        && curr.session_id == session_id
                                    {
                                        curr.mic_mute.apply(mic_muted, seq)
                                    } else {
                                        false
                                    }
                                };
                                if accepted {
                                    info!(
                                        device_id = %peer.device_id,
                                        session_id,
                                        mic_muted,
                                        seq,
                                        "cập nhật trạng thái tắt mic phần cứng từ cốc"
                                    );
                                    emit_status_snapshot(&shared);
                                }
                            }
                            BodyLinkMessage::MicIn(mic) => {
                                if let Some(ref mut audio) = audio_session {
                                    audio.on_mic_in(env.seq_id, mic);
                                }
                            }
                            BodyLinkMessage::AckPlaying(ack) => {
                                if let Some(ref audio) = audio_session {
                                    audio.on_ack_playing(ack);
                                }
                            }
                            BodyLinkMessage::Flush(flush) => {
                                if let Some(ref audio) = audio_session {
                                    audio.on_client_flush(flush);
                                }
                            }
                            BodyLinkMessage::McpMessage(mcp) => {
                                if let Some(ref client) = mcp_client {
                                    client.handle_incoming(mcp).await;
                                }
                            }
                            BodyLinkMessage::Hello(_)
                            | BodyLinkMessage::PairStart(_)
                            | BodyLinkMessage::PairConfirm(_) => {
                                break CloseAction::CloseWithError {
                                    code: ErrorCode::ErrInvalidFrame,
                                    message: "khung handshake/ghép đôi không hợp lệ trong phiên đã xác thực".to_string(),
                                    ref_seq_id: Some(env.seq_id),
                                };
                            }
                            other => {
                                warn!(frame_type = ?other.frame_type(), "bỏ qua khung ngoài chiều từ cốc");
                            }
                        }
                    }
                    Ok(None) => break CloseAction::Shutdown,
                    Err(e) => {
                        if let Some(suppressed) = shared.warn_limiter.should_emit(Instant::now()) {
                            warn!(
                                device_id = %peer.device_id,
                                session_id,
                                suppressed,
                                "lỗi đọc khung trong phiên Body Link: {e}"
                            );
                        }
                        break CloseAction::CloseWithError {
                            code: ErrorCode::ErrInvalidFrame,
                            message: "khung Body Link không hợp lệ hoặc vượt giới hạn cho phép"
                                .to_string(),
                            ref_seq_id: None,
                        };
                    }
                }
            }
        }
    };

    // Nhả tuyến thoại & dừng VoiceCoordinator trước khi xả gói đóng socket.
    drop(audio_session.take());
    match close_action {
        CloseAction::Shutdown => writer_handle.shutdown().await,
        CloseAction::CloseWithError {
            code,
            message,
            ref_seq_id,
        } => {
            writer_handle
                .close_with_error(code, &message, ref_seq_id)
                .await;
        }
        CloseAction::WriterDead => drop(writer_handle),
    }

    if let Some((registry, client)) = _cleanup_guard.mcp_cleanup.take() {
        if let Some(abort) = _cleanup_guard.mcp_init_abort.take() {
            abort.abort();
        }
        registry.unregister_dynamic(CUP_MCP_SERVER_NAME, session_id);
        client.close_now("phiên cốc đã đóng").await;
    }
    _cleanup_guard.mcp_mux_abort = None;
    if let Some(mux_task) = mcp_mux_task {
        let _ = mux_task.await;
    }
    drop(_cleanup_guard);
    info!(device_id = %peer.device_id, session_id, "phiên Body Link đã đóng");
    Ok(())
}

pub(crate) async fn write_message_with_timeout<W: AsyncWrite + Unpin>(
    writer: &mut W,
    seq_id: &mut u32,
    msg: &BodyLinkMessage,
    timeout: Duration,
) -> Result<u32, String> {
    tokio::time::timeout(timeout, write_message(writer, seq_id, msg))
        .await
        .map_err(|_| {
            format!(
                "quá hạn ghi khung {} ({:?})",
                msg.frame_type().as_str(),
                timeout
            )
        })?
}

pub(crate) async fn write_message<W: AsyncWrite + Unpin>(
    writer: &mut W,
    seq_id: &mut u32,
    msg: &BodyLinkMessage,
) -> Result<u32, String> {
    let used_seq = *seq_id;
    let raw = encode_envelope(used_seq, msg).map_err(|e| e.to_string())?;
    writer
        .write_all(&raw)
        .await
        .map_err(|e| format!("lỗi ghi khung Body Link: {e}"))?;
    writer
        .flush()
        .await
        .map_err(|e| format!("lỗi flush stream Body Link: {e}"))?;
    *seq_id = used_seq.wrapping_add(1);
    Ok(used_seq)
}

async fn read_envelope<R: AsyncRead + Unpin>(
    reader: &mut R,
    buf: &mut BytesMut,
) -> Result<Option<Envelope>, String> {
    loop {
        if let Some(env) = decode_envelope(buf).map_err(|e| e.to_string())? {
            return Ok(Some(env));
        }
        if buf.len() >= MAX_READ_BUFFER_BYTES {
            return Err("bộ đệm khung Body Link vượt giới hạn cho phép".to_string());
        }
        let n = reader
            .read_buf(buf)
            .await
            .map_err(|e| format!("lỗi đọc stream Body Link: {e}"))?;
        if n == 0 {
            if buf.is_empty() {
                return Ok(None);
            }
            return Err("kết nối đóng đột ngột khi khung Body Link chưa đủ byte".to_string());
        }
    }
}

async fn send_error_and_close<W: AsyncWrite + Unpin>(
    writer: &mut W,
    seq_id: &mut u32,
    code: ErrorCode,
    message: &'static str,
    ref_seq_id: Option<u32>,
) {
    let err = BodyLinkMessage::Error(ErrorPayload {
        code,
        message: message.to_string(),
        fatal: true,
        ref_seq_id,
    });
    let _ = tokio::time::timeout(CONTROL_WRITE_TIMEOUT, write_message(writer, seq_id, &err)).await;
    let _ = tokio::time::timeout(CONTROL_WRITE_TIMEOUT, writer.shutdown()).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use liva_body_link::HeartbeatPacket;

    fn test_shared(dir: &tempfile::TempDir) -> Arc<ServerShared> {
        let mut cfg = CupConfig::for_bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9443));
        cfg.trust_store_path = dir.path().join("cup_trust.enc");
        let crypto = EncryptionEngine::new_rescue("cup-unit-test-master-key-01234567");
        let (store, identity, paired_devices) =
            CupTrustStore::load_or_init(cfg.trust_store_path.clone(), crypto).unwrap();
        let (shutdown_tx, _) = watch::channel(false);
        let (status_tx, _) = broadcast::channel(64);
        Arc::new(ServerShared {
            conn_semaphore: Arc::new(Semaphore::new(4)),
            per_ip_connections: Mutex::new(HashMap::new()),
            warn_limiter: WarnRateLimiter::new(cfg.warn_log_interval),
            reconnect_limiter: DeviceReconnectLimiter::new(
                cfg.max_reconnects_per_device_window,
                cfg.device_reconnect_window,
            ),
            store_io_lock: Arc::new(Mutex::new(())),
            save_hook: Mutex::new(None),
            config: cfg,
            local_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9443),
            identity,
            store,
            pairing: Mutex::new(CupPairingState::new()),
            paired_devices: Mutex::new(PairedDevicesState {
                entries: paired_devices,
                dirty: false,
                revision: 0,
            }),
            active_session: Mutex::new(None),
            last_presence: Mutex::new(None),
            next_session_id: AtomicU64::new(1),
            status_seq: AtomicU64::new(crate::cup::next_cup_status_seq()),
            status_emit_lock: Mutex::new(()),
            status_tx,
            listener_alive: AtomicBool::new(true),
            shutdown_tx,
            sleep_inhibitor: Arc::new(UnsupportedPlatform),
            sleep_unsupported_logged: AtomicBool::new(false),
            lan_fallback_reason: None,
            app_state: None,
            voice_route: Arc::new(VoiceRouteController::new()),
            dropped_mic_chunks: Arc::new(AtomicU64::new(0)),
            #[cfg(any(test, feature = "test-voice-hooks"))]
            test_voice_hooks: None,
            #[cfg(any(test, feature = "test-voice-hooks"))]
            test_mic_delay: None,
            #[cfg(any(test, feature = "test-voice-hooks"))]
            test_default_aec_on: false,
        })
    }

    fn spawn_duplex_session(
        io: tokio::io::DuplexStream,
        peer: VerifiedCupPeer,
        shared: Arc<ServerShared>,
        port: u16,
    ) -> JoinHandle<Result<(), String>> {
        let (r, w) = tokio::io::split(io);
        let (abort_tx, abort_rx) = oneshot::channel();
        let join = tokio::spawn(async move {
            let Ok(abort_handle) = abort_rx.await else {
                return Ok(());
            };
            run_authenticated_session(
                r,
                w,
                BytesMut::new(),
                0,
                SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
                peer,
                Vec::new(),
                1,
                shared,
                abort_handle,
            )
            .await
        });
        let _ = abort_tx.send(join.abort_handle());
        join
    }

    #[tokio::test]
    async fn b2_stalled_writer_unpair_frees_session_and_allows_second_device() {
        let dir = tempfile::tempdir().unwrap();
        let shared = test_shared(&dir);
        {
            let mut paired = shared.paired_devices.lock().unwrap();
            for id in ["cup-stalled", "cup-second"] {
                paired.entries.insert(
                    id.to_string(),
                    PairedDeviceEntry {
                        record: liva_body_link::PairedDeviceRecord {
                            device_id: id.to_string(),
                            device_name: id.to_string(),
                            client_cert_sha256: [1u8; 32],
                            token_sha256: [2u8; 32],
                        },
                        paired_at_ms: 1,
                    },
                );
            }
            shared
                .store
                .save(&shared.identity, &paired.entries)
                .unwrap();
        }
        let handle = CupHandle {
            shared: Arc::clone(&shared),
        };

        let (server_io, mut client_io) = tokio::io::duplex(128);
        let peer1 = VerifiedCupPeer {
            device_id: "cup-stalled".to_string(),
            device_name: "cup-stalled".to_string(),
            fp_cup: [1u8; 32],
            token_sha256: [2u8; 32],
        };
        let sess_task = spawn_duplex_session(server_io, peer1, Arc::clone(&shared), 50000);

        // Đọc qua HelloAck + State ban đầu để chắc chắn server đã vào vòng select! của phiên.
        let mut init_buf = BytesMut::with_capacity(512);
        let mut init_frames = 0usize;
        while init_frames < 2 {
            let n = client_io.read_buf(&mut init_buf).await.unwrap();
            assert!(n > 0);
            while decode_envelope(&mut init_buf).unwrap().is_some() {
                init_frames += 1;
            }
        }
        assert!(handle.status().connected);

        // Ngừng đọc hoàn toàn ở client_io, đồng thời gửi PING để server kẹt khi ghi PONG vào duplex(128).
        let (_client_reader, mut client_writer) = tokio::io::split(client_io);
        let ping_task = tokio::spawn(async move {
            for seq in 2..=20u32 {
                let raw = encode_envelope(
                    seq,
                    &BodyLinkMessage::Ping(HeartbeatPacket {
                        nonce: u64::from(seq),
                        timestamp_ms: 1000,
                    }),
                )
                .unwrap();
                if tokio::time::timeout(Duration::from_millis(50), client_writer.write_all(&raw))
                    .await
                    .is_err()
                {
                    break;
                }
            }
            std::future::pending::<()>().await;
        });

        tokio::time::sleep(Duration::from_millis(50)).await;

        let outcome = handle.unpair(Some("cup-stalled")).unwrap();
        assert!(outcome.disconnected_active);

        let wait_exit = tokio::time::timeout(Duration::from_millis(600), sess_task).await;
        assert!(
            wait_exit.is_ok(),
            "B2: phiên đang kẹt ghi phải bị ngắt và thoát trong <=600ms sau unpair"
        );
        assert!(
            !handle.status().connected,
            "B2: active_session phải trống ngay sau unpair (connected=false)"
        );

        // Thiết bị thứ 2 có thể vào thay vì bị ErrDeviceBusy.
        let (s2, mut c2) = tokio::io::duplex(1024);
        let peer2 = VerifiedCupPeer {
            device_id: "cup-second".to_string(),
            device_name: "cup-second".to_string(),
            fp_cup: [1u8; 32],
            token_sha256: [2u8; 32],
        };
        let sess2 = spawn_duplex_session(s2, peer2, Arc::clone(&shared), 50001);
        let mut c2_buf = BytesMut::with_capacity(512);
        let env2 = tokio::time::timeout(Duration::from_millis(400), async {
            loop {
                if let Some(env) = decode_envelope(&mut c2_buf).unwrap() {
                    return env;
                }
                let n = c2.read_buf(&mut c2_buf).await.unwrap();
                assert!(n > 0);
            }
        })
        .await
        .expect("cup-second phải nhận khung đầu");
        assert!(
            matches!(env2.message, BodyLinkMessage::HelloAck(_)),
            "cup-second phải nhận HelloAck thay vì ErrDeviceBusy, nhận {:?}",
            env2.message.frame_type()
        );

        ping_task.abort();
        drop(c2);
        let _ = sess2.await;
    }

    struct MockAcceptSource {
        events: std::collections::VecDeque<std::io::Result<(u32, SocketAddr)>>,
    }

    impl AcceptSource for MockAcceptSource {
        type Stream = u32;

        fn accept_next(
            &mut self,
        ) -> Pin<Box<dyn Future<Output = std::io::Result<(Self::Stream, SocketAddr)>> + Send + '_>>
        {
            Box::pin(async move {
                match self.events.pop_front() {
                    Some(item) => item,
                    None => std::future::pending().await,
                }
            })
        }
    }

    #[tokio::test]
    async fn b1_accept_loop_survives_errors_backs_off_and_updates_running_status() {
        let dir = tempfile::tempdir().unwrap();
        let shared = test_shared(&dir);
        let handle = CupHandle {
            shared: Arc::clone(&shared),
        };
        let shutdown_rx = shared.shutdown_tx.subscribe();
        let accepted = Arc::new(Mutex::new(Vec::new()));
        let accepted_ref = Arc::clone(&accepted);

        let emfile_raw = {
            #[cfg(unix)]
            {
                24
            }
            #[cfg(windows)]
            {
                10024
            }
        };
        let events = std::collections::VecDeque::from([
            Err(std::io::Error::from(std::io::ErrorKind::ConnectionReset)),
            Err(std::io::Error::from_raw_os_error(emfile_raw)),
            Ok((
                77u32,
                SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 54321),
            )),
        ]);
        let loop_task = tokio::spawn(run_accept_loop(
            MockAcceptSource { events },
            Arc::clone(&shared),
            shutdown_rx,
            move |conn_id, _addr, _permit, _shared| {
                let target = Arc::clone(&accepted_ref);
                async move {
                    target.lock().unwrap().push(conn_id);
                }
            },
        ));

        let started = Instant::now();
        while accepted.lock().unwrap().is_empty() {
            assert!(
                started.elapsed() < Duration::from_secs(2),
                "B1: listener phải sống sót qua lỗi accept và nhận kết nối kế tiếp"
            );
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        assert_eq!(*accepted.lock().unwrap(), vec![77]);
        assert!(
            handle.status().running,
            "listener còn sống phải báo running=true"
        );

        handle.request_shutdown();
        tokio::time::timeout(Duration::from_millis(500), loop_task)
            .await
            .expect("shutdown phải thoát accept loop")
            .expect("accept task join");
        assert!(
            !handle.status().running,
            "sau khi listener thoát phải báo running=false"
        );
    }

    #[test]
    fn n8_resolve_qr_host_validates_and_brackets_ipv6() {
        let any_v4: SocketAddr = "0.0.0.0:9443".parse().unwrap();
        assert!(resolve_qr_host(None, None, any_v4).is_err());
        assert!(resolve_qr_host(Some("0.0.0.0"), None, any_v4).is_err());
        assert!(resolve_qr_host(Some("::"), None, any_v4).is_err());
        assert!(resolve_qr_host(Some("127.0.0.1&fp=evil"), None, any_v4).is_err());
        assert!(resolve_qr_host(Some("cup.local:9443"), None, any_v4).is_err());
        assert!(resolve_qr_host(Some("host?bad=1"), None, any_v4).is_err());

        assert_eq!(
            resolve_qr_host(None, Some("192.168.1.50"), any_v4).unwrap(),
            "192.168.1.50"
        );
        assert_eq!(
            resolve_qr_host(Some("fe80::1"), None, any_v4).unwrap(),
            "[fe80::1]"
        );
        assert_eq!(
            resolve_qr_host(Some("[::1]"), None, any_v4).unwrap(),
            "[::1]"
        );
        assert_eq!(
            resolve_qr_host(Some("lyra-desktop.local"), None, any_v4).unwrap(),
            "lyra-desktop.local"
        );
    }

    #[tokio::test]
    async fn r1_revoked_device_between_auth_and_install_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let shared = test_shared(&dir);
        let raw_token_stolen = "aa".repeat(32);
        let raw_token_second = "bb".repeat(32);
        let fp_stolen = [7u8; 32];
        let fp_second = [8u8; 32];
        {
            let mut paired = shared.paired_devices.lock().unwrap();
            paired.entries.insert(
                "cup-stolen".to_string(),
                PairedDeviceEntry {
                    record: liva_body_link::PairedDeviceRecord {
                        device_id: "cup-stolen".to_string(),
                        device_name: "Stolen Cup".to_string(),
                        client_cert_sha256: fp_stolen,
                        token_sha256: liva_body_link::hash_auth_token(&raw_token_stolen),
                    },
                    paired_at_ms: 1,
                },
            );
            paired.entries.insert(
                "cup-second".to_string(),
                PairedDeviceEntry {
                    record: liva_body_link::PairedDeviceRecord {
                        device_id: "cup-second".to_string(),
                        device_name: "Second Cup".to_string(),
                        client_cert_sha256: fp_second,
                        token_sha256: liva_body_link::hash_auth_token(&raw_token_second),
                    },
                    paired_at_ms: 2,
                },
            );
            shared
                .store
                .save(&shared.identity, &paired.entries)
                .unwrap();
        }
        let handle = CupHandle {
            shared: Arc::clone(&shared),
        };

        // Mô phỏng khe race: HELLO của cup-stolen xác thực xong TRƯỚC khi unpair chạy.
        let hello = Hello {
            protocol_major: PROTOCOL_VERSION_MAJOR,
            protocol_minor: PROTOCOL_VERSION_MINOR,
            device_id: "cup-stolen".to_string(),
            device_name: "Stolen Cup".to_string(),
            auth_token: raw_token_stolen,
            capabilities: Vec::new(),
        };
        let verified_stolen =
            authenticate_hello(&shared, UnverifiedPairingPeer { fp_cup: fp_stolen }, &hello)
                .expect("HELLO trước khi unpair vẫn qua xác thực ban đầu");

        let outcome = handle.unpair(Some("cup-stolen")).unwrap();
        assert_eq!(outcome.removed_device_ids, vec!["cup-stolen".to_string()]);

        // Khi task phiên vừa chuyển ngữ cảnh tiến tới cài phiên, phải bị từ chối với ErrUnauthorized.
        let (server_io, mut client_io) = tokio::io::duplex(1024);
        let sess_task =
            spawn_duplex_session(server_io, verified_stolen, Arc::clone(&shared), 50020);
        let mut buf = BytesMut::with_capacity(512);
        let env = tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if let Some(env) = decode_envelope(&mut buf).unwrap() {
                    return env;
                }
                let n = client_io.read_buf(&mut buf).await.unwrap();
                assert!(n > 0);
            }
        })
        .await
        .expect("cup-stolen phải nhận khung ErrUnauthorized");
        assert!(
            matches!(
                env.message,
                BodyLinkMessage::Error(ref e) if e.code == ErrorCode::ErrUnauthorized && e.fatal
            ),
            "nhận khung bất ngờ: {:?}",
            env.message
        );
        let res = tokio::time::timeout(Duration::from_secs(1), sess_task)
            .await
            .expect("task phiên bị thu hồi phải thoát ngay")
            .unwrap();
        assert!(res.is_ok());
        assert!(!handle.status().connected);

        // Thiết bị hợp lệ thứ hai vẫn kết nối bình thường.
        let (s2, mut c2) = tokio::io::duplex(1024);
        let peer2 = VerifiedCupPeer {
            device_id: "cup-second".to_string(),
            device_name: "Second Cup".to_string(),
            fp_cup: fp_second,
            token_sha256: liva_body_link::hash_auth_token(&raw_token_second),
        };
        let sess2 = spawn_duplex_session(s2, peer2, Arc::clone(&shared), 50021);
        let mut buf2 = BytesMut::with_capacity(512);
        let env2 = tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if let Some(env) = decode_envelope(&mut buf2).unwrap() {
                    return env;
                }
                let n = c2.read_buf(&mut buf2).await.unwrap();
                assert!(n > 0);
            }
        })
        .await
        .expect("cup-second phải nhận HelloAck");
        assert!(matches!(env2.message, BodyLinkMessage::HelloAck(_)));

        drop(c2);
        let _ = sess2.await;
    }

    struct CountingErrorAcceptSource {
        calls: Arc<std::sync::atomic::AtomicUsize>,
        max_errors: usize,
    }

    impl AcceptSource for CountingErrorAcceptSource {
        type Stream = u32;

        fn accept_next(
            &mut self,
        ) -> Pin<Box<dyn Future<Output = std::io::Result<(Self::Stream, SocketAddr)>> + Send + '_>>
        {
            Box::pin(async move {
                let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
                if n <= self.max_errors {
                    Err(std::io::Error::from(std::io::ErrorKind::ConnectionReset))
                } else {
                    std::future::pending().await
                }
            })
        }
    }

    #[tokio::test]
    async fn r2_unclassified_accept_errors_throttle_without_busy_spin() {
        let dir = tempfile::tempdir().unwrap();
        let shared = test_shared(&dir);
        let handle = CupHandle {
            shared: Arc::clone(&shared),
        };
        let shutdown_rx = shared.shutdown_tx.subscribe();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));

        let loop_task = tokio::spawn(run_accept_loop(
            CountingErrorAcceptSource {
                calls: Arc::clone(&calls),
                max_errors: 500,
            },
            Arc::clone(&shared),
            shutdown_rx,
            |_conn_id, _addr, _permit, _shared| async {},
        ));

        let started = Instant::now();
        while calls.load(Ordering::SeqCst) < 3 {
            assert!(
                started.elapsed() < Duration::from_secs(2),
                "R2: listener vẫn phải tiếp tục accept sau lỗi chưa phân loại"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
        let count = calls.load(Ordering::SeqCst);
        assert!(
            (3..50).contains(&count),
            "R2: sàn 10 ms phải kìm số lần accept lặp lại (kỳ vọng 3..50, đo được {count})"
        );

        handle.request_shutdown();
        tokio::time::timeout(Duration::from_millis(500), loop_task)
            .await
            .expect("shutdown phải thoát accept loop")
            .expect("accept task join");
        assert!(!handle.status().running);
    }

    #[tokio::test]
    async fn n3_periodic_pings_keep_session_alive_beyond_three_intervals() {
        let dir = tempfile::tempdir().unwrap();
        let mut shared_owned = Arc::try_unwrap(test_shared(&dir)).ok().expect("unique");
        shared_owned.config.heartbeat_interval_ms = 60; // effective_idle_timeout = 180 ms
        let shared = Arc::new(shared_owned);
        {
            let mut paired = shared.paired_devices.lock().unwrap();
            paired.entries.insert(
                "cup-hb".to_string(),
                PairedDeviceEntry {
                    record: liva_body_link::PairedDeviceRecord {
                        device_id: "cup-hb".to_string(),
                        device_name: "Heartbeat Cup".to_string(),
                        client_cert_sha256: [1u8; 32],
                        token_sha256: [2u8; 32],
                    },
                    paired_at_ms: 1,
                },
            );
        }
        let handle = CupHandle {
            shared: Arc::clone(&shared),
        };
        let (server_io, mut client_io) = tokio::io::duplex(4096);
        let peer = VerifiedCupPeer {
            device_id: "cup-hb".to_string(),
            device_name: "Heartbeat Cup".to_string(),
            fp_cup: [1u8; 32],
            token_sha256: [2u8; 32],
        };
        let sess_task = spawn_duplex_session(server_io, peer, Arc::clone(&shared), 50030);

        let mut buf = BytesMut::with_capacity(1024);
        let mut init_frames = 0usize;
        while init_frames < 2 {
            let n = client_io.read_buf(&mut buf).await.unwrap();
            assert!(n > 0);
            while decode_envelope(&mut buf).unwrap().is_some() {
                init_frames += 1;
            }
        }

        // Gửi 5 nhịp PING cách nhau 50 ms (tổng 250 ms > 3 × 60 ms = 180 ms): phiên vẫn sống.
        for i in 1..=5u64 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let raw = encode_envelope(
                i as u32 + 10,
                &BodyLinkMessage::Ping(HeartbeatPacket {
                    nonce: i,
                    timestamp_ms: i * 50,
                }),
            )
            .unwrap();
            client_io.write_all(&raw).await.unwrap();
            client_io.flush().await.unwrap();

            let pong = tokio::time::timeout(Duration::from_secs(2), async {
                loop {
                    if let Some(env) = decode_envelope(&mut buf).unwrap() {
                        return env;
                    }
                    let n = client_io.read_buf(&mut buf).await.unwrap();
                    assert!(n > 0);
                }
            })
            .await
            .expect("phải nhận PONG cho mỗi PING");
            assert!(
                matches!(pong.message, BodyLinkMessage::Pong(hb) if hb.nonce == i),
                "kỳ vọng PONG nonce={i}, nhận {:?}",
                pong.message
            );
            assert!(handle.status().connected);
            assert!(!sess_task.is_finished());
        }

        // Ngừng PING vượt 180 ms -> server đóng bằng ErrHeartbeatTimeout.
        let timeout_env = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if let Some(env) = decode_envelope(&mut buf).unwrap() {
                    return env;
                }
                let n = client_io.read_buf(&mut buf).await.unwrap();
                assert!(n > 0);
            }
        })
        .await
        .expect("ngừng PING quá 3 chu kỳ phải nhận ErrHeartbeatTimeout");
        assert!(matches!(
            timeout_env.message,
            BodyLinkMessage::Error(e) if e.code == ErrorCode::ErrHeartbeatTimeout && e.fatal
        ));
        sess_task.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn r3_kick_session_aborts_cleanly_without_tokio_runtime() {
        let join = tokio::spawn(async {
            std::future::pending::<()>().await;
        });
        let (disconnect_tx, _disconnect_rx) = watch::channel(None);
        let sess = ActiveSessionHandle {
            session_id: 99,
            device_id: "cup-r3".to_string(),
            device_name: "R3 Cup".to_string(),
            has_aec: None,
            mic_mute: MicMuteTracker::new(),
            announce: None,
            disconnect_tx,
            abort_handle: join.abort_handle(),
        };

        std::thread::spawn(move || {
            kick_session(
                sess,
                ErrorCode::ErrSessionSuperseded,
                "drop without runtime",
            );
        })
        .join()
        .expect("kick_session ngoài tokio runtime không được panic");

        let res = join.await;
        assert!(res.is_err_and(|e| e.is_cancelled()));
    }

    #[test]
    fn m38_mic_mute_tracker_drops_stale_and_duplicate_seq() {
        let mut tracker = MicMuteTracker::new();
        assert_eq!(tracker.mic_muted(), None);
        assert_eq!(tracker.last_seq(), None);

        // seq = 0 luôn bị từ chối và giữ nguyên trạng thái "không rõ" (None)
        assert!(!tracker.apply(false, 0));
        assert_eq!(tracker.mic_muted(), None);
        assert_eq!(tracker.last_seq(), None);

        // Bản tin mới hợp lệ seq = 5 -> được chấp nhận
        assert!(tracker.apply(true, 5));
        assert_eq!(tracker.mic_muted(), Some(true));
        assert_eq!(tracker.last_seq(), Some(5));

        // Bản tin cũ (seq = 3 < 5) tới sau phải bị bỏ, không được đè mic_muted về false
        assert!(!tracker.apply(false, 3));
        assert_eq!(tracker.mic_muted(), Some(true));
        assert_eq!(tracker.last_seq(), Some(5));

        // Bản tin trùng (seq = 5 == 5) cũng phải bị bỏ
        assert!(!tracker.apply(false, 5));
        assert_eq!(tracker.mic_muted(), Some(true));
        assert_eq!(tracker.last_seq(), Some(5));

        // Bản tin mới hơn (seq = 6 > 5) được chấp nhận
        assert!(tracker.apply(false, 6));
        assert_eq!(tracker.mic_muted(), Some(false));
        assert_eq!(tracker.last_seq(), Some(6));
    }

    async fn read_next_duplex_envelope(
        client: &mut tokio::io::DuplexStream,
        buf: &mut BytesMut,
    ) -> Envelope {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Some(env) = decode_envelope(buf).expect("decode duplex envelope") {
                    return env;
                }
                let n = client.read_buf(buf).await.expect("read duplex");
                assert!(n > 0, "duplex đóng trước khi nhận đủ khung");
            }
        })
        .await
        .expect("timeout đọc khung từ server duplex")
    }

    #[tokio::test]
    async fn m38_old_bridge_without_mic_status_keeps_status_unknown_none() {
        let dir = tempfile::tempdir().unwrap();
        let shared = test_shared(&dir);
        let peer = VerifiedCupPeer {
            device_id: "cup-old-bridge".to_string(),
            device_name: "Old Bridge Cup".to_string(),
            fp_cup: [0x11; 32],
            token_sha256: [0x22; 32],
        };
        {
            let mut paired = shared.paired_devices.lock().unwrap();
            paired.entries.insert(
                peer.device_id.clone(),
                PairedDeviceEntry {
                    record: liva_body_link::PairedDeviceRecord {
                        device_id: peer.device_id.clone(),
                        device_name: peer.device_name.clone(),
                        client_cert_sha256: peer.fp_cup,
                        token_sha256: peer.token_sha256,
                    },
                    paired_at_ms: 1,
                },
            );
        }
        let handle = CupHandle {
            shared: Arc::clone(&shared),
        };
        let (server_io, mut client_io) = tokio::io::duplex(16 * 1024);
        let sess_task = spawn_duplex_session(server_io, peer, Arc::clone(&shared), 41_101);

        let mut buf = BytesMut::new();
        let ack_env = read_next_duplex_envelope(&mut client_io, &mut buf).await;
        match ack_env.message {
            BodyLinkMessage::HelloAck(ack) => {
                assert!(
                    ack.capabilities.iter().any(|c| c == CAPABILITY_MIC_STATUS),
                    "lõi mới phải quảng bá capability {CAPABILITY_MIC_STATUS}"
                );
            }
            other => panic!("mong đợi HELLO_ACK, nhận {other:?}"),
        }
        let _state_env = read_next_duplex_envelope(&mut client_io, &mut buf).await;

        // Cầu nối cũ chỉ gửi PING (không gửi 0x22 MIC_STATUS): phiên hoạt động bình thường,
        // và mic_muted PHẢI là None ("không rõ"), tuyệt đối KHÔNG phải Some(false).
        let ping_wire = encode_envelope(
            1,
            &BodyLinkMessage::Ping(HeartbeatPacket {
                nonce: 77,
                timestamp_ms: 1000,
            }),
        )
        .unwrap();
        client_io.write_all(&ping_wire).await.unwrap();
        client_io.flush().await.unwrap();

        let pong_env = read_next_duplex_envelope(&mut client_io, &mut buf).await;
        assert!(matches!(
            pong_env.message,
            BodyLinkMessage::Pong(HeartbeatPacket { nonce: 77, .. })
        ));

        let st = handle.status();
        assert!(st.connected);
        assert_eq!(st.active_device_id.as_deref(), Some("cup-old-bridge"));
        assert_eq!(
            st.mic_muted, None,
            "cầu nối cũ không gửi MIC_STATUS -> lõi phải báo None (không rõ), không được đoán false"
        );
        assert_eq!(st.mic_mute_seq, None);

        drop(client_io);
        sess_task.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn m38_new_bridge_mic_status_updates_emits_events_drops_stale_seq_and_resets_on_disconnect()
     {
        let dir = tempfile::tempdir().unwrap();
        let shared = test_shared(&dir);
        let peer = VerifiedCupPeer {
            device_id: "cup-new-bridge".to_string(),
            device_name: "New Bridge Cup".to_string(),
            fp_cup: [0x33; 32],
            token_sha256: [0x44; 32],
        };
        {
            let mut paired = shared.paired_devices.lock().unwrap();
            paired.entries.insert(
                peer.device_id.clone(),
                PairedDeviceEntry {
                    record: liva_body_link::PairedDeviceRecord {
                        device_id: peer.device_id.clone(),
                        device_name: peer.device_name.clone(),
                        client_cert_sha256: peer.fp_cup,
                        token_sha256: peer.token_sha256,
                    },
                    paired_at_ms: 1,
                },
            );
        }
        let handle = CupHandle {
            shared: Arc::clone(&shared),
        };
        let mut status_rx = handle.subscribe_status();
        let (server_io, mut client_io) = tokio::io::duplex(16 * 1024);
        let sess_task = spawn_duplex_session(server_io, peer, Arc::clone(&shared), 41_102);

        let mut buf = BytesMut::new();
        let _ack = read_next_duplex_envelope(&mut client_io, &mut buf).await;
        let _state = read_next_duplex_envelope(&mut client_io, &mut buf).await;

        // 1. Sự kiện kết nối đầu tiên: connected=true, mic_muted=None (chưa nhận MIC_STATUS)
        let ev_conn = tokio::time::timeout(Duration::from_secs(2), status_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(ev_conn.connected);
        assert_eq!(ev_conn.mic_muted, None);
        assert_eq!(ev_conn.mic_mute_seq, None);

        // 2. Gửi MIC_STATUS (mic_muted=true, seq=2) -> lõi cập nhật & phát sự kiện
        let ms_2 = encode_envelope(
            1,
            &BodyLinkMessage::MicStatus(MicStatusPayload {
                mic_muted: true,
                seq: 2,
            }),
        )
        .unwrap();
        client_io.write_all(&ms_2).await.unwrap();
        client_io.flush().await.unwrap();

        let ev_muted = tokio::time::timeout(Duration::from_secs(2), status_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(ev_muted.mic_muted, Some(true));
        assert_eq!(ev_muted.mic_mute_seq, Some(2));
        assert!(ev_muted.status_seq > ev_conn.status_seq);

        // 3. Gửi tin cũ seq=1 (mic_muted=false) & trùng seq=2 (mic_muted=false) -> PHẢI BỊ BỎ
        for stale_seq in [1u64, 2u64] {
            let stale = encode_envelope(
                stale_seq as u32 + 10,
                &BodyLinkMessage::MicStatus(MicStatusPayload {
                    mic_muted: false,
                    seq: stale_seq,
                }),
            )
            .unwrap();
            client_io.write_all(&stale).await.unwrap();
        }
        // Gửi kèm PING để đảm bảo vòng đọc phía server đã xử lý xong cả 2 gói cũ ở trên
        let ping = encode_envelope(
            20,
            &BodyLinkMessage::Ping(HeartbeatPacket {
                nonce: 88,
                timestamp_ms: 2000,
            }),
        )
        .unwrap();
        client_io.write_all(&ping).await.unwrap();
        client_io.flush().await.unwrap();
        let pong = read_next_duplex_envelope(&mut client_io, &mut buf).await;
        assert!(matches!(
            pong.message,
            BodyLinkMessage::Pong(HeartbeatPacket { nonce: 88, .. })
        ));

        let st_after_stale = handle.status();
        assert_eq!(
            st_after_stale.mic_muted,
            Some(true),
            "tin seq cũ/trùng tuyệt đối không được ghi đè trạng thái mic_muted=true"
        );
        assert_eq!(st_after_stale.mic_mute_seq, Some(2));
        assert!(
            status_rx.try_recv().is_err(),
            "tin seq cũ bị bỏ không được phát sự kiện cup:status gây nhiễu"
        );

        // 4. Gửi khung 0x22 có thêm trường JSON lạ tương lai (đặc tả §3.3) với seq=3 -> chấp nhận, không ngắt kết nối
        let future_payload = br#"{"mic_muted":false,"seq":3,"future_source":"gpio17"}"#;
        let raw_future = liva_body_link::RawFrame::new(
            liva_body_link::FrameType::MicStatus,
            21,
            bytes::Bytes::from_static(future_payload),
        )
        .encode()
        .unwrap();
        client_io.write_all(&raw_future).await.unwrap();
        client_io.flush().await.unwrap();

        let ev_unmuted = tokio::time::timeout(Duration::from_secs(2), status_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(ev_unmuted.mic_muted, Some(false));
        assert_eq!(ev_unmuted.mic_mute_seq, Some(3));
        assert!(ev_unmuted.status_seq > ev_muted.status_seq);

        // 5. Ngắt kết nối -> trạng thái phải đặt lại connected=false, mic_muted=None, mic_mute_seq=None
        drop(client_io);
        sess_task.await.unwrap().unwrap();

        let ev_disc = tokio::time::timeout(Duration::from_secs(2), status_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(!ev_disc.connected);
        assert_eq!(ev_disc.mic_muted, None);
        assert_eq!(ev_disc.mic_mute_seq, None);
        assert!(ev_disc.status_seq > ev_unmuted.status_seq);
    }

    #[tokio::test]
    async fn m38_status_rpc_and_emit_never_return_torn_seq_or_out_of_order() {
        let dir = tempfile::tempdir().unwrap();
        let shared = test_shared(&dir);
        let handle = CupHandle {
            shared: Arc::clone(&shared),
        };
        let mut rx = handle.subscribe_status();

        // Gắn phiên hoạt động giả để chuyển đổi mic_muted tăng dần seq 1..=40 đồng thời với RPC status()
        let (disconnect_tx, _disconnect_rx) = watch::channel(None);
        let session_task = tokio::spawn(std::future::pending::<()>());
        *shared.active_session.lock().unwrap() = Some(ActiveSessionHandle {
            session_id: 1,
            device_id: "cup-m1".to_string(),
            device_name: "Cốc M1".to_string(),
            has_aec: None,
            mic_mute: MicMuteTracker::new(),
            announce: None,
            disconnect_tx,
            abort_handle: session_task.abort_handle(),
        });

        let emitter_shared = Arc::clone(&shared);
        let emitter = std::thread::spawn(move || {
            for seq in 1u64..=40 {
                let muted = seq % 2 == 1;
                {
                    let mut active = emitter_shared.active_session.lock().unwrap();
                    let sess = active.as_mut().unwrap();
                    assert!(sess.mic_mute.apply(muted, seq));
                }
                emit_status_snapshot(&emitter_shared);
            }
        });

        let mut snapshots = Vec::new();
        for _ in 0..80 {
            snapshots.push(handle.status());
            std::thread::yield_now();
        }
        emitter.join().unwrap();

        // 1. Toàn bộ 40 sự kiện broadcast phải có status_seq tăng chặt và mic_mute_seq khớp thứ tự
        let mut events = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            events.push(ev);
        }
        assert_eq!(events.len(), 40);
        for pair in events.windows(2) {
            assert!(
                pair[1].status_seq > pair[0].status_seq,
                "status_seq trên kênh broadcast không được đảo thứ tự: {} vs {}",
                pair[0].status_seq,
                pair[1].status_seq
            );
            assert!(
                pair[1].mic_mute_seq >= pair[0].mic_mute_seq,
                "mic_mute_seq không được đi lùi"
            );
        }

        // 2. Mọi RPC status() ứng với một status_seq đã phát phải có mic_mute_seq >= mic_mute_seq của sự kiện đó
        // (không bao giờ trả về ảnh chụp rách: mic_mute_seq cũ gắn nhãn status_seq mới!)
        let seq_to_mute: HashMap<u64, (Option<bool>, Option<u64>)> = events
            .iter()
            .map(|e| (e.status_seq, (e.mic_muted, e.mic_mute_seq)))
            .collect();
        for snap in snapshots {
            if let Some(&(ev_muted, ev_mseq)) = seq_to_mute.get(&snap.status_seq) {
                assert!(
                    snap.mic_mute_seq >= ev_mseq,
                    "ảnh chụp rách: status_seq={} có mic_mute_seq={:?} cũ hơn sự kiện {:?}",
                    snap.status_seq,
                    snap.mic_mute_seq,
                    ev_mseq
                );
                if snap.mic_mute_seq == ev_mseq {
                    assert_eq!(snap.mic_muted, ev_muted);
                }
            }
        }
        session_task.abort();
    }

    #[test]
    fn m38_active_status_snapshot_preserves_monotonic_seq_across_disabled_and_failed() {
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9443);
        crate::cup::install_global_startup_error(addr, "port busy".to_string());
        let failed = crate::cup::active_status_snapshot();
        assert!(failed.enabled && !failed.running);
        assert!(
            failed.status_seq > 0,
            "Failed snapshot phải giữ status_seq > 0 để phục hồi Lagged không bị UI bỏ qua"
        );

        crate::cup::reset_global_handle();
        let disabled = crate::cup::active_status_snapshot();
        assert!(!disabled.enabled);
        assert!(
            disabled.status_seq > failed.status_seq,
            "Disabled snapshot phải có status_seq tăng chặt so với Failed ({} <= {})",
            disabled.status_seq,
            failed.status_seq
        );
        // Bảo toàn tương thích caller cũ (`cup_server.rs:1554`): active_status() vẫn khớp CupStatus::disabled().
        assert_eq!(crate::cup::active_status(), CupStatus::disabled());
    }

    #[tokio::test]
    async fn n1_per_ip_cap_isolates_ips_and_releases_guard_and_rate_limits_warns() {
        let dir = tempfile::tempdir().unwrap();
        let mut owned = Arc::try_unwrap(test_shared(&dir)).ok().expect("unique");
        owned.config.max_concurrent_connections = 8;
        owned.config.max_connections_per_ip = 2;
        let shared = Arc::new(owned);

        let shutdown_rx = shared.shutdown_tx.subscribe();
        let held: Arc<Mutex<Vec<(u32, ConnectionPermits)>>> = Arc::new(Mutex::new(Vec::new()));
        let held_ref = Arc::clone(&held);

        let ip1: IpAddr = "10.0.0.1".parse().unwrap();
        let ip2: IpAddr = "10.0.0.2".parse().unwrap();
        let (tx_done, rx_done) = tokio::sync::oneshot::channel();
        let events = std::collections::VecDeque::from([
            Ok((1u32, SocketAddr::new(ip1, 1001))),
            Ok((2u32, SocketAddr::new(ip1, 1002))),
            // Kết nối thứ 3 từ ip1 phải bị đóng ngay, trong khi ip2 vẫn mở được 2 kết nối.
            Ok((3u32, SocketAddr::new(ip1, 1003))),
            Ok((4u32, SocketAddr::new(ip2, 2001))),
            Ok((5u32, SocketAddr::new(ip2, 2002))),
        ]);

        struct BarrierAcceptSource {
            events: std::collections::VecDeque<std::io::Result<(u32, SocketAddr)>>,
            done: Option<tokio::sync::oneshot::Sender<()>>,
        }
        impl AcceptSource for BarrierAcceptSource {
            type Stream = u32;
            fn accept_next(
                &mut self,
            ) -> Pin<
                Box<dyn Future<Output = std::io::Result<(Self::Stream, SocketAddr)>> + Send + '_>,
            > {
                Box::pin(async move {
                    if let Some(ev) = self.events.pop_front() {
                        return ev;
                    }
                    if let Some(tx) = self.done.take() {
                        let _ = tx.send(());
                    }
                    std::future::pending().await
                })
            }
        }

        let loop_task = tokio::spawn(run_accept_loop(
            BarrierAcceptSource {
                events,
                done: Some(tx_done),
            },
            Arc::clone(&shared),
            shutdown_rx,
            move |conn_id, _addr, permits, _shared| {
                let target = Arc::clone(&held_ref);
                async move {
                    target.lock().unwrap().push((conn_id, permits));
                }
            },
        ));

        rx_done.await.unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;
        let ids: Vec<u32> = held.lock().unwrap().iter().map(|(id, _)| *id).collect();
        assert_eq!(
            ids,
            vec![1, 2, 4, 5],
            "ip1 chỉ giữ 2 slot và ip2 giữ 2 slot"
        );

        held.lock().unwrap().clear();
        assert!(
            shared.per_ip_connections.lock().unwrap().is_empty(),
            "IpConnectionGuard phải giải phóng hoàn toàn khoá IP khi đóng"
        );
        let g = try_acquire_ip_connection(&shared, ip1).expect("sau giải phóng phải mở lại được");
        drop(g);
        assert!(shared.per_ip_connections.lock().unwrap().is_empty());

        let limiter = WarnRateLimiter::new(Duration::from_millis(80));
        let t0 = Instant::now();
        assert_eq!(limiter.should_emit(t0), Some(0));
        for ms in 1..=9u64 {
            assert_eq!(limiter.should_emit(t0 + Duration::from_millis(ms)), None);
        }
        assert_eq!(
            limiter.should_emit(t0 + Duration::from_millis(90)),
            Some(9),
            "phải báo số lần bị dìm sau cửa sổ warn"
        );

        let _ = shared.shutdown_tx.send_replace(true);
        let _ = loop_task.await;
    }

    #[tokio::test]
    async fn n13_pair_save_and_unpair_async_never_hold_paired_mutex_during_fsync() {
        let dir = tempfile::tempdir().unwrap();
        let shared = test_shared(&dir);
        let handle = CupHandle {
            shared: Arc::clone(&shared),
        };

        let entered = Arc::new(std::sync::Mutex::new(
            None::<tokio::sync::oneshot::Sender<()>>,
        ));
        let gate = Arc::new(std::sync::Mutex::new(
            None::<tokio::sync::oneshot::Receiver<()>>,
        ));

        // 1. Khi commit_pairing_blocking đang ở pha ghi đĩa, không khoá nào của server bị giữ.
        let generation = {
            let mut pairing = shared.pairing.lock().unwrap();
            let _code = pairing.open(Duration::from_secs(60));
            pairing.claim_attempt(Instant::now()).unwrap().generation
        };
        let (tx_enter, rx_enter) = tokio::sync::oneshot::channel();
        let (tx_release, rx_release) = tokio::sync::oneshot::channel();
        *entered.lock().unwrap() = Some(tx_enter);
        *gate.lock().unwrap() = Some(rx_release);

        let e_ref = Arc::clone(&entered);
        let g_ref = Arc::clone(&gate);
        *shared.save_hook.lock().unwrap() = Some(Arc::new(move || {
            if let Some(tx) = e_ref.lock().unwrap().take() {
                let _ = tx.send(());
            }
            if let Some(rx) = g_ref.lock().unwrap().take() {
                let _ = rx.blocking_recv();
            }
        }));

        let pair_task = tokio::task::spawn_blocking({
            let s = Arc::clone(&shared);
            move || {
                commit_pairing_blocking(
                    &s,
                    generation,
                    PairedDeviceEntry {
                        record: liva_body_link::PairedDeviceRecord {
                            device_id: "cup-n13".to_string(),
                            device_name: "N13 Cup".to_string(),
                            token_sha256: [1u8; 32],
                            client_cert_sha256: [2u8; 32],
                        },
                        paired_at_ms: 100,
                    },
                )
            }
        });

        rx_enter.await.unwrap();
        assert!(
            shared.paired_devices.try_lock().is_ok(),
            "N13: không được giữ paired_devices mutex trong lúc ghi đĩa khi ghép đôi"
        );
        let _ = handle.status();
        let _ = tx_release.send(());
        assert!(pair_task.await.unwrap().is_ok());
        assert_eq!(handle.status().paired_devices.len(), 1);

        // 2. Khi unpair_async đang ở pha ghi đĩa, paired_devices mutex cũng phải tự do.
        let (tx_enter2, rx_enter2) = tokio::sync::oneshot::channel();
        let (tx_release2, rx_release2) = tokio::sync::oneshot::channel();
        *entered.lock().unwrap() = Some(tx_enter2);
        *gate.lock().unwrap() = Some(rx_release2);

        let unpair_task = tokio::spawn({
            let h = handle.clone();
            async move { h.unpair_async(Some("cup-n13")).await }
        });

        rx_enter2.await.unwrap();
        assert!(
            shared.paired_devices.try_lock().is_ok(),
            "N13: không được giữ paired_devices mutex trong lúc fsync của unpair_async"
        );
        let st = handle.status();
        assert!(st.paired_devices.is_empty());
        let _ = tx_release2.send(());
        let outcome = unpair_task.await.unwrap().unwrap();
        assert_eq!(outcome.removed_device_ids, vec!["cup-n13".to_string()]);
    }

    #[test]
    fn device_reconnect_limiter_enforces_window_and_isolates_devices() {
        let limiter = DeviceReconnectLimiter::new(2, Duration::from_millis(100));
        let t0 = Instant::now();
        assert!(limiter.check_and_record("cup-a", t0));
        assert!(limiter.check_and_record("cup-a", t0 + Duration::from_millis(10)));
        assert!(!limiter.check_and_record("cup-a", t0 + Duration::from_millis(20)));
        assert!(
            limiter.check_and_record("cup-b", t0 + Duration::from_millis(20)),
            "thiết bị khác không bị ảnh hưởng"
        );
        assert!(
            limiter.check_and_record("cup-a", t0 + Duration::from_millis(101)),
            "sau cửa sổ thời gian phải cho nối lại"
        );
        limiter.remove(Some("cup-a"));
        assert!(limiter.check_and_record("cup-a", t0 + Duration::from_millis(102)));
    }
}
