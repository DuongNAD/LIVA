//! Sổ báo cáo riêng của Lyra (`lyra_reports`): các hàm CSDL thuần.
//!
//! Lớp này KHÔNG biết mã hoá hay đẩy tin: `body` vào đây đã là bản mã (chuỗi
//! `EncryptionEngine::encrypt`, lưu dạng BLOB), và việc xét đẩy do
//! `crate::reports` làm.

use rusqlite::{Connection, params};

/// Một dòng của sổ. `body` còn là bản mã (byte UTF-8 của chuỗi mã hoá).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportRow {
    pub id: i64,
    pub created_at: i64,
    pub kind: String,
    pub level: String,
    pub title: String,
    pub body: Option<Vec<u8>>,
    pub source: String,
    pub read_at: Option<i64>,
    pub pushed_at: Option<i64>,
}

/// Ghi một báo cáo mới, trả `id`.
pub fn insert(
    conn: &Connection,
    created_at_ms: i64,
    kind: &str,
    level: &str,
    title: &str,
    body_cipher: Option<&str>,
    source: &str,
) -> Result<i64, rusqlite::Error> {
    conn.execute(
        "INSERT INTO lyra_reports (created_at, kind, level, title, body, source) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            created_at_ms,
            kind,
            level,
            title,
            body_cipher.map(str::as_bytes),
            source
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Số tin đã đẩy thành công từ `since_ms` trở lại đây.
pub fn count_pushed_since(conn: &Connection, since_ms: i64) -> Result<i64, rusqlite::Error> {
    conn.query_row(
        "SELECT count(*) FROM lyra_reports WHERE pushed_at IS NOT NULL AND pushed_at >= ?1",
        [since_ms],
        |r| r.get(0),
    )
}

/// Đánh dấu đã đẩy.
pub fn mark_pushed(conn: &Connection, id: i64, at_ms: i64) -> Result<(), rusqlite::Error> {
    conn.execute(
        "UPDATE lyra_reports SET pushed_at = ?2 WHERE id = ?1",
        params![id, at_ms],
    )?;
    Ok(())
}

/// Gỡ dấu "đã đẩy" (giải phóng chỗ giữ khi gửi lỗi).
pub fn clear_pushed(conn: &Connection, id: i64) -> Result<(), rusqlite::Error> {
    conn.execute(
        "UPDATE lyra_reports SET pushed_at = NULL WHERE id = ?1",
        [id],
    )?;
    Ok(())
}

/// Giờ địa phương hiện tại (0–23) theo SQLite — tránh thêm dependency lịch.
pub fn local_hour(conn: &Connection) -> Result<u8, rusqlite::Error> {
    let h: i64 = conn.query_row(
        "SELECT CAST(strftime('%H', 'now', 'localtime') AS INTEGER)",
        [],
        |r| r.get(0),
    )?;
    Ok(h.clamp(0, 23) as u8)
}

/// Ngày lịch địa phương hiện tại dạng `YYYY-MM-DD` theo SQLite.
pub fn local_today_ymd(conn: &Connection) -> Result<String, rusqlite::Error> {
    conn.query_row("SELECT strftime('%Y-%m-%d', 'now', 'localtime')", [], |r| {
        r.get(0)
    })
}

/// Ranh giới `[start_ms, end_ms)` (UTC epoch ms) cho một ngày lịch địa phương `YYYY-MM-DD`.
pub fn local_day_bounds_ms(conn: &Connection, ymd: &str) -> Result<(i64, i64), rusqlite::Error> {
    let start_s: i64 = conn.query_row(
        "SELECT CAST(strftime('%s', ?1 || ' 00:00:00', 'utc') AS INTEGER)",
        [ymd],
        |r| r.get(0),
    )?;
    let end_s: i64 = conn.query_row(
        "SELECT CAST(strftime('%s', ?1 || ' 00:00:00', '+1 day', 'utc') AS INTEGER)",
        [ymd],
        |r| r.get(0),
    )?;
    Ok((start_s.saturating_mul(1000), end_s.saturating_mul(1000)))
}

fn map_report_row(r: &rusqlite::Row<'_>) -> Result<ReportRow, rusqlite::Error> {
    Ok(ReportRow {
        id: r.get(0)?,
        created_at: r.get(1)?,
        kind: r.get(2)?,
        level: r.get(3)?,
        title: r.get(4)?,
        body: r.get(5)?,
        source: r.get(6)?,
        read_at: r.get(7)?,
        pushed_at: r.get(8)?,
    })
}

/// Danh sách mới nhất trước (giữ tương thích ngược, không lọc theo `level`).
pub fn list(
    conn: &Connection,
    limit: u32,
    unread_only: bool,
) -> Result<Vec<ReportRow>, rusqlite::Error> {
    list_filtered(conn, limit, unread_only, None)
}

/// Danh sách mới nhất trước có lọc tuỳ chọn `unread_only` và `level` (`info`/`important`/`urgent`).
pub fn list_filtered(
    conn: &Connection,
    limit: u32,
    unread_only: bool,
    level: Option<&str>,
) -> Result<Vec<ReportRow>, rusqlite::Error> {
    match (unread_only, level) {
        (true, Some(lv)) => {
            let mut stmt = conn.prepare(
                "SELECT id, created_at, kind, level, title, body, source, read_at, pushed_at \
                 FROM lyra_reports WHERE read_at IS NULL AND level = ?1 \
                 ORDER BY created_at DESC, id DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![lv, limit], map_report_row)?;
            rows.collect()
        }
        (false, Some(lv)) => {
            let mut stmt = conn.prepare(
                "SELECT id, created_at, kind, level, title, body, source, read_at, pushed_at \
                 FROM lyra_reports WHERE level = ?1 \
                 ORDER BY created_at DESC, id DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![lv, limit], map_report_row)?;
            rows.collect()
        }
        (true, None) => {
            let mut stmt = conn.prepare(
                "SELECT id, created_at, kind, level, title, body, source, read_at, pushed_at \
                 FROM lyra_reports WHERE read_at IS NULL \
                 ORDER BY created_at DESC, id DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map([limit], map_report_row)?;
            rows.collect()
        }
        (false, None) => {
            let mut stmt = conn.prepare(
                "SELECT id, created_at, kind, level, title, body, source, read_at, pushed_at \
                 FROM lyra_reports ORDER BY created_at DESC, id DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map([limit], map_report_row)?;
            rows.collect()
        }
    }
}

/// Các báo cáo trong khoảng `[start_ms, end_ms)` theo thứ tự thời gian tăng dần (dùng cho tóm tắt ngày).
pub fn list_in_range(
    conn: &Connection,
    start_ms: i64,
    end_ms: i64,
    limit: u32,
) -> Result<Vec<ReportRow>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT id, created_at, kind, level, title, body, source, read_at, pushed_at \
         FROM lyra_reports WHERE created_at >= ?1 AND created_at < ?2 \
         ORDER BY created_at ASC, id ASC LIMIT ?3",
    )?;
    let rows = stmt.query_map(params![start_ms, end_ms, limit], map_report_row)?;
    rows.collect()
}

/// Đánh dấu đã đọc một tin (`Some(id)`) hoặc tất cả tin chưa đọc (`None`).
/// Trả số dòng đổi; tin đã đọc không bị ghi đè `read_at`.
pub fn mark_read(
    conn: &Connection,
    id: Option<i64>,
    now_ms: i64,
) -> Result<usize, rusqlite::Error> {
    match id {
        Some(id) => conn.execute(
            "UPDATE lyra_reports SET read_at = ?2 WHERE id = ?1 AND read_at IS NULL",
            params![id, now_ms],
        ),
        None => conn.execute(
            "UPDATE lyra_reports SET read_at = ?1 WHERE read_at IS NULL",
            [now_ms],
        ),
    }
}
