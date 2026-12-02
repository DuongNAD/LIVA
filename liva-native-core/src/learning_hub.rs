//! Lyra đọc Sirius (hạn chót) và Vega (thẻ cần ôn) rồi đưa vào sổ báo cáo.
//!
//! Chỉ gọi **công cụ chỉ đọc** của hai MCP server stdio thuộc hệ Constellation:
//! `sirius_deadlines`, `sirius_today` và `vega_due`, qua [`crate::mcp::client`] (tên server lấy
//! từ cấu hình MCP sẵn có). Kết quả thô KHÔNG bao giờ đi tiếp tới LLM: lõi rút
//! thành số đếm cùng tối đa [`MAX_ITEMS`] mục đầu rồi ghi vào sổ báo cáo.
//!
//! ## Dạng kết quả (đọc từ mã nguồn hai server)
//!
//! Qua MCP cả hai tool chỉ trả **văn bản** (`text(...)`), không có JSON: bản
//! `--json` chỉ có ở CLI của Sirius. Nên module này phân tích văn bản theo dạng
//! cố định mà server in ra (`renderDeadlines` của Sirius; `summary` và các dòng
//! `Queue items` của Vega). Server đổi định dạng thì bộ phân tích trả lỗi
//! "không nhận ra" (log `warn`), không đoán bừa.
//!
//! Báo cáo `learning_morning` (mỗi ngày đúng một, mức `info`) gộp kế hoạch hôm
//! nay (`sirius_today`), số thẻ cần ôn và số hạn chót gấp; `learning_daily` và
//! `learning_deadline` vẫn giữ nguyên.
//!
//! ## Cấu hình (biến môi trường)
//!
//! | Biến | Ý nghĩa |
//! |---|---|
//! | `SIRIUS_HUB` | thư mục hub truyền cho tham số `hub` của `sirius_deadlines`; không đặt thì bỏ nguồn Sirius |
//! | `VEGA_HUB` | như trên cho `vega_due` |
//! | `LIVA_SIRIUS_MCP_SERVER` | tên server Sirius trong cấu hình MCP (mặc định `sirius`) |
//! | `LIVA_VEGA_MCP_SERVER` | tên server Vega trong cấu hình MCP (mặc định `vega`) |
//!
//! Không đặt cả hai hub thì tính năng tắt (log `info`).
//!
//! ## Quyền riêng tư
//!
//! Dữ liệu hub là dữ liệu cá nhân (hợp đồng `personal-data`): nội dung chi tiết
//! chỉ nằm trong `body` (mã hoá bởi [`crate::reports::record`]); tiêu đề chung
//! chung vì có thể bị đẩy qua Telegram; log không in nội dung việc/thẻ.

use crate::AppState;
use crate::mcp::client::global_registry;
use crate::mcp::protocol::CallToolRequest;
use crate::reports::{PushConfig, PushTarget, ReportLevel};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

/// Công cụ Sirius được phép gọi (chỉ đọc).
pub const TOOL_SIRIUS_DEADLINES: &str = "sirius_deadlines";
/// Công cụ Vega được phép gọi (chỉ đọc).
pub const TOOL_VEGA_DUE: &str = "vega_due";
/// Công cụ Sirius dựng "hôm nay" (chỉ đọc).
pub const TOOL_SIRIUS_TODAY: &str = "sirius_today";
/// Danh sách trắng: mọi lời gọi đi qua [`call_read_only`] và bị chặn nếu ngoài đây.
pub const READ_ONLY_TOOLS: [&str; 3] = [TOOL_SIRIUS_DEADLINES, TOOL_SIRIUS_TODAY, TOOL_VEGA_DUE];

