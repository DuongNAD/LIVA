//! Miền nhắn tin ra ngoài: danh bạ + hộp chờ xác nhận + gửi.
//!
//! ## Hình dạng của API, và vì sao nó tách làm hai nhịp
//!
//! `message:draft` **không gửi gì**. Nó tra danh bạ, dựng bản nháp, trả về cho
//! UI vẽ thẻ xác nhận. Chỉ `message:confirm` mới gửi, và nó chỉ nhận `draftId`
//! — không nhận nội dung. Nghĩa là không có cách nào gọi một lệnh duy nhất để
//! đẩy chữ tuỳ ý ra ngoài; muốn gửi thì phải có một bản nháp đã tồn tại, mà bản
//! nháp thì người dùng đã đọc.
//!
//! Điều này quan trọng hơn bình thường ở đây vì WebSocket 8002 **chưa có xác
//! thực** (`docs/03-danh-gia/02-no-ky-thuat-va-rui-ro.md`, mục C1). Trước bản
//! này, miền "đi ra khỏi máy" duy nhất là `telegram:send_text` — một lệnh gửi
//! thẳng, không nhịp nào chặn. Bản này không sửa được lỗ hổng C1, nhưng nó cố ý
//! **không nới rộng** bề mặt đó: kênh mới nào cũng phải qua hai nhịp.
//!
//! ## Quan hệ với `commands::integrations`
//!
//! `telegram:send_text` cũ vẫn còn, vẫn fire-and-forget — không đụng tới trong
//! bản này để khỏi phá thứ đang dùng. Đường mới (`message:*`) chờ kết quả thật.
//! Hai đường cùng tồn tại là có chủ ý và tạm thời; ghi ra đây để lần sau không
//! ai tưởng đó là trùng lặp vô tình.

use crate::AppState;
use crate::db::turn_events::{self, AskDecision};
use crate::messaging::{contacts, outbox};
use serde_json::{Value, json};
use std::sync::Arc;

const OWNED: &[&str] = &[
    "contacts:list",
    "contacts:upsert",
    "contacts:delete",
    "message:draft",
    "message:confirm",
    "message:cancel",
    "message:pending",
    "messenger:status",
];

pub fn owns(command: &str) -> bool {
    OWNED.contains(&command)
}

pub async fn handle(state: Arc<AppState>, command: &str, payload: Value) -> Result<Value, String> {
    match command {
        "contacts:list" => list(state, payload).await,
        "contacts:upsert" => upsert(state, payload).await,
        "contacts:delete" => delete(state, payload).await,
        "message:draft" => draft(state, payload).await,
        "message:confirm" => confirm(state, payload).await,
        "message:cancel" => cancel(state, payload).await,
        "message:pending" => pending(state).await,
        "messenger:status" => crate::integrations::messenger::status().await,
        _ => Err(format!("Unknown command: {command}")),
    }
}

fn chuoi_bat_buoc(payload: &Value, key: &str) -> Result<String, String> {
    payload[key]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| format!("Thiếu '{key}' trong payload"))
}

/// `platform` tuỳ chọn: thiếu thì tra cả hai nền.
fn nen_tuy_chon(payload: &Value) -> Result<Option<contacts::Platform>, String> {
    match payload.get("platform").and_then(Value::as_str) {
        None => Ok(None),
        Some(s) if s.trim().is_empty() => Ok(None),
        Some(s) => contacts::Platform::parse(s).map(Some),
    }
}

async fn list(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let nen = nen_tuy_chon(&payload)?;
    let ds = tokio::task::spawn_blocking(move || {
        let conn = state
            .db
            .readers
            .get()
            .map_err(|e| format!("Không lấy được kết nối đọc: {e}"))?;
        contacts::list(&conn, nen)
    })
    .await
    .map_err(|e| format!("Tác vụ chặn panic: {e}"))??;

    Ok(json!({ "contacts": ds }))
}

