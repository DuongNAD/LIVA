//! K51 (`L3-SCOPE-DELETE`, an ninh / BL-53 / N77):
//! Kiểm thử cô lập phạm vi L3, xoá tận gốc qua `delete_conversation` / retention /
//! `delete_subject`, dựng lại CSR RAM, và nâng cấp schema v17 -> v18.

use liva_native_core::agent::graph::ConversationMemoryScope;
use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::db::{
    self, DatabasePool, MEMORY_VECTOR_DIM, persist_conversation_event_vector,
};
use liva_native_core::memory_consolidation::consume_pending_once;
use rusqlite::params;

static K51_DB_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn temp_db_path(label: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let n = K51_DB_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "liva-k51-{label}-{}-{}-{n}.db",
        std::process::id(),
        nanos
    ));
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
    path
}

fn cleanup_db_files(path: &std::path::Path) {
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
}

#[tokio::test]
async fn k51_step0_repro_l3_survives_delete_conversation_and_csr() {
    let pool = DatabasePool::new_in_memory().expect("in-memory db");
    let crypto = EncryptionEngine::new("k51-step0-repro-key-32-bytes!!!!");
    let vector = vec![0.05_f32; MEMORY_VECTOR_DIM];

    let scope_a =
        ConversationMemoryScope::new("telegram:42", "telegram_chat:dm_42").expect("valid scope A");
    {
        let conn = pool.writer.get().expect("writer");
        persist_conversation_event_vector(
            &conn,
            &crypto,
            "turn_dm_secret_1",
            "User: Trâm làm việc tại Zeta Labs. Zeta Labs nằm ở Đà Lạt.\nAssistant: Đã ghi nhớ.",
            &vector,
            scope_a.storage_domain(),
            scope_a.storage_category(),
        )
        .expect("persist scope A turn");
    }

    let batch = consume_pending_once(&pool, &crypto, 25)
        .await
        .expect("consolidate scope A");
    assert!(
        batch.l3_triples_extracted >= 2,
        "phải trích được >= 2 bộ ba L3 từ lượt phạm vi A, thực tế {}",
        batch.l3_triples_extracted
    );

    // Xoá hội thoại của phạm vi A phải xoá sạch L3 trong SQLite và dựng lại CSR.
    {
        let conn = pool.writer.get().expect("writer");
        let del = db::delete_conversation(&conn, "telegram:42", "telegram_chat:dm_42", false)
            .expect("delete scope A conversation");
        assert_eq!(del.counts.events, 1);
        assert!(del.counts.l3_edges >= 2);
        assert!(del.counts.l3_nodes >= 3);

        let remaining_edges: i64 = conn
            .query_row("SELECT COUNT(*) FROM l3_edges", [], |r| r.get(0))
            .expect("count l3_edges");
        assert_eq!(
            remaining_edges, 0,
            "Xoá hội thoại xong nhưng còn {remaining_edges} cạnh L3 trong SQLite"
        );
        let remaining_nodes: i64 = conn
            .query_row("SELECT COUNT(*) FROM l3_nodes", [], |r| r.get(0))
            .expect("count l3_nodes");
        assert_eq!(
            remaining_nodes, 0,
            "Xoá hội thoại xong nhưng còn {remaining_nodes} nút L3 mồ côi trong SQLite"
        );
    }

    let graph_after = pool.get_compiled_csr_graph();
    assert!(
        graph_after.find_seed_nodes("Trâm làm ở đâu?", 3).is_empty(),
        "CSR RAM vẫn giữ nút đã xoá"
    );
    assert_eq!(graph_after.edge_count(), 0);
}

