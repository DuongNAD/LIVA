//! Chẩn đoán chỉ-đọc `liva-cup-bridge --health` cho người lắp ráp Cốc Lyra (Thẻ K3).
//!
//! Quy tắc bảo mật bất biến:
//! - **Chỉ đọc (read-only):** tuyệt đối không tạo/ghi tệp trong `state_dir`, không sinh khóa mới,
//!   không mở cổng mạng lắng nghe.
//! - **Không bao giờ in bí mật:** không đọc `session.token` hay khóa riêng trong `cup_identity.json`;
//!   khi kiểm `paired_server.json`, bỏ ngay `auth_token` và dấu vân tay chứng chỉ khỏi báo cáo
//!   (cấu trúc `HealthReport` không chứa bất kỳ trường bí mật nào).

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde::Deserialize;
use tokio::net::TcpStream;

use crate::store::BridgeStore;
use crate::wled::{WledClient, WledConfig};

/// Timeout mặc định khi dò TCP tới LIVA và HTTP tới WLED trong lệnh `--health`.
pub const DEFAULT_HEALTH_TIMEOUT: Duration = Duration::from_millis(2_000);

const IDENTITY_FILE_NAME: &str = "cup_identity.json";
const MIC_MUTE_STATE_FILE_NAME: &str = "mic_mute_state.json";

/// Cấu hình cho lệnh chẩn đoán `liva-cup-bridge --health`.
#[derive(Debug, Clone)]
pub struct HealthConfig {
    pub state_dir: PathBuf,
    pub wled: Option<WledConfig>,
    pub connect_timeout: Duration,
}

impl Default for HealthConfig {
    fn default() -> Self {
        Self {
            state_dir: PathBuf::from("/var/lib/liva-cup-bridge"),
            wled: None,
            connect_timeout: DEFAULT_HEALTH_TIMEOUT,
        }
    }
}

/// Thông tin ghép đôi an toàn (đã loại bỏ hoàn toàn `auth_token` và `server_fp_hex`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingHealth {
    Unpaired,
    Paired {
        host: String,
        port: u16,
        device_id: String,
    },
    Corrupt(String),
}

/// Trạng thái kiểm tra kết nối TCP tới máy chủ LIVA Desktop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LivaReachability {
    NotPaired,
    Reachable { rtt_ms: u64 },
    Unreachable(String),
}

/// Trạng thái kiểm tra `GET /json/info` tới ESP32 WLED (qua `WledClient` chống SSRF).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WledHealth {
    NotConfigured,
    Reachable {
        version: Option<String>,
        name: Option<String>,
    },
    Unreachable(String),
    InvalidConfig(String),
}

/// Trạng thái tắt mic phần mềm đọc chỉ-đọc từ `mic_mute_state.json` (M34).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MicMuteHealth {
    Muted,
    Active,
    Unavailable,
    CorruptFailClosed,
}

/// Báo cáo tình trạng cốc chỉ-đọc (không chứa token, chứng chỉ hay khoá).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthReport {
    pub version: &'static str,
    pub identity_present: bool,
    pub pairing: PairingHealth,
    pub liva: LivaReachability,
    pub wled: WledHealth,
    pub mic_mute: MicMuteHealth,
    pub default_audio_device: String,
}

/// Trait tách phần dò thiết bị âm thanh mặc định để dễ giả lập trong test.
pub trait AudioProbe: Send + Sync {
    fn default_audio_device(&self) -> String;
}

/// Bộ dò thiết bị âm thanh mặc định thật của hệ điều hành (PipeWire `wpctl` / PulseAudio `pactl` trên Linux).
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemAudioProbe;

impl AudioProbe for SystemAudioProbe {
    fn default_audio_device(&self) -> String {
        probe_system_default_audio()
    }
}

/// Bộ dò âm thanh giả cho kiểm thử tự động.
#[derive(Debug, Clone)]
pub struct MockAudioProbe {
    pub device: String,
}

impl AudioProbe for MockAudioProbe {
    fn default_audio_device(&self) -> String {
        self.device.clone()
    }
}

#[derive(Deserialize)]
struct MicMuteFileProbe {
    mic_muted: bool,
}

fn read_mic_mute_readonly(state_dir: &Path) -> MicMuteHealth {
    let path = state_dir.join(MIC_MUTE_STATE_FILE_NAME);
    if !path.exists() {
        return MicMuteHealth::Unavailable;
    }
    let Ok(bytes) = fs::read(&path) else {
        return MicMuteHealth::CorruptFailClosed;
    };
    match serde_json::from_slice::<MicMuteFileProbe>(&bytes) {
        Ok(parsed) if parsed.mic_muted => MicMuteHealth::Muted,
        Ok(_) => MicMuteHealth::Active,
        Err(_) => MicMuteHealth::CorruptFailClosed,
    }
}

