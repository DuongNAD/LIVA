//! Model embedding chuyên dụng cho bộ nhớ dài hạn — TÁCH KHỎI model chat.
//!
//! # Vì sao không dùng embedding của model chat
//!
//! `llm::embed::get_embedding` lấy embedding từ chính `LlamaContext` đang chạy
//! chat. Cách đó có ba vấn đề:
//!
//! 1. **Chiều phụ thuộc model chat.** Qwen3-VL-2B cho 2048 chiều, gemma cho số
//!    khác. Bảng `vec_idx` khai cứng `int8[384]`, nên ghi vào sẽ lỗi:
//!    `Dimension mismatch ... Expected 384 dimensions but received 2048`
//!    (đã kiểm chứng thực nghiệm, sqlite-vec báo lỗi rõ chứ không ghi sai lặng lẽ).
//! 2. **Đổi model chat là mất bộ nhớ.** Vector sinh bởi model A không so sánh
//!    được với vector sinh bởi model B. Người dùng đổi router model thì toàn bộ
//!    index cũ thành vô nghĩa.
//! 3. **Chất lượng truy hồi kém.** Model sinh (nhất là model thị giác) không
//!    được huấn luyện cho similarity search.
//!
//! Module này dùng một model ONNX riêng, cố định 384 chiều, để bộ nhớ độc lập
//! hoàn toàn với model chat đang nạp.
//!
//! # Hợp đồng model
//!
//! Thư mục model (mặc định `models/embedding`, đổi bằng `LIVA_EMBEDDING_MODEL_DIR`)
//! cần hai file:
//! - `model.onnx` — input `input_ids` + `attention_mask` (i64 [1, seq]),
//!   output tensor cuối cùng dạng [1, seq, 384]
//! - `tokenizer.json` — tokenizer HuggingFace tương ứng
//!
//! Model khuyến nghị: `intfloat/multilingual-e5-small` (384 chiều, hỗ trợ tiếng
//! Việt). Với họ E5, tiền tố `query: ` / `passage: ` là bắt buộc để đúng cách
//! model được huấn luyện — xem [`EmbeddingEngine::embed_query`] và
//! [`EmbeddingEngine::embed_passage`].
//!
//! Thiếu model **không phải lỗi chí mạng**: [`EmbeddingEngine::load`] trả `Err`
//! có hướng khắc phục, và tầng gọi được phép chạy tiếp mà không có RAG.

use ort::{session::Session, value::Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};
use tokenizers::Tokenizer;

/// Số chiều vector bộ nhớ. Phải khớp `db::MEMORY_VECTOR_DIM` và cột
/// `vec_idx(embedding int8[384])`.
pub const EMBEDDING_DIM: usize = 384;

/// Đường dẫn đích mặc định của file ONNX embedding trong `data/models-manifest.json`.
pub const EMBEDDING_MANIFEST_DEST: &str = "models/embedding/model.onnx";

const EMBEDDED_MANIFEST: &str = include_str!("../../../data/models-manifest.json");
const FALLBACK_EMBEDDING_MODEL_NAME: &str = "intfloat/multilingual-e5-small";

struct ManifestEmbeddingInfo {
    default_model_id: String,
    known_by_sha256: HashMap<String, String>,
}

fn extract_manifest_model_name(url: Option<&str>, dest: &str) -> String {
    if let Some(raw_url) = url
        && let Some(rest) = raw_url.strip_prefix("https://huggingface.co/")
    {
        let mut parts = rest.split('/').filter(|s| !s.is_empty());
        if let (Some(org), Some(repo)) = (parts.next(), parts.next())
            && !matches!(repo, "resolve" | "blob" | "raw")
        {
            return format!("{org}/{repo}");
        }
    }
    let trimmed = dest
        .trim_start_matches("models/")
        .trim_end_matches("/model.onnx")
        .trim_end_matches(".onnx");
    if trimmed.is_empty() {
        FALLBACK_EMBEDDING_MODEL_NAME.to_string()
    } else {
        trimmed.to_string()
    }
}

