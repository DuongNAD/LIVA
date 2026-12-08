//! Hàng rào quyền riêng tư 4 lớp cho U20 (`visual_memory`).
//!
//! - Lớp 1: chặn toàn bộ cửa sổ nhạy cảm (trình quản lý mật khẩu, tiến trình nâng quyền
//!   hoặc không đọc được tên/token [fail-closed], tiến trình chính LIVA, tiêu đề khớp từ khoá
//!   duyệt web ẩn danh / ngân hàng / ví / đăng nhập — lưu ý nhận diện cửa sổ ẩn danh dựa theo
//!   heuristic tiêu đề cửa sổ) **trước** khi duyệt cây UIA.
//! - Lớp 2: bỏ qua mọi node `is_password == true`, `is_offscreen == true`, hoặc control
//!   chỉnh sửa có `name` / `automation_id` chứa từ khoá mật khẩu/OTP/thẻ.
//! - Lớp 3: tẩy bí mật & PII (API key, JWT, PEM, CCCD, SĐT VN, STK ngân hàng, thẻ tín dụng)
//!   bằng [`crate::cognitive::redaction::SecretScrubber::scrub`] cho cả tiêu đề lẫn nội dung.
//! - Lớp 4: chuẩn hoá tên tiến trình cơ sở, cắt trần `max_chars` và tính mã băm BLAKE3 để
//!   khử trùng lặp trước khi chuyển sang tầng mã hoá (`store.rs`).

use super::{DEFAULT_MAX_TEXT_CHARS, RawUiSnapshot, SanitizedObservation, UiElementNode};
use crate::cognitive::redaction::SecretScrubber;
use serde::{Deserialize, Serialize};

/// Tiến trình mặc định bị cấm thu thập tuyệt đối (chữ thường, tên tệp cơ sở).
pub const DEFAULT_BLOCKED_PROCESSES: &[&str] = &[
    "1password.exe",
    "bitwarden.exe",
    "keepass.exe",
    "keepassxc.exe",
    "dashlane.exe",
    "enpass.exe",
    "credentialuibroker.exe",
    "consent.exe",
    "lockapp.exe",
    "logonui.exe",
    "taskmgr.exe",
];

/// Từ khoá tiêu đề cửa sổ mặc định bị cấm thu thập (không phân biệt hoa/thường).
pub const DEFAULT_BLOCKED_TITLE_KEYWORDS: &[&str] = &[
    "inprivate",
    "incognito",
    "ẩn danh",
    "an danh",
    "private browsing",
    "tor browser",
    "sign in",
    "log in",
    "đăng nhập",
    "dang nhap",
    "password",
    "mật khẩu",
    "mat khau",
    "2fa",
    "otp",
    "banking",
    "internet banking",
    "vietcombank",
    "techcombank",
    "mbbank",
    "acb",
    "bidv",
    "tpbank",
    "vpbank",
    "momo",
    "metamask",
    "wallet",
    "seed phrase",
    "recovery phrase",
];

/// Từ khoá trên `name` / `automation_id` khiến giá trị (`value`) của một control UIA bị bỏ qua.
pub const SENSITIVE_NODE_KEYWORDS: &[&str] = &[
    "password",
    "passwd",
    "mật khẩu",
    "mat khau",
    "pin",
    "otp",
    "secret",
    "token",
    "cvv",
    "cvc",
    "card number",
    "seed phrase",
    "recovery",
];

/// Lý do một cửa sổ bị chặn ngay ở lớp 1 trước khi thu thập.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockReason {
    SelfProcess,
    /// Không đọc được tên tiến trình hoặc tên rỗng (fail-closed để không lọt qua blocklist).
    UnknownProcess,
    SensitiveProcess(String),
    SensitiveWindowTitle(String),
}

impl BlockReason {
    /// Mã phân loại an toàn để ghi log / trả lỗi — KHÔNG bao giờ chứa tên tiến trình hay tiêu đề cửa sổ.
    pub fn code(&self) -> &'static str {
        match self {
            Self::SelfProcess => "self_process",
            Self::UnknownProcess => "unknown_process",
            Self::SensitiveProcess(_) => "sensitive_process",
            Self::SensitiveWindowTitle(_) => "sensitive_window_title",
        }
    }
}

/// Lý do một node UIA bị loại ở lớp 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SensitiveNodeReason {
    Password,
    Offscreen,
    SensitiveKeyword,
}

/// Thống kê an toàn (chỉ đếm số lượng và độ dài, không chứa nội dung) sau khi chạy đủ 4 lớp lọc.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyFilterStats {
    pub total_nodes: usize,
    pub filtered_nodes: usize,
    pub password_nodes_skipped: usize,
    pub offscreen_nodes_skipped: usize,
    pub sensitive_keyword_nodes_skipped: usize,
    pub redacted_items: usize,
    pub output_chars: usize,
    pub truncated: bool,
}