async fn probe_liva_tcp(host: &str, port: u16, timeout: Duration) -> LivaReachability {
    let started = Instant::now();
    match tokio::time::timeout(timeout, TcpStream::connect((host, port))).await {
        Ok(Ok(stream)) => {
            drop(stream);
            LivaReachability::Reachable {
                rtt_ms: started.elapsed().as_millis() as u64,
            }
        }
        Ok(Err(err)) => LivaReachability::Unreachable(err.kind().to_string()),
        Err(_) => LivaReachability::Unreachable(format!("quá hạn {} ms", timeout.as_millis())),
    }
}

async fn probe_wled(cfg: Option<&WledConfig>) -> WledHealth {
    let Some(wled_cfg) = cfg else {
        return WledHealth::NotConfigured;
    };
    let client = match WledClient::new(wled_cfg) {
        Ok(c) => c,
        Err(err) => return WledHealth::InvalidConfig(err),
    };
    match client.get_info().await {
        Ok(val) => {
            let version = val
                .get("ver")
                .and_then(|v| v.as_str())
                .map(|s| sanitize_single_line(s, 64));
            let name = val
                .get("name")
                .and_then(|v| v.as_str())
                .map(|s| sanitize_single_line(s, 64));
            WledHealth::Reachable { version, name }
        }
        Err(err) => WledHealth::Unreachable(sanitize_single_line(&err, 160)),
    }
}

fn sanitize_single_line(input: &str, max_chars: usize) -> String {
    input
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

fn parse_wpctl_inspect_value(stdout: &str, key: &str) -> Option<String> {
    for line in stdout.lines() {
        let trimmed = line.trim().trim_start_matches('*').trim();
        if let Some(rest) = trimmed.strip_prefix(key)
            && let Some(val) = rest.trim_start().strip_prefix('=')
        {
            let cleaned = val.trim().trim_matches('"').trim();
            if !cleaned.is_empty() {
                return Some(sanitize_single_line(cleaned, 128));
            }
        }
    }
    None
}

fn probe_system_default_audio() -> String {
    if let Ok(out) = Command::new("wpctl")
        .args(["inspect", "@DEFAULT_AUDIO_SINK@"])
        .output()
        && out.status.success()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        let desc = parse_wpctl_inspect_value(&stdout, "node.description");
        let name = parse_wpctl_inspect_value(&stdout, "node.name");
        match (desc, name) {
            (Some(d), Some(n)) => return format!("{d} ({n})"),
            (Some(d), None) => return d,
            (None, Some(n)) => return n,
            (None, None) => {}
        }
    }

    if let Ok(out) = Command::new("pactl").args(["get-default-sink"]).output()
        && out.status.success()
    {
        let sink = sanitize_single_line(&String::from_utf8_lossy(&out.stdout), 128);
        if !sink.is_empty() {
            return sink;
        }
    }

    "không khả dụng (không thấy wpctl/pactl hoặc chưa có PipeWire đang chạy)".to_string()
}

/// Chạy toàn bộ kiểm tra chỉ-đọc cho `liva-cup-bridge --health` bằng bộ dò âm thanh mặc định.
pub async fn run_health_check(cfg: &HealthConfig) -> HealthReport {
    run_health_check_with_audio(cfg, &SystemAudioProbe).await
}

/// Chạy kiểm tra chỉ-đọc với bộ dò âm thanh có thể tiêm vào trong test.
pub async fn run_health_check_with_audio(
    cfg: &HealthConfig,
    audio_probe: &dyn AudioProbe,
) -> HealthReport {
    let identity_present = cfg.state_dir.join(IDENTITY_FILE_NAME).exists();
    let store = BridgeStore::new(cfg.state_dir.clone());

    let pairing = match store.load_paired_server() {
        Ok(Some(rec)) => {
            // Chỉ giữ thông tin không nhạy cảm; `rec` (chứa auth_token Zeroizing và server_fp) được drop ngay.
            PairingHealth::Paired {
                host: rec.host,
                port: rec.port,
                device_id: rec.device_id,
            }
        }
        Ok(None) => PairingHealth::Unpaired,
        Err(_) => {
            PairingHealth::Corrupt("paired_server.json không đọc được hoặc hỏng định dạng".into())
        }
    };

    let liva = match &pairing {
        PairingHealth::Paired { host, port, .. } => {
            probe_liva_tcp(host, *port, cfg.connect_timeout).await
        }
        PairingHealth::Unpaired | PairingHealth::Corrupt(_) => LivaReachability::NotPaired,
    };

    let wled = probe_wled(cfg.wled.as_ref()).await;
    let mic_mute = read_mic_mute_readonly(&cfg.state_dir);
    let default_audio_device = audio_probe.default_audio_device();

    HealthReport {
        version: env!("CARGO_PKG_VERSION"),
        identity_present,
        pairing,
        liva,
        wled,
        mic_mute,
        default_audio_device,
    }
}

