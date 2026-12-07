use crate::AppState;
use std::sync::Arc;

/// Số ký ức lấy ra mỗi lượt. Đặt qua `LIVA_RAG_TOP_K` (mặc định 3).
///
/// Giữ nhỏ có chủ ý: mỗi ký ức chèn thêm token vào prompt, mà `n_ctx` mặc định
/// chỉ 4096 và người dùng beta chạy model 2–4B.
pub(super) fn rag_top_k() -> usize {
    std::env::var("LIVA_RAG_TOP_K")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|n| *n > 0 && *n <= 20)
        .unwrap_or(3)
}

/// Tìm ký ức liên quan tới câu hỏi. Trả `None` khi chưa có model embedding,
/// khi không tìm được gì, hoặc khi có lỗi — mọi trường hợp đều để hội thoại
/// chạy tiếp **đúng như khi chưa có RAG**, không bao giờ làm hỏng lượt nói.
///
/// `pub` từ 22/07/2026: bộ nhớ ban đầu chỉ nối vào graph (đường THOẠI), nên
/// LIVA nhớ khi nói mà quên khi gõ — UI (`user_voice_command`, main.rs) và
/// Telegram (`chat:completion`, lib.rs) dựng prompt thẳng không qua graph.
/// Cả ba đường nay dùng chung đúng cặp hàm này để hành xử y hệt nhau.
/// Phạm vi bộ nhớ hội thoại tách ranh giới bảo mật (`owner`) khỏi lineage
/// (`conversation`). RAG dài hạn được phép nhớ xuyên nhiều conversation của cùng
/// owner, nhưng tuyệt đối không được truy vấn global hoặc đọc chéo owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConversationMemoryScope {
    owner_domain: String,
    conversation_category: String,
    recall_category: Option<String>,
}

impl Default for ConversationMemoryScope {
    fn default() -> Self {
        Self {
            owner_domain: "memory_owner:local".to_string(),
            conversation_category: "conversation:default".to_string(),
            recall_category: None,
        }
    }
}

impl ConversationMemoryScope {
    pub fn new(owner_id: &str, conversation_id: &str) -> Result<Self, String> {
        Self::build(owner_id, conversation_id, false)
    }

    /// Giới hạn recall vào đúng conversation/audience hiện tại.
    ///
    /// Dùng cho kênh có nhiều người cùng đọc câu trả lời (ví dụ Telegram group)
    /// để ký ức riêng của owner ở DM hoặc group khác không bị đưa vào audience này.
    pub fn new_audience_scoped(owner_id: &str, conversation_id: &str) -> Result<Self, String> {
        Self::build(owner_id, conversation_id, true)
    }

    fn build(
        owner_id: &str,
        conversation_id: &str,
        restrict_recall_to_conversation: bool,
    ) -> Result<Self, String> {
        let owner_id = owner_id.trim();
        let conversation_id = conversation_id.trim();
        if owner_id.is_empty() || conversation_id.is_empty() {
            return Err("owner_id và conversation_id không được để trống".to_string());
        }
        let conversation_category = format!("conversation:{conversation_id}");
        Ok(Self {
            owner_domain: format!("memory_owner:{owner_id}"),
            recall_category: restrict_recall_to_conversation.then(|| conversation_category.clone()),
            conversation_category,
        })
    }

    pub fn recall_filter(&self) -> crate::db::MetadataFilter {
        crate::db::MetadataFilter {
            r#type: Some("conversation_turn".to_string()),
            domain: Some(self.owner_domain.clone()),
            category: self.recall_category.clone(),
            created_after: None,
            created_before: None,
        }
    }

    pub fn storage_domain(&self) -> &str {
        &self.owner_domain
    }

    pub fn storage_category(&self) -> &str {
        &self.conversation_category
    }

    /// Trả `Some(category)` khi phạm vi bị khoá vào một audience/nhóm cụ thể
    /// (ví dụ nhóm Telegram), hoặc `None` khi được phép nhớ xuyên hội thoại của cùng chủ.
    pub fn recall_category(&self) -> Option<&str> {
        self.recall_category.as_deref()
    }

    /// Trả `true` khi phạm vi bị khoá vào một nhóm/khán giả cụ thể (ví dụ Telegram group/supergroup/channel).
    pub fn is_audience_scoped(&self) -> bool {
        self.recall_category.is_some()
    }
}