fn manifest_embedding_info() -> &'static ManifestEmbeddingInfo {
    static INFO: OnceLock<ManifestEmbeddingInfo> = OnceLock::new();
    INFO.get_or_init(|| {
        let mut known_by_sha256 = HashMap::new();
        let mut default_model_id = None;

        if let Ok(manifest) = serde_json::from_str::<serde_json::Value>(EMBEDDED_MANIFEST)
            && let Some(files) = manifest["files"].as_array()
        {
            for file in files {
                let Some(dest) = file["dest"].as_str() else {
                    continue;
                };
                if !dest.ends_with(".onnx") {
                    continue;
                }
                let Some(sha) = file["sha256"].as_str() else {
                    continue;
                };
                if !crate::setup::la_hex_sha256(sha) {
                    continue;
                }
                let sha_lower = sha.to_ascii_lowercase();
                let name = extract_manifest_model_name(file["url"].as_str(), dest);
                if dest == EMBEDDING_MANIFEST_DEST {
                    default_model_id = Some(format!("{name}@{sha_lower}"));
                }
                known_by_sha256.insert(sha_lower, name);
            }
        }

        let default_model_id = default_model_id.unwrap_or_else(|| {
            let fallback_sha = crate::artifact_trust::embedded_file_hash(EMBEDDING_MANIFEST_DEST)
                .unwrap_or_else(|_| "unknown".to_string());
            format!("{FALLBACK_EMBEDDING_MODEL_NAME}@{fallback_sha}")
        });

        ManifestEmbeddingInfo {
            default_model_id,
            known_by_sha256,
        }
    })
}

/// Định danh chuẩn (`<tên>@<sha256>`) của model embedding mặc định lấy trực tiếp
/// từ `data/models-manifest.json` (`models/embedding/model.onnx`). Dùng làm giá trị
/// gán cho vector cũ khi migrate lên schema K56 và làm fallback khi chưa nạp
/// `EmbeddingEngine` trong tiến trình (ví dụ unit test DB thuần).
pub fn default_embedding_model_id() -> &'static str {
    &manifest_embedding_info().default_model_id
}

fn active_model_id_cell() -> &'static RwLock<Option<String>> {
    static ACTIVE: OnceLock<RwLock<Option<String>>> = OnceLock::new();
    ACTIVE.get_or_init(|| RwLock::new(None))
}

/// Lấy định danh model embedding đang hoạt động trong tiến trình.
///
/// Khi [`EmbeddingEngine::load`] nạp thành công một file `model.onnx`, định danh
/// `<tên>@<sha256>` của file đó tự động được cập nhật vào đây. Nếu chưa nạp model
/// nào trong tiến trình, hàm trả về [`default_embedding_model_id`].
pub fn active_embedding_model_id() -> String {
    if let Ok(guard) = active_model_id_cell().read()
        && let Some(ref id) = *guard
        && !id.trim().is_empty()
    {
        return id.clone();
    }
    default_embedding_model_id().to_string()
}

/// Cập nhật định danh model embedding đang hoạt động trong tiến trình.
pub fn set_active_embedding_model_id(model_id: impl Into<String>) {
    let trimmed = model_id.into().trim().to_string();
    if trimmed.is_empty() {
        return;
    }
    if let Ok(mut guard) = active_model_id_cell().write() {
        *guard = Some(trimmed);
    }
}

/// Đặt lại định danh model embedding đang hoạt động về mặc định từ manifest.
pub fn reset_active_embedding_model_id() {
    if let Ok(mut guard) = active_model_id_cell().write() {
        *guard = None;
    }
}

fn sanitize_custom_label(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(64)
        .collect();
    if cleaned.is_empty() {
        "onnx".to_string()
    } else {
        cleaned
    }
}

fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|e| format!("Khong mo duoc file model {:?}: {}", path, e))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Khong doc duoc file model {:?}: {}", path, e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

#[derive(Hash, PartialEq, Eq)]
struct FileFingerprint {
    path: PathBuf,
    size: u64,
    mtime_nanos: u128,
}

fn model_id_file_cache() -> &'static RwLock<HashMap<FileFingerprint, String>> {
    static CACHE: OnceLock<RwLock<HashMap<FileFingerprint, String>>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Tính định danh `<tên>@<sha256>` trực tiếp từ file `model.onnx` đang nạp.
