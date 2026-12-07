//! Miền hẹn giờ và báo thức (`timer:set`, `timer:cancel`, `timer:list`) — thẻ K27 (`BL-02`).
//!
//! Lưu bền trong bảng SQLite `timers` (khởi tạo bằng `CREATE TABLE IF NOT EXISTS` ở `db.rs`)
//! để báo thức và bộ đếm giờ còn nguyên sau khi khởi động lại lõi. Vòng lặp nền
//! [`spawn_timer_loop`] chạy từ `boot::spawn_background_services`, quét các mục đến hạn,
//! đánh dấu `fired` nguyên tử một lần duy nhất trong SQLite và phát [`TimerFiredEvent`] lên
//! kênh broadcast toàn cục ([`subscribe_timer_events`]) để UI desktop và Cốc nhận thông báo.
//!
//! Lưu ý phạm vi K27 (tuân thủ `QD-WAVE-1206` vùng cấm `#41` và `ALLOWED PATHS`):
//! - Điểm nối `handle_command` trong `liva-native-core/src/lib.rs`, allow-list lệnh trong
//!   `liva-native-core/src/authorization/mod.rs`, chuyển tiếp Tauri event trong
//!   `liva-desktop/src-tauri/src/lib.rs` và phần nói `"hẹn giờ 5 phút"` trong
//!   `agent/graph/pipeline.rs` nằm ngoài phạm vi sửa của PR này và được liệt kê rõ làm bước nối
//!   sau `#41`.

use crate::AppState;
use crate::db::DatabasePool;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, OnceLock};
use tokio::sync::broadcast;

/// Ba lệnh IPC của miền hẹn giờ/báo thức.
pub const TIMER_COMMANDS: &[&str] = &["timer:set", "timer:cancel", "timer:list"];

/// Trần thời lượng tối đa của một hẹn giờ/báo thức (365 ngày) để tránh tràn số nguyên.
pub const MAX_TIMER_DURATION_MS: i64 = 365 * 24 * 60 * 60 * 1000;

/// Trần số ký tự nhãn hiển thị trên widget và màn tròn Cốc.
pub const MAX_LABEL_CHARS: usize = 200;

/// Trần độ dài mã định danh `id` do client truyền vào.
pub const MAX_TIMER_ID_CHARS: usize = 64;

/// Trần số hẹn giờ/báo thức đang hoạt động đồng thời nhằm tránh cạn kiệt tài nguyên.
pub const MAX_ACTIVE_TIMERS: usize = 128;

/// Chu kỳ quét mặc định của vòng đếm giờ nền (ms).
pub const DEFAULT_TIMER_TICK_MS: u64 = 1_000;

/// Biến môi trường cấu hình chu kỳ quét vòng đếm giờ (kẹp trong `[200, 5000]` ms).
pub const TIMER_TICK_MS_ENV: &str = "LIVA_TIMER_TICK_MS";

const MIN_TIMER_TICK_MS: u64 = 200;
const MAX_TIMER_TICK_MS: u64 = 5_000;
const EVENT_BUS_CAPACITY: usize = 64;

/// Bản ghi hẹn giờ/báo thức lưu trong SQLite và trả về qua IPC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimerRecord {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub fire_at_ms: i64,
    pub duration_ms: Option<i64>,
    pub status: String,
    pub created_at_ms: i64,
    pub fired_at_ms: Option<i64>,
    pub cancelled_at_ms: Option<i64>,
    pub remaining_ms: i64,
}

/// Sự kiện phát ra khi một hẹn giờ hoặc báo thức đến hạn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimerFiredEvent {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub fire_at_ms: i64,
    pub fired_at_ms: i64,
    pub cup_connected: bool,
    pub cup_device_id: Option<String>,
    /// Chuỗi chi tiết gọn tương thích khung `0x20 STATE.detail` của Body Link v1.
    pub cup_detail: String,
}

static TIMER_EVENT_BUS: OnceLock<broadcast::Sender<TimerFiredEvent>> = OnceLock::new();

fn event_bus() -> &'static broadcast::Sender<TimerFiredEvent> {
    TIMER_EVENT_BUS.get_or_init(|| {
        let (tx, _rx) = broadcast::channel(EVENT_BUS_CAPACITY);
        tx
    })
}