/// Mức độ uỷ quyền ghi hồ sơ cá nhân (`scope = "personal"`) cho một lượt hội thoại.
///
/// Thực thi trực tiếp `QD-MEMORY-0712` mục 3:
/// - Chủ máy cục bộ (`memory_owner:local`, không phải nhóm) -> được ghi.
/// - Tin riêng (DM) của chủ máy trên Telegram (`!is_audience_scoped()`, UID nằm trong `TELEGRAM_ALLOWED_IDS`,
///   chat ID dương không phải nhóm) -> được ghi vào hồ sơ chủ máy.
/// - Mọi nhóm/kênh Telegram, người lạ ngoài allowlist, hay tenant API khác (`openai_api`) -> CHẶN TUYỆT ĐỐI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileWriteClearance {
    LocalOwner,
    TelegramOwnerDm,
    UntrustedBlocked,
}

/// Phân loại quyền ghi hồ sơ chủ máy từ `ConversationMemoryScope` và tập `TELEGRAM_ALLOWED_IDS`.
pub fn classify_profile_write_clearance(
    scope: &ConversationMemoryScope,
    telegram_allowed_ids: Option<&std::collections::HashSet<String>>,
) -> ProfileWriteClearance {
    // Bất biến 1: Mọi phạm vi đa khán giả (Telegram group / supergroup / channel) TUYỆT ĐỐI bị chặn.
    if scope.is_audience_scoped() {
        return ProfileWriteClearance::UntrustedBlocked;
    }

    let domain = scope.storage_domain();
    if domain == "memory_owner:local" {
        return ProfileWriteClearance::LocalOwner;
    }

    if let Some(tg_uid) = domain.strip_prefix("memory_owner:telegram:") {
        let tg_uid = tg_uid.trim();
        if tg_uid.is_empty() {
            return ProfileWriteClearance::UntrustedBlocked;
        }
        // Fail-closed: nếu chưa cấu hình TELEGRAM_ALLOWED_IDS hoặc UID không nằm trong danh sách chủ máy -> chặn.
        let allowed = telegram_allowed_ids.is_some_and(|set| set.contains(tg_uid));
        if !allowed {
            return ProfileWriteClearance::UntrustedBlocked;
        }
        // Phòng vệ chiều sâu: chat ID Telegram của nhóm/siêu nhóm/kênh luôn là số âm (`-...`).
        if let Some(chat_id) = scope
            .storage_category()
            .strip_prefix("conversation:telegram_chat:")
            && chat_id.trim().starts_with('-')
        {
            return ProfileWriteClearance::UntrustedBlocked;
        }
        return ProfileWriteClearance::TelegramOwnerDm;
    }

    ProfileWriteClearance::UntrustedBlocked
}

fn load_telegram_allowed_ids_from_env() -> Option<std::collections::HashSet<String>> {
    let raw = std::env::var("TELEGRAM_ALLOWED_IDS").ok()?;
    let ids: std::collections::HashSet<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if ids.is_empty() { None } else { Some(ids) }
}

/// Thực thi F16 (`DeterministicPostTurnWriter::process_turn_encrypted`) qua `DbActor`
/// theo đúng phân loại bảo mật `ProfileWriteClearance` và `ProfileMemoryMode`.
pub async fn persist_profile_facts_for_turn(
    state: &Arc<AppState>,
    user_text: &str,
    reply: &str,
    scope: &ConversationMemoryScope,
    turn_id: &str,
    mode: crate::cognitive::deterministic_writer::ProfileMemoryMode,
    telegram_allowed_ids: Option<&std::collections::HashSet<String>>,
) -> Vec<crate::cognitive::deterministic_writer::ReconciliationOutcome> {
    use crate::cognitive::deterministic_writer::{DeterministicPostTurnWriter, ProfileMemoryMode};
    use crate::db::bitemporal::SourceChannel;
    use liva_core_types::CommandPrincipal;

    if mode == ProfileMemoryMode::Off || user_text.trim().is_empty() {
        return Vec::new();
    }

    let (source_channel, principal, is_untrusted) =
        match classify_profile_write_clearance(scope, telegram_allowed_ids) {
            ProfileWriteClearance::LocalOwner => (
                SourceChannel::Tauri,
                CommandPrincipal::TauriDashboard,
                false,
            ),
            ProfileWriteClearance::TelegramOwnerDm => (
                SourceChannel::TelegramOwnerDm,
                CommandPrincipal::TauriDashboard,
                false,
            ),
            ProfileWriteClearance::UntrustedBlocked => return Vec::new(),
        };

    // Kiểm tra nhanh bằng regex thuần (< 1ms) để không chạm SQLite ở các lượt hội thoại thường.
    if !DeterministicPostTurnWriter::has_profile_signals(user_text, mode) {
        return Vec::new();
    }

    let crypto = state.crypto.clone();
    let user_owned = user_text.to_string();
    let reply_owned = reply.to_string();
    let session_id = scope.storage_category().to_string();
    let turn_id_owned = turn_id.to_string();

    match state
        .db
        .writer_actor
        .execute(move |conn| {
            DeterministicPostTurnWriter::process_turn_encrypted(
                conn,
                &crypto,
                &user_owned,
                &reply_owned,
                principal,
                source_channel,
                is_untrusted,
                mode,
                Some(&session_id),
                Some(&turn_id_owned),
            )
            .map_err(|e| format!("F16 process_turn_encrypted failed: {e}"))
        })
        .await
    {
        Ok(outcomes) => outcomes,
        Err(err) => {
            tracing::warn!("[F16] Ghi hồ sơ người dùng thất bại: {err}");
            Vec::new()
        }
    }
}

