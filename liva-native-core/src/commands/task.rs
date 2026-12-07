//! Miền công việc (task) — CRUD trên bảng `tasks`.
//!
//! Tách khỏi `handle_command` 26/07/2026 (B1 bước 4). Bốn nhánh, đều là SQL
//! thuần trên một bảng duy nhất, đều chạy trong `spawn_blocking` vì `rusqlite`
//! là API chặn.
//!
//! **`task_plan_chat` KHÔNG thuộc đây** dù tên bắt đầu bằng `task`: nó gọi LLM
//! một lượt để sinh kế hoạch, không đụng bảng `tasks`, và sẽ theo miền `llm`.
//! Đây đúng là loại nhầm lẫn mà định tuyến theo tiền tố chuỗi sẽ mắc, còn danh
//! sách tên khai tường minh thì không.

use crate::AppState;
use crate::commands::timer::{
    MAX_LABEL_CHARS, TimerFiredEvent, format_cup_timer_fired_detail, publish_timer_event,
};
use crate::db::DatabasePool;
use serde_json::{Map, Value, json};
use std::sync::Arc;

const OWNED: &[&str] = &["get_tasks", "add_task", "delete_task", "update_task"];

/// Trần thời điểm hạn công việc hợp lệ (01/01/2100 UTC, UNIX giây) tránh tràn khi đổi sang ms.
pub const MAX_TASK_DUE_AT_SECS: i64 = 4_102_444_800;

/// Lệnh này có thuộc miền task không.
pub fn owns(command: &str) -> bool {
    OWNED.contains(&command)
}

pub async fn handle(state: Arc<AppState>, command: &str, payload: Value) -> Result<Value, String> {
    match command {
        "get_tasks" => get_tasks(state).await,
        "add_task" => add_task(state, payload).await,
        "delete_task" => delete_task(state, payload).await,
        "update_task" => update_task(state, payload).await,
        _ => Err(format!("Unknown command: {command}")),
    }
}

/// Giây UNIX. Gộp từ hai bản sao y hệt trong `add_task`/`update_task`.
fn bay_gio() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

/// Đọc `payload[key]` bắt buộc là chuỗi.
fn chuoi_bat_buoc(payload: &Value, key: &str) -> Result<String, String> {
    payload[key]
        .as_str()
        .ok_or_else(|| format!("Missing '{key}' in payload"))
        .map(str::to_string)
}

