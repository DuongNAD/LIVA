//! Bộ kiểm thử tích hợp K59 PR 2 (`HISTORY-BUILD`: IPC lịch sử, xuất dữ liệu cá nhân,
//! phân quyền `authorization/mod.rs` và cấu hình `history.*` theo `QD-K46-0712`).

use liva_native_core::commands::config::{
    DEFAULT_HISTORY_ENABLED, DEFAULT_HISTORY_RETENTION_DAYS, HistoryConfig,
    load_history_config_from, update_config_at,
};
use liva_native_core::commands::memory_export::LOCKED_PLACEHOLDER;
use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::db::{self, history};
use liva_native_core::{AppState, CommandPrincipal, handle_command_as, stt, tts};
use serde_json::{Value, json};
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

async fn call_as(
    state: &Arc<AppState>,
    principal: CommandPrincipal,
    command: &str,
    payload: Value,
) -> Result<Value, String> {
    handle_command_as(principal, Arc::clone(state), command, payload, None, None).await
}

#[tokio::test]
async fn k59_pr2_authorization_matrix_enforced_end_to_end() {
    let state = make_test_state("k59-pr2-auth-matrix-key-32-bytes");

    // 1) TauriWidget được tạo, liệt kê, đọc hội thoại của chính local.
    let created = call_as(
        &state,
        CommandPrincipal::TauriWidget,
        "memory:create_conversation",
        json!({ "title": "Hội thoại từ Widget", "channel": "widget" }),
    )
    .await
    .expect("TauriWidget phải được gọi memory:create_conversation");
    let conv_id = created["conversationId"]
        .as_str()
        .expect("trả về conversationId")
        .to_string();
    assert!(conv_id.starts_with("conv_"));

    // Từ chối kênh telegram khi tạo hội thoại từ desktop.
    let bad_channel = call_as(
        &state,
        CommandPrincipal::TauriWidget,
        "memory:create_conversation",
        json!({ "channel": "telegram" }),
    )
    .await;
    assert!(
        bad_channel.is_err(),
        "desktop create_conversation không được chấp nhận channel='telegram'"
    );

    let list = call_as(
        &state,
        CommandPrincipal::TauriWidget,
        "memory:list_conversations",
        json!({ "limit": 10 }),
    )
    .await
    .expect("TauriWidget phải được gọi memory:list_conversations");
    assert_eq!(list["conversations"].as_array().unwrap().len(), 1);
    assert_eq!(list["encryptionStatus"], "custom_key");

    let detail = call_as(
        &state,
        CommandPrincipal::TauriWidget,
        "memory:get_conversation",
        json!({ "conversationId": conv_id }),
    )
    .await
    .expect("TauriWidget phải được gọi memory:get_conversation");
    assert_eq!(detail["conversation"]["title"], "Hội thoại từ Widget");

    // 2) TauriWidget PHẢI BỊ TỪ CHỐI các lệnh phá huỷ / xuất hàng loạt / ghim.
    for (cmd, payload) in [
        (
            "memory:export_data",
            json!({ "scope": "all", "format": "json" }),
        ),
        (
            "memory:delete_conversation",
            json!({ "conversationId": conv_id, "dryRun": true }),
        ),
        (
            "memory:sweep_history_retention",
            json!({ "maxAgeDays": 90, "dryRun": true }),
        ),
        (
            "memory:set_conversation_pinned",
            json!({ "conversationId": conv_id, "pinned": true }),
        ),
    ] {
        let res = call_as(&state, CommandPrincipal::TauriWidget, cmd, payload).await;
        assert!(
            res.is_err(),
            "TauriWidget PHẢI bị chặn khi gọi {cmd} (chống exfiltration / xoá trái phép)"
        );
    }

    // 3) Telegram và TauriSetup PHẢI BỊ TỪ CHỐI toàn bộ 6 lệnh lịch sử/xuất.
    for principal in [CommandPrincipal::Telegram, CommandPrincipal::TauriSetup] {
        for cmd in [
            "memory:list_conversations",
            "memory:get_conversation",
            "memory:create_conversation",
            "memory:set_conversation_pinned",
            "memory:sweep_history_retention",
            "memory:export_data",
        ] {
            let res = call_as(
                &state,
                principal,
                cmd,
                json!({ "conversationId": conv_id, "scope": "all", "maxAgeDays": 90, "pinned": true }),
            )
            .await;
            assert!(res.is_err(), "{principal:?} PHẢI bị chặn khi gọi {cmd}");
        }
    }

    // 4) TauriDashboard được gọi đầy đủ cả 6 lệnh.
    let exported = call_as(
        &state,
        CommandPrincipal::TauriDashboard,
        "memory:export_data",
        json!({ "scope": "all" }),
    )
    .await
    .expect("TauriDashboard phải được gọi memory:export_data");
    assert_eq!(exported["format"], "json");
    assert_eq!(exported["schemaVersion"], 1);
}

