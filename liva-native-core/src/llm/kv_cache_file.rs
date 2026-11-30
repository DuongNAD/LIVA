//! N16: Lưu KV của tiền tố persona ra đĩa để lần khởi động sau (và sau khi tráo
//! model) không phải prefill lại.
//!
//! Module này chỉ chứa phần thuần (khoá, dựng đường dẫn, quyết định dùng/bỏ
//! file) để test được mà không cần model. Việc gọi `state_seq_save_file` /
//! `state_seq_load_file` nằm ở `LlamaRouterManager::warm_up_prefix`.
//!
//! An toàn đường dẫn: tên file chỉ dựng từ thư mục dữ liệu của lõi cộng khoá
//! băm đã lọc về ký tự chữ-số; không lệnh IPC nào nhận tên file.

use llama_cpp_2::token::LlamaToken;
use std::path::{Path, PathBuf};

/// Nhãn kiểu KV trong khoá; phải khớp `with_type_k/with_type_v` ở `swap_model`.
pub const KV_TYPE_LABEL: &str = "Q8_0";

/// Đuôi file KV.
const FILE_EXT: &str = "kvseq";

/// Tên thư mục con chứa file KV trong thư mục dữ liệu.
const DIR_NAME: &str = "kv_cache";

/// Các thành phần định danh một bản KV; đổi một thành phần là khoá đổi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KvCacheKey {
    pub model_path: String,
    pub model_size: u64,
    pub model_mtime_secs: u64,
    /// Mã băm dãy token persona, xem [`hash_tokens`].
    pub persona_hash: String,
    pub kv_type: String,
    pub n_ctx: usize,
    pub crate_version: String,
}

impl KvCacheKey {
    /// Khoá băm (hex blake3, 64 ký tự) của mọi thành phần.
    pub fn digest(&self) -> String {
        let mut h = blake3::Hasher::new();
        let mut field = |s: &str| {
            // Tiền tố độ dài để các trường không dính vào nhau.
            h.update(&(s.len() as u64).to_le_bytes());
            h.update(s.as_bytes());
        };
        field(&self.model_path);
        field(&self.model_size.to_string());
        field(&self.model_mtime_secs.to_string());
        field(&self.persona_hash);
        field(&self.kv_type);
        field(&self.n_ctx.to_string());
        field(&self.crate_version);
        h.finalize().to_hex().to_string()
    }
}

/// Băm dãy token (id little-endian), có độ dài đi trước.
pub fn hash_tokens(tokens: &[LlamaToken]) -> String {
    let mut h = blake3::Hasher::new();
    h.update(&(tokens.len() as u64).to_le_bytes());
    for t in tokens {
        h.update(&t.0.to_le_bytes());
    }
    h.finalize().to_hex().to_string()
}

/// Bật/tắt theo `LIVA_KV_CACHE_FILE`: chỉ giá trị `0` (sau khi cắt khoảng trắng) là tắt.
pub fn enabled_from(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

/// Đọc biến môi trường `LIVA_KV_CACHE_FILE`.
pub fn enabled() -> bool {
    enabled_from(std::env::var("LIVA_KV_CACHE_FILE").ok().as_deref())
}

/// Thư mục chứa file KV: luôn nằm dưới thư mục dữ liệu của lõi.
pub fn cache_dir() -> PathBuf {
    crate::paths::data_dir().join(DIR_NAME)
}

/// Lọc khoá về ký tự ASCII chữ-số, tối đa 64 ký tự; rỗng thì thành `invalid`.
fn sanitize_key(key: &str) -> String {
    let s: String = key
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(64)
        .collect();
    if s.is_empty() {
        "invalid".to_string()
    } else {
        s
    }
}

/// Đường dẫn file KV cho một khoá. Kết quả luôn là `dir/<tên phẳng>.kvseq`,
/// dù khoá chứa `..`, `/`, `\` hay ký tự lạ.
pub fn cache_path_in(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{}.{FILE_EXT}", sanitize_key(key)))
}

/// Đường dẫn file tạm khi ghi (đổi tên sang file đích sau khi ghi xong).
pub fn temp_path_in(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{}.tmp", sanitize_key(key)))
}

/// Quyết định sau khi nạp file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadDecision {
    /// Dãy token nạp được trùng đúng tiền tố persona: dùng `n` token KV đã nạp.
    Use(usize),
    /// Không trùng (hoặc rỗng): xoá file và warm-up như thường.
    Discard,
}

/// So dãy token đọc từ file với tiền tố persona vừa token hoá. Chỉ trùng
/// tuyệt đối mới dùng; mọi khác biệt (kể cả dài hơn/ngắn hơn) là bỏ.
pub fn decide_loaded(expected: &[LlamaToken], loaded: &[LlamaToken]) -> LoadDecision {
    if !expected.is_empty() && loaded == expected {
        LoadDecision::Use(loaded.len())
    } else {
        LoadDecision::Discard
    }
}

/// Dựng khoá từ model đang nạp; trả `None` nếu không đọc được metadata model
/// (khi đó bỏ qua cache, không phải lỗi).
pub fn key_for_model(model_path: &Path, tokens: &[LlamaToken], n_ctx: usize) -> Option<KvCacheKey> {
    let meta = std::fs::metadata(model_path).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some(KvCacheKey {
        model_path: model_path.to_string_lossy().into_owned(),
        model_size: meta.len(),
        model_mtime_secs: mtime,
        persona_hash: hash_tokens(tokens),
        kv_type: KV_TYPE_LABEL.to_string(),
        n_ctx,
        crate_version: env!("CARGO_PKG_VERSION").to_string(),
    })
}
