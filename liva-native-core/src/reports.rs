//! Sổ báo cáo riêng của Lyra — kênh VIẾT khi chủ dự án vắng mặt.
//!
//! Báo cáo nằm trong SQLite (`lyra_reports`), xem được trên dashboard qua
//! `reports:list`. Chỉ tin `important`/`urgent` mới đẩy MỘT TIÊU ĐỀ ngắn qua
//! bot Telegram sẵn có; `body` không bao giờ rời máy. Không mở cổng mạng nào:
//! đẩy chỉ là một lời gọi ra tới API Telegram, như bot vẫn làm.
//!
//! ## Cấu hình (biến môi trường)
//!
//! | Biến | Mặc định | Ý nghĩa |
//! |---|---|---|
//! | `LIVA_REPORT_PUSH` | bật | `0` tắt hẳn việc đẩy |
//! | `LIVA_REPORT_QUIET_HOURS` | `22-7` | giờ yên lặng `bắt_đầu-kết_thúc` (giờ địa phương, 0–23); trong khoảng này chỉ `urgent` được đẩy |
//! | `LIVA_REPORT_PUSH_PER_HOUR` | `6` | số tin đẩy tối đa trong 60 phút |
//!
//! Cần thêm `TELEGRAM_BOT_TOKEN` và `TELEGRAM_ALLOWED_IDS` (cùng hai biến bot
//! đang dùng); thiếu một trong hai thì không đẩy, không lỗi.

use crate::AppState;
use crate::db::reports as store;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

// Nguồn báo cáo N28 (Sirius/Vega). Khai báo ở đây vì `lib.rs` nằm ngoài phạm vi
// việc N28; đường dẫn tương đối theo thư mục của file này (`src/`). Khi được
// phép sửa `lib.rs`, đổi thành `pub mod learning_hub;` ở đó và bỏ hai dòng này.
#[path = "learning_hub.rs"]
pub mod learning_hub;

/// Độ dài tối đa của tiêu đề, tính theo KÝ TỰ (không phải byte).
pub const MAX_TITLE_CHARS: usize = 80;
/// Timeout mạng cố định cho mỗi lần gọi Telegram Bot API để không treo giữ suất `pushed_at`.
pub const TELEGRAM_SEND_TIMEOUT: Duration = Duration::from_secs(15);
/// Biến môi trường bật/tắt xuất tóm tắt ngày sang Obsidian Vault (mặc định TẮT theo `QD-N22-PLAN`).
pub const OBSIDIAN_DAILY_ENV: &str = "LIVA_REPORT_OBSIDIAN_DAILY";
/// Thư mục con cố định trong vault Obsidian chứa bản tóm tắt ngày (`<vault>/Lyra_Reports/YYYY-MM-DD.md`).
pub const OBSIDIAN_REPORTS_SUBDIR: &str = "Lyra_Reports";
const DEFAULT_QUIET: (u8, u8) = (22, 7);
const DEFAULT_PER_HOUR: u32 = 6;
const HOUR_MS: i64 = 60 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportLevel {
    Info,
    Important,
    Urgent,
}

impl ReportLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            ReportLevel::Info => "info",
            ReportLevel::Important => "important",
            ReportLevel::Urgent => "urgent",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "info" => Some(ReportLevel::Info),
            "important" => Some(ReportLevel::Important),
            "urgent" => Some(ReportLevel::Urgent),
            _ => None,
        }
    }
}

/// Cấu hình chính sách đẩy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PushConfig {
    pub enabled: bool,
    /// `(bắt_đầu, kết_thúc)`; bắt đầu == kết thúc nghĩa là không có giờ yên lặng.
    pub quiet: (u8, u8),
    pub per_hour: u32,
}

impl Default for PushConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            quiet: DEFAULT_QUIET,
            per_hour: DEFAULT_PER_HOUR,
        }
    }
}

