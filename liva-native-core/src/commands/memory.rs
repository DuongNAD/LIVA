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
    "memory:update_fact",
    "memory:preview_profile_block",
    "delete_memory_fact",
    "memory:delete_conversation",
    "memory:delete_subject",
    "memory:sweep_retention",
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

            // 2. Query active facts (chỉ lấy hàng đang hiệu lực valid_to IS NULL AND expired_at IS NULL,
            // kèm siêu dữ liệu hồ sơ bitemporal cho K57 PR 4)
            let mut superseded_by_triple: std::collections::HashMap<(String, String, String), i64> =
                std::collections::HashMap::new();
            let mut superseded_by_key_prefix: std::collections::HashMap<String, i64> =
                std::collections::HashMap::new();
            if let Ok(mut stmt_sup) = conn.prepare(
                "SELECT subject, predicate, scope, key FROM facts WHERE superseded_by IS NOT NULL",
            ) && let Ok(rows_sup) = stmt_sup.query_map([], |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                    row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    row.get::<_, Option<String>>(2)?
                        .unwrap_or_else(|| "personal".to_string()),
                    row.get::<_, Option<String>>(3)?,
                ))
            }) {
                for (sub, pred, sc, old_key) in rows_sup.flatten() {
                    if !sub.is_empty() {
                        *superseded_by_triple.entry((sub, pred, sc)).or_insert(0) += 1;
                    } else if let Some(k) = old_key
                        && let Some((base_key, _)) = k.split_once("@superseded:")
                    {
                        *superseded_by_key_prefix
                            .entry(base_key.to_string())
                            .or_insert(0) += 1;
                    }
                }
            }

            let mut stmt_facts = conn.prepare(
                "SELECT fact_id, key, value, createdAt, source, category, importance, memory_strength,
                        subject, predicate, scope, origin, sensitivity, sourceTurnId, recorded_at
                 FROM facts
                 WHERE valid_to IS NULL AND expired_at IS NULL
                 ORDER BY recorded_at DESC, fact_id ASC"
            ).map_err(|e| format!("Prepare facts failed: {}", e))?;
            let rows_facts = stmt_facts.query_map([], |row| {
                let fact_id: String = row.get(0)?;
                let raw_key: Option<String> = row.get(1)?;
                let enc_val: String = row.get(2)?;
                let created_at_str: String = row.get::<_, Option<String>>(3)?.unwrap_or_default();
                let source_str: String = row.get::<_, Option<String>>(4)?.unwrap_or_default();
                let category: String = row.get::<_, Option<String>>(5)?.unwrap_or_default();
                let raw_importance: f64 = row.get::<_, Option<f64>>(6)?.unwrap_or(0.5);
                let importance = if raw_importance > 1.0 {
                    (raw_importance / 10.0).clamp(0.0, 1.0)
                } else {
                    raw_importance.clamp(0.0, 1.0)
                };
                let memory_strength: f64 = row.get::<_, Option<f64>>(7)?.unwrap_or(1.0);
                let subject: String = row.get::<_, Option<String>>(8)?.unwrap_or_default();
                let predicate: String = row.get::<_, Option<String>>(9)?.unwrap_or_default();
                let scope: String = row
                    .get::<_, Option<String>>(10)?
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "personal".to_string());
                let origin: String = row
                    .get::<_, Option<String>>(11)?
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "explicit".to_string());
                let sensitivity: String = row
                    .get::<_, Option<String>>(12)?
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "private".to_string());
                let source_turn_id: Option<String> = row.get(13)?;
                let recorded_at: i64 = row.get::<_, Option<i64>>(14)?.unwrap_or(0);

                let key = raw_key
                    .filter(|k| !k.trim().is_empty())
                    .unwrap_or_else(|| {
                        if !subject.is_empty() || !predicate.is_empty() {
                            db::bitemporal::canonical_fact_key(&scope, &subject, &predicate)
                        } else {
                            fact_id.clone()
                        }
                    });
                let effective_created_at = if !created_at_str.is_empty() {
                    created_at_str
                } else if recorded_at > 0 {
                    recorded_at.to_string()
                } else {
                    String::new()
                };
                let effective_source = if !source_str.is_empty() {
                    source_str
                } else {
                    origin.clone()
                };

                // FAIL-CLOSED có PHÂN LOẠI: locked=true ⇒ value LUÔN "" (không
                // rò ciphertext), UI hiện badge 🔒. Metadata (key/category…)
                // không mã hoá nên vẫn đầy đủ. `locked` là NGUỒN SỰ THẬT về
                // trạng thái khoá — KHÔNG suy từ value=="" (fact hợp lệ cũng rỗng).
                let fr = state.crypto.read_fact(&enc_val);
                let locked = fr.is_locked();
                let plain = fr.into_value();

                let sensitivity_enum = db::bitemporal::FactSensitivity::from_str(&sensitivity);
                let in_prompt_profile = !locked
                    && scope == "personal"
                    && !crate::llm::prompt::profile_block::is_excluded_from_profile_prompt(
                        &predicate,
                        &plain,
                        sensitivity_enum,
                    );
                let superseded_count = if !subject.is_empty() {
                    superseded_by_triple
                        .get(&(subject.clone(), predicate.clone(), scope.clone()))
                        .copied()
                        .unwrap_or(0)
                } else {
                    superseded_by_key_prefix.get(&key).copied().unwrap_or(0)
                };

                Ok(serde_json::json!({
                    "factId": fact_id,
                    "key": key,
                    "value": plain,
                    "locked": locked,
                    "createdAt": effective_created_at,
                    "source": effective_source,
                    "category": category,
                    "importance": importance,
                    "memoryStrength": memory_strength,
                    "subject": subject,
                    "predicate": predicate,
                    "scope": scope,
                    "origin": origin,
                    "sensitivity": sensitivity,
                    "inPromptProfile": in_prompt_profile,
                    "supersededCount": superseded_count,
                    "sourceTurnId": source_turn_id,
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
            // Giữ 100% tương thích ngược với caller cũ gửi đủ cấu trúc `db::Fact`,
            // đồng thời hỗ trợ payload hồ sơ gọn (`{ predicate/key, value, scope?, category?, origin? }`)
            // đi qua đường bitemporal + mã hoá `v2:...` (K57 PR 4).
            let explicit_origin = payload
                .get("origin")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(db::bitemporal::FactOrigin::from_str);

            if let Ok(fact) = serde_json::from_value::<db::Fact>(payload.clone()) {
                let crypto = state.crypto.clone();
                let origin_str = explicit_origin
                    .unwrap_or(db::bitemporal::FactOrigin::UserEdited)
                    .as_str()
                    .to_string();
                let key_for_origin = fact.key.clone();
                state
                    .db
                    .writer_actor
                    .execute(move |conn| {
                        db::set_fact(conn, &crypto, &fact)
                            .map_err(|e| format!("Failed to set fact: {}", e))?;
                        conn.execute(
                            "UPDATE facts SET origin = ?1 WHERE key = ?2 AND valid_to IS NULL AND expired_at IS NULL",
                            rusqlite::params![origin_str, key_for_origin],
                        )
                        .map_err(|e| format!("Failed to stamp fact origin: {}", e))?;
                        crate::active_recall::mark_facts_mutated();
                        Ok(())
                    })
                    .await?;

                return Ok(serde_json::json!({ "success": true }));
            }

            let raw_value = payload
                .get("value")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .ok_or_else(|| "Invalid fact payload: missing non-empty 'value'".to_string())?
                .to_string();
            let raw_key = payload
                .get("key")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|k| !k.is_empty())
                .map(str::to_string);
            let raw_predicate = payload
                .get("predicate")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(str::to_string);

            let predicate = match (raw_predicate, raw_key.as_deref()) {
                (Some(p), _) => p,
                (None, Some(k)) => k.rsplit(':').next().unwrap_or(k).to_string(),
                (None, None) => {
                    return Err(
                        "Invalid fact payload: requires non-empty 'predicate' or 'key'".to_string(),
                    );
                }
            };
            let subject = payload
                .get("subject")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("user")
                .to_string();
            let scope = payload
                .get("scope")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("personal")
                .to_string();
            let key = raw_key.unwrap_or_else(|| {
                db::bitemporal::canonical_fact_key(&scope, &subject, &predicate)
            });
            let category = payload
                .get("category")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .map(str::to_string)
                .or_else(|| Some("profile".to_string()));
            let origin = explicit_origin.unwrap_or(db::bitemporal::FactOrigin::UserEdited);
            let sensitivity = payload
                .get("sensitivity")
                .and_then(Value::as_str)
                .map(db::bitemporal::FactSensitivity::from_str)
                .unwrap_or_else(|| {
                    if crate::llm::prompt::profile_block::is_excluded_from_profile_prompt(
                        &predicate,
                        &raw_value,
                        db::bitemporal::FactSensitivity::Normal,
                    ) {
                        db::bitemporal::FactSensitivity::SensitivePii
                    } else {
                        db::bitemporal::FactSensitivity::Normal
                    }
                });
            let source_turn_id = payload
                .get("sourceTurnId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);

            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let crypto = state.crypto.clone();
            let key_for_resp = key.clone();

            let fact_id = state
                .db
                .writer_actor
                .execute(move |conn| {
                    use rusqlite::OptionalExtension;
                    let encrypted = crypto
                        .encrypt(&raw_value)
                        .map_err(|e| format!("Failed to encrypt fact value: {e}"))?;

                    // Tìm fact active trùng (subject, predicate, scope) hoặc key để supersede an toàn
                    let existing: Option<(String, String)> = conn
                        .query_row(
                            "SELECT fact_id, value FROM facts
                             WHERE valid_to IS NULL AND expired_at IS NULL
                               AND ((subject = ?1 AND predicate = ?2 AND scope = ?3) OR key = ?4)
                             LIMIT 1",
                            rusqlite::params![&subject, &predicate, &scope, &key],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .optional()
                        .map_err(|e| format!("Lookup existing fact failed: {e}"))?;

                    let new_fact_id = if let Some((old_fact_id, old_val)) = existing {
                        if crypto.read_fact(&old_val).is_locked() {
                            return Err(format!(
                                "Không thể ghi đè ký ức '{key}' vì bản ghi hiện tại đang KHOÁ \
                                 (không giải mã được bằng khoá hiện tại)."
                            ));
                        }
                        let new_id = db::bitemporal::atomic_supersede_fact_with_options(
                            conn,
                            &old_fact_id,
                            &encrypted,
                            "",
                            origin,
                            1.0,
                            sensitivity,
                            now_ms,
                            Some("user_set_fact"),
                            None,
                            source_turn_id.as_deref(),
                            true,
                        )
                        .map_err(|e| format!("Supersede existing fact failed: {e}"))?;
                        if let Some(ref cat) = category {
                            conn.execute(
                                "UPDATE facts SET category = ?1 WHERE fact_id = ?2",
                                rusqlite::params![cat, &new_id],
                            )
                            .map_err(|e| format!("Update fact category failed: {e}"))?;
                        }
                        new_id
                    } else {
                        let candidate = db::bitemporal::BitemporalFact {
                            fact_id: String::new(),
                            subject,
                            predicate,
                            value: encrypted,
                            object_value: String::new(),
                            scope,
                            origin,
                            confidence: 1.0,
                            importance: 7,
                            sensitivity,
                            valid_from: now_ms,
                            valid_to: None,
                            recorded_at: now_ms,
                            expired_at: None,
                            superseded_by: None,
                            reason: None,
                            supersede_reason: None,
                            category,
                            key: Some(key),
                            created_at: now_ms,
                            updated_at: now_ms,
                        };
                        db::bitemporal::insert_active_fact_with_options(
                            conn,
                            &candidate,
                            None,
                            source_turn_id.as_deref(),
                        )
                        .map_err(|e| format!("Insert active fact failed: {e}"))?
                    };

                    crate::active_recall::mark_facts_mutated();
                    Ok(new_fact_id)
                })
                .await?;

            Ok(serde_json::json!({
                "success": true,
                "factId": fact_id,
                "key": key_for_resp,
                "origin": origin.as_str(),
            }))
        }
        "memory:update_fact" => {
            let fact_id_req = payload
                .get("factId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let key_req = payload
                .get("key")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            if fact_id_req.is_none() && key_req.is_none() {
                return Err("Missing 'factId' or 'key' in payload".to_string());
            }
            let new_plain = payload
                .get("value")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "Missing non-empty 'value' in payload".to_string())?
                .to_string();
            let category_override = payload
                .get("category")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let reason = payload
                .get("reason")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("user_edited_in_dashboard")
                .to_string();

            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let crypto = state.crypto.clone();

            let result = state
                .db
                .writer_actor
                .execute(move |conn| {
                    use rusqlite::OptionalExtension;
                    let found: Option<(String, Option<String>, String, String)> =
                        if let Some(ref fid) = fact_id_req {
                            conn.query_row(
                                "SELECT fact_id, key, value, sensitivity FROM facts
                                 WHERE fact_id = ?1 AND valid_to IS NULL AND expired_at IS NULL",
                                rusqlite::params![fid],
                                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                            )
                            .optional()
                            .map_err(|e| format!("Query fact by factId failed: {e}"))?
                        } else if let Some(ref k) = key_req {
                            conn.query_row(
                                "SELECT fact_id, key, value, sensitivity FROM facts
                                 WHERE key = ?1 AND valid_to IS NULL AND expired_at IS NULL",
                                rusqlite::params![k],
                                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                            )
                            .optional()
                            .map_err(|e| format!("Query fact by key failed: {e}"))?
                        } else {
                            None
                        };

                    let (old_fact_id, old_key, old_val, old_sens_str) = found.ok_or_else(|| {
                        "Không tìm thấy ký ức đang hiệu lực để cập nhật.".to_string()
                    })?;

                    // FAIL-CLOSED: không bao giờ cho sửa/supersede bản ghi đang khoá.
                    if crypto.read_fact(&old_val).is_locked() {
                        let label = old_key.as_deref().unwrap_or(&old_fact_id);
                        return Err(format!(
                            "Không sửa được ký ức '{label}' vì đang KHOÁ (không giải mã được bằng \
                             khoá hiện tại). Đặt đúng LIVA_ENCRYPTION_KEY để đọc/sửa."
                        ));
                    }

                    let encrypted = crypto
                        .encrypt(&new_plain)
                        .map_err(|e| format!("Encrypt updated fact failed: {e}"))?;
                    let sensitivity = db::bitemporal::FactSensitivity::from_str(&old_sens_str);

                    let new_fact_id = db::bitemporal::atomic_supersede_fact_with_options(
                        conn,
                        &old_fact_id,
                        &encrypted,
                        "",
                        db::bitemporal::FactOrigin::UserEdited,
                        1.0,
                        sensitivity,
                        now_ms,
                        Some(&reason),
                        None,
                        None,
                        true,
                    )
                    .map_err(|e| format!("Supersede fact failed: {e}"))?;

                    if let Some(ref cat) = category_override {
                        conn.execute(
                            "UPDATE facts SET category = ?1 WHERE fact_id = ?2",
                            rusqlite::params![cat, &new_fact_id],
                        )
                        .map_err(|e| format!("Update category failed: {e}"))?;
                    }

                    let active_key: Option<String> = conn
                        .query_row(
                            "SELECT key FROM facts WHERE fact_id = ?1",
                            rusqlite::params![&new_fact_id],
                            |r| r.get(0),
                        )
                        .optional()
                        .map_err(|e| format!("Query updated fact key failed: {e}"))?
                        .flatten();

                    crate::active_recall::mark_facts_mutated();
                    Ok(serde_json::json!({
                        "success": true,
                        "factId": new_fact_id,
                        "supersededFactId": old_fact_id,
                        "key": active_key.or(old_key),
                        "origin": db::bitemporal::FactOrigin::UserEdited.as_str(),
                    }))
                })
                .await?;

            Ok(result)
        }
        "memory:preview_profile_block" => {
            let report = tokio::task::spawn_blocking(move || {
                let conn = state
                    .db
                    .readers
                    .get()
                    .map_err(|e| format!("Failed to acquire read connection: {e}"))?;
                let profile_path = crate::commands::config::user_profile_path();
                crate::llm::prompt::profile_block::build_profile_block_from_db(
                    &conn,
                    &state.crypto,
                    Some(&profile_path),
                )
                .map_err(|e| format!("Failed to build profile block preview: {e}"))
            })
            .await
            .map_err(|e| format!("Blocking task panicked: {e}"))??;

            let estimated_tokens = if report.char_count == 0 {
                0
            } else {
                (report.char_count as f64 / 3.0).ceil() as usize
            };

            Ok(serde_json::json!({
                "block": report.block,
                "entryCount": report.entry_count,
                "truncatedEntries": report.truncated_entries,
                "charCount": report.char_count,
                "maxChars": crate::llm::prompt::profile_block::MAX_USER_PROFILE_CHARS,
                "estimatedTokens": estimated_tokens,
                "blake3Hash": report.blake3_hash,
            }))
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
            let fact_id_req = payload
                .get("factId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let key_req = payload
                .get("key")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            if fact_id_req.is_none() && key_req.is_none() {
                return Err("Missing 'factId' or 'key' in payload".to_string());
            }
            let dry_run = payload
                .get("dryRun")
                .and_then(Value::as_bool)
                .unwrap_or(false);

            // FAIL-CLOSED (quyết định người dùng): backend TỪ CHỐI xoá một fact
            // KHÔNG giải mã được (locked) — không cho xoá thứ mình không đọc được
            // để biết nó là gì (có thể là dữ liệu quan trọng sau lưng khoá sai).
            // Guard đặt ở TẦNG LỆNH, không dựa vào confirm() của UI, nên caller
            // tự động (agent/pruning) cũng bị chặn.
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let crypto = state.crypto.clone();
            state
                .db
                .writer_actor
                .execute(move |conn| {
                    use rusqlite::OptionalExtension;
                    let existing: Option<(String, Option<String>, String)> =
                        if let Some(ref fid) = fact_id_req {
                            conn.query_row(
                                "SELECT fact_id, key, value FROM facts WHERE fact_id = ?1",
                                rusqlite::params![fid],
                                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                            )
                            .optional()
                            .map_err(|e| format!("Query fact failed: {}", e))?
                        } else if let Some(ref k) = key_req {
                            conn.query_row(
                                "SELECT fact_id, key, value FROM facts
                                 WHERE key = ?1
                                 ORDER BY CASE WHEN valid_to IS NULL AND expired_at IS NULL THEN 0 ELSE 1 END
                                 LIMIT 1",
                                rusqlite::params![k],
                                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                            )
                            .optional()
                            .map_err(|e| format!("Query fact failed: {}", e))?
                        } else {
                            None
                        };

                    match existing {
                        None => Ok(serde_json::json!({
                            "success": true,
                            "note": "không tồn tại",
                            "deletedFacts": 0,
                            "deletedEvidenceLinks": 0,
                            "tombstonedEvidence": 0,
                        })),
                        Some((fact_id, row_key, v)) if crypto.read_fact(&v).is_locked() => {
                            let label = row_key.as_deref().unwrap_or(&fact_id);
                            Err(format!(
                                "Không xoá được ký ức '{label}' vì đang KHOÁ (không giải mã được bằng \
                                 khoá hiện tại). Đặt đúng LIVA_ENCRYPTION_KEY để đọc/xoá, hoặc dữ liệu \
                                 gốc vẫn còn nguyên."
                            ))
                        }
                        Some((fact_id, row_key, _)) => {
                            let mut evidence_ids: Vec<String> = Vec::new();
                            if let Ok(mut stmt_ev) = conn.prepare(
                                "SELECT evidence_id FROM fact_evidence WHERE fact_id = ?1",
                            ) && let Ok(rows) =
                                stmt_ev.query_map(rusqlite::params![&fact_id], |r| {
                                    r.get::<_, String>(0)
                                })
                            {
                                for eid in rows.flatten() {
                                    evidence_ids.push(eid);
                                }
                            }

                            if dry_run {
                                return Ok(serde_json::json!({
                                    "success": true,
                                    "dryRun": true,
                                    "factId": fact_id,
                                    "key": row_key,
                                    "wouldDeleteFacts": 1,
                                    "wouldDeleteEvidenceLinks": evidence_ids.len(),
                                }));
                            }

                            let sp_id = uuid::Uuid::new_v4().to_string().replace('-', "");
                            let sp_name = format!("sp_del_fact_{}", &sp_id[..12]);
                            conn.execute_batch(&format!("SAVEPOINT {sp_name};"))
                                .map_err(|e| format!("Begin delete savepoint failed: {e}"))?;

                            let del_res: Result<(usize, usize, usize), String> = (|| {
                                conn.execute(
                                    "UPDATE facts SET superseded_by = NULL WHERE superseded_by = ?1",
                                    rusqlite::params![&fact_id],
                                )
                                .map_err(|e| format!("Detach superseded_by failed: {e}"))?;

                                let deleted_links = conn
                                    .execute(
                                        "DELETE FROM fact_evidence WHERE fact_id = ?1",
                                        rusqlite::params![&fact_id],
                                    )
                                    .map_err(|e| format!("Delete fact_evidence failed: {e}"))?;

                                let _ = conn.execute(
                                    "DELETE FROM facts_fts WHERE fact_id = ?1",
                                    rusqlite::params![&fact_id],
                                );

                                let deleted_facts = conn
                                    .execute(
                                        "DELETE FROM facts WHERE fact_id = ?1",
                                        rusqlite::params![&fact_id],
                                    )
                                    .map_err(|e| format!("Delete fact failed: {e}"))?;

                                let mut tombstoned = 0usize;
                                for eid in &evidence_ids {
                                    let remaining: i64 = conn
                                        .query_row(
                                            "SELECT COUNT(*) FROM fact_evidence WHERE evidence_id = ?1",
                                            rusqlite::params![eid],
                                            |r| r.get(0),
                                        )
                                        .unwrap_or(0);
                                    if remaining == 0
                                        && db::bitemporal::tombstone_evidence(
                                            conn,
                                            eid,
                                            "user_deleted_fact",
                                            now_ms,
                                        )
                                        .unwrap_or(false)
                                    {
                                        tombstoned += 1;
                                    }
                                }

                                Ok((deleted_facts, deleted_links, tombstoned))
                            })();

                            match del_res {
                                Ok((deleted_facts, deleted_links, tombstoned)) => {
                                    conn.execute_batch(&format!("RELEASE SAVEPOINT {sp_name};"))
                                        .map_err(|e| format!("Release delete savepoint failed: {e}"))?;
                                    crate::active_recall::mark_facts_mutated();
                                    Ok(serde_json::json!({
                                        "success": true,
                                        "factId": fact_id,
                                        "key": row_key,
                                        "deletedFacts": deleted_facts,
                                        "deletedEvidenceLinks": deleted_links,
                                        "tombstonedEvidence": tombstoned,
                                    }))
                                }
                                Err(err) => {
                                    let _ = conn.execute_batch(&format!(
                                        "ROLLBACK TO SAVEPOINT {sp_name}; RELEASE SAVEPOINT {sp_name};"
                                    ));
                                    Err(err)
                                }
                            }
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
    use crate::db::bitemporal::{
        BitemporalFact, FactOrigin, FactSensitivity, ingest_evidence_encrypted,
        insert_active_fact_with_options,
    };
    use std::sync::Arc;

    fn test_memory_state() -> Arc<AppState> {
        let db = crate::db::DatabasePool::new_in_memory().expect("in-memory db");
        let stt = tokio::sync::Mutex::new(crate::stt::SttManager::new("non-existent-model"));
        let llm = AppState::mock_llm();
        let mock_capturer = Arc::new(crate::vision::capture::MockScreenCapturer::new(
            64,
            64,
            crate::vision::capture::PixelFormat::Rgba,
        ));
        Arc::new(AppState {
            db,
            crypto: crate::crypto::EncryptionEngine::new("k57-pr4-test-key-32-bytes-minimum-ok"),
            stt,
            tts: tokio::sync::Mutex::new(None),
            tts_player: crate::tts::audio::TtsAudioPlayer::new(None),
            llm,
            vad: tokio::sync::Mutex::new(None),
            denoiser: tokio::sync::Mutex::new(None),
            turn_shadow: tokio::sync::Mutex::new(None),
            aec: tokio::sync::Mutex::new(None),
            mcp_server: Arc::new(crate::mcp::server::NativeMcpServer::new("test_vault")),
            vision: tokio::sync::Mutex::new(crate::vision::VisionManager::new(
                mock_capturer,
                crate::vision::VisionConfig::default(),
            )),
            embedder: crate::AppState::empty_embedder(),
            active_recall: Arc::new(crate::active_recall::ActiveRecallManager::new()),
            cua: AppState::mock_cua(),
        })
    }

    #[test]
    fn owns_dung_tam_lenh_va_khong_om_lenh_khac() {
        assert_eq!(OWNED.len(), 13);
        for name in OWNED {
            assert!(owns(name));
        }
        // Bốn tên phẳng KHÔNG có tiền tố `memory:` — `strip_prefix` sẽ bỏ sót:
        assert!(owns("get_memory_data"));
        assert!(owns("delete_memory_fact"));
        assert!(owns("memory:update_fact"));
        assert!(owns("memory:preview_profile_block"));
        assert!(owns("memory:delete_conversation"));
        assert!(owns("memory:delete_subject"));
        assert!(owns("memory:sweep_retention"));
        assert!(owns("consolidate_memory"));
        assert!(owns("reset_memory"));
        // Nhưng không ôm lệnh của miền khác:
        assert!(!owns("get_tasks"));
    }

    #[tokio::test]
    async fn k57_pr4_set_update_supersede_preview_va_delete_tombstone_round_trip() {
        let state = test_memory_state();

        // 1. Tạo fact mới qua memory:set_fact (payload hồ sơ gọn -> origin = user_edited, mã hoá v2:)
        let created = handle(
            state.clone(),
            "memory:set_fact",
            serde_json::json!({
                "predicate": "works_at",
                "value": "Công ty Alpha",
                "category": "profile"
            }),
        )
        .await
        .expect("set_fact phai thanh cong");
        assert_eq!(created["success"], true);
        assert_eq!(created["origin"], "user_edited");
        let fact_id_1 = created["factId"].as_str().expect("factId").to_string();

        // Xác nhận ciphertext trên raw SQLite không lộ plaintext
        {
            let conn = state.db.readers.get().unwrap();
            let (raw_val, raw_obj): (String, String) = conn
                .query_row(
                    "SELECT value, object_value FROM facts WHERE fact_id = ?1",
                    [&fact_id_1],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            assert!(raw_val.starts_with("v2:"), "value phai ma hoa v2:");
            assert!(
                !raw_val.contains("Alpha") && raw_obj.is_empty(),
                "khong ro plaintext tren raw SQLite"
            );
        }

        // 2. Sửa fact bằng memory:update_fact -> supersede bitemporal + giữ key sạch
        let updated = handle(
            state.clone(),
            "memory:update_fact",
            serde_json::json!({
                "factId": fact_id_1,
                "value": "Công ty Beta",
                "category": "work"
            }),
        )
        .await
        .expect("update_fact phai thanh cong");
        assert_eq!(updated["success"], true);
        assert_eq!(updated["supersededFactId"], fact_id_1);
        assert_eq!(updated["origin"], "user_edited");
        let fact_id_2 = updated["factId"].as_str().expect("new factId").to_string();
        assert_ne!(fact_id_1, fact_id_2);

        // 3. get_memory_data chỉ trả fact active duy nhất, có supersededCount = 1 và inPromptProfile = true
        let data = handle(state.clone(), "get_memory_data", serde_json::json!({}))
            .await
            .expect("get_memory_data");
        let facts = data["facts"].as_array().unwrap();
        assert_eq!(facts.len(), 1, "khong tra fact cu da supersede");
        assert_eq!(facts[0]["factId"], fact_id_2);
        assert_eq!(facts[0]["key"], "personal:user:works_at");
        assert_eq!(facts[0]["value"], "Công ty Beta");
        assert_eq!(facts[0]["origin"], "user_edited");
        assert_eq!(facts[0]["inPromptProfile"], true);
        assert_eq!(facts[0]["supersededCount"], 1);

        // 4. memory:preview_profile_block chỉ đọc và phản ánh đúng giá trị mới nhất Beta (không có Alpha)
        let preview = handle(
            state.clone(),
            "memory:preview_profile_block",
            serde_json::json!({}),
        )
        .await
        .expect("preview_profile_block");
        let block = preview["block"].as_str().expect("preview block phai co");
        assert!(block.contains("<user_profile>") && block.contains("</user_profile>"));
        assert!(block.contains("Công ty Beta"));
        assert!(!block.contains("Công ty Alpha"));
        assert!(preview["charCount"].as_u64().unwrap() > 0);
        assert_eq!(
            preview["maxChars"].as_u64().unwrap() as usize,
            crate::llm::prompt::profile_block::MAX_USER_PROFILE_CHARS
        );
        assert!(preview["estimatedTokens"].as_u64().unwrap() > 0);

        // 5. Gắn bằng chứng + xoá bằng delete_memory_fact (dryRun trước, xoá thật sau -> tombstone evidence_log)
        let ev_id = {
            let conn = state.db.writer.get().unwrap();
            let eid = ingest_evidence_encrypted(
                &conn,
                &state.crypto,
                "Tôi chuyển sang Công ty Beta",
                "conversation_turn",
                Some("sess-1"),
                Some("turn-1"),
                "Owner",
                "tauri",
                "Trusted",
                1_700_000_000_000,
            )
            .unwrap();
            conn.execute(
                "INSERT INTO fact_evidence (fact_id, evidence_id, confidence_weight, extracted_at)
                 VALUES (?1, ?2, 1.0, 1700000000000)",
                rusqlite::params![&fact_id_2, &eid],
            )
            .unwrap();
            eid
        };

        let dry = handle(
            state.clone(),
            "delete_memory_fact",
            serde_json::json!({ "factId": fact_id_2, "dryRun": true }),
        )
        .await
        .expect("dryRun delete");
        assert_eq!(dry["dryRun"], true);
        assert_eq!(dry["wouldDeleteFacts"], 1);
        assert_eq!(dry["wouldDeleteEvidenceLinks"], 1);

        let deleted = handle(
            state.clone(),
            "delete_memory_fact",
            serde_json::json!({ "factId": fact_id_2 }),
        )
        .await
        .expect("delete thật");
        assert_eq!(deleted["success"], true);
        assert_eq!(deleted["deletedFacts"], 1);
        assert_eq!(deleted["deletedEvidenceLinks"], 1);
        assert_eq!(deleted["tombstonedEvidence"], 1);

        // evidence_log phải vẫn còn hàng (append-only) nhưng đã được tombstone
        let tomb_reason: Option<String> = state
            .db
            .readers
            .get()
            .unwrap()
            .query_row(
                "SELECT tombstone_reason FROM evidence_log WHERE evidence_id = ?1",
                [&ev_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tomb_reason.as_deref(), Some("user_deleted_fact"));
    }

    #[tokio::test]
    async fn k57_pr4_update_fact_fail_closed_khi_locked() {
        let state = test_memory_state();
        let wrong_crypto =
            crate::crypto::EncryptionEngine::new("different-key-causes-locked-fact-1234");
        let locked_cipher = wrong_crypto.encrypt("bí mật khoá khác").unwrap();

        let locked_id = {
            let conn = state.db.writer.get().unwrap();
            let bf = BitemporalFact {
                fact_id: "fact_locked_1".to_string(),
                subject: "user".to_string(),
                predicate: "lives_in".to_string(),
                value: locked_cipher,
                object_value: String::new(),
                scope: "personal".to_string(),
                origin: FactOrigin::Explicit,
                confidence: 1.0,
                importance: 7,
                sensitivity: FactSensitivity::Private,
                valid_from: 1_700_000_000_000,
                valid_to: None,
                recorded_at: 1_700_000_000_000,
                expired_at: None,
                superseded_by: None,
                reason: None,
                supersede_reason: None,
                category: Some("profile".to_string()),
                key: Some("personal:user:lives_in".to_string()),
                created_at: 1_700_000_000_000,
                updated_at: 1_700_000_000_000,
            };
            insert_active_fact_with_options(&conn, &bf, None, None).unwrap()
        };

        let err = handle(
            state.clone(),
            "memory:update_fact",
            serde_json::json!({
                "factId": locked_id,
                "value": "Đà Nẵng"
            }),
        )
        .await
        .expect_err("phai tu choi sua fact dang khoa");
        assert!(
            err.contains("KHOÁ"),
            "thong bao phai neu ro trang thai KHOÁ: {err}"
        );

        // Bản ghi locked vẫn phải active nguyên vẹn (không bị supersede)
        let active_count: i64 = state
            .db
            .readers
            .get()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM facts WHERE fact_id = 'fact_locked_1' AND valid_to IS NULL AND expired_at IS NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(active_count, 1);
    }

    #[tokio::test]
    async fn k57_pr4_get_memory_data_danh_dau_secret_khong_vao_prompt() {
        let state = test_memory_state();
        let created = handle(
            state.clone(),
            "memory:set_fact",
            serde_json::json!({
                "predicate": "phone_number",
                "value": "0901234567",
                "sensitivity": "sensitive_pii"
            }),
        )
        .await
        .expect("set secret fact");
        assert_eq!(created["success"], true);

        let data = handle(state.clone(), "get_memory_data", serde_json::json!({}))
            .await
            .unwrap();
        let facts = data["facts"].as_array().unwrap();
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0]["inPromptProfile"], false);

        let preview = handle(
            state.clone(),
            "memory:preview_profile_block",
            serde_json::json!({}),
        )
        .await
        .unwrap();
        if let Some(b) = preview["block"].as_str() {
            assert!(
                !b.contains("0901234567"),
                "PII Secret tuyet doi khong vao preview"
            );
        }
    }
}
