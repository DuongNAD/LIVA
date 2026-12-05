//! HTTP client WLED an toàn chống SSRF cho `liva-cup-bridge` (`QD-D21-CUP-MCP` & `CR14`).
//!
//! Quy tắc bảo mật bất biến:
//! - Không nhận URL/host/IP từ tham số tool MCP (chỉ dùng `base_url` cố định lúc khởi động).
//! - Trong bản chạy thật (`production`), chỉ chấp nhận `http://` tới IPv4 private RFC1918,
//!   IPv6 ULA (`fc00::/7`) hoặc tên mDNS `.local` — **tuyệt đối chặn loopback** (`127.0.0.0/8`,
//!   `::1`, `localhost`), link-local `169.254.0.0/16` metadata, `0.0.0.0`, IP công cộng,
//!   tên miền ngoài LAN, IPv4-mapped IPv6, userinfo `@`, query/fragment, đường dẫn tuỳ ý (`SEC-CUP-01`).
//! - Chế độ loopback chỉ mở khi có cờ kiểm thử tường minh (`WledConfig::allow_loopback_for_test`),
//!   và tên mDNS `*.local` **không bao giờ** được phép phân giải về loopback trong mọi cấu hình.
//! - Kiểm tra mọi `SocketAddr` sau phân giải DNS trước khi kết nối TCP (chống DNS rebinding).
//! - Tắt hoàn toàn HTTP redirect (bắt gặp `3xx` trả lỗi ngay).
//! - Allowlist cứng đường dẫn: chỉ `/json/state` và `/json/info`.
//! - Kẹp độ sáng theo trần ABL `500 mA` (`DEFAULT_WLED_MAX_BRIGHTNESS`).

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// Các đường dẫn WLED duy nhất được phép gọi (`QD-D21-CUP-MCP` mục 4).
pub const WLED_ALLOWED_PATHS: &[&str] = &["/json/state", "/json/info"];

/// Timeout mặc định cho mỗi lời gọi HTTP tới ESP32 WLED trên LAN.
pub const DEFAULT_WLED_TIMEOUT: Duration = Duration::from_millis(2_500);

/// Trần độ sáng mặc định tôn trọng giới hạn dòng USB `500 mA` trên Raspberry Pi 5 (`CR14`).
pub const DEFAULT_WLED_MAX_BRIGHTNESS: u8 = 128;

/// Kích thước phản hồi HTTP tối đa đọc từ ESP32 WLED (64 KiB).
pub const MAX_WLED_RESPONSE_BYTES: usize = 64 * 1024;

/// Nhãn preset đồng bộ với `cupMcpDelegate.ts` (PR `#83`) và trạng thái tắt mic (`M34`).
pub const WLED_ALLOWED_PRESETS: &[&str] = &[
    "idle",
    "listening",
    "thinking",
    "speaking",
    "sleep",
    "alert",
    "muted",
    "off",
];

/// Tên preset WLED dành riêng cho trạng thái tắt mic bằng nút trên đế (`M34`).
pub const WLED_MIC_MUTED_PRESET: &str = "muted";

/// Đường dẫn allowlist tới WLED.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WledPath {
    State,
    Info,
}

impl WledPath {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::State => "/json/state",
            Self::Info => "/json/info",
        }
    }
}

/// Cấu hình WLED cố định truyền lúc khởi động `liva-cup-bridge`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WledConfig {
    pub base_url: String,
    pub timeout: Duration,
    pub max_brightness: u8,
    /// Chỉ bật rõ ràng trong kiểm thử/dev cục bộ khi gọi mock WLED trên loopback.
    /// Bản production (`main.rs` & `Default`) luôn để `false` (`SEC-CUP-01`).
    pub allow_loopback_for_test: bool,
}

impl Default for WledConfig {
    fn default() -> Self {
        Self {
            base_url: "http://wled-lyra.local".to_string(),
            timeout: DEFAULT_WLED_TIMEOUT,
            max_brightness: DEFAULT_WLED_MAX_BRIGHTNESS,
            allow_loopback_for_test: false,
        }
    }
}

impl WledConfig {
    /// Tạo cấu hình WLED dành riêng cho kiểm thử cục bộ trên loopback (`127.0.0.1` / `[::1]` / `localhost`).
    /// Không bao giờ cho phép `*.local` phân giải về loopback.
    pub fn for_loopback_test(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            allow_loopback_for_test: true,
            ..Self::default()
        }
    }
}