#[allow(dead_code)]
pub(super) fn persist_embedded_turn(
    conn: &rusqlite::Connection,
    engine: &crate::crypto::EncryptionEngine,
    scope: &ConversationMemoryScope,
    content: &str,
    vector: &[f32],
) -> Result<(), rusqlite::Error> {
    let vec_id = format!("turn_{}", uuid::Uuid::new_v4());
    crate::db::persist_conversation_event_vector(
        conn,
        engine,
        &vec_id,
        content,
        vector,
        scope.storage_domain(),
        scope.storage_category(),
    )
}

#[allow(dead_code)]
pub(super) fn recall_embedded_context(
    conn: &rusqlite::Connection,
    engine: &crate::crypto::EncryptionEngine,
    scope: &ConversationMemoryScope,
    query: &str,
    vector: &[f32],
    top_k: usize,
) -> Result<Option<String>, rusqlite::Error> {
    let hits = crate::db::search_hybrid_vectors(
        conn,
        engine,
        query,
        vector,
        top_k,
        &scope.recall_filter(),
        1.0,
        1.0,
    )?;
    if hits.is_empty() {
        return Ok(None);
    }
    Ok(Some(
        hits.iter()
            .map(|hit| format!("- {}", hit.content.trim()))
            .collect::<Vec<_>>()
            .join("\n"),
    ))
}

/// Số thực thể gốc (hạt giống PPR) khớp trong câu hỏi.
const GRAPH_MAX_SEEDS: usize = 3;
/// Số bước lan truyền PPR. Câu hỏi nhiều bước ("món đặc sản ở nơi Trâm làm việc") cần
/// Trâm → công ty → thành phố → món = 3 cạnh; thêm 1 bước dự phòng.
const GRAPH_PPR_ITERATIONS: usize = 4;
/// Số nút PPR giữ lại. Trước đây là 3 và hạt giống tự chiếm một chỗ, nên nút ở xa
/// (hop thứ 3) bị cắt khỏi khối ký ức — nguyên nhân lỗi U13b.
const GRAPH_PPR_TOP_K: usize = 8;
const GRAPH_PPR_DAMPING: f32 = 0.85;