async fn upsert(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let ten = chuoi_bat_buoc(&payload, "name")?;
    let nen = contacts::Platform::parse(&chuoi_bat_buoc(&payload, "platform")?)?;
    let handle = chuoi_bat_buoc(&payload, "handle")?;
    let note = payload
        .get("note")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let c = state
        .db
        .writer_actor
        .execute(move |conn| contacts::upsert(conn, &ten, nen, &handle, &note))
        .await?;

    Ok(json!({ "success": true, "contact": c }))
}

async fn delete(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let id = chuoi_bat_buoc(&payload, "contactId")?;
    let xoa_duoc = state
        .db
        .writer_actor
        .execute(move |conn| contacts::delete(conn, &id))
        .await?;

    Ok(json!({ "deleted": xoa_duoc }))
}

/// Dựng bản nháp. **Không gửi.**
///
/// Ba kết quả có thể, và cả ba đều là `Ok` — vì "không tìm ra người" là một câu
/// trả lời hợp lệ cho UI hiển thị, không phải lỗi hệ thống:
/// - `needsConfirm: true` + `draft` — tìm ra đúng một người.
/// - `ambiguous` — nhiều người khớp; UI phải hỏi lại, LIVA **không tự chọn**.
/// - `notFound` — chưa có trong danh bạ.
async fn draft(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let to = chuoi_bat_buoc(&payload, "to")?;
    let text = chuoi_bat_buoc(&payload, "text")?;
    if text.trim().is_empty() {
        return Err("Nội dung tin nhắn rỗng".to_string());
    }
    let nen = nen_tuy_chon(&payload)?;

    let to_cho_truy_van = to.clone();
    let state_cho_truy_van = Arc::clone(&state);
    let kq = tokio::task::spawn_blocking(move || {
        let conn = state_cho_truy_van
            .db
            .readers
            .get()
            .map_err(|e| format!("Không lấy được kết nối đọc: {e}"))?;
        contacts::resolve(&conn, &to_cho_truy_van, nen)
    })
    .await
    .map_err(|e| format!("Tác vụ chặn panic: {e}"))??;

    match kq {
        contacts::Resolution::NotFound => Ok(json!({
            "notFound": true,
            "query": to,
            "hint": "Chưa có ai tên này trong danh bạ. Thêm bằng contacts:upsert \
                     {name, platform, handle}.",
        })),
        contacts::Resolution::Ambiguous(ds) => Ok(json!({
            "ambiguous": true,
            "query": to,
            "candidates": ds,
            "hint": "Nhiều người khớp — nêu rõ nền hoặc tên đầy đủ. Không tự chọn hộ.",
        })),
        contacts::Resolution::Found(c) => {
            let nen = contacts::Platform::parse(&c.platform)?;
            let crypto = state.crypto.clone();
            let display_name = c.display_name.clone();
            let handle = c.handle.clone();
            let d = state
                .db
                .writer_actor
                .execute(move |conn| {
                    outbox::stage(conn, &crypto, nen, &display_name, &handle, &text)
                })
                .await?;
            // Gắn mã lượt nếu bên gọi (agent) truyền `turnId`; `ask_id` = `draft_id`.
            if let Some(turn_id) = payload.get("turnId").and_then(Value::as_str) {
                ghi_hoi(&state, turn_id, &d.draft_id).await;
            }
            Ok(json!({
                "needsConfirm": true,
                "draft": d,
                "ttlSecs": outbox::TTL_SECS,
            }))
        }
    }
}