/// Kiểm tra một địa chỉ IP có thuộc dải LAN hợp lệ cho WLED trong bản production hay không (`SEC-CUP-01`).
///
/// Chỉ chấp nhận IPv4 private RFC1918 (`10/8`, `172.16/12`, `192.168/16`) và IPv6 ULA (`fc00::/7`).
/// Từ chối tuyệt đối loopback (`127.0.0.0/8`, `::1`), link-local, unspecified, IPv4-mapped IPv6 và IP công cộng.
pub fn is_allowed_wled_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            if v4.is_loopback()
                || v4.is_unspecified()
                || v4.is_link_local()
                || v4.is_multicast()
                || v4.is_broadcast()
                || v4.is_documentation()
            {
                return false;
            }
            v4.is_private()
        }
        IpAddr::V6(v6) => {
            if v6.to_ipv4_mapped().is_some() {
                return false;
            }
            if v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() {
                return false;
            }
            // Chỉ cho phép Unique Local Address `fc00::/7` (cấm `::1`, `fe80::` và global).
            (v6.segments()[0] & 0xfe00) == 0xfc00
        }
    }
}

/// Kiểm tra một IP phân giải được có hợp lệ cho `endpoint` cụ thể hay không.
///
/// Nếu `endpoint.is_mdns_local == true` (`*.local`), luôn áp dụng luật production
/// `is_allowed_wled_ip` — cấm tuyệt đối phân giải về loopback ngay cả khi cờ test đang bật.
pub fn is_allowed_wled_ip_for_endpoint(ip: IpAddr, endpoint: &ValidatedWledEndpoint) -> bool {
    if is_allowed_wled_ip(ip) {
        return true;
    }
    if endpoint.allow_loopback_literal && !endpoint.is_mdns_local {
        return match ip {
            IpAddr::V4(v4) => v4.is_loopback(),
            IpAddr::V6(v6) => v6.to_ipv4_mapped().is_none() && v6.is_loopback(),
        };
    }
    false
}

/// Kiểm tra danh sách địa chỉ sau phân giải DNS trước khi mở TCP tới WLED (`SEC-CUP-01`).
pub fn validate_resolved_wled_addrs(
    endpoint: &ValidatedWledEndpoint,
    addrs: &[SocketAddr],
) -> Result<(), String> {
    if addrs.is_empty() {
        return Err(format!("không có địa chỉ IP nào cho '{}'", endpoint.host));
    }
    for addr in addrs {
        if !is_allowed_wled_ip_for_endpoint(addr.ip(), endpoint) {
            return Err(format!(
                "SSRF bị chặn: '{}' phân giải ra IP không được phép {}",
                endpoint.host,
                addr.ip()
            ));
        }
    }
    Ok(())
}

/// Điểm cuối WLED đã được phân tích và kiểm tra chống SSRF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedWledEndpoint {
    pub host: String,
    pub port: u16,
    pub host_header: String,
    pub is_bracketed_ipv6: bool,
    pub is_mdns_local: bool,
    allow_loopback_literal: bool,
}

impl ValidatedWledEndpoint {
    /// Phân tích và kiểm định nghiêm ngặt URL gốc WLED ở chế độ production (`SEC-CUP-01`).
    /// Chặn tuyệt đối `127.0.0.0/8`, `::1` và `localhost`.
    pub fn parse_and_validate(raw_url: &str) -> Result<Self, String> {
        Self::parse_and_validate_with_policy(raw_url, false)
    }

    /// Phân tích URL gốc WLED cho phép loopback tường minh (chỉ dùng cho kiểm thử cục bộ).
    /// Tên miền `*.local` vẫn luôn bị cấm phân giải về loopback.
    pub fn parse_and_validate_for_test(raw_url: &str) -> Result<Self, String> {
        Self::parse_and_validate_with_policy(raw_url, true)
    }

