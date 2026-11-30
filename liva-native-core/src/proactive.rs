//! Vòng lặp chủ động có ngân sách tick (U29, phần đầu).
//!
//! **Trạng thái: [MỘT PHẦN].** Chỉ có MỘT tình huống định trước và MẶC ĐỊNH TẮT.
//! Chưa có đánh giá người dùng nào về việc Lyra tự mở lời, nên không bật sẵn;
//! đừng quảng cáo "chủ động" như một năng lực đã hoàn chỉnh.
//!
//! ## Cách chạy
//!
//! Mỗi `LIVA_PROACTIVE_TICK_SECS` giây (tick đầu tiên đến SAU một khoảng, không
//! chạy ngay lúc khởi động) vòng lặp làm theo thứ tự:
//!
//! 1. **Ngân sách**: hết số tick tối đa mỗi giờ / mỗi ngày thì bỏ tick
//!    (`proactive_tick=skipped_budget`).
//! 2. **Governor**: [`crate::governor::load_reading_now`] báo tải vượt ngưỡng
//!    (toàn màn hình, CPU/GPU ngoài LIVA ≥ `LIVA_BUSY_*_PERCENT`, hoặc
//!    `LIVA_GAME_MODE=on`) thì bỏ tick (`proactive_tick=skipped_load`) và KHÔNG
//!    tốn ngân sách.
//! 3. Tick chạy thật tốn một lượt ngân sách: làm mới nguồn hạn chót
//!    ([`crate::reports::learning_hub::refresh`], vốn ghi báo cáo `urgent` khi
//!    có hạn chót quá hạn / dưới 24 giờ), rồi tìm báo cáo `urgent` CHƯA ĐỌC.
//!
//! ## Tình huống định trước duy nhất
//!
//! Có báo cáo `urgent` chưa đọc (hạn chót quá hạn/dưới 24 giờ là nguồn `urgent`
//! duy nhất hiện có) → Lyra "mở lời" bằng đúng MỘT báo cáo `important` dạng nhắc
//! (`kind=proactive_reminder`). Không sinh LLM, không phát âm thanh. Chống lặp:
//! khoá sự kiện `proactive:urgent:<id báo cáo>` nằm trong cột `source` của báo
//! cáo nhắc; đã có khoá đó thì không nhắc lại, dù tick chạy bao nhiêu lần. Mỗi
//! tick nhắc tối đa [`MAX_REMINDERS_PER_TICK`] sự kiện để không dội tin.
//!
//! ## Cấu hình (biến môi trường)
//!
//! | Biến | Mặc định | Ý nghĩa |
//! |---|---|---|
//! | `LIVA_PROACTIVE` | tắt | `1`/`true`/`on` để bật |
//! | `LIVA_PROACTIVE_TICK_SECS` | `600` | khoảng giữa hai tick, tối thiểu `10` |
//! | `LIVA_PROACTIVE_MAX_PER_HOUR` | `6` | số tick chạy thật tối đa trong 60 phút (`0` = không tick nào) |
//! | `LIVA_PROACTIVE_MAX_PER_DAY` | `48` | số tick chạy thật tối đa trong 24 giờ |
//!
//! Dừng: task bị `abort()` khi lõi tắt (xem `boot::spawn_background_services`);
//! vòng lặp không giữ khoá nào qua điểm chờ.
//! Ca biên hiếm: `abort()` đúng giữa `record_with`, sau bước giữ chỗ đẩy
//! Telegram, có thể để dấu `pushed_at` mà tin chưa gửi.

use crate::AppState;
use crate::governor::LoadReading;
use crate::reports::{self, PushConfig, PushTarget, ReportLevel};
use std::collections::VecDeque;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

pub const DEFAULT_TICK_SECS: u64 = 600;
pub const MIN_TICK_SECS: u64 = 10;
pub const DEFAULT_MAX_PER_HOUR: u32 = 6;
pub const DEFAULT_MAX_PER_DAY: u32 = 48;
/// Số lời nhắc tối đa mỗi tick.
pub const MAX_REMINDERS_PER_TICK: usize = 1;
/// Loại báo cáo của lời nhắc.
pub const KIND_REMINDER: &str = "proactive_reminder";
/// Tiền tố khoá sự kiện trong cột `source`.
pub const SOURCE_PREFIX: &str = "proactive:";