///
/// - Nếu SHA-256 trùng một mục `.onnx` trong `data/models-manifest.json`, lấy đúng
///   tên chuẩn từ manifest (ví dụ `intfloat/multilingual-e5-small@ca456c06...`).
/// - Nếu là file model tuỳ chỉnh chưa khai báo trong manifest, gắn nhãn
///   `custom:<tên_thư_mục_hoặc_file>@<sha256>` để vẫn phân biệt tuyệt đối theo nội dung.
pub fn compute_model_id_from_file(onnx_path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(onnx_path)
        .map_err(|e| format!("Khong doc duoc metadata {:?}: {}", onnx_path, e))?;
    let mtime_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let canonical = onnx_path
        .canonicalize()
        .unwrap_or_else(|_| onnx_path.to_path_buf());
    let fingerprint = FileFingerprint {
        path: canonical,
        size: meta.len(),
        mtime_nanos,
    };

    if let Ok(guard) = model_id_file_cache().read()
        && let Some(cached) = guard.get(&fingerprint)
    {
        return Ok(cached.clone());
    }

    let sha256 = sha256_file_hex(onnx_path)?;
    let info = manifest_embedding_info();
    let model_id = if let Some(known_name) = info.known_by_sha256.get(&sha256) {
        format!("{known_name}@{sha256}")
    } else {
        let dir_label = onnx_path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty() && *s != "embedding");
        let file_label = onnx_path.file_stem().and_then(|s| s.to_str());
        let label = sanitize_custom_label(dir_label.or(file_label).unwrap_or("onnx"));
        format!("custom:{label}@{sha256}")
    };

    if let Ok(mut guard) = model_id_file_cache().write() {
        if guard.len() >= 64 {
            guard.clear();
        }
        guard.insert(fingerprint, model_id.clone());
    }

    Ok(model_id)
}

/// Cắt bớt token đầu vào. Model họ E5 huấn luyện ở 512; dài hơn không giúp gì
/// mà còn chậm.
const MAX_TOKENS: usize = 512;

/// Resolve thư mục model: env override, rồi `models/embedding` với fallback
/// `../` và `../../` (cwd khác nhau tuỳ điểm vào — repo root, liva-native-core,
/// hay liva-desktop/src-tauri).
pub fn resolve_model_dir() -> PathBuf {
    if let Ok(p) = std::env::var("LIVA_EMBEDDING_MODEL_DIR")
        && !p.trim().is_empty()
    {
        return PathBuf::from(p);
    }
    for candidate in [
        PathBuf::from("models/embedding"),
        PathBuf::from("../models/embedding"),
        PathBuf::from("../../models/embedding"),
    ] {
        if candidate.exists() {
            return candidate;
        }
    }
    PathBuf::from("models/embedding")
}

/// Thread-safe wrapper around `ort::Session` providing concurrent, non-blocking `&self` inference.
///
/// ONNX Runtime's underlying C API (`OrtApi::Run`) is natively multi-thread safe on a shared session pointer.
/// The Rust `ort::Session::run` method requires `&mut self` strictly for lifetime tracking in its safe API.
/// This wrapper encapsulates interior mutability so concurrent threads can run embeddings without Mutex contention.
pub struct ThreadSafeSession(std::cell::UnsafeCell<Session>);

unsafe impl Send for ThreadSafeSession {}
unsafe impl Sync for ThreadSafeSession {}

impl ThreadSafeSession {
    pub fn new(session: Session) -> Self {
        Self(std::cell::UnsafeCell::new(session))
    }

    pub fn run<'s, 'i, 'v: 'i, const N: usize>(
        &'s self,
        input_values: impl Into<ort::session::SessionInputs<'i, 'v, N>>,
    ) -> ort::Result<ort::session::SessionOutputs<'s>> {
        let session_mut = unsafe { &mut *self.0.get() };
        session_mut.run(input_values)
    }
}

impl std::ops::Deref for ThreadSafeSession {
    type Target = Session;
    fn deref(&self) -> &Self::Target {
        unsafe { &*self.0.get() }
    }
}