/// Trần ký tự của thân báo cáo `learning_morning`. Là chốt an toàn, không phải
/// mức thường gặp: thân đầy nhất ước lượng (chưa đo) khoảng 350 ký tự — dòng kế
/// hoạch (~30), [`MAX_ITEMS`] mục × (`- ` + [`MAX_ITEM_CHARS`] + xuống dòng) = 189,
/// dòng phút học (~30), dòng thẻ (~65), dòng hạn chót (~25). Đặt 600 để chừa chỗ
/// cho chữ có dấu dài hơn dự tính và dòng "không có dữ liệu"; vượt thì cắt ở
/// ranh giới ký tự (test ép nhánh này bằng `TodayDigest` dựng tay).
pub const MAX_MORNING_CHARS: usize = 600;

/// Số mục đầu tối đa đưa vào nội dung báo cáo.
pub const MAX_ITEMS: usize = 3;
/// Độ dài tối đa một mục, tính theo KÝ TỰ.
pub const MAX_ITEM_CHARS: usize = 60;
/// `limit` truyền cho `vega_due` (số đếm trong dòng tóm tắt không bị `limit` cắt).
pub const VEGA_LIMIT: u32 = 3;
/// Trần thời gian cho một lời gọi tool (gồm cả lúc nối server).
pub const CALL_TIMEOUT: Duration = Duration::from_secs(20);

const DEFAULT_SIRIUS_SERVER: &str = "sirius";
const DEFAULT_VEGA_SERVER: &str = "vega";

const KIND_DEADLINE: &str = "learning_deadline";
const KIND_DAILY: &str = "learning_daily";
const KIND_MORNING: &str = "learning_morning";
const SOURCE_PREFIX: &str = "learning_hub";

/// Một lần làm mới tại một thời điểm (chạy nền sau khởi động hoặc lệnh dashboard)
/// không được chồng nhau: kiểm trùng rồi ghi phải tuần tự.
static REFRESH_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

// ── Cấu hình ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearningHubConfig {
    pub sirius_hub: Option<String>,
    pub vega_hub: Option<String>,
    pub sirius_server: String,
    pub vega_server: String,
}

impl LearningHubConfig {
    /// Dựng từ giá trị thô (thuần, để test được). Giá trị rỗng coi như không đặt.
    pub fn from_values(
        sirius_hub: Option<&str>,
        vega_hub: Option<&str>,
        sirius_server: Option<&str>,
        vega_server: Option<&str>,
    ) -> Self {
        let clean = |v: Option<&str>| {
            v.map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        Self {
            sirius_hub: clean(sirius_hub),
            vega_hub: clean(vega_hub),
            sirius_server: clean(sirius_server).unwrap_or_else(|| DEFAULT_SIRIUS_SERVER.into()),
            vega_server: clean(vega_server).unwrap_or_else(|| DEFAULT_VEGA_SERVER.into()),
        }
    }

    pub fn from_env() -> Self {
        let get = |k: &str| std::env::var(k).ok();
        Self::from_values(
            get("SIRIUS_HUB").as_deref(),
            get("VEGA_HUB").as_deref(),
            get("LIVA_SIRIUS_MCP_SERVER").as_deref(),
            get("LIVA_VEGA_MCP_SERVER").as_deref(),
        )
    }

    /// Có ít nhất một nguồn để đọc.
    pub fn enabled(&self) -> bool {
        self.sirius_hub.is_some() || self.vega_hub.is_some()
    }
}

// ── Phân tích văn bản ──────────────────────────────────────────────────────

/// Rút gọn của `sirius_deadlines`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeadlineDigest {
    pub overdue: usize,
    /// Dưới 24 giờ.
    pub urgent: usize,
    /// Tối đa [`MAX_ITEMS`] mục đầu (quá hạn trước, rồi dưới 24 giờ), đã cắt ngắn.
    pub items: Vec<String>,
}

impl DeadlineDigest {
    /// Số hạn chót gấp: quá hạn cộng dưới 24 giờ.
    pub fn pressing(&self) -> usize {
        self.overdue + self.urgent
    }
}

/// Rút gọn của `vega_due`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DueDigest {
    pub overdue: usize,
    pub due_today: usize,
    pub new_cards: usize,
    /// Tối đa [`MAX_ITEMS`] thẻ đầu hàng đợi, đã cắt ngắn.
    pub items: Vec<String>,
}