/// Phân tích `22-7`. Trả `None` nếu sai định dạng hoặc giờ ngoài 0–23.
pub fn parse_quiet_hours(s: &str) -> Option<(u8, u8)> {
    let (a, b) = s.trim().split_once('-')?;
    let a: u8 = a.trim().parse().ok()?;
    let b: u8 = b.trim().parse().ok()?;
    (a <= 23 && b <= 23).then_some((a, b))
}

impl PushConfig {
    /// Dựng từ giá trị thô của ba biến môi trường (thuần, để test được).
    pub fn from_values(push: Option<&str>, quiet: Option<&str>, per_hour: Option<&str>) -> Self {
        let mut cfg = Self::default();
        if push.is_some_and(|v| v.trim() == "0") {
            cfg.enabled = false;
        }
        if let Some(raw) = quiet {
            match parse_quiet_hours(raw) {
                Some(q) => cfg.quiet = q,
                None => tracing::warn!(
                    "LIVA_REPORT_QUIET_HOURS='{raw}' sai định dạng (cần dạng 22-7); dùng mặc định"
                ),
            }
        }
        if let Some(raw) = per_hour {
            match raw.trim().parse::<u32>() {
                Ok(n) => cfg.per_hour = n,
                Err(_) => tracing::warn!(
                    "LIVA_REPORT_PUSH_PER_HOUR='{raw}' không phải số nguyên dương; dùng mặc định"
                ),
            }
        }
        cfg
    }

    pub fn from_env() -> Self {
        Self::from_values(
            std::env::var("LIVA_REPORT_PUSH").ok().as_deref(),
            std::env::var("LIVA_REPORT_QUIET_HOURS").ok().as_deref(),
            std::env::var("LIVA_REPORT_PUSH_PER_HOUR").ok().as_deref(),
        )
    }
}

fn in_quiet_hours(hour: u8, (start, end): (u8, u8)) -> bool {
    if start == end {
        false
    } else if start < end {
        hour >= start && hour < end
    } else {
        hour >= start || hour < end
    }
}

/// Chính sách đẩy — hàm thuần.
///
/// - tắt hẳn → không;
/// - `info` → không;
/// - giờ yên lặng → chỉ `urgent`;
/// - đã đẩy đủ `per_hour` trong 60 phút qua → không (áp cho cả `urgent`).
pub fn should_push(
    level: ReportLevel,
    local_hour: u8,
    pushed_last_hour: u32,
    cfg: &PushConfig,
) -> bool {
    if !cfg.enabled || level == ReportLevel::Info {
        return false;
    }
    if level != ReportLevel::Urgent && in_quiet_hours(local_hour, cfg.quiet) {
        return false;
    }
    pushed_last_hour < cfg.per_hour
}

/// Cắt tiêu đề tối đa [`MAX_TITLE_CHARS`] ký tự theo ranh giới ký tự UTF-8;
/// xuống dòng/ký tự điều khiển đổi thành khoảng trắng.
pub fn truncate_title(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    cleaned.trim().chars().take(MAX_TITLE_CHARS).collect()
}

/// Đích đẩy Telegram: token + danh sách chat id (tin riêng: chat id = user id).
#[derive(Debug, Clone, Default)]
pub struct PushTarget {
    pub token: Option<String>,
    pub chat_ids: Vec<i64>,
}

