//! Miền lệnh `consent:*` — công tắc đồng ý, thống kê và xoá lịch sử quan sát thụ động (U20).
//!
//! - `consent:get`: đọc trạng thái `{ stateSeq, granted, updatedAt, active, pausedReason, diskWarning }`.
//! - `consent:grant`: bật quan sát thụ động (ghi nguyên tử `consent.json` tại đường dẫn tuyệt đối đã ghim
//!   lúc boot + xoá chốt tồn đọng DB + đánh thức collector).
//! - `consent:revoke`: tắt fail-closed trong RAM ngay lập tức (`revoked_in_ram = true`, `active = false`,
//!   tăng epoch), cố gắng ghi nguyên tử `consent.json` (và lưu chốt dự phòng xuống tệp đánh dấu +
//!   bảng SQLite `visual_consent_guard` nếu đĩa lỗi), **và luôn** xoá sạch toàn bộ bảng
//!   `visual_observations` ở mức byte (`PRAGMA secure_delete = ON` + `PRAGMA wal_checkpoint(TRUNCATE)`).
//! - `consent:stats`: trả trạng thái đồng ý kèm thống kê dung lượng đang dùng (`rows`, `totalBytes`).
//! - `consent:purge`: xoá sạch bảng `visual_observations` ở mức byte mà không đổi cờ đồng ý.

use crate::AppState;
use crate::visual_memory::store;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

fn current_unix_i64() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn resolve_disk_warning(
    state: &Arc<AppState>,
    path: Option<&Path>,
    runtime: &crate::consent::ConsentRuntimeState,
) -> Option<String> {
    runtime
        .disk_warning()
        .or_else(|| path.and_then(crate::consent::pending_disk_warning))
        .or_else(|| {
            state
                .db
                .writer
                .get()
                .ok()
                .and_then(|conn| store::read_db_pending_revoke(&conn).ok())
                .flatten()
        })
}

/// Đóng gói trạng thái thành JSON cho UI với `state_seq` đã chụp **TRƯỚC** khi đọc đĩa/cờ
/// (tránh gắn số thứ tự tương lai lên trạng thái cũ nếu `grant`/`revoke` chạy xen giữa).
fn to_json_with_seq(
    state: &Arc<AppState>,
    path: Option<&Path>,
    runtime: &crate::consent::ConsentRuntimeState,
    consent_state: &crate::consent::ObservationConsent,
    state_seq: u64,
) -> Value {
    let active =
        path.is_some_and(|p| crate::consent::is_capture_active_for_with_runtime(p, runtime));
    let paused = if consent_state.granted && runtime.is_paused_game_mode() {
        Some("game_mode")
    } else {
        None
    };
    json!({
        "stateSeq": state_seq,
        "granted": consent_state.granted,
        "updatedAt": consent_state.updated_at_unix,
        "active": active,
        "pausedReason": paused,
        "diskWarning": resolve_disk_warning(state, path, runtime),
    })
}