/// Xác nhận và gửi. Đây là **lệnh duy nhất** đẩy chữ ra khỏi máy theo đường này.
async fn confirm(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let id = chuoi_bat_buoc(&payload, "draftId")?;
    let crypto = state.crypto.clone();
    let id_cho_db = id.clone();
    let result = state
        .db
        .writer_actor
        .execute(move |conn| outbox::take(conn, &crypto, &id_cho_db))
        .await?;
    let d = match result {
        outbox::TakeResult::Taken(draft) => {
            ghi_quyet_dinh(&state, &id, AskDecision::Approved).await;
            draft
        }
        outbox::TakeResult::Expired => {
            ghi_quyet_dinh(&state, &id, AskDecision::Expired).await;
            return Err(format!(
                "Bản nháp '{id}' đã quá hạn {} giây và đã được xóa. \
                 Nói lại yêu cầu để tạo bản mới.",
                outbox::TTL_SECS
            ));
        }
        outbox::TakeResult::Missing => {
            // Bản nháp đã bị thay (vượt MAX_PENDING) hoặc dọn: câu hỏi còn mở thì đóng.
            ghi_quyet_dinh(&state, &id, AskDecision::Expired).await;
            return Err(format!(
                "Bản nháp '{id}' không tồn tại hoặc đã được gửi/hủy. \
                 Không gửi lại để tránh trùng."
            ));
        }
        outbox::TakeResult::Locked => {
            return Err(format!(
                "Bản nháp '{id}' bị khóa bởi khóa mã hóa khác. \
                 Khôi phục đúng LIVA_ENCRYPTION_KEY; LIVA chưa xóa và chưa gửi bản này."
            ));
        }
    };

    let mo_ta = crate::messaging::send(d).await?;
    Ok(json!({ "sent": true, "detail": mo_ta }))
}

async fn cancel(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let id = chuoi_bat_buoc(&payload, "draftId")?;
    let id_cho_db = id.clone();
    let cancelled = state
        .db
        .writer_actor
        .execute(move |conn| outbox::cancel(conn, &id_cho_db))
        .await?;
    // Hủy được → `denied`. Bản nháp đã mất (quá hạn hoặc bị thay trước khi hủy) →
    // câu hỏi còn mở được đóng `expired`; id lạ thì `record_decision` là no-op.
    let quyet_dinh = if cancelled {
        AskDecision::Denied
    } else {
        AskDecision::Expired
    };
    ghi_quyet_dinh(&state, &id, quyet_dinh).await;
    Ok(json!({ "cancelled": cancelled }))
}

/// Ghi sự kiện "hỏi" cho bản nháp; lỗi ghi chỉ `warn`.
async fn ghi_hoi(state: &AppState, turn_id: &str, draft_id: &str) {
    let (turn_id, draft_id) = (turn_id.to_string(), draft_id.to_string());
    let ts = crate::agent::graph::turn_record::now_ms();
    // Hạn của câu hỏi này = TTL của outbox (không dùng chung với loại câu hỏi khác).
    let het_han = ts.saturating_add((outbox::TTL_SECS as i64).saturating_mul(1000));
    let kq = state
        .db
        .writer_actor
        .execute(move |conn| {
            turn_events::record_ask_with_id(conn, &turn_id, "message/send", &draft_id, ts, het_han)
                .map_err(|e| e.to_string())
        })
        .await;
    if let Err(e) = kq {
        tracing::warn!("không ghi được sự kiện hỏi xác nhận tin nhắn: {e}");
    }
}