#[tokio::test]
async fn k51_delete_conversation_dry_run_execute_preserves_other_conv_and_shared_nodes() {
    let path = temp_db_path("conv-delete");
    let pool = DatabasePool::new(&path).expect("create db");
    let crypto = EncryptionEngine::new("k51-conv-delete-key-32-bytes!!!!");
    let vector = vec![0.05_f32; MEMORY_VECTOR_DIM];
    let canary_org = "HeliosCanary9942";

    let scope_del = ConversationMemoryScope::new("local", "conv_secret").unwrap();
    let scope_keep = ConversationMemoryScope::new("local", "conv_keep").unwrap();

    {
        let conn = pool.writer.get().expect("writer");
        // Cả hai hội thoại cùng nhắc tới "Đà Lạt" (nút dùng chung), nhưng chỉ `conv_secret`
        // có tổ chức bí mật `HeliosCanary9942`.
        persist_conversation_event_vector(
            &conn,
            &crypto,
            "turn_secret_1",
            &format!(
                "User: Ngọc làm việc tại {canary_org}. {canary_org} nằm ở Đà Lạt.\nAssistant: Đã nhớ."
            ),
            &vector,
            scope_del.storage_domain(),
            scope_del.storage_category(),
        )
        .unwrap();
        persist_conversation_event_vector(
            &conn,
            &crypto,
            "turn_keep_1",
            "User: Minh làm việc tại Vega Labs. Vega Labs nằm ở Đà Lạt.\nAssistant: Đã nhớ.",
            &vector,
            scope_keep.storage_domain(),
            scope_keep.storage_category(),
        )
        .unwrap();
    }

    let batch = consume_pending_once(&pool, &crypto, 25)
        .await
        .expect("consolidate");
    assert!(batch.l3_triples_extracted >= 4);

    // Kiểm tra nhãn nguồn đã ghi đúng trong l3_edges.
    {
        let conn = pool.writer.get().expect("writer");
        let tagged: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM l3_edges
                 WHERE owner_domain = 'memory_owner:local'
                   AND category = 'conversation:conv_secret'
                   AND source_vec_id = 'turn_secret_1'
                   AND created_at > 0",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            tagged >= 2,
            "cạnh L3 phải gắn đúng nhãn nguồn, got {tagged}"
        );

        // 1. Dry-run báo đúng số lượng nhưng không xoá gì.
        let preview = db::delete_conversation(&conn, "local", "conv_secret", true)
            .expect("dry run delete_conversation");
        assert!(preview.dry_run);
        assert!(preview.counts.l3_edges >= 2);
        // Ngọc + HeliosCanary9942 bị mồ côi, còn "Đà Lạt" dùng chung với conv_keep nên giữ lại.
        assert_eq!(preview.counts.l3_nodes, 2);

        let edges_after_dry: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM l3_edges WHERE category = 'conversation:conv_secret'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(edges_after_dry, preview.counts.l3_edges);

        // 2. Xoá thật.
        let deleted = db::delete_conversation(&conn, "local", "conv_secret", false)
            .expect("execute delete_conversation");
        assert!(!deleted.dry_run);
        assert_eq!(deleted.counts.l3_edges, preview.counts.l3_edges);
        assert_eq!(deleted.counts.l3_nodes, 2);
        assert!(deleted.wal_truncated);

        // Hội thoại giữ lại và nút dùng chung "Đà Lạt" vẫn còn nguyên.
        let kept_edges: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM l3_edges WHERE category = 'conversation:conv_keep'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(kept_edges >= 2);
        let dalat_exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM l3_nodes WHERE id = 'Đà Lạt'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(dalat_exists, 1, "nút dùng chung phải được giữ lại");
        let canary_exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM l3_nodes WHERE id = ?1",
                [canary_org],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(canary_exists, 0, "nút mồ côi bí mật phải bị xoá khỏi đĩa");
    }

    // 3. CSR RAM phải tự dựng lại: không còn HeliosCanary9942, vẫn còn Vega Labs.
    let csr = pool.get_compiled_csr_graph();
    let scoped_local = csr.filter_by_scope("memory_owner:local", None);
    assert!(
        scoped_local
            .find_seed_nodes(&format!("{canary_org} ở đâu?"), 3)
            .is_empty(),
        "CSR RAM vẫn giữ thực thể đã xoá"
    );
    assert!(
        !scoped_local
            .find_seed_nodes("Vega Labs ở đâu?", 3)
            .is_empty(),
        "CSR RAM làm mất thực thể của hội thoại còn lại"
    );

    // 4. Kiểm byte trên file SQLite: plaintext canary không còn trên đĩa.
    drop(pool);
    let bytes = std::fs::read(&path).expect("read db bytes");
    assert!(
        !bytes
            .windows(canary_org.len())
            .any(|w| w == canary_org.as_bytes()),
        "Plaintext thực thể L3 đã xoá vẫn còn trong byte SQLite"
    );
    cleanup_db_files(&path);
}

