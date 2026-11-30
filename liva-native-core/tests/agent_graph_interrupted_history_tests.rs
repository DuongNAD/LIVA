//! N23 (R1-1), phần đồ thị: lượt bị huỷ sau nút `router`.
//!
//! Test `hien_trang_*` mô tả hành vi của `StateGraph::run_internal` khi nút trả
//! `Err`: state của nút đó bị bỏ, checkpoint dừng ở sau nút `router` — có tin
//! `user` của lượt mà không có tin `assistant` nào.

use liva_native_core::agent::graph::{
    INTERRUPTED_TURN_KEY, SpokenTracker, StateGraph, interrupted_turn_recovery,
};
use liva_native_core::agent::memory::SqliteCheckpointer;
use liva_native_core::agent::state::AgentState;
use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::db::DatabasePool;
use serde_json::json;
use std::sync::Arc;

fn checkpointer() -> Arc<SqliteCheckpointer> {
    let db = DatabasePool::new_in_memory().expect("in-memory db");
    Arc::new(SqliteCheckpointer::new(
        Arc::new(db),
        EncryptionEngine::new("n23-interrupted-turn-test-key-32b"),
    ))
}

fn state_user(text: &str) -> AgentState {
    AgentState {
        messages: vec![json!({"role": "user", "content": text})],
        current_node: "router".to_string(),
        context: Default::default(),
    }
}

/// Đồ thị giả của đường thoại: `router` thành công rồi `chat_completion` bị huỷ
/// (trả `Err` giống `LLM_STREAM_ABORT_PREFIX`).
fn graph_bi_huy(cp: Arc<SqliteCheckpointer>, thread: &str) -> StateGraph {
    let mut g = StateGraph::new().with_checkpointer(cp, thread);
    g.add_node("router", |mut s: AgentState| async move {
        s.current_node = "chat_completion".to_string();
        Ok(s)
    });
    g.add_node("chat_completion", |_s: AgentState| async move {
        Err::<AgentState, String>("LLM stream aborted: session cancelled".to_string())
    });
    g.set_entry_point("router");
    g
}

fn graph_voi_mong(
    cp: Arc<SqliteCheckpointer>,
    thread: &str,
    tracker: &SpokenTracker,
) -> StateGraph {
    let mut g = graph_bi_huy(cp, thread);
    g.set_error_recovery(interrupted_turn_recovery(tracker.clone()));
    g
}

#[tokio::test]
async fn bi_ngat_sau_k_menh_de_thi_checkpoint_co_dung_k_menh_de() {
    let cp = checkpointer();
    let tracker = SpokenTracker::new();
    tracker.record_clause("Ngày xưa có một cô bé,", Some(2));
    tracker.record_clause("tên là Lọ Lem.", Some(5));
    tracker.record_clause("Cô sống với dì ghẻ.", Some(9));
    tracker.mark_played(5);
    let g = graph_voi_mong(cp.clone(), "n23-k2", &tracker);

    // Lỗi của nút vẫn được trả nguyên cho người gọi.
    let err = g.run(state_user("kể chuyện cổ tích")).await.unwrap_err();
    assert!(err.contains("session cancelled"));

    let saved = cp.load_checkpoint("n23-k2").await.unwrap().unwrap();
    assert_eq!(saved.messages.len(), 2);
    assert_eq!(saved.messages[0]["role"], "user");
    assert_eq!(saved.messages[1]["role"], "assistant");
    assert_eq!(
        saved.messages[1]["content"],
        "Ngày xưa có một cô bé, tên là Lọ Lem."
    );
    assert_eq!(saved.current_node, "__END__", "lượt đã đóng, không resume");
    // Cờ nằm ngoài nội dung tin; nội dung không có chữ đánh dấu.
    assert_eq!(saved.context[INTERRUPTED_TURN_KEY]["clauses"], 2);
    let content = saved.messages[1]["content"]
        .as_str()
        .unwrap()
        .to_lowercase();
    assert!(!content.contains("ngắt") && !content.contains("interrupted"));
    assert!(saved.messages[1].get("interrupted").is_none());
}

#[tokio::test]
async fn bi_ngat_khi_k_bang_0_thi_khong_them_tin_assistant() {
    let cp = checkpointer();
    // Có mệnh đề đã tổng hợp nhưng chưa phát gói nào.
    let tracker = SpokenTracker::new();
    tracker.record_clause("Chưa ai nghe câu này.", Some(3));
    let g = graph_voi_mong(cp.clone(), "n23-k0", &tracker);

    g.run(state_user("kể chuyện")).await.unwrap_err();

    let saved = cp.load_checkpoint("n23-k0").await.unwrap().unwrap();
    assert_eq!(saved.messages.len(), 1);
    assert!(!saved.messages.iter().any(|m| m["role"] == "assistant"));
    assert!(!saved.context.contains_key(INTERRUPTED_TURN_KEY));
}

#[tokio::test]
async fn hien_trang_luot_bi_huy_sau_router_khong_co_tin_assistant() {
    let cp = checkpointer();
    let g = graph_bi_huy(cp.clone(), "n23-hien-trang");
    let err = g.run(state_user("kể chuyện cổ tích")).await.unwrap_err();
    assert!(err.contains("session cancelled"));

    let saved = cp
        .load_checkpoint("n23-hien-trang")
        .await
        .unwrap()
        .expect("router đã lưu checkpoint");
    assert_eq!(saved.current_node, "chat_completion");
    assert_eq!(saved.messages.len(), 1, "chỉ có tin user của lượt");
    assert!(
        !saved.messages.iter().any(|m| m["role"] == "assistant"),
        "hiện trạng: không có tin assistant nào cho lượt bị huỷ"
    );
}