impl DueDigest {
    /// Thẻ cần ôn hôm nay: quá hạn cộng đến hạn hôm nay (thẻ mới tính riêng).
    pub fn to_review(&self) -> usize {
        self.overdue + self.due_today
    }
}

/// Rút gọn của `sirius_today`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TodayDigest {
    /// Số buổi (chính + phụ) trong tuần mẫu hôm nay.
    pub plan_count: usize,
    /// Tối đa [`MAX_ITEMS`] buổi đầu, đã cắt ngắn.
    pub items: Vec<String>,
    /// Số phút đã học hôm nay (0 nếu chưa có phiên nào), nếu văn bản có.
    pub studied_minutes: Option<usize>,
    /// Mức tối thiểu hằng ngày (phút), nếu văn bản có.
    pub minimum_minutes: Option<usize>,
}

/// Cắt một mục theo KÝ TỰ (ranh giới UTF-8), thêm `…` nếu bị cắt; ký tự điều
/// khiển đổi thành khoảng trắng.
pub fn truncate_item(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.chars().count() <= MAX_ITEM_CHARS {
        return cleaned.to_string();
    }
    let mut out: String = cleaned.chars().take(MAX_ITEM_CHARS - 1).collect();
    out.push('…');
    out
}

/// Số nguyên không dấu đầu tiên trong chuỗi.
fn first_uint(s: &str) -> Option<usize> {
    let start = s.find(|c: char| c.is_ascii_digit())?;
    let digits: String = s[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// Nhãn của một dòng mục Sirius: `- [P1] nhãn (file:dòng)...` → `nhãn`.
/// Nhãn có thể tự chứa ngoặc, nên cắt ở cặp ngoặc đầu tiên có dạng `(…:số)`.
fn deadline_row_label(row: &str) -> Option<String> {
    let rest = row.strip_prefix("- [P")?;
    let rest = &rest[rest.find("] ")? + 2..];
    let mut from = 0;
    while let Some(rel) = rest[from..].find(" (") {
        let open = from + rel;
        if let Some(close_rel) = rest[open + 2..].find(')') {
            let inner = &rest[open + 2..open + 2 + close_rel];
            if let Some((file, line)) = inner.rsplit_once(':')
                && !file.is_empty()
                && !line.is_empty()
                && line.chars().all(|c| c.is_ascii_digit())
            {
                return Some(truncate_item(&rest[..open]));
            }
        }
        from = open + 2;
    }
    Some(truncate_item(rest))
}

/// Phân tích văn bản của `sirius_deadlines`.
///
/// Lỗi nếu không thấy tiêu đề mục "Quá hạn" lẫn "Khẩn cấp" (định dạng lạ).
pub fn parse_sirius_deadlines(text: &str) -> Result<DeadlineDigest, String> {
    #[derive(PartialEq, Clone, Copy)]
    enum Section {
        Overdue,
        Urgent,
        Other,
    }
    let mut section = Section::Other;
    let (mut overdue, mut urgent) = (None, None);
    let mut overdue_items = Vec::new();
    let mut urgent_items = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        if line.starts_with("## ") {
            if let Some(rest) = line.strip_prefix("## Quá hạn:") {
                section = Section::Overdue;
                overdue = first_uint(rest);
            } else if let Some(rest) = line.strip_prefix("## Khẩn cấp, dưới 24 giờ:") {
                section = Section::Urgent;
                urgent = first_uint(rest);
            } else {
                section = Section::Other;
            }
            continue;
        }
        if line.starts_with("- [P") {
            let target = match section {
                Section::Overdue => &mut overdue_items,
                Section::Urgent => &mut urgent_items,
                Section::Other => continue,
            };
            if let Some(label) = deadline_row_label(line) {
                target.push(label);
            }
        }
    }
    if overdue.is_none() && urgent.is_none() {
        return Err("không nhận ra định dạng kết quả sirius_deadlines".into());
    }
    let items = overdue_items
        .into_iter()
        .chain(urgent_items)
        .take(MAX_ITEMS)
        .collect();
    Ok(DeadlineDigest {
        overdue: overdue.unwrap_or(0),
        urgent: urgent.unwrap_or(0),
        items,
    })
}

/// Phân tích văn bản của `vega_due`: dòng
/// `- Total in queue: N (A overdue, B due today, C new)` và các dòng
/// `i. [id] [Trạng thái] mặt trước (Hook: …)` dưới `Queue items (N):`.
pub fn parse_vega_due(text: &str) -> Result<DueDigest, String> {
    let mut digest = DueDigest::default();
    let (mut seen_overdue, mut seen_due) = (false, false);
    let mut in_queue = false;
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("- Total in queue:") {
            let Some((_, counts)) = rest.split_once('(') else {
                continue;
            };
            for part in counts.trim_end_matches(')').split(',') {
                let Some(n) = first_uint(part) else { continue };
                if part.contains("overdue") {
                    digest.overdue = n;
                    seen_overdue = true;
                } else if part.contains("due today") {
                    digest.due_today = n;
                    seen_due = true;
                } else if part.contains("new") {
                    digest.new_cards = n;
                }
            }
            continue;
        }
        if line.starts_with("Queue items") {
            in_queue = true;
            continue;
        }
        if in_queue && digest.items.len() < MAX_ITEMS {
            if let Some(front) = vega_queue_front(line) {
                digest.items.push(front);
            }
        }
    }
    if !seen_overdue || !seen_due {
        return Err("không nhận ra định dạng kết quả vega_due".into());
    }
    Ok(digest)
}