    fn parse_and_validate_with_policy(
        raw_url: &str,
        allow_loopback_for_test: bool,
    ) -> Result<Self, String> {
        let trimmed = raw_url.trim();
        if trimmed.is_empty() || trimmed.bytes().any(|b| b <= b' ' || b >= 0x7f) {
            return Err("URL WLED rỗng hoặc chứa khoảng trắng/ký tự điều khiển".to_string());
        }
        let Some(after_scheme) = trimmed.strip_prefix("http://") else {
            return Err("URL WLED bắt buộc dùng giao thức http:// trong LAN".to_string());
        };
        if after_scheme.contains('@') || after_scheme.contains('?') || after_scheme.contains('#') {
            return Err(
                "URL WLED không được chứa userinfo (@), query (?) hoặc fragment (#)".to_string(),
            );
        }
        if after_scheme.contains('\\') {
            return Err("URL WLED chứa ký tự backslash không hợp lệ".to_string());
        }

        let (authority, path_part) = match after_scheme.find('/') {
            Some(idx) => (&after_scheme[..idx], &after_scheme[idx..]),
            None => (after_scheme, ""),
        };
        if !path_part.is_empty() && path_part != "/" {
            return Err(format!(
                "URL WLED không được chứa đường dẫn tuỳ ý ('{path_part}')"
            ));
        }
        if authority.is_empty() {
            return Err("URL WLED thiếu host".to_string());
        }

        let (host, port, is_bracketed_ipv6) = parse_authority(authority)?;
        if port == 0 {
            return Err("cổng WLED phải nằm trong 1..=65535".to_string());
        }
        let (is_mdns_local, allow_loopback_literal) =
            validate_wled_host(&host, allow_loopback_for_test)?;

        let host_header = if is_bracketed_ipv6 {
            if port == 80 {
                format!("[{host}]")
            } else {
                format!("[{host}]:{port}")
            }
        } else if port == 80 {
            host.clone()
        } else {
            format!("{host}:{port}")
        };

        Ok(Self {
            host,
            port,
            host_header,
            is_bracketed_ipv6,
            is_mdns_local,
            allow_loopback_literal,
        })
    }
}

fn parse_authority(authority: &str) -> Result<(String, u16, bool), String> {
    if let Some(rest) = authority.strip_prefix('[') {
        let Some(end_bracket) = rest.find(']') else {
            return Err("địa chỉ IPv6 trong URL WLED thiếu dấu ']'".to_string());
        };
        let host = &rest[..end_bracket];
        let suffix = &rest[end_bracket + 1..];
        let port = if suffix.is_empty() {
            80
        } else if let Some(port_str) = suffix.strip_prefix(':') {
            port_str
                .parse::<u16>()
                .map_err(|_| format!("cổng WLED không hợp lệ: '{port_str}'"))?
        } else {
            return Err("phần hậu tố authority IPv6 không hợp lệ".to_string());
        };
        Ok((host.to_string(), port, true))
    } else if let Some(colon_idx) = authority.rfind(':') {
        let host = &authority[..colon_idx];
        let port_str = &authority[colon_idx + 1..];
        if host.contains(':') {
            return Err("địa chỉ IPv6 phải đặt trong dấu [...]".to_string());
        }
        let port = port_str
            .parse::<u16>()
            .map_err(|_| format!("cổng WLED không hợp lệ: '{port_str}'"))?;
        Ok((host.to_string(), port, false))
    } else {
        Ok((authority.to_string(), 80, false))
    }
}