/// Ghi sự kiện "quyết định" cho bản nháp `draft_id` (không có câu hỏi tương ứng
/// thì no-op); lỗi ghi chỉ `warn`.
async fn ghi_quyet_dinh(state: &AppState, draft_id: &str, quyet_dinh: AskDecision) {
    let draft_id = draft_id.to_string();
    let ts = crate::agent::graph::turn_record::now_ms();
    let kq = state
        .db
        .writer_actor
        .execute(move |conn| {
            turn_events::record_decision(conn, &draft_id, quyet_dinh, ts)
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
        .await;
    if let Err(e) = kq {
        tracing::warn!("không ghi được sự kiện quyết định xác nhận tin nhắn: {e}");
    }
}

async fn pending(state: Arc<AppState>) -> Result<Value, String> {
    let crypto = state.crypto.clone();
    let drafts = state
        .db
        .writer_actor
        .execute(move |conn| outbox::pending(conn, &crypto))
        .await?;
    Ok(json!({ "drafts": drafts }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owns_dung_tam_lenh() {
        assert_eq!(OWNED.len(), 8);
        for name in OWNED {
            assert!(owns(name), "{name}");
        }
        assert!(!owns("message:send"), "khong duoc co lenh gui mot nhip");
        assert!(!owns("contacts:upser"));
    }

    /// Bất biến của cả miền: **không có lệnh nào gửi trong một nhịp**. Nếu ai đó
    /// thêm `message:send` thì test này đỏ, và đó đúng là điều cần xảy ra.
    #[test]
    fn khong_co_duong_gui_mot_nhip() {
        for name in OWNED {
            let la_gui = name.starts_with("message:") && !name.contains("confirm");
            if la_gui {
                assert!(
                    ["message:draft", "message:cancel", "message:pending"].contains(name),
                    "lenh '{name}' co ve gui truc tiep — moi duong gui phai qua message:confirm"
                );
            }
        }
    }

    // ---- N13e: sổ sự kiện hỏi/quyết định qua draft → confirm/cancel/hết hạn ----

    async fn state_co_danh_ba() -> Arc<AppState> {
        let state = crate::agent::graph::state_khong_co_embedder();
        handle(
            Arc::clone(&state),
            "contacts:upsert",
            json!({ "name": "Minh", "platform": "telegram", "handle": "12345" }),
        )
        .await
        .expect("upsert danh bạ");
        state
    }

    async fn soan(state: &Arc<AppState>, turn_id: Option<&str>) -> String {
        let mut payload = json!({ "to": "Minh", "text": "tối nay đi ăn nhé" });
        if let Some(t) = turn_id {
            payload["turnId"] = json!(t);
        }
        let v = handle(Arc::clone(state), "message:draft", payload)
            .await
            .expect("draft");
        v["draft"]["draft_id"]
            .as_str()
            .expect("draft_id")
            .to_string()
    }

    /// (turn_id, kind, decision) của mọi dòng ứng với `ask_id`, theo thứ tự ghi.
    fn su_kien(state: &AppState, ask_id: &str) -> Vec<(String, String, Option<String>)> {
        let conn = state.db.writer.get().unwrap();
        conn.prepare(
            "SELECT turn_id, kind, decision FROM turn_events WHERE ask_id = ?1 ORDER BY id",
        )
        .unwrap()
        .query_map([ask_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    }

    fn cu_the(turn: &str, kind: &str, d: Option<&str>) -> (String, String, Option<String>) {
        (turn.to_string(), kind.to_string(), d.map(str::to_string))
    }

    fn lui_ban_nhap(state: &AppState, draft_id: &str) {
        let conn = state.db.writer.get().unwrap();
        conn.execute(
            "UPDATE message_outbox SET created_at = created_at - ?1 WHERE draft_id = ?2",
            rusqlite::params![outbox::TTL_SECS as i64 + 1, draft_id],
        )
        .unwrap();
    }

    #[tokio::test]
    async fn draft_roi_cancel_ghi_denied_cung_turn_id() {
        let state = state_co_danh_ba().await;
        let id = soan(&state, Some("turn-A")).await;
        assert_eq!(su_kien(&state, &id), vec![cu_the("turn-A", "ask", None)]);
        let v = handle(
            Arc::clone(&state),
            "message:cancel",
            json!({ "draftId": id }),
        )
        .await
        .unwrap();
        assert_eq!(v["cancelled"], true);
        assert_eq!(
            su_kien(&state, &id),
            vec![
                cu_the("turn-A", "ask", None),
                cu_the("turn-A", "decision", Some("denied"))
            ]
        );
    }

    #[tokio::test]
    async fn draft_roi_confirm_ghi_approved() {
        // Không để lọt ra mạng: thiếu token thì `send` lỗi trước khi gọi Telegram.
        unsafe {
            std::env::remove_var("TELEGRAM_BOT_TOKEN");
        }
        let state = state_co_danh_ba().await;
        let id = soan(&state, Some("turn-B")).await;
        let kq = handle(
            Arc::clone(&state),
            "message:confirm",
            json!({ "draftId": id }),
        )
        .await;
        assert!(
            kq.is_err(),
            "không có token nên gửi phải lỗi, không ra mạng"
        );
        assert_eq!(
            su_kien(&state, &id),
            vec![
                cu_the("turn-B", "ask", None),
                cu_the("turn-B", "decision", Some("approved"))
            ]
        );
    }

    #[tokio::test]
    async fn draft_het_han_roi_confirm_hoac_cancel_ghi_expired() {
        let state = state_co_danh_ba().await;

        let id1 = soan(&state, Some("turn-C")).await;
        lui_ban_nhap(&state, &id1);
        let kq = handle(
            Arc::clone(&state),
            "message:confirm",
            json!({ "draftId": id1 }),
        )
        .await;
        assert!(kq.unwrap_err().contains("quá hạn"));
        assert_eq!(
            su_kien(&state, &id1)[1],
            cu_the("turn-C", "decision", Some("expired"))
        );

        // Hủy sau khi bản nháp đã quá hạn: `cancel` trả false nhưng câu hỏi vẫn đóng.
        let id2 = soan(&state, Some("turn-D")).await;
        lui_ban_nhap(&state, &id2);
        let v = handle(
            Arc::clone(&state),
            "message:cancel",
            json!({ "draftId": id2 }),
        )
        .await
        .unwrap();
        assert_eq!(v["cancelled"], false);
        assert_eq!(
            su_kien(&state, &id2),
            vec![
                cu_the("turn-D", "ask", None),
                cu_the("turn-D", "decision", Some("expired"))
            ]
        );
    }

    #[tokio::test]
    async fn het_han_duoc_dong_khi_ghi_cau_hoi_moi_khong_can_pending() {
        let state = state_co_danh_ba().await;
        let cu = soan(&state, Some("turn-E")).await;
        {
            // Hạn riêng của câu hỏi đã qua; không ai gọi `message:pending`.
            let conn = state.db.writer.get().unwrap();
            conn.execute(
                "UPDATE turn_events SET expires_at = 1 WHERE ask_id = ?1",
                [&cu],
            )
            .unwrap();
        }
        let moi = soan(&state, Some("turn-F")).await;
        assert_eq!(
            su_kien(&state, &cu)[1],
            cu_the("turn-E", "decision", Some("expired"))
        );
        // Câu hỏi mới chưa tới hạn riêng của nó thì còn mở.
        assert_eq!(su_kien(&state, &moi), vec![cu_the("turn-F", "ask", None)]);
    }

    #[tokio::test]
    async fn draft_khong_co_turn_id_thi_khong_ghi_su_kien() {
        let state = state_co_danh_ba().await;
        let id = soan(&state, None).await;
        assert!(su_kien(&state, &id).is_empty());
    }

    #[test]
    fn payload_thieu_draft_id_bi_tu_choi_khong_panic() {
        let error = chuoi_bat_buoc(&json!({}), "draftId").unwrap_err();
        assert!(error.contains("draftId"), "{error}");
    }

    #[test]
    fn nen_tuy_chon_chap_nhan_bi_danh_cua_messenger() {
        for s in ["messenger", "facebook", "fb", "FB", " mess "] {
            assert!(
                matches!(
                    nen_tuy_chon(&json!({ "platform": s })),
                    Ok(Some(contacts::Platform::Messenger))
                ),
                "'{s}' phai ra Messenger"
            );
        }
        assert!(matches!(nen_tuy_chon(&json!({})), Ok(None)));
        assert!(nen_tuy_chon(&json!({ "platform": "sms" })).is_err());
    }
}
