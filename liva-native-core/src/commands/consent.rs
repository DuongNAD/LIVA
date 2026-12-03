//! Miền lệnh `consent:*` — công tắc đồng ý, thống kê và xoá lịch sử quan sát thụ động (U20).
//!
//! - `consent:get`: đọc trạng thái `{ granted, updatedAt, active, pausedReason }`.
//! - `consent:grant`: bật quan sát thụ động (lưu `data/consent.json` + tăng `CONSENT_EPOCH`).
//! - `consent:revoke`: tắt ngay lập tức (`active = false`, tăng `CONSENT_EPOCH`) **và** xoá sạch
//!   toàn bộ bảng `visual_observations` ở mức byte (`PRAGMA secure_delete = ON` +
//!   `PRAGMA wal_checkpoint(TRUNCATE)`).
//! - `consent:stats`: trả trạng thái đồng ý kèm thống kê dung lượng đang dùng (`rows`, `totalBytes`).
//! - `consent:purge`: xoá sạch bảng `visual_observations` ở mức byte mà không đổi cờ đồng ý.

use crate::AppState;
use crate::visual_memory::store;
use serde_json::{Value, json};
use std::sync::Arc;

fn paused_reason(state: &crate::consent::ObservationConsent) -> Option<&'static str> {
    if state.granted && crate::consent::is_paused_game_mode() {
        Some("game_mode")
    } else {
        None
    }
}

/// Đóng gói trạng thái thành JSON cho UI. `active` phản ánh trạng thái chạy thật
/// (fail-closed theo đĩa) tách bạch với `granted`.
fn to_json(state: &crate::consent::ObservationConsent) -> Value {
    json!({
        "granted": state.granted,
        "updatedAt": state.updated_at_unix,
        "active": crate::consent::is_capture_active(),
        "pausedReason": paused_reason(state),
    })
}

async fn purge_observations(
    state: &Arc<AppState>,
) -> Result<crate::visual_memory::PurgeReport, String> {
    state
        .db
        .spawn_writer(|conn| {
            store::purge_all_observations(conn).map_err(|e| {
                rusqlite::Error::ToSqlConversionFailure(Box::new(std::io::Error::other(e)))
            })
        })
        .await
        .map_err(|e| format!("consent purge lỗi: {e}"))
}

async fn read_observation_stats(
    state: &Arc<AppState>,
) -> Result<crate::visual_memory::ObservationStats, String> {
    state
        .db
        .spawn_writer(|conn| {
            store::stats(conn).map_err(|e| {
                rusqlite::Error::ToSqlConversionFailure(Box::new(std::io::Error::other(e)))
            })
        })
        .await
        .map_err(|e| format!("consent stats lỗi: {e}"))
}

/// Đường thu hồi dùng chung cho `consent:revoke` (tách `path` để test cách ly không chạm `data/consent.json`).
pub async fn revoke_and_purge_at(
    state: &Arc<AppState>,
    path: std::path::PathBuf,
) -> Result<Value, String> {
    let consent_state = tokio::task::spawn_blocking(move || crate::consent::revoke_at(&path))
        .await
        .map_err(|e| format!("consent revoke task lỗi: {e}"))??;
    let report = purge_observations(state).await?;
    Ok(json!({
        "granted": consent_state.granted,
        "updatedAt": consent_state.updated_at_unix,
        "active": crate::consent::is_capture_active(),
        "pausedReason": Value::Null,
        "purgedRows": report.deleted_rows,
        "walTruncated": report.wal_truncated,
    }))
}

pub async fn handle(state: Arc<AppState>, verb: &str, _payload: Value) -> Result<Value, String> {
    // I/O file chạy trong spawn_blocking: đọc/ghi đĩa không được chẹn runtime.
    match verb {
        "get" => {
            let consent_state = tokio::task::spawn_blocking(crate::consent::load)
                .await
                .map_err(|e| format!("consent get task lỗi: {e}"))?;
            Ok(to_json(&consent_state))
        }
        "grant" => {
            let consent_state = tokio::task::spawn_blocking(crate::consent::grant)
                .await
                .map_err(|e| format!("consent grant task lỗi: {e}"))??;
            Ok(to_json(&consent_state))
        }
        "revoke" => {
            let path = crate::consent::consent_file_path();
            let res = revoke_and_purge_at(&state, path).await?;
            tracing::info!("[Consent] quan sát thụ động BỊ TẮT và đã xoá sạch lịch sử quan sát");
            Ok(res)
        }
        "stats" => {
            let consent_state = tokio::task::spawn_blocking(crate::consent::load)
                .await
                .map_err(|e| format!("consent stats task lỗi: {e}"))?;
            let st = read_observation_stats(&state).await?;
            Ok(json!({
                "granted": consent_state.granted,
                "updatedAt": consent_state.updated_at_unix,
                "active": crate::consent::is_capture_active(),
                "pausedReason": paused_reason(&consent_state),
                "rows": st.rows,
                "totalBytes": st.total_bytes,
                "oldestTsUnix": st.oldest_ts_unix,
                "newestTsUnix": st.newest_ts_unix,
            }))
        }
        "purge" => {
            let report = purge_observations(&state).await?;
            Ok(json!({
                "deletedRows": report.deleted_rows,
                "walTruncated": report.wal_truncated,
            }))
        }
        _ => Err(format!("Lệnh consent không rõ: consent:{verb}")),
    }
}