#[tokio::test]
async fn k51_retention_sweep_deletes_expired_l3_and_rebuilds_csr() {
    let pool = DatabasePool::new_in_memory().expect("in-memory db");
    let crypto = EncryptionEngine::new("k51-retention-key-32-bytes!!!!!!");
    let vector = vec![0.05_f32; MEMORY_VECTOR_DIM];
    let cutoff = 1_000_000_i64;

    {
        let conn = pool.writer.get().expect("writer");
        persist_conversation_event_vector(
            &conn,
            &crypto,
            "turn_old_1",
            "User: Hùng làm việc tại OldCorp.\nAssistant: Đã nhớ.",
            &vector,
            "memory_owner:local",
            "conversation:conv_old",
        )
        .unwrap();
        persist_conversation_event_vector(
            &conn,
            &crypto,
            "turn_new_1",
            "User: Phúc làm việc tại FreshCorp.\nAssistant: Đã nhớ.",
            &vector,
            "memory_owner:local",
            "conversation:conv_new",
        )
        .unwrap();
        // Đặt timestamp quá khứ cho conv_old, tương lai cho conv_new trước khi consolidate.
        conn.execute(
            "UPDATE events SET timestamp = 100 WHERE eventId = 'turn_old_1'",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE vectors_meta SET created_at = 100 WHERE vec_id = 'turn_old_1'",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE events SET timestamp = ?1 WHERE eventId = 'turn_new_1'",
            [cutoff + 5_000],
        )
        .unwrap();
        conn.execute(
            "UPDATE vectors_meta SET created_at = ?1 WHERE vec_id = 'turn_new_1'",
            [cutoff + 5_000],
        )
        .unwrap();
    }

    let batch = consume_pending_once(&pool, &crypto, 25)
        .await
        .expect("consolidate");
    assert!(batch.l3_triples_extracted >= 2);

    // Trước retention: CSR thấy cả OldCorp và FreshCorp.
    assert!(
        !pool
            .get_compiled_csr_graph()
            .filter_by_scope("memory_owner:local", None)
            .find_seed_nodes("OldCorp", 3)
            .is_empty()
    );

    // Chạy retention sweep.
    {
        let conn = pool.writer.get().expect("writer");
        let report = db::sweep_conversation_retention(&conn, "local", cutoff, 10, false)
            .expect("retention sweep");
        assert_eq!(report.candidates, vec!["conv_old".to_string()]);
        assert_eq!(report.deletions.len(), 1);
        assert!(report.deletions[0].counts.l3_edges >= 1);

        let old_edges: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM l3_edges WHERE category = 'conversation:conv_old'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(old_edges, 0);
        let new_edges: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM l3_edges WHERE category = 'conversation:conv_new'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(new_edges >= 1);
    }

    // Sau retention: CSR RAM tự dựng lại, OldCorp biến mất, FreshCorp còn nguyên.
    let csr = pool
        .get_compiled_csr_graph()
        .filter_by_scope("memory_owner:local", None);
    assert!(
        csr.find_seed_nodes("OldCorp", 3).is_empty(),
        "Retention xong nhưng OldCorp vẫn còn trong CSR RAM"
    );
    assert!(
        !csr.find_seed_nodes("FreshCorp", 3).is_empty(),
        "FreshCorp bị mất oan sau retention"
    );
}

