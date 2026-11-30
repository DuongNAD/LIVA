//! Lệnh IPC của sổ báo cáo Lyra: `reports:list`, `reports:mark_read`.
//! Chỉ cửa sổ dashboard được gọi (xem `authorization::DASHBOARD_COMMANDS`).

use crate::AppState;
use crate::crypto::FactRead;
use crate::db::reports as store;
use serde_json::{Value, json};
use std::sync::Arc;

const OWNED: &[&str] = &[
    "reports:list",
    "reports:mark_read",
    "reports:refresh_learning",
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

    let st = state.clone();
    let rows = tokio::task::spawn_blocking(move || {
        let conn = st
            .db
            .readers
            .get()
            .map_err(|e| format!("Không lấy được kết nối đọc: {e}"))?;
        store::list(&conn, limit, unread_only).map_err(|e| format!("Không đọc được báo cáo: {e}"))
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
    Ok(json!({ "reports": reports }))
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
