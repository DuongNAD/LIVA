#![forbid(unsafe_code)]
//! Binary CLI `liva-sim`: máy chủ LIVA giả lập giao tiếp qua Body Link v1 trên loopback dev.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use clap::Parser;
use liva_body_sim::{SimConfig, SimServer};
use tracing::{error, info};

#[derive(Debug, Parser)]
#[command(
    name = "liva-sim",
    about = "LIVA Body Link v1 simulator (loopback-only dev mode, QD-BODYLINK Q5)"
)]
struct Cli {
    /// Địa chỉ lắng nghe (chỉ chấp nhận loopback 127.0.0.1 hoặc ::1 khi chưa bật TLS ở B5).
    #[arg(long, default_value = "127.0.0.1:9443")]
    bind: SocketAddr,

    /// Bắt buộc bật cờ phát triển để chạy TCP thuần trên loopback (tắt mặc định).
    #[arg(long, default_value_t = false)]
    insecure_loopback_dev: bool,

    /// Token xác thực phát triển mà client giả lập phải gửi trong HELLO.
    #[arg(long, default_value = "dev-sim-token")]
    token: String,

    /// Đường dẫn tệp WAV PCM16 mono tuỳ chọn thay thế câu thu sẵn mặc định.
    #[arg(long)]
    wav: Option<PathBuf>,

    /// Đường dẫn tệp JSON viseme tương ứng với --wav.
    #[arg(long)]
    visemes: Option<PathBuf>,

    /// Nhịp phát mỗi chunk 100 ms (ms).
    #[arg(long, default_value_t = 100)]
    pace_ms: u64,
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
    let mut config = SimConfig {
        allow_insecure_loopback_dev: cli.insecure_loopback_dev,
        expected_auth_token: cli.token,
        chunk_pace: Duration::from_millis(cli.pace_ms),
        ..SimConfig::default()
    };

    if let (Some(wav_path), Some(vis_path)) = (&cli.wav, &cli.visemes)
        && let Err(err) = config.load_clip_from_files(wav_path, vis_path)
    {
        error!("{err}");
        std::process::exit(1);
    }

    let server = match SimServer::bind_plaintext_loopback(cli.bind, config).await {
        Ok(s) => s,
        Err(err) => {
            error!("{err}");
            std::process::exit(2);
        }
    };

    info!(
        addr = %server.local_addr(),
        "liva-sim sẵn sàng (nhấn Ctrl+C để dừng)"
    );
    let _ = tokio::signal::ctrl_c().await;
    server.shutdown();
}