fn validate_wled_host(host: &str, allow_loopback_for_test: bool) -> Result<(bool, bool), String> {
    if host.is_empty() {
        return Err("host WLED không được rỗng".to_string());
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        if is_allowed_wled_ip(ip) {
            return Ok((false, false));
        }
        let is_safe_loopback = match ip {
            IpAddr::V4(v4) => v4.is_loopback(),
            IpAddr::V6(v6) => v6.to_ipv4_mapped().is_none() && v6.is_loopback(),
        };
        if allow_loopback_for_test && is_safe_loopback {
            return Ok((false, true));
        }
        return Err(format!(
            "địa chỉ IP '{ip}' bị chặn để chống SSRF (chỉ cho phép RFC1918 / ULA, cấm loopback ở production)"
        ));
    }

    let lower = host.to_ascii_lowercase();
    if lower == "localhost" {
        if allow_loopback_for_test {
            return Ok((false, true));
        }
        return Err(
            "host 'localhost' bị chặn ở chế độ production để chống SSRF loopback (SEC-CUP-01)"
                .to_string(),
        );
    }

    if lower.len() > 253 || !lower.ends_with(".local") {
        return Err(format!(
            "tên miền '{host}' bị chặn để chống SSRF (chỉ cho phép IP LAN RFC1918/ULA hoặc mDNS *.local)"
        ));
    }
    let labels: Vec<&str> = lower.split('.').collect();
    if labels.len() < 2
        || labels.iter().any(|lbl| {
            lbl.is_empty()
                || lbl.len() > 63
                || lbl.starts_with('-')
                || lbl.ends_with('-')
                || !lbl
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
    {
        return Err(format!("tên mDNS WLED không hợp lệ: '{host}'"));
    }
    // Tên mDNS *.local luôn có allow_loopback_literal = false (cấm phân giải về loopback trong mọi cấu hình).
    Ok((true, false))
}

/// Client HTTP/1.1 cố định host, chống redirect và chống SSRF cho WLED ESP32.
#[derive(Debug, Clone)]
pub struct WledClient {
    endpoint: ValidatedWledEndpoint,
    timeout: Duration,
    max_brightness: u8,
}

impl WledClient {
    pub fn new(cfg: &WledConfig) -> Result<Self, String> {
        let endpoint = ValidatedWledEndpoint::parse_and_validate_with_policy(
            &cfg.base_url,
            cfg.allow_loopback_for_test,
        )?;
        if cfg.timeout.is_zero() {
            return Err("timeout WLED phải > 0".to_string());
        }
        Ok(Self {
            endpoint,
            timeout: cfg.timeout,
            max_brightness: cfg.max_brightness.min(DEFAULT_WLED_MAX_BRIGHTNESS),
        })
    }

    pub fn max_brightness(&self) -> u8 {
        self.max_brightness
    }

    pub fn endpoint(&self) -> &ValidatedWledEndpoint {
        &self.endpoint
    }

    /// Gửi `GET /json/info` để kiểm tra WLED trên ESP32 có phản hồi.
    pub async fn get_info(&self) -> Result<serde_json::Value, String> {
        self.request_json("GET", WledPath::Info, None).await
    }

    /// Gửi `POST /json/state` với payload JSON đã qua xác thực schema & kẹp độ sáng.
    pub async fn post_state(
        &self,
        payload: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        self.request_json("POST", WledPath::State, Some(payload))
            .await
    }

    async fn request_json(
        &self,
        method: &str,
        path: WledPath,
        body: Option<&serde_json::Value>,
    ) -> Result<serde_json::Value, String> {
        tokio::time::timeout(self.timeout, self.request_json_inner(method, path, body))
            .await
            .map_err(|_| format!("quá hạn {:?} khi gọi WLED {}", self.timeout, path.as_str()))?
    }

    async fn request_json_inner(
        &self,
        method: &str,
        path: WledPath,
        body: Option<&serde_json::Value>,
    ) -> Result<serde_json::Value, String> {
        let addrs: Vec<SocketAddr> =
            tokio::net::lookup_host((self.endpoint.host.as_str(), self.endpoint.port))
                .await
                .map_err(|e| {
                    format!(
                        "không phân giải được địa chỉ WLED '{}': {e}",
                        self.endpoint.host
                    )
                })?
                .collect();
        validate_resolved_wled_addrs(&self.endpoint, &addrs)?;

        let target_addr = addrs[0];
        let mut stream = TcpStream::connect(target_addr)
            .await
            .map_err(|e| format!("không kết nối được tới WLED {target_addr}: {e}"))?;
        let _ = stream.set_nodelay(true);

        let body_bytes = match body {
            Some(v) => serde_json::to_vec(v).map_err(|e| format!("lỗi JSON WLED: {e}"))?,
            None => Vec::new(),
        };

        let mut req = String::new();
        req.push_str(&format!(
            "{method} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nAccept: application/json\r\n",
            path.as_str(),
            self.endpoint.host_header
        ));
        if body.is_some() {
            req.push_str(&format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                body_bytes.len()
            ));
        }
        req.push_str("\r\n");

        stream
            .write_all(req.as_bytes())
            .await
            .map_err(|e| format!("lỗi ghi HTTP request tới WLED: {e}"))?;
        if !body_bytes.is_empty() {
            stream
                .write_all(&body_bytes)
                .await
                .map_err(|e| format!("lỗi ghi HTTP body tới WLED: {e}"))?;
        }
        stream
            .flush()
            .await
            .map_err(|e| format!("lỗi flush tới WLED: {e}"))?;

        let mut raw_resp = Vec::with_capacity(2048);
        let mut chunk = [0u8; 4096];
        loop {
            let n = stream
                .read(&mut chunk)
                .await
                .map_err(|e| format!("lỗi đọc phản hồi WLED: {e}"))?;
            if n == 0 {
                break;
            }
            if raw_resp.len() + n > MAX_WLED_RESPONSE_BYTES {
                return Err("phản hồi từ WLED vượt quá giới hạn 64 KiB".to_string());
            }
            raw_resp.extend_from_slice(&chunk[..n]);
        }

        parse_http_json_response(&raw_resp)
    }
}

fn parse_http_json_response(raw: &[u8]) -> Result<serde_json::Value, String> {
    let Some(header_end) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Err("phản hồi HTTP từ WLED thiếu kết thúc header".to_string());
    };
    let head = std::str::from_utf8(&raw[..header_end])
        .map_err(|_| "header HTTP từ WLED không phải UTF-8".to_string())?;
    let mut lines = head.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| "thiếu dòng trạng thái HTTP từ WLED".to_string())?;
    let status_code: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| format!("dòng trạng thái HTTP không hợp lệ: '{status_line}'"))?;

    if (300..400).contains(&status_code) {
        return Err(format!(
            "WLED trả về HTTP redirect {status_code} (chặn theo chính sách chống SSRF)"
        ));
    }
    if !(200..300).contains(&status_code) {
        return Err(format!("WLED trả về mã lỗi HTTP {status_code}"));
    }

    let is_chunked = lines.any(|line| {
        if let Some((k, v)) = line.split_once(':') {
            k.trim().eq_ignore_ascii_case("transfer-encoding")
                && v.to_ascii_lowercase().contains("chunked")
        } else {
            false
        }
    });

    let raw_body = &raw[header_end + 4..];
    let decoded_body = if is_chunked {
        decode_chunked_body(raw_body)?
    } else {
        raw_body.to_vec()
    };

    let body_str = std::str::from_utf8(&decoded_body)
        .map_err(|_| "nội dung WLED không phải UTF-8".to_string())?
        .trim();
    if body_str.is_empty() {
        return Ok(serde_json::json!({ "ok": true }));
    }
    serde_json::from_str::<serde_json::Value>(body_str)
        .map_err(|e| format!("WLED trả JSON không hợp lệ: {e}"))
}