#[tokio::test]
async fn k51_delete_subject_isolates_l3_per_owner_and_rebuilds_csr() {
    let pool = DatabasePool::new_in_memory().expect("in-memory db");
    let crypto = EncryptionEngine::new("k51-subject-l3-key-32-bytes!!!!!");
    let vector = vec![0.05_f32; MEMORY_VECTOR_DIM];

    {
        let conn = pool.writer.get().expect("writer");
        persist_conversation_event_vector(
            &conn,
            &crypto,
            "turn_local_1",
            "User: Sơn làm việc tại LocalWorks.\nAssistant: Đã nhớ.",
            &vector,
            "memory_owner:local",
            "conversation:local_1",
        )
        .unwrap();
        persist_conversation_event_vector(
            &conn,
            &crypto,
            "turn_tg_1",
            "User: Vy làm việc tại RemoteWorks.\nAssistant: Đã nhớ.",
            &vector,
            "memory_owner:telegram:42",
            "conversation:telegram_chat:42",
        )
        .unwrap();
    }

    let batch = consume_pending_once(&pool, &crypto, 25).await.unwrap();
    assert!(batch.l3_triples_extracted >= 2);

    // 1. Xoá subject `local` chỉ xoá L3 của `local`, giữ nguyên L3 của `telegram:42`.
    {
        let conn = pool.writer.get().expect("writer");
        let rep = db::delete_subject(&conn, "local", false).expect("delete local subject");
        assert!(rep.counts.l3_edges >= 1);
        let tg_edges: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM l3_edges WHERE owner_domain = 'memory_owner:telegram:42'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            tg_edges >= 1,
            "delete_subject(local) không được xoá cạnh L3 của telegram:42"
        );
    }

    let csr_after_local = pool.get_compiled_csr_graph();
    assert!(
        csr_after_local
            .filter_by_scope("memory_owner:local", None)
            .find_seed_nodes("LocalWorks", 3)
            .is_empty()
    );
    assert!(
        !csr_after_local
            .filter_by_scope("memory_owner:telegram:42", None)
            .find_seed_nodes("RemoteWorks", 3)
            .is_empty()
    );

    // 2. Xoá subject `telegram:42` xoá sạch L3 của `telegram:42` và dựng lại CSR.
    {
        let conn = pool.writer.get().expect("writer");
        let rep = db::delete_subject(&conn, "telegram:42", false).expect("delete telegram:42");
        assert!(rep.counts.l3_edges >= 1);
        assert!(rep.counts.l3_nodes >= 2);
        let total_edges: i64 = conn
            .query_row("SELECT COUNT(*) FROM l3_edges", [], |r| r.get(0))
            .unwrap();
        assert_eq!(total_edges, 0);
    }

    assert_eq!(pool.get_compiled_csr_graph().edge_count(), 0);
}

#[test]
fn k51_migration_v17_to_v18_tags_legacy_edges_and_is_idempotent() {
    let path = temp_db_path("mig-v17-v18");
    {
        // Dựng DB v18 rồi hạ bảng l3_edges về đúng cấu trúc v17 + user_version = 17.
        let pool = DatabasePool::new(&path).expect("bootstrap db");
        let conn = pool.writer.get().unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             DROP TABLE l3_edges;
             CREATE TABLE l3_edges (
                 source TEXT NOT NULL,
                 target TEXT NOT NULL,
                 relation TEXT NOT NULL,
                 weight REAL DEFAULT 1.0,
                 obsolete INTEGER DEFAULT 0,
                 PRIMARY KEY (source, target, relation),
                 FOREIGN KEY(source) REFERENCES l3_nodes(id),
                 FOREIGN KEY(target) REFERENCES l3_nodes(id)
             );
             INSERT INTO l3_nodes (id, label, properties) VALUES ('LegacyUser', 'LegacyUser', '{}');
             INSERT INTO l3_nodes (id, label, properties) VALUES ('LegacyOrg', 'LegacyOrg', '{}');
             INSERT INTO l3_edges (source, target, relation, weight, obsolete)
             VALUES ('LegacyUser', 'LegacyOrg', 'works_at', 1.0, 0);
             PRAGMA foreign_keys = ON;
             PRAGMA user_version = 17;",
        )
        .unwrap();
    }

    // Mở lại: tự nâng v17 -> v18, gán dữ liệu cũ về memory_owner:local / conversation:legacy.
    {
        let pool = DatabasePool::new(&path).expect("migrate v17 -> v18");
        let conn = pool.writer.get().unwrap();
        let ver: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, db::SCHEMA_VERSION);
        assert!(ver >= 18);

        let (owner, cat, src_vec, created_at): (String, String, String, i64) = conn
            .query_row(
                "SELECT owner_domain, category, source_vec_id, created_at
                 FROM l3_edges WHERE source = 'LegacyUser'",
                params![],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(owner, "memory_owner:local");
        assert_eq!(cat, "conversation:legacy");
        assert_eq!(src_vec, "");
        assert!(created_at > 0);

        let csr = pool.get_compiled_csr_graph();
        assert!(
            !csr.filter_by_scope("memory_owner:local", None)
                .find_seed_nodes("LegacyUser", 3)
                .is_empty()
        );
        assert!(
            csr.filter_by_scope("memory_owner:telegram:42", None)
                .find_seed_nodes("LegacyUser", 3)
                .is_empty(),
            "Dữ liệu legacy không được rò sang telegram"
        );
        assert!(
            csr.filter_by_scope("memory_owner:local", Some("conversation:other"))
                .find_seed_nodes("LegacyUser", 3)
                .is_empty(),
            "Dữ liệu legacy không được rò vào phiên audience-scoped khác"
        );
    }

    // Kiểm idempotent: tua ngược user_version = 17 trên bảng đã có đủ cột và mở lại không lỗi.
    {
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch("PRAGMA user_version = 17;").unwrap();
    }
    {
        let pool = DatabasePool::new(&path).expect("idempotent re-run v18");
        let conn = pool.writer.get().unwrap();
        let ver: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, db::SCHEMA_VERSION);
    }

    cleanup_db_files(&path);
}

