//! Sổ `turn_ledger` cho đường chữ (chat, Telegram, OpenAI): mỗi lượt có sinh
//! để lại đúng một dòng, đóng ở mọi nhánh kết thúc. Không cần model: state
//! không có router nên lượt kết thúc bằng `no_model`.

use liva_native_core::agent::graph::ConversationMemoryScope;
use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::{AppState, handle_chat_completion_scoped, stt, tts};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};

type Row = (String, Option<i64>, Option<String>, Option<String>);

fn test_state() -> Arc<AppState> {
    let db = liva_native_core::db::DatabasePool::new_in_memory().expect("in-memory database");
    let mock_capturer = Arc::new(liva_native_core::vision::capture::MockScreenCapturer::new(
        64,
        64,
        liva_native_core::vision::capture::PixelFormat::Rgba,
    ));
    Arc::new(AppState {
        db,
        crypto: EncryptionEngine::new("00000000000000000000000000000000"),
        stt: tokio::sync::Mutex::new(stt::SttManager::new("non-existent-model")),
        tts: tokio::sync::Mutex::new(None),
        tts_player: tts::audio::TtsAudioPlayer::new(None),
        llm: AppState::mock_llm(),
        vad: tokio::sync::Mutex::new(None),
        denoiser: tokio::sync::Mutex::new(None),
        turn_shadow: tokio::sync::Mutex::new(None),
        aec: tokio::sync::Mutex::new(None),
        mcp_server: Arc::new(liva_native_core::mcp::server::NativeMcpServer::new(
            "test_vault",
        )),
        embedder: AppState::empty_embedder(),
        vision: tokio::sync::Mutex::new(liva_native_core::vision::VisionManager::new(
            mock_capturer,
            liva_native_core::vision::VisionConfig::default(),
        )),
        active_recall: Arc::new(liva_native_core::active_recall::ActiveRecallManager::new()),
        cua: AppState::mock_cua(),
    })
}

async fn all_rows(state: &Arc<AppState>) -> Vec<Row> {
    state
        .db
        .spawn_writer(|conn| {
            let mut stmt = conn.prepare(
                "SELECT entry_path, ended_at, outcome, err_kind FROM turn_ledger ORDER BY rowid",
            )?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            rows.collect::<Result<Vec<_>, _>>()
        })
        .await
        .expect("query turn_ledger")
}

/// Thăm dò tới khi có `want` dòng đã đóng (ghi bất đồng bộ), tối đa 5 giây.
async fn wait_closed_rows(state: &Arc<AppState>, want: usize) -> Vec<Row> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let rows = all_rows(state).await;
        if rows.len() >= want && rows.iter().all(|r| r.1.is_some()) {
            return rows;
        }
        assert!(
            Instant::now() < deadline,
            "turn_ledger chưa đủ dòng đã đóng: {rows:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn valid_payload() -> serde_json::Value {
    json!({ "messages": [{ "role": "user", "content": "xin chào" }] })
}

async fn run(state: &Arc<AppState>, payload: serde_json::Value, entry_path: &'static str) {
    let scope = ConversationMemoryScope::new("local", "default").expect("scope");
    let res =
        handle_chat_completion_scoped(Arc::clone(state), payload, None, None, scope, entry_path)
            .await;
    assert!(res.is_err(), "không có model thì lượt phải lỗi");
}

#[tokio::test]
async fn no_model_closes_one_error_row_per_entry_path() {
    for path in ["chat", "telegram", "openai"] {
        let state = test_state();
        run(&state, valid_payload(), path).await;
        let rows = wait_closed_rows(&state, 1).await;
        assert_eq!(rows.len(), 1, "{path}: đúng một dòng");
        let (entry, ended, outcome, err_kind) = &rows[0];
        assert_eq!(entry, path);
        assert!(ended.is_some());
        assert_eq!(outcome.as_deref(), Some("error"));
        assert_eq!(err_kind.as_deref(), Some("no_model"));
    }
}

#[tokio::test]
async fn invalid_input_does_not_open_a_turn() {
    let state = test_state();
    for payload in [
        json!({}),
        json!({ "messages": "không phải mảng" }),
        json!({ "messages": [{ "role": "assistant", "content": "chưa có user" }] }),
    ] {
        run(&state, payload, "chat").await;
    }
    // Ghi là bất đồng bộ: gửi một lượt hợp lệ làm "mốc" (writer xử lý tuần tự),
    // rồi khẳng định chỉ có đúng dòng của mốc.
    run(&state, valid_payload(), "telegram").await;
    let rows = wait_closed_rows(&state, 1).await;
    assert_eq!(rows.len(), 1, "chỉ dòng mốc: {rows:?}");
    assert_eq!(rows[0].0, "telegram");
}
