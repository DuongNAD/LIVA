#![forbid(unsafe_code)]
//! Crate `liva-cup-bridge`: tiến trình cầu nối trên cốc (Raspberry Pi).
//!
//! - Giữ kết nối TLS 1.3 mTLS ghim vân tay tới máy chủ LIVA (`:9443`) và tự nối lại backoff.
//! - Thực hiện phía cốc của ghép đôi SPAKE2 (`PAIR_START` -> `PAIR_RESULT`), lưu bí mật vào tệp `0600`.
//! - Phục vụ bundle web cốc trên `http://127.0.0.1:9444/` (chèn `<meta name="liva-cup-token">`)
//!   và mở cầu WebSocket `/ws` chỉ trên loopback với xác thực `Sec-WebSocket-Protocol` (Phương án A)
//!   hoặc `Authorization: Bearer`.

pub mod error;
pub mod local_ws;
pub mod protocol;
pub mod static_files;
pub mod store;
pub mod upstream;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;

use liva_body_link::{CertFingerprint, DEFAULT_LOCAL_BRIDGE_PORT, SelfSignedIdentity};
use tokio::sync::{broadcast, mpsc, watch};
use zeroize::Zeroizing;

use tracing::Metadata;
use tracing::subscriber::Interest;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::{Context, Filter};
use tracing_subscriber::prelude::*;

pub use crate::error::BridgeError;
pub use crate::local_ws::is_allowed_peer_ip;
pub use crate::protocol::{
    BridgeControlEvent, ClientControlCommand, ConnectionState, DEFAULT_MAX_LOCAL_CLIENTS,
    MAX_CONTROL_TEXT_BYTES, MAX_STATIC_FILE_BYTES, MAX_WS_BINARY_FRAME_BYTES, WS_PATH,
    WS_SUBPROTOCOL, WS_TOKEN_PREFIX, validate_relay_frame,
};
use crate::static_files::StaticWebDir;
pub use crate::store::{
    BridgeStore, PairedServerRecord, ct_eq_str, generate_session_token, write_session_token_file,
};
use crate::upstream::{DownstreamPacket, UpstreamConfig, run_upstream_manager};
pub use crate::upstream::{MIN_BACKOFF_FLOOR, compute_backoff_with_jitter};

/// Trả `true` cho mọi target thuộc `tungstenite`, `tokio_tungstenite` hoặc `hyper`.
///
/// Các crate này ghi nguyên nội dung khung WebSocket hoặc HTTP header (chứa mã ghép đôi SPAKE2
/// và `liva-token.<hex>`) ở mức `TRACE` thông qua `log` bridge.
pub fn is_blocked_log_target(target: &str) -> bool {
    ["tungstenite", "tokio_tungstenite", "hyper"]
        .into_iter()
        .any(|prefix| {
            target == prefix
                || target
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with("::"))
        })
}

/// Bộ lọc layer bất khả ghi đè: luôn chặn các target nhạy cảm dù `RUST_LOG=tungstenite::protocol=trace`.
pub struct SafeBridgeFilter {
    env: EnvFilter,
}

impl SafeBridgeFilter {
    pub fn from_env_or(default_spec: &str) -> Self {
        let env =
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default_spec));
        Self { env }
    }

    pub fn from_spec(spec: &str) -> Self {
        Self {
            env: EnvFilter::new(spec),
        }
    }
}

impl<S> Filter<S> for SafeBridgeFilter
where
    EnvFilter: Filter<S>,
{
    fn enabled(&self, meta: &Metadata<'_>, cx: &Context<'_, S>) -> bool {
        if is_blocked_log_target(meta.target()) {
            return false;
        }
        Filter::<S>::enabled(&self.env, meta, cx)
    }

    fn callsite_enabled(&self, meta: &'static Metadata<'static>) -> Interest {
        if is_blocked_log_target(meta.target()) {
            return Interest::never();
        }
        Filter::<S>::callsite_enabled(&self.env, meta)
    }

    fn max_level_hint(&self) -> Option<tracing::level_filters::LevelFilter> {
        Filter::<S>::max_level_hint(&self.env)
    }
}

/// Tạo `EnvFilter` chuẩn cho caller vẫn cần đối tượng `EnvFilter` (giữ tương thích).
pub fn build_env_filter(default_spec: &str) -> EnvFilter {
    let mut filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default_spec));
    for directive in ["tungstenite=off", "tokio_tungstenite=off", "hyper=off"] {
        if let Ok(parsed) = directive.parse() {
            filter = filter.add_directive(parsed);
        }
    }
    filter
}

/// Khởi tạo hệ thống log chuẩn của `liva-cup-bridge` với `SafeBridgeFilter` đọc `RUST_LOG`.
pub fn init_bridge_logging() {
    let layer = tracing_subscriber::fmt::layer().with_filter(SafeBridgeFilter::from_env_or("info"));
    let _ = tracing_subscriber::registry().with(layer).try_init();
}

/// Khởi tạo logging kèm writer tuỳ biến và `spec` chỉ định (không phụ thuộc `RUST_LOG` môi trường).
pub fn init_bridge_logging_with_writer<W>(spec: &str, writer: W)
where
    W: for<'a> tracing_subscriber::fmt::MakeWriter<'a> + Send + Sync + 'static,
{
    let layer = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer(writer)
        .with_filter(SafeBridgeFilter::from_spec(spec));
    tracing_subscriber::registry().with(layer).init();
}

