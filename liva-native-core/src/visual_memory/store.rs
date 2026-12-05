//! Tầng lưu trữ mã hoá cho bảng `visual_observations` (Migration 16, U20).
//!
//! - Mã hoá toàn bộ `process_name`, `title_enc` và `text_enc` bằng [`EncryptionEngine`]
//!   (`v2:` AES-256-GCM) để file đĩa không rò rỉ dòng thời gian sử dụng ứng dụng.
//! - **Không tạo bảng `FTS5` plaintext trên đĩa**: tìm kiếm giải mã trên RAM trong cửa sổ
//!   thời gian gần đây để đảm bảo file `.sqlite` và `.sqlite-wal` không bao giờ chứa chữ rõ.
//! - Khử trùng lặp bằng **keyed BLAKE3** (dẫn xuất từ khoá mã hoá của người dùng — không cho phép
//!   kẻ đọc đĩa không có khoá đối chiếu nội dung đoán trước), dọn theo TTL + trần dung lượng FIFO
//!   theo `id` đơn điệu (kháng lùi đồng hồ hệ thống), và xoá sạch byte-level
//!   (`PRAGMA secure_delete = ON` + `PRAGMA wal_checkpoint(TRUNCATE)`).

use super::{ObservationStats, PruneReport, PurgeReport, SanitizedObservation, StoredObservation};
use crate::crypto::{EncryptionEngine, FactRead};
use rusqlite::{Connection, OptionalExtension, params};

const KEYED_HASH_DOMAIN: &str = "liva-u20-obs-hash-v1";

/// Tính mã băm khử trùng lặp keyed-BLAKE3 gắn với khoá mã hoá của người dùng.
pub fn compute_keyed_observation_hash(
    crypto: &EncryptionEngine,
    obs: &SanitizedObservation,
) -> String {
    crypto.keyed_blake3_hex(
        KEYED_HASH_DOMAIN,
        &[
            obs.process_name.as_bytes(),
            obs.window_title.as_bytes(),
            obs.ui_text.as_bytes(),
        ],
    )
}

/// Kết quả khi ghi một quan sát đã lọc xuống SQLite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InsertOutcome {
    Inserted { id: i64, byte_len: i64 },
    SkippedDuplicate,
}

/// Ghi một quan sát đã qua bộ lọc quyền riêng tư (mã hoá toàn bộ tên tiến trình, tiêu đề & văn bản).
/// Tự bỏ qua nếu trùng `content_hash` keyed-BLAKE3 với bản ghi gần nhất.
pub fn insert_observation(
    conn: &Connection,
    crypto: &EncryptionEngine,
    obs: &SanitizedObservation,
    ts_unix: i64,
) -> Result<InsertOutcome, String> {
    let keyed_hash = compute_keyed_observation_hash(crypto, obs);
    let latest_hash: Option<String> = conn
        .query_row(
            "SELECT content_hash FROM visual_observations ORDER BY id DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| format!("kiểm tra trùng lặp visual_observations thất bại: {e}"))?;

    if latest_hash.as_deref() == Some(keyed_hash.as_str()) {
        return Ok(InsertOutcome::SkippedDuplicate);
    }

    let process_enc = crypto.encrypt(&obs.process_name)?;
    let title_enc = crypto.encrypt(&obs.window_title)?;
    let text_enc = crypto.encrypt(&obs.ui_text)?;
    let byte_len = (process_enc.len() + title_enc.len() + text_enc.len() + keyed_hash.len()) as i64;

    conn.execute(
        "INSERT INTO visual_observations \
         (ts_unix, process_name, title_enc, text_enc, content_hash, byte_len) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            ts_unix,
            process_enc,
            title_enc,
            text_enc,
            keyed_hash,
            byte_len,
        ],
    )
    .map_err(|e| format!("ghi visual_observations thất bại: {e}"))?;

    Ok(InsertOutcome::Inserted {
        id: conn.last_insert_rowid(),
        byte_len,
    })
}

/// Đọc và giải mã trên RAM các bản ghi gần nhất (mới nhất trước theo `id` đơn điệu).
pub fn list_recent_observations(
    conn: &Connection,
    crypto: &EncryptionEngine,
    limit: usize,
) -> Result<Vec<StoredObservation>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, ts_unix, process_name, title_enc, text_enc, content_hash, byte_len \
             FROM visual_observations ORDER BY id DESC LIMIT ?1",
        )
        .map_err(|e| format!("chuẩn bị truy vấn visual_observations thất bại: {e}"))?;

    let rows = stmt
        .query_map(params![limit as i64], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
            ))
        })
        .map_err(|e| format!("đọc visual_observations thất bại: {e}"))?;

    let mut out = Vec::new();
    for item in rows {
        let (id, ts_unix, process_enc, title_enc, text_enc, content_hash, byte_len) =
            item.map_err(|e| format!("giải mã hàng visual_observations thất bại: {e}"))?;
        let process_name = match crypto.read_fact(&process_enc) {
            FactRead::Ok(s) => s,
            FactRead::Locked { reason } => {
                return Err(format!("process_name bị khoá ({reason})"));
            }
        };
        let window_title = match crypto.read_fact(&title_enc) {
            FactRead::Ok(s) => s,
            FactRead::Locked { reason } => {
                return Err(format!("title_enc bị khoá ({reason})"));
            }
        };
        let ui_text = match crypto.read_fact(&text_enc) {
            FactRead::Ok(s) => s,
            FactRead::Locked { reason } => {
                return Err(format!("text_enc bị khoá ({reason})"));
            }
        };
        out.push(StoredObservation {
            id,
            ts_unix,
            process_name,
            window_title,
            ui_text,
            content_hash,
            byte_len,
        });
    }
    Ok(out)
}

