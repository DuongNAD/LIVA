//! Tầng mạng LAN an toàn cho Body Link v1 trên Windows (`QD-C22-CUP-WIN-NET`, `QD-BODYLINK` Q8).
//!
//! Gồm ba cơ chế phòng vệ độc lập:
//! 1. **Windows Firewall chỉ profile `Private` ([`ManagedFirewallGuard`] / `WinFirewallGuard`):**
//!    - Kiểm tra chỉ đọc (`netsh advfirewall firewall show rule verbose`, không UAC) trước khi
//!      yêu cầu nâng quyền `runas`.
//!    - Quy tắc cố định: `dir=in action=allow protocol=TCP profile=private remoteip=localsubnet edge=no`,
//!      khoá theo đường dẫn binary lấy từ `std::env::current_exe()` đã kiểm ký tự an toàn.
//!    - **Không** bao giờ chèn dữ liệu từ người dùng hay mạng vào lệnh `netsh` chạy quyền admin.
//!    - Nếu người dùng bấm Cancel ở UAC (`ERROR_CANCELLED`): báo lỗi mang dấu [`UAC_CANCELLED_MARKER`]
//!      để [`crate::cup::CupServer`] giữ chế độ loopback `127.0.0.1` và thông báo rõ lý do.
//! 2. **Giữ máy không ngủ khi có phiên Cốc (`WinSleepInhibitor`):**
//!    - Chạy `SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED)` trên **một luồng OS cố định**
//!      (`liva-cup-sleep-inhibitor`) có bộ đếm tham chiếu nội bộ — không bật `ES_DISPLAY_REQUIRED`.
//!    - Giải phóng sạch về `ES_CONTINUOUS` khi phiên cuối cùng đóng hoặc khi `Drop`.
//! 3. **Chọn địa chỉ bind LAN chỉ mạng `Private` ([`select_private_lan_ipv4`], [`resolve_cup_bind_addr`]):**
//!    - Từ chối `0.0.0.0`, `[::]` và mọi giao diện mạng `Public` / `Domain` / `Unknown` ở chế độ
//!      Private-only.
//!    - Hỗ trợ `LIVA_CUP_BIND=lan` / `lan:<port>` tự dò IPv4 RFC1918 trên card `Private` đang `Up`.
//!    - Giới hạn đã biết: vì quy tắc firewall khoá `remoteip=localsubnet` và chỉ chọn mạng `Private`,
//!      Pi ở subnet khác (mạng khách, mesh tách lớp mạng) sẽ không nối được.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use liva_body_link::{
    DEFAULT_PORT, FirewallGuard, PlatformError, SleepInhibitor, UnsupportedPlatform,
};

/// Tên quy tắc Windows Firewall cố định cho cổng Body Link trên LAN Private.
pub const CUP_FIREWALL_RULE_NAME: &str = "LIVA Body Link (Private LAN)";

/// Dấu nhận diện khi người dùng bấm Cancel ở hộp thoại UAC (`ERROR_CANCELLED`, mã 1223).
pub const UAC_CANCELLED_MARKER: &str = "ERROR_CANCELLED";

/// Kiểm tra xem [`PlatformError`] có phải do người dùng bấm Cancel ở hộp thoại UAC hay không.
pub fn is_uac_cancelled_error(err: &PlatformError) -> bool {
    match err {
        PlatformError::Failed(msg) => msg.contains(UAC_CANCELLED_MARKER),
        PlatformError::Unsupported { .. } => false,
    }
}

/// Gỡ tiền tố verbatim Windows (`\\?\C:\...`) để so khớp và truyền đường dẫn chuẩn cho `netsh`.
pub fn strip_windows_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(stripped) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{stripped}"))
    } else if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        path.to_path_buf()
    }
}