/// Đăng ký kênh broadcast nhận mọi sự kiện [`TimerFiredEvent`] khi hẹn giờ/báo thức đến hạn.
pub fn subscribe_timer_events() -> broadcast::Receiver<TimerFiredEvent> {
    event_bus().subscribe()
}

/// Phát trực tiếp một [`TimerFiredEvent`] lên kênh broadcast toàn cục.
pub fn publish_timer_event(event: TimerFiredEvent) {
    let _ = event_bus().send(event);
}

/// Lệnh này có thuộc miền `timer` không.
pub fn owns(command: &str) -> bool {
    TIMER_COMMANDS.contains(&command)
}

/// Xử lý ba lệnh IPC `timer:set`, `timer:cancel`, `timer:list` (hỗ trợ cả dạng động từ ngắn
/// `"set"`, `"cancel"`, `"list"` nếu điểm nối `lib.rs` cắt tiền tố `"timer:"`).
pub async fn handle(state: Arc<AppState>, command: &str, payload: Value) -> Result<Value, String> {
    let now = now_ms();
    match command {
        "timer:set" | "set" => {
            let record = set_timer(&state.db, payload, now).await?;
            Ok(json!({ "success": true, "timer": record }))
        }
        "timer:cancel" | "cancel" => {
            let id = payload
                .get("id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "Thiếu 'id' hợp lệ trong payload timer:cancel".to_string())?;
            cancel_timer(&state.db, id, now).await?;
            Ok(json!({ "success": true, "id": id, "cancelled": true }))
        }
        "timer:list" | "list" => {
            let include_inactive = payload
                .get("include_inactive")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let timers = list_timers(&state.db, include_inactive, now).await?;
            let count = timers.len();
            Ok(json!({ "timers": timers, "count": count, "now_ms": now }))
        }
        _ => Err(format!("Unknown timer command: {command}")),
    }
}

/// Mốc thời gian UNIX hiện tại theo mili-giây.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64
}

/// Làm sạch chuỗi trường đưa vào `STATE.detail` (bỏ ký tự điều khiển và dấu `|`).
fn sanitize_detail_field(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control() && *c != '|')
        .take(MAX_LABEL_CHARS)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Định dạng chuỗi chi tiết `timer_fired:<id>|<kind>|<label>` tương thích `0x20 STATE.detail`
/// của Body Link v1 mà không cần sửa `crates/liva-body-link`.
pub fn format_cup_timer_fired_detail(id: &str, kind: &str, label: &str) -> String {
    let clean_id = sanitize_detail_field(id);
    let clean_kind = if kind == "alarm" { "alarm" } else { "timer" };
    let clean_label = sanitize_detail_field(label);
    format!("timer_fired:{clean_id}|{clean_kind}|{clean_label}")
}

/// Định dạng chuỗi đếm ngược `timer_countdown:<id>|<remaining_ms>|<label>` tương thích `0x20 STATE.detail`.
pub fn format_cup_timer_countdown_detail(id: &str, remaining_ms: i64, label: &str) -> String {
    let clean_id = sanitize_detail_field(id);
    let clamped = remaining_ms.max(0);
    let clean_label = sanitize_detail_field(label);
    format!("timer_countdown:{clean_id}|{clamped}|{clean_label}")
}

fn validate_timer_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_TIMER_ID_CHARS {
        return Err(format!(
            "Mã hẹn giờ 'id' phải dài từ 1 đến {MAX_TIMER_ID_CHARS} ký tự"
        ));
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("Mã hẹn giờ 'id' chỉ chấp nhận ký tự ASCII [A-Za-z0-9_-]".to_string());
    }
    Ok(trimmed.to_string())
}

fn sanitize_label(raw: Option<&str>, kind: &str) -> String {
    let cleaned: String = raw
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_LABEL_CHARS)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        if kind == "alarm" {
            "Báo thức".to_string()
        } else {
            "Hẹn giờ".to_string()
        }
    } else {
        trimmed.to_string()
    }
}

