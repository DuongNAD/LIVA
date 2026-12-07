//! Bộ kiểm thử tích hợp K59 PR 3a (`HISTORY-BUILD`: nối lưu lượt hội thoại vào
//! `persist_turn_scoped`, nhận `conversationId` ở `commands/llm.rs`, và dọn lịch sử
//! hiển thị quá hạn sau khởi động ở `boot.rs` theo `QD-K46-0712` + `QD-MEMORY-0712`).

use liva_native_core::agent::graph::{
    ConversationMemoryScope, persist_history_for_turn, persist_turn_scoped,
};
use liva_native_core::boot::run_startup_history_retention_sweep;
use liva_native_core::commands::config::HistoryConfig;
use liva_native_core::commands::llm::resolve_chat_conversation_id;
use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::db::{self, history};
use liva_native_core::{AppState, stt, tts};
use rusqlite::params;
use serde_json::json;
use std::sync::Arc;

fn make_test_state(crypto_key: &str) -> Arc<AppState> {
    let db = db::DatabasePool::new_in_memory().expect("in-memory database");
    let stt_manager = stt::SttManager::new("non-existent-model");
    let mock_capturer = Arc::new(liva_native_core::vision::capture::MockScreenCapturer::new(
        64,
        64,
        liva_native_core::vision::capture::PixelFormat::Rgba,
    ));

    Arc::new(AppState {
        db,
        crypto: EncryptionEngine::new(crypto_key),
        stt: tokio::sync::Mutex::new(stt_manager),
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
        embedder: liva_native_core::AppState::empty_embedder(),
        vision: tokio::sync::Mutex::new(liva_native_core::vision::VisionManager::new(
            mock_capturer,
            liva_native_core::vision::VisionConfig::default(),
        )),
        active_recall: Arc::new(liva_native_core::active_recall::ActiveRecallManager::new()),
        cua: AppState::mock_cua(),
    })
}

#[test]
fn k59_pr3a_resolve_chat_conversation_id_defaults_and_validates() {
    // Thiếu, null, hoặc rỗng -> "default" giữ 100% tương thích ngược.
    assert_eq!(resolve_chat_conversation_id(&json!({})).unwrap(), "default");
    assert_eq!(
        resolve_chat_conversation_id(&json!({ "conversationId": null })).unwrap(),
        "default"
    );
    assert_eq!(
        resolve_chat_conversation_id(&json!({ "conversationId": "   " })).unwrap(),
        "default"
    );

    // Hợp lệ -> giữ nguyên (đã trim).
    assert_eq!(
        resolve_chat_conversation_id(&json!({ "conversationId": " conv_abc-123.0:widget " }))
            .unwrap(),
        "conv_abc-123.0:widget"
    );

    // Sai kiểu hoặc chứa ký tự cấm / path traversal / quá 128 ký tự -> từ chối fail-closed.
    for bad in [
        json!({ "conversationId": 12345 }),
        json!({ "conversationId": ["conv-1"] }),
        json!({ "conversationId": "../etc/passwd" }),
        json!({ "conversationId": "conv with space" }),
        json!({ "conversationId": "conv'; DROP TABLE conversations;--" }),
        json!({ "conversationId": "a".repeat(129) }),
    ] {
        assert!(
            resolve_chat_conversation_id(&bad).is_err(),
            "phải từ chối conversationId không hợp lệ: {bad}"
        );
    }
}

