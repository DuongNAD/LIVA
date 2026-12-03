//! Miền lệnh `consent:*` — công tắc đồng ý, thống kê và xoá lịch sử quan sát thụ động (U20).
//!
//! - `consent:get`: đọc trạng thái `{ granted, updatedAt, active, pausedReason }`.
//! - `consent:grant`: bật quan sát thụ động (ghi nguyên tử `paths::data_dir()/consent.json` + đánh thức collector).
//! - `consent:revoke`: tắt fail-closed trong RAM ngay lập tức (`revoked_in_ram = true`, `active = false`,
//!   tăng epoch), cố gắng ghi nguyên tử `consent.json`, **và luôn** xoá sạch toàn bộ bảng
//!   `visual_observations` ở mức byte (`PRAGMA secure_delete = ON` + `PRAGMA wal_checkpoint(TRUNCATE)`).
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
        "diskWarning": crate::consent::pending_disk_warning(&crate::consent::consent_file_path()),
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

/// Đường thu hồi fail-closed dùng chung cho `consent:revoke` (tách `path` + `runtime` để test cách ly).
///
/// Bất biến: bật chốt thu hồi trong RAM ngay lập tức và **luôn chạy `purge_observations`** bất kể
/// kết quả ghi tệp `consent.json` trên đĩa (tránh tình trạng tệp chỉ-đọc làm bỏ qua bước xoá DB).
pub async fn revoke_and_purge_at_with_runtime(
    state: &Arc<AppState>,
    path: std::path::PathBuf,
    runtime: Arc<crate::consent::ConsentRuntimeState>,
) -> Result<Value, String> {
    let runtime_for_disk = Arc::clone(&runtime);
    let path_for_disk = path.clone();
    let disk_res = tokio::task::spawn_blocking(move || {
        crate::consent::revoke_at_with_runtime(&path_for_disk, &runtime_for_disk)
    })
    .await
    .map_err(|e| format!("consent revoke task lỗi: {e}"))?;

    if let Some(ref err) = disk_res.disk_error {
        tracing::error!(
            "[Consent] ghi tệp thu hồi thất bại nhưng đã khoá fail-closed trong RAM và tiếp tục purge DB: {err}"
        );
    }

    let report = purge_observations(state).await?;
    Ok(json!({
        "granted": false,
        "updatedAt": disk_res.state.updated_at_unix,
        "active": crate::consent::is_capture_active_for_with_runtime(&path, &runtime),
        "pausedReason": Value::Null,
        "purgedRows": report.deleted_rows,
        "walTruncated": report.wal_truncated,
        "diskPersisted": disk_res.disk_persisted,
        "diskWarning": disk_res.disk_error,
    }))
}

/// Đường thu hồi dùng chung cho `consent:revoke` với trạng thái runtime toàn cục.
pub async fn revoke_and_purge_at(
    state: &Arc<AppState>,
    path: std::path::PathBuf,
) -> Result<Value, String> {
    revoke_and_purge_at_with_runtime(state, path, crate::consent::global_runtime()).await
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
                "diskWarning": crate::consent::pending_disk_warning(&crate::consent::consent_file_path()),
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
