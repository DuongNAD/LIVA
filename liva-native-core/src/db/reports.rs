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

/// Danh sách mới nhất trước.
pub fn list(
    conn: &Connection,
    limit: u32,
    unread_only: bool,
) -> Result<Vec<ReportRow>, rusqlite::Error> {
    let sql = if unread_only {
        "SELECT id, created_at, kind, level, title, body, source, read_at, pushed_at \
         FROM lyra_reports WHERE read_at IS NULL ORDER BY created_at DESC, id DESC LIMIT ?1"
    } else {
        "SELECT id, created_at, kind, level, title, body, source, read_at, pushed_at \
         FROM lyra_reports ORDER BY created_at DESC, id DESC LIMIT ?1"
    };
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([limit], |r| {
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
    })?;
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