/// Kiểm đường dẫn `.exe` lấy từ `current_exe()` trước khi đặt trong ngoặc kép của lệnh `netsh`.
///
/// Chặn mọi ký tự có thể phá ngoặc kép, xuống dòng, hoặc mở rộng biến môi trường / metacharacter.
pub fn validate_program_path(path: &Path) -> Result<String, PlatformError> {
    let cleaned = strip_windows_verbatim_prefix(path);
    let Some(s) = cleaned.to_str() else {
        return Err(PlatformError::Failed(
            "đường dẫn binary hiện tại không phải UTF-8 hợp lệ để tạo quy tắc tường lửa"
                .to_string(),
        ));
    };
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Err(PlatformError::Failed(
            "đường dẫn binary hiện tại rỗng".to_string(),
        ));
    }
    if trimmed.chars().any(|c| {
        c.is_control()
            || matches!(
                c,
                '"' | '%' | '&' | '|' | ';' | '<' | '>' | '`' | '$' | '\n' | '\r'
            )
    }) {
        return Err(PlatformError::Failed(
            "đường dẫn binary chứa ký tự không an toàn cho lệnh netsh".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

/// Đặc tả bất biến cho quy tắc Windows Firewall TCP đầu vào của Body Link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirewallRuleSpec {
    port: u16,
    program: String,
}

impl FirewallRuleSpec {
    /// Dựng đặc tả từ cổng TCP (`> 0`) và đường dẫn binary lấy từ `current_exe()`.
    pub fn new(port: u16, program: &Path) -> Result<Self, PlatformError> {
        if port == 0 {
            return Err(PlatformError::Failed(
                "cổng quy tắc tường lửa Body Link phải > 0".to_string(),
            ));
        }
        let program = validate_program_path(program)?;
        Ok(Self { port, program })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn program(&self) -> &str {
        &self.program
    }

    /// Tham số chỉ đọc cho `netsh.exe` (không cần UAC).
    pub fn show_rule_args() -> Vec<String> {
        vec![
            "advfirewall".to_string(),
            "firewall".to_string(),
            "show".to_string(),
            "rule".to_string(),
            format!("name={CUP_FIREWALL_RULE_NAME}"),
            "verbose".to_string(),
        ]
    }

    /// Chuỗi tham số cố định cho `netsh.exe` khi thêm quy tắc mới (chỉ `profile=private`,
    /// `remoteip=localsubnet`, `edge=no`, khoá theo `program` có ngoặc kép).
    pub fn add_rule_cmdline(&self) -> String {
        format!(
            "advfirewall firewall add rule name=\"{CUP_FIREWALL_RULE_NAME}\" dir=in action=allow protocol=TCP localport={} profile=private remoteip=localsubnet edge=no program=\"{}\"",
            self.port, self.program
        )
    }

    /// Chuỗi tham số cố định để cập nhật tại chỗ một quy tắc hiện có bị lệch cấu hình (1 lần UAC).
    pub fn set_rule_cmdline(&self) -> String {
        format!(
            "advfirewall firewall set rule name=\"{CUP_FIREWALL_RULE_NAME}\" new dir=in action=allow protocol=TCP localport={} profile=private remoteip=localsubnet edge=no program=\"{}\" enable=yes",
            self.port, self.program
        )
    }

    /// Chuỗi tham số cố định 100% để xoá quy tắc khi tắt tính năng Cốc.
    pub fn delete_rule_cmdline() -> &'static str {
        "advfirewall firewall delete rule name=\"LIVA Body Link (Private LAN)\""
    }

    /// Câu lệnh gợi ý để người dùng có thể tự chạy trong terminal Administrator nếu bấm Cancel UAC.
    pub fn manual_add_command(&self) -> String {
        format!("netsh {}", self.add_rule_cmdline())
    }
}

/// Kết quả kiểm tra chỉ đọc đối với quy tắc Windows Firewall hiện có.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirewallRuleCheck {
    /// Chưa có quy tắc nào trùng tên [`CUP_FIREWALL_RULE_NAME`].
    Missing,
    /// Có đúng 1 quy tắc khớp hoàn toàn cả cổng, chương trình, `Private`-only, `LocalSubnet`, `Edge=No`.
    Matched,
    /// Đã tồn tại quy tắc nhưng không đạt chuẩn an toàn hoặc bị trùng lặp.
    Mismatched { rule_count: usize, reason: String },
}

#[derive(Default)]
struct ParsedNetshRule {
    rule_name: Option<String>,
    enabled: Option<String>,
    direction: Option<String>,
    profiles: Option<String>,
    remote_ip: Option<String>,
    protocol: Option<String>,
    local_port: Option<String>,
    edge_traversal: Option<String>,
    program: Option<String>,
    action: Option<String>,
}

fn normalize_windows_path_for_compare(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"');
    let without_verbatim = trimmed.strip_prefix(r"\\?\").unwrap_or(trimmed);
    without_verbatim.replace('/', r"\").to_ascii_lowercase()
}

/// Phân tích đầu ra của `netsh advfirewall firewall show rule name="..." verbose`.
///
/// Chặt chẽ (fail-closed): chỉ trả [`FirewallRuleCheck::Matched`] khi tồn tại **đúng 1** quy tắc
/// khớp cả 9 thuộc tính (`Enabled=Yes`, `Direction=In`, `Action=Allow`, `Protocol=TCP`,
/// `Profiles=Private` duy nhất, `LocalPort=<port>`, `RemoteIP=LocalSubnet`, `Edge traversal=No`,
/// và `Program=<program>`).
pub fn parse_netsh_show_rule_output(stdout: &str, spec: &FirewallRuleSpec) -> FirewallRuleCheck {
    let mut rules: Vec<ParsedNetshRule> = Vec::new();
    let mut current: Option<ParsedNetshRule> = None;

    for raw_line in stdout.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("---") || line.eq_ignore_ascii_case("ok.") {
            continue;
        }
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim().to_string();

        if key == "rule name" {
            if let Some(prev) = current.take() {
                rules.push(prev);
            }
            current = Some(ParsedNetshRule {
                rule_name: Some(val),
                ..Default::default()
            });
            continue;
        }

        let Some(rule) = current.as_mut() else {
            continue;
        };
        match key.as_str() {
            "enabled" => rule.enabled = Some(val),
            "direction" => rule.direction = Some(val),
            "profiles" => rule.profiles = Some(val),
            "remoteip" => rule.remote_ip = Some(val),
            "protocol" => rule.protocol = Some(val),
            "localport" => rule.local_port = Some(val),
            "edge traversal" => rule.edge_traversal = Some(val),
            "program" => rule.program = Some(val),
            "action" => rule.action = Some(val),
            _ => {}
        }
    }
    if let Some(last) = current.take() {
        rules.push(last);
    }

    if rules.is_empty() {
        return FirewallRuleCheck::Missing;
    }
    if rules.len() > 1 {
        return FirewallRuleCheck::Mismatched {
            rule_count: rules.len(),
            reason: format!(
                "phát hiện {} quy tắc trùng tên '{}'; cần xoá sạch và tạo lại đúng 1 quy tắc",
                rules.len(),
                CUP_FIREWALL_RULE_NAME
            ),
        };
    }

    let r = &rules[0];
    let mut mismatches: Vec<String> = Vec::new();

    if r.rule_name.as_deref() != Some(CUP_FIREWALL_RULE_NAME) {
        mismatches.push(format!("Rule Name={:?}", r.rule_name));
    }
    if !r
        .enabled
        .as_deref()
        .is_some_and(|v| v.eq_ignore_ascii_case("yes"))
    {
        mismatches.push(format!("Enabled={:?}", r.enabled));
    }
    if !r
        .direction
        .as_deref()
        .is_some_and(|v| v.eq_ignore_ascii_case("in"))
    {
        mismatches.push(format!("Direction={:?}", r.direction));
    }
    if !r
        .action
        .as_deref()
        .is_some_and(|v| v.eq_ignore_ascii_case("allow"))
    {
        mismatches.push(format!("Action={:?}", r.action));
    }
    if !r
        .protocol
        .as_deref()
        .is_some_and(|v| v.eq_ignore_ascii_case("tcp"))
    {
        mismatches.push(format!("Protocol={:?}", r.protocol));
    }

    let profiles_exact_private = r.profiles.as_deref().is_some_and(|raw| {
        let parts: Vec<String> = raw
            .split(',')
            .map(|p| p.trim().to_ascii_lowercase())
            .filter(|p| !p.is_empty())
            .collect();
        parts.len() == 1 && parts[0] == "private"
    });
    if !profiles_exact_private {
        mismatches.push(format!("Profiles={:?} (bắt buộc chỉ Private)", r.profiles));
    }

    let expected_port = spec.port().to_string();
    if r.local_port.as_deref().map(str::trim) != Some(expected_port.as_str()) {
        mismatches.push(format!(
            "LocalPort={:?} (cần {expected_port})",
            r.local_port
        ));
    }

    let remote_is_local_subnet = r.remote_ip.as_deref().is_some_and(|v| {
        let low = v.trim().to_ascii_lowercase();
        low == "localsubnet" || low == "localsubnet4"
    });
    if !remote_is_local_subnet {
        mismatches.push(format!("RemoteIP={:?} (bắt buộc LocalSubnet)", r.remote_ip));
    }

    if !r
        .edge_traversal
        .as_deref()
        .is_some_and(|v| v.eq_ignore_ascii_case("no"))
    {
        mismatches.push(format!(
            "Edge traversal={:?} (bắt buộc No)",
            r.edge_traversal
        ));
    }

    let expected_prog = normalize_windows_path_for_compare(spec.program());
    let actual_prog = r
        .program
        .as_deref()
        .map(normalize_windows_path_for_compare)
        .unwrap_or_default();
    if actual_prog != expected_prog {
        mismatches.push(format!("Program={:?} (lệch binary hiện tại)", r.program));
    }

    if mismatches.is_empty() {
        FirewallRuleCheck::Matched
    } else {
        FirewallRuleCheck::Mismatched {
            rule_count: 1,
            reason: mismatches.join("; "),
        }
    }
}

/// Kết quả trả về từ lần gọi `netsh show rule` ở chế độ chỉ đọc.
#[derive(Debug, Clone)]
pub struct NetshShowOutput {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Giao diện trừu tượng hoá việc gọi `netsh.exe` (tách để unit test không bao giờ đụng tường lửa thật).
pub trait FirewallCommandRunner: Send + Sync {
    /// Chạy `netsh advfirewall firewall show rule ...` ở quyền user thường (không UAC).
    fn run_show_rule(&self, args: &[String]) -> Result<NetshShowOutput, PlatformError>;

    /// Chạy `netsh.exe` với quyền Administrator (`runas` UAC).
    fn run_elevated_netsh(&self, args_cmdline: &str) -> Result<(), PlatformError>;
}

/// Cài đặt [`FirewallGuard`] kiểm tra chỉ đọc trước khi nâng quyền `runas`.
pub struct ManagedFirewallGuard<R> {
    program_path: PathBuf,
    runner: R,
}

impl<R: FirewallCommandRunner> ManagedFirewallGuard<R> {
    pub fn new(program_path: PathBuf, runner: R) -> Self {
        Self {
            program_path,
            runner,
        }
    }

    fn inspect_rule(&self, spec: &FirewallRuleSpec) -> Result<FirewallRuleCheck, PlatformError> {
        let out = self
            .runner
            .run_show_rule(&FirewallRuleSpec::show_rule_args())?;
        let parsed = parse_netsh_show_rule_output(&out.stdout, spec);
        if !out.success && parsed == FirewallRuleCheck::Missing {
            // `netsh show rule` trả mã khác 0 khi không tìm thấy quy tắc ("No rules match...").
            return Ok(FirewallRuleCheck::Missing);
        }
        Ok(parsed)
    }

    fn wrap_uac_hint(&self, err: PlatformError, spec: &FirewallRuleSpec) -> PlatformError {
        if is_uac_cancelled_error(&err) {
            PlatformError::Failed(format!(
                "{err}. Giữ chế độ loopback 127.0.0.1:{}. Nếu muốn tự mở LAN thủ công bằng quyền Administrator, chạy: {}",
                spec.port(),
                spec.manual_add_command()
            ))
        } else {
            err
        }
    }
}

impl<R: FirewallCommandRunner> FirewallGuard for ManagedFirewallGuard<R> {
    fn ensure_private_port_allowed(&self, port: u16) -> Result<(), PlatformError> {
        let spec = FirewallRuleSpec::new(port, &self.program_path)?;
        match self.inspect_rule(&spec)? {
            FirewallRuleCheck::Matched => Ok(()),
            FirewallRuleCheck::Missing => {
                self.runner
                    .run_elevated_netsh(&spec.add_rule_cmdline())
                    .map_err(|e| self.wrap_uac_hint(e, &spec))?;
                match self.inspect_rule(&spec)? {
                    FirewallRuleCheck::Matched => Ok(()),
                    other => Err(PlatformError::Failed(format!(
                        "sau khi chạy netsh add rule, kiểm tra lại quy tắc vẫn chưa đạt chuẩn: {other:?}"
                    ))),
                }
            }
            FirewallRuleCheck::Mismatched { rule_count: 1, .. } => {
                // Thử cập nhật tại chỗ bằng 1 lần UAC duy nhất trước; nếu vẫn lệch thì xoá + tạo lại.
                self.runner
                    .run_elevated_netsh(&spec.set_rule_cmdline())
                    .map_err(|e| self.wrap_uac_hint(e, &spec))?;
                if self.inspect_rule(&spec)? == FirewallRuleCheck::Matched {
                    return Ok(());
                }
                self.runner
                    .run_elevated_netsh(FirewallRuleSpec::delete_rule_cmdline())
                    .map_err(|e| self.wrap_uac_hint(e, &spec))?;
                self.runner
                    .run_elevated_netsh(&spec.add_rule_cmdline())
                    .map_err(|e| self.wrap_uac_hint(e, &spec))?;
                match self.inspect_rule(&spec)? {
                    FirewallRuleCheck::Matched => Ok(()),
                    other => Err(PlatformError::Failed(format!(
                        "sau khi thay thế quy tắc tường lửa, kiểm tra lại vẫn chưa đạt chuẩn: {other:?}"
                    ))),
                }
            }
            FirewallRuleCheck::Mismatched { .. } => {
                self.runner
                    .run_elevated_netsh(FirewallRuleSpec::delete_rule_cmdline())
                    .map_err(|e| self.wrap_uac_hint(e, &spec))?;
                self.runner
                    .run_elevated_netsh(&spec.add_rule_cmdline())
                    .map_err(|e| self.wrap_uac_hint(e, &spec))?;
                match self.inspect_rule(&spec)? {
                    FirewallRuleCheck::Matched => Ok(()),
                    other => Err(PlatformError::Failed(format!(
                        "sau khi dọn quy tắc trùng và tạo mới, kiểm tra lại vẫn chưa đạt chuẩn: {other:?}"
                    ))),
                }
            }
        }
    }

    fn remove_private_port_rule(&self, port: u16) -> Result<(), PlatformError> {
        let effective_port = if port == 0 { DEFAULT_PORT } else { port };
        let spec = FirewallRuleSpec::new(effective_port, &self.program_path)?;
        if self.inspect_rule(&spec)? == FirewallRuleCheck::Missing {
            return Ok(());
        }
        self.runner
            .run_elevated_netsh(FirewallRuleSpec::delete_rule_cmdline())?;
        match self.inspect_rule(&spec)? {
            FirewallRuleCheck::Missing => Ok(()),
            other => Err(PlatformError::Failed(format!(
                "đã chạy netsh delete rule nhưng quy tắc tường lửa vẫn còn: {other:?}"
            ))),
        }
    }
}

/// Phân loại profile mạng Windows (ánh xạ từ `NLM_NETWORK_CATEGORY`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkCategory {
    Public,
    Private,
    Domain,
    Unknown,
}

impl fmt::Display for NetworkCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Public => write!(f, "Public"),
            Self::Private => write!(f, "Private"),
            Self::Domain => write!(f, "Domain"),
            Self::Unknown => write!(f, "Unknown"),
        }
    }
}