fn decode_chunked_body(mut data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let Some(pos) = data.windows(2).position(|w| w == b"\r\n") else {
            return Err("body chunked HTTP của WLED bị cắt cụt".to_string());
        };
        let len_hex = std::str::from_utf8(&data[..pos])
            .map_err(|_| "kích thước chunk không phải UTF-8".to_string())?
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        if len_hex.is_empty()
            || len_hex.len() > 16
            || !len_hex.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(format!("kích thước chunk không hợp lệ: '{len_hex}'"));
        }
        let chunk_len = usize::from_str_radix(len_hex, 16)
            .map_err(|_| format!("kích thước chunk không hợp lệ: '{len_hex}'"))?;
        if chunk_len > MAX_WLED_RESPONSE_BYTES {
            return Err(format!(
                "kích thước chunk {chunk_len} vượt trần {MAX_WLED_RESPONSE_BYTES}"
            ));
        }
        data = &data[pos + 2..];
        if chunk_len == 0 {
            break;
        }
        let Some(need) = chunk_len.checked_add(2) else {
            return Err("kích thước chunk HTTP từ WLED tràn số học".to_string());
        };
        if data.len() < need || &data[chunk_len..need] != b"\r\n" {
            return Err("dữ liệu chunked HTTP từ WLED thiếu byte kết thúc".to_string());
        }
        let Some(next_total) = out.len().checked_add(chunk_len) else {
            return Err("tổng kích thước chunked HTTP từ WLED tràn số học".to_string());
        };
        if next_total > MAX_WLED_RESPONSE_BYTES {
            return Err(format!(
                "tổng body chunked WLED {next_total} vượt trần {MAX_WLED_RESPONSE_BYTES}"
            ));
        }
        out.extend_from_slice(&data[..chunk_len]);
        data = &data[need..];
    }
    Ok(out)
}