/// Đọc ảnh chụp trạng thái consent cho `consent:get` / kiểm thử cách ly:
/// **LUÔN chụp `state_seq = runtime.state_seq()` TRƯỚC khi đọc tệp đĩa và các cờ trạng thái**
/// (chặn race gắn `stateSeq` mới hơn lên trạng thái cũ nếu `grant`/`revoke` diễn ra đồng thời).
pub fn read_consent_snapshot_at_with_runtime<F>(
    state: &Arc<AppState>,
    path: Option<&Path>,
    runtime: &crate::consent::ConsentRuntimeState,
    after_seq_hook: F,
) -> Value
where
    F: FnOnce(),
{
    let state_seq = runtime.state_seq();
    after_seq_hook();
    let consent_state = path
        .map(|p| crate::consent::load_effective_from(p, runtime))
        .unwrap_or_default();
    to_json_with_seq(state, path, runtime, &consent_state, state_seq)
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

async fn write_db_pending_revoke(state: &Arc<AppState>, reason: String) -> Result<(), String> {
    let ts = current_unix_i64();
    state
        .db
        .spawn_writer(move |conn| {
            store::set_db_pending_revoke(conn, &reason, ts).map_err(|e| {
                rusqlite::Error::ToSqlConversionFailure(Box::new(std::io::Error::other(e)))
            })
        })
        .await
        .map_err(|e| e.to_string())
}

async fn clear_db_pending_revoke(state: &Arc<AppState>) {
    if let Err(err) = state
        .db
        .spawn_writer(|conn| {
            store::clear_db_pending_revoke(conn).map_err(|e| {
                rusqlite::Error::ToSqlConversionFailure(Box::new(std::io::Error::other(e)))
            })
        })
        .await
    {
        tracing::warn!("[Consent] không xoá được chốt thu hồi dự phòng trong DB: {err}");
    }
}

/// Đường thu hồi fail-closed dùng chung cho `consent:revoke` (tách `path` + `runtime` để test cách ly).
///
/// Bất biến: bật chốt thu hồi trong RAM ngay lập tức, thử ghi bền vững theo chuỗi 3 lớp
/// (`consent.json` → tệp đánh dấu `.revoked.pending` → bảng SQLite `visual_consent_guard`),
/// cảnh báo tường minh nếu cả 3 lớp đều lỗi, và **luôn chạy `purge_observations`** bất kể
/// kết quả ghi tệp trên đĩa (tránh tình trạng tệp chỉ-đọc làm bỏ qua bước xoá DB).
pub async fn revoke_and_purge_at_with_runtime(
    state: &Arc<AppState>,
    path: Option<PathBuf>,
    runtime: Arc<crate::consent::ConsentRuntimeState>,
) -> Result<Value, String> {
    let (
        revoke_seq,
        updated_at_unix,
        disk_persisted,
        marker_persisted,
        db_backup_persisted,
        disk_warning,
    ) = if let Some(ref p) = path {
        let runtime_for_disk = Arc::clone(&runtime);
        let path_for_disk = p.clone();
        let disk_res = tokio::task::spawn_blocking(move || {
            crate::consent::revoke_at_with_runtime(&path_for_disk, &runtime_for_disk)
        })
        .await
        .map_err(|e| format!("consent revoke task lỗi: {e}"))?;

        if disk_res.disk_persisted {
            clear_db_pending_revoke(state).await;
            (
                disk_res.state_seq,
                disk_res.state.updated_at_unix,
                true,
                false,
                false,
                None,
            )
        } else {
            let raw_err = disk_res
                .disk_error
                .clone()
                .unwrap_or_else(|| "lỗi ghi tệp consent.json".to_string());
            tracing::error!(
                "[Consent] ghi tệp thu hồi thất bại nhưng đã khoá fail-closed trong RAM và tiếp tục lưu chốt DB + purge: {raw_err}"
            );
            let db_res = write_db_pending_revoke(state, raw_err.clone()).await;
            let db_backup_ok = db_res.is_ok();
            let (final_seq, final_warning) = if disk_res.marker_persisted {
                (disk_res.state_seq, Some(raw_err))
            } else if db_backup_ok {
                let msg = format!(
                    "Không ghi được {} và tệp đánh dấu (chỉ-đọc); đã lưu chốt thu hồi an toàn trong cơ sở dữ liệu cục bộ để giữ nguyên sau khởi động lại.",
                    p.display()
                );
                let seq = runtime.emit_state_with_warning(false, false, false, Some(msg.clone()));
                (seq, Some(msg))
            } else {
                let db_err = db_res.err().unwrap_or_default();
                let msg = format!(
                    "{} (lỗi đĩa: {}; lỗi DB dự phòng: {})",
                    crate::consent::UNPERSISTED_REVOKE_WARNING,
                    raw_err,
                    db_err
                );
                let seq = runtime.emit_state_with_warning(false, false, false, Some(msg.clone()));
                (seq, Some(msg))
            };
            (
                final_seq,
                disk_res.state.updated_at_unix,
                false,
                disk_res.marker_persisted,
                db_backup_ok,
                final_warning,
            )
        }
    } else {
        let _ = runtime.mark_revoked_in_ram();
        let reason =
            "Không xác định được đường dẫn tuyệt đối cho consent.json lúc thu hồi".to_string();
        let db_res = write_db_pending_revoke(state, reason.clone()).await;
        let db_backup_ok = db_res.is_ok();
        let final_warning = if db_backup_ok {
            format!(
                "{reason}; đã khoá thu hồi trong RAM và lưu chốt dự phòng trong cơ sở dữ liệu cục bộ."
            )
        } else {
            format!(
                "{} ({}; lỗi DB dự phòng: {})",
                crate::consent::UNPERSISTED_REVOKE_WARNING,
                reason,
                db_res.err().unwrap_or_default()
            )
        };
        let final_seq =
            runtime.emit_state_with_warning(false, false, false, Some(final_warning.clone()));
        (
            final_seq,
            Some(current_unix_i64().max(0) as u64),
            false,
            false,
            db_backup_ok,
            Some(final_warning),
        )
    };

    let report = match purge_observations(state).await {
        Ok(r) => r,
        Err(purge_err) => {
            if !disk_persisted && !marker_persisted && !db_backup_persisted {
                return Err(format!(
                    "{} (đồng thời xoá bảng quan sát thất bại: {purge_err})",
                    crate::consent::UNPERSISTED_REVOKE_WARNING
                ));
            }
            return Err(purge_err);
        }
    };
    let active = path
        .as_deref()
        .is_some_and(|p| crate::consent::is_capture_active_for_with_runtime(p, &runtime));
    Ok(json!({
        "stateSeq": revoke_seq,
        "granted": false,
        "updatedAt": updated_at_unix,
        "active": active,
        "pausedReason": Value::Null,
        "purgedRows": report.deleted_rows,
        "walTruncated": report.wal_truncated,
        "diskPersisted": disk_persisted,
        "markerPersisted": marker_persisted,
        "dbBackupPersisted": db_backup_persisted,
        "diskWarning": disk_warning,
    }))
}

/// Đường thu hồi dùng chung cho `consent:revoke` với trạng thái runtime toàn cục.
pub async fn revoke_and_purge_at(
    state: &Arc<AppState>,
    path: Option<PathBuf>,
) -> Result<Value, String> {
    revoke_and_purge_at_with_runtime(state, path, crate::consent::global_runtime()).await
}

pub async fn handle(state: Arc<AppState>, verb: &str, _payload: Value) -> Result<Value, String> {
    // I/O file chạy trong spawn_blocking: đọc/ghi đĩa không được chẹn runtime.
    match verb {
        "get" => {
            let runtime = crate::consent::global_runtime();
            // Chụp `state_seq` TRƯỚC khi đọc đĩa/cờ để không bao giờ gắn `stateSeq` tương lai lên dữ liệu cũ.
            let state_seq = runtime.state_seq();
            let path = crate::consent::consent_file_path();
            let consent_state = tokio::task::spawn_blocking(crate::consent::load)
                .await
                .map_err(|e| format!("consent get task lỗi: {e}"))?;
            Ok(to_json_with_seq(
                &state,
                path.as_deref(),
                &runtime,
                &consent_state,
                state_seq,
            ))
        }
        "grant" => {
            let runtime = crate::consent::global_runtime();
            let path = crate::consent::consent_file_path();
            let (consent_state, state_seq) =
                tokio::task::spawn_blocking(crate::consent::grant_with_seq)
                    .await
                    .map_err(|e| format!("consent grant task lỗi: {e}"))??;
            clear_db_pending_revoke(&state).await;
            Ok(to_json_with_seq(
                &state,
                path.as_deref(),
                &runtime,
                &consent_state,
                state_seq,
            ))
        }
        "revoke" => {
            let path = crate::consent::consent_file_path();
            let res = revoke_and_purge_at(&state, path).await?;
            tracing::info!("[Consent] quan sát thụ động BỊ TẮT và đã xoá sạch lịch sử quan sát");
            Ok(res)
        }
        "stats" => {
            let runtime = crate::consent::global_runtime();
            // Chụp `state_seq` TRƯỚC khi đọc đĩa/DB để đồng bộ nhân quả với kênh `consent:changed`.
            let state_seq = runtime.state_seq();
            let path = crate::consent::consent_file_path();
            let consent_state = tokio::task::spawn_blocking(crate::consent::load)
                .await
                .map_err(|e| format!("consent stats task lỗi: {e}"))?;
            let st = read_observation_stats(&state).await?;
            let active = path
                .as_deref()
                .is_some_and(|p| crate::consent::is_capture_active_for_with_runtime(p, &runtime));
            let paused = if consent_state.granted && runtime.is_paused_game_mode() {
                Some("game_mode")
            } else {
                None
            };
            Ok(json!({
                "stateSeq": state_seq,
                "granted": consent_state.granted,
                "updatedAt": consent_state.updated_at_unix,
                "active": active,
                "pausedReason": paused,
                "diskWarning": resolve_disk_warning(&state, path.as_deref(), &runtime),
                "rows": st.rows,
                "totalBytes": st.total_bytes,
                "oldestTsUnix": st.oldest_ts_unix,
                "newestTsUnix": st.newest_ts_unix,
            }))
        }
        "purge" => {
            let state_seq = crate::consent::state_seq();
            let report = purge_observations(&state).await?;
            Ok(json!({
                "stateSeq": state_seq,
                "deletedRows": report.deleted_rows,
                "walTruncated": report.wal_truncated,
            }))
        }
        _ => Err(format!("Lệnh consent không rõ: consent:{verb}")),
    }
}