const HOUR_MS: i64 = 60 * 60 * 1000;
const DAY_MS: i64 = 24 * HOUR_MS;

// ── Cấu hình ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProactiveConfig {
    pub enabled: bool,
    pub tick: Duration,
    pub max_per_hour: u32,
    pub max_per_day: u32,
}

impl Default for ProactiveConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            tick: Duration::from_secs(DEFAULT_TICK_SECS),
            max_per_hour: DEFAULT_MAX_PER_HOUR,
            max_per_day: DEFAULT_MAX_PER_DAY,
        }
    }
}

impl ProactiveConfig {
    /// Dựng từ giá trị thô của bốn biến môi trường (thuần, để test được).
    pub fn from_values(
        enabled: Option<&str>,
        tick_secs: Option<&str>,
        per_hour: Option<&str>,
        per_day: Option<&str>,
    ) -> Self {
        let mut cfg = Self {
            enabled: enabled.is_some_and(|v| {
                matches!(
                    v.trim().to_ascii_lowercase().as_str(),
                    "1" | "true" | "on" | "yes"
                )
            }),
            ..Self::default()
        };
        if let Some(raw) = tick_secs {
            match raw.trim().parse::<u64>() {
                Ok(n) => cfg.tick = Duration::from_secs(n.max(MIN_TICK_SECS)),
                Err(_) => tracing::warn!(
                    "LIVA_PROACTIVE_TICK_SECS='{raw}' không phải số nguyên; dùng mặc định"
                ),
            }
        }
        if let Some(raw) = per_hour {
            match raw.trim().parse::<u32>() {
                Ok(n) => cfg.max_per_hour = n,
                Err(_) => tracing::warn!(
                    "LIVA_PROACTIVE_MAX_PER_HOUR='{raw}' không phải số nguyên; dùng mặc định"
                ),
            }
        }
        if let Some(raw) = per_day {
            match raw.trim().parse::<u32>() {
                Ok(n) => cfg.max_per_day = n,
                Err(_) => tracing::warn!(
                    "LIVA_PROACTIVE_MAX_PER_DAY='{raw}' không phải số nguyên; dùng mặc định"
                ),
            }
        }
        cfg
    }

    pub fn from_env() -> Self {
        Self::from_values(
            std::env::var("LIVA_PROACTIVE").ok().as_deref(),
            std::env::var("LIVA_PROACTIVE_TICK_SECS").ok().as_deref(),
            std::env::var("LIVA_PROACTIVE_MAX_PER_HOUR").ok().as_deref(),
            std::env::var("LIVA_PROACTIVE_MAX_PER_DAY").ok().as_deref(),
        )
    }
}

// ── Ngân sách tick ──────────────────────────────────────────────────────────

/// Giới hạn đã chạm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetLimit {
    Hour,
    Day,
}

impl BudgetLimit {
    pub fn as_str(self) -> &'static str {
        match self {
            BudgetLimit::Hour => "per_hour",
            BudgetLimit::Day => "per_day",
        }
    }
}

/// Cửa sổ trượt đếm tick đã chạy thật.
#[derive(Debug, Clone)]
pub struct TickBudget {
    max_per_hour: u32,
    max_per_day: u32,
    taken: VecDeque<i64>,
}

impl TickBudget {
    pub fn new(max_per_hour: u32, max_per_day: u32) -> Self {
        Self {
            max_per_hour,
            max_per_day,
            taken: VecDeque::new(),
        }
    }

    pub fn from_config(cfg: &ProactiveConfig) -> Self {
        Self::new(cfg.max_per_hour, cfg.max_per_day)
    }