/// Kết quả chi tiết kèm thống kê lọc của một lượt chạy đủ 4 lớp quyền riêng tư.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetailedPolicyDecision {
    Blocked(BlockReason),
    Allowed {
        observation: SanitizedObservation,
        stats: PolicyFilterStats,
    },
}

/// Kết quả đánh giá một snapshot UI qua đủ các lớp quyền riêng tư.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyDecision {
    Blocked(BlockReason),
    Allowed(SanitizedObservation),
}

/// Chính sách lọc quyền riêng tư (hỗ trợ danh sách loại trừ bổ sung do người dùng cấu hình).
#[derive(Debug, Clone)]
pub struct PrivacyPolicy {
    pub excluded_apps: Vec<String>,
    pub excluded_title_keywords: Vec<String>,
    pub max_chars: usize,
}

impl Default for PrivacyPolicy {
    fn default() -> Self {
        Self {
            excluded_apps: Vec::new(),
            excluded_title_keywords: Vec::new(),
            max_chars: DEFAULT_MAX_TEXT_CHARS,
        }
    }
}

/// Trích tên tệp cơ sở chữ thường từ tên hoặc đường dẫn tiến trình (hỗ trợ cả `\` và `/`
/// đồng nhất trên Windows, macOS và Linux — không lệ thuộc `std::path::Path`).
pub fn normalize_process_basename(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches(['\\', '/']).trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let base = trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed).trim();
    base.to_ascii_lowercase()
}

fn contains_keyword_ci(haystack_lower: &str, keyword: &str) -> bool {
    let kw = keyword.trim().to_lowercase();
    if kw.is_empty() {
        return false;
    }
    // Từ khoá ngắn 3 chữ cái (như "otp", "2fa", "acb", "pin", "cvv") so theo ranh giới
    // ký tự chữ/số để tránh chặn oan từ thông thường (vd. "callback", "prototype", "spin").
    if kw.chars().count() <= 3 && kw.chars().all(|c| c.is_ascii_alphanumeric()) {
        return contains_ascii_word(haystack_lower, &kw);
    }
    haystack_lower.contains(&kw)
}