/// Phân tích văn bản của `sirius_today` (`runToday` trong `today.ts`).
///
/// Chỉ đọc ba phần ổn định: dòng `# Hôm nay (…)`, các dòng `- Chính:`/`- Phụ:`
/// dưới `## Lịch theo tuần mẫu`, và `- Tổng:` / `- Mức tối thiểu hằng ngày:`
/// dưới `## Hôm nay đã học`. Lỗi nếu không thấy dòng `# Hôm nay`.
pub fn parse_sirius_today(text: &str) -> Result<TodayDigest, String> {
    #[derive(PartialEq, Clone, Copy)]
    enum Section {
        Template,
        Learned,
        Other,
    }
    let mut seen_header = false;
    let mut section = Section::Other;
    let mut digest = TodayDigest::default();
    for line in text.lines() {
        let line = line.trim_end();
        if line.starts_with("# Hôm nay") {
            seen_header = true;
            continue;
        }
        if !seen_header {
            continue;
        }
        if line.starts_with("## ") {
            section = if line.starts_with("## Lịch theo tuần mẫu") {
                Section::Template
            } else if line.starts_with("## Hôm nay đã học") {
                Section::Learned
            } else {
                Section::Other
            };
            continue;
        }
        match section {
            Section::Template => {
                let rest = line
                    .strip_prefix("- Chính: ")
                    .or_else(|| line.strip_prefix("- Phụ: "));
                if let Some(rest) = rest {
                    let name = rest.split(" (mẫu:").next().unwrap_or(rest);
                    // Buổi "Nghỉ" không phải việc cần làm: không đếm.
                    if name.trim().starts_with("Nghỉ") {
                        continue;
                    }
                    digest.plan_count += 1;
                    if digest.items.len() < MAX_ITEMS {
                        digest.items.push(truncate_item(name));
                    }
                }
            }
            Section::Learned => {
                if let Some(rest) = line.strip_prefix("- Tổng:") {
                    digest.studied_minutes = first_uint(rest);
                } else if line.starts_with("Chưa có phiên nào") {
                    digest.studied_minutes = Some(0);
                } else if let Some(rest) = line.strip_prefix("- Mức tối thiểu hằng ngày:")
                {
                    digest.minimum_minutes = first_uint(rest);
                }
            }
            Section::Other => {}
        }
    }
    if !seen_header {
        return Err("không nhận ra định dạng kết quả sirius_today".into());
    }
    Ok(digest)
}