/// Dựng khối "tri thức đồ thị" chỉ từ các cạnh thuộc phạm vi `scope` (K51).
///
/// Lọc đồ thị theo `(scope.storage_domain(), scope.recall_category())` TRƯỚC khi
/// tìm hạt giống, chạy PPR và liệt kê cạnh — nên thực thể thuộc chủ khác hoặc DM
/// riêng không bao giờ lọt vào nhóm Telegram hay phạm vi khác.
pub fn graph_context_block_scoped(
    graph: &crate::db::csr_graph::CsrGraph,
    query: &str,
    scope: &ConversationMemoryScope,
) -> String {
    let scoped = graph.filter_by_scope(scope.storage_domain(), scope.recall_category());
    let seeds = scoped.find_seed_nodes(query, GRAPH_MAX_SEEDS);
    if seeds.is_empty() {
        return String::new();
    }
    let seed_refs: Vec<(&str, f32)> = seeds.iter().map(|(id, w)| (id.as_str(), *w)).collect();
    let ppr_nodes = scoped.personalized_pagerank_readonly(
        &seed_refs,
        GRAPH_PPR_ITERATIONS,
        GRAPH_PPR_DAMPING,
        GRAPH_PPR_TOP_K,
    );
    if ppr_nodes.is_empty() {
        return String::new();
    }

    let node_ids: Vec<String> = ppr_nodes.iter().map(|(id, _)| id.clone()).collect();
    let edges = scoped.edges_among(&node_ids);
    let mut lines = Vec::new();
    let mut in_edge: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (src, relation, dst) in &edges {
        lines.push(format!("- [Tri thức] {src} {relation} {dst}"));
        in_edge.insert(src.clone());
        in_edge.insert(dst.clone());
    }
    for (node_id, score) in &ppr_nodes {
        let Some(idx) = scoped.get_node_index(node_id) else {
            continue;
        };
        let label = scoped.get_node_label(idx).unwrap_or(node_id);
        let props = scoped.get_node_properties(idx).unwrap_or("{}");
        let has_props = props != "{}" && !props.is_empty();
        if has_props {
            lines.push(format!(
                "- [Tri thức] {label}: {props} (kích hoạt: {score:.2})"
            ));
        } else if !in_edge.contains(label) {
            lines.push(format!("- [Tri thức] {label} (kích hoạt: {score:.2})"));
        }
    }
    if lines.is_empty() {
        return String::new();
    }
    format!("\n[HippoRAG Knowledge Graph]\n{}", lines.join("\n"))
}

/// Dựng khối "tri thức đồ thị" cho phạm vi mặc định `memory_owner:local` (fail-closed,
/// không bao giờ đọc đồ thị toàn cục chéo chủ).
#[allow(dead_code)]
pub fn graph_context_block(graph: &crate::db::csr_graph::CsrGraph, query: &str) -> String {
    graph_context_block_scoped(graph, query, &ConversationMemoryScope::default())
}

/// Ghép phần RAG và phần đồ thị thành một chuỗi ký ức: RAG TRƯỚC, đồ thị SAU.
///
/// Lý do thứ tự: U13c (`f10f1ab2`) đặt đồ thị trước để trần `MAX_RECALLED_MEMORY_CHARS`
/// không cắt mất nó, nhưng đo bằng model thật (gemma-4-E4B, 5 lần/bản, tiêu chí nhắc đủ
/// Zeta Labs + Đà Lạt + bánh tráng nướng) cho thấy hồi quy: cha trực tiếp `148b4a43` 4/5,
/// U13b `dfbf9df4` 4/5, còn U13c `f10f1ab2` 0/5 và đầu nhánh `f58957f3` 1/5 (model hay
/// bỏ tên "Zeta Labs"). Nên quay về bố cục RAG trước, đồ thị sau.
///
/// Lý do cắt RAG theo dòng: đồ thị vẫn không được bị trần cắt, nên khi RAG + `\n` + đồ
/// thị vượt trần (đo như `recalled_memory_block`: số ký tự sau `neutralize_block_tags`)
/// thì bỏ dần các dòng (mục) CUỐI của RAG tới khi vừa, không cắt giữa dòng để không
/// làm hỏng một ký ức. Nếu riêng đồ thị đã vượt trần thì trả chỉ đồ thị (để
/// `recalled_memory_block` cắt như cũ). Một trong hai phần rỗng → giữ nguyên hành vi cũ.
pub fn combine_memory_parts(rag_text: &str, graph_context: &str) -> String {
    use crate::llm::prompt::chat_prompt::{MAX_RECALLED_MEMORY_CHARS, neutralize_block_tags};
    let graph = graph_context.trim();
    if graph.is_empty() {
        return rag_text.to_string();
    }
    if rag_text.is_empty() {
        return graph.to_string();
    }
    let fits = |s: &str| neutralize_block_tags(s).chars().count() <= MAX_RECALLED_MEMORY_CHARS;
    let mut rag = rag_text;
    loop {
        let combined = format!("{rag}\n{graph}");
        if fits(&combined) {
            return combined;
        }
        match rag.rfind('\n') {
            Some(pos) => rag = &rag[..pos],
            None => return graph.to_string(),
        }
    }
}

pub async fn recall_context(state: &Arc<AppState>, query: &str) -> Option<String> {
    let scope = ConversationMemoryScope::new("local", "default")
        .expect("default memory scope must be valid");
    recall_context_scoped(state, query, &scope).await
}