impl PushTarget {
    pub fn from_values(token: Option<&str>, allowed_ids: Option<&str>) -> Self {
        Self {
            token: token
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_string),
            chat_ids: allowed_ids
                .unwrap_or_default()
                .split(',')
                .filter_map(|s| s.trim().parse::<i64>().ok())
                .collect(),
        }
    }

    pub fn from_env() -> Self {
        Self::from_values(
            std::env::var("TELEGRAM_BOT_TOKEN").ok().as_deref(),
            std::env::var("TELEGRAM_ALLOWED_IDS").ok().as_deref(),
        )
    }

    fn usable(&self) -> bool {
        self.token.is_some() && !self.chat_ids.is_empty()
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

/// Ghi một báo cáo rồi xét đẩy (cấu hình đọc từ môi trường). Trả `id`.
pub async fn record(
    state: &Arc<AppState>,
    kind: &str,
    level: ReportLevel,
    title: &str,
    body: &str,
    source: &str,
) -> Result<i64, String> {
    record_with(
        state,
        kind,
        level,
        title,
        body,
        source,
        PushConfig::from_env(),
        PushTarget::from_env(),
    )
    .await
}

/// Như [`record`] nhưng cấu hình và đích đẩy do người gọi đưa vào (test không
/// cần đụng biến môi trường).
#[allow(clippy::too_many_arguments)]
pub async fn record_with(
    state: &Arc<AppState>,
    kind: &str,
    level: ReportLevel,
    title: &str,
    body: &str,
    source: &str,
    cfg: PushConfig,
    target: PushTarget,
) -> Result<i64, String> {
    let title = truncate_title(title);
    let body_cipher = if body.is_empty() {
        None
    } else {
        Some(
            state
                .crypto
                .encrypt(body)
                .map_err(|e| format!("Không mã hóa được nội dung báo cáo: {e}"))?,
        )
    };
    let (kind, source, level_str) = (kind.to_string(), source.to_string(), level.as_str());
    let title_db = title.clone();
    let now = now_ms();
    let want_push = cfg.enabled && target.usable() && level != ReportLevel::Info;

    // Ghi + xét chính sách trong cùng một lần qua writer actor.
    let (id, push) = state
        .db
        .writer_actor
        .execute(move |conn| {
            let id = store::insert(
                conn,
                now,
                &kind,
                level_str,
                &title_db,
                body_cipher.as_deref(),
                &source,
            )
            .map_err(|e| format!("Không ghi được báo cáo: {e}"))?;
            if !want_push {
                return Ok((id, false));
            }
            let hour = store::local_hour(conn).map_err(|e| e.to_string())?;
            let pushed =
                store::count_pushed_since(conn, now - HOUR_MS).map_err(|e| e.to_string())?;
            let push = should_push(level, hour, pushed.max(0) as u32, &cfg);
            if push {
                // Giữ chỗ ngay trong lần ghi này (writer actor tuần tự hoá) để các
                // lần `record` liền sau đếm được tin đang đẩy; gỡ nếu gửi lỗi.
                store::mark_pushed(conn, id, now).map_err(|e| e.to_string())?;
            }
            Ok((id, push))
        })
        .await?;

    if push {
        let db = state.db.clone();
        let text = format!("[Lyra] {title}");
        // Cần runtime tokio; ngoài runtime thì gỡ chỗ giữ (không làm hỏng ghi).
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let result = send_telegram(&target, &text).await;
                if let Err(e) = &result {
                    tracing::warn!("Đẩy báo cáo {id} qua Telegram thất bại: {e}");
                }
                let res = db
                    .writer_actor
                    .execute(move |conn| {
                        match result {
                            Ok(()) => store::mark_pushed(conn, id, now_ms()),
                            Err(_) => store::clear_pushed(conn, id),
                        }
                        .map_err(|e| e.to_string())
                    })
                    .await;
                if let Err(e) = res {
                    tracing::warn!("Không cập nhật pushed_at cho báo cáo {id}: {e}");
                }
            });
        } else {
            let _ = state
                .db
                .writer_actor
                .execute(move |conn| store::clear_pushed(conn, id).map_err(|e| e.to_string()))
                .await;
        }
    }
    Ok(id)
}

/// Gửi tới mọi chat id; thành công nếu ít nhất một nơi nhận được.
/// Mỗi lượt gửi bị chặn cứng bởi [`TELEGRAM_SEND_TIMEOUT`] để tránh treo tác vụ nền.
async fn send_telegram(target: &PushTarget, text: &str) -> Result<(), String> {
    use teloxide::prelude::*;
    let Some(token) = target.token.as_deref() else {
        return Err("thiếu token".into());
    };
    let bot = Bot::new(token);
    let mut last_err = None;
    let mut ok = false;
    for id in &target.chat_ids {
        match tokio::time::timeout(
            TELEGRAM_SEND_TIMEOUT,
            bot.send_message(ChatId(*id), text).send(),
        )
        .await
        {
            Ok(Ok(_)) => ok = true,
            Ok(Err(e)) => last_err = Some(e.to_string()),
            Err(_) => {
                last_err = Some(format!(
                    "quá thời gian {}s khi gọi Telegram API",
                    TELEGRAM_SEND_TIMEOUT.as_secs()
                ))
            }
        }
    }
    if ok {
        Ok(())
    } else {
        Err(last_err.unwrap_or_else(|| "không có chat id".into()))
    }
}