/// Cấu hình khởi chạy cầu nối `liva-cup-bridge`.
#[derive(Debug, Clone)]
pub struct BridgeConfig {
    pub ws_bind: SocketAddr,
    pub state_dir: PathBuf,
    pub web_dir: Option<PathBuf>,
    pub session_token_file: Option<PathBuf>,
    pub max_clients: usize,
    pub device_name: String,
    pub initial_backoff: Duration,
    pub max_backoff: Duration,
}

impl Default for BridgeConfig {
    fn default() -> Self {
        Self {
            ws_bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), DEFAULT_LOCAL_BRIDGE_PORT),
            state_dir: PathBuf::from("/var/lib/liva-cup-bridge"),
            web_dir: None,
            session_token_file: None,
            max_clients: DEFAULT_MAX_LOCAL_CLIENTS,
            device_name: "liva-cup".to_string(),
            initial_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(30),
        }
    }
}

/// Handle điều khiển một thực thể `BridgeServer` đang chạy.
pub struct BridgeHandle {
    local_addr: SocketAddr,
    identity: SelfSignedIdentity,
    session_token: Zeroizing<String>,
    shutdown_tx: watch::Sender<bool>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl BridgeHandle {
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn cup_fingerprint(&self) -> CertFingerprint {
        self.identity.fingerprint()
    }

    pub fn cup_fingerprint_hex(&self) -> String {
        self.identity.fingerprint_hex()
    }

    /// Trả session token phiên hiện tại (chủ yếu cho kiểm thử tự động nội bộ; không ghi ra log).
    pub fn session_token(&self) -> &str {
        &self.session_token
    }

    /// Gửi tín hiệu tắt sạch cho cả máy chủ cục bộ và trình quản lý chiều ra LIVA.
    pub async fn shutdown(self) {
        let _ = self.shutdown_tx.send(true);
        for task in self.tasks {
            let _ = task.await;
        }
    }
}

/// Máy chủ cầu nối `liva-cup-bridge`.
pub struct BridgeServer;

impl BridgeServer {
    /// Khởi chạy máy chủ HTTP/WS cục bộ (`ws://127.0.0.1:9444`) và trình quản lý TLS 1.3 chiều ra LIVA.
    pub async fn start(cfg: BridgeConfig) -> Result<BridgeHandle, BridgeError> {
        let static_web = match &cfg.web_dir {
            Some(dir) => Some(StaticWebDir::open(dir)?),
            None => None,
        };
        if let Some(ref web) = static_web {
            if web.contains_path(&cfg.state_dir)? {
                return Err(BridgeError::InvalidConfig(
                    "state_dir không được nằm bên trong web_dir".to_string(),
                ));
            }
            if let Some(ref token_path) = cfg.session_token_file
                && web.contains_path(token_path)?
            {
                return Err(BridgeError::InvalidConfig(
                    "session_token_file không được nằm bên trong web_dir".to_string(),
                ));
            }
        }

        let store = BridgeStore::new(cfg.state_dir.clone());
        let identity = store.load_or_generate_identity(&cfg.device_name)?;
        let session_token = generate_session_token();
        if let Some(ref token_path) = cfg.session_token_file {
            write_session_token_file(token_path, &session_token)?;
        }

        let initial_status = match store.load_paired_server()? {
            Some(rec) => BridgeControlEvent::Status {
                connection: ConnectionState::Connecting,
                paired: true,
                server_host: Some(rec.host),
                server_port: Some(rec.port),
                server_fp: Some(rec.server_fp_hex),
                attempt: 0,
                backoff_ms: 0,
            },
            None => BridgeControlEvent::Status {
                connection: ConnectionState::Unpaired,
                paired: false,
                server_host: None,
                server_port: None,
                server_fp: None,
                attempt: 0,
                backoff_ms: 0,
            },
        };

        let (cmd_tx, cmd_rx) = mpsc::channel(64);
        let (status_tx, status_rx) = watch::channel(initial_status);
        let (downstream_tx, _) = broadcast::channel::<DownstreamPacket>(128);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        let (bound_addr, listener, local_state) = local_ws::bind_and_prepare(
            cfg.ws_bind,
            session_token.clone(),
            static_web,
            cfg.max_clients,
            cmd_tx,
            status_rx,
            downstream_tx.clone(),
        )
        .await?;

        let initial_backoff = cfg.initial_backoff.max(MIN_BACKOFF_FLOOR);
        let max_backoff = cfg.max_backoff.max(initial_backoff);
        let up_cfg = UpstreamConfig {
            device_name: cfg.device_name,
            initial_backoff,
            max_backoff,
        };
        let upstream_identity = identity.clone();
        let upstream_shutdown = shutdown_rx.clone();
        let upstream_task = tokio::spawn(async move {
            run_upstream_manager(
                up_cfg,
                store,
                upstream_identity,
                cmd_rx,
                status_tx,
                downstream_tx,
                upstream_shutdown,
            )
            .await;
        });

        let local_task = tokio::spawn(async move {
            local_ws::run_local_server(listener, local_state, shutdown_rx).await;
        });

        Ok(BridgeHandle {
            local_addr: bound_addr,
            identity,
            session_token,
            shutdown_tx,
            tasks: vec![upstream_task, local_task],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocked_log_targets_ignore_child_overrides() {
        assert!(is_blocked_log_target("tungstenite"));
        assert!(is_blocked_log_target("tungstenite::protocol"));
        assert!(is_blocked_log_target("tokio_tungstenite::tungstenite"));
        assert!(is_blocked_log_target("hyper::proto::h1::conn"));
        assert!(!is_blocked_log_target("liva_cup_bridge::upstream"));
        assert!(!is_blocked_log_target("hyperion"));
    }
}
