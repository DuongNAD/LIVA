//! Vòng thu thập nền có cổng đồng ý cho bộ nhớ thị giác U20 (PR 2/3).
//!
//! ## Bất biến bảo vệ quyền riêng tư ở runtime
//! 1. **Fail-closed trước MỌI chu kỳ:** đọc lại `consent::load_from(&consent_path)` từ đĩa;
//!    nếu chưa đồng ý (hoặc file thiếu/hỏng) thì `0` lời gọi `UiSnapshotProvider`, `0` ghi DB,
//!    và `consent::set_capture_active(false)`.
//! 2. **Tự tạm dừng khi chơi game / máy bận (`Governor`):** nếu `is_game_mode == true` thì
//!    `0` lời gọi UIA, `0` ghi DB, đặt `active = false` và `paused_game_mode = true` để nhãn
//!    "Đang ghi" trên giao diện luôn trung thực 100%.
//! 3. **Chặn đua TOCTOU khi thu hồi giữa chu kỳ:** chụp `consent::consent_epoch()` trước khi
//!    gọi provider và kiểm tra lại cả `load_from(&consent_path).is_capture_allowed()` lẫn
//!    `consent_epoch()` ngay bên trong nhánh trước khi ghi SQLite — nếu người dùng bấm
//!    `consent:revoke` trong lúc đang duyệt cây UIA, bản ghi bị huỷ bỏ, không bao giờ lọt xuống DB.
//! 4. **Không hook bàn phím, không lưu ảnh màn hình:** chỉ gọi `UiSnapshotProvider` đọc chữ UIA
//!    đã qua `PrivacyPolicy::evaluate_and_sanitize` rồi mã hoá qua `store::insert_observation`.

use super::policy::{BlockReason, PolicyDecision, PrivacyPolicy};
use super::store::{self, InsertOutcome};
use super::{
    DEFAULT_MAX_BYTES, DEFAULT_MAX_ROWS, DEFAULT_TTL_SECS, PruneReport, UiSnapshotProvider,
};
use crate::AppState;
use crate::consent;
use crate::crypto::EncryptionEngine;
use crate::db::DatabasePool;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
#[cfg(windows)]
use std::time::{SystemTime, UNIX_EPOCH};

/// Chu kỳ thăm dò mặc định (2 giây) theo kế hoạch P5 U20.
pub const DEFAULT_POLL_INTERVAL_MS: u64 = 2_000;
/// Khoảng thời gian làm mới lại khi người dùng ở nguyên một cửa sổ (15 giây).
pub const DEFAULT_SAME_WINDOW_REFRESH_SECS: i64 = 15;
/// Sau mỗi bao nhiêu lượt ghi thành công thì chạy dọn TTL + trần FIFO.
pub const PRUNE_EVERY_N_INSERTS: u64 = 16;

/// Cấu hình cho bộ thu thập U20 (có thể tiêm đường dẫn `consent_path` để test cách ly).
#[derive(Debug, Clone)]
pub struct CollectorConfig {
    pub poll_interval: Duration,
    pub same_window_refresh_secs: i64,
    pub ttl_secs: i64,
    pub max_rows: i64,
    pub max_bytes: i64,
    pub policy: PrivacyPolicy,
    pub consent_path: PathBuf,
    pub self_pid: u32,
}

impl Default for CollectorConfig {
    fn default() -> Self {
        Self {
            poll_interval: Duration::from_millis(DEFAULT_POLL_INTERVAL_MS),
            same_window_refresh_secs: DEFAULT_SAME_WINDOW_REFRESH_SECS,
            ttl_secs: DEFAULT_TTL_SECS,
            max_rows: DEFAULT_MAX_ROWS,
            max_bytes: DEFAULT_MAX_BYTES,
            policy: PrivacyPolicy::default(),
            consent_path: consent::consent_file_path(),
            self_pid: std::process::id(),
        }
    }
}

/// Kết quả chi tiết của một chu kỳ thu thập đơn lẻ (`tick_once`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TickOutcome {
    /// Chưa có đồng ý trên đĩa (fail-closed) — 0 lời gọi UIA, 0 ghi DB.
    ConsentDenied,
    /// Tự tạm dừng do chế độ game / máy bận — 0 lời gọi UIA, 0 ghi DB.
    PausedGameMode,
    /// Không có cửa sổ hiện hành hoặc cửa sổ bị chặn ngay ở lớp 1 trong provider.
    SkippedEmptyOrLayer1,
    /// Ở nguyên cửa sổ cũ chưa tới hạn làm mới `same_window_refresh_secs`.
    ThrottledSameWindow,
    /// Bị chặn bởi hàng rào quyền riêng tư (`PrivacyPolicy`).
    Blocked(BlockReason),
    /// Người dùng thu hồi đồng ý giữa chu kỳ (TOCTOU guard) — huỷ bỏ, 0 ghi DB.
    RevokedMidFlight,
    /// Nội dung trùng mã băm BLAKE3 với bản ghi gần nhất — không ghi trùng.
    Deduplicated,
    /// Đã mã hoá và ghi mới một bản ghi `visual_observations`.
    Inserted {
        id: i64,
        pruned: Option<PruneReport>,
    },
}

