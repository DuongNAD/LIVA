#![forbid(unsafe_code)]
//! Binary CLI `liva-sim`: máy chủ LIVA giả lập giao tiếp qua Body Link v1 trên TLS 1.3 hoặc loopback dev.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use clap::Parser;
use liva_body_link::{
    DEFAULT_PAIR_TTL_SECS, IdentityRole, SelfSignedIdentity, format_pairing_qr_uri,
};
use liva_body_sim::{SimConfig, SimServer};
use tracing::{error, info};

#[derive(Debug, Parser)]
#[command(
    name = "liva-sim",
    about = "LIVA Body Link v1 simulator (TLS 1.3 + SPAKE2 hoặc loopback-only dev mode)"
)]
struct Cli {
    /// Địa chỉ lắng nghe (mặc định 127.0.0.1:9443).
    #[arg(long, default_value = "127.0.0.1:9443")]
    bind: SocketAddr,

    /// Bật chế độ TLS 1.3 mTLS + ghép đôi SPAKE2 (khuyến nghị cho B5 & kết nối LAN).
    #[arg(long, default_value_t = false)]
    tls: bool,

    /// Tự động mở cửa sổ ghép đôi 120 giây khi khởi động cùng `--tls` (không in mã PIN trừ khi truyền `--print-pin`, `SEC-CUP-06`).
    #[arg(long, default_value_t = false)]
    pair: bool,

    /// In mã ghép đôi 6 số và `qr_uri` ra `stderr` khi bật `--tls --pair` (mặc định tắt để tránh rò PIN vào log, `SEC-CUP-06`).
    #[arg(long, default_value_t = false)]
    print_pin: bool,

    /// Bắt buộc bật cờ phát triển để chạy TCP thuần trên loopback (tắt mặc định, `QD-BODYLINK` Q5).
    #[arg(long, default_value_t = false)]
    insecure_loopback_dev: bool,

    /// Token xác thực phát triển dùng cho `--insecure-loopback-dev`.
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

/// Tạo dòng xuất mã PIN ghép đôi cho dev CLI chỉ khi có cờ `--print-pin` (`SEC-CUP-06`).
/// Mặc định trả `None` để tuyệt đối không in PIN/QR vào log `tracing::info!`.
fn format_pairing_pin_output(code: &str, qr_uri: &str, print_pin: bool) -> Option<String> {
    if !print_pin {
        return None;
    }
    Some(format!(
        "[DEV-SIM-ONLY] pairing_code={code} ttl_secs={DEFAULT_PAIR_TTL_SECS} qr_uri={qr_uri}"
    ))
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
    if cli.tls && cli.insecure_loopback_dev {
        error!("không thể bật đồng thời --tls và --insecure-loopback-dev");
        std::process::exit(2);
    }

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

    let server = if cli.tls {
        let identity = match SelfSignedIdentity::generate("liva-sim", IdentityRole::Server) {
            Ok(id) => id,
            Err(err) => {
                error!("{err}");
                std::process::exit(1);
            }
        };
        let fp = identity.fingerprint();
        let fp_hex = identity.fingerprint_hex();
        let srv = match SimServer::bind_tls(cli.bind, identity, config).await {
            Ok(s) => s,
            Err(err) => {
                error!("{err}");
                std::process::exit(2);
            }
        };
        info!(server_fp = %fp_hex, "chứng chỉ tự ký TLS 1.3 sẵn sàng");
        if cli.pair {
            let code = srv.open_pairing_window(Duration::from_secs(DEFAULT_PAIR_TTL_SECS));
            let addr = srv.local_addr();
            let qr_uri = format_pairing_qr_uri(&addr.ip().to_string(), addr.port(), &fp, &code)
                .unwrap_or_default();
            info!(
                ttl_secs = DEFAULT_PAIR_TTL_SECS,
                print_pin = cli.print_pin,
                "cửa sổ ghép đôi SPAKE2 đang mở (1 lần thử; truyền --print-pin để hiện mã ghép đôi)"
            );
            if let Some(pin_line) = format_pairing_pin_output(&code, &qr_uri, cli.print_pin) {
                eprintln!("{pin_line}");
            }
        }
        srv
    } else {
        match SimServer::bind_plaintext_loopback(cli.bind, config).await {
            Ok(s) => s,
            Err(err) => {
                error!("{err}");
                std::process::exit(2);
            }
        }
    };

    info!(
        addr = %server.local_addr(),
        "liva-sim sẵn sàng (nhấn Ctrl+C để dừng)"
    );
    let _ = tokio::signal::ctrl_c().await;
    server.shutdown();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sec_cup_06_default_pair_hides_pin_and_requires_print_pin_flag() {
        let cli_default = Cli::parse_from(["liva-sim", "--tls", "--pair"]);
        assert!(cli_default.pair);
        assert!(!cli_default.print_pin);
        assert_eq!(
            format_pairing_pin_output(
                "482-915",
                "liva-pair://v1?code=482915",
                cli_default.print_pin
            ),
            None
        );

        let cli_explicit = Cli::parse_from(["liva-sim", "--tls", "--pair", "--print-pin"]);
        assert!(cli_explicit.print_pin);
        let line = format_pairing_pin_output(
            "482-915",
            "liva-pair://v1?code=482915",
            cli_explicit.print_pin,
        )
        .expect("cờ --print-pin phải xuất dòng mã ghép đôi");
        assert!(line.contains("[DEV-SIM-ONLY]"));
        assert!(line.contains("pairing_code=482-915"));
        assert!(line.contains("qr_uri=liva-pair://v1?code=482915"));
    }
}
