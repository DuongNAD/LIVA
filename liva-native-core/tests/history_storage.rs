//! Bộ kiểm thử tích hợp K59 PR 1 (`HISTORY-BUILD`, `QD-K46-0712` + `QD-MEMORY-0712`):
//! 1. Migration `17 -> 20` giữ dữ liệu cũ, idempotent và từ chối schema mới hơn.
//! 2. Mã hoá AES-256-GCM `v2:` tại chỗ, không lưu đường dẫn model tuyệt đối, không FTS5 plaintext,
//!    đọc fail-closed khi sai khoá hoặc ciphertext bị hỏng.
//! 3. Cô lập theo `owner_domain` và phân trang cursor.
//! 4. Dọn tự động lịch sử hiển thị (`sweep_history_retention`): chỉ xoá `conversations` +
//!    `conversation_messages` quá hạn chưa ghim; giữ nguyên `events`, `vectors_meta`, `vec_idx`,
//!    `facts` và hội thoại ghim (`QD-K46-0712`).
//! 5. Người dùng xoá một hội thoại (`delete_conversation`): xoá trọn gói tin nhắn + RAG +
//!    fact `inferred`/`explicit` + `fact_evidence`/`facts_fts` + tombstone `evidence_log`,
//!    nhưng **bảo toàn** fact `origin = 'user_edited'` (`QD-K46-0712`).
//! 6. `delete_subject` dọn sạch `conversations` + `conversation_messages` theo chủ và
//!    `rekey_personal_data_encryption` xoay khoá sạch bảng lịch sử.

use liva_native_core::db::{self, Fact, history};
use liva_native_core::{DatabasePool, EncryptionEngine};
use rusqlite::params;

static HIST_TEST_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn temp_db_path(label: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let counter = HIST_TEST_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "liva-k59-{label}-{}-{}-{}.db",
        std::process::id(),
        nanos,
        counter
    ));
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(format!("{}-wal", path.display()));
    let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    path
}

fn cleanup_db_files(path: &std::path::Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(format!("{}-wal", path.display()));
    let _ = std::fs::remove_file(format!("{}-shm", path.display()));
}

#[test]
fn k59_migration_v17_to_v20_preserves_data_idempotent_and_rejects_future_version() {
    let path = temp_db_path("mig-v17-v20");
    let crypto = EncryptionEngine::new("k59-migration-test-key-32-bytes!");

    // Dựng DB ở schema 17 giả lập (có sẵn facts/events/vectors_meta, chưa có bảng lịch sử).
    {
        let pool = DatabasePool::new(&path).expect("tạo DB ban đầu");
        let conn = pool.writer.get().unwrap();
        let fact = Fact {
            key: "legacy_fact_k59".to_string(),
            value: "Dữ liệu cũ trước migration 20".to_string(),
            createdAt: "2026-12-07".to_string(),
            updatedAt: "2026-12-07".to_string(),
            ttlDays: None,
            source: "explicit".to_string(),
            category: Some("profile".to_string()),
            importance: 0.8,
            confidenceScore: 1.0,
            sourceTurnId: None,
            memory_strength: 1.0,
            last_accessed_at: 0,
            access_count: 0,
        };
        db::set_fact(&conn, &crypto, &fact).unwrap();
        conn.execute_batch(
            "DROP TABLE IF EXISTS conversation_messages;
             DROP TABLE IF EXISTS conversations;
             PRAGMA user_version = 17;",
        )
        .unwrap();
    }

    // Mở lại: tự động nâng 17 -> SCHEMA_VERSION (20), giữ nguyên dữ liệu cũ.
    {
        let pool = DatabasePool::new(&path).expect("nâng cấp từ v17 lên v20");
        let conn = pool.writer.get().unwrap();
        let v: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, db::SCHEMA_VERSION);
        assert_eq!(v, 20);

        let legacy_val_enc: String = conn
            .query_row(
                "SELECT value FROM facts WHERE key = 'legacy_fact_k59'",
                [],
                |r| r.get(0),
            )
            .expect("dữ liệu facts trước migration phải còn nguyên");
        assert_eq!(
            crypto.read_fact(&legacy_val_enc).into_value(),
            "Dữ liệu cũ trước migration 20"
        );

        let table_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'table' AND name IN ('conversations', 'conversation_messages')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(table_count, 2);

        // Xác nhận không có cột `thinking_enc` (QD-K46-0712 mục 4) và không có bảng FTS5 hội thoại.
        let has_thinking_col: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('conversation_messages')
                 WHERE name = 'thinking_enc'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(has_thinking_col, 0, "QD-K46-0712: không lưu cột thinking");

        let fts_conv_tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'table' AND name LIKE '%conversation%fts%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            fts_conv_tables, 0,
            "không được tạo bảng FTS5 plaintext cho lịch sử hội thoại"
        );

        history::append_turn_pair(
            &conn,
            &crypto,
            "local",
            "conv-idempotent",
            "widget",
            "Xin chào Lyra",
            "Chào bạn, tôi nghe đây.",
            None,
            Some("gemma-4-E4B.gguf"),
            Some(1_700_000_000_000),
        )
        .unwrap();

        // Hạ user_version xuống 17 để kiểm tính idempotent khi chạy lại migration 20.
        conn.execute_batch("PRAGMA user_version = 17;").unwrap();
    }

    // Chạy lại migration 20 phải idempotent và giữ nguyên hội thoại vừa lưu.
    {
        let pool = DatabasePool::new(&path).expect("chạy lại migration 20 idempotent");
        let conn = pool.writer.get().unwrap();
        let detail =
            history::get_conversation(&conn, &crypto, "local", "conv-idempotent", 50, None)
                .unwrap()
                .expect("hội thoại phải còn sau migration idempotent");
        assert_eq!(detail.messages.len(), 2);
        assert_eq!(detail.messages[0].content, "Xin chào Lyra");

        // Nâng user_version lên SCHEMA_VERSION + 1 để kiểm từ chối mở DB mới hơn.
        conn.execute_batch(&format!(
            "PRAGMA user_version = {};",
            db::SCHEMA_VERSION + 1
        ))
        .unwrap();
    }

    let err = DatabasePool::new(&path)
        .err()
        .expect("DB ở schema mới hơn phải bị từ chối rõ ràng");
    let err_msg = err.to_string();
    assert!(
        err_msg.contains("schema version"),
        "thông báo lỗi phải nêu rõ schema version, nhận được: {err_msg}"
    );

    cleanup_db_files(&path);
}