pub async fn recall_context_scoped(
    state: &Arc<AppState>,
    query: &str,
    scope: &ConversationMemoryScope,
) -> Option<String> {
    if query.trim().is_empty() {
        return None;
    }
    let engine = match state.embedder.as_ref() {
        Some(e) => e.clone(),
        None => return None,
    };
    let state = Arc::clone(state);
    let query = query.to_string();
    let scope = scope.clone();
    let top_k = rag_top_k();

    tokio::task::spawn_blocking(move || {
        let vector = match engine.embed_query(&query) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("[RAG] embed_query that bai: {}", e);
                return None;
            }
        };

        let conn = state.db.readers.get().ok()?;
        let hits = match crate::db::search_hybrid_vectors(
            &conn,
            &state.crypto,
            &query,
            &vector,
            top_k,
            &scope.recall_filter(),
            1.0,
            1.0,
        ) {
            Ok(h) => h,
            Err(e) => {
                tracing::warn!("[RAG] search_hybrid_vectors that bai: {}", e);
                Vec::new()
            }
        };

        // 1. Dynamic Reinforcement: non-blocking touch of recalled memory vectors
        if !hits.is_empty() {
            let recalled_vec_ids: Vec<String> = hits.iter().map(|h| h.vec_id.clone()).collect();
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as i64;
            state
                .db
                .writer_actor
                .reinforce_memories(recalled_vec_ids, now_ms);
        }

        // 2. HippoRAG Knowledge Graph multi-hop retrieval (K51: lọc chặt theo phạm vi)
        let graph_context = {
            let graph = state.db.get_compiled_csr_graph();
            graph_context_block_scoped(&graph, &query, &scope)
        };

        if hits.is_empty() && graph_context.is_empty() {
            return None;
        }

        let rag_text = hits
            .iter()
            .map(|hit| format!("- {}", hit.content.trim()))
            .collect::<Vec<_>>()
            .join("\n");

        Some(combine_memory_parts(&rag_text, &graph_context))
    })
    .await
    .ok()
    .flatten()
}

/// Lưu lượt hội thoại vừa xong thành một ký ức.
///
/// Lỗi ở đây **không được** làm hỏng câu trả lời đã sinh — người dùng đã nhận
/// được nội dung rồi, mất một bản ghi nhớ là chấp nhận được, còn ném lỗi ngược
/// lên thì không.
///
/// Câu chèn ký ức vào prompt — dùng chung cho CẢ BA đường (graph thoại, UI gõ
/// chữ, Telegram) để cách LIVA "đọc ghi chú" không trôi lệch giữa các cửa vào.
pub fn memory_system_message(memories: &str) -> String {
    format!(
        "Ký ức liên quan từ các cuộc trò chuyện trước (dùng nếu hữu ích, \
         bỏ qua nếu không liên quan; đừng nhắc là bạn đang đọc ghi chú):\n{}",
        memories
    )
}

/// `pub` cùng lý do với [`recall_context`] — xem doc ở đó.
pub async fn persist_turn(state: &Arc<AppState>, user_text: &str, reply: &str) {
    let scope = ConversationMemoryScope::new("local", "default")
        .expect("default memory scope must be valid");
    persist_turn_scoped(state, user_text, reply, &scope).await;
}

pub async fn persist_turn_scoped(
    state: &Arc<AppState>,
    user_text: &str,
    reply: &str,
    scope: &ConversationMemoryScope,
) {
    if user_text.trim().is_empty() || reply.trim().is_empty() {
        return;
    }
    let state = Arc::clone(state);
    let scope = scope.clone();
    let turn_id = format!("turn_{}", uuid::Uuid::new_v4());

    // F16 chạy TRƯỚC cổng `state.embedder == None` để người dùng chưa tải model embedding
    // vẫn ghi nhớ được hồ sơ và lệnh "Nhớ là..." / "Quên..." (K53 §1.1, QD-MEMORY-0712).
    let profile_mode = crate::commands::config::load_profile_memory_mode();
    let telegram_allowed_ids = load_telegram_allowed_ids_from_env();
    let _ = persist_profile_facts_for_turn(
        &state,
        user_text,
        reply,
        &scope,
        &turn_id,
        profile_mode,
        telegram_allowed_ids.as_ref(),
    )
    .await;

    let content = format!("Người dùng: {}\nLIVA: {}", user_text.trim(), reply.trim());

    let engine = match state.embedder.as_ref() {
        Some(e) => e.clone(),
        None => return,
    };

    let content_for_embed = content.clone();
    let vector =
        match tokio::task::spawn_blocking(move || engine.embed_passage(&content_for_embed)).await {
            Ok(Ok(v)) => v,
            Ok(Err(e)) => {
                tracing::warn!("[RAG] embed_passage that bai: {}", e);
                return;
            }
            Err(e) => {
                tracing::warn!("[RAG] embed_passage task panicked: {}", e);
                return;
            }
        };

    let crypto = Arc::new(state.crypto.clone());
    if let Err(e) = state
        .db
        .writer_actor
        .persist_turn_with_id(turn_id, scope, content, vector, crypto)
        .await
    {
        tracing::warn!("[RAG] DbActor persist_turn that bai: {}", e);
    }
}