/// Kiểm tra cờ `LIVA_REPORT_OBSIDIAN_DAILY` (mặc định TẮT theo `QD-N22-PLAN`).
pub fn obsidian_daily_enabled_from(raw: Option<&str>) -> bool {
    let Some(v) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")
}

pub fn obsidian_daily_enabled() -> bool {
    obsidian_daily_enabled_from(std::env::var(OBSIDIAN_DAILY_ENV).ok().as_deref())
}

fn is_leap_year(year: u32) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Kiểm định nghiêm ngặt chuỗi ngày `YYYY-MM-DD` (đúng 10 byte ASCII, ngày lịch có thật).
/// Chặn tuyệt đối path traversal (`../`, `/`, `\`, NUL) và ngày ảo (`2026-02-31`).
pub fn validate_iso_date(raw: &str) -> Result<String, String> {
    let b = raw.as_bytes();
    if b.len() != 10 || !raw.is_ascii() || b[4] != b'-' || b[7] != b'-' {
        return Err("Ngày không hợp lệ: bắt buộc đúng định dạng ASCII YYYY-MM-DD".to_string());
    }
    if !b[0..4].iter().all(u8::is_ascii_digit)
        || !b[5..7].iter().all(u8::is_ascii_digit)
        || !b[8..10].iter().all(u8::is_ascii_digit)
    {
        return Err("Ngày không hợp lệ: năm/tháng/ngày phải là chữ số ASCII".to_string());
    }
    let year: u32 = raw[0..4]
        .parse()
        .map_err(|_| "Năm không hợp lệ".to_string())?;
    let month: u32 = raw[5..7]
        .parse()
        .map_err(|_| "Tháng không hợp lệ".to_string())?;
    let day: u32 = raw[8..10]
        .parse()
        .map_err(|_| "Ngày không hợp lệ".to_string())?;
    if !(2000..=2100).contains(&year) || !(1..=12).contains(&month) {
        return Err("Ngày ngoài phạm vi hợp lệ (2000-01-01..2100-12-31)".to_string());
    }
    let max_day = days_in_month(year, month);
    if day == 0 || day > max_day {
        return Err(format!(
            "Ngày lịch không tồn tại: {raw} (tháng {month:02}/{year} chỉ có tối đa {max_day} ngày)"
        ));
    }
    Ok(raw.to_string())
}

fn sanitize_md_cell(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '|' => '/',
            '\r' | '\n' | '\t' => ' ',
            other if other.is_control() => ' ',
            other => other,
        })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Dựng nội dung Markdown tóm tắt ngày (chỉ metadata + tiêu đề, KHÔNG giải mã `body` plaintext).
