//! K56 (`EMBED-MODEL-VERSION`) integration tests:
//! - Migration 17 -> 19 adds `vectors_meta.embedding_model_id`, tags legacy rows with the
//!   manifest default `<name>@<sha256>`, creates `idx_vectors_meta_embed_model`, and is idempotent.
//! - `upsert_vector` / `upsert_vector_with_model` persists and updates `embedding_model_id`.
//! - `search_similar_vectors` / `search_hybrid_vectors` strictly excludes vectors created by a
//!   different embedding model (even when closer in distance) and logs a `WARN` with exact count.

use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::db::{self, DatabasePool, MEMORY_VECTOR_DIM, MetadataFilter, SCHEMA_VERSION};
use liva_native_core::llm::embedder::{
    EmbeddingEngine, active_embedding_model_id, default_embedding_model_id, resolve_model_dir,
};
use std::io::{self, Write};
use std::sync::{Arc, Mutex};

const MODEL_OLD: &str = "intfloat/multilingual-e5-small-legacy@1111111111111111111111111111111111111111111111111111111111111111";
const MODEL_CUR: &str = "intfloat/multilingual-e5-small-int8@2222222222222222222222222222222222222222222222222222222222222222";

fn unit_vec(primary_idx: usize, secondary_idx: usize, secondary_weight: f32) -> Vec<f32> {
    let mut v = vec![0.0f32; MEMORY_VECTOR_DIM];
    v[primary_idx % MEMORY_VECTOR_DIM] = 1.0;
    if secondary_weight != 0.0 {
        v[secondary_idx % MEMORY_VECTOR_DIM] = secondary_weight;
    }
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        for x in &mut v {
            *x /= norm;
        }
    }
    v
}

#[derive(Clone, Default)]
struct SharedLogBuffer {
    buf: Arc<Mutex<Vec<u8>>>,
}

impl SharedLogBuffer {
    fn contents(&self) -> String {
        let guard = self.buf.lock().unwrap();
        String::from_utf8_lossy(&guard).into_owned()
    }

    fn clear(&self) {
        self.buf.lock().unwrap().clear();
    }
}

struct SharedLogWriter(Arc<Mutex<Vec<u8>>>);

impl Write for SharedLogWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for SharedLogBuffer {
    type Writer = SharedLogWriter;

    fn make_writer(&'a self) -> Self::Writer {
        SharedLogWriter(self.buf.clone())
    }
}