/// Trạng thái thuần của vòng thu thập (tách khỏi `tokio::spawn` để kiểm thử tất định).
pub struct VisualCollector {
    config: CollectorConfig,
    last_window_key: Option<(u32, String)>,
    last_window_ts: i64,
    inserts_since_prune: u64,
    update_global_flags: bool,
}

impl VisualCollector {
    /// Tạo collector gắn với cờ toàn cục `consent::set_capture_active` (dùng trong runtime thật).
    pub fn new(config: CollectorConfig) -> Self {
        Self {
            config,
            last_window_key: None,
            last_window_ts: i64::MIN / 4,
            inserts_since_prune: 0,
            update_global_flags: true,
        }
    }

    /// Tạo collector với lựa chọn có ghi vào cờ toàn cục `consent::CAPTURE_ACTIVE` hay không.
    pub fn with_global_flags(config: CollectorConfig, update_global_flags: bool) -> Self {
        Self {
            update_global_flags,
            ..Self::new(config)
        }
    }

    fn set_flags(&self, active: bool, paused_game_mode: bool) {
        if self.update_global_flags {
            consent::set_capture_active(active);
            consent::set_paused_game_mode(paused_game_mode);
        }
    }

    /// Thực thi đúng một chu kỳ thu thập: kiểm đồng ý → kiểm game mode → đọc UIA →
    /// lọc 4 lớp → tái kiểm đồng ý + epoch (chống TOCTOU) → mã hoá ghi SQLite → dọn hạn mức.
    pub fn tick_once(
        &mut self,
        provider: &dyn UiSnapshotProvider,
        db: &DatabasePool,
        crypto: &EncryptionEngine,
        is_game_mode: bool,
        now_unix: i64,
    ) -> Result<TickOutcome, String> {
        // 1. Cổng đồng ý fail-closed TRƯỚC mọi thao tác UIA.
        let epoch_before = consent::consent_epoch();
        if !consent::load_from(&self.config.consent_path).is_capture_allowed() {
            self.set_flags(false, false);
            self.last_window_key = None;
            return Ok(TickOutcome::ConsentDenied);
        }

        // 2. Tự tạm dừng khi chơi game / máy bận: 0 lời gọi UIA, active = false trung thực.
        if is_game_mode {
            self.set_flags(false, true);
            return Ok(TickOutcome::PausedGameMode);
        }

        self.set_flags(true, false);

        // 3. Đọc cấu trúc chữ cửa sổ hiện hành (provider tự kiểm lớp 1 trước COM/UIA).
        let Some(snapshot) =
            provider.capture_foreground(&self.config.policy, self.config.self_pid)?
        else {
            return Ok(TickOutcome::SkippedEmptyOrLayer1);
        };

        // 4. Giảm tải: nếu cùng (pid, title) và chưa quá `same_window_refresh_secs` thì bỏ qua.
        let win_key = (snapshot.pid, snapshot.window_title.clone());
        if self.last_window_key.as_ref() == Some(&win_key)
            && now_unix.saturating_sub(self.last_window_ts) < self.config.same_window_refresh_secs
        {
            return Ok(TickOutcome::ThrottledSameWindow);
        }

        // 5. Chạy đủ 4 lớp quyền riêng tư (chặn cửa sổ → lọc password/offscreen → SecretScrubber → BLAKE3).
        let obs = match self
            .config
            .policy
            .evaluate_and_sanitize(&snapshot, self.config.self_pid)
        {
            PolicyDecision::Blocked(reason) => return Ok(TickOutcome::Blocked(reason)),
            PolicyDecision::Allowed(obs) => obs,
        };

        // 6. Chặn đua TOCTOU ngay trước khi mở giao dịch ghi SQLite:
        //    nếu người dùng vừa gọi `consent:revoke` trong lúc đọc UIA, huỷ bỏ ngay.
        let consent_path = self.config.consent_path.clone();
        let ttl_secs = self.config.ttl_secs;
        let max_rows = self.config.max_rows;
        let max_bytes = self.config.max_bytes;
        let crypto_clone = crypto.clone();
        let should_prune = self.inserts_since_prune + 1 >= PRUNE_EVERY_N_INSERTS;

        let write_result: Result<TickOutcome, String> = db
            .with_writer(move |conn| {
                if consent::consent_epoch() != epoch_before
                    || !consent::load_from(&consent_path).is_capture_allowed()
                {
                    return Ok(TickOutcome::RevokedMidFlight);
                }

                match store::insert_observation(conn, &crypto_clone, &obs, now_unix) {
                    Ok(InsertOutcome::SkippedDuplicate) => Ok(TickOutcome::Deduplicated),
                    Ok(InsertOutcome::Inserted { id, .. }) => {
                        let pruned = if should_prune {
                            match store::prune_expired_and_enforce_quota(
                                conn, now_unix, ttl_secs, max_rows, max_bytes,
                            ) {
                                Ok(rep) => Some(rep),
                                Err(e) => {
                                    tracing::warn!(
                                        "[U20] dọn hạn mức visual_observations lỗi: {e}"
                                    );
                                    None
                                }
                            }
                        } else {
                            None
                        };
                        Ok(TickOutcome::Inserted { id, pruned })
                    }
                    Err(e) => Err(rusqlite::Error::ToSqlConversionFailure(Box::new(
                        std::io::Error::other(e),
                    ))),
                }
            })
            .map_err(|e| format!("lỗi ghi visual_observations: {e}"));

        match write_result? {
            TickOutcome::RevokedMidFlight => {
                self.set_flags(false, false);
                self.last_window_key = None;
                Ok(TickOutcome::RevokedMidFlight)
            }
            TickOutcome::Deduplicated => {
                self.last_window_key = Some(win_key);
                self.last_window_ts = now_unix;
                Ok(TickOutcome::Deduplicated)
            }
            TickOutcome::Inserted { id, pruned } => {
                self.last_window_key = Some(win_key);
                self.last_window_ts = now_unix;
                if pruned.is_some() {
                    self.inserts_since_prune = 0;
                } else {
                    self.inserts_since_prune += 1;
                }
                Ok(TickOutcome::Inserted { id, pruned })
            }
            other => Ok(other),
        }
    }
}