/// Kiểm tra trạng thái công việc đã hoàn tất hay chưa (khớp chuẩn hoá ở `TaskManager.vue`).
pub fn is_task_done_status(status: &str) -> bool {
    matches!(
        status.trim().to_ascii_lowercase().as_str(),
        "done" | "completed" | "finished"
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DueAtPatch {
    /// Trường hạn vắng mặt trong `updates` → giữ nguyên giá trị hiện có.
    Keep,
    /// Người dùng xoá hạn (`null` hoặc `""`).
    Clear,
    /// Người dùng đặt hoặc đổi hạn sang mốc UNIX giây mới.
    Set(i64),
}

fn parse_due_at_value(raw: &Value) -> Result<Option<i64>, String> {
    match raw {
        Value::Null => Ok(None),
        Value::String(s) if s.trim().is_empty() => Ok(None),
        Value::Number(num) => {
            let secs = num
                .as_i64()
                .ok_or_else(|| "'dueAt'/'due_at' phải là mốc UNIX giây nguyên dương".to_string())?;
            if secs <= 0 || secs > MAX_TASK_DUE_AT_SECS {
                return Err(format!(
                    "'dueAt'/'due_at' phải nằm trong khoảng 1..={MAX_TASK_DUE_AT_SECS}"
                ));
            }
            Ok(Some(secs))
        }
        _ => Err("'dueAt'/'due_at' phải là mốc UNIX giây nguyên dương hoặc null".to_string()),
    }
}

fn parse_due_at_patch_from_map(map: &Map<String, Value>) -> Result<DueAtPatch, String> {
    let camel = map.get("dueAt");
    let snake = map.get("due_at");
    match (camel, snake) {
        (None, None) => Ok(DueAtPatch::Keep),
        (Some(v), None) | (None, Some(v)) => match parse_due_at_value(v)? {
            Some(ts) => Ok(DueAtPatch::Set(ts)),
            None => Ok(DueAtPatch::Clear),
        },
        (Some(vc), Some(vs)) => {
            let pc = parse_due_at_value(vc)?;
            let ps = parse_due_at_value(vs)?;
            if pc != ps {
                return Err(
                    "Không truyền đồng thời 'dueAt' và 'due_at' với hai giá trị khác nhau"
                        .to_string(),
                );
            }
            match pc {
                Some(ts) => Ok(DueAtPatch::Set(ts)),
                None => Ok(DueAtPatch::Clear),
            }
        }
    }
}

fn parse_optional_due_at(payload: &Value) -> Result<Option<i64>, String> {
    let Some(map) = payload.as_object() else {
        return Ok(None);
    };
    match parse_due_at_patch_from_map(map)? {
        DueAtPatch::Keep | DueAtPatch::Clear => Ok(None),
        DueAtPatch::Set(ts) => Ok(Some(ts)),
    }
}

fn format_task_due_label(title: &str) -> String {
    let clean: String = title
        .chars()
        .filter(|c| !c.is_control() && *c != '|')
        .collect::<String>();
    let trimmed = clean.trim();
    let full = if trimmed.is_empty() {
        "Công việc đến hạn".to_string()
    } else {
        format!("Đến hạn: {trimmed}")
    };
    full.chars().take(MAX_LABEL_CHARS).collect()
}

pub(crate) async fn get_tasks_from_db(db: &DatabasePool) -> Result<Value, String> {
    let results = db
        .spawn_reader(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT id, title, description, status, priority, result, created_at, updated_at, \
                        due_at, due_reminded_at \
                 FROM tasks",
            )?;

            let rows = stmt.query_map([], |row| {
                Ok(json!({
                    "id": row.get::<_, String>(0)?,
                    "title": row.get::<_, String>(1)?,
                    "description": row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    "status": row.get::<_, Option<String>>(3)?.unwrap_or_else(|| "pending".to_string()),
                    "priority": row.get::<_, Option<String>>(4)?.unwrap_or_else(|| "medium".to_string()),
                    "result": row.get::<_, Option<String>>(5)?.unwrap_or_default(),
                    "createdAt": row.get::<_, i64>(6)?,
                    "updatedAt": row.get::<_, i64>(7)?,
                    "dueAt": row.get::<_, Option<i64>>(8)?,
                    "dueRemindedAt": row.get::<_, Option<i64>>(9)?,
                }))
            })?;

            let mut list = Vec::new();
            for r in rows {
                list.push(r?);
            }
            Ok(list)
        })
        .await?;

    Ok(json!({ "tasks": results }))
}

async fn get_tasks(state: Arc<AppState>) -> Result<Value, String> {
    get_tasks_from_db(&state.db).await
}

pub(crate) async fn add_task_to_db(db: &DatabasePool, payload: Value) -> Result<Value, String> {
    let title = chuoi_bat_buoc(&payload, "title")?;
    let description = payload["description"].as_str().unwrap_or("").to_string();
    let priority = payload["priority"].as_str().unwrap_or("medium").to_string();
    let status = payload["status"].as_str().unwrap_or("pending").to_string();
    let due_at = parse_optional_due_at(&payload)?;

    let id = match payload.get("id").and_then(|v| v.as_str()) {
        Some(id_str) => id_str.to_string(),
        None => rand::random::<u64>().to_string(),
    };

    let now = bay_gio();
    let id_clone = id.clone();
    db.writer_actor
        .execute(move |conn| {
            conn.execute(
                "INSERT INTO tasks (id, title, description, status, priority, result, created_at, \
                 updated_at, due_at, due_reminded_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, NULL)",
                rusqlite::params![
                    id_clone,
                    title,
                    description,
                    status,
                    priority,
                    "",
                    now,
                    now,
                    due_at
                ],
            )
            .map(|_| ())
            .map_err(|e| format!("Failed to insert task: {}", e))
        })
        .await?;

    Ok(json!({ "success": true, "id": id, "dueAt": due_at }))
}

async fn add_task(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    add_task_to_db(&state.db, payload).await
}

async fn delete_task(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let id = chuoi_bat_buoc(&payload, "id")?;

    state
        .db
        .writer_actor
        .execute(move |conn| {
            conn.execute("DELETE FROM tasks WHERE id = ?1", rusqlite::params![id])
                .map(|_| ())
                .map_err(|e| format!("Failed to delete task: {}", e))
        })
        .await?;

    Ok(json!({ "success": true }))
}