/// Tìm kiếm trên RAM (không cần FTS5 plaintext trên đĩa) trong cửa sổ thời gian `ts_unix >= since_unix`.
pub fn search_recent_in_ram(
    conn: &Connection,
    crypto: &EncryptionEngine,
    query: &str,
    since_unix: i64,
    limit: usize,
) -> Result<Vec<StoredObservation>, String> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() || limit == 0 {
        return Ok(Vec::new());
    }

    let mut stmt = conn
        .prepare(
            "SELECT id, ts_unix, process_name, title_enc, text_enc, content_hash, byte_len \
             FROM visual_observations \
             WHERE ts_unix >= ?1 \
             ORDER BY id DESC",
        )
        .map_err(|e| format!("chuẩn bị tìm kiếm visual_observations thất bại: {e}"))?;

    let rows = stmt
        .query_map(params![since_unix], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
            ))
        })
        .map_err(|e| format!("duyệt tìm kiếm visual_observations thất bại: {e}"))?;

    let mut matches = Vec::new();
    for item in rows {
        let (id, ts_unix, process_enc, title_enc, text_enc, content_hash, byte_len) =
            item.map_err(|e| format!("đọc hàng tìm kiếm thất bại: {e}"))?;
        let FactRead::Ok(process_name) = crypto.read_fact(&process_enc) else {
            continue;
        };
        let FactRead::Ok(window_title) = crypto.read_fact(&title_enc) else {
            continue;
        };
        let FactRead::Ok(ui_text) = crypto.read_fact(&text_enc) else {
            continue;
        };
        if process_name.to_lowercase().contains(&needle)
            || window_title.to_lowercase().contains(&needle)
            || ui_text.to_lowercase().contains(&needle)
        {
            matches.push(StoredObservation {
                id,
                ts_unix,
                process_name,
                window_title,
                ui_text,
                content_hash,
                byte_len,
            });
            if matches.len() >= limit {
                break;
            }
        }
    }
    Ok(matches)
}

/// Đọc thống kê số dòng và dung lượng bảng `visual_observations`.
pub fn stats(conn: &Connection) -> Result<ObservationStats, String> {
    conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(byte_len), 0), MIN(ts_unix), MAX(ts_unix) \
         FROM visual_observations",
        [],
        |row| {
            Ok(ObservationStats {
                rows: row.get(0)?,
                total_bytes: row.get(1)?,
                oldest_ts_unix: row.get(2)?,
                newest_ts_unix: row.get(3)?,
            })
        },
    )
    .map_err(|e| format!("đọc thống kê visual_observations thất bại: {e}"))
}

/// Dọn bản ghi hết hạn TTL (mặc định 7 ngày) và ép trần cứng FIFO (`max_rows`, `max_bytes`).
pub fn prune_expired_and_enforce_quota(
    conn: &Connection,
    now_unix: i64,
    ttl_secs: i64,
    max_rows: i64,
    max_bytes: i64,
) -> Result<PruneReport, String> {
    let cutoff = now_unix.saturating_sub(ttl_secs.max(0));
    let expired_deleted =
        conn.execute(
            "DELETE FROM visual_observations WHERE ts_unix < ?1",
            params![cutoff],
        )
        .map_err(|e| format!("xoá bản ghi hết TTL thất bại: {e}"))? as i64;

    let mut quota_deleted = 0i64;
    let cur = stats(conn)?;

    // 1. Cắt số dòng vượt `max_rows` (FIFO theo `id` đơn điệu — không bị lệch khi lùi đồng hồ).
    if max_rows >= 0 && cur.rows > max_rows {
        let excess = cur.rows - max_rows;
        let n = conn
            .execute(
                "DELETE FROM visual_observations WHERE id IN \
                 (SELECT id FROM visual_observations ORDER BY id ASC LIMIT ?1)",
                params![excess],
            )
            .map_err(|e| format!("cắt trần số dòng visual_observations thất bại: {e}"))?
            as i64;
        quota_deleted += n;
    }

    // 2. Cắt dung lượng vượt `max_bytes` (FIFO theo `id` đơn điệu: xoá từng đợt bản ghi cũ nhất).
    if max_bytes >= 0 {
        loop {
            let st = stats(conn)?;
            if st.rows == 0 || st.total_bytes <= max_bytes {
                break;
            }
            let excess_bytes = st.total_bytes - max_bytes;
            let mut stmt = conn
                .prepare("SELECT id, byte_len FROM visual_observations ORDER BY id ASC")
                .map_err(|e| format!("truy vấn FIFO dung lượng thất bại: {e}"))?;
            let mut to_delete: Vec<i64> = Vec::new();
            let mut freed = 0i64;
            let mut rows = stmt
                .query([])
                .map_err(|e| format!("duyệt FIFO dung lượng thất bại: {e}"))?;
            while let Some(r) = rows
                .next()
                .map_err(|e| format!("đọc hàng FIFO thất bại: {e}"))?
            {
                let id: i64 = r.get(0).map_err(|e| e.to_string())?;
                let bl: i64 = r.get(1).map_err(|e| e.to_string())?;
                to_delete.push(id);
                freed += bl.max(1);
                if freed >= excess_bytes || to_delete.len() >= 512 {
                    break;
                }
            }
            drop(rows);
            drop(stmt);
            if to_delete.is_empty() {
                break;
            }
            let placeholders = vec!["?"; to_delete.len()].join(",");
            let sql = format!("DELETE FROM visual_observations WHERE id IN ({placeholders})");
            let deleted = conn
                .execute(&sql, rusqlite::params_from_iter(to_delete.iter()))
                .map_err(|e| format!("xoá FIFO dung lượng thất bại: {e}"))?
                as i64;
            quota_deleted += deleted;
            if deleted == 0 {
                break;
            }
        }
    }

    Ok(PruneReport {
        expired_deleted,
        quota_deleted,
    })
}