fn parse_positive_duration_ms(payload: &Value) -> Result<Option<i64>, String> {
    let has_ms = payload.get("duration_ms").is_some_and(|v| !v.is_null());
    let has_secs = payload.get("duration_secs").is_some_and(|v| !v.is_null());
    if has_ms && has_secs {
        return Err(
            "Chỉ truyền một trong hai trường 'duration_ms' hoặc 'duration_secs'".to_string(),
        );
    }
    if has_ms {
        let ms = payload["duration_ms"]
            .as_i64()
            .ok_or_else(|| "'duration_ms' phải là số nguyên dương".to_string())?;
        if ms <= 0 || ms > MAX_TIMER_DURATION_MS {
            return Err(format!(
                "'duration_ms' phải nằm trong khoảng 1..={MAX_TIMER_DURATION_MS}"
            ));
        }
        return Ok(Some(ms));
    }
    if has_secs {
        let secs = payload["duration_secs"]
            .as_f64()
            .ok_or_else(|| "'duration_secs' phải là số dương".to_string())?;
        if !secs.is_finite() || secs <= 0.0 {
            return Err("'duration_secs' phải là số hữu hạn lớn hơn 0".to_string());
        }
        let ms_f = (secs * 1000.0).round();
        if !ms_f.is_finite() || ms_f < 1.0 || ms_f > MAX_TIMER_DURATION_MS as f64 {
            return Err(format!(
                "'duration_secs' vượt ngoài giới hạn hợp lệ (tối đa {} giây)",
                MAX_TIMER_DURATION_MS / 1000
            ));
        }
        return Ok(Some(ms_f as i64));
    }
    Ok(None)
}

fn parse_fire_at_ms(payload: &Value, now_ms: i64) -> Result<Option<i64>, String> {
    let has_ms = payload.get("fire_at_ms").is_some_and(|v| !v.is_null());
    let has_secs = payload.get("fire_at_secs").is_some_and(|v| !v.is_null());
    if has_ms && has_secs {
        return Err("Chỉ truyền một trong hai trường 'fire_at_ms' hoặc 'fire_at_secs'".to_string());
    }
    let fire_at_ms = if has_ms {
        payload["fire_at_ms"]
            .as_i64()
            .ok_or_else(|| "'fire_at_ms' phải là mốc UNIX mili-giây hợp lệ".to_string())?
    } else if has_secs {
        let secs = payload["fire_at_secs"]
            .as_i64()
            .ok_or_else(|| "'fire_at_secs' phải là mốc UNIX giây hợp lệ".to_string())?;
        secs.checked_mul(1000)
            .ok_or_else(|| "'fire_at_secs' tràn phạm vi mili-giây".to_string())?
    } else {
        return Ok(None);
    };

    if fire_at_ms <= now_ms {
        return Err("Thời điểm báo thức phải ở tương lai so với hiện tại".to_string());
    }
    let max_fire_at = now_ms
        .checked_add(MAX_TIMER_DURATION_MS)
        .unwrap_or(i64::MAX);
    if fire_at_ms > max_fire_at {
        return Err("Thời điểm báo thức vượt quá giới hạn 365 ngày".to_string());
    }
    Ok(Some(fire_at_ms))
}