/// `3. [c_1] [Review] Mặt trước (Hook: gợi nhớ)` → `Mặt trước`.
fn vega_queue_front(line: &str) -> Option<String> {
    let (num, rest) = line.split_once(". ")?;
    if num.is_empty() || !num.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut rest = rest;
    for _ in 0..2 {
        rest = rest.strip_prefix('[')?;
        rest = &rest[rest.find(']')? + 1..];
        rest = rest.trim_start();
    }
    let front = rest.split(" (Hook:").next().unwrap_or(rest);
    Some(truncate_item(front))
}

// ── Kế hoạch báo cáo ───────────────────────────────────────────────────────

/// Một báo cáo dự kiến ghi (chưa chạm DB).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedReport {
    pub kind: &'static str,
    pub level: ReportLevel,
    /// Chung chung: có thể bị đẩy qua Telegram.
    pub title: String,
    /// Nội dung chi tiết (cá nhân); mã hoá lúc lưu.
    pub body: String,
    /// `true`: khoá chống trùng chỉ theo loại + ngày (đúng một báo cáo mỗi ngày,
    /// dù nội dung đổi). `false`: khoá còn băm cả nội dung.
    pub once_per_day: bool,
}

/// Báo cáo tóm tắt buổi sáng (hàm thuần): kế hoạch hôm nay + 3 mục đầu, số thẻ
/// cần ôn, số hạn chót gấp. Buổi "Dự phòng" tính là một mục kế hoạch, buổi
/// "Nghỉ" thì không. Nguồn thiếu (`None`) thì ghi rõ "không có dữ liệu"
/// thay vì bỏ im. `None` nếu cả ba nguồn đều thiếu. Thân bị chặn bởi
/// [`MAX_MORNING_CHARS`]; tiêu đề chung chung (có thể bị đẩy Telegram).
pub fn plan_morning(
    today: Option<&TodayDigest>,
    deadlines: Option<&DeadlineDigest>,
    due: Option<&DueDigest>,
) -> Option<PlannedReport> {
    if today.is_none() && deadlines.is_none() && due.is_none() {
        return None;
    }
    const MISSING: &str = "không có dữ liệu (nguồn lỗi hoặc chưa cấu hình)";
    let mut body = String::new();
    match today {
        Some(t) => {
            if t.plan_count == 0 {
                body.push_str("Kế hoạch hôm nay: không có mục nào (chưa có tuần mẫu, ngoài các giai đoạn, hoặc ngày nghỉ)\n");
            } else {
                body.push_str(&format!("Kế hoạch hôm nay: {} mục\n", t.plan_count));
            }
            for it in &t.items {
                body.push_str(&format!("- {it}\n"));
            }
            match (t.studied_minutes, t.minimum_minutes) {
                (Some(s), Some(m)) => body.push_str(&format!("Đã học: {s}/{m} phút\n")),
                (Some(s), None) => body.push_str(&format!("Đã học: {s} phút\n")),
                (None, Some(m)) => body.push_str(&format!("Mức tối thiểu: {m} phút\n")),
                (None, None) => {}
            }
        }
        None => body.push_str(&format!("Kế hoạch hôm nay: {MISSING}\n")),
    }
    match due {
        Some(v) => body.push_str(&format!(
            "Thẻ cần ôn: {} (quá hạn {}, đến hạn hôm nay {})\n",
            v.to_review(),
            v.overdue,
            v.due_today
        )),
        None => body.push_str(&format!("Thẻ cần ôn: {MISSING}\n")),
    }
    match deadlines {
        Some(d) => body.push_str(&format!("Hạn chót gấp: {}\n", d.pressing())),
        None => body.push_str(&format!("Hạn chót gấp: {MISSING}\n")),
    }
    if body.chars().count() > MAX_MORNING_CHARS {
        body = body.chars().take(MAX_MORNING_CHARS - 1).collect();
        body.push('…');
    }
    Some(PlannedReport {
        kind: KIND_MORNING,
        level: ReportLevel::Info,
        title: "Tóm tắt buổi sáng".into(),
        body,
        once_per_day: true,
    })
}