#[test]
fn k56_migration_v17_to_v19_tags_legacy_vectors_and_is_idempotent() {
    let dir = std::env::temp_dir().join(format!("liva_k56_mig_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("memory_v17.db");

    // 1. Tạo DB ở trạng thái giống v17: bảng vectors_meta CHƯA có cột embedding_model_id,
    //    PRAGMA user_version = 17, và đã có sẵn 2 vector cũ.
    let v_legacy = unit_vec(0, 1, 0.0);
    {
        let pool = DatabasePool::new(&db_path).expect("bootstrap db");
        let conn = pool.writer.get().unwrap();
        conn.execute_batch(
            "DROP INDEX IF EXISTS idx_vectors_meta_embed_model;
             DROP TABLE IF EXISTS vectors_meta;
             DELETE FROM vec_idx;
             CREATE TABLE vectors_meta (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 vec_id TEXT UNIQUE NOT NULL,
                 type TEXT NOT NULL,
                 content TEXT NOT NULL,
                 domain TEXT DEFAULT 'General',
                 category TEXT DEFAULT 'Uncategorized',
                 trace_keywords TEXT DEFAULT '[]',
                 file_target TEXT,
                 created_at INTEGER NOT NULL,
                 last_accessed_at INTEGER DEFAULT 0,
                 decay_weight REAL DEFAULT 1.0,
                 access_count INTEGER DEFAULT 0,
                 source_event_ids TEXT DEFAULT '[]'
             );
             CREATE INDEX idx_vectors_meta_type_domain_category ON vectors_meta (type, domain, category);
             CREATE INDEX idx_vectors_meta_created_at ON vectors_meta (created_at);
             PRAGMA user_version = 17;",
        )
        .expect("simulate v17 schema");

        let blob = bytemuck::cast_slice::<f32, u8>(&v_legacy);
        for (idx, vid) in ["legacy_1", "legacy_2"].iter().enumerate() {
            conn.execute(
                "INSERT INTO vectors_meta (vec_id, type, content, domain, category, created_at)
                 VALUES (?1, 'semantic_fact', ?2, 'memory_owner:local', 'legacy', 1700000000000)",
                (vid, format!("ky uc cu so {}", idx + 1)),
            )
            .unwrap();
            let row_id: i64 = conn
                .query_row(
                    "SELECT id FROM vectors_meta WHERE vec_id = ?1",
                    [vid],
                    |r| r.get(0),
                )
                .unwrap();
            conn.execute(
                "INSERT INTO vec_idx (rowid, embedding) VALUES (?1, vec_quantize_int8(?2, 'unit'))",
                (row_id, blob),
            )
            .unwrap();
        }
    }

    // 2. Mở lại qua DatabasePool::new -> phải tự nâng 17 -> 19 và gán định danh manifest mặc định.
    let default_id = default_embedding_model_id();
    {
        let pool = DatabasePool::new(&db_path).expect("migrate 17 -> 19");
        let conn = pool.writer.get().unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        assert!(version >= 19);

        let idx_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_vectors_meta_embed_model'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            idx_count, 1,
            "phải tạo chỉ mục idx_vectors_meta_embed_model"
        );

        for vid in ["legacy_1", "legacy_2"] {
            let model_id: String = conn
                .query_row(
                    "SELECT embedding_model_id FROM vectors_meta WHERE vec_id = ?1",
                    [vid],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(
                model_id, default_id,
                "vector cũ {vid} phải được gán định danh model mặc định từ manifest"
            );
        }

        // Vector cũ sau khi được gán nhãn phải tìm lại được khi tìm theo model mặc định.
        let engine = EncryptionEngine::new("k56-mig-secret");
        let filter = MetadataFilter {
            domain: Some("memory_owner:local".into()),
            ..Default::default()
        };
        let hits =
            db::search_similar_vectors_for_model(&conn, &engine, &v_legacy, 5, &filter, default_id)
                .expect("search migrated legacy vectors");
        assert_eq!(hits.len(), 2);

        // Đánh dấu 1 dòng sang model khác rồi hạ user_version = 17 để thử tính idempotent.
        conn.execute(
            "UPDATE vectors_meta SET embedding_model_id = ?1 WHERE vec_id = 'legacy_2'",
            [MODEL_CUR],
        )
        .unwrap();
        conn.execute_batch("PRAGMA user_version = 17;").unwrap();
    }

    // 3. Mở lại lần nữa -> không được lỗi duplicate column và không được ghi đè nhãn đã có.
    {
        let pool = DatabasePool::new(&db_path).expect("idempotent re-migration");
        let conn = pool.writer.get().unwrap();
        let v: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, SCHEMA_VERSION);
        assert!(v >= 19);
        let preserved: String = conn
            .query_row(
                "SELECT embedding_model_id FROM vectors_meta WHERE vec_id = 'legacy_2'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            preserved, MODEL_CUR,
            "chạy lại migration 19 không được ghi đè nhãn model đã có"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn k56_upsert_records_and_updates_embedding_model_id() {
    let pool = DatabasePool::new_in_memory().expect("db");
    let conn = pool.writer.get().unwrap();
    let engine = EncryptionEngine::new("k56-upsert-secret");
    let v1 = unit_vec(2, 3, 0.0);
    let v2 = unit_vec(4, 5, 0.0);

    // Từ chối embedding_model_id rỗng (fail-closed).
    let empty_err = db::upsert_vector_with_model(
        &conn,
        &engine,
        "vec_empty",
        "semantic_fact",
        "khong hop le",
        &v1,
        Some("memory_owner:local"),
        Some("test"),
        None,
        None,
        None,
        "   ",
    );
    assert!(
        empty_err.is_err(),
        "phải từ chối ghi vector với embedding_model_id rỗng"
    );

    // Ghi lần 1 với MODEL_OLD.
    db::upsert_vector_with_model(
        &conn,
        &engine,
        "vec_reembed_1",
        "semantic_fact",
        "Lan thích cà phê sữa đá",
        &v1,
        Some("memory_owner:local"),
        Some("prefs"),
        None,
        None,
        None,
        MODEL_OLD,
    )
    .expect("insert with MODEL_OLD");

    let stored1: String = conn
        .query_row(
            "SELECT embedding_model_id FROM vectors_meta WHERE vec_id = 'vec_reembed_1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored1, MODEL_OLD);

    // Upsert lại cùng vec_id với MODEL_CUR (mô phỏng nhúng lại) -> cột embedding_model_id phải đổi theo.
    db::upsert_vector_with_model(
        &conn,
        &engine,
        "vec_reembed_1",
        "semantic_fact",
        "Lan thích cà phê sữa đá",
        &v2,
        Some("memory_owner:local"),
        Some("prefs"),
        None,
        None,
        None,
        MODEL_CUR,
    )
    .expect("re-upsert with MODEL_CUR");

    let stored2: String = conn
        .query_row(
            "SELECT embedding_model_id FROM vectors_meta WHERE vec_id = 'vec_reembed_1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored2, MODEL_CUR);
}

#[test]
fn k56_search_excludes_different_model_vectors_even_when_closer() {
    let pool = DatabasePool::new_in_memory().expect("db");
    let conn = pool.writer.get().unwrap();
    let engine = EncryptionEngine::new("k56-filter-secret");

    let query = unit_vec(10, 11, 0.0);
    // 20 vector thuộc MODEL_OLD có khoảng cách = 0 (trùng khít query) để đánh bẫy nếu thiếu lọc pre-filter!
    for i in 0..20 {
        db::upsert_vector_with_model(
            &conn,
            &engine,
            &format!("old_vec_{i}"),
            "semantic_fact",
            &format!("du lieu model cu so {i}"),
            &query,
            Some("memory_owner:local"),
            Some("general"),
            None,
            None,
            None,
            MODEL_OLD,
        )
        .unwrap();
    }

    // 2 vector thuộc MODEL_CUR có khoảng cách xa hơn query một chút.
    let v_cur_1 = unit_vec(10, 12, 0.4);
    let v_cur_2 = unit_vec(10, 13, 0.8);
    db::upsert_vector_with_model(
        &conn,
        &engine,
        "cur_vec_1",
        "semantic_fact",
        "du lieu model hien tai 1",
        &v_cur_1,
        Some("memory_owner:local"),
        Some("general"),
        None,
        None,
        None,
        MODEL_CUR,
    )
    .unwrap();
    db::upsert_vector_with_model(
        &conn,
        &engine,
        "cur_vec_2",
        "semantic_fact",
        "du lieu model hien tai 2",
        &v_cur_2,
        Some("memory_owner:local"),
        Some("general"),
        None,
        None,
        None,
        MODEL_CUR,
    )
    .unwrap();

    let filter = MetadataFilter {
        domain: Some("memory_owner:local".into()),
        ..Default::default()
    };
    let hits = db::search_similar_vectors_for_model(&conn, &engine, &query, 3, &filter, MODEL_CUR)
        .expect("search for MODEL_CUR");

    let ids: Vec<&str> = hits.iter().map(|h| h.vec_id.as_str()).collect();
    assert_eq!(
        ids.len(),
        2,
        "phải trả đủ 2 vector của MODEL_CUR dù có 20 vector MODEL_OLD gần hơn: {ids:?}"
    );
    assert!(ids.contains(&"cur_vec_1"));
    assert!(ids.contains(&"cur_vec_2"));
    assert!(
        ids.iter().all(|id| !id.starts_with("old_vec_")),
        "vector khác model TUYỆT ĐỐI không được lọt vào kết quả tìm: {ids:?}"
    );
}

#[test]
fn k56_search_emits_warn_log_with_mismatched_count_and_silent_when_zero() {
    let pool = DatabasePool::new_in_memory().expect("db");
    let conn = pool.writer.get().unwrap();
    let engine = EncryptionEngine::new("k56-warn-secret");
    let q = unit_vec(20, 21, 0.0);

    // 3 vector khác model trong scope local
    for i in 0..3 {
        db::upsert_vector_with_model(
            &conn,
            &engine,
            &format!("local_old_{i}"),
            "semantic_fact",
            &format!("local old {i}"),
            &q,
            Some("memory_owner:local"),
            Some("notes"),
            None,
            None,
            None,
            MODEL_OLD,
        )
        .unwrap();
    }
    // 1 vector đúng model trong scope local
    db::upsert_vector_with_model(
        &conn,
        &engine,
        "local_cur_0",
        "semantic_fact",
        "local current 0",
        &q,
        Some("memory_owner:local"),
        Some("notes"),
        None,
        None,
        None,
        MODEL_CUR,
    )
    .unwrap();
    // 2 vector khác model ở domain khác (KHÔNG được tính vào bộ đếm của scope local)
    for i in 0..2 {
        db::upsert_vector_with_model(
            &conn,
            &engine,
            &format!("tg_old_{i}"),
            "semantic_fact",
            &format!("telegram old {i}"),
            &q,
            Some("memory_owner:telegram:99"),
            Some("notes"),
            None,
            None,
            None,
            MODEL_OLD,
        )
        .unwrap();
    }

    let filter = MetadataFilter {
        domain: Some("memory_owner:local".into()),
        ..Default::default()
    };
    let mismatch = db::count_mismatched_embedding_vectors(&conn, &filter, MODEL_CUR).unwrap();
    assert_eq!(
        mismatch, 3,
        "chỉ đếm 3 vector khác model trong đúng phạm vi filter"
    );

    let log_buf = SharedLogBuffer::default();
    let subscriber = tracing_subscriber::fmt::Subscriber::builder()
        .with_max_level(tracing::Level::WARN)
        .with_ansi(false)
        .with_writer(log_buf.clone())
        .finish();

    let hits = tracing::subscriber::with_default(subscriber, || {
        db::search_similar_vectors_for_model(&conn, &engine, &q, 5, &filter, MODEL_CUR).unwrap()
    });
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].vec_id, "local_cur_0");

    let logs = log_buf.contents();
    assert!(
        logs.contains("WARN"),
        "phải ghi log mức WARN khi có vector khác model: {logs}"
    );
    assert!(
        logs.contains("skipped_vectors=3") && logs.contains("Bo qua 3 vector"),
        "log WARN phải ghi rõ số lượng vector khác model (3): {logs}"
    );
    assert!(
        logs.contains(MODEL_CUR),
        "log WARN phải nêu rõ định danh model đang nạp: {logs}"
    );

    // Xoá 3 vector khác model trong scope local -> không còn lệch model -> không ghi WARN.
    conn.execute(
        "DELETE FROM vectors_meta WHERE domain = 'memory_owner:local' AND embedding_model_id = ?1",
        [MODEL_OLD],
    )
    .unwrap();
    log_buf.clear();

    let subscriber_clean = tracing_subscriber::fmt::Subscriber::builder()
        .with_max_level(tracing::Level::WARN)
        .with_ansi(false)
        .with_writer(log_buf.clone())
        .finish();
    let hits_clean = tracing::subscriber::with_default(subscriber_clean, || {
        db::search_similar_vectors_for_model(&conn, &engine, &q, 5, &filter, MODEL_CUR).unwrap()
    });
    assert_eq!(hits_clean.len(), 1);
    assert!(
        log_buf.contents().is_empty(),
        "khi mọi vector cùng model không được phát log WARN thừa: {}",
        log_buf.contents()
    );
}

#[test]
fn k56_hybrid_conversation_turn_excludes_different_model() {
    let pool = DatabasePool::new_in_memory().expect("db");
    let conn = pool.writer.get().unwrap();
    let engine = EncryptionEngine::new("k56-hybrid-secret");
    let q = unit_vec(30, 31, 0.0);

    db::upsert_vector_with_model(
        &conn,
        &engine,
        "turn_old",
        "conversation_turn",
        "Hôm qua mình đặt lịch khám nha sĩ lúc 9 giờ sáng",
        &q,
        Some("memory_owner:local"),
        Some("conversation:c1"),
        None,
        None,
        None,
        MODEL_OLD,
    )
    .unwrap();
    db::upsert_vector_with_model(
        &conn,
        &engine,
        "turn_cur",
        "conversation_turn",
        "Tuần sau mình họp đánh giá kiến trúc LIVA",
        &unit_vec(30, 32, 0.3),
        Some("memory_owner:local"),
        Some("conversation:c1"),
        None,
        None,
        None,
        MODEL_CUR,
    )
    .unwrap();

    let filter = MetadataFilter {
        r#type: Some("conversation_turn".into()),
        domain: Some("memory_owner:local".into()),
        ..Default::default()
    };
    let hits = db::search_hybrid_vectors_for_model(
        &conn,
        &engine,
        "nha sĩ 9 giờ",
        &q,
        5,
        &filter,
        1.0,
        1.0,
        MODEL_CUR,
    )
    .expect("hybrid search for MODEL_CUR");

    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].vec_id, "turn_cur");
    assert!(!hits[0].content.contains("nha sĩ"));
}

/// Chạy với model ONNX thật trên đĩa khi có sẵn (`models/embedding/model.onnx`).
#[test]
fn k56_live_onnx_model_id_wiring_and_recall() {
    let dir = resolve_model_dir();
    if !dir.join("model.onnx").exists() {
        eprintln!("bo qua k56_live_onnx_model_id_wiring_and_recall: chua co model tai {dir:?}");
        return;
    }

    let embedder = EmbeddingEngine::load(&dir).expect("load real multilingual-e5-small");
    assert_eq!(embedder.model_id(), default_embedding_model_id());
    assert_eq!(active_embedding_model_id(), embedder.model_id());

    let pool = DatabasePool::new_in_memory().expect("db");
    let conn = pool.writer.get().unwrap();
    let crypto = EncryptionEngine::new("k56-live-secret");

    let passage_vec = embedder
        .embed_passage("Chủ máy đang sống ở Đà Nẵng và làm kỹ sư Rust")
        .expect("embed passage");
    let query_vec = embedder
        .embed_query("chủ máy sống ở đâu và làm nghề gì")
        .expect("embed query");

    // Lưu bằng hàm mặc định upsert_vector -> tự gắn định danh model đang nạp.
    db::upsert_vector(
        &conn,
        &crypto,
        "live_e5_turn",
        "conversation_turn",
        "Chủ máy đang sống ở Đà Nẵng và làm kỹ sư Rust",
        &passage_vec,
        Some("memory_owner:local"),
        Some("conversation:live"),
        None,
        None,
        None,
    )
    .expect("upsert live vector");

    // Chèn một vector giả thuộc model khác trùng khít query_vec để thử chặn rò rỉ.
    db::upsert_vector_with_model(
        &conn,
        &crypto,
        "foreign_model_turn",
        "conversation_turn",
        "vector tu model khac khong duoc vao ket qua",
        &query_vec,
        Some("memory_owner:local"),
        Some("conversation:live"),
        None,
        None,
        None,
        MODEL_OLD,
    )
    .expect("upsert foreign-model vector");

    let recorded_id: String = conn
        .query_row(
            "SELECT embedding_model_id FROM vectors_meta WHERE vec_id = 'live_e5_turn'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(recorded_id, embedder.model_id());

    let filter = MetadataFilter {
        domain: Some("memory_owner:local".into()),
        ..Default::default()
    };
    let hits =
        db::search_similar_vectors(&conn, &crypto, &query_vec, 5, &filter).expect("live search");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].vec_id, "live_e5_turn");
    assert!(hits[0].content.contains("Đà Nẵng"));
}