/// Tạo và lưu bền một hẹn giờ hoặc báo thức vào bảng SQLite `timers`.
pub async fn set_timer(
    db: &DatabasePool,
    payload: Value,
    now_ms: i64,
) -> Result<TimerRecord, String> {
    let duration_opt = parse_positive_duration_ms(&payload)?;
    let fire_at_opt = parse_fire_at_ms(&payload, now_ms)?;

    let (default_kind, fire_at_ms, duration_ms) = match (duration_opt, fire_at_opt) {
        (Some(_), Some(_)) => {
            return Err(
                "Chỉ truyền thời lượng (duration_*) HOẶC thời điểm (fire_at_*), không truyền cả hai"
                    .to_string(),
            );
        }
        (None, None) => {
            return Err(
                "Cần truyền 'duration_secs'/'duration_ms' hoặc 'fire_at_ms'/'fire_at_secs'"
                    .to_string(),
            );
        }
        (Some(dur_ms), None) => {
            let fire_at = now_ms
                .checked_add(dur_ms)
                .ok_or_else(|| "Tràn thời gian khi tính fire_at_ms".to_string())?;
            ("timer", fire_at, Some(dur_ms))
        }
        (None, Some(fire_at)) => ("alarm", fire_at, None),
    };

    let kind = match payload.get("kind").and_then(|v| v.as_str()) {
        None => default_kind.to_string(),
        Some("timer") => "timer".to_string(),
        Some("alarm") => "alarm".to_string(),
        Some(other) => {
            return Err(format!(
                "Loại hẹn giờ 'kind' không hợp lệ: '{other}' (chỉ nhận 'timer' hoặc 'alarm')"
            ));
        }
    };

    let id = match payload.get("id").and_then(|v| v.as_str()) {
        Some(custom) => validate_timer_id(custom)?,
        None => format!("tmr_{:016x}", rand::random::<u64>()),
    };

    let label = sanitize_label(payload.get("label").and_then(|v| v.as_str()), &kind);

    let record = TimerRecord {
        id: id.clone(),
        kind: kind.clone(),
        label: label.clone(),
        fire_at_ms,
        duration_ms,
        status: "active".to_string(),
        created_at_ms: now_ms,
        fired_at_ms: None,
        cancelled_at_ms: None,
        remaining_ms: (fire_at_ms - now_ms).max(0),
    };

    db.writer_actor
        .execute(move |conn| {
            let active_count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM timers WHERE status = 'active'",
                    [],
                    |row| row.get(0),
                )
                .map_err(|e| format!("Không đếm được số hẹn giờ đang chạy: {e}"))?;
            if active_count >= MAX_ACTIVE_TIMERS as i64 {
                return Err(format!(
                    "Đã đạt giới hạn tối đa {MAX_ACTIVE_TIMERS} hẹn giờ đang chạy"
                ));
            }
            conn.execute(
                "INSERT INTO timers (id, kind, label, fire_at_ms, duration_ms, status, \
                 created_at_ms, fired_at_ms, cancelled_at_ms) \
                 VALUES (?1, ?2, ?3, ?4, ?5, 'active', ?6, NULL, NULL)",
                rusqlite::params![id, kind, label, fire_at_ms, duration_ms, now_ms],
            )
            .map(|_| ())
            .map_err(|e| format!("Không lưu được hẹn giờ vào SQLite: {e}"))
        })
        .await?;

    Ok(record)
}

/// Huỷ một hẹn giờ/báo thức đang hoạt động theo `id`. Trả lỗi nếu không tồn tại hoặc đã kết thúc.
pub async fn cancel_timer(db: &DatabasePool, id: &str, now_ms: i64) -> Result<bool, String> {
    let valid_id = validate_timer_id(id)?;
    let id_for_err = valid_id.clone();
    let changed = db
        .writer_actor
        .execute(move |conn| {
            conn.execute(
                "UPDATE timers SET status = 'cancelled', cancelled_at_ms = ?1 \
                 WHERE id = ?2 AND status = 'active'",
                rusqlite::params![now_ms, valid_id],
            )
            .map_err(|e| format!("Không huỷ được hẹn giờ trong SQLite: {e}"))
        })
        .await?;

    if changed == 0 {
        return Err(format!(
            "Không tìm thấy hẹn giờ đang chạy với id '{id_for_err}'"
        ));
    }
    Ok(true)
}

/// Liệt kê các hẹn giờ/báo thức (mặc định chỉ các mục `status = 'active'`, sắp theo `fire_at_ms`).
pub async fn list_timers(
    db: &DatabasePool,
    include_inactive: bool,
    now_ms: i64,
) -> Result<Vec<TimerRecord>, String> {
    db.spawn_reader(move |conn| {
        let sql = if include_inactive {
            "SELECT id, kind, label, fire_at_ms, duration_ms, status, created_at_ms, \
                    fired_at_ms, cancelled_at_ms \
             FROM timers ORDER BY fire_at_ms ASC, created_at_ms ASC"
        } else {
            "SELECT id, kind, label, fire_at_ms, duration_ms, status, created_at_ms, \
                    fired_at_ms, cancelled_at_ms \
             FROM timers WHERE status = 'active' ORDER BY fire_at_ms ASC, created_at_ms ASC"
        };
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], |row| {
            let fire_at_ms: i64 = row.get(3)?;
            let status: String = row.get(5)?;
            let remaining_ms = if status == "active" {
                (fire_at_ms - now_ms).max(0)
            } else {
                0
            };
            Ok(TimerRecord {
                id: row.get(0)?,
                kind: row.get(1)?,
                label: row.get(2)?,
                fire_at_ms,
                duration_ms: row.get(4)?,
                status,
                created_at_ms: row.get(6)?,
                fired_at_ms: row.get(7)?,
                cancelled_at_ms: row.get(8)?,
                remaining_ms,
            })
        })?;

        let mut list = Vec::new();
        for row in rows {
            list.push(row?);
        }
        Ok(list)
    })
    .await
}

