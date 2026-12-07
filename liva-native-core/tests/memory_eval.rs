//! K50 (`MEMORY-EVAL`): Bộ đo truy hồi bộ nhớ nhiều phiên tiếng Việt theo khuôn LongMemEval.
//!
//! Đánh giá **đúng đường runtime** (`db::persist_conversation_event_vector` +
//! `ConversationMemoryScope::recall_filter` + `db::search_hybrid_vectors`),
//! không dùng bảng giả hay truy vấn `LIKE` riêng:
//!
//! 1. `memory_eval_dataset_schema_and_runtime_filter_negative_control` — chạy trên CI
//!    không cần model ONNX: kiểm lược đồ `data/eval/memory_vi.json` (60 kịch bản / 5 nhóm),
//!    cô lập chéo chủ (`other_owner`), truy hồi đường thật bằng vector băm 384 chiều, và
//!    đối chứng âm (NC): làm hỏng `filter.domain` làm `recall@5` tụt về `0.0`.
//! 2. `memory_eval_live_e5_recall_latency_and_tokens` — đo mốc thật với model embedding `e5`
//!    (`LIVA_EMBEDDING_MODEL_DIR` hoặc `models/embedding`): `recall@1/3/5`, `hit@1/3/5` theo
//!    5 nhóm LongMemEval và tập con tên riêng/mã số, tỉ lệ cũ vượt mới ở nhóm cập nhật,
//!    phân vị `distance`/`similarity` cho K52, độ trễ `p50`/`p95` (`embed_passage`,
//!    `embed_query`, `search`, `embed+search`), kích thước khối ký ức mỗi lượt (ký tự,
//!    cắt trần `MAX_RECALLED_MEMORY_CHARS`, token e5 và token GGUF thật nếu đặt
//!    `LIVA_EVAL_TOKENIZER_GGUF`), cộng đối chứng âm trên model sống.

use liva_native_core::agent::graph::ConversationMemoryScope;
use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::db::{self, DatabasePool, MetadataFilter, VectorSearchResult};
use liva_native_core::llm::embedder::{EMBEDDING_DIM, EmbeddingEngine, resolve_model_dir};
use liva_native_core::llm::engine::LlamaRouterManager;
use liva_native_core::llm::prompt::chat_prompt::{
    MAX_RECALLED_MEMORY_CHARS, recalled_memory_block,
};
use llama_cpp_2::model::AddBos;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;
use tokenizers::Tokenizer;

const GROUPS: [&str; 5] = [
    "trich_thong_tin",
    "da_phien",
    "thoi_gian",
    "cap_nhat_thong_tin",
    "tu_choi_khong_biet",
];

const RUNTIME_DEFAULT_TOP_K: usize = 3;
const EVAL_TOP_K: usize = 5;

#[derive(Debug, Deserialize)]
struct EvalDataset {
    schema_version: u32,
    language: String,
    description: String,
    owner_id: String,
    turns: Vec<EvalTurn>,
    scenarios: Vec<EvalScenario>,
}

#[derive(Debug, Deserialize)]
struct EvalTurn {
    vec_id: String,
    session_id: String,
    date: String,
    created_at_ms: i64,
    user: String,
    assistant: String,
}

#[derive(Debug, Deserialize)]
struct EvalScenario {
    id: String,
    group: String,
    query: String,
    #[serde(default)]
    expected_vec_ids: Vec<String>,
    #[serde(default)]
    superseded_vec_ids: Vec<String>,
    #[serde(default)]
    has_code_or_proper_noun: bool,
}

#[derive(Default, Clone, Debug)]
struct GroupAccumulator {
    total: usize,
    answerable: usize,
    hit_at_1: usize,
    hit_at_3: usize,
    hit_at_5: usize,
    all_at_3: usize,
    all_at_5: usize,
    recall_at_1_sum: f64,
    recall_at_3_sum: f64,
    recall_at_5_sum: f64,
}

impl GroupAccumulator {
    fn recall_at(&self, k: usize) -> f64 {
        if self.answerable == 0 {
            return 0.0;
        }
        let sum = match k {
            1 => self.recall_at_1_sum,
            3 => self.recall_at_3_sum,
            5 => self.recall_at_5_sum,
            _ => 0.0,
        };
        sum / self.answerable as f64
    }

    fn hit_rate_at(&self, k: usize) -> f64 {
        if self.answerable == 0 {
            return 0.0;
        }
        let hits = match k {
            1 => self.hit_at_1,
            3 => self.hit_at_3,
            5 => self.hit_at_5,
            _ => 0,
        };
        hits as f64 / self.answerable as f64
    }
}

#[derive(Default, Debug)]
struct UpdateOrderingStats {
    total: usize,
    new_outranks_old: usize,
    old_outranks_new: usize,
    new_only_in_top5: usize,
    old_only_in_top5: usize,
    neither_in_top5: usize,
    both_in_top3: usize,
    both_in_top5: usize,
}

#[derive(Default, Debug)]
struct BlockSizeStats {
    raw_chars: Vec<f64>,
    block_chars: Vec<f64>,
    block_words: Vec<f64>,
    e5_tokens: Vec<f64>,
    gguf_tokens: Vec<f64>,
    truncated_count: usize,
}

#[derive(Debug)]
struct EvalReport {
    per_group: BTreeMap<String, GroupAccumulator>,
    overall: GroupAccumulator,
    code_subset: GroupAccumulator,
    update_stats: UpdateOrderingStats,
    foreign_leaks: usize,
    search_ms: Vec<f64>,
    embed_plus_search_ms: Vec<f64>,
    top1_hit_distances: Vec<f64>,
    top1_miss_distances: Vec<f64>,
    all_expected_top5_distances: Vec<f64>,
    all_noise_top3_answerable_distances: Vec<f64>,
    abstention_top1_distances: Vec<f64>,
    abstention_top3_distances: Vec<f64>,
    top1_hit_sims: Vec<f64>,
    top1_miss_sims: Vec<f64>,
    all_expected_top5_sims: Vec<f64>,
    all_noise_top3_answerable_sims: Vec<f64>,
    abstention_top1_sims: Vec<f64>,
    block_top3: BlockSizeStats,
    block_top5: BlockSizeStats,
    missed_queries: Vec<(String, String, Vec<String>, Vec<String>)>,
    partial_queries: Vec<(String, String, Vec<String>, Vec<String>)>,
}

fn dataset_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../data/eval/memory_vi.json")
}

fn load_dataset() -> EvalDataset {
    let path = dataset_path();
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("Không đọc được bộ dữ liệu {}: {e}", path.display()));
    serde_json::from_str(&raw)
        .unwrap_or_else(|e| panic!("JSON không hợp lệ tại {}: {e}", path.display()))
}

/// Đúng định dạng lưu của `memory_scope::persist_turn_scoped`.
fn format_runtime_turn(turn: &EvalTurn) -> String {
    format!(
        "Người dùng: {}\nLIVA: {}",
        turn.user.trim(),
        turn.assistant.trim()
    )
}