/// Bảo vệ RAII: bảo đảm khi tác vụ nền dừng hoặc bị abort lúc tắt app,
/// cờ `CAPTURE_ACTIVE` và `PAUSED_GAME_MODE` luôn trả về `false`.
struct CaptureActiveResetGuard;

impl Drop for CaptureActiveResetGuard {
    fn drop(&mut self) {
        consent::set_capture_active(false);
        consent::set_paused_game_mode(false);
    }
}

#[cfg(windows)]
fn current_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Khởi chạy tác vụ nền U20 (chỉ thực sự gọi UIA trên Windows khi `consent.granted == true`).
///
/// Mặc định **im lặng tuyệt đối** (`is_capture_active() == false`, `0` lời gọi COM/UIA, `0` ghi DB)
/// cho tới khi người dùng bật tường minh qua `consent:grant`.
pub fn spawn_background_collector(state: Arc<AppState>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let _reset_guard = CaptureActiveResetGuard;
        let config = CollectorConfig::default();
        let poll = config.poll_interval;
        #[cfg(windows)]
        let mut collector = VisualCollector::new(config);
        #[cfg(not(windows))]
        let collector = VisualCollector::new(config);
        #[cfg(windows)]
        let provider = super::uia_win::WinUiaSnapshotProvider::default();

        let mut interval = tokio::time::interval(poll);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        interval.tick().await; // Bỏ nhịp đầu ngay lúc khởi động để không tranh tài nguyên boot.

        loop {
            interval.tick().await;

            // Trên non-Windows chưa có provider UIA thật: luôn giữ `active = false`.
            #[cfg(not(windows))]
            {
                let _ = &state;
                collector.set_flags(false, false);
            }

            #[cfg(windows)]
            {
                let is_game = crate::governor::game_mode_active_now();
                let now = current_unix_secs();
                let db = state.db.clone();
                let crypto = state.crypto.clone();

                // Chạy trên luồng blocking để COM MTA + UIA không bao giờ chặn worker Tokio.
                let res = tokio::task::spawn_blocking(move || {
                    let outcome = collector.tick_once(&provider, &db, &crypto, is_game, now);
                    (collector, outcome)
                })
                .await;

                match res {
                    Ok((returned_collector, Ok(_))) => {
                        collector = returned_collector;
                    }
                    Ok((returned_collector, Err(err))) => {
                        collector = returned_collector;
                        tracing::warn!("[U20] chu kỳ thu thập UIA gặp lỗi: {err}");
                    }
                    Err(join_err) => {
                        tracing::error!("[U20] tác vụ thu thập dừng bất thường: {join_err}");
                        break;
                    }
                }
            }
        }
    })
}