/// Quy tắc mức báo cáo (hàm thuần):
/// - quá hạn hoặc dưới 24 giờ → `urgent`, tiêu đề "Có N hạn chót gấp";
/// - có thẻ cần ôn → `info`, tiêu đề "Hôm nay có N thẻ cần ôn";
/// - không có gì thì không ghi.
///
/// Nội dung không chứa số đo thay đổi theo giờ (đếm ngược), để hai lần chạy
/// cùng dữ liệu cho cùng một nội dung và chống trùng được.
pub fn plan_reports(
    deadlines: Option<&DeadlineDigest>,
    due: Option<&DueDigest>,
) -> Vec<PlannedReport> {
    let mut out = Vec::new();
    if let Some(d) = deadlines.filter(|d| d.pressing() > 0) {
        let mut body = format!("Quá hạn: {}\nDưới 24 giờ: {}\n", d.overdue, d.urgent);
        if !d.items.is_empty() {
            body.push_str("Mục đầu:\n");
            for it in &d.items {
                body.push_str("- ");
                body.push_str(it);
                body.push('\n');
            }
        }
        out.push(PlannedReport {
            kind: KIND_DEADLINE,
            level: ReportLevel::Urgent,
            title: format!("Có {} hạn chót gấp", d.pressing()),
            body,
            once_per_day: false,
        });
    }
    if let Some(v) = due.filter(|v| v.to_review() > 0) {
        let mut body = format!(
            "Thẻ quá hạn: {}\nThẻ đến hạn hôm nay: {}\nThẻ mới: {}\n",
            v.overdue, v.due_today, v.new_cards
        );
        if !v.items.is_empty() {
            body.push_str("Đầu hàng đợi:\n");
            for it in &v.items {
                body.push_str("- ");
                body.push_str(it);
                body.push('\n');
            }
        }
        out.push(PlannedReport {
            kind: KIND_DAILY,
            level: ReportLevel::Info,
            title: format!("Hôm nay có {} thẻ cần ôn", v.to_review()),
            body,
            once_per_day: false,
        });
    }
    out
}

/// Khoá chống trùng đặt trong cột `source`: `learning_hub:<loại>:<ngày>:<băm>`.
/// Băm SHA-256 (16 hex đầu) của loại + nội dung; cùng nội dung cùng ngày → cùng khoá.
pub fn dedup_source(kind: &str, day: &str, body: &str) -> String {
    let mut h = Sha256::new();
    h.update(kind.as_bytes());
    h.update([0]);
    h.update(body.as_bytes());
    let digest = hex::encode(h.finalize());
    format!("{SOURCE_PREFIX}:{kind}:{day}:{}", &digest[..16])
}

// ── Gọi tool chỉ đọc ───────────────────────────────────────────────────────

/// Gọi một tool qua `caller`, chỉ khi nó nằm trong [`READ_ONLY_TOOLS`].
async fn call_read_only<C, Fut>(
    caller: &C,
    server: &str,
    tool: &str,
    args: Value,
) -> Result<String, String>
where
    C: Fn(String, String, Value) -> Fut,
    Fut: Future<Output = Result<String, String>>,
{
    if !READ_ONLY_TOOLS.contains(&tool) {
        return Err(format!("tool '{tool}' không nằm trong danh sách chỉ đọc"));
    }
    caller(server.to_string(), tool.to_string(), args).await
}

/// Caller thật: MCP client dùng chung của lõi, có trần thời gian. Lỗi do tool
/// báo không kèm nội dung (có thể chứa đường dẫn/dữ liệu cá nhân).
pub async fn registry_caller(server: String, tool: String, args: Value) -> Result<String, String> {
    let registry = global_registry();
    let call = registry.call_tool(
        &server,
        CallToolRequest {
            name: tool,
            arguments: args,
        },
    );
    let res = tokio::time::timeout(CALL_TIMEOUT, call)
        .await
        .map_err(|_| format!("quá {} giây", CALL_TIMEOUT.as_secs()))??;
    if res.is_error {
        return Err("công cụ trả về lỗi".into());
    }
    let text: Vec<String> = res
        .content
        .into_iter()
        .filter_map(|c| match c {
            crate::mcp::protocol::ToolContent::Text { text } => Some(text),
            _ => None,
        })
        .collect();
    Ok(text.join("\n"))
}