/// Thông tin một giao diện IPv4 trên máy để chọn địa chỉ bind LAN an toàn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetInterface {
    pub adapter_guid: String,
    pub friendly_name: String,
    pub description: String,
    pub ipv4: Ipv4Addr,
    pub is_up: bool,
    pub is_tunnel_or_loopback: bool,
    pub category: NetworkCategory,
}

impl NetInterface {
    /// Nhận diện card ảo (WSL, Hyper-V vEthernet, Docker, VMware, VirtualBox, VPN/tunnel)
    /// để ưu tiên card vật lý Wi-Fi / Ethernet khi có nhiều giao diện `Private`.
    pub fn is_virtual(&self) -> bool {
        if self.is_tunnel_or_loopback {
            return true;
        }
        let haystack = format!(
            "{} {}",
            self.friendly_name.to_ascii_lowercase(),
            self.description.to_ascii_lowercase()
        );
        const VIRTUAL_MARKERS: &[&str] = &[
            "vethernet",
            "hyper-v",
            "wsl",
            "docker",
            "vmware",
            "virtualbox",
            "vbox",
            "tailscale",
            "wireguard",
            "zerotier",
            "wintun",
            "tap-windows",
            "openvpn",
            "loopback",
            "virtual adapter",
            "virtual ethernet",
            "teredo",
            "isatap",
            "radmin",
            "hamachi",
        ];
        VIRTUAL_MARKERS.iter().any(|m| haystack.contains(m))
    }
}

/// Nguồn liệt kê giao diện mạng cùng profile Private/Public (tách trait để test thuần mọi OS).
pub trait NetworkProfileProvider: Send + Sync {
    fn list_interfaces(&self) -> Result<Vec<NetInterface>, PlatformError>;
}

/// Provider cho nền tảng không có Windows Network List Manager.
#[derive(Debug, Default, Clone, Copy)]
pub struct UnsupportedNetworkProfileProvider;

impl NetworkProfileProvider for UnsupportedNetworkProfileProvider {
    fn list_interfaces(&self) -> Result<Vec<NetInterface>, PlatformError> {
        Err(PlatformError::Unsupported {
            os: std::env::consts::OS,
            capability: "network_profile_provider.list_interfaces",
        })
    }
}

/// Chuẩn hoá chuỗi GUID adapter (bỏ dấu `{}` và chuyển chữ thường) để đối chiếu với COM.
pub fn normalize_adapter_guid(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('{')
        .trim_end_matches('}')
        .to_ascii_lowercase()
}

/// Định dạng GUID Win32 `(data1, data2, data3, data4)` thành chuỗi chữ thường chuẩn RFC 4122.
pub fn format_guid_lowercase(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> String {
    format!(
        "{data1:08x}-{data2:04x}-{data3:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        data4[0], data4[1], data4[2], data4[3], data4[4], data4[5], data4[6], data4[7]
    )
}

/// Kiểm tra địa chỉ IPv4 thuộc dải LAN riêng tư RFC 1918 (`10/8`, `172.16/12`, `192.168/16`).
pub fn is_rfc1918_private(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    a == 10 || (a == 172 && (16..=31).contains(&b)) || (a == 192 && b == 168)
}

/// Yêu cầu địa chỉ bind sau khi phân tích cú pháp `LIVA_CUP_BIND`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindRequest {
    /// Chỉ loopback (`127.0.0.1` hoặc `::1`), không mở LAN, không cần tường lửa.
    Loopback(SocketAddr),
    /// Tự dò giao diện IPv4 có profile `Private` trên Windows (`lan` hoặc `lan:<port>`).
    Lan { port: u16 },
    /// Một `SocketAddr` tường minh không phải loopback (`0.0.0.0:9443`, `192.168.1.42:9443`, ...).
    Explicit(SocketAddr),
}

/// Lỗi chọn hoặc kiểm chứng địa chỉ bind LAN theo chính sách Private-only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LanBindError {
    InvalidSyntax(String),
    InvalidPort(String),
    UnspecifiedRejected(SocketAddr),
    OnlyPublicInterfaces {
        count: usize,
    },
    NoPrivateInterface,
    AmbiguousPrivateInterfaces(Vec<String>),
    InterfaceNotPrivate {
        ip: IpAddr,
        category: NetworkCategory,
    },
    InterfaceNotFound(IpAddr),
    LanAutoDiscoveryUnsupported {
        os: &'static str,
    },
    ProviderFailed(String),
}

impl fmt::Display for LanBindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSyntax(raw) => write!(
                f,
                "LIVA_CUP_BIND=\"{raw}\" không hợp lệ (dùng 127.0.0.1:9443, lan, lan:<port>, hoặc <ip-private>:<port>)"
            ),
            Self::InvalidPort(raw) => write!(
                f,
                "cổng trong LIVA_CUP_BIND=\"{raw}\" không hợp lệ (bắt buộc 1..=65535)"
            ),
            Self::UnspecifiedRejected(addr) => write!(
                f,
                "từ chối bind '{addr}' ở chế độ an toàn Private-only để tránh lộ cổng ra mạng Public; hãy đặt LIVA_CUP_BIND=lan:{} hoặc IP LAN Private cụ thể",
                if addr.port() == 0 {
                    DEFAULT_PORT
                } else {
                    addr.port()
                }
            ),
            Self::OnlyPublicInterfaces { count } => write!(
                f,
                "tìm thấy {count} kết nối mạng nhưng tất cả đều đang ở chế độ Public (không mở cổng LAN). Hãy đổi Wi-Fi nhà sang Private trong Windows Settings -> Network & internet -> Wi-Fi -> Network profile type rồi bật lại tính năng Cốc"
            ),
            Self::NoPrivateInterface => write!(
                f,
                "không tìm thấy giao diện IPv4 LAN nào đang hoạt động có profile Private để mở Body Link"
            ),
            Self::AmbiguousPrivateInterfaces(items) => write!(
                f,
                "có nhiều giao diện mạng Private đồng thời ({}); hãy chọn tường minh bằng LIVA_CUP_BIND=<ip>:<port> (không đoán tự động)",
                items.join(", ")
            ),
            Self::InterfaceNotPrivate { ip, category } => write!(
                f,
                "từ chối bind '{ip}' vì giao diện mạng đang ở chế độ {category} (bắt buộc Private)"
            ),
            Self::InterfaceNotFound(ip) => write!(
                f,
                "từ chối bind '{ip}' vì địa chỉ này không thuộc giao diện mạng Private nào đang hoạt động trên máy"
            ),
            Self::LanAutoDiscoveryUnsupported { os } => write!(
                f,
                "chế độ LIVA_CUP_BIND=lan chỉ hỗ trợ tự dò profile Private trên Windows (hệ điều hành hiện tại: '{os}'); hãy đặt rõ <ip-lan>:9443"
            ),
            Self::ProviderFailed(msg) => write!(
                f,
                "không đọc được danh sách giao diện và profile mạng từ hệ điều hành: {msg}"
            ),
        }
    }
}