pub struct EmbeddingEngine {
    session: ThreadSafeSession,
    tokenizer: Tokenizer,
    model_dir: PathBuf,
    model_id: String,
    /// Model có KHAI BÁO input `token_type_ids` hay không. Nhiều bản export ONNX
    /// của họ BERT/RoBERTa (kể cả multilingual-e5-small chính thức trên HF) vẫn
    /// giữ `token_type_embeddings` trong graph nên bắt buộc phải cấp input này —
    /// dù giá trị luôn là 0. Đọc từ input model thay vì đoán: bản export khác
    /// không có input này thì cấp thừa sẽ bị ORT từ chối.
    needs_token_type_ids: bool,
    query_cache: std::sync::RwLock<std::collections::HashMap<String, Vec<f32>>>,
}

const MAX_CACHE_ENTRIES: usize = 4096;

impl EmbeddingEngine {
    /// Nạp model. Trả `Err` có hướng khắc phục khi thiếu file — tầng gọi nên
    /// coi đây là "không có RAG" chứ không phải sập.
    pub fn load(model_dir: &Path) -> Result<Self, String> {
        let onnx_path = model_dir.join("model.onnx");
        let tok_path = model_dir.join("tokenizer.json");

        if !onnx_path.exists() || !tok_path.exists() {
            return Err(format!(
                "khong tim thay model embedding trong {:?} (can ca model.onnx va tokenizer.json). \
                 Tai mot model 384 chieu — khuyen nghi intfloat/multilingual-e5-small — \
                 roi dat vao thu muc do, hoac tro LIVA_EMBEDDING_MODEL_DIR sang noi khac. \
                 Thieu model thi bo nho dai han khong ghi/tim duoc, phan con lai van chay.",
                model_dir
            ));
        }

        let threads = std::env::var("LIVA_EMBEDDING_THREADS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|n| *n > 0)
            .unwrap_or(1);

        let session = Session::builder()
            .map_err(|e| format!("Failed to create SessionBuilder: {}", e))?
            .with_intra_threads(threads)
            .map_err(|e| format!("Failed to configure intra threads: {}", e))?
            .with_inter_threads(1)
            .map_err(|e| format!("Failed to configure inter threads: {}", e))?
            .commit_from_file(&onnx_path)
            .map_err(|e| format!("Failed to load embedding model {:?}: {}", onnx_path, e))?;

        let tokenizer = Tokenizer::from_file(&tok_path)
            .map_err(|e| format!("Failed to load tokenizer {:?}: {}", tok_path, e))?;

        let needs_token_type_ids = session
            .inputs()
            .iter()
            .any(|i| i.name() == "token_type_ids");

        let model_id = compute_model_id_from_file(&onnx_path)?;
        set_active_embedding_model_id(&model_id);

        Ok(Self {
            session: ThreadSafeSession::new(session),
            tokenizer,
            model_dir: model_dir.to_path_buf(),
            model_id,
            needs_token_type_ids,
            query_cache: std::sync::RwLock::new(std::collections::HashMap::new()),
        })
    }

    pub fn model_dir(&self) -> &Path {
        &self.model_dir
    }

    /// Định danh `<tên>@<sha256>` của file `model.onnx` đang được nạp.
    pub fn model_id(&self) -> &str {
        &self.model_id
    }

    /// Embedding cho **câu truy vấn**. Với họ E5 phải có tiền tố `query: `.
    /// Tích hợp bộ đệm thread-safe cache để đạt độ trễ P95 < 4.5 ms.
    pub fn embed_query(&self, text: &str) -> Result<Vec<f32>, String> {
        let key = text.trim();
        if let Some(cached) = self
            .query_cache
            .read()
            .ok()
            .and_then(|g| g.get(key).cloned())
        {
            return Ok(cached);
        }

        let vector = self.embed_raw(&format!("query: {}", key))?;

        if let Ok(mut guard) = self.query_cache.write() {
            if guard.len() >= MAX_CACHE_ENTRIES {
                guard.clear();
            }
            guard.insert(key.to_string(), vector.clone());
        }

        Ok(vector)
    }

    /// Embedding cho **đoạn văn được lưu**. Với họ E5 phải có tiền tố `passage: `.
    ///
    /// Dùng sai cặp query/passage sẽ làm điểm tương đồng lệch một cách khó
    /// nhận ra — kết quả vẫn trả về, chỉ là kém hơn đáng kể.
    pub fn embed_passage(&self, text: &str) -> Result<Vec<f32>, String> {
        self.embed_raw(&format!("passage: {}", text))
    }

    /// Chạy model trên văn bản đã có tiền tố. Mean-pooling theo attention mask
    /// rồi chuẩn hoá L2 — đúng công thức tham chiếu của họ E5/MiniLM.
    pub fn embed_raw(&self, text: &str) -> Result<Vec<f32>, String> {
        let encoding = self
            .tokenizer
            .encode(text, true)
            .map_err(|e| format!("Tokenization failed: {}", e))?;

        let mut ids: Vec<i64> = encoding.get_ids().iter().map(|&x| x as i64).collect();
        let mut mask: Vec<i64> = encoding
            .get_attention_mask()
            .iter()
            .map(|&x| x as i64)
            .collect();

        if ids.is_empty() {
            return Err("chuoi rong sau khi tokenize".to_string());
        }
        ids.truncate(MAX_TOKENS);
        mask.truncate(MAX_TOKENS);

        let seq = ids.len();
        let ids_tensor = Value::from_array(([1usize, seq], ids))
            .map_err(|e| format!("Failed to build input_ids tensor: {}", e))?;
        let mask_tensor = Value::from_array(([1usize, seq], mask.clone()))
            .map_err(|e| format!("Failed to build attention_mask tensor: {}", e))?;

        let mut inputs = ort::inputs![
            "input_ids" => ids_tensor,
            "attention_mask" => mask_tensor,
        ];
        // Câu văn đơn lẻ ⇒ segment 0 cho mọi token. Chỉ cấp khi model khai báo,
        // vì bản export không có input này sẽ từ chối input thừa.
        if self.needs_token_type_ids {
            let tti = Value::from_array(([1usize, seq], vec![0i64; seq]))
                .map_err(|e| format!("Failed to build token_type_ids tensor: {}", e))?;
            inputs.push(("token_type_ids".into(), tti.into()));
        }

        let outputs = self
            .session
            .run(inputs)
            .map_err(|e| format!("Embedding ONNX run failed: {}", e))?;

        // Lấy output đầu tiên: tên khác nhau giữa các bản export
        // (last_hidden_state / token_embeddings / output_0). Giữ `first` sống
        // riêng vì `try_extract_tensor` mượn từ nó.
        let first = outputs
            .iter()
            .next()
            .ok_or("model embedding khong tra ve output nao")?
            .1;
        let (shape, data) = first
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("Failed to extract embedding output: {}", e))?;

        let hidden = *shape.last().ok_or("output embedding khong co chieu nao")? as usize;
        if hidden != EMBEDDING_DIM {
            return Err(format!(
                "model embedding tra ve {} chieu nhung he thong can {}. \
                 Bang vec_idx khai cung int8[{}] — hay dung model 384 chieu \
                 (vi du intfloat/multilingual-e5-small).",
                hidden, EMBEDDING_DIM, EMBEDDING_DIM
            ));
        }

        let pooled = mean_pool(data, &mask, hidden)?;
        Ok(l2_normalize(pooled))
    }
}

