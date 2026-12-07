//! Lệnh IPC của sổ báo cáo Lyra: `reports:list`, `reports:mark_read`.
//! Chỉ cửa sổ dashboard được gọi (xem `authorization::DASHBOARD_COMMANDS`).

use crate::AppState;
use crate::crypto::FactRead;
use crate::db::reports as store;
use crate::reports::{ReportLevel, export_daily_summary_to_vault, obsidian_daily_enabled};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

const OWNED: &[&str] = &[
    "reports:list",
    "reports:mark_read",
    "reports:refresh_learning",
    "reports:export_daily_summary",
];
const DEFAULT_LIMIT: u64 = 50;
const MAX_LIMIT: u64 = 200;

pub fn owns(command: &str) -> bool {
    OWNED.contains(&command)
}

pub async fn handle(state: Arc<AppState>, command: &str, payload: Value) -> Result<Value, String> {
    match command {
        "reports:list" => list(state, payload).await,
        "reports:mark_read" => mark_read(state, payload).await,
        // Đọc Sirius/Vega (chỉ công cụ đọc) rồi ghi báo cáo; lỗi từng nguồn nằm
        // trong `errors` của kết quả chứ không làm lệnh thất bại.
        "reports:refresh_learning" => Ok(crate::reports::learning_hub::refresh(&state)
            .await
            .to_json()),
        "reports:export_daily_summary" => export_daily_summary(state, payload).await,
        _ => Err(format!("Unknown command: {command}")),
    }
}

async fn list(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let limit = payload
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_LIMIT)
        .clamp(1, MAX_LIMIT) as u32;
    let unread_only = payload
        .get("unread_only")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let level_filter: Option<String> = match payload.get("level") {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") {
                None
            } else {
                let parsed = ReportLevel::parse(trimmed).ok_or_else(|| {
                    format!(
                        "Mức báo cáo không hợp lệ: '{trimmed}' (chỉ nhận info, important, urgent)"
                    )
                })?;
                Some(parsed.as_str().to_string())
            }
        }
        Some(_) => {
            return Err("Trường 'level' phải là chuỗi (info, important, urgent)".to_string());
        }
    };

    let st = state.clone();
    let rows = tokio::task::spawn_blocking(move || {
        let conn = st
            .db
            .readers
            .get()
            .map_err(|e| format!("Không lấy được kết nối đọc: {e}"))?;
        store::list_filtered(&conn, limit, unread_only, level_filter.as_deref())
            .map_err(|e| format!("Không đọc được báo cáo: {e}"))
    })
    .await
    .map_err(|e| format!("Tác vụ chặn panic: {e}"))??;

    let reports: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            let (body, locked) = match r.body {
                None => (Value::Null, false),
                Some(bytes) => match String::from_utf8(bytes) {
                    Ok(cipher) => match state.crypto.read_fact(&cipher) {
                        FactRead::Ok(plain) => (Value::String(plain), false),
                        FactRead::Locked { .. } => (Value::Null, true),
                    },
                    Err(_) => (Value::Null, true),
                },
            };
            json!({
                "id": r.id,
                "createdAt": r.created_at,
                "kind": r.kind,
                "level": r.level,
                "title": r.title,
                "body": body,
                "locked": locked,
                "source": r.source,
                "readAt": r.read_at,
                "pushedAt": r.pushed_at,
            })
        })
        .collect();
    Ok(json!({
        "reports": reports,
        "cupAnnounceEnabled": crate::cup::announce::cup_announce_enabled(),
    }))
}

async fn mark_read(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let all = payload.get("all").and_then(Value::as_bool).unwrap_or(false);
    let id = if all {
        None
    } else {
        Some(
            payload
                .get("id")
                .and_then(Value::as_i64)
                .ok_or_else(|| "Thiếu 'id' (hoặc 'all': true) trong payload".to_string())?,
        )
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    let changed = state
        .db
        .writer_actor
        .execute(move |conn| {
            store::mark_read(conn, id, now).map_err(|e| format!("Không đánh dấu đã đọc: {e}"))
        })
        .await?;
    Ok(json!({ "updated": changed }))
}

fn configured_vault_dir() -> PathBuf {
    std::env::var("LIVA_VAULT_PATH")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(crate::paths::default_vault_path)
}

async fn export_daily_summary(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let dry_run = payload
        .get("dryRun")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let requested_date = match payload.get("date") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(crate::reports::validate_iso_date(s.trim())?),
        Some(_) => return Err("Trường 'date' phải là chuỗi YYYY-MM-DD".to_string()),
    };

    let st = state.clone();
    let (date_ymd, rows) = tokio::task::spawn_blocking(move || {
        let conn = st
            .db
            .readers
            .get()
            .map_err(|e| format!("Không lấy được kết nối đọc: {e}"))?;
        let ymd = match requested_date {
            Some(d) => d,
            None => store::local_today_ymd(&conn)
                .map_err(|e| format!("Không lấy được ngày hiện tại: {e}"))?,
        };
        let (start_ms, end_ms) = store::local_day_bounds_ms(&conn, &ymd)
            .map_err(|e| format!("Không tính được khoảng thời gian ngày {ymd}: {e}"))?;
        let rows = store::list_in_range(&conn, start_ms, end_ms, MAX_LIMIT as u32)
            .map_err(|e| format!("Không truy vấn được báo cáo ngày {ymd}: {e}"))?;
        Ok::<_, String>((ymd, rows))
    })
    .await
    .map_err(|e| format!("Tác vụ chặn panic: {e}"))??;

    let enabled = obsidian_daily_enabled();
    let vault_dir = configured_vault_dir();
    let exported = tokio::task::spawn_blocking(move || {
        export_daily_summary_to_vault(&vault_dir, &date_ymd, &rows, enabled, dry_run)
    })
    .await
    .map_err(|e| format!("Tác vụ chặn panic: {e}"))??;

    Ok(json!({
        "date": exported.date,
        "count": exported.count,
        "written": exported.written,
        "path": exported.path.map(|p| p.display().to_string()),
        "markdown": exported.markdown,
    }))
}