/// Xoá sạch toàn bộ bảng `visual_observations` ở mức byte (`PRAGMA secure_delete = ON` +
/// `PRAGMA wal_checkpoint(TRUNCATE)`), dùng khi `consent:revoke` hoặc người dùng bấm xoá lịch sử.
pub fn purge_all_observations(conn: &Connection) -> Result<PurgeReport, String> {
    conn.execute_batch("PRAGMA secure_delete = ON;")
        .map_err(|e| format!("bật secure_delete thất bại: {e}"))?;

    let deleted_rows =
        conn.execute("DELETE FROM visual_observations", [])
            .map_err(|e| format!("xoá bảng visual_observations thất bại: {e}"))? as i64;

    let wal_truncated = conn
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
            let busy: i64 = row.get(0)?;
            Ok(busy == 0)
        })
        .unwrap_or(false);

    Ok(PurgeReport {
        deleted_rows,
        wal_truncated,
    })
}

/// Lưu chốt thu hồi dự phòng vào SQLite (Migration 17, `visual_consent_guard`) khi không ghi được
/// tệp `consent.json` trên đĩa, bảo đảm sau khi khởi động lại hệ thống vẫn fail-closed ngay cả
/// khi thư mục chứa `consent.json` bị chỉ-đọc hoàn toàn.
pub fn set_db_pending_revoke(conn: &Connection, reason: &str, ts_unix: i64) -> Result<(), String> {
    conn.execute(
        "INSERT INTO visual_consent_guard (id, pending_revoke, updated_at, reason)
         VALUES (1, 1, ?1, ?2)
         ON CONFLICT(id) DO UPDATE SET
             pending_revoke = 1,
             updated_at = excluded.updated_at,
             reason = excluded.reason",
        params![ts_unix, reason],
    )
    .map_err(|e| format!("ghi chốt thu hồi dự phòng vào DB thất bại: {e}"))?;
    Ok(())
}

/// Xoá chốt thu hồi dự phòng trong SQLite sau khi `consent:grant` hoặc bước đồng bộ lại lúc boot
/// đã ghi thành công tệp `consent.json` xuống đĩa.
pub fn clear_db_pending_revoke(conn: &Connection) -> Result<(), String> {
    conn.execute(
        "UPDATE visual_consent_guard SET pending_revoke = 0, reason = NULL WHERE id = 1",
        [],
    )
    .map_err(|e| format!("xoá chốt thu hồi dự phòng trong DB thất bại: {e}"))?;
    Ok(())
}

/// Kiểm tra có chốt thu hồi dự phòng đang bật trong SQLite hay không; trả `Some(reason)` nếu có.
pub fn read_db_pending_revoke(conn: &Connection) -> Result<Option<String>, String> {
    let row: Option<(i64, Option<String>)> = conn
        .query_row(
            "SELECT pending_revoke, reason FROM visual_consent_guard WHERE id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| format!("đọc chốt thu hồi dự phòng từ DB thất bại: {e}"))?;
    match row {
        Some((flag, reason)) if flag != 0 => {
            let trimmed = reason.unwrap_or_default().trim().to_string();
            if trimmed.is_empty() {
                Ok(Some("Đã thu hồi và lưu chốt an toàn trong DB; sẽ tự đồng bộ lại consent.json khi khởi động.".to_string()))
            } else {
                Ok(Some(trimmed))
            }
        }
        _ => Ok(None),
    }
}
