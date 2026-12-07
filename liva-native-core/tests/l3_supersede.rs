//! K55 (`L3-SUPERSEDE`):
//! Khi trích xuất quan hệ đơn trị (`works_at`, `located_in`, `capital_of`) với đích mới,
//! cạnh cũ trong cùng phạm vi sở hữu phải được đánh dấu `obsolete = 1` và `valid_to IS NOT NULL`,
//! đồng thời khối đồ thị CSR (`graph_context_block_scoped`) chỉ còn giá trị mới.
//! Các quan hệ đa trị (`friend_of`, `likes`, ...) và ranh giới chủ/nhóm Telegram vẫn giữ nguyên.

use liva_native_core::agent::graph::ConversationMemoryScope;
use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::db::csr_graph::CsrGraph;
use liva_native_core::db::{DatabasePool, MEMORY_VECTOR_DIM, persist_conversation_event_vector};
use liva_native_core::memory_consolidation::{
    SINGLE_VALUED_RELATIONS, consume_pending_once, is_single_valued_relation,
};

/// Dựng đúng khối đồ thị giống `agent::graph::memory_scope::graph_context_block_scoped`
/// qua API công khai của `CsrGraph` (`filter_by_scope` -> `find_seed_nodes` -> PPR -> `edges_among`).
fn render_scoped_graph_block(
    graph: &CsrGraph,
    query: &str,
    scope: &ConversationMemoryScope,
) -> String {
    let scoped = graph.filter_by_scope(scope.storage_domain(), scope.recall_category());
    let seeds = scoped.find_seed_nodes(query, 3);
    if seeds.is_empty() {
        return String::new();
    }
    let seed_refs: Vec<(&str, f32)> = seeds.iter().map(|(id, w)| (id.as_str(), *w)).collect();
    let ppr_nodes = scoped.personalized_pagerank_readonly(&seed_refs, 3, 0.85, 5);
    if ppr_nodes.is_empty() {
        return String::new();
    }
    let node_ids: Vec<String> = ppr_nodes.iter().map(|(id, _)| id.clone()).collect();
    let edges = scoped.edges_among(&node_ids);
    let mut lines = Vec::new();
    for (src, relation, dst) in &edges {
        lines.push(format!("- [Tri thức] {src} {relation} {dst}"));
    }
    if lines.is_empty() {
        String::new()
    } else {
        format!("\n[HippoRAG Knowledge Graph]\n{}", lines.join("\n"))
    }
}

fn seed_turn(
    pool: &DatabasePool,
    crypto: &EncryptionEngine,
    event_id: &str,
    content: &str,
    domain: &str,
    category: &str,
    ts_override: Option<i64>,
) {
    let conn = pool.writer.get().expect("writer");
    let vec = vec![0.05_f32; MEMORY_VECTOR_DIM];
    persist_conversation_event_vector(&conn, crypto, event_id, content, &vec, domain, category)
        .expect("persist turn");
    if let Some(ts) = ts_override {
        conn.execute(
            "UPDATE events SET timestamp = ?1 WHERE eventId = ?2",
            rusqlite::params![ts, event_id],
        )
        .expect("set event ts");
        conn.execute(
            "UPDATE vectors_meta SET created_at = ?1 WHERE vec_id = ?2",
            rusqlite::params![ts, event_id],
        )
        .expect("set vector ts");
    }
}