pub(crate) async fn update_task_in_db(db: &DatabasePool, payload: Value) -> Result<Value, String> {
    let id = chuoi_bat_buoc(&payload, "id")?;
    let updates = payload["updates"]
        .as_object()
        .cloned()
        .ok_or_else(|| "Missing or invalid 'updates' object".to_string())?;
    let due_patch = parse_due_at_patch_from_map(&updates)?;

    db.writer_actor
        .execute(move |conn| {
            let update_task_fn = |target_conn: &rusqlite::Connection| -> Result<(), String> {
                // Đọc giá trị hiện tại trong một scope lồng, để `stmt` bị drop trước
                // `tx.commit()`.
                let current: (String, String, String, String, String, Option<i64>, Option<i64>) = {
                    let mut stmt = target_conn
                        .prepare(
                            "SELECT title, description, status, priority, result, due_at, due_reminded_at \
                             FROM tasks WHERE id = ?1",
                        )
                        .map_err(|e| format!("Failed to prepare select query: {}", e))?;

                    stmt.query_row(rusqlite::params![id], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                            row.get::<_, Option<String>>(2)?
                                .unwrap_or_else(|| "pending".to_string()),
                            row.get::<_, Option<String>>(3)?
                                .unwrap_or_else(|| "medium".to_string()),
                            row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                            row.get::<_, Option<i64>>(5)?,
                            row.get::<_, Option<i64>>(6)?,
                        ))
                    })
                    .map_err(|e| format!("Task not found: {}", e))?
                };

                // Trường vắng trong `updates` = GIỮ NGUYÊN giá trị cũ, không phải xoá.
                let giu = |key: &str, cu: String| {
                    updates
                        .get(key)
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                        .unwrap_or(cu)
                };
                let title = giu("title", current.0);
                let description = giu("description", current.1);
                let status = giu("status", current.2);
                let priority = giu("priority", current.3);
                let result = giu("result", current.4);

                let (due_at, due_reminded_at) = match due_patch {
                    DueAtPatch::Keep => (current.5, current.6),
                    DueAtPatch::Clear => (None, None),
                    DueAtPatch::Set(new_due) => {
                        if current.5 == Some(new_due) {
                            (Some(new_due), current.6)
                        } else {
                            // Đổi sang mốc hạn mới → đặt lại cờ nhắc để nhắc đúng một lần ở hạn mới.
                            (Some(new_due), None)
                        }
                    }
                };

                target_conn
                    .execute(
                        "UPDATE tasks SET title = ?1, description = ?2, status = ?3, priority = ?4, \
                         result = ?5, updated_at = ?6, due_at = ?7, due_reminded_at = ?8 WHERE id = ?9",
                        rusqlite::params![
                            title,
                            description,
                            status,
                            priority,
                            result,
                            bay_gio(),
                            due_at,
                            due_reminded_at,
                            id
                        ],
                    )
                    .map_err(|e| format!("Failed to update task: {}", e))?;

                Ok(())
            };

            if conn.is_autocommit() {
                let tx = conn
                    .unchecked_transaction()
                    .map_err(|e| format!("Failed to start transaction: {}", e))?;
                update_task_fn(&tx)?;
                tx.commit()
                    .map_err(|e| format!("Failed to commit transaction: {}", e))?;
            } else {
                update_task_fn(conn)?;
            }

            Ok::<_, String>(())
        })
        .await?;

    Ok(json!({ "success": true }))
}

async fn update_task(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    update_task_in_db(&state.db, payload).await
}

/// Quét các công việc chưa hoàn tất đã tới hạn (`due_at <= now_ms / 1000` và chưa nhắc),
/// đánh dấu `due_reminded_at` nguyên tử một lần duy nhất trong SQLite và phát [`TimerFiredEvent`]
/// lên đúng kênh thông báo của K27/K64 ([`publish_timer_event`]).
///
/// Được gọi trực tiếp từ vòng lặp nền `commands::timer::spawn_timer_loop` (dùng lại vòng đếm K27,
/// không tạo vòng lặp nền mới).
pub async fn tick_due_tasks(
    db: &DatabasePool,
    now_ms: i64,
) -> Result<Vec<TimerFiredEvent>, String> {
    let cup_status = crate::cup::active_status_snapshot();
    tick_due_tasks_with_cup(
        db,
        now_ms,
        cup_status.connected,
        cup_status.active_device_id,
    )
    .await
}