// ── Làm mới ────────────────────────────────────────────────────────────────

/// Kết quả một lần làm mới (không chứa nội dung cá nhân).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefreshOutcome {
    pub enabled: bool,
    /// Số báo cáo mới ghi.
    pub recorded: usize,
    /// Số báo cáo bỏ qua vì đã ghi cùng nội dung trong ngày.
    pub duplicates: usize,
    /// Lỗi theo nguồn, dạng `sirius: lý do` (không chứa nội dung hub).
    pub errors: Vec<String>,
}

impl RefreshOutcome {
    pub fn to_json(&self) -> Value {
        json!({
            "enabled": self.enabled,
            "recorded": self.recorded,
            "duplicates": self.duplicates,
            "errors": self.errors,
        })
    }
}

/// Làm mới bằng cấu hình môi trường và MCP client thật.
pub async fn refresh(state: &Arc<AppState>) -> RefreshOutcome {
    refresh_with(
        state,
        &LearningHubConfig::from_env(),
        &registry_caller,
        PushConfig::from_env(),
        PushTarget::from_env(),
    )
    .await
}

/// Làm mới với mọi thứ do người gọi đưa vào (test không cần node/mạng).
///
/// Không panic và không trả lỗi: server thiếu / lỗi / quá giờ → log `warn`,
/// ghi vào `errors`, nguồn còn lại vẫn chạy.
pub async fn refresh_with<C, Fut>(
    state: &Arc<AppState>,
    cfg: &LearningHubConfig,
    caller: &C,
    push_cfg: PushConfig,
    target: PushTarget,
) -> RefreshOutcome
where
    C: Fn(String, String, Value) -> Fut,
    Fut: Future<Output = Result<String, String>>,
{
    let mut outcome = RefreshOutcome::default();
    if !cfg.enabled() {
        tracing::info!("learning_hub tắt: chưa đặt SIRIUS_HUB hoặc VEGA_HUB");
        return outcome;
    }
    outcome.enabled = true;
    let _guard = REFRESH_LOCK.lock().await;

    let mut deadlines = None;
    if let Some(hub) = &cfg.sirius_hub {
        let res = call_read_only(
            caller,
            &cfg.sirius_server,
            TOOL_SIRIUS_DEADLINES,
            json!({ "hub": hub }),
        )
        .await
        .and_then(|t| parse_sirius_deadlines(&t));
        match res {
            Ok(d) => deadlines = Some(d),
            Err(e) => note_error(&mut outcome, "sirius", &e),
        }
    }
    // Lỗi của sirius_today không chặn hai nguồn còn lại (chỉ ghi vào `errors`).
    let mut today = None;
    if let Some(hub) = &cfg.sirius_hub {
        let res = call_read_only(
            caller,
            &cfg.sirius_server,
            TOOL_SIRIUS_TODAY,
            json!({ "hub": hub }),
        )
        .await
        .and_then(|t| parse_sirius_today(&t));
        match res {
            Ok(d) => today = Some(d),
            Err(e) => note_error(&mut outcome, "sirius_today", &e),
        }
    }
    let mut due = None;
    if let Some(hub) = &cfg.vega_hub {
        let res = call_read_only(
            caller,
            &cfg.vega_server,
            TOOL_VEGA_DUE,
            json!({ "hub": hub, "limit": VEGA_LIMIT }),
        )
        .await
        .and_then(|t| parse_vega_due(&t));
        match res {
            Ok(d) => due = Some(d),
            Err(e) => note_error(&mut outcome, "vega", &e),
        }
    }

    let mut plans = plan_reports(deadlines.as_ref(), due.as_ref());
    plans.extend(plan_morning(
        today.as_ref(),
        deadlines.as_ref(),
        due.as_ref(),
    ));
    for plan in plans {
        match record_once(state, &plan, push_cfg, target.clone()).await {
            Ok(true) => outcome.recorded += 1,
            Ok(false) => outcome.duplicates += 1,
            Err(e) => note_error(&mut outcome, "bao_cao", &e),
        }
    }
    outcome
}