fn edge_state(
    pool: &DatabasePool,
    source: &str,
    relation: &str,
    target: &str,
) -> (i64, Option<i64>, String, String) {
    let conn = pool.readers.get().expect("reader");
    conn.query_row(
        "SELECT obsolete, valid_to, owner_domain, category
         FROM l3_edges
         WHERE source = ?1 AND relation = ?2 AND target = ?3",
        rusqlite::params![source, relation, target],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .expect("edge must exist")
}

#[test]
fn k55_single_valued_relation_registry_matches_contract() {
    assert_eq!(
        SINGLE_VALUED_RELATIONS,
        &["works_at", "located_in", "capital_of"]
    );
    for r in ["works_at", "located_in", "capital_of"] {
        assert!(is_single_valued_relation(r), "{r} phải là đơn trị");
    }
    for r in [
        "friend_of",
        "likes",
        "created",
        "operates",
        "is_a",
        "part_of",
        "links_to",
    ] {
        assert!(!is_single_valued_relation(r), "{r} phải là đa trị");
    }
}

#[tokio::test]
async fn k55_single_valued_works_at_supersedes_old_edge_and_graph_block_keeps_only_new() {
    let pool = DatabasePool::new_in_memory().expect("in-memory db");
    let crypto = EncryptionEngine::new("k55-works-at-supersede-32bytes!!");
    let scope1 = ConversationMemoryScope::new("local", "conv_1").unwrap();
    let scope2 = ConversationMemoryScope::new("local", "conv_2").unwrap();

    // Lượt 1 (ngôi thứ ba): Lan làm việc ở Công ty Alpha.
    seed_turn(
        &pool,
        &crypto,
        "turn_lan_1",
        "Người dùng: Lan làm việc ở Công ty Alpha.\nLIVA: Đã nhớ.",
        scope1.storage_domain(),
        scope1.storage_category(),
        Some(1_700_000_001_000),
    );
    let b1 = consume_pending_once(&pool, &crypto, 25)
        .await
        .expect("consolidate turn 1");
    assert_eq!(b1.l3_triples_extracted, 1);
    assert_eq!(b1.l3_edges_superseded, 0);

    let csr1 = pool.get_compiled_csr_graph();
    let block1 = render_scoped_graph_block(&csr1, "Lan đang làm việc ở đâu?", &scope1);
    assert!(
        block1.contains("Công ty Alpha"),
        "trước khi đổi việc, đồ thị phải có Công ty Alpha; thực tế:\n{block1}"
    );

    // Lượt 2 (hội thoại khác cùng chủ): Lan đổi sang Công ty Beta.
    seed_turn(
        &pool,
        &crypto,
        "turn_lan_2",
        "Người dùng: Hiện tại, Lan làm việc ở Công ty Beta.\nLIVA: Đã cập nhật.",
        scope2.storage_domain(),
        scope2.storage_category(),
        Some(1_700_000_002_000),
    );
    let b2 = consume_pending_once(&pool, &crypto, 25)
        .await
        .expect("consolidate turn 2");
    assert_eq!(b2.l3_triples_extracted, 1);
    assert_eq!(
        b2.l3_edges_superseded, 1,
        "cạnh works_at cũ phải bị đánh dấu superseded đúng 1 dòng"
    );

    // Kiểm bảng l3_edges trong SQLite: cạnh cũ obsolete=1 + valid_to, cạnh mới active.
    let (obs_old, vt_old, _, _) = edge_state(&pool, "Lan", "works_at", "Công ty Alpha");
    assert_eq!(obs_old, 1, "cạnh cũ phải có obsolete = 1");
    assert_eq!(
        vt_old,
        Some(1_700_000_002_000),
        "cạnh cũ phải ghi valid_to bằng mốc thời gian của cạnh mới"
    );

    let (obs_new, vt_new, _, _) = edge_state(&pool, "Lan", "works_at", "Công ty Beta");
    assert_eq!(obs_new, 0, "cạnh mới phải đang hiệu lực (obsolete = 0)");
    assert_eq!(vt_new, None, "cạnh mới phải có valid_to = NULL");

    // Kiểm khối đồ thị CSR RAM: chỉ còn Công ty Beta, KHÔNG còn Công ty Alpha.
    let csr2 = pool.get_compiled_csr_graph();
    let block2 = render_scoped_graph_block(&csr2, "Lan đang làm việc ở đâu?", &scope2);
    assert!(
        block2.contains("Công ty Beta"),
        "khối đồ thị sau cập nhật phải chứa Công ty Beta; thực tế:\n{block2}"
    );
    assert!(
        !block2.contains("Công ty Alpha"),
        "khối đồ thị sau cập nhật KHÔNG được chứa Công ty Alpha cũ; thực tế:\n{block2}"
    );
}

#[tokio::test]
async fn k55_located_in_and_capital_of_supersede_while_multivalued_relations_coexist() {
    let pool = DatabasePool::new_in_memory().expect("in-memory db");
    let crypto = EncryptionEngine::new("k55-multi-vs-single-32-bytes!!!!");
    let scope = ConversationMemoryScope::new("local", "conv_multi").unwrap();

    // 1. located_in đơn trị: Hà Nội -> Đà Nẵng.
    seed_turn(
        &pool,
        &crypto,
        "t_loc_1",
        "User: Minh sống ở Hà Nội.\nAssistant: Ok.",
        scope.storage_domain(),
        scope.storage_category(),
        Some(10_000),
    );
    consume_pending_once(&pool, &crypto, 25).await.unwrap();

    seed_turn(
        &pool,
        &crypto,
        "t_loc_2",
        "User: Minh sống ở Đà Nẵng.\nAssistant: Ok.",
        scope.storage_domain(),
        scope.storage_category(),
        Some(20_000),
    );
    let b_loc = consume_pending_once(&pool, &crypto, 25).await.unwrap();
    assert_eq!(b_loc.l3_edges_superseded, 1);

    let (obs_hn, vt_hn, _, _) = edge_state(&pool, "Minh", "located_in", "Hà Nội");
    assert_eq!(obs_hn, 1);
    assert_eq!(vt_hn, Some(20_000));
    let (obs_dn, vt_dn, _, _) = edge_state(&pool, "Minh", "located_in", "Đà Nẵng");
    assert_eq!(obs_dn, 0);
    assert_eq!(vt_dn, None);

    // 2. capital_of đơn trị: Quốc gia Cũ -> Quốc gia Mới.
    seed_turn(
        &pool,
        &crypto,
        "t_cap_1",
        "User: Thành phố Sao là thủ đô của Vương quốc Cũ.\nAssistant: Ok.",
        scope.storage_domain(),
        scope.storage_category(),
        Some(30_000),
    );
    consume_pending_once(&pool, &crypto, 25).await.unwrap();
    seed_turn(
        &pool,
        &crypto,
        "t_cap_2",
        "User: Thành phố Sao là thủ đô của Vương quốc Mới.\nAssistant: Ok.",
        scope.storage_domain(),
        scope.storage_category(),
        Some(40_000),
    );
    let b_cap = consume_pending_once(&pool, &crypto, 25).await.unwrap();
    assert_eq!(b_cap.l3_edges_superseded, 1);
    assert_eq!(
        edge_state(&pool, "Thành phố Sao", "capital_of", "Vương quốc Cũ").0,
        1
    );
    assert_eq!(
        edge_state(&pool, "Thành phố Sao", "capital_of", "Vương quốc Mới").0,
        0
    );

    // 3. Quan hệ đa trị (friend_of, likes): KHÔNG được supersede lẫn nhau.
    seed_turn(
        &pool,
        &crypto,
        "t_multi_1",
        "User: Lan là bạn của An. Lan thích Cà phê.\nAssistant: Ok.",
        scope.storage_domain(),
        scope.storage_category(),
        Some(50_000),
    );
    consume_pending_once(&pool, &crypto, 25).await.unwrap();
    seed_turn(
        &pool,
        &crypto,
        "t_multi_2",
        "User: Lan là bạn của Bình. Lan thích Trà xanh.\nAssistant: Ok.",
        scope.storage_domain(),
        scope.storage_category(),
        Some(60_000),
    );
    let b_multi = consume_pending_once(&pool, &crypto, 25).await.unwrap();
    assert_eq!(
        b_multi.l3_edges_superseded, 0,
        "quan hệ đa trị tuyệt đối không được supersede"
    );

    for (rel, obj) in [
        ("friend_of", "An"),
        ("friend_of", "Bình"),
        ("likes", "Cà phê"),
        ("likes", "Trà xanh"),
    ] {
        let (obs, vt, _, _) = edge_state(&pool, "Lan", rel, obj);
        assert_eq!(obs, 0, "cạnh đa trị ({rel} -> {obj}) phải giữ obsolete = 0");
        assert_eq!(vt, None);
    }

    let csr = pool.get_compiled_csr_graph();
    let minh_block = render_scoped_graph_block(&csr, "Minh sống ở đâu?", &scope);
    assert!(minh_block.contains("Đà Nẵng"));
    assert!(!minh_block.contains("Hà Nội"));

    let lan_block = render_scoped_graph_block(&csr, "Lan có bạn là ai?", &scope);
    assert!(lan_block.contains("An"));
    assert!(lan_block.contains("Bình"));
}

#[tokio::test]
async fn k55_supersede_isolates_owners_and_telegram_groups() {
    let pool = DatabasePool::new_in_memory().expect("in-memory db");
    let crypto = EncryptionEngine::new("k55-scope-isolation-32-bytes!!!!");

    let local_scope = ConversationMemoryScope::new("local", "conv_local").unwrap();
    let tg_dm_scope = ConversationMemoryScope::new("telegram:42", "telegram_chat:42").unwrap();
    let tg_grp_scope =
        ConversationMemoryScope::new_audience_scoped("telegram:42", "telegram_chat:-100555")
            .unwrap();

    // Ba phạm vi khác nhau cùng ghi "Lan works_at <Công ty riêng>".
    seed_turn(
        &pool,
        &crypto,
        "t_iso_local_1",
        "User: Lan làm việc ở LocalCorp.\nAssistant: Ok.",
        local_scope.storage_domain(),
        local_scope.storage_category(),
        Some(1_000),
    );
    seed_turn(
        &pool,
        &crypto,
        "t_iso_dm_1",
        "User: Lan làm việc ở TelegramDmCorp.\nAssistant: Ok.",
        tg_dm_scope.storage_domain(),
        tg_dm_scope.storage_category(),
        Some(1_001),
    );
    seed_turn(
        &pool,
        &crypto,
        "t_iso_grp_1",
        "User: Lan làm việc ở GroupOneCorp.\nAssistant: Ok.",
        tg_grp_scope.storage_domain(),
        tg_grp_scope.storage_category(),
        Some(1_002),
    );
    let b_init = consume_pending_once(&pool, &crypto, 25).await.unwrap();
    assert_eq!(b_init.l3_triples_extracted, 3);
    assert_eq!(
        b_init.l3_edges_superseded, 0,
        "cạnh giữa các chủ và giữa DM/nhóm Telegram không được supersede lẫn nhau"
    );

    // 1. Local cập nhật -> CHỈ supersede LocalCorp.
    seed_turn(
        &pool,
        &crypto,
        "t_iso_local_2",
        "User: Lan làm việc ở LocalCorpNew.\nAssistant: Ok.",
        local_scope.storage_domain(),
        local_scope.storage_category(),
        Some(2_000),
    );
    let b_l = consume_pending_once(&pool, &crypto, 25).await.unwrap();
    assert_eq!(b_l.l3_edges_superseded, 1);
    assert_eq!(edge_state(&pool, "Lan", "works_at", "LocalCorp").0, 1);
    assert_eq!(edge_state(&pool, "Lan", "works_at", "LocalCorpNew").0, 0);
    assert_eq!(edge_state(&pool, "Lan", "works_at", "TelegramDmCorp").0, 0);
    assert_eq!(edge_state(&pool, "Lan", "works_at", "GroupOneCorp").0, 0);

    // 2. Nhóm Telegram (-100555) cập nhật -> CHỈ supersede GroupOneCorp, không chạm DM của telegram:42.
    seed_turn(
        &pool,
        &crypto,
        "t_iso_grp_2",
        "User: Lan làm việc ở GroupOneCorpNew.\nAssistant: Ok.",
        tg_grp_scope.storage_domain(),
        tg_grp_scope.storage_category(),
        Some(3_000),
    );
    let b_g = consume_pending_once(&pool, &crypto, 25).await.unwrap();
    assert_eq!(b_g.l3_edges_superseded, 1);
    assert_eq!(edge_state(&pool, "Lan", "works_at", "GroupOneCorp").0, 1);
    assert_eq!(edge_state(&pool, "Lan", "works_at", "GroupOneCorpNew").0, 0);
    assert_eq!(
        edge_state(&pool, "Lan", "works_at", "TelegramDmCorp").0,
        0,
        "tin trong nhóm Telegram tuyệt đối không được làm lỗi thời cạnh DM riêng"
    );

    // 3. DM Telegram cập nhật -> CHỈ supersede TelegramDmCorp, không chạm GroupOneCorpNew.
    seed_turn(
        &pool,
        &crypto,
        "t_iso_dm_2",
        "User: Lan làm việc ở TelegramDmCorpNew.\nAssistant: Ok.",
        tg_dm_scope.storage_domain(),
        tg_dm_scope.storage_category(),
        Some(4_000),
    );
    let b_d = consume_pending_once(&pool, &crypto, 25).await.unwrap();
    assert_eq!(b_d.l3_edges_superseded, 1);
    assert_eq!(edge_state(&pool, "Lan", "works_at", "TelegramDmCorp").0, 1);
    assert_eq!(
        edge_state(&pool, "Lan", "works_at", "TelegramDmCorpNew").0,
        0
    );
    assert_eq!(
        edge_state(&pool, "Lan", "works_at", "GroupOneCorpNew").0,
        0,
        "cập nhật DM không được chạm cạnh của nhóm Telegram"
    );
}

#[tokio::test]
async fn k55_reasserting_old_value_reactivates_edge_and_supersedes_intermediate() {
    let pool = DatabasePool::new_in_memory().expect("in-memory db");
    let crypto = EncryptionEngine::new("k55-reactivate-a-b-a-32-bytes!!!");
    let c1 = ConversationMemoryScope::new("local", "c1").unwrap();
    let c2 = ConversationMemoryScope::new("local", "c2").unwrap();
    let c3 = ConversationMemoryScope::new("local", "c3").unwrap();

    // A -> B -> A xuyên 3 hội thoại của cùng chủ `local`.
    seed_turn(
        &pool,
        &crypto,
        "t_aba_1",
        "User: Lan làm việc ở Công ty A.\nAssistant: Ok.",
        c1.storage_domain(),
        c1.storage_category(),
        Some(1_000),
    );
    consume_pending_once(&pool, &crypto, 25).await.unwrap();

    seed_turn(
        &pool,
        &crypto,
        "t_aba_2",
        "User: Lan làm việc ở Công ty B.\nAssistant: Ok.",
        c2.storage_domain(),
        c2.storage_category(),
        Some(2_000),
    );
    consume_pending_once(&pool, &crypto, 25).await.unwrap();

    seed_turn(
        &pool,
        &crypto,
        "t_aba_3",
        "User: Lan làm việc ở Công ty A.\nAssistant: Ok.",
        c3.storage_domain(),
        c3.storage_category(),
        Some(3_000),
    );
    let b3 = consume_pending_once(&pool, &crypto, 25).await.unwrap();
    assert_eq!(b3.l3_edges_superseded, 1);

    let (obs_a, vt_a, _, cat_a) = edge_state(&pool, "Lan", "works_at", "Công ty A");
    assert_eq!(obs_a, 0, "Công ty A phải được kích hoạt lại");
    assert_eq!(vt_a, None);
    assert_eq!(cat_a, "conversation:c3");

    let (obs_b, vt_b, _, _) = edge_state(&pool, "Lan", "works_at", "Công ty B");
    assert_eq!(
        obs_b, 1,
        "Công ty B phải bị supersede khi quay lại Công ty A"
    );
    assert_eq!(vt_b, Some(3_000));

    let csr = pool.get_compiled_csr_graph();
    let block = render_scoped_graph_block(&csr, "Lan làm việc ở đâu?", &c3);
    assert!(block.contains("Công ty A"));
    assert!(!block.contains("Công ty B"));
}

#[tokio::test]
async fn k55_same_batch_chronological_supersede_keeps_latest_object() {
    let pool = DatabasePool::new_in_memory().expect("in-memory db");
    let crypto = EncryptionEngine::new("k55-same-batch-chrono-32-bytes!!");
    let scope = ConversationMemoryScope::new("local", "batch_conv").unwrap();

    seed_turn(
        &pool,
        &crypto,
        "t_batch_1",
        "User: Lan làm việc ở Cửa hàng Cũ.\nAssistant: Ok.",
        scope.storage_domain(),
        scope.storage_category(),
        Some(10_000),
    );
    seed_turn(
        &pool,
        &crypto,
        "t_batch_2",
        "User: Lan làm việc ở Cửa hàng Mới.\nAssistant: Ok.",
        scope.storage_domain(),
        scope.storage_category(),
        Some(20_000),
    );

    let batch = consume_pending_once(&pool, &crypto, 25).await.unwrap();
    assert_eq!(batch.consolidated, 2);
    assert_eq!(batch.l3_triples_extracted, 2);
    assert_eq!(batch.l3_edges_superseded, 1);

    let (obs_old, vt_old, _, _) = edge_state(&pool, "Lan", "works_at", "Cửa hàng Cũ");
    assert_eq!(obs_old, 1);
    assert_eq!(vt_old, Some(20_000));
    let (obs_new, vt_new, _, _) = edge_state(&pool, "Lan", "works_at", "Cửa hàng Mới");
    assert_eq!(obs_new, 0);
    assert_eq!(vt_new, None);

    let csr = pool.get_compiled_csr_graph();
    let block = render_scoped_graph_block(&csr, "Lan đang làm việc ở đâu?", &scope);
    assert!(block.contains("Cửa hàng Mới"));
    assert!(!block.contains("Cửa hàng Cũ"));
}
