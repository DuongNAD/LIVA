#![forbid(unsafe_code)]
//! Binary CLI `liva-cup-bridge`: cầu nối chạy trên cốc (Raspberry Pi) nối WebView localhost với LIVA Body Link TLS 1.3.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use clap::Parser;
use liva_cup_bridge::{BridgeConfig, BridgeServer, DEFAULT_MAX_LOCAL_CLIENTS};
use tracing::{error, info};

#[derive(Debug, Parser)]
#[command(
    name = "liva-cup-bridge",
    about = "LIVA Body Link v1 cup bridge (TLS 1.3 + SPAKE2 upstream, loopback HTTP/WS localhost)"
)]
struct Cli {
    /// Địa chỉ lắng nghe nội bộ cho HTTP/WebSocket (chỉ chấp nhận loopback, mặc định 127.0.0.1:9444).
    #[arg(long, default_value = "127.0.0.1:9444")]
    ws_bind: SocketAddr,

    /// Thư mục lưu chứng chỉ cốc và hồ sơ máy chủ đã ghép (tệp quyền 0600 trên Unix).
    #[arg(long, default_value = "/var/lib/liva-cup-bridge")]
    state_dir: PathBuf,

    /// Thư mục chứa bundle web của cốc (ví dụ liva-ui/dist) phục vụ tại http://127.0.0.1:9444/.
    #[arg(long)]
    web_dir: Option<PathBuf>,

    /// Tuỳ chọn ghi token phiên cục bộ ra tệp quyền 0600 (tuyệt đối không in ra log/stdout).
    #[arg(long)]
    session_token_file: Option<PathBuf>,

    /// Số kết nối WebSocket cục bộ đồng thời tối đa.
    #[arg(long, default_value_t = DEFAULT_MAX_LOCAL_CLIENTS)]
    max_clients: usize,

    /// Tên hiển thị thiết bị cốc gửi trong HELLO và PAIR_START.
    #[arg(long, default_value = "liva-cup")]
    device_name: String,

    /// Thời gian backoff khởi đầu khi nối lại (ms).
    #[arg(long, default_value_t = 1000)]
    initial_backoff_ms: u64,

    /// Trần backoff tối đa khi nối lại (ms).
    #[arg(long, default_value_t = 30_000)]
    max_backoff_ms: u64,
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    let cfg = BridgeConfig {
        ws_bind: cli.ws_bind,
        state_dir: cli.state_dir,
        web_dir: cli.web_dir,
        session_token_file: cli.session_token_file,
        max_clients: cli.max_clients,
        device_name: cli.device_name,
        initial_backoff: Duration::from_millis(cli.initial_backoff_ms.max(10)),
        max_backoff: Duration::from_millis(cli.max_backoff_ms.max(cli.initial_backoff_ms).max(10)),
    };

    let handle = match BridgeServer::start(cfg).await {
        Ok(h) => h,
        Err(err) => {
            error!(error = %err, "không khởi động được liva-cup-bridge");
            std::process::exit(2);
        }
    };

    info!(
        local_addr = %handle.local_addr(),
        cup_fp = %handle.cup_fingerprint_hex(),
        "liva-cup-bridge sẵn sàng (nhấn Ctrl+C để dừng)"
    );

    let _ = tokio::signal::ctrl_c().await;
    handle.shutdown().await;
}