fn note_error(outcome: &mut RefreshOutcome, source: &str, reason: &str) {
    tracing::warn!("learning_hub: nguồn {source} lỗi: {reason}");
    outcome.errors.push(format!("{source}: {reason}"));
}

/// Ghi báo cáo nếu hôm nay chưa có báo cáo cùng nội dung. `Ok(true)` = đã ghi.
async fn record_once(
    state: &Arc<AppState>,
    plan: &PlannedReport,
    push_cfg: PushConfig,
    target: PushTarget,
) -> Result<bool, String> {
    let kind = plan.kind;
    // Báo cáo mỗi ngày một lần: khoá không băm nội dung, áp cả cho báo cáo thiếu
    // nguồn (báo cáo đầu tiên của ngày thắng, các lần sau không ghi thêm).
    let body = if plan.once_per_day {
        String::new()
    } else {
        plan.body.clone()
    };
    let (source, exists) = state
        .db
        .writer_actor
        .execute(move |conn| {
            let day: String = conn
                .query_row("SELECT date('now','localtime')", [], |r| r.get(0))
                .map_err(|e| format!("Không lấy được ngày: {e}"))?;
            let source = dedup_source(kind, &day, &body);
            let exists: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM lyra_reports WHERE source = ?1)",
                    [&source],
                    |r| r.get(0),
                )
                .map_err(|e| format!("Không kiểm được trùng lặp: {e}"))?;
            Ok((source, exists))
        })
        .await?;
    if exists {
        return Ok(false);
    }
    crate::reports::record_with(
        state,
        plan.kind,
        plan.level,
        &plan.title,
        &plan.body,
        &source,
        push_cfg,
        target,
    )
    .await?;
    Ok(true)
}

/// Chạy một lần lúc khởi động (gọi từ tác vụ nền, không chặn khởi động).
pub async fn run_on_boot(state: Arc<AppState>) {
    let out = refresh(&state).await;
    if out.enabled {
        tracing::info!(
            "learning_hub: ghi {} báo cáo, bỏ qua {} trùng, {} lỗi",
            out.recorded,
            out.duplicates,
            out.errors.len()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cat_muc_theo_ky_tu_utf8() {
        let s = "ă".repeat(100);
        let t = truncate_item(&s);
        assert_eq!(t.chars().count(), MAX_ITEM_CHARS);
        assert!(t.ends_with('…'));
        assert_eq!(truncate_item("ngắn\ngọn"), "ngắn gọn");
    }

    #[test]
    fn nhan_muc_co_ngoac_rieng() {
        let row = "- [P1] Làm bài (phần 2) (ML/TASKS.md:7), quá hạn 5 giờ, id t_1";
        assert_eq!(deadline_row_label(row).as_deref(), Some("Làm bài (phần 2)"));
    }

    #[test]
    fn cau_hinh_rong_thi_tat() {
        let cfg = LearningHubConfig::from_values(Some("  "), None, None, None);
        assert!(!cfg.enabled());
        assert_eq!(cfg.sirius_server, "sirius");
        let cfg = LearningHubConfig::from_values(Some("/hub"), None, Some("sx"), None);
        assert!(cfg.enabled());
        assert_eq!(cfg.sirius_server, "sx");
    }

    #[test]
    fn khoa_chong_trung_on_dinh() {
        let a = dedup_source("k", "2026-11-30", "nội dung");
        assert_eq!(a, dedup_source("k", "2026-11-30", "nội dung"));
        assert_ne!(a, dedup_source("k", "2026-12-01", "nội dung"));
        assert_ne!(a, dedup_source("k", "2026-11-30", "khác"));
    }
}