#[tokio::test]
async fn k59_pr2_export_data_json_and_markdown_denylist_and_fail_closed() {
    let live_secret = "k59-pr2-live-export-key-32-bytes";
    let state = make_test_state(live_secret);
    let old_key = EncryptionEngine::new("k59-pr2-old-locked-key-32-bytes!");

    let foreign_canary = "TELEGRAM_FOREIGN_SECRET_CANARY_991";
    let backup_canary = "FACTS_LOCKED_BACKUP_CANARY_772";
    let checkpoint_canary = "AGENT_CHECKPOINT_SECRET_CANARY_553";
    let superseded_canary = "EXPIRED_SUPERSEDED_FACT_CANARY_441";
    let abs_path_canary = r"C:\Users\Admin\PrivateModels\gemma-4-E4B.gguf";

    {
        let conn = state.db.writer.get().unwrap();
        // Hội thoại local: 1 tin mở được + 1 tin bị khoá bằng khoá cũ + đường dẫn model tuyệt đối.
        history::append_message(
            &conn,
            &state.crypto,
            "local",
            "conv-exp-1",
            "widget",
            "user",
            "Xin chào Lyra, ghi nhớ dự án ORION-7 nhé.",
            None,
            None,
            Some(1_796_000_000_000),
        )
        .unwrap();
        history::append_message(
            &conn,
            &old_key,
            "local",
            "conv-exp-1",
            "widget",
            "assistant",
            "Tin nhắn từ khoá cũ sẽ bị khoá",
            None,
            Some(abs_path_canary),
            Some(1_796_000_060_000),
        )
        .unwrap();

        // Hội thoại của owner khác (telegram:42) — TUYỆT ĐỐI KHÔNG ĐƯỢC XUẤT.
        history::append_turn_pair(
            &conn,
            &state.crypto,
            "telegram:42",
            "conv-tg-foreign",
            "telegram",
            foreign_canary,
            "Trả lời riêng của telegram:42",
            None,
            None,
            Some(1_796_000_100_000),
        )
        .unwrap();

        // Facts: 1 active mở được, 1 active bị khoá, 1 superseded (không xuất).
        conn.execute(
            "INSERT INTO facts (fact_id, subject, predicate, value, object_value, scope, origin, key, updated_at)
             VALUES ('f-active-ok', 'user', 'project', ?1, ?1, 'personal', 'user_edited', 'user_project', 1796000000000)",
            [state.crypto.encrypt("Dự án ORION-7").unwrap()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO facts (fact_id, subject, predicate, value, object_value, scope, origin, key, updated_at)
             VALUES ('f-active-locked', 'user', 'note', ?1, ?1, 'personal', 'explicit', 'locked_note', 1796000000000)",
            [old_key.encrypt("Ghi chú bị khoá").unwrap()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO facts (fact_id, subject, predicate, value, object_value, scope, origin, key, valid_to, expired_at, updated_at)
             VALUES ('f-old-superseded', 'user', 'old', ?1, ?1, 'personal', 'inferred', 'old_key', 1796000000000, 1796000000000, 1796000000000)",
            [state.crypto.encrypt(superseded_canary).unwrap()],
        )
        .unwrap();

        // Bảng bị cấm xuất (denylist): facts_locked_backup & agent_checkpoints.
        conn.execute(
            "INSERT INTO facts_locked_backup (key, value, backed_up_at) VALUES ('backup_k', ?1, 1)",
            [backup_canary],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO agent_checkpoints (thread_id, state_json) VALUES ('conv-exp-1', ?1)",
            [checkpoint_canary],
        )
        .unwrap();
    }

    // 1) Xuất toàn bộ (mặc định JSON + includeFacts = true theo QD-K46-0712 mục 5).
    let all_json_resp = call_as(
        &state,
        CommandPrincipal::TauriDashboard,
        "memory:export_data",
        json!({ "scope": "all" }),
    )
    .await
    .expect("export all JSON");
    assert_eq!(all_json_resp["format"], "json");
    assert!(
        all_json_resp["filenameSuggested"]
            .as_str()
            .unwrap()
            .ends_with(".json")
    );
    assert_eq!(all_json_resp["stats"]["conversations"], 1);
    assert_eq!(all_json_resp["stats"]["messages"], 2);
    assert_eq!(all_json_resp["stats"]["facts"], 2);
    assert_eq!(
        all_json_resp["stats"]["skippedLocked"], 2,
        "1 tin nhắn locked + 1 fact locked = 2 bản ghi bị khoá"
    );

    let json_content = all_json_resp["content"].as_str().unwrap();
    let parsed: Value = serde_json::from_str(json_content).expect("JSON xuất phải hợp lệ cú pháp");
    assert_eq!(parsed["schemaVersion"], 1);
    assert_eq!(parsed["conversations"][0]["conversationId"], "conv-exp-1");
    assert_eq!(
        parsed["conversations"][0]["messages"][1]["content"],
        LOCKED_PLACEHOLDER
    );
    assert_eq!(
        parsed["conversations"][0]["messages"][1]["modelId"], "gemma-4-E4B.gguf",
        "modelId chỉ được xuất basename"
    );

    // 2) Xuất một hội thoại (mặc định Markdown + includeFacts = false theo QD-K46-0712 mục 5).
    let single_md_resp = call_as(
        &state,
        CommandPrincipal::TauriDashboard,
        "memory:export_data",
        json!({ "scope": "single", "conversationId": "conv-exp-1" }),
    )
    .await
    .expect("export single Markdown");
    assert_eq!(single_md_resp["format"], "markdown");
    assert!(
        single_md_resp["filenameSuggested"]
            .as_str()
            .unwrap()
            .ends_with(".md")
    );
    assert_eq!(single_md_resp["stats"]["facts"], 0);
    assert_eq!(single_md_resp["stats"]["skippedLocked"], 1);
    let md_single = single_md_resp["content"].as_str().unwrap();
    assert!(md_single.contains("Xin chào Lyra, ghi nhớ dự án ORION-7 nhé."));
    assert!(md_single.contains(LOCKED_PLACEHOLDER));
    assert!(!md_single.contains("## Ký ức đã nhớ"));

    // 3) Xuất toàn bộ dạng Markdown (có kèm facts).
    let all_md_resp = call_as(
        &state,
        CommandPrincipal::TauriDashboard,
        "memory:export_data",
        json!({ "scope": "all", "format": "markdown" }),
    )
    .await
    .expect("export all Markdown");
    let md_all = all_md_resp["content"].as_str().unwrap();
    assert!(md_all.contains("## Ký ức đã nhớ"));
    assert!(md_all.contains("Dự án ORION-7"));

    // 4) Kiểm tra denylist cứng trên CẢ JSON lẫn Markdown.
    for (label, content) in [
        ("json", json_content),
        ("md_single", md_single),
        ("md_all", md_all),
    ] {
        for forbidden in [
            "v2:",
            live_secret,
            foreign_canary,
            "conv-tg-foreign",
            backup_canary,
            checkpoint_canary,
            superseded_canary,
            r"C:\Users\Admin\PrivateModels",
            "PrivateModels",
        ] {
            assert!(
                !content.contains(forbidden),
                "Denylist vi phạm trong bản xuất {label}: phát hiện chuỗi cấm '{forbidden}'"
            );
        }
    }

    // 5) Cố xuất hội thoại của owner khác (`telegram:42`) phải bị từ chối như không tồn tại.
    let cross_owner_export = call_as(
        &state,
        CommandPrincipal::TauriDashboard,
        "memory:export_data",
        json!({ "scope": "single", "conversationId": "conv-tg-foreign" }),
    )
    .await;
    assert!(
        cross_owner_export.is_err(),
        "không được xuất hội thoại thuộc owner_domain khác"
    );
}

#[tokio::test]
async fn k59_pr2_ipc_pin_and_sweep_history_retention_preserves_memories() {
    let state = make_test_state("k59-pr2-sweep-ipc-key-32-bytes!!");

    {
        let conn = state.db.writer.get().unwrap();
        let old_ts = 100_i64;
        history::append_turn_pair(
            &conn,
            &state.crypto,
            "local",
            "conv-ipc-expired",
            "widget",
            "Câu hỏi cũ quá hạn",
            "Trả lời cũ quá hạn",
            Some("evt-ipc-exp-1"),
            None,
            Some(old_ts),
        )
        .unwrap();
        history::append_turn_pair(
            &conn,
            &state.crypto,
            "local",
            "conv-ipc-pinned",
            "widget",
            "Câu hỏi cũ nhưng được ghim",
            "Trả lời ghim",
            None,
            None,
            Some(old_ts),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO events (eventId, timestamp, domain, category, consolidation_status)
             VALUES ('evt-ipc-exp-1', 100, 'memory_owner:local', 'conversation:conv-ipc-expired', 'consolidated')",
            [],
        )
        .unwrap();
    }

    // Ghim hội thoại `conv-ipc-pinned` qua IPC Dashboard.
    let pin_resp = call_as(
        &state,
        CommandPrincipal::TauriDashboard,
        "memory:set_conversation_pinned",
        json!({ "conversationId": "conv-ipc-pinned", "pinned": true }),
    )
    .await
    .expect("pin conversation via IPC");
    assert_eq!(pin_resp["updated"], true);

    // Dry-run mặc định trước khi dọn.
    let preview = call_as(
        &state,
        CommandPrincipal::TauriDashboard,
        "memory:sweep_history_retention",
        json!({ "maxAgeDays": 90 }),
    )
    .await
    .expect("dry-run history sweep");
    assert_eq!(preview["dryRun"], true);
    assert_eq!(preview["deletedConversations"], 1);
    assert_eq!(preview["skippedPinned"], 1);

    // Thực thi dọn: chỉ mất `conv-ipc-expired`, còn `conv-ipc-pinned` và bảng `events` giữ nguyên.
    let executed = call_as(
        &state,
        CommandPrincipal::TauriDashboard,
        "memory:sweep_history_retention",
        json!({ "maxAgeDays": 90, "dryRun": false }),
    )
    .await
    .expect("execute history sweep");
    assert_eq!(executed["dryRun"], false);
    assert_eq!(executed["deletedConversations"], 1);
    assert_eq!(executed["deletedMessages"], 2);
    assert_eq!(executed["skippedPinned"], 1);

    let list_after = call_as(
        &state,
        CommandPrincipal::TauriDashboard,
        "memory:list_conversations",
        json!({ "limit": 10 }),
    )
    .await
    .unwrap();
    let remaining = list_after["conversations"].as_array().unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0]["conversationId"], "conv-ipc-pinned");

    let conn = state.db.readers.get().unwrap();
    let events_left: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM events WHERE eventId = 'evt-ipc-exp-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        events_left, 1,
        "memory:sweep_history_retention không được xoá bảng events"
    );
}