#[tokio::test]
async fn k59_pr3a_persist_turn_scoped_saves_encrypted_history_without_embedder_and_respects_enabled_flag()
 {
    let state = make_test_state("k59-pr3a-persist-key-32-bytes!!!");
    assert!(
        state.embedder.is_none(),
        "test này kiểm đường không có embedder"
    );

    let scope_local = ConversationMemoryScope::new("local", "conv-pr3a-no-emb").unwrap();
    let user_msg = "Hôm nay trời Đà Nẵng có mưa không Lyra?";
    let ai_reply = "Mình sẽ giúp bạn kiểm tra thời tiết Đà Nẵng ngay nhé.";

    // 1) `history_enabled == false` -> TUYỆT ĐỐI không ghi dòng nào.
    let skipped = persist_history_for_turn(
        &state,
        user_msg,
        ai_reply,
        &scope_local,
        "turn_disabled_1",
        false,
    )
    .await;
    assert!(!skipped);
    {
        let conn = state.db.readers.get().unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM conversations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0, "khi tắt lưu lịch sử không được ghi DB");
    }

    // 2) `persist_turn_scoped` (mặc định history.enabled = true) khi `embedder == None`:
    //    `events` = 0 nhưng `conversations` = 1 và `conversation_messages` = 2 mã hoá `v2:`,
    //    gắn đúng `source_event_id = turn_*`.
    persist_turn_scoped(&state, user_msg, ai_reply, &scope_local).await;

    {
        let conn = state.db.readers.get().unwrap();
        let events_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
            .unwrap();
        assert_eq!(events_count, 0, "không có embedder nên events vẫn là 0");

        let detail =
            history::get_conversation(&conn, &state.crypto, "local", "conv-pr3a-no-emb", 20, None)
                .unwrap()
                .expect("persist_turn_scoped phải đã tạo hội thoại hiển thị");
        assert_eq!(detail.conversation.channel, "widget");
        assert_eq!(detail.messages.len(), 2);
        assert_eq!(detail.messages[0].role, "user");
        assert_eq!(detail.messages[0].content, user_msg);
        assert_eq!(detail.messages[1].role, "assistant");
        assert_eq!(detail.messages[1].content, ai_reply);

        let raw_rows: Vec<(String, Option<String>)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT content_enc, source_event_id FROM conversation_messages
                     WHERE conversation_id = 'conv-pr3a-no-emb' ORDER BY seq ASC",
                )
                .unwrap();
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        assert_eq!(raw_rows.len(), 2);
        for (raw_enc, src_evt) in &raw_rows {
            assert!(
                raw_enc.starts_with("v2:"),
                "tin nhắn lưu qua persist_turn_scoped phải mã hoá v2:"
            );
            assert!(!raw_enc.contains("Đà Nẵng"));
            assert!(
                src_evt.as_deref().is_some_and(|s| s.starts_with("turn_")),
                "phải lưu source_event_id trùng turn_id"
            );
        }
        assert_eq!(raw_rows[0].1, raw_rows[1].1);
    }

    // 3) Phạm vi Telegram: lưu đúng dưới `owner_domain = memory_owner:telegram:42`, channel = telegram,
    //    cô lập hoàn toàn khỏi `local`.
    let scope_tg = ConversationMemoryScope::new("telegram:42", "telegram_chat:42").unwrap();
    let saved_tg = persist_history_for_turn(
        &state,
        "Tin riêng từ Telegram",
        "Trả lời trên Telegram",
        &scope_tg,
        "turn_tg_1",
        true,
    )
    .await;
    assert!(saved_tg);
    {
        let conn = state.db.readers.get().unwrap();
        assert!(
            history::get_conversation(&conn, &state.crypto, "local", "telegram_chat:42", 20, None)
                .unwrap()
                .is_none(),
            "local không được đọc lịch sử của telegram:42"
        );
        let tg_detail = history::get_conversation(
            &conn,
            &state.crypto,
            "telegram:42",
            "telegram_chat:42",
            20,
            None,
        )
        .unwrap()
        .expect("telegram:42 phải đọc được hội thoại của chính mình");
        assert_eq!(tg_detail.conversation.channel, "telegram");
        assert_eq!(tg_detail.messages.len(), 2);
    }
}