/// Phiên bản tiêm trạng thái Cốc phục vụ kiểm thử tất định cho nhắc hạn công việc (K71).
pub async fn tick_due_tasks_with_cup(
    db: &DatabasePool,
    now_ms: i64,
    cup_connected: bool,
    cup_device_id: Option<String>,
) -> Result<Vec<TimerFiredEvent>, String> {
    let now_secs = now_ms / 1000;
    let claimed: Vec<(String, String, i64)> = db
        .writer_actor
        .execute(move |conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT id, title, due_at FROM tasks \
                     WHERE due_at IS NOT NULL \
                       AND due_at <= ?1 \
                       AND due_reminded_at IS NULL \
                       AND LOWER(TRIM(COALESCE(status, 'pending'))) NOT IN ('done', 'completed', 'finished') \
                     ORDER BY due_at ASC, created_at ASC",
                )
                .map_err(|e| format!("Không truy vấn được công việc đến hạn: {e}"))?;

            let due_rows = stmt
                .query_map(rusqlite::params![now_secs], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                })
                .map_err(|e| format!("Không đọc được danh sách công việc đến hạn: {e}"))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("Lỗi đọc bản ghi công việc đến hạn: {e}"))?;
            drop(stmt);

            let mut reminded = Vec::with_capacity(due_rows.len());
            for (id, title, due_at) in due_rows {
                let updated = conn
                    .execute(
                        "UPDATE tasks SET due_reminded_at = ?1 \
                         WHERE id = ?2 AND due_at = ?3 AND due_reminded_at IS NULL \
                           AND LOWER(TRIM(COALESCE(status, 'pending'))) NOT IN ('done', 'completed', 'finished')",
                        rusqlite::params![now_secs, id, due_at],
                    )
                    .map_err(|e| {
                        format!("Không đánh dấu đã nhắc hạn cho công việc '{id}': {e}")
                    })?;
                if updated == 1 {
                    reminded.push((id, title, due_at));
                }
            }
            Ok(reminded)
        })
        .await?;

    let mut events = Vec::with_capacity(claimed.len());
    for (task_id, title, due_at_secs) in claimed {
        let event_id = format!("task_due:{task_id}:{due_at_secs}");
        let kind = "alarm".to_string();
        let label = format_task_due_label(&title);
        let cup_detail = format_cup_timer_fired_detail(&event_id, &kind, &label);
        let event = TimerFiredEvent {
            id: event_id,
            kind,
            label,
            fire_at_ms: due_at_secs.saturating_mul(1000),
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
            task_id = %task_id,
            due_at = due_at_secs,
            event_id = %event.id,
            cup_connected = event.cup_connected,
            "Công việc đã đến hạn — phát thông báo nhắc một lần"
        );
        publish_timer_event(event.clone());
        events.push(event);
    }

    Ok(events)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::timer::{set_timer, subscribe_timer_events, tick_all_due_with_cup};

    /// `owns()` phải khớp đúng tập lệnh mà `handle()` xử lý — lệch nhau thì một
    /// lệnh có thật rơi vào nhánh `_` và trả "Unknown command".
    #[test]
    fn owns_dung_bon_lenh_va_khong_om_lenh_khac() {
        assert_eq!(OWNED.len(), 4);
        for name in OWNED {
            assert!(owns(name));
        }
        // `task_plan_chat` bắt đầu bằng "task" nhưng KHÔNG thuộc miền này —
        // đây là ca mà định tuyến theo tiền tố sẽ bắt nhầm.
        assert!(!owns("task_plan_chat"), "task_plan_chat thuộc miền llm");
        assert!(!owns("get_config"));
    }

    #[test]
    fn chuoi_bat_buoc_neu_tenkhop_thi_lay_duoc_va_thieu_thi_bao_ten() {
        let p = json!({ "id": "abc" });
        assert_eq!(chuoi_bat_buoc(&p, "id").unwrap(), "abc");
        let err = chuoi_bat_buoc(&p, "title").unwrap_err();
        assert!(
            err.contains("title"),
            "thông điệp phải nêu tên trường: {err}"
        );
    }

    #[test]
    fn k71_migration_adds_due_columns_to_legacy_tasks_table_idempotently() {
        let dir = std::env::temp_dir().join(format!(
            "liva_k71_mig_{}_{}",
            std::process::id(),
            rand::random::<u64>()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("legacy.db");

        // Tạo DB có bảng `tasks` cũ 8 cột trước K71 (không có due_at, due_reminded_at).
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE tasks (
                    id TEXT PRIMARY KEY,
                    title TEXT NOT NULL,
                    description TEXT DEFAULT '',
                    status TEXT DEFAULT 'pending',
                    priority TEXT DEFAULT 'medium',
                    result TEXT DEFAULT '',
                    created_at INTEGER NOT NULL,
                    updated_at INTEGER NOT NULL
                );
                INSERT INTO tasks (id, title, description, status, priority, result, created_at, updated_at)
                VALUES ('legacy-1', 'Việc cũ trước K71', '', 'pending', 'medium', '', 1700000000, 1700000000);",
            )
            .unwrap();
        }

        // Mở bằng DatabasePool::new lần 1 và lần 2 → tự nâng cấp idempotent, giữ nguyên dòng cũ.
        let pool1 = DatabasePool::new(&db_path).expect("mở và nâng cấp DB cũ");
        let conn = pool1.readers.get().unwrap();
        let row: (String, Option<i64>, Option<i64>) = conn
            .query_row(
                "SELECT title, due_at, due_reminded_at FROM tasks WHERE id = 'legacy-1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .expect("dòng cũ phải còn nguyên với hai cột mới NULL");
        assert_eq!(row.0, "Việc cũ trước K71");
        assert_eq!(row.1, None);
        assert_eq!(row.2, None);
        drop(conn);
        drop(pool1);

        // Chạy mở lại lần 2 xác nhận idempotent 100%.
        let _pool2 = DatabasePool::new(&db_path).expect("mở lại DB đã có cột due_at phải sạch");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn k71_dat_doi_xoa_han_va_tu_choi_han_khong_hop_le() {
        let db = DatabasePool::new_in_memory().expect("in-memory db");

        // 1. Đặt hạn khi add_task (camelCase dueAt)
        let added = add_task_to_db(
            &db,
            json!({
                "id": "t-due-1",
                "title": "Nộp báo cáo tuần",
                "priority": "high",
                "dueAt": 1_800_000_000_i64
            }),
        )
        .await
        .expect("add_task với dueAt phải thành công");
        assert_eq!(added["dueAt"], json!(1_800_000_000_i64));

        // 2. Từ chối giá trị hạn sai (<=0, chuỗi rác, xung đột dueAt vs due_at)
        assert!(
            add_task_to_db(&db, json!({ "title": "Sai âm", "dueAt": -5 }))
                .await
                .is_err()
        );
        assert!(
            add_task_to_db(&db, json!({ "title": "Sai chuỗi", "dueAt": "ngay-mai" }))
                .await
                .is_err()
        );
        assert!(
            add_task_to_db(
                &db,
                json!({ "title": "Lệch 2 khoá", "dueAt": 1_800_000_000_i64, "due_at": 1_800_000_100_i64 })
            )
            .await
            .is_err()
        );

        // 3. update_task không truyền dueAt → GIỮ NGUYÊN hạn cũ
        update_task_in_db(
            &db,
            json!({ "id": "t-due-1", "updates": { "title": "Nộp báo cáo quý" } }),
        )
        .await
        .unwrap();
        let list = get_tasks_from_db(&db).await.unwrap();
        let tasks = list["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0]["title"], "Nộp báo cáo quý");
        assert_eq!(tasks[0]["dueAt"], json!(1_800_000_000_i64));

        // 4. Đổi hạn sang mốc mới (hỗ trợ cả snake_case due_at)
        update_task_in_db(
            &db,
            json!({ "id": "t-due-1", "updates": { "due_at": 1_800_003_600_i64 } }),
        )
        .await
        .unwrap();
        let list2 = get_tasks_from_db(&db).await.unwrap();
        assert_eq!(list2["tasks"][0]["dueAt"], json!(1_800_003_600_i64));

        // 5. Xoá hạn bằng null
        update_task_in_db(
            &db,
            json!({ "id": "t-due-1", "updates": { "dueAt": null } }),
        )
        .await
        .unwrap();
        let list3 = get_tasks_from_db(&db).await.unwrap();
        assert!(list3["tasks"][0]["dueAt"].is_null());
        assert!(list3["tasks"][0]["dueRemindedAt"].is_null());
    }

    #[tokio::test]
    async fn k71_nhac_dung_mot_lan_khi_toi_han_khong_nhac_task_da_xong_va_dung_chung_vong_k27() {
        let db = DatabasePool::new_in_memory().expect("in-memory db");
        let base_secs: i64 = 1_750_000_000;

        // Task 1: pending, tới hạn tại base_secs + 60
        add_task_to_db(
            &db,
            json!({
                "id": "t-remind",
                "title": "Gửi slide cho nhóm",
                "status": "pending",
                "dueAt": base_secs + 60
            }),
        )
        .await
        .unwrap();

        // Task 2: đã xong (done / completed / finished) dù quá hạn cũng KHÔNG BAO GIỜ được nhắc
        for (idx, st) in ["done", "completed", "FINISHED"].iter().enumerate() {
            add_task_to_db(
                &db,
                json!({
                    "id": format!("t-done-{idx}"),
                    "title": format!("Việc đã xong {idx}"),
                    "status": st,
                    "dueAt": base_secs - 10
                }),
            )
            .await
            .unwrap();
        }

        // Task 3: không đặt hạn → không bao giờ nhắc
        add_task_to_db(
            &db,
            json!({ "id": "t-nodue", "title": "Việc không hạn", "status": "pending" }),
        )
        .await
        .unwrap();

        // Trước hạn → chưa nhắc gì
        let before = tick_due_tasks_with_cup(&db, (base_secs + 59) * 1000, false, None)
            .await
            .unwrap();
        assert!(before.is_empty(), "chưa tới hạn không được nhắc");

        // Tới hạn → nhắc ĐÚNG 1 lần qua đúng đường TimerFiredEvent (K27/K64)
        let mut rx = subscribe_timer_events();
        let at_due = tick_due_tasks_with_cup(
            &db,
            (base_secs + 60) * 1000,
            true,
            Some("cup-pi-1".to_string()),
        )
        .await
        .unwrap();
        assert_eq!(at_due.len(), 1);
        assert_eq!(
            at_due[0].id,
            format!("task_due:t-remind:{}", base_secs + 60)
        );
        assert_eq!(at_due[0].kind, "alarm");
        assert!(at_due[0].label.contains("Gửi slide cho nhóm"));
        assert!(at_due[0].cup_connected);
        assert_eq!(at_due[0].cup_device_id.as_deref(), Some("cup-pi-1"));

        // Kiểm tra kênh broadcast K27/K64 nhận đúng sự kiện vừa phát
        let mut got_broadcast = false;
        for _ in 0..16 {
            match rx.try_recv() {
                Ok(ev) if ev.id == at_due[0].id => {
                    got_broadcast = true;
                    break;
                }
                Ok(_) => continue,
                Err(_) => break,
            }
        }
        assert!(
            got_broadcast,
            "sự kiện nhắc hạn task phải đi qua đúng kênh broadcast K27/K64"
        );

        // Quét lại lần 2 & lần 3 sau đó → tuyệt đối KHÔNG nhắc lặp
        let repeat1 = tick_due_tasks_with_cup(&db, (base_secs + 120) * 1000, false, None)
            .await
            .unwrap();
        assert!(repeat1.is_empty(), "không được nhắc lặp cùng một hạn");

        // Đổi sang hạn mới (base_secs + 300) → đặt lại due_reminded_at, nhắc đúng 1 lần khi tới hạn mới
        update_task_in_db(
            &db,
            json!({ "id": "t-remind", "updates": { "dueAt": base_secs + 300 } }),
        )
        .await
        .unwrap();

        // Đồng thời tạo 1 hẹn giờ K27 cùng tới hạn để chứng minh 1 nhịp `tick_all_due_with_cup`
        // (móc vào vòng lặp K27) xử lý cả hai mà không cần vòng lặp nền mới.
        set_timer(
            &db,
            json!({ "id": "tmr_k71_shared", "duration_secs": 10, "label": "Pha trà" }),
            (base_secs + 290) * 1000,
        )
        .await
        .unwrap();

        let combined = tick_all_due_with_cup(&db, (base_secs + 300) * 1000, false, None)
            .await
            .unwrap();
        assert_eq!(
            combined.len(),
            2,
            "một nhịp vòng đếm K27 phải kích cả timer đến hạn lẫn task đến hạn mới"
        );
        assert!(combined.iter().any(|e| e.id == "tmr_k71_shared"));
        assert!(
            combined
                .iter()
                .any(|e| e.id == format!("task_due:t-remind:{}", base_secs + 300))
        );

        // Nhịp kế tiếp rỗng hoàn toàn
        let after = tick_all_due_with_cup(&db, (base_secs + 360) * 1000, false, None)
            .await
            .unwrap();
        assert!(after.is_empty());
    }
}
