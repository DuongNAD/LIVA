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

/// Ngưỡng độ tương đồng cosine ước lượng mặc định cho truy hồi RAG (K52).
///
/// Chọn từ đường cong precision/recall trên bộ đo K50 (`data/eval/memory_vi.json`,
/// model `intfloat/multilingual-e5-small`): mọi ký ức đúng trong top-5 đều có
/// `similarity >= 0.8392`, trong khi mọi ký ức lạc đề ở nhóm từ chối đều có
/// `similarity <= 0.8242`. Điểm giữa `0.832` chặn 100% lượt từ chối và giữ nguyên
/// Recall@3 / Recall@5. Đổi qua `LIVA_RAG_MIN_SIMILARITY` (`0.0..=1.0`, `0.0` để tắt).
pub const DEFAULT_RAG_MIN_SIMILARITY: f64 = 0.832;

/// Số lượt gần nhất trong cùng hội thoại bị loại khỏi truy hồi RAG (K52).
///
/// `LIVA_MAX_HISTORY_MESSAGES` mặc định 20 tin (≈ 10 lượt), nhưng `trim_messages`
/// (`agent/state.rs`) cắt theo bậc xuống `cap / 2 = 10` tin (= 5 lượt) khi vượt trần.
/// Loại đúng 5 lượt gần nhất của cùng `(owner_domain, conversation_category)` bảo đảm
/// mọi lượt bị loại đều đang nằm sẵn trong cửa sổ lịch sử ngắn hạn sau mỗi lần cắt
/// (không tạo điểm mù cho lượt 6–10 vừa bị cắt khỏi prompt). Đổi qua
/// `LIVA_RAG_EXCLUDE_RECENT_TURNS` (`0..=50`, đặt `0` để tắt).
pub const DEFAULT_RAG_EXCLUDE_RECENT_TURNS: usize = 5;

/// Bật/tắt việc chèn khối đồ thị tri thức L3 (`[HippoRAG Knowledge Graph]`)
/// trên đường truy hồi RAG khi trả lời (K58 / `QD-MEMORY-0712` mục 4).
///
/// Mặc định **tắt (`false`)** theo kết quả đo A/B K58 trên bộ K50 (`data/eval/memory_vi.json`,
/// 60 kịch bản × 3 lượt = 360 lượt gọi `gemma-4-E4B-it-qat-UD-Q4_K_XL`):
/// khối L3 chỉ kích hoạt trên 5/60 kịch bản, không tăng độ đúng ở bất kỳ nhóm nào
/// (`maj≥2/3`: 55/60 vs 55/60; `pass^3`: 54/60 vs 54/60; trên 5 kịch bản có đồ thị:
/// 15/15 vs 15/15), nhưng chèn thêm +26.6 token/lượt (3/5 là cạnh nhiễu lạc đề).
/// Worker trích bộ ba nền (`memory_consolidation`) vẫn chạy bình thường để đo lại về sau.
///
/// Đổi qua biến môi trường `LIVA_L3_GRAPH_RECALL` (`1`/`true`/`on`/`yes` hoặc
/// `0`/`false`/`off`/`no`, ưu tiên cao nhất) hoặc khoá `/memory/l3GraphRecall`
/// (hoặc `/memory/l3_graph_recall`) trong `liva-config.json`.
pub const DEFAULT_L3_GRAPH_RECALL_ENABLED: bool = false;

fn parse_rag_min_similarity(raw: Option<&str>) -> f64 {
    raw.and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite() && (0.0..=1.0).contains(v))
        .unwrap_or(DEFAULT_RAG_MIN_SIMILARITY)
}

fn parse_rag_exclude_recent_turns(raw: Option<&str>) -> usize {
    raw.and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n <= 50)
        .unwrap_or(DEFAULT_RAG_EXCLUDE_RECENT_TURNS)
}

fn parse_l3_graph_recall_str(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => Some(true),
        "0" | "false" | "off" | "no" => Some(false),
        _ => None,
    }
}

/// Đọc cờ bật/tắt khối đồ thị L3 từ tệp cấu hình JSON cụ thể.
/// Chấp nhận `/memory/l3GraphRecall` hoặc `/memory/l3_graph_recall` (bool hoặc chuỗi).
/// Thiếu tệp / lỗi JSON / không hợp lệ → trả [`DEFAULT_L3_GRAPH_RECALL_ENABLED`] (`false`).
pub fn load_l3_graph_recall_enabled_from(path: &std::path::Path) -> bool {
    if !path.exists() {
        return DEFAULT_L3_GRAPH_RECALL_ENABLED;
    }
    let Ok(content) = std::fs::read_to_string(path) else {
        return DEFAULT_L3_GRAPH_RECALL_ENABLED;
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&content) else {
        return DEFAULT_L3_GRAPH_RECALL_ENABLED;
    };
    let raw = val
        .pointer("/memory/l3GraphRecall")
        .or_else(|| val.pointer("/memory/l3_graph_recall"));
    match raw {
        Some(serde_json::Value::Bool(flag)) => *flag,
        Some(serde_json::Value::String(s)) => {
            parse_l3_graph_recall_str(s).unwrap_or(DEFAULT_L3_GRAPH_RECALL_ENABLED)
        }
        _ => DEFAULT_L3_GRAPH_RECALL_ENABLED,
    }
}