impl std::error::Error for LanBindError {}

/// Phân tích cú pháp biến môi trường `LIVA_CUP_BIND`.
pub fn parse_cup_bind_request(bind_var: Option<&str>) -> Result<BindRequest, LanBindError> {
    let Some(raw) = bind_var.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(BindRequest::Loopback(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            DEFAULT_PORT,
        )));
    };

    let lower = raw.to_ascii_lowercase();
    if lower == "lan" {
        return Ok(BindRequest::Lan { port: DEFAULT_PORT });
    }
    if let Some(port_str) = lower.strip_prefix("lan:") {
        let port = port_str
            .parse::<u16>()
            .ok()
            .filter(|&p| p > 0)
            .ok_or_else(|| LanBindError::InvalidPort(raw.to_string()))?;
        return Ok(BindRequest::Lan { port });
    }

    let addr = raw
        .parse::<SocketAddr>()
        .map_err(|_| LanBindError::InvalidSyntax(raw.to_string()))?;
    if addr.ip().is_loopback() {
        Ok(BindRequest::Loopback(addr))
    } else {
        Ok(BindRequest::Explicit(addr))
    }
}

/// Chọn đúng 1 địa chỉ IPv4 LAN từ danh sách giao diện, chỉ nhận profile [`NetworkCategory::Private`].
///
/// Loại bỏ tuyệt đối giao diện tắt, `Public`, `Domain`, `Unknown`, loopback, APIPA (`169.254/16`),
/// địa chỉ ngoài RFC 1918. Khi có nhiều giao diện `Private`, ưu tiên card vật lý (Wi-Fi/Ethernet)
/// hơn card ảo (WSL/Hyper-V/Docker/VPN); nếu còn >= 2 card ngang hàng thì trả lỗi liệt kê rõ để
/// người dùng chọn tường minh.
pub fn select_private_lan_ipv4(candidates: &[NetInterface]) -> Result<Ipv4Addr, LanBindError> {
    let eligible: Vec<&NetInterface> = candidates
        .iter()
        .filter(|iface| {
            iface.is_up
                && iface.category == NetworkCategory::Private
                && !iface.ipv4.is_loopback()
                && !iface.ipv4.is_link_local()
                && !iface.ipv4.is_unspecified()
                && is_rfc1918_private(iface.ipv4)
        })
        .collect();

    if eligible.is_empty() {
        let public_count = candidates
            .iter()
            .filter(|iface| {
                iface.is_up
                    && iface.category == NetworkCategory::Public
                    && !iface.ipv4.is_loopback()
                    && !iface.ipv4.is_link_local()
                    && is_rfc1918_private(iface.ipv4)
            })
            .count();
        return if public_count > 0 {
            Err(LanBindError::OnlyPublicInterfaces {
                count: public_count,
            })
        } else {
            Err(LanBindError::NoPrivateInterface)
        };
    }

    if eligible.len() == 1 {
        return Ok(eligible[0].ipv4);
    }

    let physical: Vec<&NetInterface> = eligible
        .iter()
        .copied()
        .filter(|i| !i.is_virtual())
        .collect();
    if physical.len() == 1 {
        return Ok(physical[0].ipv4);
    }

    let report_pool = if !physical.is_empty() {
        physical
    } else {
        eligible
    };
    let mut descriptions: Vec<String> = report_pool
        .iter()
        .map(|i| format!("{} ({})", i.friendly_name, i.ipv4))
        .collect();
    descriptions.sort();
    descriptions.dedup();
    if descriptions.len() == 1 {
        return Ok(report_pool[0].ipv4);
    }
    Err(LanBindError::AmbiguousPrivateInterfaces(descriptions))
}

/// Kiểm tra một địa chỉ bind cụ thể có hợp lệ dưới chính sách Private-only hay không.
pub fn validate_explicit_private_bind(
    addr: SocketAddr,
    provider: &dyn NetworkProfileProvider,
) -> Result<SocketAddr, LanBindError> {
    if addr.ip().is_loopback() {
        return Ok(addr);
    }
    if addr.ip().is_unspecified() {
        return Err(LanBindError::UnspecifiedRejected(addr));
    }
    let interfaces = provider
        .list_interfaces()
        .map_err(|e| LanBindError::ProviderFailed(e.to_string()))?;

    let IpAddr::V4(target_v4) = addr.ip() else {
        return Err(LanBindError::InterfaceNotFound(addr.ip()));
    };

    let matching: Vec<&NetInterface> = interfaces
        .iter()
        .filter(|i| i.is_up && i.ipv4 == target_v4)
        .collect();
    if matching.is_empty() {
        return Err(LanBindError::InterfaceNotFound(addr.ip()));
    }
    if matching
        .iter()
        .any(|i| i.category == NetworkCategory::Private)
    {
        return Ok(addr);
    }
    let category = matching[0].category;
    Err(LanBindError::InterfaceNotPrivate {
        ip: addr.ip(),
        category,
    })
}

/// Phân giải địa chỉ bind từ `LIVA_CUP_BIND` với một [`NetworkProfileProvider`] và cờ `private_only`.
pub fn resolve_cup_bind_addr(
    bind_var: Option<&str>,
    provider: &dyn NetworkProfileProvider,
    private_only: bool,
) -> Result<SocketAddr, LanBindError> {
    let req = parse_cup_bind_request(bind_var)?;
    match req {
        BindRequest::Loopback(addr) => Ok(addr),
        BindRequest::Lan { port } => {
            if !private_only {
                return Err(LanBindError::LanAutoDiscoveryUnsupported {
                    os: std::env::consts::OS,
                });
            }
            let interfaces = provider
                .list_interfaces()
                .map_err(|e| LanBindError::ProviderFailed(e.to_string()))?;
            let ip = select_private_lan_ipv4(&interfaces)?;
            Ok(SocketAddr::new(IpAddr::V4(ip), port))
        }
        BindRequest::Explicit(addr) => {
            if private_only {
                validate_explicit_private_bind(addr, provider)
            } else {
                Ok(addr)
            }
        }
    }
}

/// Trả về `FirewallGuard` mặc định theo hệ điều hành (`WinFirewallGuard` trên Windows,
/// [`UnsupportedPlatform`] trên macOS/Linux).
pub fn default_firewall_guard() -> Result<Arc<dyn FirewallGuard>, PlatformError> {
    #[cfg(windows)]
    {
        Ok(Arc::new(WinFirewallGuard::for_current_exe()?))
    }
    #[cfg(not(windows))]
    {
        Ok(Arc::new(UnsupportedPlatform))
    }
}

/// Trả về `SleepInhibitor` mặc định theo hệ điều hành (`WinSleepInhibitor` trên Windows,
/// [`UnsupportedPlatform`] trên macOS/Linux).
pub fn default_sleep_inhibitor() -> Arc<dyn SleepInhibitor> {
    #[cfg(windows)]
    {
        match WinSleepInhibitor::new() {
            Ok(inhibitor) => Arc::new(inhibitor),
            Err(err) => {
                tracing::warn!(
                    "không khởi tạo được WinSleepInhibitor ({err}); rơi về UnsupportedPlatform"
                );
                Arc::new(UnsupportedPlatform)
            }
        }
    }
    #[cfg(not(windows))]
    {
        Arc::new(UnsupportedPlatform)
    }
}

/// Trả về `NetworkProfileProvider` mặc định theo hệ điều hành.
pub fn default_network_profile_provider() -> Arc<dyn NetworkProfileProvider> {
    #[cfg(windows)]
    {
        Arc::new(WinNetworkProfileProvider)
    }
    #[cfg(not(windows))]
    {
        Arc::new(UnsupportedNetworkProfileProvider)
    }
}

/// Gỡ quy tắc Windows Firewall khi người dùng chủ động tắt tính năng Cốc (`QD-BODYLINK` Q8).
///
/// Kiểm tra chỉ đọc trước: nếu quy tắc không tồn tại thì trả `Ok(())` không hiện UAC.
pub fn disable_cup_lan_firewall(port: u16) -> Result<(), PlatformError> {
    let guard = default_firewall_guard()?;
    guard.remove_private_port_rule(port)
}

// ============================================================================
// Cài đặt Windows thật (`#[cfg(windows)]`)
// ============================================================================