/// Kiểm định tham số `cup_set_led` (allowlist khoá nghiêm ngặt chống SSRF + kẹp độ sáng ABL).
pub fn build_wled_state_payload(
    args: &serde_json::Map<String, serde_json::Value>,
    max_brightness: u8,
) -> Result<serde_json::Value, String> {
    if args.is_empty() {
        return Err(
            "cup_set_led cần ít nhất một tham số (on, preset, color, brightness hoặc effect)"
                .to_string(),
        );
    }

    for key in args.keys() {
        if !matches!(
            key.as_str(),
            "on" | "preset" | "color" | "brightness" | "effect"
        ) {
            return Err(format!(
                "tham số '{key}' không hợp lệ hoặc bị cấm theo chính sách chống SSRF"
            ));
        }
    }

    let mut state = serde_json::Map::new();
    let mut seg = serde_json::Map::new();

    if let Some(preset_val) = args.get("preset") {
        let preset = preset_val
            .as_str()
            .ok_or_else(|| "tham số preset phải là chuỗi".to_string())?;
        if !WLED_ALLOWED_PRESETS.contains(&preset) {
            return Err(format!(
                "preset '{preset}' không nằm trong allowlist ({})",
                WLED_ALLOWED_PRESETS.join(", ")
            ));
        }
        apply_preset(&mut state, &mut seg, preset, max_brightness);
    }

    if let Some(on_val) = args.get("on") {
        let on = on_val
            .as_bool()
            .ok_or_else(|| "tham số on phải là boolean".to_string())?;
        state.insert("on".to_string(), serde_json::Value::Bool(on));
    }

    if let Some(color_val) = args.get("color") {
        let arr = color_val
            .as_array()
            .ok_or_else(|| "tham số color phải là mảng [r, g, b]".to_string())?;
        if arr.len() != 3 {
            return Err("tham số color phải gồm đúng 3 kênh [r, g, b]".to_string());
        }
        let mut rgb = Vec::with_capacity(3);
        for ch in arr {
            let n = ch
                .as_u64()
                .ok_or_else(|| "mỗi kênh màu trong color phải là số nguyên 0..=255".to_string())?;
            if n > 255 {
                return Err(format!("giá trị kênh màu {n} vượt khoảng 0..=255"));
            }
            rgb.push(serde_json::Value::from(n));
        }
        seg.insert(
            "col".to_string(),
            serde_json::Value::Array(vec![serde_json::Value::Array(rgb)]),
        );
        state
            .entry("on".to_string())
            .or_insert(serde_json::Value::Bool(true));
    }

    if let Some(bri_val) = args.get("brightness") {
        let n = bri_val
            .as_u64()
            .ok_or_else(|| "tham số brightness phải là số nguyên 0..=255".to_string())?;
        if n > 255 {
            return Err(format!("tham số brightness {n} vượt khoảng 0..=255"));
        }
        let clamped = (n as u8).min(max_brightness);
        state.insert("bri".to_string(), serde_json::Value::from(clamped));
    }

    if let Some(fx_val) = args.get("effect") {
        let fx = fx_val
            .as_u64()
            .ok_or_else(|| "tham số effect phải là số nguyên 0..=186".to_string())?;
        if fx > 186 {
            return Err(format!("tham số effect {fx} vượt khoảng WLED 0..=186"));
        }
        seg.insert("fx".to_string(), serde_json::Value::from(fx));
    }

    if !seg.is_empty() {
        state.insert(
            "seg".to_string(),
            serde_json::Value::Array(vec![serde_json::Value::Object(seg)]),
        );
    }

    Ok(serde_json::Value::Object(state))
}

fn apply_preset(
    state: &mut serde_json::Map<String, serde_json::Value>,
    seg: &mut serde_json::Map<String, serde_json::Value>,
    preset: &str,
    max_brightness: u8,
) {
    let clamp = |v: u8| v.min(max_brightness);
    match preset {
        "off" => {
            state.insert("on".to_string(), serde_json::Value::Bool(false));
            state.insert("bri".to_string(), serde_json::Value::from(0));
        }
        "idle" => {
            state.insert("on".to_string(), serde_json::Value::Bool(true));
            state.insert("bri".to_string(), serde_json::Value::from(clamp(64)));
            seg.insert("col".to_string(), serde_json::json!([[110, 180, 255]]));
            seg.insert("fx".to_string(), serde_json::Value::from(2)); // Breathe
        }
        "listening" => {
            state.insert("on".to_string(), serde_json::Value::Bool(true));
            state.insert("bri".to_string(), serde_json::Value::from(clamp(120)));
            seg.insert("col".to_string(), serde_json::json!([[40, 220, 180]]));
            seg.insert("fx".to_string(), serde_json::Value::from(0));
        }
        "thinking" => {
            state.insert("on".to_string(), serde_json::Value::Bool(true));
            state.insert("bri".to_string(), serde_json::Value::from(clamp(100)));
            seg.insert("col".to_string(), serde_json::json!([[160, 110, 255]]));
            seg.insert("fx".to_string(), serde_json::Value::from(11)); // Scan
        }
        "speaking" => {
            state.insert("on".to_string(), serde_json::Value::Bool(true));
            state.insert("bri".to_string(), serde_json::Value::from(clamp(128)));
            seg.insert("col".to_string(), serde_json::json!([[60, 200, 255]]));
            seg.insert("fx".to_string(), serde_json::Value::from(2));
        }
        "sleep" => {
            state.insert("on".to_string(), serde_json::Value::Bool(true));
            state.insert("bri".to_string(), serde_json::Value::from(clamp(20)));
            seg.insert("col".to_string(), serde_json::json!([[60, 75, 130]]));
            seg.insert("fx".to_string(), serde_json::Value::from(0));
        }
        "alert" => {
            state.insert("on".to_string(), serde_json::Value::Bool(true));
            state.insert("bri".to_string(), serde_json::Value::from(clamp(160)));
            seg.insert("col".to_string(), serde_json::json!([[255, 70, 20]]));
            seg.insert("fx".to_string(), serde_json::Value::from(0));
        }
        "muted" => {
            state.insert("on".to_string(), serde_json::Value::Bool(true));
            state.insert("bri".to_string(), serde_json::Value::from(clamp(96)));
            seg.insert("col".to_string(), serde_json::json!([[220, 20, 40]]));
            seg.insert("fx".to_string(), serde_json::Value::from(0)); // Solid crimson red
        }
        _ => {}
    }
}

