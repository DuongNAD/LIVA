//! N13e: cặp sự kiện hỏi/quyết định của ExecPolicy `ask`, gắn mã lượt.
//! Đi qua đường ghi bất đồng bộ của CSDL, không chạm mạng.

use liva_native_core::db::DatabasePool;
use liva_native_core::db::turn_events::AskDecision;
use liva_native_core::llm::ExecPolicy;
use liva_native_core::llm::tool_calling::{ResolvedCall, record_ask_decision, record_ask_event};
use serde_json::json;

fn goi(policy: ExecPolicy) -> ResolvedCall {
    ResolvedCall {
        server: "filesystem".into(),
        name: "write_file".into(),
        arguments: json!({ "path": "bi-mat.txt", "content": "noi dung nhay cam" }),
        policy,
    }
}

fn hang(db: &DatabasePool) -> Vec<(String, String, String, Option<String>, String)> {
    let conn = db.writer.get().unwrap();
    conn.prepare("SELECT turn_id, kind, tool, decision, ask_id FROM turn_events ORDER BY id")
        .unwrap()
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[tokio::test]
async fn ask_roi_quyet_dinh_cung_ask_id_va_turn_id() {
    let db = DatabasePool::new_in_memory().expect("db");
    let ask_id = record_ask_event(&db, "turn-7", &goi(ExecPolicy::ProposeOnly))
        .await
        .expect("ask phải được ghi");
    record_ask_decision(&db, &ask_id, AskDecision::Denied).await;

    let rows = hang(&db);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].1, "ask");
    assert_eq!(rows[1].1, "decision");
    assert_eq!(rows[1].3.as_deref(), Some("denied"));
    for r in &rows {
        assert_eq!(r.0, "turn-7");
        assert_eq!(r.4, ask_id);
        assert_eq!(r.2, "filesystem/write_file");
    }
}

#[tokio::test]
async fn chi_ghi_khi_policy_la_ask_va_khong_luu_tham_so() {
    let db = DatabasePool::new_in_memory().expect("db");
    assert!(
        record_ask_event(&db, "t", &goi(ExecPolicy::Auto))
            .await
            .is_none()
    );
    assert!(
        record_ask_event(&db, "t", &goi(ExecPolicy::Block))
            .await
            .is_none()
    );
    assert!(hang(&db).is_empty());

    record_ask_event(&db, "t", &goi(ExecPolicy::ProposeOnly)).await;
    let conn = db.writer.get().unwrap();
    // Bảng không có cột nào chứa tham số/nội dung: chỉ các cột định danh + tên tool.
    let mut stmt = conn.prepare("PRAGMA table_info(turn_events)").unwrap();
    let cot: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .map(|c| c.unwrap())
        .collect();
    assert_eq!(
        cot,
        [
            "id",
            "turn_id",
            "ts",
            "kind",
            "tool",
            "decision",
            "ask_id",
            "expires_at"
        ]
    );
}

#[tokio::test]
async fn het_han_ghi_expired() {
    let db = DatabasePool::new_in_memory().expect("db");
    record_ask_event(&db, "turn-9", &goi(ExecPolicy::ProposeOnly))
        .await
        .unwrap();
    let n = db
        .spawn_writer(|conn| {
            liva_native_core::db::turn_events::expire_open_asks(conn, i64::MAX / 2)
        })
        .await
        .unwrap();
    assert_eq!(n, 1);
    let rows = hang(&db);
    assert_eq!(rows[1].3.as_deref(), Some("expired"));
    assert_eq!(rows[1].0, "turn-9");
}
