#![forbid(unsafe_code)]
//! Binary CLI `liva-cup-bridge`: cầu nối chạy trên cốc (Raspberry Pi) nối WebView localhost với LIVA Body Link TLS 1.3.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use clap::Parser;
use liva_cup_bridge::{
    BridgeConfig, BridgeServer, DEFAULT_MAX_LOCAL_CLIENTS, DEFAULT_WLED_MAX_BRIGHTNESS,
    HealthConfig, McpServerConfig, WledConfig, format_health_report, run_health_check,
};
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

    /// URL gốc cố định của ESP32 WLED trong mạng cục bộ (chỉ IP LAN RFC1918/ULA hoặc *.local, ví dụ http://wled-lyra.local; cấm loopback ở production).
    #[arg(long)]
    wled_url: Option<String>,

    /// Trần độ sáng tối đa cho WLED (0..=128) để tôn trọng giới hạn dòng ABL 500 mA.
    #[arg(long, default_value_t = DEFAULT_WLED_MAX_BRIGHTNESS)]
    wled_max_brightness: u8,

    /// Timeout cho mỗi lời gọi HTTP tới ESP32 WLED (ms).
    #[arg(long, default_value_t = 2500)]
    wled_timeout_ms: u64,

    /// Số dòng GPIO trên Linux để đọc nút tắt mic phần mềm (ví dụ 17 cho GPIO17 / pin 11 Pi 5).
    /// Mặc định tắt để máy phát triển không chạm thiết bị GPIO.
    #[arg(long)]
    mute_button_gpio: Option<u32>,

    /// Đường dẫn character device GPIO tuỳ chọn (mặc định tự dò GPIO<line> / pinctrl-rp1 / /dev/gpiochip0).
    #[arg(long)]
    mute_button_chip: Option<PathBuf>,

    /// Chế độ chỉ-đọc in tình trạng cốc (ghép đôi, nối LIVA, WLED, mic, âm thanh, phiên bản) rồi thoát; tuyệt đối không in bí mật.
    #[arg(long, alias = "status", default_value_t = false)]
    health: bool,

    /// Timeout kiểm tra kết nối TCP tới LIVA trong chế độ --health (ms).
    #[arg(long, default_value_t = 2000)]
    health_timeout_ms: u64,

    /// CHỈ DÙNG CHO KIỂM THỬ/DEV: cho phép `--wled-url` trỏ tới loopback (127.0.0.1/localhost/[::1]).
    /// Mặc định tắt ở production (SEC-CUP-01); tên miền `*.local` phân giải về loopback vẫn luôn bị chặn.
    #[arg(long, default_value_t = false, hide = true)]
    allow_loopback_wled_for_test: bool,
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let wled = cli.wled_url.map(|base_url| WledConfig {
        base_url,
        timeout: Duration::from_millis(cli.wled_timeout_ms.max(250)),
        max_brightness: cli.wled_max_brightness.min(DEFAULT_WLED_MAX_BRIGHTNESS),
        allow_loopback_for_test: cli.allow_loopback_wled_for_test,
    });

    if cli.health {
        let health_cfg = HealthConfig {
            state_dir: cli.state_dir,
            wled,
            connect_timeout: Duration::from_millis(cli.health_timeout_ms.max(200)),
        };
        let report = run_health_check(&health_cfg).await;
        print!("{}", format_health_report(&report));
        return;
    }

    liva_cup_bridge::init_bridge_logging();
    if cli.allow_loopback_wled_for_test {
        tracing::warn!(
            "SEC-CUP-01: đang bật cờ dev/test --allow-loopback-wled-for-test; KHÔNG dùng cờ này trên Raspberry Pi production"
        );
    }
    let init_backoff_ms = cli.initial_backoff_ms.max(250);
    let max_backoff_ms = cli.max_backoff_ms.max(init_backoff_ms);
    let cfg = BridgeConfig {
        ws_bind: cli.ws_bind,
        state_dir: cli.state_dir,
        web_dir: cli.web_dir,
        session_token_file: cli.session_token_file,
        max_clients: cli.max_clients,
        device_name: cli.device_name,
        initial_backoff: Duration::from_millis(init_backoff_ms),
        max_backoff: Duration::from_millis(max_backoff_ms),
        mcp: McpServerConfig {
            wled,
            camera_tool_enabled: false, // Tắt cứng ở v1 theo QD-BODYLINK Q7
            ..McpServerConfig::default()
        },
        mute_button_gpio: cli.mute_button_gpio,
        mute_button_chip: cli.mute_button_chip,
        ..BridgeConfig::default()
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