    fn prune(&mut self, now_ms: i64) {
        while self.taken.front().is_some_and(|t| *t <= now_ms - DAY_MS) {
            self.taken.pop_front();
        }
    }

    /// Còn lượt không (chưa tiêu).
    pub fn check(&mut self, now_ms: i64) -> Result<(), BudgetLimit> {
        self.prune(now_ms);
        let in_hour = self.taken.iter().filter(|t| **t > now_ms - HOUR_MS).count();
        if in_hour >= self.max_per_hour as usize {
            return Err(BudgetLimit::Hour);
        }
        if self.taken.len() >= self.max_per_day as usize {
            return Err(BudgetLimit::Day);
        }
        Ok(())
    }

    /// Tiêu một lượt (gọi sau khi [`check`](Self::check) qua và governor cho phép).
    pub fn consume(&mut self, now_ms: i64) {
        self.taken.push_back(now_ms);
    }
}

// ── Một tick ────────────────────────────────────────────────────────────────

/// Kết quả một tick (không chứa nội dung cá nhân).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickOutcome {
    SkippedBudget(BudgetLimit),
    SkippedLoad(LoadReading),
    Ran {
        /// Số lời nhắc mới đã ghi.
        reminded: usize,
        /// Lỗi khi ghi lời nhắc.
        errors: usize,
    },
}

impl TickOutcome {
    pub fn as_str(&self) -> &'static str {
        match self {
            TickOutcome::SkippedBudget(_) => "skipped_budget",
            TickOutcome::SkippedLoad(_) => "skipped_load",
            TickOutcome::Ran { .. } => "ran",
        }
    }

    fn log(&self) {
        match self {
            TickOutcome::SkippedBudget(limit) => tracing::info!(
                proactive_tick = "skipped_budget",
                budget_limit = limit.as_str(),
                "proactive: bỏ tick vì hết ngân sách"
            ),
            TickOutcome::SkippedLoad(r) => tracing::info!(
                proactive_tick = "skipped_load",
                fullscreen = r.fullscreen,
                forced = r.forced,
                cpu_percent = r.cpu_percent.map_or(-1, i32::from),
                cpu_threshold = r.cpu_threshold,
                gpu_percent = r.gpu_percent.map_or(-1, i32::from),
                gpu_threshold = r.gpu_threshold,
                "proactive: bỏ tick vì governor báo tải vượt ngưỡng"
            ),
            TickOutcome::Ran { reminded, errors } => tracing::info!(
                proactive_tick = "ran",
                reminded = *reminded,
                errors = *errors,
                "proactive: tick đã chạy"
            ),
        }
    }
}

/// Khoá sự kiện của một báo cáo `urgent`.
pub fn event_key(urgent_report_id: i64) -> String {
    format!("{SOURCE_PREFIX}urgent:{urgent_report_id}")
}

/// Một sự kiện chưa được nhắc.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingEvent {
    key: String,
    title: String,
}

/// Báo cáo `urgent` chưa đọc, không do chính vòng lặp này sinh, chưa có lời nhắc.
async fn pending_events(state: &Arc<AppState>) -> Result<Vec<PendingEvent>, String> {
    state
        .db
        .writer_actor
        .execute(move |conn| {
            // Lọc ngay trong SQL: không giới hạn cửa sổ N dòng mới nhất, nên
            // báo cáo `urgent` cũ không bị tin mới hơn đẩy ra ngoài.
            let pattern = format!("{SOURCE_PREFIX}%");
            let key_prefix = format!("{SOURCE_PREFIX}urgent:");
            let mut stmt = conn
                .prepare(
                    "SELECT r.id, r.title FROM lyra_reports r \
                     WHERE r.level = ?1 AND r.read_at IS NULL AND r.source NOT LIKE ?2 \
                       AND NOT EXISTS(SELECT 1 FROM lyra_reports n \
                                      WHERE n.source = ?3 || r.id) \
                     ORDER BY r.created_at ASC, r.id ASC LIMIT 50",
                )
                .map_err(|e| e.to_string())?;
            let mapped = stmt
                .query_map(
                    rusqlite::params![ReportLevel::Urgent.as_str(), pattern, key_prefix],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
                )
                .map_err(|e| e.to_string())?;
            let mut out = Vec::new();
            for row in mapped {
                let (id, title) = row.map_err(|e| e.to_string())?;
                out.push(PendingEvent {
                    key: event_key(id),
                    title,
                });
            }
            Ok(out)
        })
        .await
}