fn resolve_l3_graph_recall_enabled(env_val: Option<&str>, config_path: &std::path::Path) -> bool {
    if let Some(raw) = env_val
        && let Some(flag) = parse_l3_graph_recall_str(raw)
    {
        return flag;
    }
    load_l3_graph_recall_enabled_from(config_path)
}

/// Trạng thái cờ bật/tắt khối đồ thị L3 hiện hành trên đường trả lời
/// (ưu tiên `LIVA_L3_GRAPH_RECALL`, sau đó `liva-config.json`, mặc định `false`).
pub fn l3_graph_recall_enabled() -> bool {
    let env_val = std::env::var("LIVA_L3_GRAPH_RECALL").ok();
    resolve_l3_graph_recall_enabled(env_val.as_deref(), &crate::config_file_path())
}

pub(super) fn rag_min_similarity() -> f64 {
    parse_rag_min_similarity(std::env::var("LIVA_RAG_MIN_SIMILARITY").ok().as_deref())
}

pub(super) fn rag_exclude_recent_turns() -> usize {
    parse_rag_exclude_recent_turns(
        std::env::var("LIVA_RAG_EXCLUDE_RECENT_TURNS")
            .ok()
            .as_deref(),
    )
}

/// Đổi số ngày kể từ mốc Unix epoch (`1970-01-01`) sang `(năm, tháng, ngày)` lịch Gregory
/// theo thuật toán Howard Hinnant `civil_from_days` (thuần số nguyên, không cần crate ngoài).
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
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

    /// Ngưỡng độ tương đồng mặc định của cổng lọc K52 (`DEFAULT_RAG_MIN_SIMILARITY`).
    pub const DEFAULT_RAG_MIN_SIMILARITY: f64 = DEFAULT_RAG_MIN_SIMILARITY;

    /// Số lượt gần nhất cùng hội thoại bị loại mặc định của K52 (`DEFAULT_RAG_EXCLUDE_RECENT_TURNS`).
    pub const DEFAULT_RAG_EXCLUDE_RECENT_TURNS: usize = DEFAULT_RAG_EXCLUDE_RECENT_TURNS;

    /// Đổi Unix timestamp (ms) sang ngày tuyệt đối UTC `YYYY-MM-DD`.
    /// Trả `None` nếu `created_at_ms <= 0` hoặc ngoài khoảng `[1970, 9999]`.
    pub fn format_memory_date_utc(created_at_ms: i64) -> Option<String> {
        if created_at_ms <= 0 {
            return None;
        }
        let days = created_at_ms.div_euclid(86_400_000);
        let (year, month, day) = civil_from_days(days);
        if !(1970..=9999).contains(&year) {
            return None;
        }
        Some(format!("{year:04}-{month:02}-{day:02}"))
    }

    /// Định dạng một mục ký ức chèn vào prompt kèm tiền tố ngày `[YYYY-MM-DD]`
    /// (bỏ tiền tố nếu thiếu mốc thời gian hợp lệ).
    pub fn format_recalled_hit(hit: &crate::db::VectorSearchResult) -> String {
        let content = hit.content.trim();
        match Self::format_memory_date_utc(hit.created_at) {
            Some(date) => format!("- [{date}] {content}"),
            None => format!("- {content}"),
        }
    }

    /// Ghép danh sách ký ức đã qua cổng lọc thành chuỗi RAG kèm ngày cho prompt.
    pub fn format_recalled_hits(hits: &[crate::db::VectorSearchResult]) -> String {
        hits.iter()
            .map(Self::format_recalled_hit)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Lọc hậu kỳ cho danh sách kết quả RAG:
    /// 1. Bỏ các `vec_id` thuộc `excluded_vec_ids` (N lượt gần nhất cùng hội thoại).
    /// 2. Bỏ các kết quả có `vector_distance_to_similarity(distance) < min_similarity`.
    /// 3. Cắt về tối đa `top_k` kết quả, giữ nguyên thứ tự xếp hạng.
    pub fn filter_recall_hits(
        hits: Vec<crate::db::VectorSearchResult>,
        excluded_vec_ids: &std::collections::HashSet<String>,
        min_similarity: f64,
        top_k: usize,
    ) -> Vec<crate::db::VectorSearchResult> {
        let min_sim = if min_similarity.is_finite() {
            min_similarity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        hits.into_iter()
            .filter(|hit| !excluded_vec_ids.contains(&hit.vec_id))
            .filter(|hit| {
                min_sim <= 0.0 || crate::db::vector_distance_to_similarity(hit.distance) >= min_sim
            })
            .take(top_k)
            .collect()
    }

    /// Truy hồi RAG trên đúng đường runtime kèm đầy đủ cổng K52:
    /// - lấy `exclude_recent_turns` mã `vec_id` gần nhất của đúng `(owner_domain, conversation_category)`;
    /// - truy vấn `search_hybrid_vectors_with_min_similarity` với `fetch_top_k = top_k + recent.len()`
    ///   để loại nhiễu trước khi cắt `top_k` và vẫn phục hồi được ký ức cũ đứng sau các lượt mới loại;
    /// - loại `recent` và cắt về tối đa `top_k`.
    #[allow(clippy::too_many_arguments)]
    pub fn search_recalled_hits(
        &self,
        conn: &rusqlite::Connection,
        engine: &crate::crypto::EncryptionEngine,
        query: &str,
        vector: &[f32],
        top_k: usize,
        min_similarity: f64,
        exclude_recent_turns: usize,
    ) -> Result<Vec<crate::db::VectorSearchResult>, rusqlite::Error> {
        if top_k == 0 {
            return Ok(Vec::new());
        }
        let recent_vec_ids: std::collections::HashSet<String> = if exclude_recent_turns > 0 {
            crate::db::list_recent_conversation_vec_ids(
                conn,
                self.storage_domain(),
                self.storage_category(),
                exclude_recent_turns,
            )?
            .into_iter()
            .collect()
        } else {
            std::collections::HashSet::new()
        };

        let fetch_top_k = top_k.saturating_add(recent_vec_ids.len());
        let raw_hits = crate::db::search_hybrid_vectors_with_min_similarity(
            conn,
            engine,
            query,
            vector,
            fetch_top_k,
            &self.recall_filter(),
            1.0,
            1.0,
            min_similarity,
        )?;

        Ok(Self::filter_recall_hits(
            raw_hits,
            &recent_vec_ids,
            min_similarity,
            top_k,
        ))
    }

    /// Truy hồi RAG dùng cấu hình runtime hiện hành (`LIVA_RAG_MIN_SIMILARITY`,
    /// `LIVA_RAG_EXCLUDE_RECENT_TURNS`).
    pub fn search_recalled_hits_runtime(
        &self,
        conn: &rusqlite::Connection,
        engine: &crate::crypto::EncryptionEngine,
        query: &str,
        vector: &[f32],
        top_k: usize,
    ) -> Result<Vec<crate::db::VectorSearchResult>, rusqlite::Error> {
        self.search_recalled_hits(
            conn,
            engine,
            query,
            vector,
            top_k,
            rag_min_similarity(),
            rag_exclude_recent_turns(),
        )
    }

    /// Dựng khối đồ thị tri thức L3 đã lọc chặt theo đúng phạm vi này (K51/K58).
    pub fn graph_context_block(
        &self,
        graph: &crate::db::csr_graph::CsrGraph,
        query: &str,
    ) -> String {
        graph_context_block_scoped(graph, query, self)
    }

    /// Ghép phần RAG và khối đồ thị tri thức theo đúng luật trần `MAX_RECALLED_MEMORY_CHARS`.
    pub fn combine_memory_parts(rag_text: &str, graph_context: &str) -> String {
        combine_memory_parts(rag_text, graph_context)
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

/// Bước truy hồi L2 RAG + (tuỳ chọn) khối đồ thị L3 từ SQLite/CSR sau khi đã có vector câu hỏi.
///
/// Khi `l3_graph_recall == false` (mặc định từ K58 / `QD-MEMORY-0712` mục 4),
/// bỏ qua hoàn toàn bước đọc đồ thị CSR (`get_compiled_csr_graph` / PPR) và chỉ trả phần RAG.
/// Worker trích bộ ba nền (`memory_consolidation`) không bị tắt bởi cờ này.
#[allow(clippy::too_many_arguments)]
pub(crate) fn recall_memory_from_db(
    db: &crate::db::DatabasePool,
    crypto: &crate::crypto::EncryptionEngine,
    query: &str,
    vector: &[f32],
    scope: &ConversationMemoryScope,
    top_k: usize,
    min_similarity: f64,
    exclude_recent_turns: usize,
    l3_graph_recall: bool,
) -> Option<String> {
    let conn = db.readers.get().ok()?;
    let hits = match scope.search_recalled_hits(
        &conn,
        crypto,
        query,
        vector,
        top_k,
        min_similarity,
        exclude_recent_turns,
    ) {
        Ok(h) => h,
        Err(e) => {
            tracing::warn!("[RAG] search_recalled_hits that bai: {}", e);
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
        db.writer_actor.reinforce_memories(recalled_vec_ids, now_ms);
    }

    // 2. HippoRAG Knowledge Graph multi-hop retrieval (K51: lọc chặt theo phạm vi;
    //    K58: mặc định tắt trên đường trả lời, bật lại qua `LIVA_L3_GRAPH_RECALL` / `liva-config.json`)
    let graph_context = if l3_graph_recall {
        let graph = db.get_compiled_csr_graph();
        graph_context_block_scoped(&graph, query, scope)
    } else {
        String::new()
    };

    if hits.is_empty() && graph_context.is_empty() {
        return None;
    }

    let rag_text = ConversationMemoryScope::format_recalled_hits(&hits);

    Some(combine_memory_parts(&rag_text, &graph_context))
}

pub async fn recall_context_scoped(
    state: &Arc<AppState>,
    query: &str,
    scope: &ConversationMemoryScope,
) -> Option<String> {
    recall_context_scoped_with_graph(state, query, scope, l3_graph_recall_enabled()).await
}

pub async fn recall_context_scoped_with_graph(
    state: &Arc<AppState>,
    query: &str,
    scope: &ConversationMemoryScope,
    l3_graph_recall: bool,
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
    let min_similarity = rag_min_similarity();
    let exclude_recent_turns = rag_exclude_recent_turns();

    tokio::task::spawn_blocking(move || {
        let vector = match engine.embed_query(&query) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("[RAG] embed_query that bai: {}", e);
                return None;
            }
        };

        recall_memory_from_db(
            &state.db,
            &state.crypto,
            &query,
            &vector,
            &scope,
            top_k,
            min_similarity,
            exclude_recent_turns,
            l3_graph_recall,
        )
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

    #[test]
    fn k52_dinh_dang_ngay_utc_dung_moc_lich_va_tu_choi_moc_khong_hop_le() {
        use super::ConversationMemoryScope;
        assert_eq!(ConversationMemoryScope::format_memory_date_utc(0), None);
        assert_eq!(
            ConversationMemoryScope::format_memory_date_utc(-86_400_000),
            None
        );
        assert_eq!(
            ConversationMemoryScope::format_memory_date_utc(1).as_deref(),
            Some("1970-01-01")
        );
        // 2000-02-29 (năm nhuận thế kỷ chia hết cho 400): 11016 ngày từ 1970-01-01
        assert_eq!(
            ConversationMemoryScope::format_memory_date_utc(11_016 * 86_400_000).as_deref(),
            Some("2000-02-29")
        );
        // 2024-02-29 (năm nhuận thường): 19782 ngày từ 1970-01-01
        assert_eq!(
            ConversationMemoryScope::format_memory_date_utc(19_782 * 86_400_000).as_deref(),
            Some("2024-02-29")
        );
        // 2026-09-01 từ bộ dữ liệu K50 memory_vi.json
        assert_eq!(
            ConversationMemoryScope::format_memory_date_utc(1_788_224_400_000).as_deref(),
            Some("2026-09-01")
        );
        // 2026-12-31T23:59:59Z
        assert_eq!(
            ConversationMemoryScope::format_memory_date_utc(1_798_761_599_000).as_deref(),
            Some("2026-12-31")
        );
    }

    #[test]
    fn k52_format_recalled_hits_in_ngay_khi_hop_le_va_bo_khi_khong_hop_le() {
        use super::ConversationMemoryScope;
        let hit_dated = crate::db::VectorSearchResult {
            id: 1,
            vec_id: "s01_t01".into(),
            content: "  Người dùng: Dự án ORION-7\nLIVA: Đã lưu  ".into(),
            r#type: "conversation_turn".into(),
            domain: "memory_owner:local".into(),
            category: "conversation:c1".into(),
            distance: 40.0,
            score: 0.9,
            trace_keywords: vec![],
            source_event_ids: vec![],
            created_at: 1_788_224_400_000, // 2026-09-01
        };
        let hit_no_date = crate::db::VectorSearchResult {
            created_at: 0,
            vec_id: "legacy".into(),
            content: "Ký ức cũ thiếu timestamp".into(),
            ..hit_dated.clone()
        };
        let formatted = ConversationMemoryScope::format_recalled_hits(&[hit_dated, hit_no_date]);
        assert_eq!(
            formatted,
            "- [2026-09-01] Người dùng: Dự án ORION-7\nLIVA: Đã lưu\n- Ký ức cũ thiếu timestamp"
        );
    }

    #[test]
    fn k52_phan_tich_env_nguong_va_so_luot_loai_an_toan() {
        use super::{
            DEFAULT_RAG_EXCLUDE_RECENT_TURNS, DEFAULT_RAG_MIN_SIMILARITY,
            parse_rag_exclude_recent_turns, parse_rag_min_similarity,
        };
        assert_eq!(parse_rag_min_similarity(None), DEFAULT_RAG_MIN_SIMILARITY);
        assert_eq!(parse_rag_min_similarity(Some("0")), 0.0);
        assert_eq!(parse_rag_min_similarity(Some("0.85")), 0.85);
        assert_eq!(
            parse_rag_min_similarity(Some("-0.1")),
            DEFAULT_RAG_MIN_SIMILARITY
        );
        assert_eq!(
            parse_rag_min_similarity(Some("1.5")),
            DEFAULT_RAG_MIN_SIMILARITY
        );
        assert_eq!(
            parse_rag_min_similarity(Some("NaN")),
            DEFAULT_RAG_MIN_SIMILARITY
        );
        assert_eq!(
            parse_rag_exclude_recent_turns(None),
            DEFAULT_RAG_EXCLUDE_RECENT_TURNS
        );
        assert_eq!(parse_rag_exclude_recent_turns(Some("0")), 0);
        assert_eq!(parse_rag_exclude_recent_turns(Some("10")), 10);
        assert_eq!(
            parse_rag_exclude_recent_turns(Some("999")),
            DEFAULT_RAG_EXCLUDE_RECENT_TURNS
        );
    }

    fn unit_basis_vec(axis: usize) -> Vec<f32> {
        let mut v = vec![0.0_f32; crate::db::MEMORY_VECTOR_DIM];
        v[axis % crate::db::MEMORY_VECTOR_DIM] = 1.0;
        v
    }

    #[test]
    fn k52_nguong_similarity_chan_nhieu_va_bao_ve_ky_uc_cu_khoi_nhieu_moi() {
        use super::ConversationMemoryScope;
        let pool = crate::db::DatabasePool::new_in_memory().expect("in-memory db");
        let conn = pool.writer.get().expect("writer");
        let crypto = crate::crypto::EncryptionEngine::new("k52-threshold-unit-key-32-bytes!");

        let old_scope = ConversationMemoryScope::new("local", "conv_old").unwrap();
        let fresh_scope = ConversationMemoryScope::new("local", "conv_fresh").unwrap();
        let probe_scope = ConversationMemoryScope::new("local", "conv_probe").unwrap();

        let query_vec = unit_basis_vec(0);
        // Lưu 1 ký ức khớp hoàn toàn (sim ~ 1.0) nhưng tạo cách đây 90 ngày (decay ~ 0.05)
        crate::db::persist_conversation_event_vector(
            &conn,
            &crypto,
            "old_exact_hit",
            "Người dùng: Mã dự án cũ là ORION-7.\nLIVA: Đã lưu ORION-7.",
            &query_vec,
            old_scope.storage_domain(),
            old_scope.storage_category(),
        )
        .unwrap();
        let ninety_days_ago_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
            - 90_i64 * 86_400_000;
        conn.execute(
            "UPDATE vectors_meta SET created_at = ?1 WHERE vec_id = 'old_exact_hit'",
            [ninety_days_ago_ms],
        )
        .unwrap();

        // Lưu 6 ký ức nhiễu MỚI TẠO (decay = 1.0) nhưng trực giao / lệch xa (sim < 0.5)
        for i in 1..=6 {
            let mut noise_vec = vec![0.0_f32; crate::db::MEMORY_VECTOR_DIM];
            noise_vec[0] = 0.35; // cosine ~ 0.35 << 0.832, nhưng 0.35 * 1.0 > 1.0 * 0.05!
            noise_vec[i] = (1.0_f32 - 0.35_f32 * 0.35_f32).sqrt();
            crate::db::persist_conversation_event_vector(
                &conn,
                &crypto,
                &format!("fresh_noise_{i}"),
                &format!("Người dùng: Nhiễu mới #{i}.\nLIVA: Ok."),
                &noise_vec,
                fresh_scope.storage_domain(),
                fresh_scope.storage_category(),
            )
            .unwrap();
        }

        // Không có cổng ngưỡng (min_similarity = 0.0): 3 nhiễu mới đẩy ký ức 90 ngày ra ngoài top-3!
        let ungated = probe_scope
            .search_recalled_hits(&conn, &crypto, "ORION-7", &query_vec, 3, 0.0, 0)
            .unwrap();
        assert_eq!(ungated.len(), 3);
        assert!(
            ungated.iter().all(|h| h.vec_id.starts_with("fresh_noise_")),
            "Không cổng ngưỡng thì nhiễu mới (decay=1.0) đẩy mất ký ức 90 ngày: {:?}",
            ungated.iter().map(|h| &h.vec_id).collect::<Vec<_>>()
        );

        // Có cổng ngưỡng mặc định K52: chặn sạch 6 nhiễu mới và trả đúng ký ức 90 ngày!
        let gated = probe_scope
            .search_recalled_hits(
                &conn,
                &crypto,
                "ORION-7",
                &query_vec,
                3,
                ConversationMemoryScope::DEFAULT_RAG_MIN_SIMILARITY,
                0,
            )
            .unwrap();
        assert_eq!(gated.len(), 1, "Chỉ được giữ đúng 1 ký ức vượt ngưỡng");
        assert_eq!(gated[0].vec_id, "old_exact_hit");

        // Truy vấn hoàn toàn không liên quan (trực giao với mọi vector) -> trả rỗng (0 kết quả)
        let unrelated_vec = unit_basis_vec(50);
        let empty = probe_scope
            .search_recalled_hits(
                &conn,
                &crypto,
                "không liên quan",
                &unrelated_vec,
                3,
                ConversationMemoryScope::DEFAULT_RAG_MIN_SIMILARITY,
                0,
            )
            .unwrap();
        assert!(
            empty.is_empty(),
            "Truy vấn lạc đề phải bị cổng K52 chặn rỗng"
        );
    }

    #[test]
    fn k52_loai_n_luot_gan_nhat_cung_hoi_thoai_nhung_giu_luot_cu_va_hoi_thoai_khac() {
        use super::ConversationMemoryScope;
        let pool = crate::db::DatabasePool::new_in_memory().expect("in-memory db");
        let conn = pool.writer.get().expect("writer");
        let crypto = crate::crypto::EncryptionEngine::new("k52-recent-exclude-key-32-bytes!");

        let active_conv = ConversationMemoryScope::new("local", "conv_active").unwrap();
        let other_conv = ConversationMemoryScope::new("local", "conv_previous_day").unwrap();
        let vec_same = unit_basis_vec(3);

        // Lưu 1 lượt ở hội thoại khác (phải luôn được giữ)
        crate::db::persist_conversation_event_vector(
            &conn,
            &crypto,
            "other_conv_turn",
            "Người dùng: Ghi chú hôm qua về ORION-7.\nLIVA: Đã nhớ.",
            &vec_same,
            other_conv.storage_domain(),
            other_conv.storage_category(),
        )
        .unwrap();

        // Lưu 7 lượt liên tiếp trong cùng hội thoại `conv_active` (t1 cũ nhất -> t7 mới nhất)
        let base_ts: i64 = 1_796_000_000_000;
        for i in 1..=7 {
            let vid = format!("active_t{i}");
            crate::db::persist_conversation_event_vector(
                &conn,
                &crypto,
                &vid,
                &format!("Người dùng: Lượt {i} trong hội thoại hiện tại.\nLIVA: Trả lời {i}."),
                &vec_same,
                active_conv.storage_domain(),
                active_conv.storage_category(),
            )
            .unwrap();
            conn.execute(
                "UPDATE vectors_meta SET created_at = ?1 WHERE vec_id = ?2",
                rusqlite::params![base_ts + (i as i64) * 1_000, &vid],
            )
            .unwrap();
        }
        conn.execute(
            "UPDATE vectors_meta SET created_at = ?1 WHERE vec_id = 'other_conv_turn'",
            [base_ts - 86_400_000],
        )
        .unwrap();

        // Khi exclude_recent_turns = 5: t3..t7 bị loại; chỉ còn t1, t2 (cũ hơn cửa sổ) + other_conv_turn!
        let hits = active_conv
            .search_recalled_hits(
                &conn,
                &crypto,
                "ORION-7",
                &vec_same,
                3,
                ConversationMemoryScope::DEFAULT_RAG_MIN_SIMILARITY,
                5,
            )
            .unwrap();
        let ids: std::collections::HashSet<&str> = hits.iter().map(|h| h.vec_id.as_str()).collect();
        assert_eq!(
            hits.len(),
            3,
            "Phải phục hồi đủ 3 ký ức cũ hơn đứng sau 5 lượt bị loại: {ids:?}"
        );
        for recent in [
            "active_t3",
            "active_t4",
            "active_t5",
            "active_t6",
            "active_t7",
        ] {
            assert!(
                !ids.contains(recent),
                "Lượt gần nhất {recent} không được phép lặp lại trong recall: {ids:?}"
            );
        }
        assert!(ids.contains("active_t1"), "Phải giữ active_t1: {ids:?}");
        assert!(ids.contains("active_t2"), "Phải giữ active_t2: {ids:?}");
        assert!(
            ids.contains("other_conv_turn"),
            "Phải giữ lượt của hội thoại khác: {ids:?}"
        );
    }

    #[test]
    fn k58_co_l3_mac_dinh_tat_va_doc_tu_cau_hinh_va_env() {
        use super::{
            DEFAULT_L3_GRAPH_RECALL_ENABLED, load_l3_graph_recall_enabled_from,
            resolve_l3_graph_recall_enabled,
        };

        // Mặc định cứng theo QD-MEMORY-0712 mục 4 & số đo K58 phải là TẮT.
        assert!(
            !std::hint::black_box(DEFAULT_L3_GRAPH_RECALL_ENABLED),
            "K58: khối đồ thị L3 trên đường trả lời mặc định phải tắt"
        );

        let dir = std::env::temp_dir().join(format!("liva_k58_cfg_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let cfg = dir.join("liva-config.json");

        // 1. Không có tệp cấu hình và không có env -> mặc định tắt
        assert!(!load_l3_graph_recall_enabled_from(&cfg));
        assert!(!resolve_l3_graph_recall_enabled(None, &cfg));

        // 2. Bật qua /memory/l3GraphRecall (bool)
        std::fs::write(&cfg, r#"{"memory":{"l3GraphRecall":true}}"#).unwrap();
        assert!(load_l3_graph_recall_enabled_from(&cfg));
        assert!(resolve_l3_graph_recall_enabled(None, &cfg));

        // 3. Env ưu tiên cao hơn tệp cấu hình (tắt khi tệp đang bật)
        assert!(!resolve_l3_graph_recall_enabled(Some("0"), &cfg));
        assert!(!resolve_l3_graph_recall_enabled(Some("false"), &cfg));
        assert!(!resolve_l3_graph_recall_enabled(Some("off"), &cfg));

        // 4. Env không hợp lệ -> rơi về tệp cấu hình
        assert!(resolve_l3_graph_recall_enabled(Some("khong_hop_le"), &cfg));

        // 5. Tắt qua tệp cấu hình, bật đè qua env
        std::fs::write(&cfg, r#"{"memory":{"l3GraphRecall":false}}"#).unwrap();
        assert!(!load_l3_graph_recall_enabled_from(&cfg));
        assert!(resolve_l3_graph_recall_enabled(Some("1"), &cfg));
        assert!(resolve_l3_graph_recall_enabled(Some("true"), &cfg));
        assert!(resolve_l3_graph_recall_enabled(Some("ON"), &cfg));

        // 6. Hỗ trợ khoá snake_case /memory/l3_graph_recall và giá trị chuỗi
        std::fs::write(&cfg, r#"{"memory":{"l3_graph_recall":"yes"}}"#).unwrap();
        assert!(load_l3_graph_recall_enabled_from(&cfg));

        // 7. JSON lỗi hoặc giá trị sai kiểu -> rơi về mặc định tắt (fail-safe)
        std::fs::write(&cfg, r#"{"memory":{"l3GraphRecall":"invalid"}}"#).unwrap();
        assert!(!load_l3_graph_recall_enabled_from(&cfg));
        std::fs::write(&cfg, "{not json").unwrap();
        assert!(!load_l3_graph_recall_enabled_from(&cfg));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn k58_co_l3_tat_bo_khoi_do_thi_nhung_giu_rag_va_worker_l3_con_co_bat_chen_du_tri_thuc() {
        use super::{
            ConversationMemoryScope, DEFAULT_L3_GRAPH_RECALL_ENABLED, graph_context_block_scoped,
            recall_memory_from_db,
        };

        let pool = crate::db::DatabasePool::new_in_memory().expect("in-memory db");
        let crypto = crate::crypto::EncryptionEngine::new("k58-l3-flag-unit-key-32-bytes!!!");
        let scope = ConversationMemoryScope::new("local", "conv_k58_history").unwrap();
        let probe_scope = ConversationMemoryScope::new("local", "conv_k58_now").unwrap();
        let other_scope =
            ConversationMemoryScope::new_audience_scoped("telegram:42", "telegram_chat:-10058")
                .unwrap();

        let match_vec = unit_basis_vec(7);
        let unrelated_vec = unit_basis_vec(99);
        {
            let conn = pool.writer.get().expect("writer");
            crate::db::persist_conversation_event_vector(
                &conn,
                &crypto,
                "k58_turn_1",
                "User: Trâm làm việc tại Zeta Labs. Zeta Labs nằm ở Đà Lạt.\nAssistant: Đã ghi nhớ.",
                &match_vec,
                scope.storage_domain(),
                scope.storage_category(),
            )
            .expect("persist turn");
        }

        // Worker trích bộ ba L3 vẫn chạy bình thường và tạo cạnh trong DB + CSR.
        let batch = crate::memory_consolidation::consume_pending_once(&pool, &crypto, 25)
            .await
            .expect("consolidate L3");
        assert!(
            batch.l3_triples_extracted >= 2,
            "Worker trích bộ ba L3 phải tiếp tục hoạt động, nhận {}",
            batch.l3_triples_extracted
        );
        let raw_graph_block = graph_context_block_scoped(
            &pool.get_compiled_csr_graph(),
            "Trâm làm ở đâu?",
            &probe_scope,
        );
        assert!(
            raw_graph_block.contains("Trâm works_at Zeta Labs"),
            "Đồ thị CSR phải vẫn chứa bộ ba sau consolidation:\n{raw_graph_block}"
        );

        // Trạng thái 1 (MẶC ĐỊNH = TẮT): vẫn trả ký ức RAG, tuyệt đối KHÔNG chèn khối đồ thị L3.
        let default_recall = recall_memory_from_db(
            &pool,
            &crypto,
            "Trâm làm ở đâu?",
            &match_vec,
            &probe_scope,
            3,
            ConversationMemoryScope::DEFAULT_RAG_MIN_SIMILARITY,
            0,
            DEFAULT_L3_GRAPH_RECALL_ENABLED,
        )
        .expect("RAG vẫn phải trả về khi L3 tắt");
        assert!(
            default_recall.contains("Zeta Labs"),
            "Phải giữ nội dung RAG:\n{default_recall}"
        );
        assert!(
            !default_recall.contains("[HippoRAG Knowledge Graph]"),
            "Khi cờ mặc định tắt, không được chèn khối đồ thị L3:\n{default_recall}"
        );
        assert!(
            !default_recall.contains("- [Tri thức]"),
            "Khi cờ mặc định tắt, không được chèn dòng cạnh L3:\n{default_recall}"
        );

        // Khi RAG không có kết quả và cờ TẮT -> trả None (không rò khối L3 đơn lẻ).
        let off_no_rag = recall_memory_from_db(
            &pool,
            &crypto,
            "Trâm làm ở đâu?",
            &unrelated_vec,
            &probe_scope,
            3,
            ConversationMemoryScope::DEFAULT_RAG_MIN_SIMILARITY,
            0,
            false,
        );
        assert!(
            off_no_rag.is_none(),
            "Cờ L3 tắt + 0 RAG hit phải trả None, nhận: {off_no_rag:?}"
        );

        // Trạng thái 2 (BẬT): trả CẢ RAG lẫn khối [HippoRAG Knowledge Graph] đúng thứ tự (RAG trước, đồ thị sau).
        let enabled_recall = recall_memory_from_db(
            &pool,
            &crypto,
            "Trâm làm ở đâu?",
            &match_vec,
            &probe_scope,
            3,
            ConversationMemoryScope::DEFAULT_RAG_MIN_SIMILARITY,
            0,
            true,
        )
        .expect("Khi bật cờ phải trả cả RAG + L3");
        let rag_idx = enabled_recall.find("Zeta Labs").expect("thiếu RAG");
        let graph_idx = enabled_recall
            .find("[HippoRAG Knowledge Graph]")
            .expect("thiếu khối đồ thị khi cờ bật");
        assert!(
            rag_idx < graph_idx,
            "RAG phải đứng trước đồ thị:\n{enabled_recall}"
        );
        assert!(
            enabled_recall.contains("Trâm works_at Zeta Labs"),
            "{enabled_recall}"
        );
        assert!(
            enabled_recall.contains("Zeta Labs located_in Đà Lạt"),
            "{enabled_recall}"
        );

        // Khi RAG không có kết quả nhưng cờ BẬT -> vẫn trả khối L3 khớp phạm vi.
        let on_graph_only = recall_memory_from_db(
            &pool,
            &crypto,
            "Trâm làm ở đâu?",
            &unrelated_vec,
            &probe_scope,
            3,
            ConversationMemoryScope::DEFAULT_RAG_MIN_SIMILARITY,
            0,
            true,
        )
        .expect("Cờ L3 bật phải trả khối đồ thị ngay cả khi 0 RAG hit");
        assert!(
            on_graph_only.contains("[HippoRAG Knowledge Graph]"),
            "{on_graph_only}"
        );

        // Phạm vi khác (Telegram group) kể cả khi bật cờ vẫn bị K51 cô lập rỗng.
        let cross_scope = recall_memory_from_db(
            &pool,
            &crypto,
            "Trâm làm ở đâu?",
            &match_vec,
            &other_scope,
            3,
            ConversationMemoryScope::DEFAULT_RAG_MIN_SIMILARITY,
            0,
            true,
        );
        assert!(
            cross_scope.is_none(),
            "Cô lập phạm vi K51 vẫn phải giữ khi bật cờ L3: {cross_scope:?}"
        );
    }
}