/// Quét và kích hoạt mọi hẹn giờ/báo thức đến hạn (`fire_at_ms <= now_ms`), tự đọc trạng thái
/// kết nối Cốc hiện tại qua `crate::cup::active_status_snapshot()`.
pub async fn tick_due_timers(
    db: &DatabasePool,
    now_ms: i64,
) -> Result<Vec<TimerFiredEvent>, String> {
    let cup_status = crate::cup::active_status_snapshot();
    tick_due_timers_with_cup(
        db,
        now_ms,
        cup_status.connected,
        cup_status.active_device_id,
    )
    .await
}

/// Phiên bản tiêm trạng thái kết nối Cốc phục vụ kiểm thử tất định (cả khi Cốc đang nối và ngắt).
pub async fn tick_due_timers_with_cup(
    db: &DatabasePool,
    now_ms: i64,
    cup_connected: bool,
    cup_device_id: Option<String>,
) -> Result<Vec<TimerFiredEvent>, String> {
    let claimed: Vec<(String, String, String, i64)> = db
        .writer_actor
        .execute(move |conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT id, kind, label, fire_at_ms FROM timers \
                     WHERE status = 'active' AND fire_at_ms <= ?1 \
                     ORDER BY fire_at_ms ASC, created_at_ms ASC",
                )
                .map_err(|e| format!("Không truy vấn được hẹn giờ đến hạn: {e}"))?;
            let due_rows = stmt
                .query_map(rusqlite::params![now_ms], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                })
                .map_err(|e| format!("Không đọc được danh sách hẹn giờ đến hạn: {e}"))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("Lỗi đọc bản ghi hẹn giờ: {e}"))?;
            drop(stmt);

            let mut fired = Vec::with_capacity(due_rows.len());
            for (id, kind, label, fire_at_ms) in due_rows {
                let updated = conn
                    .execute(
                        "UPDATE timers SET status = 'fired', fired_at_ms = ?1 \
                         WHERE id = ?2 AND status = 'active'",
                        rusqlite::params![now_ms, id],
                    )
                    .map_err(|e| {
                        format!("Không cập nhật trạng thái fired cho timer '{id}': {e}")
                    })?;
                if updated == 1 {
                    fired.push((id, kind, label, fire_at_ms));
                }
            }
            Ok(fired)
        })
        .await?;

    let mut events = Vec::with_capacity(claimed.len());
    for (id, kind, label, fire_at_ms) in claimed {
        let cup_detail = format_cup_timer_fired_detail(&id, &kind, &label);
        let event = TimerFiredEvent {
            id,
            kind,
            label,
            fire_at_ms,
            fired_at_ms: now_ms,
            cup_connected,
            cup_device_id: if cup_connected {
                cup_device_id.clone()
            } else {
                None
            },
            cup_detail,
        };
        tracing::info!(
            timer_id = %event.id,
            kind = %event.kind,
            cup_connected = event.cup_connected,
            cup_device_id = ?event.cup_device_id,
            cup_detail = %event.cup_detail,
            "Hẹn giờ/báo thức đã đến hạn"
        );
        publish_timer_event(event.clone());
        events.push(event);
    }

    Ok(events)
}

fn configured_tick_ms() -> u64 {
    std::env::var(TIMER_TICK_MS_ENV)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|v| v.clamp(MIN_TIMER_TICK_MS, MAX_TIMER_TICK_MS))
        .unwrap_or(DEFAULT_TIMER_TICK_MS)
}

/// Quét đồng thời hẹn giờ/báo thức (K27) và công việc đến hạn (K71) trong cùng một nhịp,
/// dùng chung trạng thái kết nối Cốc và kênh thông báo [`publish_timer_event`] (K27/K64).
pub async fn tick_all_due_with_cup(
    db: &DatabasePool,
    now_ms: i64,
    cup_connected: bool,
    cup_device_id: Option<String>,
) -> Result<Vec<TimerFiredEvent>, String> {
    let mut events =
        tick_due_timers_with_cup(db, now_ms, cup_connected, cup_device_id.clone()).await?;
    let task_events =
        crate::commands::task::tick_due_tasks_with_cup(db, now_ms, cup_connected, cup_device_id)
            .await?;
    events.extend(task_events);
    Ok(events)
}