#[tokio::test]
async fn k51_per_db_csr_generation_isolates_unrelated_pools_and_invalidates_same_file_db() {
    // 1. Hai DatabasePool::new_in_memory độc lập: xoá L3 trên pool_b KHÔNG được
    // làm đổi generation hay kích rebuild_csr_graph() của pool_a đang ghi song song.
    let pool_a = DatabasePool::new_in_memory().expect("pool_a");
    let pool_b = DatabasePool::new_in_memory().expect("pool_b");
    let crypto = EncryptionEngine::new("k51-per-db-isolation-key-32byte!");

    pool_a
        .insert_l3_triple("AlphaNode", "links", "BetaNode", 0.9)
        .await
        .expect("seed pool_a");
    let gen_a_before = pool_a.writer.get().unwrap();
    let counter_a =
        liva_native_core::db::csr_graph::l3_generation_counter_for_conn(&gen_a_before, false);
    let val_a_before = counter_a.load(std::sync::atomic::Ordering::Acquire);
    drop(gen_a_before);

    // Gieo và xoá L3 trên pool_b
    let vec_b = vec![0.11_f32; MEMORY_VECTOR_DIM];
    {
        let conn_b = pool_b.writer.get().unwrap();
        persist_conversation_event_vector(
            &conn_b,
            &crypto,
            "turn_iso_b_1",
            "User: Minh làm việc tại BetaLab.\nAssistant: Đã nhớ.",
            &vec_b,
            "memory_owner:local",
            "conversation:conv_b_iso",
        )
        .unwrap();
    }
    consume_pending_once(&pool_b, &crypto, 16).await.unwrap();
    {
        let conn_b = pool_b.writer.get().unwrap();
        let report = db::delete_conversation(&conn_b, "local", "conv_b_iso", false).unwrap();
        assert!(report.counts.l3_edges > 0, "pool_b phải có cạnh L3 để xoá");
    }

    assert_eq!(
        counter_a.load(std::sync::atomic::Ordering::Acquire),
        val_a_before,
        "Xoá L3 trên pool_b tuyệt đối không được tăng bộ đếm thế hệ của pool_a"
    );

    // 2. DB dạng tệp: xoá qua một Connection mở riêng tới CÙNG đường dẫn tệp PHẢI
    // tự động báo hỏng bộ đệm CsrGraph của DatabasePool đang mở tệp đó.
    let path = temp_db_path("k51_file_invalidation");
    cleanup_db_files(&path);
    {
        let file_pool = DatabasePool::new(&path).expect("file pool");
        file_pool
            .insert_l3_triple("FileOwnerEntity", "lives_in", "DaNang", 0.9)
            .await
            .expect("seed file pool");
        assert!(
            !file_pool
                .get_compiled_csr_graph()
                .find_seed_nodes("FileOwnerEntity", 3)
                .is_empty()
        );

        let external_conn = rusqlite::Connection::open(&path).expect("external conn");
        let report = db::delete_subject(&external_conn, "local", false).unwrap();
        assert!(report.counts.l3_edges > 0);

        let rebuilt = file_pool.get_compiled_csr_graph();
        assert!(
            rebuilt.find_seed_nodes("FileOwnerEntity", 3).is_empty(),
            "DatabasePool phải tự rebuild CsrGraph sau khi một kết nối khác xoá L3 trên cùng file DB"
        );
    }
    cleanup_db_files(&path);
}