#[cfg(test)]
mod tests {
    use super::graph_context_block;
    use crate::db::csr_graph::CsrGraph;

    const CAU_HOI_PHIEN_4: &str = "Trâm nên thử món đặc sản nào ở nơi Trâm làm việc?";

    fn do_thi_ba_canh() -> CsrGraph {
        let mut g = CsrGraph::new();
        g.add_edge("Trâm", "Zeta Labs", "works_at", 1.0, true);
        g.add_edge("Zeta Labs", "Đà Lạt", "located_in", 1.0, true);
        g.add_edge("Bánh tráng nướng", "Đà Lạt", "part_of", 1.0, true);
        g.compile_csr();
        g
    }

    #[test]
    fn cau_hoi_nhieu_buoc_dua_du_ba_thuc_the_vao_khoi_ky_uc() {
        let block = graph_context_block(&do_thi_ba_canh(), CAU_HOI_PHIEN_4);
        for entity in ["Zeta Labs", "Đà Lạt", "Bánh tráng nướng"] {
            assert!(block.contains(entity), "thiếu {entity} trong:\n{block}");
        }
        // Quan hệ phải đi kèm để model nối được các bước.
        assert!(block.contains("Trâm works_at Zeta Labs"), "{block}");
        assert!(block.contains("Zeta Labs located_in Đà Lạt"), "{block}");
        assert!(block.contains("Bánh tráng nướng part_of Đà Lạt"), "{block}");
    }

    #[test]
    fn do_thi_chua_bien_dich_van_truy_hoi_du() {
        let mut g = CsrGraph::new();
        g.add_edge("Trâm", "Zeta Labs", "works_at", 1.0, true);
        g.add_edge("Zeta Labs", "Đà Lạt", "located_in", 1.0, true);
        g.add_edge("Bánh tráng nướng", "Đà Lạt", "part_of", 1.0, true);
        assert!(g.is_dirty());
        let block = graph_context_block(&g, CAU_HOI_PHIEN_4);
        assert!(block.contains("Bánh tráng nướng part_of Đà Lạt"), "{block}");
    }

    #[test]
    fn ten_go_dang_to_hop_van_khop_hat_giong() {
        // "Trâm" ở dạng NFD (a + dấu mũ + dấu nặng... tách rời) vẫn phải khớp nút NFC.
        let nfd = "Tra\u{0302}m";
        let query = format!("{nfd} làm ở đâu?");
        let block = graph_context_block(&do_thi_ba_canh(), &query);
        assert!(block.contains("Zeta Labs"), "{block}");
    }

