#![forbid(unsafe_code)]
//! Crate `liva-cup-bridge`: tiến trình cầu nối trên cốc (Raspberry Pi).
//!
//! - Giữ kết nối TLS 1.3 mTLS ghim vân tay tới máy chủ LIVA (`:9443`) và tự nối lại backoff.
//! - Thực hiện phía cốc của ghép đôi SPAKE2 (`PAIR_START` -> `PAIR_RESULT`), lưu bí mật vào tệp `0600`.
//! - Phục vụ bundle web cốc trên `http://127.0.0.1:9444/` (chèn `<meta name="liva-cup-token">`)
//!   và mở cầu WebSocket `/ws` chỉ trên loopback với xác thực `Sec-WebSocket-Protocol` (Phương án A)
//!   hoặc `Authorization: Bearer`.

pub mod error;
pub mod health;
pub mod local_ws;
pub mod mcp;
pub mod protocol;
pub mod static_files;
pub mod store;
pub mod upstream;
pub mod wled;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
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
pub use crate::health::{
    AudioProbe, DEFAULT_HEALTH_TIMEOUT, HealthConfig, HealthReport, LivaReachability,
    MicMuteHealth, MockAudioProbe, PairingHealth, SystemAudioProbe, WledHealth,
    format_health_report, run_health_check, run_health_check_with_audio,
};
pub use crate::local_ws::is_allowed_peer_ip;
pub use crate::mcp::{
    CUP_MCP_CAPABILITY, CUP_MCP_PROTOCOL_VERSION, CUP_MCP_SERVER_NAME, CupMcpServer,
    MAX_CUP_MCP_IN_FLIGHT, MAX_PHOTO_RAW_BYTES, McpServerConfig, UiMcpBroker,
};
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
pub use crate::wled::{
    DEFAULT_WLED_MAX_BRIGHTNESS, DEFAULT_WLED_TIMEOUT, WLED_ALLOWED_PATHS, WledConfig,
};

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
    pub mcp: McpServerConfig,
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
            mcp: McpServerConfig::default(),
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

        let verified_state_dir =
            ensure_dir_and_verify_outside(&cfg.state_dir, static_web.as_ref(), true, "state_dir")?;
        let verified_token_path = match &cfg.session_token_file {
            Some(token_path) => Some(prepare_checked_file_path(
                token_path,
                static_web.as_ref(),
                "session_token_file",
            )?),
            None => None,
        };

        let store = BridgeStore::new(verified_state_dir);
        let identity = store.load_or_generate_identity(&cfg.device_name)?;
        let session_token = generate_session_token();
        if let Some(ref token_path) = verified_token_path {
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

        let ui_broker = std::sync::Arc::new(UiMcpBroker::new(downstream_tx.clone()));
        let mcp_server = std::sync::Arc::new(
            CupMcpServer::new(cfg.mcp, std::sync::Arc::clone(&ui_broker))
                .map_err(BridgeError::InvalidConfig)?,
        );

        let (bound_addr, listener, local_state) = local_ws::bind_and_prepare(
            cfg.ws_bind,
            session_token.clone(),
            static_web,
            cfg.max_clients,
            cmd_tx,
            status_rx,
            downstream_tx.clone(),
            ui_broker,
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
                mcp_server,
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

fn ensure_dir_and_verify_outside(
    dir: &Path,
    static_web: Option<&StaticWebDir>,
    create_private: bool,
    label: &str,
) -> Result<PathBuf, BridgeError> {
    let existed_before = dir.exists();
    store::ensure_parent_dir(dir, create_private)?;
    let canon = std::fs::canonicalize(dir)?;
    if !canon.is_dir() {
        return Err(BridgeError::InvalidConfig(format!(
            "{label} không phải thư mục"
        )));
    }
    if let Some(web) = static_web
        && canon.starts_with(web.root())
    {
        if !existed_before {
            let _ = std::fs::remove_dir(&canon);
        }
        return Err(BridgeError::InvalidConfig(format!(
            "{label} không được nằm bên trong web_dir"
        )));
    }
    Ok(canon)
}

fn prepare_checked_file_path(
    path: &Path,
    static_web: Option<&StaticWebDir>,
    label: &str,
) -> Result<PathBuf, BridgeError> {
    let file_name = path
        .file_name()
        .ok_or_else(|| BridgeError::InvalidConfig(format!("{label} không có tên tệp hợp lệ")))?;
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let canon_parent = ensure_dir_and_verify_outside(parent, static_web, false, label)?;
    let final_path = canon_parent.join(file_name);
    if let Some(web) = static_web
        && let Ok(canon_file) = std::fs::canonicalize(&final_path)
        && canon_file.starts_with(web.root())
    {
        return Err(BridgeError::InvalidConfig(format!(
            "{label} không được nằm bên trong web_dir"
        )));
    }
    Ok(final_path)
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

    #[cfg(unix)]
    #[test]
    fn ensure_dir_and_verify_outside_catches_symlink_parent_escape() {
        let outer = tempfile::tempdir().expect("outer tempdir");
        let web_dir = outer.path().join("web");
        let sub_dir = web_dir.join("sub");
        std::fs::create_dir_all(&sub_dir).expect("mkdir web/sub");
        std::os::unix::fs::symlink(&sub_dir, outer.path().join("link")).expect("symlink");

        let web = StaticWebDir::open(&web_dir).expect("open web_dir");
        let escaped = outer.path().join("link/../state");
        let err = ensure_dir_and_verify_outside(&escaped, Some(&web), true, "state_dir")
            .expect_err("phải từ chối sau khi tạo thư mục và canonicalize");
        assert!(matches!(err, BridgeError::InvalidConfig(_)));
        assert!(!web_dir.join("state").exists());
    }
}
