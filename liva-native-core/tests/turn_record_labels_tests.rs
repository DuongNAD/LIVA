//! Lý do huỷ trong `turn_ledger.err_kind`: lượt `aborted` giữ nhãn trong tập
//! đóng `ABORT_ERR_KINDS`, lượt `error` giữ nhãn lỗi; ghi/đọc qua sổ thật.

use liva_native_core::db::DatabasePool;
use liva_native_core::db::turn_ledger::{
    ABORT_ERR_KINDS, TurnClose, TurnOutcome, close_turn, open_turn,
};

fn close_with(outcome: TurnOutcome, err_kind: Option<&str>) -> TurnClose {
    TurnClose {
        ended_at_ms: 2_000,
        outcome,
        model_id: None,
        prompt_tokens: None,
        reused_prefix_tokens: None,
        completion_tokens: None,
        dropped_slices: None,
        partial_reply: None,
        err_kind: err_kind.map(str::to_string),
    }
}

async fn roundtrip(
    db: &DatabasePool,
    id: &str,
    outcome: TurnOutcome,
    kind: Option<&str>,
) -> (String, Option<String>) {
    let (open_id, close_id, close) = (id.to_string(), id.to_string(), close_with(outcome, kind));
    db.spawn_writer(move |conn| open_turn(conn, &open_id, "voice", 1_000))
        .await
        .expect("open");
    let closed = db
        .spawn_writer(move |conn| close_turn(conn, &close_id, &close))
        .await
        .expect("close");
    assert!(closed);
    let q = id.to_string();
    db.spawn_writer(move |conn| {
        conn.query_row(
            "SELECT outcome, err_kind FROM turn_ledger WHERE turn_id = ?1",
            [&q],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    })
    .await
    .expect("query")
}

#[tokio::test]
async fn moi_ly_do_huy_duoc_ghi_dung_nhan() {
    let db = DatabasePool::new_in_memory().expect("db");
    for kind in ABORT_ERR_KINDS {
        let row = roundtrip(&db, &format!("t-{kind}"), TurnOutcome::Aborted, Some(kind)).await;
        assert_eq!(row, ("aborted".to_string(), Some(kind.to_string())));
    }
}

#[tokio::test]
async fn tap_nhan_huy_co_bon_loai_khac_nhau() {
    assert_eq!(
        ABORT_ERR_KINDS,
        [
            "session_cancelled",
            "user_cancelled",
            "cancelled_before_generation",
            "barge_in",
        ]
    );
}

#[tokio::test]
async fn aborted_khong_ly_do_van_la_null_va_error_giu_nhan_loi() {
    let db = DatabasePool::new_in_memory().expect("db");
    assert_eq!(
        roundtrip(&db, "t-none", TurnOutcome::Aborted, None).await,
        ("aborted".to_string(), None)
    );
    assert_eq!(
        roundtrip(&db, "t-err", TurnOutcome::Error, Some("no_model")).await,
        ("error".to_string(), Some("no_model".to_string()))
    );
}