/// Một tick. `gate` là câu trả lời của governor; `refresh` làm mới nguồn báo
/// cáo (thật: `learning_hub::refresh`; test: giả lập, không cần model/mạng).
#[allow(clippy::too_many_arguments)]
pub async fn tick_once<G, R, Fut>(
    state: &Arc<AppState>,
    budget: &mut TickBudget,
    now_ms: i64,
    gate: &G,
    refresh: &R,
    push_cfg: PushConfig,
    target: &PushTarget,
) -> TickOutcome
where
    G: Fn() -> LoadReading,
    R: Fn() -> Fut,
    Fut: Future<Output = ()>,
{
    let outcome = tick_inner(state, budget, now_ms, gate, refresh, push_cfg, target).await;
    outcome.log();
    outcome
}

async fn tick_inner<G, R, Fut>(
    state: &Arc<AppState>,
    budget: &mut TickBudget,
    now_ms: i64,
    gate: &G,
    refresh: &R,
    push_cfg: PushConfig,
    target: &PushTarget,
) -> TickOutcome
where
    G: Fn() -> LoadReading,
    R: Fn() -> Fut,
    Fut: Future<Output = ()>,
{
    if let Err(limit) = budget.check(now_ms) {
        return TickOutcome::SkippedBudget(limit);
    }
    let reading = gate();
    if reading.exceeded() {
        return TickOutcome::SkippedLoad(reading);
    }
    budget.consume(now_ms);

    refresh().await;

    let mut reminded = 0;
    let mut errors = 0;
    match pending_events(state).await {
        Ok(events) => {
            for ev in events.into_iter().take(MAX_REMINDERS_PER_TICK) {
                let body = format!(
                    "Có tin khẩn chưa đọc trong sổ báo cáo: {}\n\
                     Mở sổ báo cáo để xem chi tiết. (Lời nhắc tự động, một lần cho mỗi sự kiện.)",
                    ev.title
                );
                let res = reports::record_with(
                    state,
                    KIND_REMINDER,
                    ReportLevel::Important,
                    &format!("Lyra nhắc: {}", ev.title),
                    &body,
                    &ev.key,
                    push_cfg,
                    target.clone(),
                )
                .await;
                match res {
                    Ok(_) => reminded += 1,
                    Err(e) => {
                        errors += 1;
                        tracing::warn!(
                            proactive_tick = "error",
                            "proactive: không ghi được lời nhắc: {e}"
                        );
                    }
                }
            }
        }
        Err(e) => {
            errors += 1;
            tracing::warn!(
                proactive_tick = "error",
                "proactive: không đọc được sổ báo cáo: {e}"
            );
        }
    }
    TickOutcome::Ran { reminded, errors }
}

// ── Chạy nền ────────────────────────────────────────────────────────────────

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

/// Bật vòng lặp nền nếu `LIVA_PROACTIVE` bật; trả `None` khi tắt (mặc định).
/// Không chặn khởi động: chỉ `spawn` rồi trả handle để lõi `abort()` lúc tắt.
pub fn spawn(state: Arc<AppState>) -> Option<tokio::task::JoinHandle<()>> {
    spawn_with(state, ProactiveConfig::from_env())
}