/// Chạy vòng lặp nền quét các hẹn giờ/báo thức (K27) và công việc đến hạn (K71) trong SQLite.
/// Gọi từ `boot::spawn_background_services`; dừng sạch khi `JoinHandle::abort()` lúc tắt lõi.
pub fn spawn_timer_loop(state: Arc<AppState>) -> tokio::task::JoinHandle<()> {
    let tick_ms = configured_tick_ms();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_millis(tick_ms));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            let now = now_ms();
            if let Err(err) = tick_due_timers(&state.db, now).await {
                tracing::warn!("Vòng đếm giờ gặp lỗi đọc/cập nhật SQLite: {err}");
            }
            if let Err(err) = crate::commands::task::tick_due_tasks(&state.db, now).await {
                tracing::warn!("Vòng đếm giờ gặp lỗi kiểm tra hạn công việc: {err}");
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn dat_liet_ke_va_kiem_hop_le_payload() {
        let db = DatabasePool::new_in_memory().expect("in-memory db");
        let base_ms = 1_760_000_000_000_i64;

        let t1 = set_timer(
            &db,
            json!({
                "id": "timer_tea",
                "duration_secs": 300,
                "label": "Pha trà"
            }),
            base_ms,
        )
        .await
        .expect("set countdown timer");
        assert_eq!(t1.id, "timer_tea");
        assert_eq!(t1.kind, "timer");
        assert_eq!(t1.label, "Pha trà");
        assert_eq!(t1.duration_ms, Some(300_000));
        assert_eq!(t1.fire_at_ms, base_ms + 300_000);
        assert_eq!(t1.status, "active");

        let a1 = set_timer(
            &db,
            json!({
                "id": "alarm_morning",
                "fire_at_ms": base_ms + 60_000,
                "label": "Dậy học"
            }),
            base_ms,
        )
        .await
        .expect("set alarm");
        assert_eq!(a1.kind, "alarm");
        assert_eq!(a1.duration_ms, None);

        // Sắp xếp theo fire_at_ms tăng dần: alarm_morning (60s) đứng trước timer_tea (300s)
        let active = list_timers(&db, false, base_ms + 10_000)
            .await
            .expect("list active");
        assert_eq!(active.len(), 2);
        assert_eq!(active[0].id, "alarm_morning");
        assert_eq!(active[0].remaining_ms, 50_000);
        assert_eq!(active[1].id, "timer_tea");
        assert_eq!(active[1].remaining_ms, 290_000);

        // Kiểm tra từ chối đầu vào sai (fail-closed)
        assert!(
            set_timer(&db, json!({ "duration_secs": 0 }), base_ms)
                .await
                .is_err()
        );
        assert!(
            set_timer(&db, json!({ "duration_secs": -5 }), base_ms)
                .await
                .is_err()
        );
        assert!(
            set_timer(&db, json!({ "fire_at_ms": base_ms - 1 }), base_ms)
                .await
                .is_err()
        );
        assert!(
            set_timer(
                &db,
                json!({ "duration_secs": 10, "fire_at_ms": base_ms + 10_000 }),
                base_ms
            )
            .await
            .is_err()
        );
        assert!(
            set_timer(&db, json!({ "id": "bad/id", "duration_secs": 10 }), base_ms)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn huy_hen_gio_khong_kich_khi_den_han() {
        let db = DatabasePool::new_in_memory().expect("in-memory db");
        let base_ms = 1_760_000_000_000_i64;

        set_timer(
            &db,
            json!({ "id": "cancel_me", "duration_secs": 60, "label": "Huỷ thử" }),
            base_ms,
        )
        .await
        .expect("set timer");

        assert!(
            cancel_timer(&db, "cancel_me", base_ms + 5_000)
                .await
                .expect("cancel active timer")
        );

        // Huỷ lại lần 2 phải báo lỗi
        assert!(
            cancel_timer(&db, "cancel_me", base_ms + 6_000)
                .await
                .is_err()
        );

        // Danh sách active rỗng, include_inactive giữ lịch sử cancelled
        assert!(
            list_timers(&db, false, base_ms + 6_000)
                .await
                .unwrap()
                .is_empty()
        );
        let all = list_timers(&db, true, base_ms + 6_000).await.unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].status, "cancelled");
        assert_eq!(all[0].cancelled_at_ms, Some(base_ms + 5_000));

        // Quá hạn vẫn không được phát sự kiện
        let fired = tick_due_timers_with_cup(&db, base_ms + 120_000, true, Some("cup-1".into()))
            .await
            .expect("tick");
        assert!(fired.is_empty());
    }

    #[tokio::test]
    async fn het_gio_phat_su_kien_dung_mot_lan_va_gan_trang_thai_coc() {
        let db = DatabasePool::new_in_memory().expect("in-memory db");
        let base_ms = 1_760_000_000_000_i64;
        let mut rx = subscribe_timer_events();

        set_timer(
            &db,
            json!({
                "id": "due_cup_1",
                "duration_ms": 5_000,
                "label": "Tắt bếp|khẩn"
            }),
            base_ms,
        )
        .await
        .expect("set timer");

        // Trước hạn: 0 sự kiện
        let early = tick_due_timers_with_cup(&db, base_ms + 4_999, true, Some("cup-pi-1".into()))
            .await
            .expect("tick early");
        assert!(early.is_empty());

        // Đúng hạn khi Cốc đang nối: phát đúng 1 sự kiện với cup_connected=true và cup_detail chuẩn
        let fired = tick_due_timers_with_cup(&db, base_ms + 5_000, true, Some("cup-pi-1".into()))
            .await
            .expect("tick due");
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].id, "due_cup_1");
        assert!(fired[0].cup_connected);
        assert_eq!(fired[0].cup_device_id.as_deref(), Some("cup-pi-1"));
        assert_eq!(
            fired[0].cup_detail,
            "timer_fired:due_cup_1|timer|Tắt bếpkhẩn"
        );

        // Kênh broadcast nhận đúng sự kiện đó (bỏ qua sự kiện test song song nếu có)
        let mut received = None;
        for _ in 0..16 {
            if let Ok(ev) = rx.try_recv()
                && ev.id == "due_cup_1"
            {
                received = Some(ev);
                break;
            }
        }
        assert_eq!(received.as_ref(), Some(&fired[0]));

        // Tick lặp lại lần 2: idempotent, không bắn trùng
        let again = tick_due_timers_with_cup(&db, base_ms + 10_000, true, Some("cup-pi-1".into()))
            .await
            .expect("tick second");
        assert!(again.is_empty());
    }

    #[tokio::test]
    async fn bao_thuc_con_nguyen_sau_khi_khoi_dong_lai_db_tam() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = dir.path().join("k27_restart_timers.sqlite");
        let db_path_str = db_path.to_string_lossy().to_string();
        let base_ms = 1_760_000_000_000_i64;
        let alarm_fire_ms = base_ms + 180_000;

        // Phiên 1: đặt báo thức rồi tắt hẳn DB (mô phỏng khởi động lại lõi)
        {
            let db1 = DatabasePool::new(&db_path_str).expect("open db1");
            let saved = set_timer(
                &db1,
                json!({
                    "id": "alarm_persist_1",
                    "fire_at_ms": alarm_fire_ms,
                    "label": "Họp nhóm sáng"
                }),
                base_ms,
            )
            .await
            .expect("save alarm in session 1");
            assert_eq!(saved.kind, "alarm");
            db1.flush().await.expect("flush wal");
        }

        // Phiên 2: mở lại cùng tệp SQLite trên đĩa -> báo thức vẫn còn và vẫn nổ khi đến giờ
        {
            let db2 = DatabasePool::new(&db_path_str).expect("reopen db2");
            let listed = list_timers(&db2, false, base_ms + 60_000)
                .await
                .expect("list after restart");
            assert_eq!(listed.len(), 1);
            assert_eq!(listed[0].id, "alarm_persist_1");
            assert_eq!(listed[0].kind, "alarm");
            assert_eq!(listed[0].label, "Họp nhóm sáng");
            assert_eq!(listed[0].fire_at_ms, alarm_fire_ms);
            assert_eq!(listed[0].remaining_ms, 120_000);

            let fired = tick_due_timers_with_cup(&db2, alarm_fire_ms, false, None)
                .await
                .expect("fire persisted alarm");
            assert_eq!(fired.len(), 1);
            assert_eq!(fired[0].id, "alarm_persist_1");
            assert!(!fired[0].cup_connected);
            assert_eq!(fired[0].cup_device_id, None);
            assert_eq!(
                fired[0].cup_detail,
                "timer_fired:alarm_persist_1|alarm|Họp nhóm sáng"
            );
        }
    }
}