#[cfg(windows)]
mod windows_impl {
    use std::collections::HashMap;
    use std::ffi::{CStr, OsStr};
    use std::net::Ipv4Addr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::Mutex;
    use std::sync::mpsc::{self, SyncSender};
    use std::thread::{self, JoinHandle};

    use liva_body_link::{PlatformError, SleepInhibitor};
    use windows::Win32::Networking::NetworkListManager::{
        INetworkConnection, INetworkListManager, NLM_NETWORK_CATEGORY_DOMAIN_AUTHENTICATED,
        NLM_NETWORK_CATEGORY_PRIVATE, NLM_NETWORK_CATEGORY_PUBLIC, NetworkListManager,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_BUFFER_OVERFLOW, ERROR_CANCELLED, ERROR_SUCCESS, GetLastError,
        WAIT_OBJECT_0,
    };
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
        GetAdaptersAddresses, IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    use windows_sys::Win32::System::Power::{
        ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentThreadId, GetExitCodeProcess, WaitForSingleObject,
    };
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    use super::{
        FirewallCommandRunner, ManagedFirewallGuard, NetInterface, NetshShowOutput,
        NetworkCategory, NetworkProfileProvider, UAC_CANCELLED_MARKER, format_guid_lowercase,
        normalize_adapter_guid, strip_windows_verbatim_prefix,
    };

    const ELEVATED_NETSH_WAIT_MS: u32 = 60_000;

    fn netsh_system_path() -> PathBuf {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        PathBuf::from(root).join("System32").join("netsh.exe")
    }

    fn to_wide_null(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    /// Bộ chạy `netsh.exe` thật trên Windows (đường dẫn tuyệt đối `%SystemRoot%\System32\netsh.exe`).
    #[derive(Debug, Default, Clone, Copy)]
    pub struct SystemNetshRunner;

    impl FirewallCommandRunner for SystemNetshRunner {
        fn run_show_rule(&self, args: &[String]) -> Result<NetshShowOutput, PlatformError> {
            let output = Command::new(netsh_system_path())
                .args(args)
                .output()
                .map_err(|e| {
                    PlatformError::Failed(format!(
                        "không chạy được netsh.exe ở chế độ chỉ đọc: {e}"
                    ))
                })?;
            Ok(NetshShowOutput {
                success: output.status.success(),
                stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            })
        }

        fn run_elevated_netsh(&self, args_cmdline: &str) -> Result<(), PlatformError> {
            let verb = to_wide_null(OsStr::new("runas"));
            let netsh = netsh_system_path();
            let file = to_wide_null(netsh.as_os_str());
            let params = to_wide_null(OsStr::new(args_cmdline));

            let mut sei: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
            sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
            sei.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
            sei.lpVerb = verb.as_ptr();
            sei.lpFile = file.as_ptr();
            sei.lpParameters = params.as_ptr();
            sei.nShow = SW_HIDE;

            let ok = unsafe { ShellExecuteExW(&mut sei) };
            if ok == 0 {
                let err = unsafe { GetLastError() };
                if err == ERROR_CANCELLED {
                    return Err(PlatformError::Failed(format!(
                        "người dùng đã bấm Cancel ở hộp thoại UAC ({UAC_CANCELLED_MARKER}, mã {err})"
                    )));
                }
                return Err(PlatformError::Failed(format!(
                    "ShellExecuteExW(runas netsh.exe) thất bại với mã lỗi Win32 {err}"
                )));
            }

            if sei.hProcess == 0 {
                return Err(PlatformError::Failed(
                    "ShellExecuteExW không trả về process handle cho netsh.exe".to_string(),
                ));
            }

            let wait_res = unsafe { WaitForSingleObject(sei.hProcess, ELEVATED_NETSH_WAIT_MS) };
            let mut exit_code: u32 = u32::MAX;
            let got_code = if wait_res == WAIT_OBJECT_0 {
                unsafe { GetExitCodeProcess(sei.hProcess, &mut exit_code) != 0 }
            } else {
                false
            };
            unsafe {
                CloseHandle(sei.hProcess);
            }

            if wait_res != WAIT_OBJECT_0 {
                return Err(PlatformError::Failed(format!(
                    "quá hạn chờ tiến trình netsh.exe nâng quyền (wait_res={wait_res})"
                )));
            }
            if !got_code {
                return Err(PlatformError::Failed(
                    "không đọc được mã thoát của netsh.exe nâng quyền".to_string(),
                ));
            }
            if exit_code != 0 {
                return Err(PlatformError::Failed(format!(
                    "netsh.exe nâng quyền thoát với mã lỗi {exit_code}"
                )));
            }
            Ok(())
        }
    }

    /// Bản cài đặt [`liva_body_link::FirewallGuard`] thật trên Windows.
    pub type WinFirewallGuard = ManagedFirewallGuard<SystemNetshRunner>;

    impl WinFirewallGuard {
        /// Tạo guard khoá theo đúng đường dẫn binary hiện tại (`std::env::current_exe()`).
        pub fn for_current_exe() -> Result<Self, PlatformError> {
            let exe = std::env::current_exe().map_err(|e| {
                PlatformError::Failed(format!("không đọc được đường dẫn current_exe(): {e}"))
            })?;
            let canonical = std::fs::canonicalize(&exe).unwrap_or(exe);
            let cleaned = strip_windows_verbatim_prefix(&canonical);
            Ok(Self::new(cleaned, SystemNetshRunner))
        }
    }

    enum SleepCmd {
        Acquire(SyncSender<Result<(), PlatformError>>),
        Release(SyncSender<Result<(), PlatformError>>),
        Inspect(SyncSender<(u32, usize)>),
        Shutdown,
    }

    /// Bộ giữ máy Windows không ngủ (`SetThreadExecutionState`) chạy trên một luồng OS cố định.
    ///
    /// - Chỉ đặt `ES_CONTINUOUS | ES_SYSTEM_REQUIRED` (không bật `ES_DISPLAY_REQUIRED` để màn hình
    ///   vẫn có thể tắt bình thường).
    /// - Đếm tham chiếu nội bộ: gọi `acquire`/`release` từ bất kỳ luồng Tokio nào vẫn luôn chạy
    ///   trên cùng một OS `ThreadId`.
    pub struct WinSleepInhibitor {
        tx: Mutex<Option<SyncSender<SleepCmd>>>,
        worker: Mutex<Option<JoinHandle<()>>>,
    }

    impl WinSleepInhibitor {
        pub fn new() -> Result<Self, PlatformError> {
            let (tx, rx) = mpsc::sync_channel::<SleepCmd>(16);
            let handle = thread::Builder::new()
                .name("liva-cup-sleep-inhibitor".to_string())
                .spawn(move || {
                    let mut active_locks: usize = 0;
                    let tid = unsafe { GetCurrentThreadId() };
                    while let Ok(cmd) = rx.recv() {
                        match cmd {
                            SleepCmd::Acquire(reply) => {
                                let res = if active_locks == 0 {
                                    let prev = unsafe {
                                        SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED)
                                    };
                                    if prev == 0 {
                                        Err(PlatformError::Failed(
                                            "SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) trả về 0"
                                                .to_string(),
                                        ))
                                    } else {
                                        active_locks = 1;
                                        Ok(())
                                    }
                                } else {
                                    active_locks = active_locks.saturating_add(1);
                                    Ok(())
                                };
                                let _ = reply.send(res);
                            }
                            SleepCmd::Release(reply) => {
                                let res = if active_locks == 0 {
                                    Ok(())
                                } else if active_locks == 1 {
                                    let prev = unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
                                    if prev == 0 {
                                        Err(PlatformError::Failed(
                                            "SetThreadExecutionState(ES_CONTINUOUS) trả về 0"
                                                .to_string(),
                                        ))
                                    } else {
                                        active_locks = 0;
                                        Ok(())
                                    }
                                } else {
                                    active_locks -= 1;
                                    Ok(())
                                };
                                let _ = reply.send(res);
                            }
                            SleepCmd::Inspect(reply) => {
                                let _ = reply.send((tid, active_locks));
                            }
                            SleepCmd::Shutdown => {
                                break;
                            }
                        }
                    }
                    if active_locks > 0 {
                        let _ = unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
                    }
                })
                .map_err(|e| {
                    PlatformError::Failed(format!(
                        "không tạo được luồng liva-cup-sleep-inhibitor: {e}"
                    ))
                })?;

            Ok(Self {
                tx: Mutex::new(Some(tx)),
                worker: Mutex::new(Some(handle)),
            })
        }

        fn send_cmd<T>(
            &self,
            build: impl FnOnce(SyncSender<T>) -> SleepCmd,
        ) -> Result<T, PlatformError> {
            let (reply_tx, reply_rx) = mpsc::sync_channel(1);
            let tx_guard = self
                .tx
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let Some(tx) = tx_guard.as_ref() else {
                return Err(PlatformError::Failed(
                    "luồng WinSleepInhibitor đã dừng".to_string(),
                ));
            };
            tx.send(build(reply_tx)).map_err(|_| {
                PlatformError::Failed("không gửi được lệnh tới luồng WinSleepInhibitor".to_string())
            })?;
            drop(tx_guard);
            reply_rx.recv().map_err(|_| {
                PlatformError::Failed(
                    "luồng WinSleepInhibitor kết thúc trước khi trả lời".to_string(),
                )
            })
        }

        /// Trả về `(os_thread_id, active_lock_count)` của luồng cố định (dùng cho test xác minh).
        pub fn inspect_state(&self) -> Result<(u32, usize), PlatformError> {
            self.send_cmd(SleepCmd::Inspect)
        }
    }