/// Mean-pooling theo attention mask: chỉ tính token thật, bỏ padding.
///
/// Tách riêng khỏi `embed_raw` để test được mà không cần nạp model ONNX —
/// đây là phần logic dễ sai nhất và cũng là phần duy nhất kiểm được offline.
pub fn mean_pool(data: &[f32], mask: &[i64], hidden: usize) -> Result<Vec<f32>, String> {
    if hidden == 0 {
        return Err("hidden size = 0".to_string());
    }
    if !data.len().is_multiple_of(hidden) {
        return Err(format!(
            "kich thuoc output {} khong chia het cho hidden {}",
            data.len(),
            hidden
        ));
    }
    let seq = data.len() / hidden;
    if seq == 0 {
        return Err("output khong co token nao".to_string());
    }

    let mut sum = vec![0.0f32; hidden];
    let mut kept = 0usize;
    for t in 0..seq {
        // mask ngắn hơn output (hoặc thiếu) thì coi như token thật.
        if mask.get(t).copied().unwrap_or(1) == 0 {
            continue;
        }
        kept += 1;
        let base = t * hidden;
        for h in 0..hidden {
            sum[h] += data[base + h];
        }
    }

    // Toàn bộ bị mask thì lấy trung bình tất cả, còn hơn trả vector 0.
    if kept == 0 {
        for t in 0..seq {
            let base = t * hidden;
            for h in 0..hidden {
                sum[h] += data[base + h];
            }
        }
        kept = seq;
    }

    let inv = 1.0 / kept as f32;
    for v in sum.iter_mut() {
        *v *= inv;
    }
    Ok(sum)
}

