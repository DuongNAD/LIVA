//! Miền bộ nhớ — facts (có mã hoá), sự kiện, vector, và tìm kiếm lai.
//!
//! Tách khỏi `handle_command` 26/07/2026 (B1 bước 6). Bảy nhánh, và là miền
//! **nặng nhất** trong sáu miền đã tách: 414 dòng, gần hết là SQL + lớp mã hoá.
//!
//! ## Vì sao dời NGUYÊN VĂN, không chẻ nhỏ như các miền trước
//!
//! Năm miền trước đủ nhỏ để vừa dời vừa gộp trùng lặp an toàn. Miền này thì
//! khác: nó chứa các bất biến bảo mật đã được vá qua nhiều vòng phản biện —
//! fail-closed khi giải mã hỏng, backup-trước-khi-ghi-đè, guard chiều 384 của
//! vector, và chốt cấm truy vấn `conversation_turn` khi không có owner scope.
//! Vừa dời vừa sửa ở đây là cách chắc chắn nhất để làm hỏng một trong số đó mà
//! test không bắt được ngay.
//!
//! Nên bước này **chỉ dời**. Việc chẻ nhỏ, nếu làm, là một commit riêng có thể
//! đọc diff mà không phải phân biệt "dòng này đổi chỗ" với "dòng này đổi nghĩa".
//!
//! ## `reset_memory` vẫn là một `Err` có chủ đích
//!
//! Xem chú thích tại nhánh: xoá sạch ký ức trải trên 17 bảng, không hoàn tác
//! được, và theo nguyên tắc của dự án thì phải thiết kế sao lưu + escrow trước.
//! Trả lỗi RÕ RÀNG còn hơn để UI quay spinner rồi im lặng hết giờ.

use crate::{AppState, db, parse_untrusted_memory_search_filter};
use serde_json::Value;
use std::sync::Arc;

const OWNED: &[&str] = &[
    "get_memory_data",
    "memory:set_fact",
    "memory:get_fact",
    "delete_memory_fact",
    "memory:delete_conversation",
    "memory:delete_subject",
    "memory:sweep_retention",
    "memory:list_conversations",
    "memory:get_conversation",
    "memory:create_conversation",
    "memory:set_conversation_pinned",
    "memory:sweep_history_retention",
    "memory:export_data",
    "consolidate_memory",
    "reset_memory",
    "memory:search_hybrid",
    "memory:upsert_vector",
];

/// Lệnh này có thuộc miền bộ nhớ không.
///
/// Không dùng `strip_prefix("memory:")`: ba lệnh `get_memory_data`,
/// `delete_memory_fact`, `reset_memory` là tên phẳng do UI đặt và đổi tên chúng
/// sẽ phá hợp đồng với client đang chạy.
pub fn owns(command: &str) -> bool {
    OWNED.contains(&command)
}