    impl SleepInhibitor for WinSleepInhibitor {
        fn acquire_awake_lock(&self) -> Result<(), PlatformError> {
            self.send_cmd(SleepCmd::Acquire)?
        }

        fn release_awake_lock(&self) -> Result<(), PlatformError> {
            self.send_cmd(SleepCmd::Release)?
        }
    }

    impl Drop for WinSleepInhibitor {
        fn drop(&mut self) {
            if let Some(tx) = self
                .tx
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take()
            {
                let _ = tx.send(SleepCmd::Shutdown);
            }
            if let Some(handle) = self
                .worker
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take()
            {
                let _ = handle.join();
            }
        }
    }

    struct ComInitGuard {
        initialized: bool,
    }

    impl Drop for ComInitGuard {
        fn drop(&mut self) {
            if self.initialized {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    fn read_wide_ptr(ptr: *const u16) -> String {
        if ptr.is_null() {
            return String::new();
        }
        let mut len = 0usize;
        unsafe {
            while *ptr.add(len) != 0 {
                len += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
        }
    }

    /// Đọc bảng ánh xạ `adapter_guid (lowercase) -> NetworkCategory` qua COM chỉ đọc
    /// `INetworkListManager::GetNetworkConnections` trên một luồng phụ MTA sạch.
    fn query_nlm_adapter_categories() -> Result<HashMap<String, NetworkCategory>, PlatformError> {
        let handle = thread::Builder::new()
            .name("liva-cup-nlm-query".to_string())
            .spawn(
                || -> Result<HashMap<String, NetworkCategory>, PlatformError> {
                    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                    if hr.is_err() {
                        return Err(PlatformError::Failed(format!(
                            "CoInitializeEx(COINIT_MULTITHREADED) thất bại: {hr}"
                        )));
                    }
                    let _com_guard = ComInitGuard { initialized: true };

                    let manager: INetworkListManager =
                        unsafe { CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL) }
                            .map_err(|e| {
                                PlatformError::Failed(format!(
                                    "CoCreateInstance(INetworkListManager) thất bại: {e}"
                                ))
                            })?;
                    let connections = unsafe { manager.GetNetworkConnections() }.map_err(|e| {
                        PlatformError::Failed(format!(
                            "INetworkListManager::GetNetworkConnections thất bại: {e}"
                        ))
                    })?;

                    let mut map = HashMap::new();
                    loop {
                        let mut batch: [Option<INetworkConnection>; 1] = [None];
                        let mut fetched: u32 = 0;
                        let hr = unsafe { connections.Next(&mut batch, Some(&mut fetched)) };
                        if hr.is_err() || fetched == 0 {
                            break;
                        }
                        let Some(conn) = batch[0].take() else {
                            break;
                        };
                        let Ok(guid) = (unsafe { conn.GetAdapterId() }) else {
                            continue;
                        };
                        let Ok(network) = (unsafe { conn.GetNetwork() }) else {
                            continue;
                        };
                        let Ok(nlm_cat) = (unsafe { network.GetCategory() }) else {
                            continue;
                        };
                        let cat = match nlm_cat {
                            NLM_NETWORK_CATEGORY_PRIVATE => NetworkCategory::Private,
                            NLM_NETWORK_CATEGORY_PUBLIC => NetworkCategory::Public,
                            NLM_NETWORK_CATEGORY_DOMAIN_AUTHENTICATED => NetworkCategory::Domain,
                            _ => NetworkCategory::Unknown,
                        };
                        let key =
                            format_guid_lowercase(guid.data1, guid.data2, guid.data3, guid.data4);
                        // Nếu một adapter có nhiều kết nối, giữ phân loại thận trọng hơn (Public thắng Private).
                        map.entry(key)
                            .and_modify(|existing| {
                                if cat == NetworkCategory::Public {
                                    *existing = NetworkCategory::Public;
                                }
                            })
                            .or_insert(cat);
                    }
                    Ok(map)
                },
            )
            .map_err(|e| {
                PlatformError::Failed(format!("không tạo được luồng truy vấn NLM COM: {e}"))
            })?;

        handle
            .join()
            .map_err(|_| PlatformError::Failed("luồng truy vấn NLM COM bị panic".to_string()))?
    }

    /// Bộ đọc giao diện IPv4 + profile mạng Windows (chỉ đọc, không cần quyền Admin).
    #[derive(Debug, Default, Clone, Copy)]
    pub struct WinNetworkProfileProvider;

    impl NetworkProfileProvider for WinNetworkProfileProvider {
        fn list_interfaces(&self) -> Result<Vec<NetInterface>, PlatformError> {
            let categories = query_nlm_adapter_categories()?;
            let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
            let mut buf_len: u32 = 16 * 1024;
            let mut buf: Vec<u8> = vec![0u8; buf_len as usize];

            for _ in 0..4 {
                let ret = unsafe {
                    GetAdaptersAddresses(
                        AF_INET as u32,
                        flags,
                        std::ptr::null_mut(),
                        buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>(),
                        &mut buf_len,
                    )
                };
                if ret == ERROR_SUCCESS {
                    let mut result = Vec::new();
                    let mut ptr = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
                    while !ptr.is_null() {
                        let adapter = unsafe { &*ptr };
                        let adapter_guid = if adapter.AdapterName.is_null() {
                            String::new()
                        } else {
                            let cstr = unsafe { CStr::from_ptr(adapter.AdapterName.cast()) };
                            normalize_adapter_guid(&cstr.to_string_lossy())
                        };
                        let friendly_name = read_wide_ptr(adapter.FriendlyName);
                        let description = read_wide_ptr(adapter.Description);
                        let is_up = adapter.OperStatus == IfOperStatusUp;
                        let is_tunnel_or_loopback = adapter.IfType == IF_TYPE_SOFTWARE_LOOPBACK
                            || adapter.IfType == IF_TYPE_TUNNEL;
                        let category = categories
                            .get(&adapter_guid)
                            .copied()
                            .unwrap_or(NetworkCategory::Unknown);

                        let mut unicast = adapter.FirstUnicastAddress;
                        while !unicast.is_null() {
                            let ua = unsafe { &*unicast };
                            let sa = ua.Address.lpSockaddr;
                            if !sa.is_null() && unsafe { (*sa).sa_family } == AF_INET {
                                let sa_in = unsafe { &*(sa.cast::<SOCKADDR_IN>()) };
                                let octets = unsafe { sa_in.sin_addr.S_un.S_addr.to_ne_bytes() };
                                let ipv4 = Ipv4Addr::from(octets);
                                result.push(NetInterface {
                                    adapter_guid: adapter_guid.clone(),
                                    friendly_name: friendly_name.clone(),
                                    description: description.clone(),
                                    ipv4,
                                    is_up,
                                    is_tunnel_or_loopback,
                                    category,
                                });
                            }
                            unicast = ua.Next;
                        }
                        ptr = adapter.Next;
                    }
                    return Ok(result);
                }
                if ret == ERROR_BUFFER_OVERFLOW && buf_len > 0 {
                    buf.resize(buf_len as usize, 0);
                    continue;
                }
                return Err(PlatformError::Failed(format!(
                    "GetAdaptersAddresses thất bại với mã lỗi Win32 {ret}"
                )));
            }

            Err(PlatformError::Failed(
                "GetAdaptersAddresses vượt quá số lần cấp phát lại bộ đệm".to_string(),
            ))
        }
    }
}

#[cfg(windows)]
pub use windows_impl::{
    SystemNetshRunner, WinFirewallGuard, WinNetworkProfileProvider, WinSleepInhibitor,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn sample_exe() -> PathBuf {
        PathBuf::from(r"C:\Users\Admin\AppData\Local\LIVA\liva-native-core.exe")
    }

    fn make_valid_netsh_output(port: u16, program: &str) -> String {
        format!(
            "\r\nRule Name:                            {CUP_FIREWALL_RULE_NAME}\r\n\
----------------------------------------------------------------------\r\n\
Enabled:                              Yes\r\n\
Direction:                            In\r\n\
Profiles:                             Private\r\n\
Grouping:\r\n\
LocalIP:                              Any\r\n\
RemoteIP:                             LocalSubnet\r\n\
Protocol:                             TCP\r\n\
LocalPort:                            {port}\r\n\
RemotePort:                           Any\r\n\
Edge traversal:                       No\r\n\
Program:                              {program}\r\n\
Action:                               Allow\r\n\
Ok.\r\n"
        )
    }

    #[test]
    fn firewall_spec_generates_strict_private_localsubnet_args_and_rejects_unsafe_input() {
        let spec = FirewallRuleSpec::new(9443, &sample_exe()).expect("valid spec");
        let add = spec.add_rule_cmdline();
        assert!(add.contains(&format!("name=\"{CUP_FIREWALL_RULE_NAME}\"")));
        assert!(add.contains("dir=in"));
        assert!(add.contains("action=allow"));
        assert!(add.contains("protocol=TCP"));
        assert!(add.contains("localport=9443"));
        assert!(add.contains("profile=private"));
        assert!(add.contains("remoteip=localsubnet"));
        assert!(add.contains("edge=no"));
        assert!(
            add.contains(r#"program="C:\Users\Admin\AppData\Local\LIVA\liva-native-core.exe""#)
        );
        assert!(!add.to_ascii_lowercase().contains("public"));
        assert!(!add.to_ascii_lowercase().contains("profile=any"));
        assert!(!add.to_ascii_lowercase().contains("domain"));

        // Gỡ tiền tố verbatim Windows `\\?\`
        let verbatim = PathBuf::from(r"\\?\C:\LIVA\liva-native-core.exe");
        let spec_v = FirewallRuleSpec::new(9443, &verbatim).expect("verbatim stripped");
        assert_eq!(spec_v.program(), r"C:\LIVA\liva-native-core.exe");

        // Đối chứng âm: từ chối port=0 và ký tự phá ngoặc / chèn lệnh
        assert!(FirewallRuleSpec::new(0, &sample_exe()).is_err());
        assert!(FirewallRuleSpec::new(9443, Path::new(r#"C:\bad"path\app.exe"#)).is_err());
        assert!(FirewallRuleSpec::new(9443, Path::new("C:\\bad\npath\\app.exe")).is_err());
        assert!(FirewallRuleSpec::new(9443, Path::new("C:\\bad\rpath\\app.exe")).is_err());
        assert!(FirewallRuleSpec::new(9443, Path::new(r"C:\bad&calc\app.exe")).is_err());
        assert!(FirewallRuleSpec::new(9443, Path::new(r"C:\%TEMP%\app.exe")).is_err());
    }

    #[test]
    fn parse_netsh_output_handles_missing_matched_and_security_drifts() {
        let spec = FirewallRuleSpec::new(9443, &sample_exe()).unwrap();

        assert_eq!(
            parse_netsh_show_rule_output("\r\nNo rules match the specified criteria.\r\n", &spec),
            FirewallRuleCheck::Missing
        );

        let valid = make_valid_netsh_output(9443, spec.program());
        assert_eq!(
            parse_netsh_show_rule_output(&valid, &spec),
            FirewallRuleCheck::Matched
        );

        // Không phân biệt hoa thường đường dẫn trên Windows
        let lower_prog = make_valid_netsh_output(9443, &spec.program().to_ascii_lowercase());
        assert_eq!(
            parse_netsh_show_rule_output(&lower_prog, &spec),
            FirewallRuleCheck::Matched
        );

        // Rò Public profile -> bắt buộc phát hiện Mismatched
        let leaked_public = valid.replace(
            "Profiles:                             Private",
            "Profiles:                             Private,Public",
        );
        assert!(matches!(
            parse_netsh_show_rule_output(&leaked_public, &spec),
            FirewallRuleCheck::Mismatched { rule_count: 1, .. }
        ));

        // RemoteIP mở ra Any -> bắt buộc phát hiện Mismatched
        let leaked_remote = valid.replace(
            "RemoteIP:                             LocalSubnet",
            "RemoteIP:                             Any",
        );
        assert!(matches!(
            parse_netsh_show_rule_output(&leaked_remote, &spec),
            FirewallRuleCheck::Mismatched { rule_count: 1, .. }
        ));

        // Edge traversal bật -> phát hiện Mismatched
        let edge_yes = valid.replace(
            "Edge traversal:                       No",
            "Edge traversal:                       Yes",
        );
        assert!(matches!(
            parse_netsh_show_rule_output(&edge_yes, &spec),
            FirewallRuleCheck::Mismatched { rule_count: 1, .. }
        ));

        // Lệch đường dẫn .exe (sau khi nâng cấp cài đặt) -> phát hiện Mismatched
        let wrong_exe = make_valid_netsh_output(9443, r"C:\Old\liva-native-core.exe");
        assert!(matches!(
            parse_netsh_show_rule_output(&wrong_exe, &spec),
            FirewallRuleCheck::Mismatched { rule_count: 1, .. }
        ));

        // Hai quy tắc trùng tên -> phát hiện Mismatched với rule_count=2
        let dup = format!("{valid}\r\n{valid}");
        assert!(matches!(
            parse_netsh_show_rule_output(&dup, &spec),
            FirewallRuleCheck::Mismatched { rule_count: 2, .. }
        ));
    }

    struct MockNetshRunner {
        show_responses: Mutex<Vec<NetshShowOutput>>,
        elevated_calls: Mutex<Vec<String>>,
        elevated_error: Option<PlatformError>,
    }

    impl FirewallCommandRunner for MockNetshRunner {
        fn run_show_rule(&self, _args: &[String]) -> Result<NetshShowOutput, PlatformError> {
            let mut q = self.show_responses.lock().unwrap();
            if q.len() > 1 {
                Ok(q.remove(0))
            } else {
                Ok(q[0].clone())
            }
        }

        fn run_elevated_netsh(&self, args_cmdline: &str) -> Result<(), PlatformError> {
            self.elevated_calls
                .lock()
                .unwrap()
                .push(args_cmdline.to_string());
            if let Some(err) = &self.elevated_error {
                return Err(err.clone());
            }
            Ok(())
        }
    }

    #[test]
    fn managed_firewall_guard_skips_uac_when_matched_and_surfaces_cancel_cleanly() {
        let exe = sample_exe();
        let valid_out = NetshShowOutput {
            success: true,
            stdout: make_valid_netsh_output(9443, exe.to_str().unwrap()),
            stderr: String::new(),
        };
        let missing_out = NetshShowOutput {
            success: false,
            stdout: "No rules match the specified criteria.".to_string(),
            stderr: String::new(),
        };

        // 1. Quy tắc đã khớp -> 0 lần gọi UAC
        let runner_matched = MockNetshRunner {
            show_responses: Mutex::new(vec![valid_out.clone()]),
            elevated_calls: Mutex::new(Vec::new()),
            elevated_error: None,
        };
        let guard_matched = ManagedFirewallGuard::new(exe.clone(), runner_matched);
        guard_matched.ensure_private_port_allowed(9443).unwrap();
        assert!(
            guard_matched
                .runner
                .elevated_calls
                .lock()
                .unwrap()
                .is_empty()
        );

        // 2. Thiếu quy tắc -> 1 lần gọi UAC add rule
        let runner_missing = MockNetshRunner {
            show_responses: Mutex::new(vec![missing_out.clone(), valid_out.clone()]),
            elevated_calls: Mutex::new(Vec::new()),
            elevated_error: None,
        };
        let guard_missing = ManagedFirewallGuard::new(exe.clone(), runner_missing);
        guard_missing.ensure_private_port_allowed(9443).unwrap();
        let calls = guard_missing.runner.elevated_calls.lock().unwrap().clone();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].contains("add rule"));
        assert!(calls[0].contains("profile=private"));
        assert!(calls[0].contains("remoteip=localsubnet"));

        // 3. Người dùng bấm Cancel UAC -> trả lỗi mang ERROR_CANCELLED + hướng dẫn loopback
        let runner_cancel = MockNetshRunner {
            show_responses: Mutex::new(vec![missing_out.clone()]),
            elevated_calls: Mutex::new(Vec::new()),
            elevated_error: Some(PlatformError::Failed(format!(
                "người dùng huỷ UAC ({UAC_CANCELLED_MARKER})"
            ))),
        };
        let guard_cancel = ManagedFirewallGuard::new(exe.clone(), runner_cancel);
        let err = guard_cancel.ensure_private_port_allowed(9443).unwrap_err();
        assert!(is_uac_cancelled_error(&err));
        assert!(err.to_string().contains("127.0.0.1:9443"));

        // 4. Gỡ quy tắc khi đã không tồn tại -> 0 lần gọi UAC
        let runner_rm_noop = MockNetshRunner {
            show_responses: Mutex::new(vec![missing_out.clone()]),
            elevated_calls: Mutex::new(Vec::new()),
            elevated_error: None,
        };
        let guard_rm_noop = ManagedFirewallGuard::new(exe.clone(), runner_rm_noop);
        guard_rm_noop.remove_private_port_rule(9443).unwrap();
        assert!(
            guard_rm_noop
                .runner
                .elevated_calls
                .lock()
                .unwrap()
                .is_empty()
        );

        // 5. Gỡ quy tắc khi đang tồn tại -> 1 lần gọi UAC delete rule
        let runner_rm = MockNetshRunner {
            show_responses: Mutex::new(vec![valid_out, missing_out]),
            elevated_calls: Mutex::new(Vec::new()),
            elevated_error: None,
        };
        let guard_rm = ManagedFirewallGuard::new(exe, runner_rm);
        guard_rm.remove_private_port_rule(9443).unwrap();
        let rm_calls = guard_rm.runner.elevated_calls.lock().unwrap().clone();
        assert_eq!(rm_calls.len(), 1);
        assert_eq!(rm_calls[0], FirewallRuleSpec::delete_rule_cmdline());
    }

    struct MockNetProvider(Vec<NetInterface>);
    impl NetworkProfileProvider for MockNetProvider {
        fn list_interfaces(&self) -> Result<Vec<NetInterface>, PlatformError> {
            Ok(self.0.clone())
        }
    }

    fn iface(
        name: &str,
        desc: &str,
        ip: [u8; 4],
        is_up: bool,
        cat: NetworkCategory,
    ) -> NetInterface {
        NetInterface {
            adapter_guid: "11111111-2222-3333-4444-555555555555".to_string(),
            friendly_name: name.to_string(),
            description: desc.to_string(),
            ipv4: Ipv4Addr::from(ip),
            is_up,
            is_tunnel_or_loopback: false,
            category: cat,
        }
    }

    #[test]
    fn select_private_lan_ipv4_matrix_enforces_private_only_and_physical_priority() {
        // 1. Chỉ có Wi-Fi Public -> fail-closed với hướng dẫn đổi sang Private
        let only_public = vec![iface(
            "Wi-Fi",
            "Intel Wi-Fi 6E",
            [192, 168, 1, 20],
            true,
            NetworkCategory::Public,
        )];
        let err = select_private_lan_ipv4(&only_public).unwrap_err();
        assert_eq!(err, LanBindError::OnlyPublicInterfaces { count: 1 });
        assert!(err.to_string().contains("Public"));

        // 2. Loopback + APIPA + Wi-Fi Private -> chọn đúng Wi-Fi Private
        let mixed_local = vec![
            iface(
                "Loopback",
                "Loopback",
                [127, 0, 0, 1],
                true,
                NetworkCategory::Private,
            ),
            iface(
                "Ethernet",
                "APIPA",
                [169, 254, 10, 5],
                true,
                NetworkCategory::Private,
            ),
            iface(
                "Wi-Fi",
                "Intel Wi-Fi 6E",
                [192, 168, 1, 42],
                true,
                NetworkCategory::Private,
            ),
        ];
        assert_eq!(
            select_private_lan_ipv4(&mixed_local).unwrap(),
            Ipv4Addr::new(192, 168, 1, 42)
        );

        // 3. Đồng thời Wi-Fi Public và Ethernet Private -> chỉ chọn Ethernet Private
        let pub_and_priv = vec![
            iface(
                "Wi-Fi",
                "Intel Wi-Fi",
                [192, 168, 1, 10],
                true,
                NetworkCategory::Public,
            ),
            iface(
                "Ethernet",
                "Realtek PCIe GbE",
                [10, 0, 0, 15],
                true,
                NetworkCategory::Private,
            ),
        ];
        assert_eq!(
            select_private_lan_ipv4(&pub_and_priv).unwrap(),
            Ipv4Addr::new(10, 0, 0, 15)
        );

        // 4. 1 card vật lý Private + 1 vEthernet WSL Private -> ưu tiên card vật lý
        let phys_and_wsl = vec![
            iface(
                "vEthernet (WSL)",
                "Hyper-V Virtual Ethernet Adapter",
                [172, 24, 0, 1],
                true,
                NetworkCategory::Private,
            ),
            iface(
                "Wi-Fi",
                "Intel Wi-Fi 6E",
                [192, 168, 1, 55],
                true,
                NetworkCategory::Private,
            ),
        ];
        assert_eq!(
            select_private_lan_ipv4(&phys_and_wsl).unwrap(),
            Ipv4Addr::new(192, 168, 1, 55)
        );

        // 5. 2 card vật lý Private ngang hàng -> không đoán bừa, liệt kê rõ cả hai
        let two_phys = vec![
            iface(
                "Wi-Fi",
                "Intel Wi-Fi 6E",
                [192, 168, 1, 55],
                true,
                NetworkCategory::Private,
            ),
            iface(
                "Ethernet",
                "Realtek PCIe GbE",
                [192, 168, 2, 10],
                true,
                NetworkCategory::Private,
            ),
        ];
        let ambig = select_private_lan_ipv4(&two_phys).unwrap_err();
        assert!(matches!(ambig, LanBindError::AmbiguousPrivateInterfaces(_)));
        assert!(ambig.to_string().contains("192.168.1.55"));
        assert!(ambig.to_string().contains("192.168.2.10"));
    }

    #[test]
    fn resolve_cup_bind_addr_rejects_unspecified_and_public_in_private_only_mode() {
        let provider = MockNetProvider(vec![
            iface(
                "Wi-Fi",
                "Intel Wi-Fi",
                [192, 168, 1, 10],
                true,
                NetworkCategory::Public,
            ),
            iface(
                "Ethernet",
                "Realtek GbE",
                [192, 168, 1, 42],
                true,
                NetworkCategory::Private,
            ),
        ]);

        // Mặc định -> loopback
        assert_eq!(
            resolve_cup_bind_addr(None, &provider, true).unwrap(),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), DEFAULT_PORT)
        );

        // `lan` và `lan:19443` -> chọn đúng IP Private
        assert_eq!(
            resolve_cup_bind_addr(Some("lan"), &provider, true).unwrap(),
            "192.168.1.42:9443".parse::<SocketAddr>().unwrap()
        );
        assert_eq!(
            resolve_cup_bind_addr(Some("LAN:19443"), &provider, true).unwrap(),
            "192.168.1.42:19443".parse::<SocketAddr>().unwrap()
        );
        assert!(matches!(
            resolve_cup_bind_addr(Some("lan:0"), &provider, true),
            Err(LanBindError::InvalidPort(_))
        ));

        // 0.0.0.0 và [::] bị từ chối ở chế độ Private-only
        assert!(matches!(
            resolve_cup_bind_addr(Some("0.0.0.0:9443"), &provider, true),
            Err(LanBindError::UnspecifiedRejected(_))
        ));
        assert!(matches!(
            resolve_cup_bind_addr(Some("[::]:9443"), &provider, true),
            Err(LanBindError::UnspecifiedRejected(_))
        ));

        // IP thuộc card Public bị từ chối; IP thuộc card Private được chấp nhận
        assert!(matches!(
            resolve_cup_bind_addr(Some("192.168.1.10:9443"), &provider, true),
            Err(LanBindError::InterfaceNotPrivate {
                category: NetworkCategory::Public,
                ..
            })
        ));
        assert_eq!(
            resolve_cup_bind_addr(Some("192.168.1.42:9443"), &provider, true).unwrap(),
            "192.168.1.42:9443".parse::<SocketAddr>().unwrap()
        );

        // Chế độ non-Windows (`private_only=false`) giữ explicit, nhưng báo rõ với `lan`
        assert_eq!(
            resolve_cup_bind_addr(Some("0.0.0.0:9443"), &provider, false).unwrap(),
            "0.0.0.0:9443".parse::<SocketAddr>().unwrap()
        );
        assert!(matches!(
            resolve_cup_bind_addr(Some("lan"), &provider, false),
            Err(LanBindError::LanAutoDiscoveryUnsupported { .. })
        ));
    }

    #[test]
    fn guid_normalization_and_formatting_match_windows_conventions() {
        assert_eq!(
            normalize_adapter_guid("{DCB00C01-570F-4A9B-8D69-199FDBA5723B}"),
            "dcb00c01-570f-4a9b-8d69-199fdba5723b"
        );
        assert_eq!(
            format_guid_lowercase(
                0xdcb00c01,
                0x570f,
                0x4a9b,
                [0x8d, 0x69, 0x19, 0x9f, 0xdb, 0xa5, 0x72, 0x3b]
            ),
            "dcb00c01-570f-4a9b-8d69-199fdba5723b"
        );
    }
}