#[tokio::test]
async fn k59_pr3a_startup_retention_sweep_respects_config_and_keeps_memories_and_pinned() {
    let state = make_test_state("k59-pr3a-boot-sweep-key-32bytes!");
    let now_ms = 1_800_000_000_000_i64;
    let old_ms = now_ms - 120 * 86_400_000_i64; // 120 ngày trước (> 90 ngày)
    let recent_ms = now_ms - 10 * 86_400_000_i64; // 10 ngày trước (< 90 ngày)
    let vector = vec![0.05_f32; db::MEMORY_VECTOR_DIM];

    {
        let conn = state.db.writer.get().unwrap();
        // 1) Hội thoại quá hạn chưa ghim + có đầy đủ events, vectors_meta, facts.
        history::append_turn_pair(
            &conn,
            &state.crypto,
            "local",
            "conv-boot-expired",
            "widget",
            "Tin nhắn cũ 120 ngày",
            "Phản hồi cũ 120 ngày",
            Some("evt-boot-exp"),
            None,
            Some(old_ms),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO events (eventId, timestamp, domain, category, consolidation_status)
             VALUES ('evt-boot-exp', ?1, 'memory_owner:local', 'conversation:conv-boot-expired', 'consolidated')",
            [old_ms],
        )
        .unwrap();
        db::upsert_vector(
            &conn,
            &state.crypto,
            "evt-boot-exp",
            "conversation_turn",
            "Ký ức sự kiện giữ nguyên sau dọn boot",
            &vector,
            Some("memory_owner:local"),
            Some("conversation:conv-boot-expired"),
            None,
            None,
            Some(&["evt-boot-exp".to_string()]),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO facts (fact_id, subject, predicate, value, object_value, scope, origin, key, sourceTurnId)
             VALUES ('fact-boot-keep', 'user', 'hobby', ?1, ?1, 'personal', 'inferred', 'boot_hobby', 'evt-boot-exp')",
            params![state.crypto.encrypt("chạy bộ").unwrap()],
        )
        .unwrap();

        // 2) Hội thoại quá hạn nhưng ĐÃ GHIM -> phải giữ nguyên.
        history::append_turn_pair(
            &conn,
            &state.crypto,
            "local",
            "conv-boot-pinned",
            "widget",
            "Ghi chú đã ghim 120 ngày",
            "Giữ nguyên khi dọn boot",
            None,
            None,
            Some(old_ms),
        )
        .unwrap();
        assert!(
            history::set_conversation_pinned(&conn, "local", "conv-boot-pinned", true).unwrap()
        );

        // 3) Hội thoại mới 10 ngày -> phải giữ nguyên.
        history::append_turn_pair(
            &conn,
            &state.crypto,
            "local",
            "conv-boot-recent",
            "widget",
            "Tin nhắn mới 10 ngày",
            "Phản hồi mới 10 ngày",
            None,
            None,
            Some(recent_ms),
        )
        .unwrap();
    }

    // Bước A: `retention_days: None` ("Không tự xoá") -> trả None và giữ nguyên 3 hội thoại.
    let disabled = run_startup_history_retention_sweep(
        &state,
        HistoryConfig {
            enabled: true,
            retention_days: None,
        },
        Some(now_ms),
    )
    .await;
    assert!(disabled.is_none());
    {
        let conn = state.db.readers.get().unwrap();
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM conversations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 3, "retention_days=None không được xoá hội thoại nào");
    }

    // Bước B: `retention_days: Some(90)` -> CHỈ xoá `conv-boot-expired` khỏi bảng lịch sử,
    // giữ nguyên `conv-boot-pinned`, `conv-boot-recent`, và toàn bộ `events`/`vectors_meta`/`facts`!
    let summary = run_startup_history_retention_sweep(
        &state,
        HistoryConfig {
            enabled: true,
            retention_days: Some(90),
        },
        Some(now_ms),
    )
    .await
    .expect("phải chạy sweep khi retention_days = Some(90)");
    assert_eq!(summary.batches_run, 1);
    assert_eq!(summary.deleted_conversations, 1);
    assert_eq!(summary.deleted_messages, 2);
    assert_eq!(summary.skipped_pinned, 1);
    assert!(!summary.has_more);

    {
        let conn = state.db.readers.get().unwrap();
        assert!(
            history::get_conversation(&conn, &state.crypto, "local", "conv-boot-expired", 20, None)
                .unwrap()
                .is_none()
        );
        assert!(
            history::get_conversation(&conn, &state.crypto, "local", "conv-boot-pinned", 20, None)
                .unwrap()
                .is_some()
        );
        assert!(
            history::get_conversation(&conn, &state.crypto, "local", "conv-boot-recent", 20, None)
                .unwrap()
                .is_some()
        );

        // BẤT BIẾN QD-K46-0712 + QD-MEMORY-0712: ký ức sự kiện & facts PHẢI CÒN NGUYÊN!
        for (tbl, sql) in [
            (
                "events",
                "SELECT COUNT(*) FROM events WHERE eventId = 'evt-boot-exp'",
            ),
            (
                "vectors_meta",
                "SELECT COUNT(*) FROM vectors_meta WHERE vec_id = 'evt-boot-exp'",
            ),
            (
                "facts",
                "SELECT COUNT(*) FROM facts WHERE fact_id = 'fact-boot-keep'",
            ),
        ] {
            let cnt: i64 = conn.query_row(sql, [], |r| r.get(0)).unwrap();
            assert_eq!(cnt, 1, "dọn sau khởi động KHÔNG được xoá {tbl}");
        }
    }
}

#[tokio::test]
async fn k59_pr3a_end_to_end_persist_turn_then_delete_conversation_without_embedder() {
    let state = make_test_state("k59-pr3a-e2e-delete-key-32bytes!");
    let scope = ConversationMemoryScope::new("local", "conv-e2e-no-emb").unwrap();

    // Ghi qua `persist_turn_scoped` với câu kích hoạt F16 ("Nhớ giúp tôi...") khi `embedder == None`.
    persist_turn_scoped(
        &state,
        "Nhớ là tôi làm việc ở công ty Orion nhé",
        "Mình đã ghi nhớ nơi làm việc của bạn là công ty Orion.",
        &scope,
    )
    .await;

    {
        let conn = state.db.readers.get().unwrap();
        let detail =
            history::get_conversation(&conn, &state.crypto, "local", "conv-e2e-no-emb", 20, None)
                .unwrap()
                .expect("lịch sử hội thoại phải được ghi");
        assert_eq!(detail.messages.len(), 2);
    }

    // Người dùng xoá hội thoại -> xoá sạch tin nhắn + mọi fact F16 không phải `user_edited` + tombstone `evidence_log`.
    let report = state
        .db
        .writer_actor
        .execute(|conn| {
            db::delete_conversation(conn, "local", "conv-e2e-no-emb", false)
                .map_err(|e| format!("delete_conversation failed: {e}"))
        })
        .await
        .expect("delete_conversation phải thành công");

    assert_eq!(report.counts.conversations, 1);
    assert_eq!(report.counts.conversation_messages, 2);

    let conn = state.db.readers.get().unwrap();
    let remaining_msgs: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM conversation_messages WHERE conversation_id = 'conv-e2e-no-emb'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(remaining_msgs, 0);

    let live_ev: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM evidence_log
             WHERE session_id = 'conversation:conv-e2e-no-emb' AND tombstoned_at IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        live_ev, 0,
        "mọi evidence_log của hội thoại phải được tombstone khi xoá"
    );
}
