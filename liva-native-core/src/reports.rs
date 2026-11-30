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
use std::sync::Arc;

// Nguồn báo cáo N28 (Sirius/Vega). Khai báo ở đây vì `lib.rs` nằm ngoài phạm vi
// việc N28; đường dẫn tương đối theo thư mục của file này (`src/`). Khi được
// phép sửa `lib.rs`, đổi thành `pub mod learning_hub;` ở đó và bỏ hai dòng này.
#[path = "learning_hub.rs"]
pub mod learning_hub;

/// Độ dài tối đa của tiêu đề, tính theo KÝ TỰ (không phải byte).
pub const MAX_TITLE_CHARS: usize = 80;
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
async fn send_telegram(target: &PushTarget, text: &str) -> Result<(), String> {
    use teloxide::prelude::*;
    let Some(token) = target.token.as_deref() else {
        return Err("thiếu token".into());
    };
    let bot = Bot::new(token);
    let mut last_err = None;
    let mut ok = false;
    for id in &target.chat_ids {
        match bot.send_message(ChatId(*id), text).await {
            Ok(_) => ok = true,
            Err(e) => last_err = Some(e.to_string()),
        }
    }
    if ok {
        Ok(())
    } else {
        Err(last_err.unwrap_or_else(|| "không có chat id".into()))
    }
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
}