pub fn render_daily_summary_markdown(date_ymd: &str, rows: &[store::ReportRow]) -> String {
    let mut urgent = 0usize;
    let mut important = 0usize;
    let mut info = 0usize;
    let mut unread = 0usize;
    for r in rows {
        match r.level.as_str() {
            "urgent" => urgent += 1,
            "important" => important += 1,
            _ => info += 1,
        }
        if r.read_at.is_none() {
            unread += 1;
        }
    }

    let mut out = String::new();
    out.push_str("---\n");
    out.push_str(&format!(
        "title: \"Tóm tắt sổ báo cáo Lyra — {date_ymd}\"\n"
    ));
    out.push_str(&format!("date: {date_ymd}\n"));
    out.push_str("generated_by: liva-lyra\n");
    out.push_str("privacy: metadata-only\n");
    out.push_str(&format!("total: {}\n", rows.len()));
    out.push_str(&format!("urgent: {urgent}\n"));
    out.push_str(&format!("important: {important}\n"));
    out.push_str(&format!("info: {info}\n"));
    out.push_str(&format!("unread: {unread}\n"));
    out.push_str("---\n\n");
    out.push_str(&format!("# Tóm tắt sổ báo cáo Lyra ({date_ymd})\n\n"));
    out.push_str(
        "> *Chỉ gồm tiêu đề và phân loại mức; nội dung chi tiết đã mã hoá ở lại trong SQLite của LIVA.*\n\n",
    );
    out.push_str(&format!(
        "- **Tổng số báo cáo:** {} (Khẩn: {urgent} · Quan trọng: {important} · Thông tin: {info} · Chưa đọc: {unread})\n\n",
        rows.len()
    ));
    if rows.is_empty() {
        out.push_str("_Không có báo cáo nào trong ngày này._\n");
        return out;
    }
    out.push_str("| ID | Mức | Loại | Tiêu đề | Nguồn | Trạng thái |\n");
    out.push_str("|---:|---|---|---|---|---|\n");
    for r in rows {
        let state_label = match (r.read_at.is_some(), r.pushed_at.is_some()) {
            (true, true) => "đã đọc, đã đẩy",
            (true, false) => "đã đọc",
            (false, true) => "chưa đọc, đã đẩy",
            (false, false) => "chưa đọc",
        };
        out.push_str(&format!(
            "| {} | `{}` | `{}` | {} | `{}` | {} |\n",
            r.id,
            sanitize_md_cell(&r.level),
            sanitize_md_cell(&r.kind),
            sanitize_md_cell(&r.title),
            sanitize_md_cell(&r.source),
            state_label
        ));
    }
    out
}

/// Kết quả xuất tóm tắt ngày vào vault Obsidian.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DailySummaryExport {
    pub date: String,
    pub count: usize,
    pub written: bool,
    pub path: Option<PathBuf>,
    pub markdown: String,
}

fn ensure_not_symlink(path: &Path, label: &str) -> Result<Option<std::fs::Metadata>, String> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(format!(
                    "Từ chối ghi qua symlink ({label}): {}",
                    path.display()
                ));
            }
            Ok(Some(meta))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("Không đọc được metadata của {label}: {e}")),
    }
}

fn write_file_atomic_replace(dir: &Path, dest: &Path, content: &[u8]) -> Result<(), String> {
    let nonce: u64 = rand::random();
    let pid = std::process::id();
    let tmp = dir.join(format!(".lyra-summary-{pid}-{nonce:016x}.tmp"));
    {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| format!("Không tạo được tệp tạm xuất tóm tắt: {e}"))?;
        if let Err(e) = f.write_all(content).and_then(|()| f.sync_all()) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("Không ghi được nội dung tóm tắt tạm: {e}"));
        }
    }

    #[cfg(unix)]
    {
        if let Err(e) = std::fs::rename(&tmp, dest) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("Không đổi tên nguyên tử tệp tóm tắt: {e}"));
        }
    }

    #[cfg(windows)]
    {
        match std::fs::rename(&tmp, dest) {
            Ok(()) => {}
            Err(_) if dest.exists() => {
                // Trên Windows `std::fs::rename` thất bại khi tệp đích đã tồn tại:
                // hoán đổi qua bản sao dự phòng `.bak` để không mất tệp cũ nếu ghi đè lỗi.
                let bak = dir.join(format!(".lyra-summary-{pid}-{nonce:016x}.bak"));
                if let Err(e) = std::fs::rename(dest, &bak) {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(format!("Không di chuyển bản tóm tắt cũ trên Windows: {e}"));
                }
                if let Err(e) = std::fs::rename(&tmp, dest) {
                    let _ = std::fs::rename(&bak, dest);
                    let _ = std::fs::remove_file(&tmp);
                    return Err(format!(
                        "Không ghi đè nguyên tử tệp tóm tắt trên Windows: {e}"
                    ));
                }
                let _ = std::fs::remove_file(&bak);
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(format!("Không đổi tên tệp tóm tắt: {e}"));
            }
        }
    }

    Ok(())
}