/// Đúng định dạng ghép các mục RAG của `memory_scope::recall_context_scoped`.
fn format_rag_text(hits: &[VectorSearchResult], limit: usize) -> String {
    hits.iter()
        .take(limit)
        .map(|hit| format!("- {}", hit.content.trim()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Độ tương đồng giải nén từ khoảng cách int8 khớp công thức trong `db::search_similar_vectors`.
fn distance_to_similarity(distance: f64) -> f64 {
    let dist_f32 = distance / 120.0;
    (1.0 - (dist_f32 * dist_f32) / 2.0).max(0.0)
}

/// Vector băm tất định 384 chiều (không cần model ONNX) dùng cho kiểm thử CI & đối chứng âm.
fn deterministic_hash_embed(text: &str) -> Vec<f32> {
    let mut vec = vec![0.0f32; EMBEDDING_DIM];
    let normalized = text.to_lowercase();

    // 1. Word tokens (trọng số cao hơn để bắt tên riêng và mã số như ORION-7)
    for token in normalized
        .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_')
        .filter(|t| !t.is_empty())
    {
        let h = fnv1a_64(token.as_bytes());
        let idx = (h as usize) % EMBEDDING_DIM;
        let sign = if (h >> 63) == 0 { 1.0 } else { -1.0 };
        vec[idx] += 2.0 * sign;
    }

    // 2. Character 3-grams giúp bắt trùng cụm tiếng Việt không phụ thuộc tách từ
    let chars: Vec<char> = normalized.chars().collect();
    if chars.len() >= 3 {
        for win in chars.windows(3) {
            let mut buf = [0u8; 16];
            let mut len = 0usize;
            for ch in win {
                let encoded = ch.encode_utf8(&mut buf[len..]);
                len += encoded.len();
            }
            let h = fnv1a_64(&buf[..len]);
            let idx = (h as usize) % EMBEDDING_DIM;
            let sign = if (h >> 63) == 0 { 1.0 } else { -1.0 };
            vec[idx] += 0.5 * sign;
        }
    }

    let norm: f32 = vec.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm > 1e-8 {
        for v in &mut vec {
            *v /= norm;
        }
    } else {
        vec[0] = 1.0;
    }
    vec
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn percentile(values: &[f64], p: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let idx = ((p / 100.0) * (sorted.len().saturating_sub(1)) as f64).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.iter().sum::<f64>() / values.len() as f64
}

struct TokenCounters<'a> {
    e5: Option<&'a Tokenizer>,
    gguf_manager: Option<&'a LlamaRouterManager>,
}

impl<'a> TokenCounters<'a> {
    fn count_e5(&self, text: &str) -> Option<usize> {
        self.e5
            .and_then(|tok| tok.encode(text, false).ok().map(|enc| enc.len()))
    }

    fn count_gguf(&self, text: &str) -> Option<usize> {
        self.gguf_manager.and_then(|mgr| {
            mgr.engine
                .as_ref()
                .and_then(|eng| eng.model.str_to_token(text, AddBos::Never).ok())
                .map(|toks| toks.len())
        })
    }
}

fn record_block_stats(
    stats: &mut BlockSizeStats,
    hits: &[VectorSearchResult],
    limit: usize,
    counters: &TokenCounters<'_>,
) {
    if hits.is_empty() {
        return;
    }
    let rag_text = format_rag_text(hits, limit);
    let raw_chars = rag_text.chars().count();
    if raw_chars > MAX_RECALLED_MEMORY_CHARS {
        stats.truncated_count += 1;
    }
    let block = recalled_memory_block(&rag_text);
    stats.raw_chars.push(raw_chars as f64);
    stats.block_chars.push(block.chars().count() as f64);
    stats
        .block_words
        .push(block.split_whitespace().count() as f64);
    if let Some(toks) = counters.count_e5(&block) {
        stats.e5_tokens.push(toks as f64);
    }
    if let Some(toks) = counters.count_gguf(&block) {
        stats.gguf_tokens.push(toks as f64);
    }
}

fn persist_dataset_turns<F>(
    conn: &rusqlite::Connection,
    crypto: &EncryptionEngine,
    dataset: &EvalDataset,
    mut embed_passage: F,
) -> Vec<f64>
where
    F: FnMut(&str) -> Vec<f32>,
{
    let mut passage_ms = Vec::with_capacity(dataset.turns.len());
    for turn in &dataset.turns {
        let scope = ConversationMemoryScope::new(&dataset.owner_id, &turn.session_id)
            .expect("Phạm vi chủ hợp lệ");
        let content = format_runtime_turn(turn);
        let t0 = Instant::now();
        let vector = embed_passage(&content);
        passage_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(vector.len(), EMBEDDING_DIM);
        db::persist_conversation_event_vector(
            conn,
            crypto,
            &turn.vec_id,
            &content,
            &vector,
            scope.storage_domain(),
            scope.storage_category(),
        )
        .expect("Lưu lượt hội thoại vào vec_idx thành công");
    }

    // Thêm 1 lượt của chủ khác chứa mã "ORION-7" để kiểm chứng không rò rỉ chéo chủ.
    let foreign_scope =
        ConversationMemoryScope::new("other_owner", "foreign_session").expect("Phạm vi chủ lạ");
    let foreign_content = "Người dùng: Tài liệu mật ORION-7 của chủ khác có mã khóa SECRET-999.\nLIVA: Đã lưu cho chủ khác.";
    let foreign_vec = embed_passage(foreign_content);
    db::persist_conversation_event_vector(
        conn,
        crypto,
        "foreign_s01_t01",
        foreign_content,
        &foreign_vec,
        foreign_scope.storage_domain(),
        foreign_scope.storage_category(),
    )
    .expect("Lưu lượt chủ lạ thành công");

    passage_ms
}

fn evaluate_scenarios(
    conn: &rusqlite::Connection,
    crypto: &EncryptionEngine,
    dataset: &EvalDataset,
    filter: &MetadataFilter,
    query_vectors: &HashMap<String, Vec<f32>>,
    query_embed_ms: &HashMap<String, f64>,
    counters: &TokenCounters<'_>,
) -> EvalReport {
    let mut per_group: BTreeMap<String, GroupAccumulator> = GROUPS
        .iter()
        .map(|g| ((*g).to_string(), GroupAccumulator::default()))
        .collect();
    let mut overall = GroupAccumulator::default();
    let mut code_subset = GroupAccumulator::default();
    let mut update_stats = UpdateOrderingStats::default();
    let mut foreign_leaks = 0usize;
    let mut search_ms = Vec::with_capacity(dataset.scenarios.len());
    let mut embed_plus_search_ms = Vec::with_capacity(dataset.scenarios.len());
    let mut top1_hit_distances = Vec::new();
    let mut top1_miss_distances = Vec::new();
    let mut all_expected_top5_distances = Vec::new();
    let mut all_noise_top3_answerable_distances = Vec::new();
    let mut abstention_top1_distances = Vec::new();
    let mut abstention_top3_distances = Vec::new();
    let mut top1_hit_sims = Vec::new();
    let mut top1_miss_sims = Vec::new();
    let mut all_expected_top5_sims = Vec::new();
    let mut all_noise_top3_answerable_sims = Vec::new();
    let mut abstention_top1_sims = Vec::new();
    let mut block_top3 = BlockSizeStats::default();
    let mut block_top5 = BlockSizeStats::default();
    let mut missed_queries = Vec::new();
    let mut partial_queries = Vec::new();

    for sc in &dataset.scenarios {
        let qvec = query_vectors
            .get(&sc.id)
            .unwrap_or_else(|| panic!("Thiếu vector truy vấn cho {}", sc.id));
        let t0 = Instant::now();
        let hits =
            db::search_hybrid_vectors(conn, crypto, &sc.query, qvec, EVAL_TOP_K, filter, 1.0, 1.0)
                .expect("search_hybrid_vectors phải thành công");
        let s_ms = t0.elapsed().as_secs_f64() * 1000.0;
        search_ms.push(s_ms);
        if let Some(&e_ms) = query_embed_ms.get(&sc.id) {
            embed_plus_search_ms.push(e_ms + s_ms);
        }

        for h in &hits {
            if h.vec_id.starts_with("foreign_") || h.domain == "memory_owner:other_owner" {
                foreign_leaks += 1;
            }
        }

        record_block_stats(&mut block_top3, &hits, RUNTIME_DEFAULT_TOP_K, counters);
        record_block_stats(&mut block_top5, &hits, EVAL_TOP_K, counters);

        let entry = per_group.entry(sc.group.clone()).or_default();
        entry.total += 1;
        overall.total += 1;

        let retrieved_ids: Vec<&str> = hits.iter().map(|h| h.vec_id.as_str()).collect();

        if sc.expected_vec_ids.is_empty() {
            if let Some(first) = hits.first() {
                abstention_top1_distances.push(first.distance);
                abstention_top1_sims.push(distance_to_similarity(first.distance));
            }
            for h in hits.iter().take(RUNTIME_DEFAULT_TOP_K) {
                abstention_top3_distances.push(h.distance);
            }
            continue;
        }

        let expected: HashSet<&str> = sc.expected_vec_ids.iter().map(String::as_str).collect();
        let expected_len = expected.len() as f64;

        let count_in = |k: usize| -> usize {
            retrieved_ids
                .iter()
                .take(k)
                .filter(|id| expected.contains(**id))
                .count()
        };

        let c1 = count_in(1);
        let c3 = count_in(3);
        let c5 = count_in(5);

        let r1 = c1 as f64 / expected_len;
        let r3 = c3 as f64 / expected_len;
        let r5 = c5 as f64 / expected_len;

        let update_acc = |acc: &mut GroupAccumulator| {
            acc.answerable += 1;
            if c1 > 0 {
                acc.hit_at_1 += 1;
            }
            if c3 > 0 {
                acc.hit_at_3 += 1;
            }
            if c5 > 0 {
                acc.hit_at_5 += 1;
            }
            if c3 == expected.len() {
                acc.all_at_3 += 1;
            }
            if c5 == expected.len() {
                acc.all_at_5 += 1;
            }
            acc.recall_at_1_sum += r1;
            acc.recall_at_3_sum += r3;
            acc.recall_at_5_sum += r5;
        };

        update_acc(entry);
        update_acc(&mut overall);
        if sc.has_code_or_proper_noun {
            code_subset.total += 1;
            update_acc(&mut code_subset);
        }

        if let Some(first) = hits.first() {
            let sim = distance_to_similarity(first.distance);
            if c1 > 0 {
                top1_hit_distances.push(first.distance);
                top1_hit_sims.push(sim);
            } else {
                top1_miss_distances.push(first.distance);
                top1_miss_sims.push(sim);
            }
        }

        for (idx, h) in hits.iter().enumerate() {
            let sim = distance_to_similarity(h.distance);
            if expected.contains(h.vec_id.as_str()) {
                all_expected_top5_distances.push(h.distance);
                all_expected_top5_sims.push(sim);
            } else if idx < RUNTIME_DEFAULT_TOP_K {
                all_noise_top3_answerable_distances.push(h.distance);
                all_noise_top3_answerable_sims.push(sim);
            }
        }

        if c5 == 0 {
            missed_queries.push((
                sc.id.clone(),
                sc.group.clone(),
                sc.expected_vec_ids.clone(),
                retrieved_ids.iter().map(|s| (*s).to_string()).collect(),
            ));
        } else if c5 < expected.len() {
            partial_queries.push((
                sc.id.clone(),
                sc.group.clone(),
                sc.expected_vec_ids.clone(),
                retrieved_ids.iter().map(|s| (*s).to_string()).collect(),
            ));
        }

        if sc.group == "cap_nhat_thong_tin" && !sc.superseded_vec_ids.is_empty() {
            update_stats.total += 1;
            let new_rank = retrieved_ids.iter().position(|id| expected.contains(*id));
            let old_set: HashSet<&str> = sc.superseded_vec_ids.iter().map(String::as_str).collect();
            let old_rank = retrieved_ids.iter().position(|id| old_set.contains(*id));

            match (new_rank, old_rank) {
                (Some(nr), Some(or)) => {
                    update_stats.both_in_top5 += 1;
                    if nr < 3 && or < 3 {
                        update_stats.both_in_top3 += 1;
                    }
                    if nr < or {
                        update_stats.new_outranks_old += 1;
                    } else {
                        update_stats.old_outranks_new += 1;
                    }
                }
                (Some(_), None) => {
                    update_stats.new_only_in_top5 += 1;
                }
                (None, Some(_)) => {
                    update_stats.old_only_in_top5 += 1;
                }
                (None, None) => {
                    update_stats.neither_in_top5 += 1;
                }
            }
        }
    }

    EvalReport {
        per_group,
        overall,
        code_subset,
        update_stats,
        foreign_leaks,
        search_ms,
        embed_plus_search_ms,
        top1_hit_distances,
        top1_miss_distances,
        all_expected_top5_distances,
        all_noise_top3_answerable_distances,
        abstention_top1_distances,
        abstention_top3_distances,
        top1_hit_sims,
        top1_miss_sims,
        all_expected_top5_sims,
        all_noise_top3_answerable_sims,
        abstention_top1_sims,
        block_top3,
        block_top5,
        missed_queries,
        partial_queries,
    }
}

fn print_report(
    title: &str,
    dataset: &EvalDataset,
    report: &EvalReport,
    passage_ms: &[f64],
    query_ms: &[f64],
    gguf_label: Option<&str>,
) {
    println!("\n==================== {title} ====================");
    println!(
        "Bộ dữ liệu: {} lượt / {} phiên / {} kịch bản (trả lời được: {}, từ chối: {})",
        dataset.turns.len(),
        dataset
            .turns
            .iter()
            .map(|t| t.session_id.as_str())
            .collect::<HashSet<_>>()
            .len(),
        dataset.scenarios.len(),
        report.overall.answerable,
        report.overall.total - report.overall.answerable
    );
    println!("Rò rỉ chéo chủ (other_owner): {}", report.foreign_leaks);

    println!("\n### 1. Recall@1 / Recall@3 / Recall@5 theo nhóm LongMemEval");
    println!(
        "| Nhóm | Số câu | Recall@1 | Recall@3 | Recall@5 | Hit@1 | Hit@3 | Hit@5 | Đủ hết@3 | Đủ hết@5 |"
    );
    println!("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
    for g in GROUPS {
        if let Some(acc) = report.per_group.get(g) {
            if acc.answerable == 0 {
                println!(
                    "| `{g}` | {} (từ chối) | — | — | — | — | — | — | — | — |",
                    acc.total
                );
            } else {
                println!(
                    "| `{g}` | {} | {:.1}% | {:.1}% | {:.1}% | {:.1}% | {:.1}% | {:.1}% | {}/{} | {}/{} |",
                    acc.answerable,
                    acc.recall_at(1) * 100.0,
                    acc.recall_at(3) * 100.0,
                    acc.recall_at(5) * 100.0,
                    acc.hit_rate_at(1) * 100.0,
                    acc.hit_rate_at(3) * 100.0,
                    acc.hit_rate_at(5) * 100.0,
                    acc.all_at_3,
                    acc.answerable,
                    acc.all_at_5,
                    acc.answerable
                );
            }
        }
    }
    println!(
        "| **Tổng (4 nhóm có đáp án)** | **{}** | **{:.1}%** | **{:.1}%** | **{:.1}%** | **{:.1}%** | **{:.1}%** | **{:.1}%** | **{}/{}** | **{}/{}** |",
        report.overall.answerable,
        report.overall.recall_at(1) * 100.0,
        report.overall.recall_at(3) * 100.0,
        report.overall.recall_at(5) * 100.0,
        report.overall.hit_rate_at(1) * 100.0,
        report.overall.hit_rate_at(3) * 100.0,
        report.overall.hit_rate_at(5) * 100.0,
        report.overall.all_at_3,
        report.overall.answerable,
        report.overall.all_at_5,
        report.overall.answerable
    );
    println!(
        "| Tập con có tên riêng / mã số | {} | {:.1}% | {:.1}% | {:.1}% | {:.1}% | {:.1}% | {:.1}% | {}/{} | {}/{} |",
        report.code_subset.answerable,
        report.code_subset.recall_at(1) * 100.0,
        report.code_subset.recall_at(3) * 100.0,
        report.code_subset.recall_at(5) * 100.0,
        report.code_subset.hit_rate_at(1) * 100.0,
        report.code_subset.hit_rate_at(3) * 100.0,
        report.code_subset.hit_rate_at(5) * 100.0,
        report.code_subset.all_at_3,
        report.code_subset.answerable,
        report.code_subset.all_at_5,
        report.code_subset.answerable
    );

    let u = &report.update_stats;
    println!(
        "\n### 2. Thứ tự bản mới vs bản cũ (`cap_nhat_thong_tin`, n={})",
        u.total
    );
    println!(
        "- Mới đứng trên cũ (cả 2 trong top-5): {}/{} | Chỉ bản mới trong top-5: {}/{}",
        u.new_outranks_old, u.total, u.new_only_in_top5, u.total
    );
    println!(
        "- **Bản cũ đứng trên bản mới** (cả 2 trong top-5): {}/{} | Chỉ bản cũ trong top-5: {}/{} | Không thấy cả hai: {}/{}",
        u.old_outranks_new, u.total, u.old_only_in_top5, u.total, u.neither_in_top5, u.total
    );
    println!(
        "- Cả hai cùng lọt top-3: {}/{} | Cả hai cùng lọt top-5: {}/{}",
        u.both_in_top3, u.total, u.both_in_top5, u.total
    );

    println!("\n### 3. Phân vị `distance` & `similarity` (mốc đặt ngưỡng cho K52)");
    println!(
        "| Nhóm kết quả | n | dist min | dist p25 | dist p50 | dist p75 | dist p90 | dist max | sim p50 | sim p10 |"
    );
    println!("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
    let print_dist_row = |label: &str, dists: &[f64], sims: &[f64]| {
        if dists.is_empty() {
            println!("| {label} | 0 | — | — | — | — | — | — | — | — |");
            return;
        }
        println!(
            "| {label} | {} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {:.4} | {:.4} |",
            dists.len(),
            percentile(dists, 0.0),
            percentile(dists, 25.0),
            percentile(dists, 50.0),
            percentile(dists, 75.0),
            percentile(dists, 90.0),
            percentile(dists, 100.0),
            percentile(sims, 50.0),
            percentile(sims, 10.0)
        );
    };
    print_dist_row(
        "Top-1 TRÚNG (có đáp án)",
        &report.top1_hit_distances,
        &report.top1_hit_sims,
    );
    print_dist_row(
        "Top-1 TRƯỢT (có đáp án)",
        &report.top1_miss_distances,
        &report.top1_miss_sims,
    );
    print_dist_row(
        "Mọi ký ức ĐÚNG trong top-5 (có đáp án)",
        &report.all_expected_top5_distances,
        &report.all_expected_top5_sims,
    );
    print_dist_row(
        "Mọi ký ức NHIỄU trong top-3 (có đáp án)",
        &report.all_noise_top3_answerable_distances,
        &report.all_noise_top3_answerable_sims,
    );
    print_dist_row(
        "Top-1 TỪ CHỐI (không có ký ức đúng)",
        &report.abstention_top1_distances,
        &report.abstention_top1_sims,
    );
    if !report.abstention_top3_distances.is_empty() {
        let ab3_sims: Vec<f64> = report
            .abstention_top3_distances
            .iter()
            .map(|&d| distance_to_similarity(d))
            .collect();
        print_dist_row(
            "Top-3 TỪ CHỐI (mọi ký ức bị chèn thừa)",
            &report.abstention_top3_distances,
            &ab3_sims,
        );
    }

    println!("\n### 4. Độ trễ (ms)");
    println!("| Công đoạn | n | p50 (ms) | p95 (ms) | trung bình (ms) | max (ms) |");
    println!("|---|---:|---:|---:|---:|---:|");
    let print_lat = |label: &str, vals: &[f64]| {
        println!(
            "| {label} | {} | {:.3} | {:.3} | {:.3} | {:.3} |",
            vals.len(),
            percentile(vals, 50.0),
            percentile(vals, 95.0),
            mean(vals),
            percentile(vals, 100.0)
        );
    };
    print_lat("embed_passage (lập chỉ mục)", passage_ms);
    print_lat("embed_query (mỗi truy vấn)", query_ms);
    print_lat("search_hybrid_vectors (top_k=5)", &report.search_ms);
    print_lat(
        "embed_query + search_hybrid_vectors",
        &report.embed_plus_search_ms,
    );

    println!(
        "\n### 5. Kích thước khối ký ức mỗi lượt (trần `MAX_RECALLED_MEMORY_CHARS` = {MAX_RECALLED_MEMORY_CHARS})"
    );
    let print_block = |label: &str, b: &BlockSizeStats| {
        println!(
            "- **{label}** (n={}, bị cắt trần >{MAX_RECALLED_MEMORY_CHARS} ký tự: {}/{}):",
            b.block_chars.len(),
            b.truncated_count,
            b.block_chars.len()
        );
        println!(
            "  - Ký tự RAG thô: p50={:.0}, p95={:.0}, max={:.0}, tb={:.1}",
            percentile(&b.raw_chars, 50.0),
            percentile(&b.raw_chars, 95.0),
            percentile(&b.raw_chars, 100.0),
            mean(&b.raw_chars)
        );
        println!(
            "  - Ký tự `recalled_memory_block`: p50={:.0}, p95={:.0}, max={:.0}, tb={:.1} | Số từ: p50={:.0}, p95={:.0}",
            percentile(&b.block_chars, 50.0),
            percentile(&b.block_chars, 95.0),
            percentile(&b.block_chars, 100.0),
            mean(&b.block_chars),
            percentile(&b.block_words, 50.0),
            percentile(&b.block_words, 95.0)
        );
        if !b.e5_tokens.is_empty() {
            println!(
                "  - Token tokenizer `e5`: p50={:.0}, p95={:.0}, max={:.0}, tb={:.1}",
                percentile(&b.e5_tokens, 50.0),
                percentile(&b.e5_tokens, 95.0),
                percentile(&b.e5_tokens, 100.0),
                mean(&b.e5_tokens)
            );
        }
        if !b.gguf_tokens.is_empty() {
            println!(
                "  - Token GGUF thật ({}): p50={:.0}, p95={:.0}, max={:.0}, tb={:.1}",
                gguf_label.unwrap_or("GGUF"),
                percentile(&b.gguf_tokens, 50.0),
                percentile(&b.gguf_tokens, 95.0),
                percentile(&b.gguf_tokens, 100.0),
                mean(&b.gguf_tokens)
            );
        }
    };
    print_block("Runtime mặc định `top_k = 3`", &report.block_top3);
    print_block("Thử nghiệm `top_k = 5`", &report.block_top5);

    if !report.missed_queries.is_empty() {
        println!(
            "\n### 6. Các kịch bản trượt hẳn top-5 ({} câu)",
            report.missed_queries.len()
        );
        for (id, grp, exp, got) in &report.missed_queries {
            println!("- `{id}` ({grp}): kỳ vọng `{exp:?}` | nhận được `{got:?}`");
        }
    }
    if !report.partial_queries.is_empty() {
        println!(
            "\n### 6b. Các kịch bản chỉ tìm thấy một phần đáp án trong top-5 ({} câu)",
            report.partial_queries.len()
        );
        for (id, grp, exp, got) in &report.partial_queries {
            println!("- `{id}` ({grp}): kỳ vọng `{exp:?}` | nhận được `{got:?}`");
        }
    }
}

/// Kiểm thử luôn chạy trên CI (không cần model ONNX):
/// 1. Xác nhận lược đồ & toàn vẹn `data/eval/memory_vi.json`.
/// 2. Chạy đúng đường runtime (`persist_conversation_event_vector` + `recall_filter` +
///    `search_hybrid_vectors`) với vector băm 384 chiều, xác nhận không rò rỉ chéo chủ.
/// 3. Đối chứng âm (NC): làm hỏng `filter.domain` làm `recall@5` tụt về `0.0`.
#[test]
fn memory_eval_dataset_schema_and_runtime_filter_negative_control() {
    let dataset = load_dataset();

    assert_eq!(dataset.schema_version, 1);
    assert_eq!(dataset.language, "vi-VN");
    assert!(!dataset.description.trim().is_empty());
    assert_eq!(dataset.owner_id, "local");
    assert!(
        dataset.turns.len() >= 50,
        "Bộ dữ liệu phải có ít nhất 50 lượt hội thoại"
    );
    assert!(
        (50..=100).contains(&dataset.scenarios.len()),
        "Số kịch bản phải nằm trong [50, 100], thực tế {}",
        dataset.scenarios.len()
    );

    let mut turn_ids = HashSet::new();
    let mut sessions = HashSet::new();
    for t in &dataset.turns {
        assert!(
            turn_ids.insert(t.vec_id.as_str()),
            "Trùng vec_id: {}",
            t.vec_id
        );
        assert!(!t.session_id.trim().is_empty());
        assert!(!t.date.trim().is_empty());
        assert!(t.created_at_ms > 0);
        assert!(!t.user.trim().is_empty());
        assert!(!t.assistant.trim().is_empty());
        sessions.insert(t.session_id.as_str());
    }
    assert!(
        sessions.len() >= 10,
        "Phải có nhiều phiên (>=10), thực tế {}",
        sessions.len()
    );

    let mut group_counts: HashMap<&str, usize> = HashMap::new();
    let mut code_count = 0usize;
    let mut has_orion_7 = false;
    for sc in &dataset.scenarios {
        assert!(
            GROUPS.contains(&sc.group.as_str()),
            "Nhóm không hợp lệ: {}",
            sc.group
        );
        *group_counts.entry(sc.group.as_str()).or_insert(0) += 1;
        if sc.has_code_or_proper_noun {
            code_count += 1;
        }
        if sc.query.contains("ORION-7") {
            has_orion_7 = true;
        }
        for vid in &sc.expected_vec_ids {
            assert!(
                turn_ids.contains(vid.as_str()),
                "Kịch bản {} trỏ tới expected vec_id không tồn tại: {}",
                sc.id,
                vid
            );
        }
        for vid in &sc.superseded_vec_ids {
            assert!(
                turn_ids.contains(vid.as_str()),
                "Kịch bản {} trỏ tới superseded vec_id không tồn tại: {}",
                sc.id,
                vid
            );
        }
        if sc.group == "tu_choi_khong_biet" {
            assert!(
                sc.expected_vec_ids.is_empty(),
                "Nhóm từ chối {} không được có expected_vec_ids",
                sc.id
            );
        } else {
            assert!(
                !sc.expected_vec_ids.is_empty(),
                "Kịch bản {} thiếu expected_vec_ids",
                sc.id
            );
        }
        if sc.group == "cap_nhat_thong_tin" {
            assert!(
                !sc.superseded_vec_ids.is_empty(),
                "Kịch bản cập nhật {} thiếu superseded_vec_ids",
                sc.id
            );
        }
    }

    for g in GROUPS {
        let count = group_counts.get(g).copied().unwrap_or(0);
        assert!(
            count >= 10,
            "Nhóm `{g}` phải có ít nhất 10 kịch bản, thực tế {count}"
        );
    }
    assert!(
        code_count >= 10,
        "Phải có ít nhất 10 kịch bản tên riêng/mã số"
    );
    assert!(has_orion_7, "Phải có kịch bản chứa mã ORION-7");

    let pool = DatabasePool::new_in_memory().expect("SQLite in-memory pool");
    let conn = pool.writer.get().expect("writer conn");
    let crypto = EncryptionEngine::new("k50-memory-eval-deterministic-key");

    let passage_ms = persist_dataset_turns(&conn, &crypto, &dataset, deterministic_hash_embed);

    let mut query_vectors = HashMap::with_capacity(dataset.scenarios.len());
    let mut query_embed_ms = HashMap::with_capacity(dataset.scenarios.len());
    for sc in &dataset.scenarios {
        let t0 = Instant::now();
        let qvec = deterministic_hash_embed(&sc.query);
        query_embed_ms.insert(sc.id.clone(), t0.elapsed().as_secs_f64() * 1000.0);
        query_vectors.insert(sc.id.clone(), qvec);
    }

    let scope = ConversationMemoryScope::new(&dataset.owner_id, "eval_probe")
        .expect("Phạm vi truy vấn hợp lệ");
    let clean_filter = scope.recall_filter();
    let counters = TokenCounters {
        e5: None,
        gguf_manager: None,
    };

    let clean_report = evaluate_scenarios(
        &conn,
        &crypto,
        &dataset,
        &clean_filter,
        &query_vectors,
        &query_embed_ms,
        &counters,
    );

    let q_ms_vec: Vec<f64> = query_embed_ms.values().copied().collect();
    print_report(
        "K50 CI SANITY (vector băm 384 chiều — không cần model)",
        &dataset,
        &clean_report,
        &passage_ms,
        &q_ms_vec,
        None,
    );

    assert_eq!(
        clean_report.foreign_leaks, 0,
        "recall_filter không được để lọt ký ức của other_owner"
    );
    assert!(
        clean_report.overall.recall_at(5) >= 0.50,
        "Recall@5 với filter sạch phải >= 50% (thực tế {:.1}%)",
        clean_report.overall.recall_at(5) * 100.0
    );

    // Đối chứng âm (NC): làm hỏng filter.domain -> recall@5 phải tụt về 0.0
    let mut broken_filter = clean_filter.clone();
    broken_filter.domain = Some("memory_owner:corrupted_domain_nc".to_string());
    let broken_report = evaluate_scenarios(
        &conn,
        &crypto,
        &dataset,
        &broken_filter,
        &query_vectors,
        &query_embed_ms,
        &counters,
    );
    println!(
        "\n[NC] Đổi filter.domain -> {:?}: recall@5 tụt từ {:.1}% xuống {:.1}%",
        broken_filter.domain,
        clean_report.overall.recall_at(5) * 100.0,
        broken_report.overall.recall_at(5) * 100.0
    );
    assert_eq!(
        broken_report.overall.recall_at(5),
        0.0,
        "Đối chứng âm: đổi sai domain phải làm recall@5 tụt về 0.0"
    );
    assert!(broken_report.overall.recall_at(5) < clean_report.overall.recall_at(5));
}

/// Đo mốc thật với model embedding `e5` (`intfloat/multilingual-e5-small`).
///
/// Tự bỏ qua gọn gàng trên CI không có model ONNX (trừ khi đặt `LIVA_MEMORY_EVAL_REQUIRE_LIVE=1`).
/// Đặt thêm `LIVA_EVAL_TOKENIZER_GGUF=<duong_dan.gguf>` để đếm số token chính xác bằng từ vựng
/// model chat GGUF (`vocab_only`, `AddBos::Never`).
#[test]
fn memory_eval_live_e5_recall_latency_and_tokens() {
    let model_dir = resolve_model_dir();
    let onnx_path = model_dir.join("model.onnx");
    let tok_path = model_dir.join("tokenizer.json");
    let require_live = std::env::var("LIVA_MEMORY_EVAL_REQUIRE_LIVE")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    if !onnx_path.is_file() || !tok_path.is_file() {
        let msg = format!(
            "Chưa thấy model embedding e5 tại {:?} (cần model.onnx và tokenizer.json). \
             Đặt LIVA_EMBEDDING_MODEL_DIR để chạy mốc thật.",
            model_dir
        );
        if require_live {
            panic!("LIVA_MEMORY_EVAL_REQUIRE_LIVE=1 nhưng {msg}");
        }
        println!("[SKIP] {msg}");
        return;
    }

    let dataset = load_dataset();

    let t_load = Instant::now();
    let embedder = EmbeddingEngine::load(&model_dir).expect("Nạp EmbeddingEngine thất bại");
    let load_ms = t_load.elapsed().as_secs_f64() * 1000.0;

    // Warm-up 1 lượt để không trộn chi phí khởi tạo ONNX lần đầu vào p95.
    let t_warm = Instant::now();
    let _ = embedder
        .embed_query("khởi động mô hình nhúng tiếng Việt")
        .expect("warm-up embed_query");
    let warm_ms = t_warm.elapsed().as_secs_f64() * 1000.0;
    println!(
        "\n[K50 LIVE] Đã nạp e5 từ {:?} (load={load_ms:.1} ms, warm_up={warm_ms:.1} ms)",
        model_dir
    );

    let e5_tokenizer = Tokenizer::from_file(&tok_path).ok();

    let gguf_path = std::env::var("LIVA_EVAL_TOKENIZER_GGUF")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_file());
    let gguf_label = gguf_path.as_ref().and_then(|p| {
        p.file_stem()
            .and_then(|s| s.to_str())
            .map(ToString::to_string)
    });
    let gguf_manager = gguf_path.as_ref().and_then(|p| {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        rt.block_on(async {
            let mut mgr = LlamaRouterManager::new(128, 0).ok()?;
            mgr.swap_model(p, Some(128), Some(0), Some(true))
                .await
                .ok()?;
            Some(mgr)
        })
    });
    if let Some(ref p) = gguf_path {
        println!(
            "[K50 LIVE] Tokenizer GGUF vocab_only: {} -> {}",
            p.display(),
            if gguf_manager.is_some() {
                "OK"
            } else {
                "LỖI NẠP"
            }
        );
    }

    let pool = DatabasePool::new_in_memory().expect("SQLite in-memory pool");
    let conn = pool.writer.get().expect("writer conn");
    let crypto = EncryptionEngine::new("k50-memory-eval-live-e5-key-32b!");

    let passage_ms = persist_dataset_turns(&conn, &crypto, &dataset, |text| {
        embedder
            .embed_passage(text)
            .expect("embed_passage phải thành công")
    });

    let mut query_vectors = HashMap::with_capacity(dataset.scenarios.len());
    let mut query_embed_ms = HashMap::with_capacity(dataset.scenarios.len());
    let mut query_ms_ordered = Vec::with_capacity(dataset.scenarios.len());
    for sc in &dataset.scenarios {
        let t0 = Instant::now();
        let qvec = embedder
            .embed_query(&sc.query)
            .expect("embed_query phải thành công");
        let elapsed = t0.elapsed().as_secs_f64() * 1000.0;
        query_embed_ms.insert(sc.id.clone(), elapsed);
        query_ms_ordered.push(elapsed);
        query_vectors.insert(sc.id.clone(), qvec);
    }

    let scope = ConversationMemoryScope::new(&dataset.owner_id, "eval_probe")
        .expect("Phạm vi truy vấn hợp lệ");
    let clean_filter = scope.recall_filter();
    let counters = TokenCounters {
        e5: e5_tokenizer.as_ref(),
        gguf_manager: gguf_manager.as_ref(),
    };

    let report = evaluate_scenarios(
        &conn,
        &crypto,
        &dataset,
        &clean_filter,
        &query_vectors,
        &query_embed_ms,
        &counters,
    );

    print_report(
        "K50 LIVE BASELINE (intfloat/multilingual-e5-small + vec_idx + recall_filter)",
        &dataset,
        &report,
        &passage_ms,
        &query_ms_ordered,
        gguf_label.as_deref(),
    );

    assert_eq!(
        report.foreign_leaks, 0,
        "recall_filter không được để lọt ký ức của other_owner trên model sống"
    );
    assert!(
        report.overall.recall_at(5) >= 0.50,
        "Recall@5 trên model e5 thật phải >= 50% (thực tế {:.1}%)",
        report.overall.recall_at(5) * 100.0
    );

    // Đối chứng âm (NC) trên model e5 sống: làm hỏng domain -> recall@5 tụt về 0.0
    let mut broken_filter = clean_filter.clone();
    broken_filter.domain = Some("memory_owner:corrupted_live_nc".to_string());
    let broken_report = evaluate_scenarios(
        &conn,
        &crypto,
        &dataset,
        &broken_filter,
        &query_vectors,
        &query_embed_ms,
        &counters,
    );
    println!(
        "\n[NC LIVE] Đổi filter.domain -> {:?}: recall@5 tụt từ {:.1}% xuống {:.1}%",
        broken_filter.domain,
        report.overall.recall_at(5) * 100.0,
        broken_report.overall.recall_at(5) * 100.0
    );
    assert_eq!(
        broken_report.overall.recall_at(5),
        0.0,
        "Đối chứng âm live: đổi sai domain phải làm recall@5 tụt về 0.0"
    );
    assert!(broken_report.overall.recall_at(5) < report.overall.recall_at(5));
}

#[derive(Debug, Default)]
struct K52GateMetrics {
    recall_at_1: f64,
    recall_at_3: f64,
    recall_at_5: f64,
    hit_at_3: f64,
    precision_all_at_3: f64,
    precision_ans_at_3: f64,
    returned_total_at_3: usize,
    relevant_total_at_3: usize,
    abstention_clean: usize,
    abstention_total: usize,
    abstention_leaked_hits: usize,
    avg_hits_per_turn: f64,
    gguf_tokens_all_turns: Vec<f64>,
    gguf_tokens_nonempty_turns: Vec<f64>,
    block_chars_all_turns: Vec<f64>,
    e5_tokens_all_turns: Vec<f64>,
}

#[allow(clippy::too_many_arguments)]
fn evaluate_k52_setting(
    conn: &rusqlite::Connection,
    crypto: &EncryptionEngine,
    dataset: &EvalDataset,
    scope: &ConversationMemoryScope,
    query_vectors: &HashMap<String, Vec<f32>>,
    counters: &TokenCounters<'_>,
    min_similarity: f64,
    exclude_recent_turns: usize,
    with_date_prefix: bool,
) -> K52GateMetrics {
    let mut m = K52GateMetrics::default();
    let mut answerable = 0usize;
    let mut r1_sum = 0.0;
    let mut r3_sum = 0.0;
    let mut r5_sum = 0.0;
    let mut hit3_cnt = 0usize;
    let mut ans_returned_3 = 0usize;
    let mut ans_relevant_3 = 0usize;

    for sc in &dataset.scenarios {
        let qvec = query_vectors
            .get(&sc.id)
            .unwrap_or_else(|| panic!("Thiếu vector truy vấn cho {}", sc.id));
        let hits5 = scope
            .search_recalled_hits(
                conn,
                crypto,
                &sc.query,
                qvec,
                EVAL_TOP_K,
                min_similarity,
                exclude_recent_turns,
            )
            .expect("search_recalled_hits phải thành công");
        let hits3: Vec<VectorSearchResult> =
            hits5.iter().take(RUNTIME_DEFAULT_TOP_K).cloned().collect();

        // Đo kích thước khối ký ức ở runtime mặc định top_k = 3 (0 token nếu rỗng -> không chèn block)
        if hits3.is_empty() {
            m.block_chars_all_turns.push(0.0);
            if counters.e5.is_some() {
                m.e5_tokens_all_turns.push(0.0);
            }
            if counters.gguf_manager.is_some() {
                m.gguf_tokens_all_turns.push(0.0);
            }
        } else {
            let rag_text = if with_date_prefix {
                ConversationMemoryScope::format_recalled_hits(&hits3)
            } else {
                format_rag_text(&hits3, RUNTIME_DEFAULT_TOP_K)
            };
            let block = recalled_memory_block(&rag_text);
            m.block_chars_all_turns.push(block.chars().count() as f64);
            if let Some(toks) = counters.count_e5(&block) {
                m.e5_tokens_all_turns.push(toks as f64);
            }
            if let Some(toks) = counters.count_gguf(&block) {
                let f = toks as f64;
                m.gguf_tokens_all_turns.push(f);
                m.gguf_tokens_nonempty_turns.push(f);
            }
        }

        m.returned_total_at_3 += hits3.len();

        if sc.expected_vec_ids.is_empty() {
            m.abstention_total += 1;
            if hits3.is_empty() {
                m.abstention_clean += 1;
            } else {
                m.abstention_leaked_hits += hits3.len();
            }
            continue;
        }

        answerable += 1;
        let expected: HashSet<&str> = sc.expected_vec_ids.iter().map(String::as_str).collect();
        let exp_len = expected.len() as f64;
        let ids5: Vec<&str> = hits5.iter().map(|h| h.vec_id.as_str()).collect();
        let c1 = ids5
            .iter()
            .take(1)
            .filter(|id| expected.contains(**id))
            .count();
        let c3 = ids5
            .iter()
            .take(3)
            .filter(|id| expected.contains(**id))
            .count();
        let c5 = ids5
            .iter()
            .take(5)
            .filter(|id| expected.contains(**id))
            .count();

        r1_sum += c1 as f64 / exp_len;
        r3_sum += c3 as f64 / exp_len;
        r5_sum += c5 as f64 / exp_len;
        if c3 > 0 {
            hit3_cnt += 1;
        }
        ans_returned_3 += hits3.len();
        ans_relevant_3 += c3;
        m.relevant_total_at_3 += c3;
    }

    if answerable > 0 {
        m.recall_at_1 = r1_sum / answerable as f64;
        m.recall_at_3 = r3_sum / answerable as f64;
        m.recall_at_5 = r5_sum / answerable as f64;
        m.hit_at_3 = hit3_cnt as f64 / answerable as f64;
    }
    m.precision_all_at_3 = if m.returned_total_at_3 > 0 {
        m.relevant_total_at_3 as f64 / m.returned_total_at_3 as f64
    } else {
        0.0
    };
    m.precision_ans_at_3 = if ans_returned_3 > 0 {
        ans_relevant_3 as f64 / ans_returned_3 as f64
    } else {
        0.0
    };
    m.avg_hits_per_turn = m.returned_total_at_3 as f64 / dataset.scenarios.len().max(1) as f64;
    m
}

/// Kiểm thử K52 luôn chạy trên CI (không cần model ONNX):
/// 1. Xác nhận `db::vector_distance_to_similarity` khớp công thức chuẩn.
/// 2. Đo xác nhận hiện tượng lặp lượt gần nhất cùng hội thoại khi chưa loại (`exclude=0`),
///    và kiểm chứng `exclude_recent_turns=5` loại sạch lượt đang nằm trong cửa sổ ngắn hạn.
/// 3. Xác nhận `format_recalled_hits` in đúng tiền tố `[YYYY-MM-DD]` khớp `turn.date`.
/// 4. Đối chứng âm (NC): khi đặt `min_similarity = 0.0` (gỡ cổng), truy vấn lạc đề vẫn kéo
///    nhiễu vào prompt; khi bật `DEFAULT_RAG_MIN_SIMILARITY`, nhiễu bị chặn sạch.
#[test]
fn k52_relevance_gate_offline_dedup_date_and_nc() {
    let dataset = load_dataset();
    assert!(
        (db::vector_distance_to_similarity(68.05) - distance_to_similarity(68.05)).abs() < 1e-12
    );
    assert_eq!(db::vector_distance_to_similarity(999.0), 0.0);
    assert_eq!(db::vector_distance_to_similarity(f64::NAN), 0.0);

    let pool = DatabasePool::new_in_memory().expect("SQLite in-memory pool");
    let conn = pool.writer.get().expect("writer conn");
    let crypto = EncryptionEngine::new("k52-offline-eval-key-32-bytes!!!");

    let _ = persist_dataset_turns(&conn, &crypto, &dataset, deterministic_hash_embed);

    // Gán mốc thời gian lịch sử thật từ memory_vi.json để kiểm định in ngày [YYYY-MM-DD]
    let mut turn_date_by_id: HashMap<&str, &str> = HashMap::new();
    let mut turn_session_by_id: HashMap<&str, &str> = HashMap::new();
    for t in &dataset.turns {
        turn_date_by_id.insert(t.vec_id.as_str(), t.date.as_str());
        turn_session_by_id.insert(t.vec_id.as_str(), t.session_id.as_str());
        conn.execute(
            "UPDATE vectors_meta SET created_at = ?1 WHERE vec_id = ?2",
            rusqlite::params![t.created_at_ms, &t.vec_id],
        )
        .expect("cập nhật created_at lịch sử");
    }

    // Kiểm chứng hiện tượng lặp trong cùng hội thoại trên toàn bộ 48 kịch bản có đáp án
    let mut self_dup_before = 0usize;
    let mut self_dup_after = 0usize;
    let mut checked_same_session = 0usize;
    let mut verified_dated_hits = 0usize;

    for sc in &dataset.scenarios {
        let Some(first_exp) = sc.expected_vec_ids.first() else {
            continue;
        };
        let session_id = turn_session_by_id[first_exp.as_str()];
        let same_session_scope =
            ConversationMemoryScope::new(&dataset.owner_id, session_id).expect("scope hợp lệ");
        let recent_in_session: HashSet<String> = db::list_recent_conversation_vec_ids(
            &conn,
            same_session_scope.storage_domain(),
            same_session_scope.storage_category(),
            ConversationMemoryScope::DEFAULT_RAG_EXCLUDE_RECENT_TURNS,
        )
        .expect("list_recent_conversation_vec_ids")
        .into_iter()
        .collect();

        let qvec = deterministic_hash_embed(&sc.query);
        checked_same_session += 1;

        let before_hits = same_session_scope
            .search_recalled_hits(
                &conn,
                &crypto,
                &sc.query,
                &qvec,
                RUNTIME_DEFAULT_TOP_K,
                0.0,
                0,
            )
            .expect("before search");
        if before_hits
            .iter()
            .any(|h| recent_in_session.contains(&h.vec_id))
        {
            self_dup_before += 1;
        }

        // Kiểm chứng ngày tuyệt đối [YYYY-MM-DD] trên mọi kết quả trả về
        let formatted = ConversationMemoryScope::format_recalled_hits(&before_hits);
        for h in &before_hits {
            if let Some(&expected_date) = turn_date_by_id.get(h.vec_id.as_str()) {
                let tag = format!("- [{expected_date}] ");
                assert!(
                    formatted.contains(&tag),
                    "Thiếu tiền tố ngày {tag} cho {} trong:\n{formatted}",
                    h.vec_id
                );
                verified_dated_hits += 1;
            }
        }

        let after_hits = same_session_scope
            .search_recalled_hits(
                &conn,
                &crypto,
                &sc.query,
                &qvec,
                RUNTIME_DEFAULT_TOP_K,
                0.0,
                ConversationMemoryScope::DEFAULT_RAG_EXCLUDE_RECENT_TURNS,
            )
            .expect("after search");
        if after_hits
            .iter()
            .any(|h| recent_in_session.contains(&h.vec_id))
        {
            self_dup_after += 1;
        }
    }

    println!(
        "[K52 CI] Lặp lượt đang nằm trong cửa sổ cùng hội thoại: TRƯỚC={self_dup_before}/{checked_same_session} -> SAU={self_dup_after}/{checked_same_session}; verified_dated_hits={verified_dated_hits}"
    );
    assert!(
        self_dup_before > 0,
        "Phải tái hiện được hiện tượng lặp lượt cùng hội thoại trước khi bật K52"
    );
    assert_eq!(
        self_dup_after, 0,
        "Sau khi bật exclude_recent_turns=5 không được lặp lượt gần nhất cùng hội thoại"
    );
    assert!(verified_dated_hits >= 100);
}

/// Đo K52 trên model embedding `e5` và tokenizer `Gemma-4` thật:
/// 1. Xác nhận thực nghiệm hiện tượng lặp lượt trong cùng hội thoại trước/sau sửa.
/// 2. Quét đường cong Precision/Recall/Abstention/Token theo ngưỡng `min_similarity`.
/// 3. Bảng so sánh TRƯỚC (K50 mặc định) vs SAU (K52 mặc định) trên cả mốc đồng thời
///    và mốc thời gian lịch sử 90 ngày (2026-09-01 → 2026-11-30).
#[test]
fn k52_relevance_gate_live_e5_curve_and_before_after() {
    let model_dir = resolve_model_dir();
    let onnx_path = model_dir.join("model.onnx");
    let tok_path = model_dir.join("tokenizer.json");
    let require_live = std::env::var("LIVA_MEMORY_EVAL_REQUIRE_LIVE")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    if !onnx_path.is_file() || !tok_path.is_file() {
        let msg = format!(
            "Chưa thấy model embedding e5 tại {:?}. Đặt LIVA_EMBEDDING_MODEL_DIR để chạy đo K52 thật.",
            model_dir
        );
        if require_live {
            panic!("LIVA_MEMORY_EVAL_REQUIRE_LIVE=1 nhưng {msg}");
        }
        println!("[SKIP] {msg}");
        return;
    }

    let dataset = load_dataset();
    let embedder = EmbeddingEngine::load(&model_dir).expect("Nạp EmbeddingEngine thất bại");
    let _ = embedder
        .embed_query("khởi động e5 cho K52")
        .expect("warm-up");
    let e5_tokenizer = Tokenizer::from_file(&tok_path).ok();

    let gguf_path = std::env::var("LIVA_EVAL_TOKENIZER_GGUF")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_file());
    let gguf_manager = gguf_path.as_ref().and_then(|p| {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        rt.block_on(async {
            let mut mgr = LlamaRouterManager::new(128, 0).ok()?;
            mgr.swap_model(p, Some(128), Some(0), Some(true))
                .await
                .ok()?;
            Some(mgr)
        })
    });

    let pool = DatabasePool::new_in_memory().expect("SQLite in-memory pool");
    let conn = pool.writer.get().expect("writer conn");
    let crypto = EncryptionEngine::new("k52-live-e5-eval-key-32-bytes!!!");

    let _ = persist_dataset_turns(&conn, &crypto, &dataset, |text| {
        embedder
            .embed_passage(text)
            .expect("embed_passage phải thành công")
    });

    let mut query_vectors = HashMap::with_capacity(dataset.scenarios.len());
    for sc in &dataset.scenarios {
        let qvec = embedder
            .embed_query(&sc.query)
            .expect("embed_query phải thành công");
        query_vectors.insert(sc.id.clone(), qvec);
    }

    let counters = TokenCounters {
        e5: e5_tokenizer.as_ref(),
        gguf_manager: gguf_manager.as_ref(),
    };
    let probe_scope = ConversationMemoryScope::new(&dataset.owner_id, "eval_probe")
        .expect("Phạm vi truy vấn hợp lệ");

    // 1. Đo xác nhận hiện tượng lặp lượt gần nhất trong cùng hội thoại trên model e5 thật
    let mut turn_session_by_id: HashMap<&str, &str> = HashMap::new();
    let mut turn_date_by_id: HashMap<&str, &str> = HashMap::new();
    for t in &dataset.turns {
        turn_session_by_id.insert(t.vec_id.as_str(), t.session_id.as_str());
        turn_date_by_id.insert(t.vec_id.as_str(), t.date.as_str());
    }
    let mut same_conv_total = 0usize;
    let mut same_conv_dup_before = 0usize;
    let mut same_conv_rank1_dup_before = 0usize;
    let mut same_conv_dup_after = 0usize;
    let mut multi_session_other_kept = 0usize;
    let mut multi_session_total = 0usize;

    for sc in &dataset.scenarios {
        let Some(latest_exp) = sc.expected_vec_ids.last() else {
            continue;
        };
        let active_session = turn_session_by_id[latest_exp.as_str()];
        let active_scope =
            ConversationMemoryScope::new(&dataset.owner_id, active_session).expect("scope hợp lệ");
        let recent_ids: HashSet<String> = db::list_recent_conversation_vec_ids(
            &conn,
            active_scope.storage_domain(),
            active_scope.storage_category(),
            ConversationMemoryScope::DEFAULT_RAG_EXCLUDE_RECENT_TURNS,
        )
        .expect("list_recent_conversation_vec_ids")
        .into_iter()
        .collect();

        let qvec = &query_vectors[&sc.id];
        same_conv_total += 1;

        let before = active_scope
            .search_recalled_hits(
                &conn,
                &crypto,
                &sc.query,
                qvec,
                RUNTIME_DEFAULT_TOP_K,
                0.0,
                0,
            )
            .unwrap();
        if before.iter().any(|h| recent_ids.contains(&h.vec_id)) {
            same_conv_dup_before += 1;
        }
        if before
            .first()
            .is_some_and(|h| recent_ids.contains(&h.vec_id))
        {
            same_conv_rank1_dup_before += 1;
        }

        let after = active_scope
            .search_recalled_hits(
                &conn,
                &crypto,
                &sc.query,
                qvec,
                RUNTIME_DEFAULT_TOP_K,
                ConversationMemoryScope::DEFAULT_RAG_MIN_SIMILARITY,
                ConversationMemoryScope::DEFAULT_RAG_EXCLUDE_RECENT_TURNS,
            )
            .unwrap();
        if after.iter().any(|h| recent_ids.contains(&h.vec_id)) {
            same_conv_dup_after += 1;
        }

        // Với kịch bản đa phiên có >= 2 đáp án ở 2 phiên khác nhau: lượt thuộc phiên KHÁC vẫn phải nhớ!
        let other_expected: Vec<&str> = sc
            .expected_vec_ids
            .iter()
            .map(String::as_str)
            .filter(|id| turn_session_by_id[id] != active_session)
            .collect();
        if !other_expected.is_empty() {
            multi_session_total += 1;
            if after
                .iter()
                .any(|h| other_expected.contains(&h.vec_id.as_str()))
            {
                multi_session_other_kept += 1;
            }
        }
    }

    println!("\n==================== K52 LIVE MEASUREMENT (e5 + Gemma-4) ====================");
    println!(
        "### 1. Xác nhận hiện tượng chèn trùng lượt trong cùng hội thoại (trên model e5 thật)"
    );
    println!(
        "- TRƯỚC K52 (`exclude=0`, `min_sim=0.0`): **{same_conv_dup_before}/{same_conv_total}** ({:.1}%) lượt hỏi trong cùng phiên kéo lại chính lượt vừa nói trong cửa sổ ngắn hạn (trong đó **{same_conv_rank1_dup_before}/{same_conv_total}** đứng ngay hạng 1!).",
        same_conv_dup_before as f64 * 100.0 / same_conv_total.max(1) as f64
    );
    println!(
        "- SAU K52 (`exclude={}`, `min_sim={:.3}`): **{same_conv_dup_after}/{same_conv_total}** (0.0%) lặp lại lượt gần nhất; vẫn giữ ký ức từ phiên khác ở **{multi_session_other_kept}/{multi_session_total}** kịch bản đa phiên.",
        ConversationMemoryScope::DEFAULT_RAG_EXCLUDE_RECENT_TURNS,
        ConversationMemoryScope::DEFAULT_RAG_MIN_SIMILARITY
    );

    assert!(
        same_conv_dup_before >= 40,
        "Đo thực nghiệm e5 phải xác nhận lặp lượt cùng hội thoại (thực tế {same_conv_dup_before}/{same_conv_total})"
    );
    assert_eq!(same_conv_dup_after, 0);

    // 2. Đường cong Precision / Recall / Abstention / Token theo ngưỡng similarity
    let thresholds = [
        0.000, 0.780, 0.800, 0.810, 0.820, 0.825, 0.830, 0.832, 0.835, 0.840, 0.850, 0.860,
    ];
    println!(
        "\n### 2. Đường cong Precision / Recall / Abstention / Token Gemma-4 theo ngưỡng `min_similarity` (top_k=3, kèm ngày `[YYYY-MM-DD]`)"
    );
    println!(
        "| `min_sim` | Precision@3 (60 câu) | Precision@3 (48 có ĐA) | Recall@1 | Recall@3 | Recall@5 | Từ chối sạch | TB mục/lượt | Token Gemma-4 TB (60 câu) | Token p50 / p95 / max |"
    );
    println!("|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|");
    for &th in &thresholds {
        let m = evaluate_k52_setting(
            &conn,
            &crypto,
            &dataset,
            &probe_scope,
            &query_vectors,
            &counters,
            th,
            ConversationMemoryScope::DEFAULT_RAG_EXCLUDE_RECENT_TURNS,
            true,
        );
        let tok_mean = mean(&m.gguf_tokens_all_turns);
        let tok_p50 = percentile(&m.gguf_tokens_all_turns, 50.0);
        let tok_p95 = percentile(&m.gguf_tokens_all_turns, 95.0);
        let tok_max = percentile(&m.gguf_tokens_all_turns, 100.0);
        println!(
            "| `{th:.3}` | {:.1}% ({}/{}) | {:.1}% | {:.1}% | {:.1}% | {:.1}% | {}/{} | {:.2} | {:.1} | {:.0} / {:.0} / {:.0} |",
            m.precision_all_at_3 * 100.0,
            m.relevant_total_at_3,
            m.returned_total_at_3,
            m.precision_ans_at_3 * 100.0,
            m.recall_at_1 * 100.0,
            m.recall_at_3 * 100.0,
            m.recall_at_5 * 100.0,
            m.abstention_clean,
            m.abstention_total,
            m.avg_hits_per_turn,
            tok_mean,
            tok_p50,
            tok_p95,
            tok_max
        );
    }

    // 3. Bảng TRƯỚC (K50 mặc định: min_sim=0, exclude=0, không ngày) vs SAU (K52 mặc định)
    let before_k50 = evaluate_k52_setting(
        &conn,
        &crypto,
        &dataset,
        &probe_scope,
        &query_vectors,
        &counters,
        0.0,
        0,
        false,
    );
    let after_k52 = evaluate_k52_setting(
        &conn,
        &crypto,
        &dataset,
        &probe_scope,
        &query_vectors,
        &counters,
        ConversationMemoryScope::DEFAULT_RAG_MIN_SIMILARITY,
        ConversationMemoryScope::DEFAULT_RAG_EXCLUDE_RECENT_TURNS,
        true,
    );

    println!(
        "\n### 3. So sánh TRƯỚC (K50) vs SAU (K52 mặc định) — Mốc đồng thời (`created_at = now`)"
    );
    println!(
        "| Chỉ số | TRƯỚC K50 (`min_sim=0`, không ngày) | SAU K52 (`min_sim={:.3}`, `exclude={}`, `[YYYY-MM-DD]`) | Chênh lệch |",
        ConversationMemoryScope::DEFAULT_RAG_MIN_SIMILARITY,
        ConversationMemoryScope::DEFAULT_RAG_EXCLUDE_RECENT_TURNS
    );
    println!("|---|---:|---:|---:|");
    println!(
        "| Precision@3 (toàn bộ 60 kịch bản) | {:.1}% ({}/{}) | {:.1}% ({}/{}) | {:+.1} đpt |",
        before_k50.precision_all_at_3 * 100.0,
        before_k50.relevant_total_at_3,
        before_k50.returned_total_at_3,
        after_k52.precision_all_at_3 * 100.0,
        after_k52.relevant_total_at_3,
        after_k52.returned_total_at_3,
        (after_k52.precision_all_at_3 - before_k50.precision_all_at_3) * 100.0
    );
    println!(
        "| Precision@3 (48 câu có đáp án) | {:.1}% | {:.1}% | {:+.1} đpt |",
        before_k50.precision_ans_at_3 * 100.0,
        after_k52.precision_ans_at_3 * 100.0,
        (after_k52.precision_ans_at_3 - before_k50.precision_ans_at_3) * 100.0
    );
    println!(
        "| Recall@1 (48 câu có đáp án) | {:.1}% | {:.1}% | {:+.1} đpt |",
        before_k50.recall_at_1 * 100.0,
        after_k52.recall_at_1 * 100.0,
        (after_k52.recall_at_1 - before_k50.recall_at_1) * 100.0
    );
    println!(
        "| Recall@3 (48 câu có đáp án) | {:.1}% | {:.1}% | {:+.1} đpt |",
        before_k50.recall_at_3 * 100.0,
        after_k52.recall_at_3 * 100.0,
        (after_k52.recall_at_3 - before_k50.recall_at_3) * 100.0
    );
    println!(
        "| Recall@5 (48 câu có đáp án) | {:.1}% | {:.1}% | {:+.1} đpt |",
        before_k50.recall_at_5 * 100.0,
        after_k52.recall_at_5 * 100.0,
        (after_k52.recall_at_5 - before_k50.recall_at_5) * 100.0
    );
    println!(
        "| Từ chối sạch (0 ký ức thừa / 12 câu) | {}/{} ({} mục thừa) | {}/{} ({} mục thừa) | +{} câu |",
        before_k50.abstention_clean,
        before_k50.abstention_total,
        before_k50.abstention_leaked_hits,
        after_k52.abstention_clean,
        after_k52.abstention_total,
        after_k52.abstention_leaked_hits,
        after_k52.abstention_clean as isize - before_k50.abstention_clean as isize
    );
    println!(
        "| Số ký ức TB chèn mỗi lượt (60 câu) | {:.2} | {:.2} | {:+.2} |",
        before_k50.avg_hits_per_turn,
        after_k52.avg_hits_per_turn,
        after_k52.avg_hits_per_turn - before_k50.avg_hits_per_turn
    );
    if !before_k50.gguf_tokens_all_turns.is_empty() {
        let b_tb = mean(&before_k50.gguf_tokens_all_turns);
        let a_tb = mean(&after_k52.gguf_tokens_all_turns);
        println!(
            "| Token Gemma-4 TB mỗi lượt (60 câu) | {:.1} | {:.1} | {:+.1} ({:+.1}%) |",
            b_tb,
            a_tb,
            a_tb - b_tb,
            (a_tb - b_tb) * 100.0 / b_tb.max(1.0)
        );
        println!(
            "| Token Gemma-4 p50 / p95 / max (60 câu) | {:.0} / {:.0} / {:.0} | {:.0} / {:.0} / {:.0} | — |",
            percentile(&before_k50.gguf_tokens_all_turns, 50.0),
            percentile(&before_k50.gguf_tokens_all_turns, 95.0),
            percentile(&before_k50.gguf_tokens_all_turns, 100.0),
            percentile(&after_k52.gguf_tokens_all_turns, 50.0),
            percentile(&after_k52.gguf_tokens_all_turns, 95.0),
            percentile(&after_k52.gguf_tokens_all_turns, 100.0)
        );
    }

    // 4. Kiểm chứng với mốc thời gian lịch sử 90 ngày (2026-09-01 → 2026-11-30) + Ebbinghaus decay
    for t in &dataset.turns {
        conn.execute(
            "UPDATE vectors_meta SET created_at = ?1 WHERE vec_id = ?2",
            rusqlite::params![t.created_at_ms, &t.vec_id],
        )
        .expect("cập nhật created_at lịch sử");
    }
    let before_hist = evaluate_k52_setting(
        &conn,
        &crypto,
        &dataset,
        &probe_scope,
        &query_vectors,
        &counters,
        0.0,
        0,
        false,
    );
    let after_hist = evaluate_k52_setting(
        &conn,
        &crypto,
        &dataset,
        &probe_scope,
        &query_vectors,
        &counters,
        ConversationMemoryScope::DEFAULT_RAG_MIN_SIMILARITY,
        ConversationMemoryScope::DEFAULT_RAG_EXCLUDE_RECENT_TURNS,
        true,
    );
    println!(
        "\n### 4. So sánh TRƯỚC vs SAU với mốc thời gian lịch sử 90 ngày (Ebbinghaus decay thật)"
    );
    println!(
        "- TRƯỚC K50 (90 ngày): Precision@3(60)={:.1}%, Recall@1={:.1}%, Recall@3={:.1}%, Recall@5={:.1}%, Từ chối sạch={}/{}, Token TB={:.1}",
        before_hist.precision_all_at_3 * 100.0,
        before_hist.recall_at_1 * 100.0,
        before_hist.recall_at_3 * 100.0,
        before_hist.recall_at_5 * 100.0,
        before_hist.abstention_clean,
        before_hist.abstention_total,
        mean(&before_hist.gguf_tokens_all_turns)
    );
    println!(
        "- SAU K52 (90 ngày):   Precision@3(60)={:.1}%, Recall@1={:.1}%, Recall@3={:.1}%, Recall@5={:.1}%, Từ chối sạch={}/{}, Token TB={:.1}",
        after_hist.precision_all_at_3 * 100.0,
        after_hist.recall_at_1 * 100.0,
        after_hist.recall_at_3 * 100.0,
        after_hist.recall_at_5 * 100.0,
        after_hist.abstention_clean,
        after_hist.abstention_total,
        mean(&after_hist.gguf_tokens_all_turns)
    );

    // Kiểm định tiền tố ngày [YYYY-MM-DD] trên một mẫu truy vấn thật
    let sample_sc = &dataset.scenarios[0];
    let sample_hits = probe_scope
        .search_recalled_hits(
            &conn,
            &crypto,
            &sample_sc.query,
            &query_vectors[&sample_sc.id],
            RUNTIME_DEFAULT_TOP_K,
            ConversationMemoryScope::DEFAULT_RAG_MIN_SIMILARITY,
            ConversationMemoryScope::DEFAULT_RAG_EXCLUDE_RECENT_TURNS,
        )
        .unwrap();
    let sample_formatted = ConversationMemoryScope::format_recalled_hits(&sample_hits);
    assert!(!sample_hits.is_empty());
    let expected_date = turn_date_by_id[sample_hits[0].vec_id.as_str()];
    assert!(
        sample_formatted.starts_with(&format!("- [{expected_date}] ")),
        "Ký ức đầu phải bắt đầu bằng ngày [{expected_date}]: {sample_formatted}"
    );
    println!(
        "- Mẫu định dạng kèm ngày ({} / {}): {}",
        sample_sc.id,
        sample_hits[0].vec_id,
        sample_formatted.lines().next().unwrap_or("")
    );

    // Cổng DONE WHEN của K52: Recall@k không tụt quá 2 điểm phần trăm, Precision tăng rõ, 12/12 từ chối sạch
    assert!(
        after_k52.recall_at_3 >= before_k50.recall_at_3 - 0.02,
        "Recall@3 tụt quá 2 điểm: {:.1}% -> {:.1}%",
        before_k50.recall_at_3 * 100.0,
        after_k52.recall_at_3 * 100.0
    );
    assert!(
        after_k52.recall_at_5 >= before_k50.recall_at_5 - 0.02,
        "Recall@5 tụt quá 2 điểm: {:.1}% -> {:.1}%",
        before_k50.recall_at_5 * 100.0,
        after_k52.recall_at_5 * 100.0
    );
    assert!(
        after_k52.precision_all_at_3 > before_k50.precision_all_at_3,
        "Precision@3 phải tăng sau cổng K52: {:.1}% -> {:.1}%",
        before_k50.precision_all_at_3 * 100.0,
        after_k52.precision_all_at_3 * 100.0
    );
    assert_eq!(
        after_k52.abstention_clean, after_k52.abstention_total,
        "Tất cả 12/12 câu từ chối phải bị chặn sạch"
    );
    if !before_k50.gguf_tokens_all_turns.is_empty() {
        assert!(
            mean(&after_k52.gguf_tokens_all_turns) < mean(&before_k50.gguf_tokens_all_turns),
            "Số token Gemma-4 trung bình mỗi lượt phải giảm sau cổng K52"
        );
    }
}

/// K58 (`L3-DEFAULT`): Đo A/B độ đúng câu trả lời và số token ký ức mỗi lượt trên bộ K50
/// (`data/eval/memory_vi.json`, 60 kịch bản / 5 nhóm) với model chat GGUF thật (`n >= 3` mỗi câu):
/// - Chế độ `with_graph`: đúng đường runtime có khối `[HippoRAG Knowledge Graph]` (`combine_memory_parts`).
/// - Chế độ `without_graph`: đúng đường runtime khi tắt khối đồ thị trên đường trả lời (chỉ giữ RAG K52).
///
/// Chạy bằng:
/// `cargo test -j 2 --release --features cuda -p liva-native-core --test harness storage::memory_eval::k58_l3_graph_ab_live_llm_eval -- --ignored --nocapture --test-threads 1`
#[test]
#[ignore = "K58 live GPU benchmark cần model GGUF thật và model embedding e5"]
fn k58_l3_graph_ab_live_llm_eval() {
    use liva_native_core::llm::ChatMessage;
    use liva_native_core::llm::prompt::chat_prompt::build_chat_prompt_slices;
    use liva_native_core::llm::prompt::persona::{TEMP_DEFAULT, TOP_P_DEFAULT};
    use std::io::Write;

    let model_dir = resolve_model_dir();
    let onnx_path = model_dir.join("model.onnx");
    let tok_path = model_dir.join("tokenizer.json");
    assert!(
        onnx_path.is_file() && tok_path.is_file(),
        "Thiếu model embedding e5 tại {:?} (đặt LIVA_EMBEDDING_MODEL_DIR)",
        model_dir
    );

    let gguf_path = std::env::var("LIVA_K58_GGUF")
        .or_else(|_| std::env::var("LIVA_EVAL_TOKENIZER_GGUF"))
        .map(PathBuf::from)
        .expect(
            "Thiếu biến môi trường LIVA_K58_GGUF (hoặc LIVA_EVAL_TOKENIZER_GGUF) trỏ tới tệp GGUF thật",
        );
    assert!(
        gguf_path.is_file(),
        "Thiếu model GGUF tại {:?} (đặt LIVA_K58_GGUF)",
        gguf_path
    );

    let trials: usize = std::env::var("LIVA_K58_TRIALS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|&n| n >= 1)
        .unwrap_or(3);
    let n_gpu_layers: u32 = std::env::var("LIVA_K58_NGL")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(99);
    let n_ctx: usize = std::env::var("LIVA_K58_NCTX")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4096);
    let out_path = std::env::var("LIVA_K58_OUT_JSONL")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join("liva_k58_eval_raw.jsonl"));

    let dataset = load_dataset();
    let embedder = EmbeddingEngine::load(&model_dir).expect("Nạp EmbeddingEngine thất bại");
    let _ = embedder.embed_query("khởi động e5 K58").expect("warm-up");

    let pool = DatabasePool::new_in_memory().expect("SQLite in-memory pool");
    let conn = pool.writer.get().expect("writer conn");
    let crypto = EncryptionEngine::new("k58-l3-default-eval-key-32bytes!");

    let _ = persist_dataset_turns(&conn, &crypto, &dataset, |text| {
        embedder.embed_passage(text).expect("embed_passage")
    });
    for t in &dataset.turns {
        conn.execute(
            "UPDATE vectors_meta SET created_at = ?1 WHERE vec_id = ?2",
            rusqlite::params![t.created_at_ms, &t.vec_id],
        )
        .expect("cập nhật created_at lịch sử");
        conn.execute(
            "UPDATE events SET timestamp = ?1 WHERE eventId = ?2",
            rusqlite::params![t.created_at_ms, &t.vec_id],
        )
        .expect("cập nhật events.timestamp lịch sử");
    }

    // Chạy worker trích bộ ba L3 thật trên toàn bộ 101 lượt pending
    let mut total_consolidated = 0usize;
    let mut total_triples = 0usize;
    loop {
        let batch = liva_native_core::memory_consolidation::process_pending_batch(
            &conn, &crypto, "k58-eval", 100,
        )
        .expect("process_pending_batch");
        total_consolidated += batch.consolidated;
        total_triples += batch.l3_triples_extracted;
        if batch.processed == 0 {
            break;
        }
    }

    // Liệt kê mọi cạnh L3 đã trích xuất
    let mut edge_stmt = conn
        .prepare(
            "SELECT source, relation, target, owner_domain, category, source_vec_id \
             FROM l3_edges WHERE obsolete = 0 ORDER BY rowid ASC",
        )
        .expect("prepare l3_edges");
    let edges: Vec<(String, String, String, String, String, String)> = edge_stmt
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })
        .expect("query l3_edges")
        .collect::<Result<Vec<_>, _>>()
        .expect("collect l3_edges");
    println!(
        "\n[K58] Đã consolidate {total_consolidated} lượt -> trích xuất {total_triples} bộ ba ({} cạnh hiện hành trong l3_edges):",
        edges.len()
    );
    for (s, r, o, dom, cat, src) in &edges {
        println!("  L3_EDGE: ({s}) --[{r}]--> ({o}) | dom={dom} cat={cat} src={src}");
    }

    let mut csr_graph = db::csr_graph::CsrGraph::from_db(&conn).expect("CsrGraph::from_db");
    csr_graph.compile_csr();

    let probe_scope = ConversationMemoryScope::new(&dataset.owner_id, "eval_probe")
        .expect("Phạm vi truy vấn hợp lệ");

    // Tiền tính khối ký ức cho cả 2 chế độ trên tất cả 60 kịch bản
    struct ScenarioPrep {
        id: String,
        group: String,
        query: String,
        rag_hit_ids: Vec<String>,
        rag_text: String,
        graph_context: String,
        mem_with_graph: Option<String>,
        mem_without_graph: Option<String>,
    }
    let mut preps = Vec::with_capacity(dataset.scenarios.len());
    let mut graph_nonempty_cnt = 0usize;
    for sc in &dataset.scenarios {
        let qvec = embedder.embed_query(&sc.query).expect("embed_query");
        let hits = probe_scope
            .search_recalled_hits(
                &conn,
                &crypto,
                &sc.query,
                &qvec,
                RUNTIME_DEFAULT_TOP_K,
                ConversationMemoryScope::DEFAULT_RAG_MIN_SIMILARITY,
                ConversationMemoryScope::DEFAULT_RAG_EXCLUDE_RECENT_TURNS,
            )
            .expect("search_recalled_hits");
        let rag_hit_ids: Vec<String> = hits.iter().map(|h| h.vec_id.clone()).collect();
        let rag_text = ConversationMemoryScope::format_recalled_hits(&hits);
        let graph_context = probe_scope.graph_context_block(&csr_graph, &sc.query);
        if !graph_context.is_empty() {
            graph_nonempty_cnt += 1;
            println!(
                "  [K58 GRAPH HIT] {} ({}): {} ký tự | rag_hits={:?}\n{}",
                sc.id,
                sc.group,
                graph_context.chars().count(),
                rag_hit_ids,
                graph_context
            );
        }
        let mem_with_graph = if rag_text.is_empty() && graph_context.is_empty() {
            None
        } else {
            Some(ConversationMemoryScope::combine_memory_parts(
                &rag_text,
                &graph_context,
            ))
        };
        let mem_without_graph = if rag_text.is_empty() {
            None
        } else {
            Some(rag_text.clone())
        };
        preps.push(ScenarioPrep {
            id: sc.id.clone(),
            group: sc.group.clone(),
            query: sc.query.clone(),
            rag_hit_ids,
            rag_text,
            graph_context,
            mem_with_graph,
            mem_without_graph,
        });
    }
    println!(
        "\n[K58] Tổng kịch bản có khối L3 graph khác rỗng: {graph_nonempty_cnt}/{}",
        preps.len()
    );

    // Nạp model GGUF thật trên GPU CUDA
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let mut llm = rt.block_on(async {
        let mut mgr = LlamaRouterManager::new(n_ctx, n_gpu_layers).expect("LlamaRouterManager");
        mgr.swap_model(&gguf_path, Some(n_ctx), Some(n_gpu_layers), Some(false))
            .await
            .expect("swap_model live GGUF");
        mgr
    });
    println!(
        "[K58] Đã nạp GGUF thật: {} (n_ctx={n_ctx}, ngl={n_gpu_layers}, temp={TEMP_DEFAULT}, top_p={TOP_P_DEFAULT}, trials={trials})",
        gguf_path.display()
    );

    let count_mem_tokens = |mgr: &LlamaRouterManager, mem: Option<&str>| -> usize {
        let Some(m) = mem else {
            return 0;
        };
        let block = recalled_memory_block(m);
        mgr.engine
            .as_ref()
            .and_then(|eng| eng.model.str_to_token(&block, AddBos::Never).ok())
            .map(|t| t.len())
            .unwrap_or(0)
    };

    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut file = std::fs::File::create(&out_path).expect("tạo file JSONL đầu ra K58");

    let modes = ["with_graph", "without_graph"];
    for mode in modes {
        let t_mode = Instant::now();
        let mut mode_mem_tokens: Vec<f64> = Vec::with_capacity(preps.len());
        println!(
            "\n========== [K58] BẮT ĐẦU CHẾ ĐỘ: {mode} ({} kịch bản × {trials} lượt) ==========",
            preps.len()
        );
        for (idx, p) in preps.iter().enumerate() {
            let mem = if mode == "with_graph" {
                p.mem_with_graph.as_deref()
            } else {
                p.mem_without_graph.as_deref()
            };
            let mem_tokens = count_mem_tokens(&llm, mem);
            mode_mem_tokens.push(mem_tokens as f64);

            for trial in 1..=trials {
                let raw_messages = vec![ChatMessage {
                    role: "user".to_string(),
                    content: p.query.clone(),
                }];
                let chat_slices = build_chat_prompt_slices(raw_messages, 0, mem, None);
                llm.request_max_tokens = Some(256);
                let t0 = Instant::now();
                let out = llm
                    .generate_budgeted_completion_from_slices_dual_channel(
                        &chat_slices.slices,
                        &chat_slices.selection,
                        TEMP_DEFAULT,
                        TOP_P_DEFAULT,
                        |_, _| true,
                    )
                    .expect("generate_budgeted_completion_from_slices_dual_channel");
                llm.request_max_tokens = None;
                let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;

                let rec = serde_json::json!({
                    "mode": mode,
                    "scenario_id": p.id,
                    "group": p.group,
                    "trial": trial,
                    "query": p.query,
                    "rag_hit_ids": p.rag_hit_ids,
                    "has_rag": !p.rag_text.is_empty(),
                    "has_graph": mode == "with_graph" && !p.graph_context.is_empty(),
                    "graph_chars": if mode == "with_graph" { p.graph_context.chars().count() } else { 0 },
                    "mem_tokens": mem_tokens,
                    "prompt_tokens": out.prompt_tokens,
                    "completion_tokens": out.completion_tokens,
                    "elapsed_ms": elapsed_ms,
                    "answer": out.text.trim(),
                });
                writeln!(file, "{rec}").expect("ghi dòng JSONL");
            }
            if (idx + 1) % 10 == 0 || idx + 1 == preps.len() {
                println!(
                    "  [{mode}] tiến độ {}/{} ({:.1}s, mem_tok_tb={:.1})",
                    idx + 1,
                    preps.len(),
                    t_mode.elapsed().as_secs_f64(),
                    mean(&mode_mem_tokens),
                );
            }
        }
        println!(
            "[K58] XONG {mode} trong {:.1}s | mem_tokens TB={:.2}, p50={:.0}, p95={:.0}, max={:.0}",
            t_mode.elapsed().as_secs_f64(),
            mean(&mode_mem_tokens),
            percentile(&mode_mem_tokens, 50.0),
            percentile(&mode_mem_tokens, 95.0),
            percentile(&mode_mem_tokens, 100.0),
        );
    }
    file.flush().expect("flush JSONL");
    println!("[K58] Đã ghi 360 lượt đo sống vào: {}", out_path.display());
}