/// Dựng payload `/json/state` cho vòng LED WLED khi nút phần cứng tắt hoặc mở lại mic (`M34`).
pub fn build_mic_muted_wled_payload(mic_muted: bool, max_brightness: u8) -> serde_json::Value {
    let mut state = serde_json::Map::new();
    let mut seg = serde_json::Map::new();
    let preset = if mic_muted {
        WLED_MIC_MUTED_PRESET
    } else {
        "idle"
    };
    apply_preset(&mut state, &mut seg, preset, max_brightness);
    if !seg.is_empty() {
        state.insert(
            "seg".to_string(),
            serde_json::Value::Array(vec![serde_json::Value::Object(seg)]),
        );
    }
    serde_json::Value::Object(state)
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    #[test]
    fn validates_allowed_and_rejects_ssrf_urls() {
        for ok in [
            "http://192.168.1.42",
            "http://192.168.1.42:8080/",
            "http://10.0.0.5",
            "http://172.16.4.9",
            "http://wled-lyra.local",
            "http://wled-lyra.local:8080/",
            "http://[fd00::12]",
        ] {
            ValidatedWledEndpoint::parse_and_validate(ok)
                .unwrap_or_else(|e| panic!("URL hợp lệ bị từ chối ({ok}): {e}"));
        }

        for bad in [
            "",
            "https://192.168.1.42",
            "http://127.0.0.1:9444",
            "http://127.0.0.2:80",
            "http://localhost:8081",
            "http://[::1]:8080",
            "http://169.254.169.254",
            "http://169.254.169.254/latest/meta-data",
            "http://8.8.8.8",
            "http://1.1.1.1",
            "http://0.0.0.0",
            "http://[::]:80",
            "http://[fe80::1]",
            "http://[::ffff:127.0.0.1]",
            "http://example.com",
            "http://metadata.google.internal",
            "http://wled.local@evil.com",
            "http://192.168.1.42/admin",
            "http://192.168.1.42/?x=1",
            "http://192.168.1.42/#frag",
            "http://wled-lyra.local:0",
        ] {
            assert!(
                ValidatedWledEndpoint::parse_and_validate(bad).is_err(),
                "SSRF URL phải bị từ chối ở chế độ production: {bad}"
            );
        }
    }

    #[test]
    fn sec_cup_01_production_rejects_loopback_and_mdns_to_loopback() {
        use std::net::{Ipv4Addr, Ipv6Addr};

        assert!(!is_allowed_wled_ip(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert!(!is_allowed_wled_ip(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2))));
        assert!(!is_allowed_wled_ip(IpAddr::V6(Ipv6Addr::LOCALHOST)));
        assert!(is_allowed_wled_ip(IpAddr::V4(Ipv4Addr::new(
            192, 168, 1, 20
        ))));

        for url in [
            "http://127.0.0.1:9444",
            "http://127.0.0.2:80",
            "http://[::1]:80",
            "http://localhost:8080",
        ] {
            let cfg = WledConfig {
                base_url: url.to_string(),
                ..WledConfig::default()
            };
            assert!(
                WledClient::new(&cfg).is_err(),
                "WledClient::new mặc định phải chặn loopback ({url})"
            );
            assert!(
                WledClient::new(&WledConfig::for_loopback_test(url)).is_ok(),
                "WledConfig::for_loopback_test phải cho phép mock loopback tường minh ({url})"
            );
        }

        // mDNS *.local phân giải về loopback bị chặn trong MỌI chế độ (kể cả for_loopback_test)
        let mdns_prod =
            ValidatedWledEndpoint::parse_and_validate("http://wled-lyra.local").unwrap();
        let mdns_test =
            ValidatedWledEndpoint::parse_and_validate_for_test("http://wled-lyra.local").unwrap();
        for ep in [&mdns_prod, &mdns_test] {
            assert!(ep.is_mdns_local);
            assert!(
                validate_resolved_wled_addrs(ep, &["127.0.0.1:80".parse().unwrap()]).is_err(),
                "mDNS *.local -> 127.0.0.1 phải bị chặn SSRF"
            );
            assert!(
                validate_resolved_wled_addrs(ep, &["[::1]:80".parse().unwrap()]).is_err(),
                "mDNS *.local -> ::1 phải bị chặn SSRF"
            );
            assert!(
                validate_resolved_wled_addrs(ep, &["192.168.1.50:80".parse().unwrap()]).is_ok(),
                "mDNS *.local -> RFC1918 phải hợp lệ"
            );
        }
    }

    #[test]
    fn rejects_ssrf_keys_and_clamps_abl_brightness() {
        let mut ssrf_map = serde_json::Map::new();
        ssrf_map.insert("on".into(), serde_json::json!(true));
        ssrf_map.insert(
            "url".into(),
            serde_json::json!("http://169.254.169.254/latest"),
        );
        assert!(build_wled_state_payload(&ssrf_map, 128).is_err());

        let mut host_map = serde_json::Map::new();
        host_map.insert("host".into(), serde_json::json!("evil.com"));
        assert!(build_wled_state_payload(&host_map, 128).is_err());

        let mut bright_map = serde_json::Map::new();
        bright_map.insert("brightness".into(), serde_json::json!(255));
        bright_map.insert("color".into(), serde_json::json!([10, 20, 30]));
        let built = build_wled_state_payload(&bright_map, 128).expect("valid payload");
        assert_eq!(built["bri"], 128);
        assert_eq!(built["seg"][0]["col"], serde_json::json!([[10, 20, 30]]));
    }

    #[tokio::test]
    async fn blocks_http_302_redirect_without_following() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let resp = "HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let client = WledClient::new(&WledConfig {
            base_url: format!("http://127.0.0.1:{}", addr.port()),
            timeout: Duration::from_secs(2),
            max_brightness: 128,
            allow_loopback_for_test: true,
        })
        .unwrap();

        let err = client.get_info().await.expect_err("302 phải bị chặn");
        assert!(err.contains("redirect") || err.contains("302"));
    }

    #[test]
    fn wled_client_clamps_max_brightness_to_cr14_ceiling() {
        let client = WledClient::new(&WledConfig {
            base_url: "http://192.168.1.42:80".to_string(),
            timeout: Duration::from_secs(2),
            max_brightness: 255,
            allow_loopback_for_test: false,
        })
        .expect("valid LAN endpoint");
        assert_eq!(client.max_brightness(), DEFAULT_WLED_MAX_BRIGHTNESS);
    }

    #[test]
    fn decode_chunked_body_rejects_oversized_and_overflowing_chunk_lengths() {
        let valid = decode_chunked_body(b"b\r\n{\"ok\":true}\r\n0\r\n\r\n").expect("valid chunked");
        assert_eq!(valid, br#"{"ok":true}"#);

        for invalid in [
            b"ffffffffffffffff\r\n".as_slice(),
            b"fffffffffffffffe\r\n".as_slice(),
            b"10001\r\n".as_slice(),
            b"+5\r\nhello\r\n0\r\n\r\n".as_slice(),
            b"5\r\nhi\r\n".as_slice(),
            b"3\r\nabcxx".as_slice(),
            b"\r\n".as_slice(),
        ] {
            assert!(
                decode_chunked_body(invalid).is_err(),
                "input chunked không hợp lệ phải trả Err không panic: {:?}",
                String::from_utf8_lossy(invalid)
            );
        }

        let half_over = vec![b'a'; 0x8001];
        let mut cumulative = Vec::new();
        for _ in 0..2 {
            cumulative.extend_from_slice(b"8001\r\n");
            cumulative.extend_from_slice(&half_over);
            cumulative.extend_from_slice(b"\r\n");
        }
        cumulative.extend_from_slice(b"0\r\n\r\n");
        assert!(
            decode_chunked_body(&cumulative).is_err(),
            "tổng kích thước nhiều chunk vượt MAX_WLED_RESPONSE_BYTES phải trả Err"
        );
    }
}