    #[test]
    fn rag_dai_vuot_tran_van_giu_du_ba_su_that_do_thi() {
        use super::combine_memory_parts;
        use crate::llm::prompt::chat_prompt::{MAX_RECALLED_MEMORY_CHARS, recalled_memory_block};
        let graph = graph_context_block(&do_thi_ba_canh(), CAU_HOI_PHIEN_4);
        let rag = (0..3)
            .map(|i| {
                format!(
                    "- {i} {}",
                    "đoạn dài ".repeat(MAX_RECALLED_MEMORY_CHARS / 8)
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(rag.chars().count() > MAX_RECALLED_MEMORY_CHARS);
        let block = recalled_memory_block(&combine_memory_parts(&rag, &graph));
        for fact in [
            "Trâm works_at Zeta Labs",
            "Zeta Labs located_in Đà Lạt",
            "Bánh tráng nướng part_of Đà Lạt",
        ] {
            assert!(block.contains(fact), "thiếu {fact} trong:\n{block}");
        }
    }

    #[test]
    fn ca_hai_vua_tran_thi_rag_dung_truoc_do_thi() {
        use super::combine_memory_parts;
        let graph = graph_context_block(&do_thi_ba_canh(), CAU_HOI_PHIEN_4);
        let out = combine_memory_parts("- Trâm thích cà phê\n- Trâm ở Hà Nội", &graph);
        let rag_pos = out.find("- Trâm thích cà phê").expect("thiếu RAG");
        let graph_pos = out
            .find("[HippoRAG Knowledge Graph]")
            .expect("thiếu đồ thị");
        assert!(rag_pos < graph_pos, "{out}");
        assert!(out.contains("- Trâm ở Hà Nội"), "{out}");
    }

    #[test]
    fn rag_dai_chi_bo_nguyen_dong_va_khong_cat_do_thi() {
        use super::combine_memory_parts;
        use crate::llm::prompt::chat_prompt::{MAX_RECALLED_MEMORY_CHARS, recalled_memory_block};
        let graph = graph_context_block(&do_thi_ba_canh(), CAU_HOI_PHIEN_4);
        let lines: Vec<String> = (0..30)
            .map(|i| format!("- mục {i:02} {}", "nội dung ".repeat(8)))
            .collect();
        let rag = lines.join("\n");
        assert!(rag.chars().count() > MAX_RECALLED_MEMORY_CHARS);
        let out = combine_memory_parts(&rag, &graph);
        let kept: Vec<&str> = out.lines().take_while(|l| l.starts_with("- mục")).collect();
        assert!(!kept.is_empty() && kept.len() < lines.len());
        for (got, want) in kept.iter().zip(lines.iter()) {
            assert_eq!(got, want, "dòng RAG bị cắt giữa chừng");
        }
        assert!(out.ends_with(graph.trim()), "{out}");
        let block = recalled_memory_block(&out);
        for fact in [
            "Trâm works_at Zeta Labs",
            "Zeta Labs located_in Đà Lạt",
            "Bánh tráng nướng part_of Đà Lạt",
        ] {
            assert!(block.contains(fact), "thiếu {fact} trong:\n{block}");
        }
    }

    #[test]
    fn khong_co_do_thi_thi_giu_nguyen_phan_rag() {
        use super::combine_memory_parts;
        assert_eq!(combine_memory_parts("- a\n- b", ""), "- a\n- b");
        assert_eq!(combine_memory_parts("- a", "\n  \n"), "- a");
        let only_graph = combine_memory_parts("", "\n[G]\n- x");
        assert_eq!(only_graph, "[G]\n- x");
    }

    #[test]
    fn khong_khop_thuc_the_thi_khoi_rong() {
        assert!(graph_context_block(&do_thi_ba_canh(), "Thời tiết hôm nay?").is_empty());
    }

    #[tokio::test]
    async fn k51_step0_repro_cross_scope_l3_leak_into_graph_context_block() {
        let pool = crate::db::DatabasePool::new_in_memory().expect("in-memory db");
        let crypto = crate::crypto::EncryptionEngine::new("k51-step0-scope-key-32-bytes!!!!");
        let vector = vec![0.05_f32; crate::db::MEMORY_VECTOR_DIM];
        let scope_a = super::ConversationMemoryScope::new("telegram:42", "telegram_chat:dm_42")
            .expect("scope A");
        {
            let conn = pool.writer.get().expect("writer");
            crate::db::persist_conversation_event_vector(
                &conn,
                &crypto,
                "turn_dm_leak_1",
                "User: Trâm làm việc tại Zeta Labs. Zeta Labs nằm ở Đà Lạt.\nAssistant: Đã ghi nhớ.",
                &vector,
                scope_a.storage_domain(),
                scope_a.storage_category(),
            )
            .expect("persist scope A");
        }
        let batch = crate::memory_consolidation::consume_pending_once(&pool, &crypto, 25)
            .await
            .expect("consolidate");
        assert!(batch.l3_triples_extracted >= 2);

        // Phạm vi B (local / mặc định) không được thấy bộ ba L3 sinh từ telegram:42.
        let graph = pool.get_compiled_csr_graph();
        let block_for_local = graph_context_block(&graph, "Trâm làm ở đâu?");
        assert!(
            block_for_local.is_empty(),
            "LỖI AN NINH (Bước 0): Bộ ba L3 từ telegram:42 lọt vào graph_context_block của local:\n{block_for_local}"
        );
    }

    #[tokio::test]
    async fn k51_telegram_dm_khong_ro_sang_nhom_telegram_va_dm_van_nho_nhieu_buoc() {
        let pool = crate::db::DatabasePool::new_in_memory().expect("in-memory db");
        let crypto = crate::crypto::EncryptionEngine::new("k51-tg-dm-group-key-32-bytes!!!!");
        let vector = vec![0.05_f32; crate::db::MEMORY_VECTOR_DIM];

        let dm_scope =
            super::ConversationMemoryScope::new("telegram:42", "telegram_chat:dm_42").unwrap();
        let group_scope = super::ConversationMemoryScope::new_audience_scoped(
            "telegram:42",
            "telegram_chat:-100999",
        )
        .unwrap();
        let other_group_scope = super::ConversationMemoryScope::new_audience_scoped(
            "telegram:42",
            "telegram_chat:-100888",
        )
        .unwrap();

        {
            let conn = pool.writer.get().expect("writer");
            crate::db::persist_conversation_event_vector(
                &conn,
                &crypto,
                "turn_tg_dm_1",
                "User: Trâm làm việc tại Zeta Labs. Zeta Labs nằm ở Đà Lạt.\nAssistant: Đã ghi nhớ.",
                &vector,
                dm_scope.storage_domain(),
                dm_scope.storage_category(),
            )
            .unwrap();
            crate::db::persist_conversation_event_vector(
                &conn,
                &crypto,
                "turn_tg_group_1",
                "User: Lan làm việc tại Nova Tech.\nAssistant: Đã ghi nhớ.",
                &vector,
                group_scope.storage_domain(),
                group_scope.storage_category(),
            )
            .unwrap();
        }

        let batch = crate::memory_consolidation::consume_pending_once(&pool, &crypto, 25)
            .await
            .expect("consolidate");
        assert!(batch.l3_triples_extracted >= 3);

        let graph = pool.get_compiled_csr_graph();

        // 1. DM cùng chủ nhớ đủ chuỗi nhiều bước từ DM.
        let dm_block = super::graph_context_block_scoped(&graph, "Trâm làm ở đâu?", &dm_scope);
        assert!(dm_block.contains("Trâm works_at Zeta Labs"), "{dm_block}");
        assert!(
            dm_block.contains("Zeta Labs located_in Đà Lạt"),
            "{dm_block}"
        );

        // 2. Nhóm Telegram của CÙNG chủ tuyệt đối không nhận bộ ba từ DM.
        let group_from_dm =
            super::graph_context_block_scoped(&graph, "Trâm làm ở đâu?", &group_scope);
        assert!(
            group_from_dm.is_empty(),
            "LỖI AN NINH: Bộ ba L3 từ DM lọt vào nhóm Telegram:\n{group_from_dm}"
        );
        // Kể cả nhắc thẳng tên thực thể từ DM cũng không được khớp hạt giống.
        let group_probe_entity =
            super::graph_context_block_scoped(&graph, "Zeta Labs ở đâu?", &group_scope);
        assert!(
            group_probe_entity.is_empty(),
            "LỖI AN NINH: Nút thực thể từ DM khớp hạt giống ở nhóm Telegram:\n{group_probe_entity}"
        );

        // 3. Nhóm vẫn thấy bộ ba nói trong chính nhóm đó, nhưng nhóm khác không thấy.
        let group_own = super::graph_context_block_scoped(&graph, "Lan làm ở đâu?", &group_scope);
        assert!(group_own.contains("Lan works_at Nova Tech"), "{group_own}");
        let other_group =
            super::graph_context_block_scoped(&graph, "Lan làm ở đâu?", &other_group_scope);
        assert!(
            other_group.is_empty(),
            "LỖI AN NINH: Bộ ba nhóm -100999 lọt sang nhóm -100888:\n{other_group}"
        );
    }

    #[test]
    fn k51_canh_legacy_chi_hien_voi_local_va_chan_telegram_hay_nhom() {
        let mut g = CsrGraph::new();
        g.add_scoped_edge(
            "An",
            "Orion Corp",
            "works_at",
            1.0,
            true,
            "memory_owner:local",
            "conversation:legacy",
        );
        g.compile_csr();

        let local_scope = super::ConversationMemoryScope::new("local", "conv_new").unwrap();
        let local_audience =
            super::ConversationMemoryScope::new_audience_scoped("local", "conv_new").unwrap();
        let tg_scope =
            super::ConversationMemoryScope::new("telegram:42", "telegram_chat:dm_42").unwrap();

        let local_block = super::graph_context_block_scoped(&g, "An làm ở đâu?", &local_scope);
        assert!(
            local_block.contains("An works_at Orion Corp"),
            "{local_block}"
        );
        assert!(super::graph_context_block_scoped(&g, "An làm ở đâu?", &local_audience).is_empty());
        assert!(super::graph_context_block_scoped(&g, "An làm ở đâu?", &tg_scope).is_empty());
    }
}