/// Định dạng báo cáo tình trạng cốc dạng dễ đọc cho người lắp ráp (tuyệt đối không in bí mật).
pub fn format_health_report(report: &HealthReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "LIVA Cup Bridge — Tình trạng hệ thống (--health)");
    let _ = writeln!(out, "version              : {}", report.version);
    let _ = writeln!(
        out,
        "cup_identity_present : {}",
        if report.identity_present { "yes" } else { "no" }
    );

    match &report.pairing {
        PairingHealth::Paired {
            host,
            port,
            device_id,
        } => {
            let _ = writeln!(out, "paired               : yes (device_id={device_id})");
            let _ = writeln!(out, "liva_endpoint        : {host}:{port}");
        }
        PairingHealth::Unpaired => {
            let _ = writeln!(out, "paired               : no");
        }
        PairingHealth::Corrupt(reason) => {
            let _ = writeln!(out, "paired               : error ({reason})");
        }
    }

    match &report.liva {
        LivaReachability::Reachable { rtt_ms } => {
            let _ = writeln!(out, "liva_reachable       : yes (tcp_rtt_ms={rtt_ms})");
        }
        LivaReachability::Unreachable(reason) => {
            let _ = writeln!(out, "liva_reachable       : no ({reason})");
        }
        LivaReachability::NotPaired => {
            let _ = writeln!(out, "liva_reachable       : skipped (chưa ghép đôi)");
        }
    }

    match &report.wled {
        WledHealth::NotConfigured => {
            let _ = writeln!(out, "wled                 : not_configured");
        }
        WledHealth::Reachable { version, name } => {
            let ver_s = version.as_deref().unwrap_or("unknown");
            let name_s = name.as_deref().unwrap_or("unknown");
            let _ = writeln!(
                out,
                "wled                 : ok (ver={ver_s}, name={name_s})"
            );
        }
        WledHealth::Unreachable(reason) => {
            let _ = writeln!(out, "wled                 : unreachable ({reason})");
        }
        WledHealth::InvalidConfig(reason) => {
            let _ = writeln!(out, "wled                 : invalid_config ({reason})");
        }
    }

    let mic_str = match report.mic_mute {
        MicMuteHealth::Muted => "true (mic đang tắt)",
        MicMuteHealth::Active => "false (mic đang bật)",
        MicMuteHealth::Unavailable => "unavailable (chưa có mic_mute_state.json)",
        MicMuteHealth::CorruptFailClosed => "true (tệp mic_mute_state.json lỗi — fail-closed)",
    };
    let _ = writeln!(out, "mic_muted            : {mic_str}");
    let _ = writeln!(
        out,
        "default_audio_device : {}",
        report.default_audio_device
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wpctl_inspect_fields_cleanly() {
        let sample = r#"
id 49, type PipeWire:Interface:Node
  * node.description = "reSpeaker XVF3800 4-Mic Array Analog Stereo"
  * node.name = "alsa_output.usb-Seeed_Studio_reSpeaker_XVF3800-00.analog-stereo"
"#;
        assert_eq!(
            parse_wpctl_inspect_value(sample, "node.description").as_deref(),
            Some("reSpeaker XVF3800 4-Mic Array Analog Stereo")
        );
        assert_eq!(
            parse_wpctl_inspect_value(sample, "node.name").as_deref(),
            Some("alsa_output.usb-Seeed_Studio_reSpeaker_XVF3800-00.analog-stereo")
        );
    }

    #[test]
    fn corrupt_mic_mute_file_is_reported_fail_closed() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join(MIC_MUTE_STATE_FILE_NAME), b"{broken").expect("write");
        assert_eq!(
            read_mic_mute_readonly(dir.path()),
            MicMuteHealth::CorruptFailClosed
        );
    }
}