#[test]
fn k59_pr2_history_config_defaults_and_validation() {
    let dir = std::env::temp_dir().join(format!("liva-k59-cfg-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg_path = dir.join("liva-config.json");

    // Mặc định khi chưa có tệp cấu hình (QD-K46-0712 mục 1 & 2).
    let default_cfg = load_history_config_from(&cfg_path);
    assert_eq!(
        default_cfg,
        HistoryConfig {
            enabled: DEFAULT_HISTORY_ENABLED,
            retention_days: DEFAULT_HISTORY_RETENTION_DAYS,
        }
    );
    assert!(default_cfg.enabled);
    assert_eq!(default_cfg.retention_days, Some(90));

    // Hợp lệ: tắt lưu & chọn không tự xoá (`null`).
    update_config_at(
        &cfg_path,
        &json!({ "history": { "enabled": false, "retentionDays": null } }),
    )
    .expect("chấp nhận enabled=false & retentionDays=null");
    assert_eq!(
        load_history_config_from(&cfg_path),
        HistoryConfig {
            enabled: false,
            retention_days: None,
        }
    );

    // Hợp lệ: bật lưu & đổi sang 30 ngày.
    update_config_at(
        &cfg_path,
        &json!({ "history": { "enabled": true, "retentionDays": 30 } }),
    )
    .expect("chấp nhận retentionDays=30");
    assert_eq!(
        load_history_config_from(&cfg_path),
        HistoryConfig {
            enabled: true,
            retention_days: Some(30),
        }
    );

    // Từ chối cấu hình sai kiểu / ngoài miền.
    for bad in [
        json!({ "history": "invalid" }),
        json!({ "history": { "enabled": "true" } }),
        json!({ "history": { "retentionDays": 0 } }),
        json!({ "history": { "retentionDays": -7 } }),
        json!({ "history": { "retentionDays": 999_999 } }),
        json!({ "history": { "retentionDays": "90" } }),
    ] {
        assert!(
            update_config_at(&cfg_path, &bad).is_err(),
            "phải từ chối patch history sai: {bad}"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}