#[test]
fn k59_history_encryption_at_rest_and_fail_closed_wrong_key() {
    let path = temp_db_path("enc-fail-closed");
    let right_key = EncryptionEngine::new("k59-right-encryption-key-32bytes");
    let wrong_key = EncryptionEngine::new("k59-wrong-encryption-key-32bytes");
    let default_key =
        EncryptionEngine::new_rescue(liva_native_core::crypto::DEFAULT_ENCRYPTION_KEY);

    assert_eq!(history::encryption_status(&default_key), "default_key");
    assert_eq!(history::encryption_status(&right_key), "custom_key");

    let title_canary = "BÍ_MẬT_TIÊU_ĐỀ_K59_TiếngViệt_91a8";
    let user_canary = "Số thẻ nội bộ K59_USER_CANARY_7741 cần mã hoá tuyệt đối";
    let reply_canary = "Tôi đã ghi nhận K59_REPLY_CANARY_8820 trên máy cục bộ.";

    {
        let pool = DatabasePool::new(&path).expect("tạo DB");
        let conn = pool.writer.get().unwrap();

        let created = history::create_conversation(
            &conn,
            &right_key,
            "local",
            Some("conv-secret-1"),
            "widget",
            Some(title_canary),
            Some(10_000),
        )
        .unwrap();
        assert_eq!(created.title, title_canary);
        assert!(!created.title_locked);

        let (u_msg, a_msg) = history::append_turn_pair(
            &conn,
            &right_key,
            "local",
            "conv-secret-1",
            "widget",
            user_canary,
            reply_canary,
            Some("evt-sec-1"),
            Some(r"D:\LIVA_Models\gemma-4-E4B-it-qat-UD-Q4_K_XL.gguf"),
            Some(10_500),
        )
        .unwrap();
        assert_eq!(u_msg.seq, 1);
        assert_eq!(a_msg.seq, 2);
        assert_eq!(
            a_msg.model_id.as_deref(),
            Some("gemma-4-E4B-it-qat-UD-Q4_K_XL.gguf"),
            "model_id chỉ được lưu basename, không lưu đường dẫn đĩa"
        );

        // 1) Kiểm tra raw SQLite: bắt buộc tiền tố `v2:` và không chứa plaintext.
        let raw_title: String = conn
            .query_row(
                "SELECT title_enc FROM conversations WHERE conversation_id = 'conv-secret-1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            raw_title.starts_with("v2:"),
            "title_enc phải có tiền tố v2:"
        );
        assert!(!raw_title.contains(title_canary));

        let raw_contents: Vec<String> = {
            let mut stmt = conn
                .prepare(
                    "SELECT content_enc FROM conversation_messages
                     WHERE conversation_id = 'conv-secret-1' ORDER BY seq ASC",
                )
                .unwrap();
            stmt.query_map([], |r| r.get(0))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        assert_eq!(raw_contents.len(), 2);
        for raw in &raw_contents {
            assert!(raw.starts_with("v2:"), "content_enc phải có tiền tố v2:");
            assert!(!raw.contains(user_canary));
            assert!(!raw.contains(reply_canary));
        }

        // 2) Đọc bằng đúng khoá -> trả nguyên văn UTF-8 tiếng Việt.
        let ok_detail =
            history::get_conversation(&conn, &right_key, "local", "conv-secret-1", 50, None)
                .unwrap()
                .unwrap();
        assert_eq!(ok_detail.conversation.title, title_canary);
        assert!(!ok_detail.conversation.title_locked);
        assert_eq!(ok_detail.locked_count, 0);
        assert_eq!(ok_detail.messages[0].content, user_canary);
        assert_eq!(ok_detail.messages[1].content, reply_canary);

        // 3) Đọc bằng sai khoá -> fail-closed tuyệt đối, không rò `v2:...`.
        let locked_page =
            history::list_conversations(&conn, &wrong_key, "local", 30, None, None).unwrap();
        assert_eq!(locked_page.conversations.len(), 1);
        assert!(locked_page.conversations[0].title_locked);
        assert_eq!(locked_page.conversations[0].title, "");

        let locked_detail =
            history::get_conversation(&conn, &wrong_key, "local", "conv-secret-1", 50, None)
                .unwrap()
                .unwrap();
        assert!(locked_detail.conversation.title_locked);
        assert_eq!(locked_detail.conversation.title, "");
        assert_eq!(locked_detail.locked_count, 2);
        for msg in &locked_detail.messages {
            assert!(msg.locked);
            assert_eq!(msg.content, "");
            assert!(!msg.content.contains("v2:"));
        }

        // 4) Bị chèn plaintext giả mạo hoặc ciphertext hỏng -> vẫn fail-closed.
        conn.execute(
            "UPDATE conversation_messages SET content_enc = 'plaintext_tampered_bypass'
             WHERE conversation_id = 'conv-secret-1' AND seq = 1",
            [],
        )
        .unwrap();
        let tampered_detail =
            history::get_conversation(&conn, &right_key, "local", "conv-secret-1", 50, None)
                .unwrap()
                .unwrap();
        assert_eq!(tampered_detail.locked_count, 1);
        assert!(tampered_detail.messages[0].locked);
        assert_eq!(tampered_detail.messages[0].content, "");
        assert!(!tampered_detail.messages[1].locked);
        assert_eq!(tampered_detail.messages[1].content, reply_canary);
    }

    // Kiểm tra file SQLite trên đĩa không chứa plaintext (chú ý seq=1 vừa sửa ở trên nên chỉ kiểm canary gốc).
    let raw_bytes = std::fs::read(&path).unwrap();
    for needle in [title_canary, user_canary, reply_canary] {
        assert!(
            !raw_bytes
                .windows(needle.len())
                .any(|w| w == needle.as_bytes()),
            "plaintext '{needle}' không được xuất hiện trên byte đĩa SQLite"
        );
    }

    cleanup_db_files(&path);
}

#[test]
fn k59_history_cross_owner_isolation_and_pagination() {
    let pool = DatabasePool::new_in_memory().expect("in-memory db");
    let crypto = EncryptionEngine::new("k59-isolation-key-32-bytes-long!");
    let conn = pool.writer.get().unwrap();

    for (idx, ts) in [(1, 1000_i64), (2, 2000), (3, 3000)] {
        let conv_id = format!("conv-local-{idx}");
        history::append_turn_pair(
            &conn,
            &crypto,
            "local",
            &conv_id,
            if idx == 2 { "voice" } else { "widget" },
            &format!("Câu hỏi số {idx}"),
            &format!("Trả lời số {idx}"),
            None,
            None,
            Some(ts),
        )
        .unwrap();
    }
    history::append_turn_pair(
        &conn,
        &crypto,
        "telegram:42",
        "conv-tg-1",
        "telegram",
        "Tin nhắn riêng Telegram",
        "Phản hồi Telegram",
        None,
        None,
        Some(4000),
    )
    .unwrap();

    // Cross-owner hijacking: telegram:42 cố ghi vào conversation_id của local phải bị từ chối.
    let hijack = history::append_message(
        &conn,
        &crypto,
        "telegram:42",
        "conv-local-1",
        "telegram",
        "user",
        "cố chen vào hội thoại local",
        None,
        None,
        Some(5000),
    );
    assert!(
        hijack.is_err(),
        "không được phép ghi đè/chen vào conversation_id của owner_domain khác"
    );

    // Cross-owner read: local không thấy conv-tg-1, telegram:42 không thấy conv-local-1.
    assert!(
        history::get_conversation(&conn, &crypto, "local", "conv-tg-1", 50, None)
            .unwrap()
            .is_none()
    );
    assert!(
        history::get_conversation(&conn, &crypto, "telegram:42", "conv-local-1", 50, None)
            .unwrap()
            .is_none()
    );

    // Phân trang list_conversations (limit = 2).
    let page1 = history::list_conversations(&conn, &crypto, "local", 2, None, None).unwrap();
    assert_eq!(page1.conversations.len(), 2);
    assert!(page1.has_more);
    assert_eq!(page1.conversations[0].conversation_id, "conv-local-3");
    assert_eq!(page1.conversations[1].conversation_id, "conv-local-2");
    assert_eq!(page1.next_cursor_ms, Some(2000));

    let page2 = history::list_conversations(&conn, &crypto, "local", 2, page1.next_cursor_ms, None)
        .unwrap();
    assert_eq!(page2.conversations.len(), 1);
    assert!(!page2.has_more);
    assert_eq!(page2.conversations[0].conversation_id, "conv-local-1");

    // Lọc theo channel = voice.
    let voice_only =
        history::list_conversations(&conn, &crypto, "local", 10, None, Some("voice")).unwrap();
    assert_eq!(voice_only.conversations.len(), 1);
    assert_eq!(voice_only.conversations[0].conversation_id, "conv-local-2");

    // Phân trang before_seq trong get_conversation.
    history::append_turn_pair(
        &conn,
        &crypto,
        "local",
        "conv-local-1",
        "widget",
        "Câu hỏi lượt 2",
        "Trả lời lượt 2",
        None,
        None,
        Some(3500),
    )
    .unwrap();
    let tail = history::get_conversation(&conn, &crypto, "local", "conv-local-1", 2, None)
        .unwrap()
        .unwrap();
    assert!(tail.has_more);
    assert_eq!(tail.messages.len(), 2);
    assert_eq!(tail.messages[0].seq, 3);
    assert_eq!(tail.messages[1].seq, 4);

    let older = history::get_conversation(&conn, &crypto, "local", "conv-local-1", 2, Some(3))
        .unwrap()
        .unwrap();
    assert!(!older.has_more);
    assert_eq!(older.messages.len(), 2);
    assert_eq!(older.messages[0].seq, 1);
    assert_eq!(older.messages[1].seq, 2);
}

#[test]
fn k59_auto_history_retention_deletes_only_display_history_and_keeps_memories_and_pinned() {
    let path = temp_db_path("auto-retention");
    let pool = DatabasePool::new(&path).expect("tạo DB");
    let crypto = EncryptionEngine::new("k59-retention-key-32-bytes-long!");
    let conn = pool.writer.get().unwrap();
    let vector = vec![0.03_f32; db::MEMORY_VECTOR_DIM];
    let cutoff = 1_000_000_i64;

    // 1) Hội thoại quá hạn (chưa ghim): có ĐẦY ĐỦ lịch sử hiển thị + events + vectors_meta + vec_idx + facts.
    let expired_conv = "conv-expired";
    let expired_evt = "evt-expired-1";
    history::append_turn_pair(
        &conn,
        &crypto,
        "local",
        expired_conv,
        "widget",
        "Tin nhắn cũ sẽ bị dọn khỏi bảng hiển thị",
        "Phản hồi cũ sẽ bị dọn khỏi bảng hiển thị",
        Some(expired_evt),
        Some("gemma-4-E4B.gguf"),
        Some(100),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO events (eventId, timestamp, domain, category, consolidation_status)
         VALUES (?1, 100, 'memory_owner:local', 'conversation:conv-expired', 'consolidated')",
        [expired_evt],
    )
    .unwrap();
    db::upsert_vector(
        &conn,
        &crypto,
        expired_evt,
        "conversation_turn",
        "Ký ức sự kiện phải được giữ khi dọn lịch sử hiển thị",
        &vector,
        Some("memory_owner:local"),
        Some("conversation:conv-expired"),
        None,
        None,
        Some(&[expired_evt.to_string()]),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO facts (
             fact_id, subject, predicate, value, object_value, scope, origin, key, sourceTurnId
         ) VALUES (
             'fact-exp-inferred', 'user', 'likes', ?1, ?1, 'personal', 'inferred',
             'likes_coffee_exp', ?2
         )",
        params![crypto.encrypt("cà phê đen").unwrap(), expired_evt],
    )
    .unwrap();

    // 2) Hội thoại quá hạn NHƯNG ĐƯỢC GHIM -> phải giữ nguyên.
    history::append_turn_pair(
        &conn,
        &crypto,
        "local",
        "conv-pinned",
        "widget",
        "Ghi chú ghim quan trọng",
        "Đã ghim cho bạn.",
        None,
        None,
        Some(100),
    )
    .unwrap();
    assert!(history::set_conversation_pinned(&conn, "local", "conv-pinned", true).unwrap());

    // 3) Hội thoại mới hơn cutoff -> phải giữ nguyên.
    history::append_turn_pair(
        &conn,
        &crypto,
        "local",
        "conv-recent",
        "widget",
        "Câu hỏi gần đây",
        "Trả lời gần đây",
        None,
        None,
        Some(cutoff + 5_000),
    )
    .unwrap();

    // 4) Hội thoại quá hạn của chủ khác (telegram:42) -> không được chạm.
    history::append_turn_pair(
        &conn,
        &crypto,
        "telegram:42",
        "conv-tg-old",
        "telegram",
        "Tin nhắn Telegram cũ",
        "Trả lời Telegram cũ",
        None,
        None,
        Some(50),
    )
    .unwrap();

    // Dry-run: xem trước chính xác, không xoá dữ liệu.
    let preview = db::sweep_history_retention(&conn, "local", cutoff, 25, true).unwrap();
    assert!(preview.dry_run);
    assert_eq!(preview.candidates, vec![expired_conv]);
    assert_eq!(preview.deleted_conversations, 1);
    assert_eq!(preview.deleted_messages, 2);
    assert_eq!(preview.skipped_pinned, 1);
    assert!(!preview.has_more);
    assert!(!preview.wal_truncated);
    assert!(
        history::get_conversation(&conn, &crypto, "local", expired_conv, 50, None)
            .unwrap()
            .is_some(),
        "dry-run không được xoá bảng conversations"
    );

    // Thực thi dọn tự động: chỉ mất bản hiển thị của `conv-expired`, ký ức RAG & facts còn nguyên!
    let report = db::sweep_history_retention(&conn, "local", cutoff, 25, false).unwrap();
    assert!(!report.dry_run);
    assert_eq!(report.candidates, vec![expired_conv]);
    assert_eq!(report.deleted_conversations, 1);
    assert_eq!(report.deleted_messages, 2);
    assert_eq!(report.skipped_pinned, 1);
    assert!(report.wal_truncated);

    // Tin nhắn & đầu mục hội thoại quá hạn đã biến mất.
    assert!(
        history::get_conversation(&conn, &crypto, "local", expired_conv, 50, None)
            .unwrap()
            .is_none()
    );
    let remaining_exp_msgs: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM conversation_messages WHERE conversation_id = ?1",
            [expired_conv],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(remaining_exp_msgs, 0);

    // BẤT BIẾN QD-K46-0712 + QD-MEMORY-0712: events, vectors_meta, vec_idx, facts PHẢI CÒN NGUYÊN!
    for (table, sql) in [
        (
            "events",
            "SELECT COUNT(*) FROM events WHERE eventId = 'evt-expired-1'",
        ),
        (
            "vectors_meta",
            "SELECT COUNT(*) FROM vectors_meta WHERE vec_id = 'evt-expired-1'",
        ),
        (
            "vec_idx",
            "SELECT COUNT(*) FROM vec_idx WHERE rowid IN (SELECT id FROM vectors_meta WHERE vec_id = 'evt-expired-1')",
        ),
        (
            "facts",
            "SELECT COUNT(*) FROM facts WHERE fact_id = 'fact-exp-inferred'",
        ),
    ] {
        let n: i64 = conn.query_row(sql, [], |r| r.get(0)).unwrap();
        assert_eq!(
            n, 1,
            "dọn tự động lịch sử hiển thị KHÔNG ĐƯỢC xoá bảng ký ức {table}"
        );
    }

    // Hội thoại ghim, hội thoại mới và chủ telegram:42 vẫn nguyên vẹn.
    assert!(
        history::get_conversation(&conn, &crypto, "local", "conv-pinned", 50, None)
            .unwrap()
            .is_some()
    );
    assert!(
        history::get_conversation(&conn, &crypto, "local", "conv-recent", 50, None)
            .unwrap()
            .is_some()
    );
    assert!(
        history::get_conversation(&conn, &crypto, "telegram:42", "conv-tg-old", 50, None)
            .unwrap()
            .is_some()
    );

    drop(conn);
    drop(pool);
    cleanup_db_files(&path);
}

#[test]
fn k59_user_delete_conversation_cascades_and_preserves_user_edited_facts() {
    let path = temp_db_path("user-delete-preserve-edited");
    let pool = DatabasePool::new(&path).expect("tạo DB");
    let crypto = EncryptionEngine::new("k59-user-del-key-32-bytes-long!!");
    let old_key = EncryptionEngine::new("k59-old-locked-key-32-bytes-long");
    let conn = pool.writer.get().unwrap();
    let vector = vec![0.04_f32; db::MEMORY_VECTOR_DIM];

    let conv_del = "conv-user-del";
    let conv_keep = "conv-no-embedder-keep";
    let evt_del = "evt-user-del-1";
    let plaintext_canary = "K59_DELETED_CANARY_a83f12";

    // Ghi hội thoại cần xoá gồm 1 tin bằng khoá hiện tại và 1 tin bị khoá bằng khoá cũ.
    history::append_message(
        &conn,
        &crypto,
        "local",
        conv_del,
        "widget",
        "user",
        "Tin nhắn cần xoá vĩnh viễn",
        Some(evt_del),
        None,
        Some(20_000),
    )
    .unwrap();
    history::append_message(
        &conn,
        &old_key,
        "local",
        conv_del,
        "widget",
        "assistant",
        "Tin nhắn bị khoá từ khoá cũ vẫn phải xoá được",
        Some(evt_del),
        Some("gemma-4-E4B.gguf"),
        Some(20_500),
    )
    .unwrap();

    // Dựng đầy đủ projection: events, vectors_meta, vec_idx, vectors_fts, dlq, checkpoints, evidence_log.
    conn.execute(
        "INSERT INTO events (
             eventId, timestamp, rawUserMsg, rawAiReply, domain, category, consolidation_status
         ) VALUES (?1, 20000, ?2, 'reply', 'memory_owner:local', 'conversation:conv-user-del', 'dlq')",
        params![evt_del, plaintext_canary],
    )
    .unwrap();
    db::upsert_vector(
        &conn,
        &crypto,
        evt_del,
        "conversation_turn",
        "transcript sẽ bị xoá",
        &vector,
        Some("memory_owner:local"),
        Some("conversation:conv-user-del"),
        None,
        None,
        Some(&[evt_del.to_string()]),
    )
    .unwrap();
    let vec_rowid: i64 = conn
        .query_row(
            "SELECT id FROM vectors_meta WHERE vec_id = ?1",
            [evt_del],
            |r| r.get(0),
        )
        .unwrap();
    conn.execute(
        "INSERT OR REPLACE INTO vectors_fts (rowid, content) VALUES (?1, ?2)",
        params![vec_rowid, plaintext_canary],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO dlq_consolidation (session_id, failed_step, error_msg, retry_count, status, created_at)
         VALUES (?1, 'extract', 'fixture', 1, 'pending', 20000)",
        [evt_del],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO agent_checkpoints (thread_id, state_json) VALUES (?1, ?2)",
        params![conv_del, crypto.encrypt(r#"{"state":"secret"}"#).unwrap()],
    )
    .unwrap();

    // Evidence log append-only (có trigger cấm DELETE, chỉ cho tombstone UPDATE).
    conn.execute(
        "INSERT INTO evidence_log (
             evidence_id, raw_content_nfc, nfc_content, content, blake3_hash,
             source_channel, source_type, session_id, turn_id, principal, channel
         ) VALUES (
             'ev-k59-1', 'nội dung chứng cứ', 'nội dung chứng cứ', 'nội dung chứng cứ', 'hash-ev-k59-1',
             'desktop', 'desktop', ?1, ?2, 'owner', 'desktop'
         )",
        params![conv_del, evt_del],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO evidence_log (
             evidence_id, raw_content_nfc, nfc_content, content, blake3_hash,
             source_channel, source_type, session_id, turn_id, principal, channel
         ) VALUES (
             'ev-k59-keep', 'chứng cứ hội thoại khác', 'chứng cứ hội thoại khác', 'chứng cứ hội thoại khác', 'hash-ev-k59-keep',
             'desktop', 'desktop', ?1, 'evt-keep-1', 'owner', 'desktop'
         )",
        params![conv_keep],
    )
    .unwrap();

    // Ba fact cùng gắn `sourceTurnId = evt_del`:
    // 1) inferred -> PHẢI MẤT
    // 2) explicit -> PHẢI MẤT
    // 3) user_edited -> PHẢI CÒN NGUYÊN (QD-K46-0712 + K53 PLAN §5 mục 3)
    for (fact_id, key, origin, val) in [
        ("fact-del-inferred", "job_inferred", "inferred", "Kỹ sư cũ"),
        ("fact-del-explicit", "city_explicit", "explicit", "Hà Nội"),
        (
            "fact-keep-user-edited",
            "name_user_edited",
            "user_edited",
            "Nguyễn Văn An (tự sửa)",
        ),
    ] {
        let enc_val = crypto.encrypt(val).unwrap();
        conn.execute(
            "INSERT INTO facts (
                 fact_id, subject, predicate, value, object_value, scope, origin, key, sourceTurnId
             ) VALUES (?1, 'user', ?2, ?3, ?3, 'personal', ?4, ?2, ?5)",
            params![fact_id, key, enc_val, origin, evt_del],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO fact_evidence (fact_id, evidence_id, confidence_weight, extracted_at)
             VALUES (?1, 'ev-k59-1', 1.0, 20000)",
            [fact_id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO facts_fts (fact_id, subject, predicate, form_nfc, form_folded, form_bigram)
             VALUES (?1, 'user', ?2, ?2, ?2, ?2)",
            params![fact_id, key],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO facts_locked_backup (key, value, backed_up_at) VALUES (?1, ?2, 20000)",
            params![key, crypto.encrypt("backup").unwrap()],
        )
        .unwrap();
    }

    // Hội thoại khác (không có embedder — chỉ có bảng lịch sử) phải còn nguyên vẹn.
    history::append_turn_pair(
        &conn,
        &crypto,
        "local",
        conv_keep,
        "widget",
        "Hội thoại giữ lại",
        "Phản hồi giữ lại",
        None,
        None,
        Some(25_000),
    )
    .unwrap();

    // Bước 1: dry-run xem trước số lượng thật.
    let preview = db::delete_conversation(&conn, "local", conv_del, true).unwrap();
    assert!(preview.dry_run);
    assert_eq!(preview.counts.conversations, 1);
    assert_eq!(preview.counts.conversation_messages, 2);
    assert_eq!(preview.counts.events, 1);
    assert_eq!(preview.counts.vectors_meta, 1);
    assert_eq!(preview.counts.vec_idx, 1);
    assert_eq!(preview.counts.vectors_fts, 1);
    assert_eq!(preview.counts.checkpoints, 1);
    assert_eq!(preview.counts.dlq, 1);
    assert_eq!(preview.counts.facts, 2, "chỉ đếm 2 fact inferred/explicit");
    assert_eq!(
        preview.counts.facts_user_edited_preserved, 1,
        "phải báo rõ 1 fact user_edited được giữ lại"
    );
    assert_eq!(preview.counts.fact_backups, 2);
    assert_eq!(preview.counts.fact_evidence, 2);
    assert_eq!(preview.counts.facts_fts, 2);
    assert_eq!(preview.counts.evidence_tombstoned, 1);

    // Bước 2: thực thi xoá.
    let deleted = db::delete_conversation(&conn, "local", conv_del, false).unwrap();
    assert!(!deleted.dry_run);
    assert!(deleted.wal_truncated);
    assert_eq!(deleted.counts, preview.counts);

    // Bảng của hội thoại bị xoá = 0 dòng.
    for (label, sql) in [
        (
            "conversations",
            "SELECT COUNT(*) FROM conversations WHERE conversation_id = 'conv-user-del'",
        ),
        (
            "conversation_messages",
            "SELECT COUNT(*) FROM conversation_messages WHERE conversation_id = 'conv-user-del'",
        ),
        (
            "events",
            "SELECT COUNT(*) FROM events WHERE eventId = 'evt-user-del-1'",
        ),
        (
            "vectors_meta",
            "SELECT COUNT(*) FROM vectors_meta WHERE vec_id = 'evt-user-del-1'",
        ),
        (
            "agent_checkpoints",
            "SELECT COUNT(*) FROM agent_checkpoints WHERE thread_id = 'conv-user-del'",
        ),
        (
            "facts inferred/explicit",
            "SELECT COUNT(*) FROM facts WHERE fact_id IN ('fact-del-inferred', 'fact-del-explicit')",
        ),
        (
            "fact_evidence inferred/explicit",
            "SELECT COUNT(*) FROM fact_evidence WHERE fact_id IN ('fact-del-inferred', 'fact-del-explicit')",
        ),
        (
            "facts_fts inferred/explicit",
            "SELECT COUNT(*) FROM facts_fts WHERE fact_id IN ('fact-del-inferred', 'fact-del-explicit')",
        ),
        (
            "facts_locked_backup inferred/explicit",
            "SELECT COUNT(*) FROM facts_locked_backup WHERE key IN ('job_inferred', 'city_explicit')",
        ),
    ] {
        let n: i64 = conn.query_row(sql, [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0, "{label} phải bằng 0 sau khi xoá hội thoại");
    }

    // BẤT BIẾN QD-K46-0712: fact `user_edited` (và liên kết/backup của nó) PHẢI CÒN NGUYÊN!
    for (label, sql) in [
        (
            "facts user_edited",
            "SELECT COUNT(*) FROM facts WHERE fact_id = 'fact-keep-user-edited' AND origin = 'user_edited'",
        ),
        (
            "fact_evidence user_edited",
            "SELECT COUNT(*) FROM fact_evidence WHERE fact_id = 'fact-keep-user-edited'",
        ),
        (
            "facts_fts user_edited",
            "SELECT COUNT(*) FROM facts_fts WHERE fact_id = 'fact-keep-user-edited'",
        ),
        (
            "facts_locked_backup user_edited",
            "SELECT COUNT(*) FROM facts_locked_backup WHERE key = 'name_user_edited'",
        ),
    ] {
        let n: i64 = conn.query_row(sql, [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1, "{label} phải được bảo toàn khi xoá hội thoại");
    }

    // `evidence_log` của hội thoại bị xoá đã được tombstone, của hội thoại khác chưa tombstone.
    let (tomb_at, tomb_reason): (Option<i64>, Option<String>) = conn
        .query_row(
            "SELECT tombstoned_at, tombstone_reason FROM evidence_log WHERE evidence_id = 'ev-k59-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(tomb_at.is_some());
    assert_eq!(tomb_reason.as_deref(), Some("conversation_deleted"));

    let keep_tomb: Option<i64> = conn
        .query_row(
            "SELECT tombstoned_at FROM evidence_log WHERE evidence_id = 'ev-k59-keep'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        keep_tomb.is_none(),
        "evidence_log hội thoại khác phải còn sống"
    );

    // Hội thoại khác không có embedder vẫn nguyên vẹn.
    let kept = history::get_conversation(&conn, &crypto, "local", conv_keep, 50, None)
        .unwrap()
        .expect("conv-keep phải còn nguyên");
    assert_eq!(kept.messages.len(), 2);

    // Sổ deletion_audit không chứa tên hay nội dung hội thoại.
    let audit_leaks: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM deletion_audit
             WHERE instr(counts_json, ?1) > 0 OR instr(scope_hash, ?1) > 0",
            [conv_del],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(audit_leaks, 0);

    // Byte trên đĩa & WAL không còn sót canary plaintext đã xoá.
    drop(conn);
    drop(pool);
    let db_bytes = std::fs::read(&path).unwrap();
    assert!(
        !db_bytes
            .windows(plaintext_canary.len())
            .any(|w| w == plaintext_canary.as_bytes()),
        "secure_delete + wal_checkpoint phải xoá sạch canary plaintext khỏi byte đĩa"
    );
    let wal_path = std::path::PathBuf::from(format!("{}-wal", path.display()));
    if wal_path.exists() {
        let wal_bytes = std::fs::read(&wal_path).unwrap();
        assert!(
            !wal_bytes
                .windows(plaintext_canary.len())
                .any(|w| w == plaintext_canary.as_bytes()),
            "canary plaintext không được còn trong WAL"
        );
    }

    cleanup_db_files(&path);
}

#[test]
fn k59_delete_subject_removes_conversations_and_rekey_rotates_history() {
    let pool = DatabasePool::new_in_memory().expect("in-memory db");
    let old_key = EncryptionEngine::new("k59-rekey-old-secret-32-bytes!!!");
    let new_key = EncryptionEngine::new("k59-rekey-new-secret-32-bytes!!!");
    let conn = pool.writer.get().unwrap();

    history::append_turn_pair(
        &conn,
        &old_key,
        "local",
        "conv-rekey-local",
        "widget",
        "Nội dung xoay khoá local",
        "Phản hồi xoay khoá local",
        None,
        None,
        Some(1_000),
    )
    .unwrap();
    history::append_turn_pair(
        &conn,
        &old_key,
        "telegram:99",
        "conv-rekey-tg",
        "telegram",
        "Nội dung xoay khoá telegram",
        "Phản hồi xoay khoá telegram",
        None,
        None,
        Some(2_000),
    )
    .unwrap();

    // Xoay khoá old_key -> new_key: cả tiêu đề và tin nhắn của cả 2 chủ đều xoay sạch.
    let rekey = db::rekey_personal_data_encryption(&conn, &new_key, &[&old_key]).unwrap();
    assert_eq!(rekey.locked, 0);
    assert_eq!(
        rekey.rekeyed, 6,
        "2 title_enc + 4 content_enc = 6 bản ghi phải được xoay khoá"
    );

    let local_after =
        history::get_conversation(&conn, &new_key, "local", "conv-rekey-local", 50, None)
            .unwrap()
            .unwrap();
    assert_eq!(local_after.locked_count, 0);
    assert_eq!(local_after.messages[0].content, "Nội dung xoay khoá local");
    assert!(
        history::get_conversation(&conn, &old_key, "local", "conv-rekey-local", 50, None)
            .unwrap()
            .unwrap()
            .conversation
            .title_locked,
        "khoá cũ không còn mở được dữ liệu sau khi rekey"
    );

    // Chèn thêm 1 fact user_edited ở local: `delete_subject("local")` PHẢI xoá cả fact này lẫn lịch sử local,
    // nhưng PHẢI giữ nguyên lịch sử của telegram:99.
    conn.execute(
        "INSERT INTO facts (fact_id, subject, predicate, value, object_value, scope, origin, key)
         VALUES ('fact-subj-edited', 'user', 'name', ?1, ?1, 'personal', 'user_edited', 'subj_name')",
        [new_key.encrypt("Chủ máy").unwrap()],
    )
    .unwrap();

    let sub_preview = db::delete_subject(&conn, "local", true).unwrap();
    assert_eq!(sub_preview.counts.conversations, 1);
    assert_eq!(sub_preview.counts.conversation_messages, 2);
    assert_eq!(sub_preview.counts.facts, 1);

    let sub_del = db::delete_subject(&conn, "local", false).unwrap();
    assert_eq!(sub_del.counts.conversations, 1);
    assert_eq!(sub_del.counts.conversation_messages, 2);
    assert_eq!(sub_del.counts.facts, 1);

    assert!(
        history::list_conversations(&conn, &new_key, "local", 10, None, None)
            .unwrap()
            .conversations
            .is_empty()
    );
    let local_facts: i64 = conn
        .query_row("SELECT COUNT(*) FROM facts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        local_facts, 0,
        "delete_subject(local) xoá cả fact user_edited"
    );

    // Chủ telegram:99 vẫn nguyên vẹn cho tới khi gọi delete_subject("telegram:99").
    assert_eq!(
        history::list_conversations(&conn, &new_key, "telegram:99", 10, None, None)
            .unwrap()
            .conversations
            .len(),
        1
    );
    let tg_del = db::delete_subject(&conn, "telegram:99", false).unwrap();
    assert_eq!(tg_del.counts.conversations, 1);
    assert_eq!(tg_del.counts.conversation_messages, 2);
    assert!(
        history::list_conversations(&conn, &new_key, "telegram:99", 10, None, None)
            .unwrap()
            .conversations
            .is_empty()
    );
}

#[test]
fn k59_delete_conversation_without_events_cascades_f16_facts_and_prefixed_evidence() {
    let path = temp_db_path("no-embedder-f16-delete");
    let pool = DatabasePool::new(&path).expect("tạo DB");
    let crypto = EncryptionEngine::new("k59-no-emb-f16-key-32-bytes-long");
    let conn = pool.writer.get().unwrap();

    // Kịch bản 1: Chủ local, `state.embedder == None` (0 dòng trong `events`),
    // nhưng K57 PR 1 (#222) đã ghi `evidence_log.session_id = "conversation:<conv_id>"`
    // (`channel = "tauri"`) cùng các fact F16 (`explicit`, `inferred`, `user_edited`).
    let conv_local = "conv-no-emb-local";
    let turn_local_msg = "turn_no_emb_local_msg";
    let turn_local_ev_only = "turn_no_emb_local_ev_only";
    let prefixed_local = format!("conversation:{conv_local}");

    history::append_turn_pair(
        &conn,
        &crypto,
        "local",
        conv_local,
        "widget",
        "Tôi tên Minh, nhớ giúp tôi nhé",
        "Tôi đã ghi nhớ tên của bạn.",
        Some(turn_local_msg),
        Some("gemma-4-E4B.gguf"),
        Some(30_000),
    )
    .unwrap();

    // Xác nhận hoàn toàn không có dòng nào trong `events`.
    let events_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
        .unwrap();
    assert_eq!(events_count, 0);

    // Chèn 2 dòng `evidence_log` với `session_id = "conversation:<conv_id>"` giống `memory_scope.rs:205`:
    // 1 dòng trùng `turn_local_msg`, 1 dòng chỉ có trong `evidence_log` (như khi tắt lưu lịch sử).
    for (ev_id, turn_id) in [
        ("ev-no-emb-1", turn_local_msg),
        ("ev-no-emb-2", turn_local_ev_only),
    ] {
        conn.execute(
            "INSERT INTO evidence_log (
                 evidence_id, raw_content_nfc, nfc_content, content, blake3_hash,
                 source_channel, source_type, session_id, turn_id, principal, channel
             ) VALUES (
                 ?1, 'chứng cứ không có embedder', 'chứng cứ không có embedder', 'chứng cứ không có embedder', ?2,
                 'tauri', 'tauri', ?3, ?4, 'owner', 'tauri'
             )",
            params![ev_id, format!("hash-{ev_id}"), prefixed_local, turn_id],
        )
        .unwrap();
    }

    // Chèn fact gắn `turn_local_msg` (explicit + user_edited) và `turn_local_ev_only` (inferred).
    for (fact_id, key, origin, turn_id, ev_id) in [
        (
            "fact-noemb-explicit",
            "personal:user:name",
            "explicit",
            turn_local_msg,
            "ev-no-emb-1",
        ),
        (
            "fact-noemb-inferred",
            "personal:user:hobby",
            "inferred",
            turn_local_ev_only,
            "ev-no-emb-2",
        ),
        (
            "fact-noemb-user-edited",
            "personal:user:city",
            "user_edited",
            turn_local_msg,
            "ev-no-emb-1",
        ),
    ] {
        let enc_val = crypto.encrypt("giá trị hồ sơ").unwrap();
        conn.execute(
            "INSERT INTO facts (
                 fact_id, subject, predicate, value, object_value, scope, origin, key, sourceTurnId
             ) VALUES (?1, 'user', ?2, ?3, ?3, 'personal', ?4, ?2, ?5)",
            params![fact_id, key, enc_val, origin, turn_id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO fact_evidence (fact_id, evidence_id, confidence_weight, extracted_at)
             VALUES (?1, ?2, 1.0, 30000)",
            params![fact_id, ev_id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO facts_fts (fact_id, subject, predicate, form_nfc, form_folded, form_bigram)
             VALUES (?1, 'user', ?2, ?2, ?2, ?2)",
            params![fact_id, key],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO facts_locked_backup (key, value, backed_up_at) VALUES (?1, ?2, 30000)",
            params![key, crypto.encrypt("backup").unwrap()],
        )
        .unwrap();
    }

    // Kịch bản 2: Telegram DM chủ máy (`owner = telegram:777`, `conv = telegram_chat:777`),
    // cũng 0 dòng trong `events`, `channel = 'telegram_owner_dm'`.
    let tg_owner = "telegram:777";
    let tg_conv = "telegram_chat:777";
    let tg_turn = "turn_tg_dm_no_emb";
    let tg_prefixed = format!("conversation:{tg_conv}");
    history::append_turn_pair(
        &conn,
        &crypto,
        tg_owner,
        tg_conv,
        "telegram",
        "Nhớ tôi làm ở Đà Nẵng nhé",
        "Đã ghi nhớ.",
        Some(tg_turn),
        None,
        Some(31_000),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO evidence_log (
             evidence_id, raw_content_nfc, nfc_content, content, blake3_hash,
             source_channel, source_type, session_id, turn_id, principal, channel
         ) VALUES (
             'ev-tg-dm-1', 'chứng cứ tg dm', 'chứng cứ tg dm', 'chứng cứ tg dm', 'hash-ev-tg-dm-1',
             'telegram_owner_dm', 'telegram_owner_dm', ?1, ?2, 'owner', 'telegram_owner_dm'
         )",
        params![tg_prefixed, tg_turn],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO facts (
             fact_id, subject, predicate, value, object_value, scope, origin, key, sourceTurnId
         ) VALUES ('fact-tg-dm-explicit', 'user', 'work_city', ?1, ?1, 'personal', 'explicit', 'personal:user:work_city', ?2)",
        params![crypto.encrypt("Đà Nẵng").unwrap(), tg_turn],
    )
    .unwrap();

    // Kiểm tra xoá hội thoại local khi 0 `events`: phải xoá 2 fact explicit/inferred,
    // giữ nguyên `user_edited`, tombstone cả 2 `evidence_log` của local,
    // và KHÔNG chạm dữ liệu Telegram DM `telegram:777`.
    let local_preview = db::delete_conversation(&conn, "local", conv_local, true).unwrap();
    assert_eq!(local_preview.counts.events, 0);
    assert_eq!(local_preview.counts.conversations, 1);
    assert_eq!(local_preview.counts.conversation_messages, 2);
    assert_eq!(local_preview.counts.facts, 2);
    assert_eq!(local_preview.counts.facts_user_edited_preserved, 1);
    assert_eq!(local_preview.counts.fact_backups, 2);
    assert_eq!(local_preview.counts.fact_evidence, 2);
    assert_eq!(local_preview.counts.facts_fts, 2);
    assert_eq!(local_preview.counts.evidence_tombstoned, 2);

    let local_del = db::delete_conversation(&conn, "local", conv_local, false).unwrap();
    assert_eq!(local_del.counts, local_preview.counts);

    let remaining_local_non_edited: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM facts WHERE fact_id IN ('fact-noemb-explicit', 'fact-noemb-inferred')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(remaining_local_non_edited, 0);

    let preserved_edited: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM facts WHERE fact_id = 'fact-noemb-user-edited' AND origin = 'user_edited'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(preserved_edited, 1);

    let tombstoned_local_ev: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM evidence_log
             WHERE evidence_id IN ('ev-no-emb-1', 'ev-no-emb-2')
               AND tombstoned_at IS NOT NULL
               AND tombstone_reason = 'conversation_deleted'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tombstoned_local_ev, 2);

    // Người dùng Telegram khác (`telegram:999`) cố xoá `telegram_chat:777` phải KHÔNG chạm được gì.
    let cross_owner = db::delete_conversation(&conn, "telegram:999", tg_conv, false).unwrap();
    assert_eq!(cross_owner.counts.facts, 0);
    assert_eq!(cross_owner.counts.evidence_tombstoned, 0);
    assert_eq!(cross_owner.counts.conversations, 0);

    // Đúng chủ `telegram:777` xoá `telegram_chat:777` (0 `events`) -> xoá sạch fact + tombstone `ev-tg-dm-1`.
    let tg_del = db::delete_conversation(&conn, tg_owner, tg_conv, false).unwrap();
    assert_eq!(tg_del.counts.conversations, 1);
    assert_eq!(tg_del.counts.conversation_messages, 2);
    assert_eq!(tg_del.counts.facts, 1);
    assert_eq!(tg_del.counts.evidence_tombstoned, 1);

    // Kịch bản 3: `delete_subject` non-local khi 0 `events` vẫn tombstone `evidence_log` qua `conversation_messages.source_event_id`.
    let tg_sub_owner = "telegram:888";
    let tg_sub_turn = "turn_tg_sub_no_emb";
    history::append_turn_pair(
        &conn,
        &crypto,
        tg_sub_owner,
        "telegram_chat:888",
        "telegram",
        "Tin nhắn xoá theo chủ thể",
        "Phản hồi",
        Some(tg_sub_turn),
        None,
        Some(32_000),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO evidence_log (
             evidence_id, raw_content_nfc, nfc_content, content, blake3_hash,
             source_channel, source_type, session_id, turn_id, principal, channel
         ) VALUES (
             'ev-tg-sub-1', 'chứng cứ tg sub', 'chứng cứ tg sub', 'chứng cứ tg sub', 'hash-ev-tg-sub-1',
             'telegram_owner_dm', 'telegram_owner_dm', 'conversation:telegram_chat:888', ?1, 'owner', 'telegram_owner_dm'
         )",
        [tg_sub_turn],
    )
    .unwrap();
    let tg_sub_del = db::delete_subject(&conn, tg_sub_owner, false).unwrap();
    assert_eq!(tg_sub_del.counts.conversations, 1);
    assert_eq!(tg_sub_del.counts.conversation_messages, 2);
    assert_eq!(tg_sub_del.counts.evidence_tombstoned, 1);

    drop(conn);
    drop(pool);
    cleanup_db_files(&path);
}