/// Xuất bản tóm tắt ngày dạng Markdown vào `<vault_dir>/Lyra_Reports/<YYYY-MM-DD>.md`.
///
/// - `dry_run = true`: chỉ kiểm ngày + dựng Markdown thuần, **không chạm đĩa** (kể cả khi cờ tắt).
/// - `enabled = false` và `dry_run = false`: từ chối an toàn (fail-closed) theo `QD-N22-PLAN`.
/// - Từ chối mọi ngày sai định dạng / không tồn tại, symlink tại `Lyra_Reports` hoặc tệp đích,
///   và đường dẫn thoát ra ngoài `vault_dir`.
pub fn export_daily_summary_to_vault(
    vault_dir: &Path,
    date_ymd: &str,
    rows: &[store::ReportRow],
    enabled: bool,
    dry_run: bool,
) -> Result<DailySummaryExport, String> {
    let date = validate_iso_date(date_ymd)?;
    let markdown = render_daily_summary_markdown(&date, rows);
    if dry_run {
        return Ok(DailySummaryExport {
            date,
            count: rows.len(),
            written: false,
            path: None,
            markdown,
        });
    }
    if !enabled {
        return Err(format!(
            "Xuất tóm tắt ngày vào Obsidian đang tắt (đặt {OBSIDIAN_DAILY_ENV}=1 để bật hoặc dùng dryRun: true để xem trước)"
        ));
    }

    if !vault_dir.exists() || !vault_dir.is_dir() {
        return Err(format!(
            "Thư mục vault Obsidian không tồn tại hoặc không phải thư mục: {}",
            vault_dir.display()
        ));
    }
    let vault_canon = std::fs::canonicalize(vault_dir)
        .map_err(|e| format!("Không chuẩn hoá được đường dẫn vault Obsidian: {e}"))?;

    let reports_dir = vault_canon.join(OBSIDIAN_REPORTS_SUBDIR);
    match ensure_not_symlink(&reports_dir, OBSIDIAN_REPORTS_SUBDIR)? {
        Some(meta) if !meta.is_dir() => {
            return Err(format!(
                "Đường dẫn {} đã tồn tại nhưng không phải thư mục",
                reports_dir.display()
            ));
        }
        Some(_) => {}
        None => {
            std::fs::create_dir(&reports_dir)
                .map_err(|e| format!("Không tạo được thư mục {OBSIDIAN_REPORTS_SUBDIR}: {e}"))?;
        }
    }

    let reports_canon = std::fs::canonicalize(&reports_dir)
        .map_err(|e| format!("Không chuẩn hoá được thư mục {OBSIDIAN_REPORTS_SUBDIR}: {e}"))?;
    if !reports_canon.starts_with(&vault_canon) {
        return Err("Đường dẫn xuất tóm tắt thoát khỏi thư mục vault Obsidian".to_string());
    }

    let dest = reports_canon.join(format!("{date}.md"));
    if let Some(meta) = ensure_not_symlink(&dest, "tệp tóm tắt ngày")?
        && !meta.is_file()
    {
        return Err(format!(
            "Đích xuất {} không phải tệp thường",
            dest.display()
        ));
    }

    write_file_atomic_replace(&reports_canon, &dest, markdown.as_bytes())?;

    Ok(DailySummaryExport {
        date,
        count: rows.len(),
        written: true,
        path: Some(dest),
        markdown,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> PushConfig {
        PushConfig::default()
    }

    #[test]
    fn info_khong_bao_gio_day() {
        for h in 0..24 {
            assert!(!should_push(ReportLevel::Info, h, 0, &cfg()));
        }
    }

    #[test]
    fn important_day_ban_ngay_khong_day_trong_gio_yen_lang() {
        assert!(should_push(ReportLevel::Important, 12, 0, &cfg()));
        assert!(should_push(ReportLevel::Important, 7, 0, &cfg()));
        assert!(should_push(ReportLevel::Important, 21, 0, &cfg()));
        assert!(!should_push(ReportLevel::Important, 22, 0, &cfg()));
        assert!(!should_push(ReportLevel::Important, 23, 0, &cfg()));
        assert!(!should_push(ReportLevel::Important, 0, 0, &cfg()));
        assert!(!should_push(ReportLevel::Important, 6, 0, &cfg()));
    }

    #[test]
    fn urgent_xuyen_gio_yen_lang() {
        for h in [22, 23, 0, 3, 6, 12] {
            assert!(should_push(ReportLevel::Urgent, h, 0, &cfg()));
        }
    }

    #[test]
    fn tran_moi_gio_ap_cho_moi_muc() {
        assert!(should_push(ReportLevel::Important, 12, 5, &cfg()));
        assert!(!should_push(ReportLevel::Important, 12, 6, &cfg()));
        assert!(!should_push(ReportLevel::Urgent, 12, 6, &cfg()));
        assert!(!should_push(ReportLevel::Urgent, 3, 99, &cfg()));
    }

    #[test]
    fn tat_han_hoac_tran_bang_khong() {
        let off = PushConfig::from_values(Some("0"), None, None);
        assert!(!off.enabled);
        assert!(!should_push(ReportLevel::Urgent, 12, 0, &off));
        let zero = PushConfig::from_values(None, None, Some("0"));
        assert!(!should_push(ReportLevel::Urgent, 12, 0, &zero));
    }

    #[test]
    fn gio_yen_lang_khong_qua_nua_dem_va_rong() {
        let c = PushConfig::from_values(None, Some("9-17"), None);
        assert!(!should_push(ReportLevel::Important, 9, 0, &c));
        assert!(!should_push(ReportLevel::Important, 16, 0, &c));
        assert!(should_push(ReportLevel::Important, 17, 0, &c));
        assert!(should_push(ReportLevel::Important, 3, 0, &c));
        let none = PushConfig::from_values(None, Some("5-5"), None);
        assert!(should_push(ReportLevel::Important, 5, 0, &none));
    }

    #[test]
    fn cau_hinh_sai_dinh_dang_dung_mac_dinh() {
        for bad in ["", "22", "a-b", "24-7", "22-25", "-1-3", "22:7"] {
            let c = PushConfig::from_values(None, Some(bad), None);
            assert_eq!(c.quiet, DEFAULT_QUIET, "{bad:?}");
        }
        assert_eq!(parse_quiet_hours(" 23 - 6 "), Some((23, 6)));
        let c = PushConfig::from_values(None, None, Some("x"));
        assert_eq!(c.per_hour, DEFAULT_PER_HOUR);
        let c = PushConfig::from_values(None, None, Some("3"));
        assert_eq!(c.per_hour, 3);
        assert!(PushConfig::from_values(Some("1"), None, None).enabled);
    }

    #[test]
    fn tieu_de_cat_theo_ky_tu_khong_theo_byte() {
        let dai = "ệ".repeat(200); // 3 byte mỗi ký tự
        let t = truncate_title(&dai);
        assert_eq!(t.chars().count(), MAX_TITLE_CHARS);
        assert!(t.len() > MAX_TITLE_CHARS);
        assert_eq!(
            truncate_title("Không nạp được model"),
            "Không nạp được model"
        );
        assert_eq!(truncate_title("a\nb\r\nc"), "a b  c");
        assert_eq!(truncate_title(&"x".repeat(80)).chars().count(), 80);
    }

    #[test]
    fn dich_day_can_token_va_id_hop_le() {
        assert!(!PushTarget::from_values(None, Some("1")).usable());
        assert!(!PushTarget::from_values(Some("t"), Some("")).usable());
        assert!(!PushTarget::from_values(Some("t"), Some("abc, ")).usable());
        assert!(!PushTarget::from_values(Some("  "), Some("1")).usable());
        let t = PushTarget::from_values(Some("t"), Some("12, 34,x"));
        assert!(t.usable());
        assert_eq!(t.chat_ids, vec![12, 34]);
    }

    #[test]
    fn validate_iso_date_chap_nhan_ngay_that_va_chan_traversal_ngay_ao() {
        assert_eq!(validate_iso_date("2026-12-05").unwrap(), "2026-12-05");
        assert_eq!(validate_iso_date("2024-02-29").unwrap(), "2024-02-29");
        for bad in [
            "",
            "2026-02-29",
            "2026-02-31",
            "2026-13-01",
            "2026-00-10",
            "2026-12-00",
            "../2026-12",
            "2026-12-05/../../x",
            "2026/12/05",
            "1999-12-31",
            "2026-12-5",
            "2026-12-05\0",
        ] {
            assert!(
                validate_iso_date(bad).is_err(),
                "ngày sai/độc hại phải bị từ chối: {bad:?}"
            );
        }
    }

    #[test]
    fn obsidian_daily_mac_dinh_tat_va_xuat_an_toan_khong_lo_body() {
        assert!(!obsidian_daily_enabled_from(None));
        assert!(!obsidian_daily_enabled_from(Some("")));
        assert!(!obsidian_daily_enabled_from(Some("0")));
        assert!(!obsidian_daily_enabled_from(Some("false")));
        assert!(obsidian_daily_enabled_from(Some("1")));
        assert!(obsidian_daily_enabled_from(Some("true")));

        let vault = tempfile::tempdir().unwrap();
        let rows = vec![store::ReportRow {
            id: 7,
            created_at: 1_764_900_000_000,
            kind: "model_load_failed".to_string(),
            level: "important".to_string(),
            title: "Lyra chưa nạp được model".to_string(),
            body: Some(b"SUPER-SECRET-BODY-DO-NOT-EXPORT".to_vec()),
            source: "boot".to_string(),
            read_at: None,
            pushed_at: Some(1_764_900_001_000),
        }];

        // Cờ tắt + không dry_run -> fail-closed, không tạo thư mục Lyra_Reports
        assert!(
            export_daily_summary_to_vault(vault.path(), "2026-12-05", &rows, false, false).is_err()
        );
        assert!(!vault.path().join(OBSIDIAN_REPORTS_SUBDIR).exists());

        // Cờ tắt + dry_run=true -> render Markdown thuần, không chạm đĩa
        let preview =
            export_daily_summary_to_vault(vault.path(), "2026-12-05", &rows, false, true).unwrap();
        assert!(!preview.written);
        assert!(preview.path.is_none());
        assert!(preview.markdown.contains("Lyra chưa nạp được model"));
        assert!(!preview.markdown.contains("SUPER-SECRET-BODY-DO-NOT-EXPORT"));
        assert!(!vault.path().join(OBSIDIAN_REPORTS_SUBDIR).exists());

        // Cờ bật -> ghi nguyên tử và ghi đè lần 2 cùng ngày vẫn thành công (Windows-safe)
        let first =
            export_daily_summary_to_vault(vault.path(), "2026-12-05", &rows, true, false).unwrap();
        assert!(first.written);
        let dest = first.path.unwrap();
        assert!(dest.exists());
        let saved = std::fs::read_to_string(&dest).unwrap();
        assert!(saved.contains("Lyra chưa nạp được model"));
        assert!(!saved.contains("SUPER-SECRET-BODY-DO-NOT-EXPORT"));

        let second =
            export_daily_summary_to_vault(vault.path(), "2026-12-05", &[], true, false).unwrap();
        assert!(second.written);
        let overwritten = std::fs::read_to_string(&dest).unwrap();
        assert!(overwritten.contains("total: 0"));
    }

    #[cfg(unix)]
    #[test]
    fn obsidian_daily_tu_choi_symlink_thoat_vault() {
        use std::os::unix::fs::symlink;
        let vault = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        symlink(outside.path(), vault.path().join(OBSIDIAN_REPORTS_SUBDIR)).unwrap();

        let err = export_daily_summary_to_vault(vault.path(), "2026-12-05", &[], true, false)
            .unwrap_err();
        assert!(err.contains("symlink"), "phải từ chối symlink: {err}");
        assert!(!outside.path().join("2026-12-05.md").exists());
    }
}