fn contains_ascii_word(haystack_lower: &str, word_lower: &str) -> bool {
    let bytes = haystack_lower.as_bytes();
    let needle = word_lower.as_bytes();
    if needle.is_empty() || needle.len() > bytes.len() {
        return false;
    }
    let mut start = 0usize;
    while let Some(rel) = haystack_lower[start..].find(word_lower) {
        let idx = start + rel;
        let end = idx + needle.len();
        let left_ok = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
        let right_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

/// Phân loại lý do một node UIA bị loại ở lớp 2 (`is_password`, `is_offscreen`, hoặc nhãn nhạy cảm).
pub fn classify_sensitive_node(node: &UiElementNode) -> Option<SensitiveNodeReason> {
    if node.is_password {
        return Some(SensitiveNodeReason::Password);
    }
    if node.is_offscreen {
        return Some(SensitiveNodeReason::Offscreen);
    }
    let name_lower = node.name.to_lowercase();
    let auto_lower = node.automation_id.to_lowercase();
    if SENSITIVE_NODE_KEYWORDS
        .iter()
        .any(|kw| contains_keyword_ci(&name_lower, kw) || contains_keyword_ci(&auto_lower, kw))
    {
        return Some(SensitiveNodeReason::SensitiveKeyword);
    }
    None
}

/// Kiểm tra một node UIA có bị loại ở lớp 2 hay không (`is_password`, `is_offscreen`, hoặc nhãn nhạy cảm).
pub fn is_sensitive_node(node: &UiElementNode) -> bool {
    classify_sensitive_node(node).is_some()
}

impl PrivacyPolicy {
    /// Lớp 1: kiểm tra cửa sổ có được phép duyệt UIA hay không.
    /// Phải được gọi TRƯỚC `IUIAutomation::ElementFromHandle` để cửa sổ nhạy cảm có 0 lần gọi UIA.
    pub fn check_window_allowed(
        &self,
        pid: u32,
        process_name: &str,
        window_title: &str,
        self_pid: u32,
    ) -> Result<String, BlockReason> {
        if self_pid != 0 && pid == self_pid {
            return Err(BlockReason::SelfProcess);
        }
        let proc_base = normalize_process_basename(process_name);
        if proc_base.is_empty() {
            return Err(BlockReason::UnknownProcess);
        }
        if DEFAULT_BLOCKED_PROCESSES.iter().any(|&b| b == proc_base)
            || self
                .excluded_apps
                .iter()
                .any(|e| normalize_process_basename(e) == proc_base)
        {
            return Err(BlockReason::SensitiveProcess(proc_base));
        }

        let title_lower = window_title.to_lowercase();
        for &kw in DEFAULT_BLOCKED_TITLE_KEYWORDS {
            if contains_keyword_ci(&title_lower, kw) {
                return Err(BlockReason::SensitiveWindowTitle(kw.to_string()));
            }
        }
        for kw in &self.excluded_title_keywords {
            if contains_keyword_ci(&title_lower, kw) {
                return Err(BlockReason::SensitiveWindowTitle(kw.clone()));
            }
        }

        Ok(proc_base)
    }

    /// Chạy trọn vẹn lớp 1 → lớp 2 → lớp 3 (`SecretScrubber`) → lớp 4 (cắt trần & BLAKE3)
    /// kèm thống kê số mục bị lọc/tẩy (không chứa nội dung thô để ghi log an toàn).
    pub fn evaluate_and_sanitize_with_stats(
        &self,
        snapshot: &RawUiSnapshot,
        self_pid: u32,
    ) -> DetailedPolicyDecision {
        let proc_base = match self.check_window_allowed(
            snapshot.pid,
            &snapshot.process_name,
            &snapshot.window_title,
            self_pid,
        ) {
            Ok(p) => p,
            Err(reason) => return DetailedPolicyDecision::Blocked(reason),
        };

        let mut stats = PolicyFilterStats {
            total_nodes: snapshot.nodes.len(),
            ..PolicyFilterStats::default()
        };

        let raw_title_trimmed = snapshot.window_title.trim();
        let scrubbed_title_raw = SecretScrubber::scrub(raw_title_trimmed);
        if scrubbed_title_raw != raw_title_trimmed {
            stats.redacted_items += 1;
        }
        let scrubbed_title = truncate_chars(scrubbed_title_raw.trim(), 256);

        let mut parts: Vec<String> = Vec::new();
        let mut total_chars = 0usize;
        let max_chars = self.max_chars.max(64);
        let mut truncated = false;

        for node in &snapshot.nodes {
            if let Some(reason) = classify_sensitive_node(node) {
                stats.filtered_nodes += 1;
                match reason {
                    SensitiveNodeReason::Password => stats.password_nodes_skipped += 1,
                    SensitiveNodeReason::Offscreen => stats.offscreen_nodes_skipped += 1,
                    SensitiveNodeReason::SensitiveKeyword => {
                        stats.sensitive_keyword_nodes_skipped += 1;
                    }
                }
                continue;
            }
            for candidate in [Some(node.name.as_str()), node.value.as_deref()]
                .into_iter()
                .flatten()
            {
                let trimmed = candidate.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let clean = SecretScrubber::scrub(trimmed);
                if clean != trimmed {
                    stats.redacted_items += 1;
                }
                let clean_trimmed = clean.trim();
                if clean_trimmed.is_empty() {
                    continue;
                }
                if parts.last().is_some_and(|prev| prev == clean_trimmed) {
                    continue;
                }
                let remaining = max_chars.saturating_sub(total_chars);
                if remaining == 0 {
                    truncated = true;
                    break;
                }
                let clean_len = clean_trimmed.chars().count();
                if clean_len > remaining {
                    truncated = true;
                }
                let chunk = truncate_chars(clean_trimmed, remaining);
                total_chars += chunk.chars().count() + 1;
                parts.push(chunk);
            }
            if total_chars >= max_chars {
                if total_chars > max_chars {
                    truncated = true;
                }
                break;
            }
        }

        let joined = parts.join("\n");
        if joined.chars().count() > max_chars {
            truncated = true;
        }
        let ui_text = truncate_chars(&joined, max_chars);
        stats.output_chars = ui_text.chars().count();
        stats.truncated = truncated;
        let content_hash = compute_content_hash(&proc_base, &scrubbed_title, &ui_text);

        DetailedPolicyDecision::Allowed {
            observation: SanitizedObservation {
                process_name: proc_base,
                window_title: scrubbed_title,
                ui_text,
                content_hash,
            },
            stats,
        }
    }

    /// Chạy trọn vẹn lớp 1 → lớp 2 → lớp 3 (`SecretScrubber`) → lớp 4 (cắt trần & BLAKE3).
    pub fn evaluate_and_sanitize(&self, snapshot: &RawUiSnapshot, self_pid: u32) -> PolicyDecision {
        match self.evaluate_and_sanitize_with_stats(snapshot, self_pid) {
            DetailedPolicyDecision::Blocked(reason) => PolicyDecision::Blocked(reason),
            DetailedPolicyDecision::Allowed { observation, .. } => {
                PolicyDecision::Allowed(observation)
            }
        }
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        s.chars().take(max_chars).collect()
    }
}

/// Băm BLAKE3 (hex 64 ký tự) nội dung đã lọc để khử trùng lặp mà không lưu bản rõ.
pub fn compute_content_hash(process_name: &str, window_title: &str, ui_text: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"liva-u20-obs-v1\0");
    hasher.update(process_name.as_bytes());
    hasher.update(b"\0");
    hasher.update(window_title.as_bytes());
    hasher.update(b"\0");
    hasher.update(ui_text.as_bytes());
    hasher.finalize().to_hex().to_string()
}