pub fn spawn_with(
    state: Arc<AppState>,
    cfg: ProactiveConfig,
) -> Option<tokio::task::JoinHandle<()>> {
    if !cfg.enabled {
        tracing::info!(
            proactive = "off",
            "proactive: tắt (mặc định; đặt LIVA_PROACTIVE=1 để bật)"
        );
        return None;
    }
    tracing::info!(
        proactive = "on",
        tick_secs = cfg.tick.as_secs(),
        max_per_hour = cfg.max_per_hour,
        max_per_day = cfg.max_per_day,
        "proactive: bật vòng lặp chủ động"
    );
    Some(tokio::spawn(async move {
        let mut budget = TickBudget::from_config(&cfg);
        let target = PushTarget::from_env();
        let push_cfg = PushConfig::from_env();
        loop {
            tokio::time::sleep(cfg.tick).await;
            let refresher = || {
                let state = state.clone();
                async move {
                    let _ = reports::learning_hub::refresh(&state).await;
                }
            };
            tick_once(
                &state,
                &mut budget,
                now_ms(),
                &crate::governor::load_reading_now,
                &refresher,
                push_cfg,
                &target,
            )
            .await;
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_dinh_tat() {
        assert!(!ProactiveConfig::default().enabled);
        assert!(!ProactiveConfig::from_values(None, None, None, None).enabled);
        assert!(!ProactiveConfig::from_values(Some("0"), None, None, None).enabled);
        assert!(!ProactiveConfig::from_values(Some("abc"), None, None, None).enabled);
        assert!(ProactiveConfig::from_values(Some("1"), None, None, None).enabled);
        assert!(ProactiveConfig::from_values(Some(" ON "), None, None, None).enabled);
    }

    #[test]
    fn cau_hinh_tick_va_ngan_sach() {
        let c = ProactiveConfig::from_values(Some("1"), Some("1"), Some("2"), Some("5"));
        assert_eq!(c.tick, Duration::from_secs(MIN_TICK_SECS));
        assert_eq!((c.max_per_hour, c.max_per_day), (2, 5));
        let bad = ProactiveConfig::from_values(Some("1"), Some("x"), Some("-1"), Some(""));
        assert_eq!(bad.tick, Duration::from_secs(DEFAULT_TICK_SECS));
        assert_eq!(bad.max_per_hour, DEFAULT_MAX_PER_HOUR);
        assert_eq!(bad.max_per_day, DEFAULT_MAX_PER_DAY);
    }

    #[test]
    fn ngan_sach_theo_gio_va_ngay() {
        let mut b = TickBudget::new(2, 3);
        let t0 = 1_000_000_000_000;
        assert_eq!(b.check(t0), Ok(()));
        b.consume(t0);
        b.consume(t0 + 1000);
        assert_eq!(b.check(t0 + 2000), Err(BudgetLimit::Hour));
        // Qua một giờ: giờ mở lại, tick thứ ba dùng hết ngày.
        let t1 = t0 + HOUR_MS + 5000;
        assert_eq!(b.check(t1), Ok(()));
        b.consume(t1);
        assert_eq!(b.check(t1 + 1), Err(BudgetLimit::Day));
        // Qua 24 giờ: mở lại hẳn.
        assert_eq!(b.check(t0 + DAY_MS + 10_000), Ok(()));
    }

    #[test]
    fn ngan_sach_khong_la_khong_tick() {
        let mut b = TickBudget::new(0, 10);
        assert_eq!(b.check(1), Err(BudgetLimit::Hour));
        let mut b = TickBudget::new(10, 0);
        assert_eq!(b.check(1), Err(BudgetLimit::Day));
    }

    fn reading(gpu: Option<u8>) -> LoadReading {
        LoadReading {
            fullscreen: false,
            cpu_percent: None,
            cpu_threshold: 80,
            gpu_percent: gpu,
            gpu_threshold: 80,
            forced: false,
        }
    }

    #[test]
    fn governor_vuot_nguong_gpu() {
        assert!(reading(Some(80)).exceeded());
        assert!(reading(Some(95)).exceeded());
        assert!(!reading(Some(79)).exceeded());
        assert!(!reading(None).exceeded());
        let mut off = reading(Some(99));
        off.gpu_threshold = 0;
        assert!(!off.exceeded());
    }

    #[test]
    fn khoa_su_kien_on_dinh() {
        assert_eq!(event_key(7), "proactive:urgent:7");
    }
}