pub async fn handle(state: Arc<AppState>, command: &str, payload: Value) -> Result<Value, String> {
    match command {
        "get_memory_data" => {
            let results = tokio::task::spawn_blocking(move || {
            let conn = state
                .db
                .readers
                .get()
                .map_err(|e| format!("Failed to acquire read connection: {}", e))?;

            // 1. Query l0 from active events table (with safe legacy fallback)
            let mut l0 = Vec::new();
            if let Ok(mut stmt_events) = conn.prepare(
                "SELECT eventId, rawUserMsg, rawAiReply, timestamp FROM events ORDER BY timestamp DESC LIMIT 100"
            ) {
                if let Ok(rows) = stmt_events.query_map([], |row| {
                    Ok(serde_json::json!({
                        "id": row.get::<_, String>(0)?,
                        "userMsg": row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                        "aiReply": row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                        "timestamp": row.get::<_, i64>(3)?,
                    }))
                }) {
                    for r in rows.flatten() {
                        l0.push(r);
                    }
                }
            }
            if l0.is_empty() {
                if let Ok(mut stmt_l0) = conn.prepare(
                    "SELECT turnId, userMsg, aiReply, temporal_anchor FROM turn_layer_nodes ORDER BY temporal_anchor DESC LIMIT 100"
                ) {
                    if let Ok(rows_l0) = stmt_l0.query_map([], |row| {
                        Ok(serde_json::json!({
                            "id": row.get::<_, String>(0)?,
                            "userMsg": row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                            "aiReply": row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                            "timestamp": row.get::<_, i64>(3)?,
                        }))
                    }) {
                        for r in rows_l0.flatten() {
                            l0.push(r);
                        }
                    }
                }
            }

            // 2. Query facts
            let mut stmt_facts = conn.prepare(
                "SELECT key, value, createdAt, source, category, importance, memory_strength FROM facts"
            ).map_err(|e| format!("Prepare facts failed: {}", e))?;
            let rows_facts = stmt_facts.query_map([], |row| {
                let key: String = row.get(0)?;
                let enc_val: String = row.get(1)?;
                // FAIL-CLOSED có PHÂN LOẠI: locked=true ⇒ value LUÔN "" (không
                // rò ciphertext), UI hiện badge 🔒. Metadata (key/category…)
                // không mã hoá nên vẫn đầy đủ. `locked` là NGUỒN SỰ THẬT về
                // trạng thái khoá — KHÔNG suy từ value=="" (fact hợp lệ cũng rỗng).
                let fr = state.crypto.read_fact(&enc_val);
                let locked = fr.is_locked();
                Ok(serde_json::json!({
                    "key": key,
                    "value": fr.into_value(),
                    "locked": locked,
                    "createdAt": row.get::<_, String>(2)?,
                    "source": row.get::<_, String>(3)?,
                    "category": row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    "importance": row.get::<_, Option<f64>>(5)?.unwrap_or(0.5),
                    "memoryStrength": row.get::<_, Option<f64>>(6)?.unwrap_or(1.0),
                }))
            }).map_err(|e| format!("Query facts failed: {}", e))?;
            let mut facts = Vec::new();
            for r in rows_facts {
                facts.push(r.map_err(|e| e.to_string())?);
            }
            // KHÔNG rớt hàng locked (một fact hỏng không làm trắng viewer).
            // Đếm + WARN gộp để lỗi quan sát được ở tầng app.
            let locked_facts = facts
                .iter()
                .filter(|f| f.get("locked").and_then(|v| v.as_bool()).unwrap_or(false))
                .count();
            if locked_facts > 0 {
                tracing::warn!(
                    "get_memory_data: {locked_facts} ký ức KHÔNG giải mã được bằng khoá hiện tại \
                     (sai LIVA_ENCRYPTION_KEY?). Dữ liệu gốc còn nguyên; đặt đúng khoá để đọc lại."
                );
            }

            // 3. Query events
            let mut stmt_events = conn.prepare(
                "SELECT eventId, timestamp, phi_facts, phi_entities, psi_sentiment, psi_intent, psi_relational, rawUserMsg, rawAiReply, consolidation_status, domain, category, trace_keywords FROM events ORDER BY timestamp DESC LIMIT 100"
            ).map_err(|e| format!("Prepare events failed: {}", e))?;
            let rows_events = stmt_events.query_map([], |row| {
                let phi_facts_str: Option<String> = row.get(2)?;
                let phi_entities_str: Option<String> = row.get(3)?;
                let trace_kw_str: Option<String> = row.get(12)?;

                let phi_facts: serde_json::Value = phi_facts_str
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or(serde_json::json!([]));
                let phi_entities: serde_json::Value = phi_entities_str
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or(serde_json::json!([]));
                let trace_keywords: serde_json::Value = trace_kw_str
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or(serde_json::json!([]));

                Ok(serde_json::json!({
                    "eventId": row.get::<_, String>(0)?,
                    "timestamp": row.get::<_, i64>(1)?,
                    "rawUserMsg": row.get::<_, Option<String>>(7)?.unwrap_or_default(),
                    "rawAiReply": row.get::<_, Option<String>>(8)?.unwrap_or_default(),
                    "phi": {
                        "facts": phi_facts,
                        "entities": phi_entities
                    },
                    "psi": {
                        "sentiment": row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                        "intent": row.get::<_, Option<String>>(5)?.unwrap_or_default(),
                        "relational": row.get::<_, Option<String>>(6)?.unwrap_or_default()
                    },
                    "consolidationStatus": row.get::<_, Option<String>>(9)?.unwrap_or_else(|| "pending".to_string()),
                    "domain": row.get::<_, Option<String>>(10)?.unwrap_or_else(|| "General".to_string()),
                    "category": row.get::<_, Option<String>>(11)?.unwrap_or_else(|| "Uncategorized".to_string()),
                    "traceKeywords": trace_keywords,
                }))
            }).map_err(|e| format!("Query events failed: {}", e))?;
            let mut events = Vec::new();
            for r in rows_events {
                events.push(r.map_err(|e| e.to_string())?);
            }

            // 4. Query vectors
            let mut stmt_vectors = conn.prepare(
                "SELECT vec_id, type, content, domain, category, trace_keywords, created_at, source_event_ids FROM vectors_meta ORDER BY created_at DESC LIMIT 100"
            ).map_err(|e| format!("Prepare vectors failed: {}", e))?;
            let rows_vectors = stmt_vectors.query_map([], |row| {
                let vec_id: String = row.get(0)?;
                let trace_kw_str: Option<String> = row.get(5)?;
                let src_event_ids_str: Option<String> = row.get(7)?;

                let trace_keywords: serde_json::Value = trace_kw_str
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or(serde_json::json!([]));
                let source_event_ids: serde_json::Value = src_event_ids_str
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or(serde_json::json!([]));

                Ok(serde_json::json!({
                    "id": vec_id.clone(),
                    "vecId": vec_id,
                    "type": row.get::<_, String>(1)?,
                    "content": row.get::<_, String>(2)?,
                    "domain": row.get::<_, Option<String>>(3)?.unwrap_or_else(|| "General".to_string()),
                    "category": row.get::<_, Option<String>>(4)?.unwrap_or_else(|| "Uncategorized".to_string()),
                    "traceKeywords": trace_keywords,
                    "createdAt": row.get::<_, i64>(6)?,
                    "sourceEventIds": source_event_ids,
                }))
            }).map_err(|e| format!("Query vectors failed: {}", e))?;
            let mut vectors = Vec::new();
            for r in rows_vectors {
                vectors.push(r.map_err(|e| e.to_string())?);
            }

            Ok::<_, String>(serde_json::json!({
                "l0": l0,
                "l0_5": "",
                "facts": facts,
                "lockedFactsCount": locked_facts,
                "events": events,
                "vectors": vectors
            }))
        })
        .await
        .map_err(|e| format!("Blocking task panicked: {}", e))??;

            Ok(results)
        }
        "consolidate_memory" => {
            let batch_size = payload
                .get("batchSize")
                .and_then(Value::as_u64)
                .unwrap_or(25)
                .clamp(1, 100) as usize;
            let result = crate::memory_consolidation::consume_pending_once(
                &state.db,
                &state.crypto,
                batch_size,
            )
            .await?;
            Ok(serde_json::json!({
                "processed": result.processed,
                "consolidated": result.consolidated,
                "retried": result.retried,
                "deadLettered": result.dead_lettered,
            }))
        }
        "memory:set_fact" => {
            let fact: db::Fact = serde_json::from_value(payload)
                .map_err(|e| format!("Invalid fact payload: {}", e))?;

            let crypto = state.crypto.clone();
            state
                .db
                .writer_actor
                .execute(move |conn| {
                    db::set_fact(conn, &crypto, &fact)
                        .map_err(|e| format!("Failed to set fact: {}", e))
                })
                .await?;

            Ok(serde_json::json!({ "success": true }))
        }
        "memory:get_fact" => {
            let key = payload["key"]
                .as_str()
                .ok_or_else(|| "Missing 'key' in payload".to_string())?
                .to_string();

            let state_clone = state.clone();
            let key_clone = key.clone();
            let fact = tokio::task::spawn_blocking(move || {
                let conn = state_clone
                    .db
                    .readers
                    .get()
                    .map_err(|e| format!("Failed to acquire read connection: {}", e))?;

                let fact = db::get_fact(&conn, &state_clone.crypto, &key_clone)
                    .map_err(|e| format!("Failed to get fact: {}", e))?;

                Ok::<_, String>(fact)
            })
            .await
            .map_err(|e| format!("Blocking task panicked: {}", e))??;

            if fact.is_some() {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                // Asynchronously await touch update commit to ensure read-after-write consistency
                state
                    .db
                    .writer_actor
                    .touch_fact_access_async(key, now)
                    .await?;
            }

            match fact {
                Some(f) => Ok(serde_json::to_value(f)
                    .map_err(|e| format!("Failed to serialize fact: {e}"))?),
                None => Ok(serde_json::Value::Null),
            }
        }
        "delete_memory_fact" => {
            let key = payload["key"]
                .as_str()
                .ok_or_else(|| "Missing 'key' in payload".to_string())?
                .to_string();

            // FAIL-CLOSED (quyết định người dùng): backend TỪ CHỐI xoá một fact
            // KHÔNG giải mã được (locked) — không cho xoá thứ mình không đọc được
            // để biết nó là gì (có thể là dữ liệu quan trọng sau lưng khoá sai).
            // Guard đặt ở TẦNG LỆNH, không dựa vào confirm() của UI, nên caller
            // tự động (agent/pruning) cũng bị chặn.
            let crypto = state.crypto.clone();
            state
                .db
                .writer_actor
                .execute(move |conn| {
                    use rusqlite::OptionalExtension;
                    let existing: Option<String> = conn
                        .query_row("SELECT value FROM facts WHERE key = ?1", [&key], |r| {
                            r.get(0)
                        })
                        .optional()
                        .map_err(|e| format!("Query fact failed: {}", e))?;

                    match existing {
                        None => Ok(serde_json::json!({ "success": true, "note": "không tồn tại" })),
                        Some(v) if crypto.read_fact(&v).is_locked() => Err(format!(
                            "Không xoá được ký ức '{key}' vì đang KHOÁ (không giải mã được bằng \
                         khoá hiện tại). Đặt đúng LIVA_ENCRYPTION_KEY để đọc/xoá, hoặc dữ liệu \
                         gốc vẫn còn nguyên."
                        )),
                        Some(_) => {
                            conn.execute("DELETE FROM facts WHERE key = ?1", [&key])
                                .map_err(|e| format!("Delete fact failed: {}", e))?;
                            crate::active_recall::mark_facts_mutated();
                            Ok(serde_json::json!({ "success": true }))
                        }
                    }
                })
                .await
        }
        "memory:delete_conversation" => {
            let conversation_id = payload["conversationId"]
                .as_str()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| "Missing non-empty 'conversationId'".to_string())?
                .to_string();
            // Mặc định là dry-run. Thao tác phá hủy chỉ chạy khi caller gửi
            // `dryRun: false` rõ ràng; owner bị khóa ở local vì command plane
            // không có identity Telegram đủ tin cậy để xóa hộ dữ liệu kênh khác.
            let dry_run = payload
                .get("dryRun")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let report = state
                .db
                .writer_actor
                .execute(move |conn| {
                    db::delete_conversation(conn, "local", &conversation_id, dry_run)
                        .map_err(|e| format!("Delete conversation failed: {e}"))
                })
                .await?;

            Ok(serde_json::to_value(report)
                .map_err(|e| format!("Serialize deletion report failed: {e}"))?)
        }
        "memory:delete_subject" => {
            let dry_run = payload
                .get("dryRun")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let report = state
                .db
                .writer_actor
                .execute(move |conn| {
                    db::delete_subject(conn, "local", dry_run)
                        .map_err(|e| format!("Delete subject failed: {e}"))
                })
                .await?;

            let success = !report.dry_run && report.wal_truncated;
            let warning = (!report.dry_run && !report.wal_truncated).then_some(
                "Logical deletion completed, but SQLite WAL is still held by a reader; \
                 run maintenance/restart before claiming byte-level erasure.",
            );
            let mut value = serde_json::to_value(report)
                .map_err(|e| format!("Serialize subject deletion report failed: {e}"))?;
            if let Some(object) = value.as_object_mut() {
                object.insert("success".to_string(), Value::Bool(success));
                if let Some(warning) = warning {
                    object.insert("error".to_string(), Value::String(warning.to_string()));
                }
            }
            Ok(value)
        }
        "memory:sweep_retention" => {
            let max_age_days = payload
                .get("maxAgeDays")
                .and_then(Value::as_u64)
                .filter(|days| (1..=36_500).contains(days))
                .ok_or_else(|| {
                    "'maxAgeDays' must be an integer from 1 through 36500".to_string()
                })?;
            let batch_limit = payload
                .get("batchLimit")
                .and_then(Value::as_u64)
                .unwrap_or(10)
                .min(25) as usize;
            let dry_run = payload
                .get("dryRun")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| format!("System clock is before UNIX epoch: {e}"))?
                .as_millis() as i64;
            let age_ms = i64::try_from(max_age_days)
                .ok()
                .and_then(|days| days.checked_mul(86_400_000))
                .ok_or_else(|| "Retention age overflows milliseconds".to_string())?;
            let cutoff_ms = now_ms
                .checked_sub(age_ms)
                .ok_or_else(|| "Retention cutoff is before supported time range".to_string())?;
            let report = state
                .db
                .writer_actor
                .execute(move |conn| {
                    db::sweep_conversation_retention(conn, "local", cutoff_ms, batch_limit, dry_run)
                        .map_err(|e| format!("Retention sweep failed: {e}"))
                })
                .await?;

            serde_json::to_value(report)
                .map_err(|e| format!("Serialize retention report failed: {e}"))
        }
        "memory:list_conversations" => {
            let limit = payload
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(30)
                .clamp(1, db::history::MAX_LIST_LIMIT as u64) as usize;
            let before_updated_at_ms = payload.get("beforeUpdatedAtMs").and_then(Value::as_i64);
            let channel = payload
                .get("channel")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let encryption_status = db::history::encryption_status(&state.crypto);
            let page = tokio::task::spawn_blocking(move || {
                let conn = state
                    .db
                    .readers
                    .get()
                    .map_err(|e| format!("Failed to acquire read connection: {e}"))?;
                db::history::list_conversations(
                    &conn,
                    &state.crypto,
                    "local",
                    limit,
                    before_updated_at_ms,
                    channel.as_deref(),
                )
                .map_err(|e| format!("List conversations failed: {e}"))
            })
            .await
            .map_err(|e| format!("List conversations task failed: {e}"))??;

            let mut value = serde_json::to_value(page)
                .map_err(|e| format!("Serialize conversation list failed: {e}"))?;
            if let Some(obj) = value.as_object_mut() {
                obj.insert(
                    "encryptionStatus".to_string(),
                    Value::String(encryption_status.to_string()),
                );
            }
            Ok(value)
        }
        "memory:get_conversation" => {
            let conversation_id = payload
                .get("conversationId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "Missing non-empty 'conversationId'".to_string())?
                .to_string();
            let limit = payload
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(50)
                .clamp(1, db::history::MAX_MESSAGES_LIMIT as u64) as usize;
            let before_seq = payload.get("beforeSeq").and_then(Value::as_i64);

            let detail = tokio::task::spawn_blocking(move || {
                let conn = state
                    .db
                    .readers
                    .get()
                    .map_err(|e| format!("Failed to acquire read connection: {e}"))?;
                db::history::get_conversation(
                    &conn,
                    &state.crypto,
                    "local",
                    &conversation_id,
                    limit,
                    before_seq,
                )
                .map_err(|e| format!("Get conversation failed: {e}"))?
                .ok_or_else(|| format!("Conversation '{conversation_id}' not found"))
            })
            .await
            .map_err(|e| format!("Get conversation task failed: {e}"))??;

            serde_json::to_value(detail)
                .map_err(|e| format!("Serialize conversation detail failed: {e}"))
        }
        "memory:create_conversation" => {
            let title = payload
                .get("title")
                .and_then(Value::as_str)
                .map(str::to_string);
            let channel = match payload
                .get("channel")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_ascii_lowercase())
                .as_deref()
            {
                None | Some("") | Some("widget") => "widget".to_string(),
                Some("dashboard") => "dashboard".to_string(),
                Some("voice") => "voice".to_string(),
                Some(other) => {
                    return Err(format!(
                        "Invalid channel '{other}' for desktop create_conversation; expected 'widget', 'dashboard', or 'voice'"
                    ));
                }
            };
            let crypto = state.crypto.clone();
            let created = state
                .db
                .writer_actor
                .execute(move |conn| {
                    db::history::create_conversation(
                        conn,
                        &crypto,
                        "local",
                        None,
                        &channel,
                        title.as_deref(),
                        None,
                    )
                    .map_err(|e| format!("Create conversation failed: {e}"))
                })
                .await?;

            Ok(serde_json::json!({
                "conversationId": created.conversation_id,
                "createdAtMs": created.created_at_ms,
                "channel": created.channel,
                "title": created.title,
            }))
        }
        "memory:set_conversation_pinned" => {
            let conversation_id = payload
                .get("conversationId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "Missing non-empty 'conversationId'".to_string())?
                .to_string();
            let pinned = payload
                .get("pinned")
                .and_then(Value::as_bool)
                .ok_or_else(|| "Missing boolean 'pinned'".to_string())?;
            let conv_id_out = conversation_id.clone();
            let updated = state
                .db
                .writer_actor
                .execute(move |conn| {
                    db::history::set_conversation_pinned(conn, "local", &conversation_id, pinned)
                        .map_err(|e| format!("Set conversation pinned failed: {e}"))
                })
                .await?;
            Ok(serde_json::json!({
                "conversationId": conv_id_out,
                "pinned": pinned,
                "updated": updated,
            }))
        }
        "memory:sweep_history_retention" => {
            let max_age_days = payload
                .get("maxAgeDays")
                .and_then(Value::as_u64)
                .filter(|days| (1..=36_500).contains(days))
                .ok_or_else(|| {
                    "'maxAgeDays' must be an integer from 1 through 36500".to_string()
                })?;
            let batch_limit = payload
                .get("batchLimit")
                .and_then(Value::as_u64)
                .unwrap_or(10)
                .clamp(1, db::history::MAX_RETENTION_BATCH_LIMIT as u64)
                as usize;
            let dry_run = payload
                .get("dryRun")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| format!("System clock is before UNIX epoch: {e}"))?
                .as_millis() as i64;
            let age_ms = i64::try_from(max_age_days)
                .ok()
                .and_then(|days| days.checked_mul(86_400_000))
                .ok_or_else(|| "Retention age overflows milliseconds".to_string())?;
            let cutoff_ms = now_ms
                .checked_sub(age_ms)
                .ok_or_else(|| "Retention cutoff is before supported time range".to_string())?;
            let report = state
                .db
                .writer_actor
                .execute(move |conn| {
                    db::sweep_history_retention(conn, "local", cutoff_ms, batch_limit, dry_run)
                        .map_err(|e| format!("History retention sweep failed: {e}"))
                })
                .await?;

            serde_json::to_value(report)
                .map_err(|e| format!("Serialize history retention report failed: {e}"))
        }
        "memory:export_data" => {
            use crate::commands::memory_export::{
                ExportFormat, ExportRequest, ExportScope, export_personal_data,
            };

            let scope_raw = payload
                .get("scope")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_ascii_lowercase())
                .ok_or_else(|| "Missing 'scope' ('single' or 'all')".to_string())?;
            let (scope, default_format, default_include_facts) = match scope_raw.as_str() {
                "single" => {
                    let conv_id = payload
                        .get("conversationId")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| {
                            "Missing non-empty 'conversationId' for scope 'single'".to_string()
                        })?
                        .to_string();
                    (ExportScope::Single(conv_id), ExportFormat::Markdown, false)
                }
                "all" => (ExportScope::All, ExportFormat::Json, true),
                other => {
                    return Err(format!(
                        "Invalid export scope '{other}'; expected 'single' or 'all'"
                    ));
                }
            };
            let format = match payload.get("format").and_then(Value::as_str) {
                Some(raw) if !raw.trim().is_empty() => ExportFormat::parse(raw)?,
                _ => default_format,
            };
            let include_facts = payload
                .get("includeFacts")
                .and_then(Value::as_bool)
                .unwrap_or(default_include_facts);
            let request = ExportRequest {
                format,
                scope,
                include_facts,
            };

            let output = tokio::task::spawn_blocking(move || {
                let conn = state
                    .db
                    .readers
                    .get()
                    .map_err(|e| format!("Failed to acquire read connection: {e}"))?;
                export_personal_data(&conn, &state.crypto, &request, None)
            })
            .await
            .map_err(|e| format!("Export personal data task failed: {e}"))??;

            serde_json::to_value(output).map_err(|e| format!("Serialize export output failed: {e}"))
        }
        // Hai màn hình (SettingsView, SystemView) gửi lệnh này và chờ
        // `{success, error}`, nhưng lõi chưa từng có nhánh nào cho nó — nên UI
        // chỉ quay spinner rồi im lặng hết giờ. Trả lỗi RÕ RÀNG còn hơn im
        // lặng: người dùng biết nút không làm gì, thay vì tưởng đã xoá xong.
        //
        // Cố ý CHƯA cài thật: xoá sạch ký ức là thao tác không hoàn tác được,
        // trải trên 17 bảng (facts, vectors_meta, vec_idx, vectors_fts, events,
        // turn_layer_nodes, l3_*, agent_checkpoints, facts_locked_backup…) và
        // theo đúng nguyên tắc của dự án thì phải sao lưu + escrow trước. Đó là
        // một quyết định về mất dữ liệu, không phải một mục dọn dẹp.
        "reset_memory" => Err(
            "`reset_memory` chưa được cài đặt ở lõi. Xoá từng ký ức bằng \
         `delete_memory_fact` (Dashboard → Memory). Xoá toàn bộ cần thiết kế sao lưu \
         trước — chưa làm, không hoàn tác được."
                .to_string(),
        ),
        "memory:search_hybrid" => {
            let query_text = payload["query_text"]
                .as_str()
                .ok_or_else(|| "Missing 'query_text'".to_string())?
                .to_string();

            // Đây là command thô, chưa có identity đáng tin cậy phía server. Domain
            // do client tự khai không thể được dùng làm ranh giới conversation memory.
            let filter = parse_untrusted_memory_search_filter(&payload)?;

            // `query_vector` là TUỲ CHỌN từ 22/07/2026. Bắt client tự cấp vector
            // 384 chiều là lý do trực tiếp khiến không client nào gọi được lệnh
            // này (UI không có embedder). Thiếu thì server tự embed query_text —
            // cùng đường `embed_query` mà RAG dùng, nên kết quả nhất quán.
            let query_vector = match payload["query_vector"].as_array() {
                Some(arr) if !arr.is_empty() => {
                    let mut v = Vec::with_capacity(arr.len());
                    for x in arr {
                        v.push(
                            x.as_f64()
                                .ok_or_else(|| "Invalid float in query_vector".to_string())?
                                as f32,
                        );
                    }
                    v
                }
                _ => {
                    let engine = state.embedder.clone().ok_or_else(|| {
                        "Thieu 'query_vector' va khong co model embedding de tu tinh. \
                      Tai model vao models/embedding/ (node scripts/fetch-embedding-model.mjs) \
                      hoac tu cap vector 384 chieu."
                            .to_string()
                    })?;
                    let q = query_text.clone();
                    tokio::task::spawn_blocking(move || engine.embed_query(&q))
                        .await
                        .map_err(|e| format!("Embedding task panicked: {}", e))??
                }
            };

            let top_k = payload["top_k"].as_u64().unwrap_or(5) as usize;

            let dense_weight = payload["dense_weight"].as_f64().unwrap_or(1.0);
            let sparse_weight = payload["sparse_weight"].as_f64().unwrap_or(1.0);

            let results = tokio::task::spawn_blocking(move || {
                let conn = state
                    .db
                    .readers
                    .get()
                    .map_err(|e| format!("Failed to acquire read connection: {}", e))?;

                db::search_hybrid_vectors(
                    &conn,
                    &state.crypto,
                    &query_text,
                    &query_vector,
                    top_k,
                    &filter,
                    dense_weight,
                    sparse_weight,
                )
                .map_err(|e| format!("Hybrid search failed: {}", e))
            })
            .await
            .map_err(|e| format!("Blocking task panicked: {}", e))??;

            Ok(serde_json::to_value(results)
                .map_err(|e| format!("Failed to serialize hybrid search results: {e}"))?)
        }
        "memory:upsert_vector" => {
            let vec_id = payload["vecId"]
                .as_str()
                .ok_or_else(|| "Missing 'vecId'".to_string())?
                .to_string();
            let r#type = payload["type"]
                .as_str()
                .ok_or_else(|| "Missing 'type'".to_string())?
                .to_string();
            let content = payload["content"]
                .as_str()
                .ok_or_else(|| "Missing 'content'".to_string())?
                .to_string();

            let vector_val = payload["vector"]
                .as_array()
                .ok_or_else(|| "Missing 'vector'".to_string())?;
            let mut vector = Vec::with_capacity(vector_val.len());
            for v in vector_val {
                let f = v
                    .as_f64()
                    .ok_or_else(|| "Invalid float in vector".to_string())?
                    as f32;
                vector.push(f);
            }

            let domain = payload
                .get("domain")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let category = payload
                .get("category")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());

            let trace_keywords_val = payload.get("traceKeywords").and_then(|v| v.as_array());
            let mut trace_keywords = Vec::new();
            if let Some(arr) = trace_keywords_val {
                for v in arr {
                    if let Some(s) = v.as_str() {
                        trace_keywords.push(s.to_string());
                    }
                }
            }

            let file_target = payload
                .get("fileTarget")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());

            let source_event_ids_val = payload.get("sourceEventIds").and_then(|v| v.as_array());
            let mut source_event_ids = Vec::new();
            if let Some(arr) = source_event_ids_val {
                for v in arr {
                    if let Some(s) = v.as_str() {
                        source_event_ids.push(s.to_string());
                    }
                }
            }

            let crypto = state.crypto.clone();
            state
                .db
                .writer_actor
                .execute(move |conn| {
                    if conn.is_autocommit() {
                        let tx = conn
                            .unchecked_transaction()
                            .map_err(|e| format!("Failed to begin transaction: {e}"))?;

                        db::upsert_vector(
                            &tx,
                            &crypto,
                            &vec_id,
                            &r#type,
                            &content,
                            &vector,
                            domain.as_deref(),
                            category.as_deref(),
                            Some(&trace_keywords),
                            file_target.as_deref(),
                            Some(&source_event_ids),
                        )
                        .map_err(|e| format!("Failed to upsert vector: {e}"))?;

                        tx.commit()
                            .map_err(|e| format!("Failed to commit transaction: {e}"))
                    } else {
                        db::upsert_vector(
                            conn,
                            &crypto,
                            &vec_id,
                            &r#type,
                            &content,
                            &vector,
                            domain.as_deref(),
                            category.as_deref(),
                            Some(&trace_keywords),
                            file_target.as_deref(),
                            Some(&source_event_ids),
                        )
                        .map_err(|e| format!("Failed to upsert vector: {e}"))
                    }
                })
                .await?;

            Ok(serde_json::json!({ "success": true }))
        }
        _ => Err(format!("Unknown command: {command}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owns_dung_tam_lenh_va_khong_om_lenh_khac() {
        assert_eq!(OWNED.len(), 17);
        for name in OWNED {
            assert!(owns(name));
        }
        // Bốn tên phẳng KHÔNG có tiền tố `memory:` — `strip_prefix` sẽ bỏ sót:
        assert!(owns("get_memory_data"));
        assert!(owns("delete_memory_fact"));
        assert!(owns("memory:delete_conversation"));
        assert!(owns("memory:delete_subject"));
        assert!(owns("memory:sweep_retention"));
        assert!(owns("memory:list_conversations"));
        assert!(owns("memory:get_conversation"));
        assert!(owns("memory:create_conversation"));
        assert!(owns("memory:set_conversation_pinned"));
        assert!(owns("memory:sweep_history_retention"));
        assert!(owns("memory:export_data"));
        assert!(owns("consolidate_memory"));
        assert!(owns("reset_memory"));
        // Nhưng không ôm lệnh của miền khác:
        assert!(!owns("get_tasks"));
    }
}