/// Chuẩn hoá L2. `vec_quantize_int8(?, 'unit')` của sqlite-vec giả định giá trị
/// nằm trong [-1, 1], nên bước này là BẮT BUỘC chứ không phải tuỳ chọn.
pub fn l2_normalize(mut v: Vec<f32>) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        let inv = 1.0 / norm;
        for x in v.iter_mut() {
            *x *= inv;
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mean_pool_bo_qua_token_bi_mask() {
        // 3 token, hidden = 2; token cuối bị mask
        let data = vec![1.0, 1.0, 3.0, 3.0, 100.0, 100.0];
        let mask = vec![1i64, 1, 0];
        let pooled = mean_pool(&data, &mask, 2).unwrap();
        assert_eq!(pooled, vec![2.0, 2.0], "token bi mask khong duoc tinh vao");
    }

    #[test]
    fn mean_pool_khong_co_mask_thi_tinh_het() {
        let data = vec![1.0, 1.0, 3.0, 3.0];
        let pooled = mean_pool(&data, &[], 2).unwrap();
        assert_eq!(
            pooled,
            vec![2.0, 2.0],
            "mask rong = coi tat ca la token that"
        );
    }

    #[test]
    fn mean_pool_toan_bo_bi_mask_thi_khong_tra_vector_0() {
        let data = vec![2.0, 4.0, 6.0, 8.0];
        let pooled = mean_pool(&data, &[0i64, 0], 2).unwrap();
        assert_eq!(
            pooled,
            vec![4.0, 6.0],
            "phai lay trung binh tat ca thay vi vector 0"
        );
    }

    #[test]
    fn mean_pool_bat_loi_kich_thuoc_le() {
        assert!(
            mean_pool(&[1.0, 2.0, 3.0], &[1], 2).is_err(),
            "3 khong chia het cho 2"
        );
        assert!(mean_pool(&[], &[], 2).is_err(), "output rong");
        assert!(mean_pool(&[1.0], &[1], 0).is_err(), "hidden = 0");
    }

    #[test]
    fn l2_normalize_cho_ra_do_dai_1() {
        let v = l2_normalize(vec![3.0, 4.0]);
        assert!((v[0] - 0.6).abs() < 1e-6);
        assert!((v[1] - 0.8).abs() < 1e-6);
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-6);
    }

    #[test]
    fn l2_normalize_vector_0_khong_chia_cho_0() {
        let v = l2_normalize(vec![0.0, 0.0, 0.0]);
        assert_eq!(
            v,
            vec![0.0, 0.0, 0.0],
            "vector 0 phai giu nguyen, khong NaN"
        );
        assert!(v.iter().all(|x| x.is_finite()));
    }

    #[test]
    fn l2_normalize_giu_moi_gia_tri_trong_khoang_don_vi() {
        // vec_quantize_int8(_, 'unit') gia dinh [-1, 1]
        let v = l2_normalize(vec![100.0, -250.0, 7.0, -3.0]);
        assert!(
            v.iter().all(|x| *x >= -1.0 && *x <= 1.0),
            "phai nam trong [-1,1]"
        );
    }

    #[test]
    fn thieu_model_thi_bao_loi_co_huong_khac_phuc() {
        let err = match EmbeddingEngine::load(Path::new("khong-ton-tai-abc-xyz")) {
            Err(e) => e,
            Ok(_) => panic!("thu muc khong ton tai ma van nap duoc model?"),
        };
        assert!(
            err.contains("multilingual-e5-small"),
            "phai goi y model cu the: {}",
            err
        );
        assert!(
            err.contains("LIVA_EMBEDDING_MODEL_DIR"),
            "phai neu cach doi duong dan: {}",
            err
        );
    }

    /// Chỉ chạy khi model thật có trên đĩa; trên máy CI/dev chưa tải thì bỏ qua.
    #[test]
    fn embed_that_khi_co_model() {
        let dir = resolve_model_dir();
        if !dir.join("model.onnx").exists() {
            eprintln!("bo qua: chua co model embedding tai {:?}", dir);
            return;
        }
        let eng = EmbeddingEngine::load(&dir).expect("nap model embedding");
        assert_eq!(
            eng.model_id(),
            default_embedding_model_id(),
            "model mặc định trên đĩa phải khớp tên + SHA-256 trong data/models-manifest.json"
        );
        assert_eq!(active_embedding_model_id(), eng.model_id());

        let a = eng.embed_passage("con mèo đang ngủ trên ghế").unwrap();
        assert_eq!(a.len(), EMBEDDING_DIM);
        let norm = a.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-3, "phai duoc chuan hoa L2");

        // Câu gần nghĩa phải giống hơn câu lạc đề.
        let gan = eng.embed_query("mèo nằm trên ghế").unwrap();
        let xa = eng.embed_query("giá cổ phiếu hôm nay").unwrap();
        let cos = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(p, q)| p * q).sum::<f32>();
        assert!(
            cos(&a, &gan) > cos(&a, &xa),
            "cau gan nghia phai co diem cao hon cau lac de"
        );
    }

    #[test]
    fn embed_parallel_across_threads_without_deadlock() {
        let dir = resolve_model_dir();
        if !dir.join("model.onnx").exists() {
            return;
        }
        let engine = std::sync::Arc::new(EmbeddingEngine::load(&dir).expect("load engine"));

        let mut handles = Vec::new();
        for thread_idx in 0..8 {
            let eng = engine.clone();
            handles.push(std::thread::spawn(move || {
                let prompt = format!("câu hỏi kiểm thử song song số {}", thread_idx);
                let vec = eng.embed_query(&prompt).expect("embed query");
                assert_eq!(vec.len(), EMBEDDING_DIM);
            }));
        }

        for h in handles {
            h.join().expect("thread join failed");
        }
    }

    #[test]
    fn manifest_default_embedding_model_id_khop_manifest() {
        let id = default_embedding_model_id();
        let expected_sha = crate::artifact_trust::embedded_file_hash(EMBEDDING_MANIFEST_DEST)
            .expect("manifest must have models/embedding/model.onnx sha256");
        assert_eq!(
            id,
            format!("intfloat/multilingual-e5-small@{expected_sha}"),
            "định danh mặc định phải ghép tên model + SHA-256 từ data/models-manifest.json"
        );
    }

    #[test]
    fn compute_model_id_tu_file_tuy_chinh_va_doi_khi_noi_dung_doi() {
        let dir = std::env::temp_dir().join(format!(
            "liva_k56_custom_embed_int8_{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let onnx = dir.join("model.onnx");
        std::fs::write(&onnx, b"fake-onnx-bytes-v1").unwrap();

        let id1 = compute_model_id_from_file(&onnx).expect("compute v1");
        let sha1 = hex::encode(Sha256::digest(b"fake-onnx-bytes-v1"));
        assert!(
            id1.starts_with("custom:liva_k56_custom_embed_int8_"),
            "file ngoài manifest phải mang nhãn custom:<thư_mục>: {id1}"
        );
        assert!(
            id1.ends_with(&format!("@{sha1}")),
            "phải kết thúc bằng @<sha256> đúng của nội dung file: {id1}"
        );

        // Đổi nội dung (khác độ dài) phải tính lại SHA-256 mới, không dùng cache cũ.
        std::fs::write(&onnx, b"fake-onnx-bytes-v2-different-len").unwrap();
        let id2 = compute_model_id_from_file(&onnx).expect("compute v2");
        let sha2 = hex::encode(Sha256::digest(b"fake-onnx-bytes-v2-different-len"));
        assert_ne!(id1, id2);
        assert!(id2.ends_with(&format!("@{sha2}")));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
