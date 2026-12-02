use llama_cpp_2::context::LlamaContext;
use llama_cpp_2::context::params::{KvCacheType, LlamaContextParams};
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::model::AddBos;
use llama_cpp_2::model::LlamaModel;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::mtmd::{
    MtmdBitmap, MtmdContext, MtmdContextParams, MtmdInputText, mtmd_default_marker,
};
use llama_cpp_2::token::LlamaToken;
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Lỗi khi CHƯA có model nào được nạp.
///
/// Tách thành hằng số vì nó **không phải lỗi** theo nghĩa người dùng: router
/// được nạp bất đồng bộ lúc boot (`boot.rs`), nên mọi câu hỏi tới trong cửa sổ
/// đó đều rơi vào đây. Nơi hiển thị **phải phân biệt được** nó với hỏng thật —
/// gộp chung sẽ nói với người dùng rằng hệ thống lỗi trong khi nó chỉ đang khởi
/// động, và đó đúng là chuyện đã xảy ra ngày 02/08/2026 sau khi đổi router sang
/// một model 4,2 GB.
///
/// So khớp bằng hằng số này, đừng gõ lại chuỗi: nơi sinh và nơi phân loại mà
/// trôi khỏi nhau thì thông điệp lại âm thầm sai như cũ.
pub const ERR_NO_MODEL: &str = "No model loaded";

/// Image input for [`LlamaRouterManager::answer_with_image`].
pub enum VisionImage<'a> {
    /// Raw RGB pixels (`width*height*3` bytes), e.g. from a screen capture.
    Rgb {
        width: u32,
        height: u32,
        data: &'a [u8],
    },
    /// Encoded file bytes (PNG/JPG/BMP…), decoded by llama.cpp's stb_image.
    Encoded(&'a [u8]),
}

static GLOBAL_BACKEND: OnceLock<Result<LlamaBackend, String>> = OnceLock::new();

pub fn try_get_backend() -> Result<&'static LlamaBackend, String> {
    GLOBAL_BACKEND
        .get_or_init(|| {
            LlamaBackend::init()
                .map_err(|e| format!("Failed to initialize llama.cpp backend: {:?}", e))
        })
        .as_ref()
        .map_err(|e| e.clone())
}

pub fn get_backend() -> Result<&'static LlamaBackend, String> {
    try_get_backend()
}

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static GLOBAL_LLM_IS_GENERATING: AtomicBool = AtomicBool::new(false);
/// Bộ đếm vé huỷ theo lượt. Tách thành struct để test thuần dùng bộ đếm riêng.
pub struct CancelTickets {
    /// Số thứ tự vé đã cấp gần nhất (vé đầu tiên là 1).
    last_issued: AtomicU64,
    /// Mọi vé có số <= mốc này đều đã bị huỷ.
    cancel_upto: AtomicU64,
}

impl CancelTickets {
    pub const fn new() -> Self {
        Self {
            last_issued: AtomicU64::new(0),
            cancel_upto: AtomicU64::new(0),
        }
    }

    pub fn issue(&self) -> u64 {
        self.last_issued.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn is_cancelled(&self, ticket: u64) -> bool {
        ticket <= self.cancel_upto.load(Ordering::SeqCst)
    }

    pub fn cancel_all_issued(&self) {
        let upto = self.last_issued.load(Ordering::SeqCst);
        self.cancel_upto.fetch_max(upto, Ordering::SeqCst);
    }
}

impl Default for CancelTickets {
    fn default() -> Self {
        Self::new()
    }
}

static GLOBAL_TICKETS: CancelTickets = CancelTickets::new();

/// Khoá chung cho mọi test chạm bộ đếm vé toàn cục (chống chạy song song làm nhiễu).
#[cfg(test)]
pub(crate) static CANCEL_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

thread_local! {
    /// Vé đã cấp sẵn cho lượt sắp vào guard trên luồng này (xem `adopt_turn_ticket`).
    static PENDING_TICKET: Cell<Option<u64>> = const { Cell::new(None) };
    /// Vé của lượt đang giữ engine trên luồng này.
    static CURRENT_TICKET: Cell<Option<u64>> = const { Cell::new(None) };
    /// Độ sâu lồng của `GeneratingGuard` trên luồng này.
    static GUARD_DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// Cấp vé tăng dần cho một lượt ngay khi nhận request, trước khi chờ khoá engine.
pub fn issue_turn_ticket() -> u64 {
    GLOBAL_TICKETS.issue()
}

/// Vé này đã bị `request_cancel()` huỷ chưa.
pub fn is_ticket_cancelled(ticket: u64) -> bool {
    GLOBAL_TICKETS.is_cancelled(ticket)
}

/// Giao vé đã cấp cho luồng hiện tại; `GeneratingGuard::enter` ngoài cùng sẽ dùng vé này.
/// Scope trả về xoá vé chưa dùng khi rơi.
pub fn adopt_turn_ticket(ticket: u64) -> TicketScope {
    PENDING_TICKET.with(|c| c.set(Some(ticket)));
    TicketScope
}

pub struct TicketScope;

impl Drop for TicketScope {
    fn drop(&mut self) {
        PENDING_TICKET.with(|c| c.set(None));
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LlmActiveMetadata {
    pub model_path: String,
    pub model_loaded: bool,
    pub n_ctx: usize,
    pub n_gpu_layers: u32,
    pub is_generating: bool,
}

impl Default for LlmActiveMetadata {
    fn default() -> Self {
        Self {
            model_path: String::new(),
            model_loaded: false,
            n_ctx: 4096,
            n_gpu_layers: 0,
            is_generating: false,
        }
    }
}

static GLOBAL_ACTIVE_METADATA: std::sync::RwLock<Option<LlmActiveMetadata>> =
    std::sync::RwLock::new(None);

pub fn is_generating() -> bool {
    GLOBAL_LLM_IS_GENERATING.load(Ordering::Relaxed)
}

pub fn set_generating(val: bool) {
    GLOBAL_LLM_IS_GENERATING.store(val, Ordering::SeqCst);
    if let Ok(mut guard) = GLOBAL_ACTIVE_METADATA.write() {
        if let Some(meta) = guard.as_mut() {
            meta.is_generating = val;
        }
    }
}

/// Lượt đang giữ engine (trên luồng này) có bị huỷ không. Ngoài guard thì luôn `false`.
pub fn is_cancel_requested() -> bool {
    CURRENT_TICKET
        .with(|c| c.get())
        .is_some_and(is_ticket_cancelled)
}

/// Huỷ mọi lượt đã được cấp vé tới thời điểm này (kể cả lượt đang xếp hàng).
pub fn request_cancel() {
    GLOBAL_TICKETS.cancel_all_issued();
}

pub fn update_active_metadata(
    model_path: &str,
    model_loaded: bool,
    n_ctx: usize,
    n_gpu_layers: u32,
) {
    if let Ok(mut guard) = GLOBAL_ACTIVE_METADATA.write() {
        *guard = Some(LlmActiveMetadata {
            model_path: model_path.to_string(),
            model_loaded,
            n_ctx,
            n_gpu_layers,
            is_generating: is_generating(),
        });
    }
}

pub fn get_active_metadata() -> LlmActiveMetadata {
    if let Ok(guard) = GLOBAL_ACTIVE_METADATA.read() {
        if let Some(meta) = guard.as_ref() {
            let mut res = meta.clone();
            res.is_generating = is_generating();
            return res;
        }
    }
    LlmActiveMetadata {
        model_path: crate::paths::configured_router_model_path()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
        model_loaded: false,
        n_ctx: 4096,
        n_gpu_layers: 0,
        is_generating: is_generating(),
    }
}

pub struct GeneratingGuard;

impl GeneratingGuard {
    pub fn enter() -> Self {
        set_generating(true);
        let depth = GUARD_DEPTH.with(|d| {
            let v = d.get();
            d.set(v + 1);
            v
        });
        if depth == 0 {
            let ticket = PENDING_TICKET
                .with(|c| c.take())
                .unwrap_or_else(issue_turn_ticket);
            CURRENT_TICKET.with(|c| c.set(Some(ticket)));
        }
        Self
    }
}

impl Drop for GeneratingGuard {
    fn drop(&mut self) {
        let depth = GUARD_DEPTH.with(|d| {
            let v = d.get().saturating_sub(1);
            d.set(v);
            v
        });
        if depth == 0 {
            CURRENT_TICKET.with(|c| c.set(None));
        }
        set_generating(false);
    }
}

pub struct LlamaEngine {
    // Declaring context (and the multimodal ctx) before model ensures they are
    // dropped first, preventing dangling references into the model.
    pub context: LlamaContext<'static>,
    /// Multimodal (vision) context, built lazily from the configured mmproj on
    /// the first `answer_with_image` call. `None` for text-only models.
    pub mtmd: Option<MtmdContext>,
    pub model: LlamaModel,
}

unsafe impl Send for LlamaEngine {}
unsafe impl Sync for LlamaEngine {}

/// Lý do vòng sinh token dừng lại.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum StopReason {
    /// Model sinh token kết thúc lượt (EOG / `<end_of_turn>`).
    EndOfTurn,
    /// Đạt trần số token sinh (`max_new_tokens`).
    MaxTokens,
    /// Callback trả `false` (client ngắt kết nối, stream đóng…).
    CallbackStopped,
    /// Vượt giới hạn byte thô (`100_000 byte`) hoặc token > `n_ctx * 2`.
    ByteLimit,
}

#[derive(Debug, Clone)]
pub struct CompletionOutput {
    pub text: String,
    pub prompt_tokens: usize,
    pub completion_tokens: usize,
    pub stop_reason: StopReason,
    /// Số token đầu prompt được dùng lại từ KV cache (`common_len` sau khi kẹp).
    pub reused_prefix_tokens: usize,
    /// Thời gian prefill phần đuôi (ms), đo bằng `Instant` quanh `decode`;
    /// `None` khi đường sinh không có bước prefill riêng (vision).
    pub prefill_ms: Option<u64>,
    /// ID các lát ngữ cảnh bị ngân sách bỏ (nhãn do bộ dựng prompt đặt, dạng
    /// `turn_N`/`msg_N`, không chứa lời người dùng). Rỗng = có ngân sách mà
    /// không bỏ lát nào, hoặc đường sinh không đi qua ngân sách (vision).
    pub dropped_slice_ids: Vec<String>,
}

/// Độ dài tiền tố chung của hai dãy token.
fn common_prefix_len<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    a.iter().zip(b.iter()).take_while(|(x, y)| x == y).count()
}

/// Số token KV được dùng lại: tiền tố chung, kẹp `len - 1` để luôn còn ít nhất
/// một token prefill (logits của token cuối phải được tính mới từ chính prompt này;
/// nếu không, `sample(-1)` đọc logits còn sót của lượt trước).
fn reusable_prefix_len<T: PartialEq>(last: &[T], prompt: &[T]) -> usize {
    common_prefix_len(last, prompt).min(prompt.len().saturating_sub(1))
}

/// Chuỗi lỗi khi lượt sinh bị huỷ (`turn_record::classify_error` khớp "requested by user").
const ERR_LLM_CANCELLED: &str = "LLM generation cancelled: requested by user";

// `llama_print_system_info` nằm trong `llama.h`; crate `llama-cpp-2` 0.1.156 không có bọc
// an toàn và không re-export `llama_cpp_sys_2`, còn `llama-cpp-sys-2` đã link sẵn symbol.
unsafe extern "C" {
    fn llama_print_system_info() -> *const std::ffi::c_char;
}

/// Chuỗi thông tin hệ thống của llama.cpp (cờ ISA: AVX2, AVX512, …), rỗng nếu không lấy được.
fn llama_system_info() -> String {
    // SAFETY: hàm không nhận tham số; trả con trỏ tới chuỗi C tĩnh, kết thúc NUL, sống suốt
    // tiến trình (llama.cpp giữ trong `static std::string`). Chỉ đọc, không giải phóng.
    let raw = unsafe {
        let ptr = llama_print_system_info();
        if ptr.is_null() {
            return String::new();
        }
        std::ffi::CStr::from_ptr(ptr).to_string_lossy().into_owned()
    };
    normalize_system_info(&raw)
}

/// Gộp khoảng trắng/xuống dòng của chuỗi hệ thống thành một dòng gọn để ghi log.
fn normalize_system_info(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Ghi một dòng `info` sau khi nạp model: thông tin hệ thống llama.cpp cùng số luồng và cỡ batch.
fn log_load_system_info(context: &LlamaContext<'_>, n_threads: i32, n_threads_batch: i32) {
    tracing::info!(
        llama_system_info = %llama_system_info(),
        n_threads,
        n_threads_batch,
        n_batch = context.n_batch(),
        n_ubatch = context.n_ubatch(),
        "llama.cpp: thông tin hệ thống sau khi nạp model"
    );
}

/// Cỡ khúc prefill thực dùng: `n_ubatch`, về `n_batch` nếu bằng 0 hoặc lớn hơn `n_batch`.
/// Luôn >= 1.
fn effective_ubatch(n_ubatch: usize, n_batch: usize) -> usize {
    let n_batch = n_batch.max(1);
    if n_ubatch == 0 || n_ubatch > n_batch {
        n_batch
    } else {
        n_ubatch
    }
}

/// Chia đoạn token tuyệt đối `start..start + len` thành các khúc liên tiếp, mỗi khúc
/// tối đa `ubatch` token (`ubatch = 0` coi như 1 để không lặp vô hạn). Đuôi rỗng → không khúc.
fn prefill_chunks(start: usize, len: usize, ubatch: usize) -> Vec<std::ops::Range<usize>> {
    let step = ubatch.max(1);
    let end = start + len;
    let mut chunks = Vec::with_capacity(len.div_ceil(step));
    let mut s = start;
    while s < end {
        let e = (s + step).min(end);
        chunks.push(s..e);
        s = e;
    }
    chunks
}

/// Chỉ token cuối của khúc cuối cần logits.
fn chunk_wants_logits(
    chunk_idx: usize,
    chunk_count: usize,
    pos_in_chunk: usize,
    chunk_len: usize,
) -> bool {
    chunk_idx + 1 == chunk_count && pos_in_chunk + 1 == chunk_len
}

/// Độ dài `last_tokens` hợp lệ sau khi dừng trước khúc `done` (đã decode xong `done` khúc):
/// là điểm cuối khúc `done - 1`, hoặc `common_len` nếu chưa khúc nào xong.
fn prefilled_len_after(common_len: usize, chunks: &[std::ops::Range<usize>], done: usize) -> usize {
    match done.checked_sub(1).and_then(|i| chunks.get(i)) {
        Some(r) => r.end,
        None => common_len,
    }
}

/// Prefill `tokens[common_len..]` theo khúc, giữ `last_tokens` khớp phần KV đã decode.
/// Trả chỉ số logits (trong batch của khúc cuối) của token cuối, hoặc -1 nếu đuôi rỗng.
/// Lỗi huỷ dùng cùng chuỗi với vòng sinh; lỗi decode ở khúc k xoá KV từ đầu khúc k.
pub fn prefill_tail(
    context: &mut LlamaContext,
    last_tokens: &mut Vec<LlamaToken>,
    tokens: &[LlamaToken],
    common_len: usize,
    decode_err: &str,
) -> Result<i32, String> {
    prefill_tail_with(
        context,
        last_tokens,
        tokens,
        common_len,
        decode_err,
        &is_cancel_requested,
    )
}

/// Như [`prefill_tail`] nhưng cờ huỷ do người gọi cấp (N25: prefill trước có cờ
/// riêng, không dùng vé của lượt thật). Cờ được hỏi trước MỖI khúc `n_ubatch`
/// nên dừng chậm nhất sau một khúc.
pub fn prefill_tail_with(
    context: &mut LlamaContext,
    last_tokens: &mut Vec<LlamaToken>,
    tokens: &[LlamaToken],
    common_len: usize,
    decode_err: &str,
    should_cancel: &dyn Fn() -> bool,
) -> Result<i32, String> {
    let ubatch = effective_ubatch(context.n_ubatch() as usize, context.n_batch() as usize);
    let chunks = prefill_chunks(common_len, tokens.len().saturating_sub(common_len), ubatch);
    last_tokens.truncate(common_len);
    let mut last_idx = -1;
    for (k, range) in chunks.iter().enumerate() {
        if should_cancel() {
            tracing::info!("Prefill cancelled after {k}/{} chunks", chunks.len());
            debug_assert_eq!(
                last_tokens.len(),
                prefilled_len_after(common_len, &chunks, k)
            );
            return Err(ERR_LLM_CANCELLED.to_string());
        }
        let chunk = &tokens[range.clone()];
        let mut batch = llama_cpp_2::llama_batch::LlamaBatch::new(chunk.len(), 1);
        for (i, token) in chunk.iter().enumerate() {
            let pos = (range.start + i) as i32;
            batch
                .add(
                    *token,
                    pos,
                    &[0],
                    chunk_wants_logits(k, chunks.len(), i, chunk.len()),
                )
                .map_err(|e| format!("Failed to add token: {:?}", e))?;
        }
        if let Err(e) = context.decode(&mut batch) {
            if context.clear_kv_cache_seq(Some(0), Some(range.start as u32), None) == Ok(true) {
                last_tokens.truncate(range.start);
            } else {
                // R4-4: không cắt được → xoá hết để `last_tokens` khớp KV thật.
                context.clear_kv_cache();
                last_tokens.clear();
            }
            return Err(format!("{decode_err}: {:?}", e));
        }
        last_tokens.extend_from_slice(chunk);
        last_idx = chunk.len() as i32 - 1;
    }
    Ok(last_idx)
}

/// N25: dấu vết các lần prefill trước của cùng một lượt nghe còn nằm trong KV.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AheadMark {
    /// Số token KV đã được dùng lại TRƯỚC lần prefill trước ĐẦU TIÊN của lượt nghe
    /// (không nhờ prefill trước).
    pub baseline_reused: usize,
    /// Độ dài `last_tokens` khi lần prefill trước gần nhất kết thúc (hoặc bị huỷ).
    pub end_len: usize,
    /// Lúc ghi dấu vết lần gần nhất; quá cũ thì coi là của lượt khác.
    pub at: std::time::Instant,
}

/// Dấu vết cũ hơn mức này không còn được gán cho lượt sinh kế tiếp.
pub const AHEAD_MARK_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(30);

/// Ghép dấu vết lần prefill trước mới vào dấu vết còn hiệu lực: giữ
/// `baseline_reused` của lần đầu (lần sau đã tính cả phần lần đầu để lại), chỉ
/// cập nhật `end_len`. Dấu vết quá cũ thì bắt đầu lại.
pub fn merge_ahead_mark(
    prev: Option<AheadMark>,
    baseline_reused: usize,
    end_len: usize,
    now: std::time::Instant,
) -> AheadMark {
    let baseline_reused = match prev {
        Some(p) if now.saturating_duration_since(p.at) <= AHEAD_MARK_MAX_AGE => p.baseline_reused,
        _ => baseline_reused,
    };
    AheadMark {
        baseline_reused,
        end_len,
        at: now,
    }
}

/// Báo cáo một lần prefill trước.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrefillAheadReport {
    pub prompt_tokens: usize,
    /// Số token thực sự decode lần này (không tính phần KV có sẵn).
    pub prefilled_tokens: usize,
    pub elapsed_ms: u64,
    pub cancelled: bool,
}

/// Số token lượt thật dùng lại NHỜ prefill trước: phần tiền tố chung thực tế,
/// kẹp bởi chỗ prefill trước kết thúc, trừ phần vốn đã dùng lại được.
pub fn ahead_reuse_gain(mark: AheadMark, real_common: usize) -> usize {
    real_common
        .min(mark.end_len)
        .saturating_sub(mark.baseline_reused)
}

/// Một dòng log mỗi lượt sinh, có trường tên để `grep`.
fn log_llm_turn(o: &CompletionOutput, n_ctx: usize, dropped_slice_ids: &[String]) {
    let fields = llm_turn_fields(o, n_ctx, dropped_slice_ids);
    tracing::info!(
        n_ctx = fields.n_ctx,
        prompt_tokens = fields.prompt_tokens,
        reused_prefix_tokens = fields.reused_prefix_tokens,
        prefill_tokens = fields.prefill_tokens,
        prefill_ms = ?o.prefill_ms,
        completion_tokens = fields.completion_tokens,
        dropped_slice_ids = ?fields.dropped_slice_ids,
        stop_reason = ?o.stop_reason,
        "llm turn"
    );
}

/// Các trường số/danh sách của dòng `"llm turn"`, tách ra để test được.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LlmTurnFields {
    n_ctx: usize,
    prompt_tokens: usize,
    reused_prefix_tokens: usize,
    prefill_tokens: usize,
    completion_tokens: usize,
    dropped_slice_ids: Vec<String>,
}

fn llm_turn_fields(
    o: &CompletionOutput,
    n_ctx: usize,
    dropped_slice_ids: &[String],
) -> LlmTurnFields {
    LlmTurnFields {
        n_ctx,
        prompt_tokens: o.prompt_tokens,
        reused_prefix_tokens: o.reused_prefix_tokens,
        prefill_tokens: o.prompt_tokens.saturating_sub(o.reused_prefix_tokens),
        completion_tokens: o.completion_tokens,
        dropped_slice_ids: dropped_slice_ids.to_vec(),
    }
}

/// Token hoá tiền tố persona đúng như warm-up (`compile_prompt` +
/// `AddBos::Always`): dựng một prompt thật với câu người dùng là một dấu mốc, rồi
/// cắt ngay trước dấu mốc — phần còn lại đúng là thứ mọi prompt sau này đều mở
/// đầu bằng. Dùng chung cho `warm_up_prefix` và công cụ đo `kv_snapshot_probe`.
pub fn persona_prefix_tokens(
    model: &LlamaModel,
    system_prompt: &str,
) -> Result<Vec<LlamaToken>, String> {
    const MOC: &str = "\u{E000}";
    let compiled = super::prompt::compile_prompt(&[
        super::ChatMessage {
            role: "system".to_string(),
            content: system_prompt.to_string(),
        },
        super::ChatMessage {
            role: "user".to_string(),
            content: MOC.to_string(),
        },
    ])?;
    let prefix = compiled
        .split(MOC)
        .next()
        .ok_or("warm-up: không dựng được tiền tố prompt")?;
    model
        .str_to_token(prefix, AddBos::Always)
        .map_err(|e| format!("StringToTokenError: {:?}", e))
}

/// Tham số nạp model dùng cho tráo/đường lui.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SwapLoadParams {
    n_ctx: usize,
    n_gpu_layers: u32,
    vocab_only: bool,
}

/// Thời gian không thử tráo tự động lại sau khi tráo lỗi (đã lui về model cũ).
const SWAP_FAILURE_BACKOFF: std::time::Duration = std::time::Duration::from_secs(60);

/// Kết quả quyết định tráo (trường hợp cả hai lỗi là `Err`).
#[derive(Debug, PartialEq, Eq)]
pub enum SwapOutcome {
    /// Model đích đã nạp vào `slot`.
    Target,
    /// Đích lỗi (kèm lý do); model cũ đã nạp lại vào `slot`.
    RolledBack(String),
}

/// Logic quyết định tráo có đường lui, tách khỏi llama để test không cần GGUF.
/// Model cũ phải đã được giải phóng trước khi gọi (không giữ hai model cùng lúc).
/// Nạp đích; lỗi thì nạp lại `prev`; cả hai lỗi ⇒ `slot` rỗng và `Err` nêu cả hai lý do.
fn swap_with_fallback<E>(
    slot: &mut Option<E>,
    target_path: &Path,
    target_params: &SwapLoadParams,
    prev: Option<(&Path, &SwapLoadParams)>,
    mut load: impl FnMut(&Path, &SwapLoadParams) -> Result<E, String>,
) -> Result<SwapOutcome, String> {
    *slot = None;
    let target_err = match load(target_path, target_params) {
        Ok(e) => {
            *slot = Some(e);
            return Ok(SwapOutcome::Target);
        }
        Err(e) => e,
    };
    let Some((prev_path, prev_params)) = prev else {
        return Err(format!(
            "Nạp model đích {target_path:?} thất bại: {target_err}; không có model cũ để khôi phục"
        ));
    };
    match load(prev_path, prev_params) {
        Ok(e) => {
            *slot = Some(e);
            Ok(SwapOutcome::RolledBack(target_err))
        }
        Err(prev_err) => Err(format!(
            "Nạp model đích {target_path:?} thất bại: {target_err}; nạp lại model cũ {prev_path:?} cũng thất bại: {prev_err}"
        )),
    }
}

/// N16b: Warm-up persona có bật không, theo giá trị `LIVA_LLM_WARMUP` (đã đọc sẵn).
/// Giống `warm_up_router_prefix` ở lib.rs: chỉ `0` (sau khi cắt khoảng trắng) là tắt.
pub fn warmup_enabled(env_value: Option<&str>) -> bool {
    env_value.is_none_or(|v| v.trim() != "0")
}

/// N16b: Phần nối "tráo xong thì làm nóng lại", tách khỏi llama để test không cần GGUF.
/// Cả `Target` lẫn `RolledBack` đều làm KV trống nên dùng chung hàm này, gọi `warm_up` đúng một lần;
/// tắt bằng `LIVA_LLM_WARMUP=0` thì không gọi (trả `None`).
pub fn warm_up_after_swap(
    env_value: Option<&str>,
    warm_up: impl FnOnce() -> Result<usize, String>,
) -> Option<Result<usize, String>> {
    if !warmup_enabled(env_value) {
        return None;
    }
    Some(warm_up())
}

/// N27: Thao tác chụp/khôi phục KV của chuỗi chính; trait để test guard không cần model.
pub trait KvSeqOps {
    /// Kiểu bản chụp (với llama.cpp là bộ đệm bytes của `state_seq_get`).
    type Snap;
    /// Chụp KV chuỗi 0; trả bản chụp và số byte.
    fn kv_snapshot(&mut self) -> Result<(Self::Snap, usize), String>;
    /// Nạp lại bản chụp vào chuỗi 0 (đã xoá KV trước).
    fn kv_restore(&mut self, snap: &Self::Snap) -> Result<(), String>;
    /// Xoá toàn bộ KV.
    fn kv_clear(&mut self);
}

impl KvSeqOps for LlamaContext<'static> {
    type Snap = llama_cpp_2::context::session::SeqState;
    fn kv_snapshot(&mut self) -> Result<(Self::Snap, usize), String> {
        let snap = self
            .state_seq_get(
                0,
                llama_cpp_2::context::session::LlamaStateSeqFlags::empty(),
            )
            .map_err(|e| format!("state_seq_get: {e:?}"))?;
        let n = snap.byte_len();
        Ok((snap, n))
    }
    fn kv_restore(&mut self, snap: &Self::Snap) -> Result<(), String> {
        self.clear_kv_cache();
        self.state_seq_set(snap, 0)
            .map_err(|e| format!("state_seq_set: {e:?}"))
    }
    fn kv_clear(&mut self) {
        self.clear_kv_cache();
    }
}

/// N27: Bản chụp KV chuỗi chính cùng `last_tokens` và `warm_up_token_count` tại lúc chụp.
pub struct KvSaved<S> {
    pub snap: S,
    pub tokens: Vec<LlamaToken>,
    pub warm_up_token_count: usize,
    pub bytes: usize,
}

/// `LIVA_KV_SNAPSHOT=0` (hoặc `false`/`off`) tắt chụp KV; mặc định bật.
pub fn kv_snapshot_enabled_from(env_value: Option<&str>) -> bool {
    !matches!(
        env_value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "false" | "off")
    )
}

pub fn kv_snapshot_enabled() -> bool {
    kv_snapshot_enabled_from(std::env::var("LIVA_KV_SNAPSHOT").ok().as_deref())
}

/// Quyết định có chụp không: bật, không vocab-only, và KV chính đang có token để giữ.
pub fn should_snapshot(enabled: bool, vocab_only: bool, last_tokens_len: usize) -> bool {
    enabled && !vocab_only && last_tokens_len > 0
}

/// N27/N16: dãy token dựng khoá — `warm` token đầu (persona), hoặc toàn bộ
/// `tokens` khi `warm == 0`.
pub fn snapshot_key_tokens(tokens: &[LlamaToken], warm: usize) -> &[LlamaToken] {
    if warm == 0 {
        tokens
    } else {
        &tokens[..warm.min(tokens.len())]
    }
}

/// N27/N16: bản chụp còn dùng được không. Hai khoá cùng có thì phải bằng nhau;
/// thiếu khoá (không đọc được metadata model) thì theo `same_path_and_ctx`.
pub fn snapshot_still_valid(
    before: Option<&super::kv_cache_file::KvCacheKey>,
    after: Option<&super::kv_cache_file::KvCacheKey>,
    same_path_and_ctx: bool,
) -> bool {
    match (before, after) {
        (Some(b), Some(a)) => b == a,
        _ => same_path_and_ctx,
    }
}

/// N27h: kết cục xử lý bản chụp KV sau khi lời gọi phụ `f` trả về.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotAction {
    /// Model/ngữ cảnh/persona không đổi -> khôi phục bản chụp về KV + `last_tokens`.
    Restore,
    /// Persona đổi trong lời gọi phụ -> bỏ bản chụp, giữ nguyên KV và `last_tokens` mới.
    KeepNewPersona,
    /// Model hoặc `n_ctx` đổi -> bỏ bản chụp và xoá sạch KV cùng `last_tokens`.
    DiscardAndClear,
}

/// N27h: kiểm tra xem persona hiện tại sau lời gọi phụ `f` có khác persona đã chụp không.
///
/// - Nếu `warm_up_prefix` chạy trong `f` (`warmed_after` khác `warmed_before`, hoặc khác
///   `before_key_tokens` khi `warmed_before == None`), coi là đã đổi persona kể cả khi
///   persona mới là tiền tố ngắn hơn hoặc sau đó `f` có sinh thêm lượt phụ.
/// - Nếu `after_warm > 0`, tiền tố `after_last_tokens[..after_warm]` phải là tiền tố của
///   `before_key_tokens` (một lời gọi phụ thông thường dùng `reuse_prefix_with` chỉ có thể
///   kẹp `warm_up_token_count` xuống `common_len <= before_warm`, không thể đặt dãy token
///   persona khác).
pub fn persona_changed_in_side_call(
    before_key_tokens: &[LlamaToken],
    after_last_tokens: &[LlamaToken],
    after_warm: usize,
    warmed_before: Option<&[LlamaToken]>,
    warmed_after: Option<&[LlamaToken]>,
) -> bool {
    if let Some(after_w) = warmed_after {
        match warmed_before {
            Some(before_w) if before_w != after_w => return true,
            None if before_key_tokens != after_w => return true,
            _ => {}
        }
    }
    if after_warm == 0 {
        return false;
    }
    let prefix_len = after_warm.min(after_last_tokens.len());
    !before_key_tokens.starts_with(&after_last_tokens[..prefix_len])
}

/// N27h: quyết định khôi phục, giữ KV mới (đổi persona), hay xoá sạch (đổi model/`n_ctx`).
pub fn decide_snapshot_action(
    before: Option<&super::kv_cache_file::KvCacheKey>,
    after: Option<&super::kv_cache_file::KvCacheKey>,
    same_path_and_ctx: bool,
    persona_changed: bool,
) -> SnapshotAction {
    if !snapshot_still_valid(before, after, same_path_and_ctx) {
        return SnapshotAction::DiscardAndClear;
    }
    if persona_changed {
        return SnapshotAction::KeepNewPersona;
    }
    SnapshotAction::Restore
}

/// N27h: áp dụng [`SnapshotAction`] lên KV context, `last_tokens` và `warm_up_token_count`.
pub fn finish_kv_snapshot<C: KvSeqOps>(
    ctx: Option<&mut C>,
    saved: KvSaved<C::Snap>,
    last_tokens: &mut Vec<LlamaToken>,
    warm_up_token_count: &mut usize,
    action: SnapshotAction,
) {
    match (ctx, action) {
        (Some(c), SnapshotAction::Restore) => {
            restore_kv_snapshot(c, saved, last_tokens, warm_up_token_count);
        }
        (Some(_), SnapshotAction::KeepNewPersona) => {
            tracing::info!(
                "KV snapshot: persona đã đổi trong lời gọi phụ; bỏ bản chụp, giữ KV và last_tokens mới"
            );
        }
        (other, _) => {
            tracing::warn!("KV snapshot: model đã đổi hoặc không còn engine; bỏ bản chụp");
            if let Some(c) = other {
                c.kv_clear();
            }
            last_tokens.clear();
            *warm_up_token_count = 0;
        }
    }
}

/// Chụp KV; lỗi chụp chỉ `warn` và trả `None` (lời gọi phụ vẫn chạy như cũ).
pub fn take_kv_snapshot<C: KvSeqOps>(
    ctx: &mut C,
    last_tokens: &[LlamaToken],
    warm_up_token_count: usize,
) -> Option<KvSaved<C::Snap>> {
    let t0 = std::time::Instant::now();
    match ctx.kv_snapshot() {
        Ok((snap, bytes)) => {
            tracing::info!(
                "KV snapshot: chụp {bytes} byte ({} token) trong {:.2} ms",
                last_tokens.len(),
                t0.elapsed().as_secs_f64() * 1000.0
            );
            Some(KvSaved {
                snap,
                tokens: last_tokens.to_vec(),
                warm_up_token_count,
                bytes,
            })
        }
        Err(e) => {
            tracing::warn!("KV snapshot: không chụp được ({e}); bỏ qua chụp");
            None
        }
    }
}

/// Đưa KV về bản chụp. Lỗi → xoá KV, `last_tokens` rỗng, `warm_up_token_count` = 0
/// (lượt sau prefill lại): `last_tokens` không bao giờ khác nội dung KV thật.
pub fn restore_kv_snapshot<C: KvSeqOps>(
    ctx: &mut C,
    saved: KvSaved<C::Snap>,
    last_tokens: &mut Vec<LlamaToken>,
    warm_up_token_count: &mut usize,
) {
    let t0 = std::time::Instant::now();
    match ctx.kv_restore(&saved.snap) {
        Ok(()) => {
            tracing::info!(
                "KV snapshot: khôi phục {} byte trong {:.2} ms",
                saved.bytes,
                t0.elapsed().as_secs_f64() * 1000.0
            );
            *last_tokens = saved.tokens;
            *warm_up_token_count = saved.warm_up_token_count;
        }
        Err(e) => {
            tracing::warn!("KV snapshot: khôi phục lỗi ({e}); xoá KV, lượt sau prefill lại");
            ctx.kv_clear();
            last_tokens.clear();
            *warm_up_token_count = 0;
        }
    }
}

pub struct LlamaRouterManager {
    pub engine: Option<LlamaEngine>,
    pub n_ctx: usize,
    pub n_gpu_layers: u32,
    pub current_model_path: PathBuf,
    pub last_tokens: Vec<LlamaToken>,
    pub vocab_only: bool,
    /// Path to the vision projector (mmproj) GGUF for multimodal models; the
    /// `MtmdContext` is built lazily from it on the first vision request.
    pub mmproj_path: Option<PathBuf>,
    pub governor: super::expert_governor::ExpertSwapGovernor,
    /// Không thử tráo tự động trước mốc này (đặt sau khi tráo lỗi và đã lui).
    pub swap_backoff_until: Option<std::time::Instant>,
    /// N14: Có thể dời KV cache không? `true` chỉ khi `rope_type()` là `Norm`
    /// hoặc `NeoX`. Với `IMROPE` (Qwen3-VL), `kv_cache_seq_add` gây
    /// `GGML_ABORT` nên cờ này là `false`.
    pub can_shift_kv: bool,
    /// N14: Số token đã warm-up bằng [`Self::warm_up_prefix`]. Vị trí cắt của
    /// `prune_kv_cache` không được nhỏ hơn giá trị này, nếu không sẽ phá hỏng
    /// phần persona đã prefill.
    pub warm_up_token_count: usize,
    /// N14: Trần token sinh do request đặt (ví dụ `max_tokens` trong OpenAI
    /// API). Người gọi đặt trường này trong lúc giữ khoá, và
    /// `generate_completion` lấy ra bằng `take()` ngay đầu lượt sinh.
    pub request_max_tokens: Option<usize>,
    /// N25: dấu vết prefill trước; lượt sinh kế tiếp lấy ra (`take`) để log số
    /// token dùng lại nhờ nó.
    pub ahead_mark: Option<AheadMark>,
    /// N10e: id lát bị bỏ do ngân sách của lượt sắp sinh. Đường dựng theo ngân sách
    /// đặt trước khi gọi sinh; `generate_completion*` lấy ra (`take`) để log.
    pending_dropped_slice_ids: Vec<String>,
    /// N27h: dãy token persona gần nhất được làm nóng qua [`Self::warm_up_prefix`],
    /// dùng để phát hiện persona đổi trong [`Self::with_kv_snapshot`].
    warmed_persona_tokens: Option<Vec<LlamaToken>>,
}

unsafe impl Send for LlamaRouterManager {}
unsafe impl Sync for LlamaRouterManager {}

/// Số token chừa lại cho phần model sinh ra. Prompt cộng với ngần này phải nhỏ
/// hơn `n_ctx`, nếu không `generate_completion` từ chối ngay thay vì để
/// `decode()` hỏng giữa chừng.
pub const RESERVE_FOR_COMPLETION: usize = 512;

/// Số luồng CPU cho llama.cpp (sinh token, prefill và context đa phương thức).
///
/// `LIVA_LLM_THREADS` nếu đặt một số dương; không thì [`default_llm_threads`]
/// theo số luồng logic của máy.
pub fn llm_thread_count() -> i32 {
    let logical = std::thread::available_parallelism().map_or(8, |n| n.get());
    llm_thread_count_from(std::env::var("LIVA_LLM_THREADS").ok().as_deref(), logical)
}

/// Phần thuần của [`llm_thread_count`], tách ra để test không phải sửa biến môi trường.
pub fn llm_thread_count_from(env_value: Option<&str>, logical_cpus: usize) -> i32 {
    env_value
        .and_then(|s| s.trim().parse::<i32>().ok())
        .filter(|n| *n > 0)
        .unwrap_or_else(|| default_llm_threads(logical_cpus))
}

/// Nửa số luồng logic, kẹp trong `[4, 8]`.
///
/// Đo 10/10/2026 trên i5-14600KF (6 P-core + 8 E-core, 20 luồng logic), gemma-4-E4B
/// Q4_K_XL chạy CPU, prefill 2 220 token persona rồi ba lượt chat ngắn:
///
/// | luồng | prefill  | lượt 1 / 2 / 3          |
/// |-------|----------|-------------------------|
/// | 4     | 69,4 s   | 0,88 / 3,66 / 5,65 s    |
/// | 6     | 55,6 s   | 0,76 / 3,48 / 4,33 s    |
/// | 8     | 51,1 s   | 0,73 / 3,28 / 5,02 s    |
/// | 12    | 53,0 s   | 2,03 / 5,36 / 7,78 s    |
/// | 14    | 71,5 s   | 5,76 / 11,79 / 16,56 s  |
///
/// Mặc định cũ là 4 cứng. Quá số P-core thì lõi E chậm kéo cả nhóm ở mỗi rào
/// đồng bộ của ggml, nên trần là 8 kể cả trên máy nhiều lõi hơn.
pub fn default_llm_threads(logical_cpus: usize) -> i32 {
    ((logical_cpus / 2) as i32).clamp(4, 8)
}

/// Số luồng prefill (`n_threads_batch`): `LIVA_LLM_THREADS_BATCH` nếu đặt một số dương;
/// không đặt (hoặc rỗng) thì bằng `n_threads`, giữ hành vi cũ. Giá trị không hợp lệ
/// cũng về `n_threads`, kèm một dòng `warn`.
pub fn llm_thread_batch_count(n_threads: i32) -> i32 {
    let raw = std::env::var("LIVA_LLM_THREADS_BATCH").ok();
    let (value, valid) = llm_thread_batch_count_from(raw.as_deref(), n_threads);
    if !valid {
        tracing::warn!(
            value = raw.as_deref().unwrap_or_default(),
            fallback = value,
            "LIVA_LLM_THREADS_BATCH không hợp lệ (cần số nguyên dương), dùng số luồng sinh"
        );
    }
    value
}

/// Phần thuần của [`llm_thread_batch_count`]. Trả `(giá trị, hợp lệ)`; không đặt hoặc
/// rỗng được coi là hợp lệ (dùng `n_threads`).
pub fn llm_thread_batch_count_from(env_value: Option<&str>, n_threads: i32) -> (i32, bool) {
    let Some(raw) = env_value.map(str::trim).filter(|s| !s.is_empty()) else {
        return (n_threads, true);
    };
    match raw.parse::<i32>() {
        Ok(n) if n > 0 => (n, true),
        _ => (n_threads, false),
    }
}

/// Kiểm tra prompt có lọt `n_ctx` không, chừa chỗ cho phần trả lời.
///
/// Tách riêng khỏi `generate_completion` để test được mà không cần nạp model:
/// bản thân `generate_completion` thoát sớm với model vocab-only nên guard
/// nằm trong đó sẽ không bao giờ được test chạm tới.
///
/// `n_ctx` nhỏ hơn hoặc bằng `RESERVE_FOR_COMPLETION` thì mọi prompt đều bị từ
/// chối — đúng ý đồ: context nhỏ như vậy không sinh nổi câu trả lời tử tế.
pub fn check_prompt_fits(prompt_tokens_len: usize, n_ctx: usize) -> Result<(), String> {
    // Preserve the legacy empty-prompt boundary (n_ctx == reserve + 1), while
    // nonempty prompts use the validated, overflow-safe context budget.
    let fits = if prompt_tokens_len == 0 {
        n_ctx > RESERVE_FOR_COMPLETION
    } else {
        super::prompt::dynamic_prompt::ContextTokenBudget::new(n_ctx, RESERVE_FOR_COMPLETION)
            .is_ok_and(|budget| budget.can_fit(prompt_tokens_len))
    };
    if fits {
        return Ok(());
    }
    Err(format!(
        "Prompt qua dai: {} token, n_ctx = {} (can chua {} token cho phan tra loi). \
         Hay cat bot lich su hoi thoai (LIVA_MAX_HISTORY_MESSAGES) hoac tang LIVA_LLM_N_CTX.",
        prompt_tokens_len, n_ctx, RESERVE_FOR_COMPLETION
    ))
}

// ─── N14: Hàm thuần cho trần token sinh và vị trí cắt KV cache ────────────

/// Trần token cho câu trả lời chọn tool có grammar (`TOOL: n` + `ARGS: {...}`).
pub const TOOL_SELECTION_MAX_TOKENS: usize = 256;

/// N14: Trần số token sinh cho một lượt.
///
/// Trả về giá trị nhỏ nhất trong ba ràng buộc:
/// 1. Phần ngữ cảnh còn lại: `n_ctx − prompt_tokens − 1`.
/// 2. `env_cap` nếu có (từ `LIVA_LLM_MAX_TOKENS`).
/// 3. `request_cap` nếu có (từ `max_tokens` của request OpenAI API).
///
/// Kết quả tối thiểu là 1 — model luôn được sinh ít nhất 1 token.
pub fn max_new_tokens(
    n_ctx: usize,
    prompt_tokens: usize,
    env_cap: Option<usize>,
    request_cap: Option<usize>,
) -> usize {
    let context_remaining = n_ctx.saturating_sub(prompt_tokens).saturating_sub(1);
    let mut cap = context_remaining;
    if let Some(e) = env_cap {
        cap = cap.min(e);
    }
    if let Some(r) = request_cap {
        cap = cap.min(r);
    }
    cap.max(1)
}

/// Đọc biến môi trường `LIVA_LLM_MAX_TOKENS`.
///
/// Rỗng, `"0"`, hoặc không phải số dương thì trả `None` (không đặt trần).
/// Gọi mỗi lượt sinh để cho phép thay đổi mà không cần khởi động lại.
pub fn env_max_tokens() -> Option<usize> {
    env_max_tokens_from(std::env::var("LIVA_LLM_MAX_TOKENS").ok().as_deref())
}

/// Phần thuần của [`env_max_tokens`], tách ra để test không phải sửa biến môi trường.
pub fn env_max_tokens_from(env_value: Option<&str>) -> Option<usize> {
    env_value
        .and_then(|s| s.trim().parse::<usize>().ok())
        .filter(|&n| n > 0)
}

/// N14: Vị trí giữ lại tối thiểu khi cắt KV cache (hàm thuần, để test).
///
/// Trả về `max(min(n_ctx/8, 512), warm_up_tokens)`. Mục đích: không bao giờ
/// cắt vào phần persona đã được warm-up.
pub fn prune_keep_position(n_ctx: i32, warm_up_tokens: usize) -> i32 {
    let default_s = (n_ctx / 8).min(512);
    let warm = i32::try_from(warm_up_tokens).unwrap_or(i32::MAX);
    default_s.max(warm)
}

/// N14: Kế hoạch cắt KV cache `(s, k)`: giữ `[0, s)`, bỏ `[s, s+k)`, dời phần sau lùi `k`.
///
/// `s` = [`prune_keep_position`]; `k` = `min(n_ctx/8, 512)` (kích thước khối bỏ, KHÔNG
/// phình theo warm-up). Trả `None` khi `s + k > n_past` (không đủ token để bỏ
/// nguyên một khối): bỏ qua việc cắt thay vì làm lệch vị trí.
pub fn prune_plan(n_ctx: i32, n_past: i32, warm_up_tokens: usize) -> Option<(i32, i32)> {
    let s = prune_keep_position(n_ctx, warm_up_tokens);
    let k = (n_ctx / 8).min(512);
    if k <= 0 || s.checked_add(k)? > n_past {
        return None;
    }
    Some((s, k))
}

/// Gửi một chunk qua kênh IPC/WebSocket đồng bộ và quyết định có nên tiếp tục sinh token không.
///
/// ## Vì sao hàm này tồn tại
///
/// Callback của `generate_completion` nhận `&str -> bool`:
/// - `true`: tiếp tục sinh token tiếp theo.
/// - `false`: ngắt vòng lặp sinh token trong engine ngay lập tức (`callback_active = false; break;`).
///
/// Khi client đóng kết nối (đóng tab trình duyệt, huỷ SSE, tắt ứng dụng), receiver của kênh mpsc bị drop,
/// khiến `tx.blocking_send()` trả về `Err(SendError)`. Hàm này bắt `Err` đó và trả `false` để ngắt sớm,
/// giải phóng khoá `AppState.llm` phục vụ request khác thay vì sinh tiếp vô ích tới `max_tokens`.
///
/// Nếu lỗi ở bước serialize JSON (`serde_json::to_string` trả Err), đây là lỗi định dạng nội bộ chứ không
/// phải client bỏ đi, nên trả `true` để không làm đứt luồng vô cớ.
///
/// **Chỉ gọi từ luồng đồng bộ** (callback sinh token trong `spawn_blocking`). Trong một `async fn`
/// hay `tokio::spawn`, `blocking_send` panic ("Cannot block the current thread from within a
/// runtime") — dùng [`nen_sinh_tiep_async`] ở đó.
pub fn nen_sinh_tiep<T: serde::Serialize>(
    tx: &tokio::sync::mpsc::Sender<String>,
    chunk: &T,
) -> bool {
    match serde_json::to_string(chunk) {
        Ok(s) => tx.blocking_send(s).is_ok(),
        Err(_) => true,
    }
}

/// Bản async của [`nen_sinh_tiep`] cho code chạy trên runtime tokio.
pub async fn nen_sinh_tiep_async<T: serde::Serialize>(
    tx: &tokio::sync::mpsc::Sender<String>,
    chunk: &T,
) -> bool {
    match serde_json::to_string(chunk) {
        Ok(s) => tx.send(s).await.is_ok(),
        Err(_) => true,
    }
}

/// Tracks transport cancellation without exposing heartbeat chunks on the wire.
/// A stopped stream must not be persisted or reported as a successful completion.
pub struct CompletionStream<'a> {
    tx: &'a tokio::sync::mpsc::Sender<String>,
    cancelled: bool,
}

impl<'a> CompletionStream<'a> {
    pub fn new(tx: &'a tokio::sync::mpsc::Sender<String>) -> Self {
        Self {
            tx,
            cancelled: false,
        }
    }

    pub fn forward<T: serde::Serialize>(&mut self, piece: &str, chunk: &T) -> bool {
        if self.cancelled || self.tx.is_closed() || is_cancel_requested() {
            self.cancelled = true;
            return false;
        }
        // Hidden reasoning still checks cancellation without emitting an IPC chunk.
        if piece.is_empty() {
            return true;
        }
        self.cancelled = !nen_sinh_tiep(self.tx, chunk);
        !self.cancelled
    }

    pub fn finish(
        self,
        completion: Result<CompletionOutput, String>,
    ) -> Result<CompletionOutput, String> {
        let output = completion?;
        // Lưu ý: guard của lượt đã rơi trước khi vào đây nên `is_cancel_requested()` luôn
        // `false`; huỷ đến sau token cuối thì lượt trả `Ok` (huỷ giữa lúc sinh đã đặt
        // `self.cancelled` trong `forward`).
        if self.cancelled || self.tx.is_closed() || is_cancel_requested() {
            return Err("LLM stream cancelled: output channel closed or cancelled".to_string());
        }
        Ok(output)
    }
}

/// R4-4: Lõi thuần của `reuse_kv_prefix`. `kv(Some(p))` cắt KV chuỗi 0 từ vị trí `p`
/// và trả `true` nếu cắt được; `kv(None)` xoá toàn bộ KV chuỗi 0. Model có bộ nhớ không
/// cắt được giữa chừng (lai attention + hồi quy) trả `false` → xoá hết, `last_tokens`
/// rỗng, `warm_up_token_count = 0`, trả 0 (prefill lại toàn bộ): không bao giờ để
/// `last_tokens` khác KV thật.
fn reuse_prefix_with<T: PartialEq>(
    last_tokens: &mut Vec<T>,
    warm_up_token_count: &mut usize,
    prompt_tokens: &[T],
    kv: &mut dyn FnMut(Option<usize>) -> bool,
) -> usize {
    let mut common_len = reusable_prefix_len(last_tokens, prompt_tokens);
    if common_len > 0 {
        if common_len < last_tokens.len() {
            if kv(Some(common_len)) {
                last_tokens.truncate(common_len);
            } else {
                static WARNED: std::sync::Once = std::sync::Once::new();
                WARNED.call_once(|| {
                    tracing::warn!(
                        "reuse_kv_prefix: bộ nhớ model không cắt được giữa chừng, \
                         xoá toàn bộ KV và prefill lại từ đầu"
                    );
                });
                kv(None);
                last_tokens.clear();
                common_len = 0;
            }
        }
    } else {
        kv(None);
        last_tokens.clear();
    }
    // N14: tiền tố warm-up chỉ còn hợp lệ trong phần KV được dùng lại.
    *warm_up_token_count = (*warm_up_token_count).min(common_len);
    common_len
}

pub fn prune_kv_cache(
    context: &mut LlamaContext,
    n_past: &mut i32,
    n_ctx: i32,
    last_tokens: &mut Vec<LlamaToken>,
    can_shift: bool,
    warm_up_tokens: usize,
) {
    if *n_past < n_ctx {
        return;
    }
    if !can_shift {
        tracing::warn!(
            "prune_kv_cache: model không dời KV được (IMROPE?), bỏ qua. \
             n_past={}, n_ctx={}",
            n_past,
            n_ctx
        );
        return;
    }

    let Some((s, k)) = prune_plan(n_ctx, *n_past, warm_up_tokens) else {
        tracing::warn!(
            "prune_kv_cache: không đủ chỗ để cắt (n_past={}, n_ctx={}, warm_up={}), bỏ qua",
            n_past,
            n_ctx,
            warm_up_tokens
        );
        return;
    };

    // Discard sequence entries
    // R4-4: `seq_rm` trả false/lỗi (bộ nhớ không cắt được giữa chừng) thì KV không đổi;
    // giữ nguyên `n_past`/`last_tokens` cho khớp KV thật và không dời. Không xoá hết
    // ở đây vì đang giữa lượt sinh: về 0 sẽ làm hỏng phần đang sinh.
    if context.clear_kv_cache_seq(Some(0), Some(s as u32), Some((s + k) as u32)) != Ok(true) {
        tracing::warn!("prune_kv_cache: bộ nhớ model không cắt được đoạn giữa, bỏ qua");
        return;
    }
    // Shift remaining token sequence indices
    let _ = context.kv_cache_seq_add(0, Some((s + k) as u32), Some(*n_past as u32), -k);
    *n_past -= k;
    if last_tokens.len() >= (s + k) as usize {
        last_tokens.drain(s as usize..(s + k) as usize);
    }
}

impl LlamaRouterManager {
    /// Tìm tiền tố chung giữa `last_tokens` và prompt mới, xoá KV phía sau,
    /// cắt `last_tokens`, kẹp `warm_up_token_count`; trả `common_len`.
    /// Nhận từng trường (không `&mut self`) vì caller đang mượn `self.engine`.
    fn reuse_kv_prefix(
        context: &mut LlamaContext<'static>,
        last_tokens: &mut Vec<LlamaToken>,
        warm_up_token_count: &mut usize,
        prompt_tokens: &[LlamaToken],
    ) -> usize {
        reuse_prefix_with(
            last_tokens,
            warm_up_token_count,
            prompt_tokens,
            &mut |from| match from {
                Some(p) => context.clear_kv_cache_seq(Some(0), Some(p as u32), None) == Ok(true),
                None => {
                    context.clear_kv_cache();
                    true
                }
            },
        )
    }

    pub fn new(n_ctx: usize, n_gpu_layers: u32) -> Result<Self, String> {
        let _ = get_backend()?;
        Ok(Self {
            engine: None,
            n_ctx,
            n_gpu_layers,
            current_model_path: PathBuf::new(),
            last_tokens: Vec::new(),
            vocab_only: false,
            mmproj_path: None,
            governor: super::expert_governor::ExpertSwapGovernor::default(),
            swap_backoff_until: None,
            can_shift_kv: false,
            warm_up_token_count: 0,
            request_max_tokens: None,
            ahead_mark: None,
            pending_dropped_slice_ids: Vec::new(),
            warmed_persona_tokens: None,
        })
    }

    /// N25: ghi log số token lượt thật dùng lại nhờ prefill trước (nếu có dấu vết).
    fn log_ahead_gain(mark: Option<AheadMark>, common_len: usize) {
        // Dấu vết quá cũ là của lượt khác: bỏ, không log.
        if let Some(mark) = mark.filter(|m| m.at.elapsed() <= AHEAD_MARK_MAX_AGE) {
            tracing::info!(
                ahead_reused_tokens = ahead_reuse_gain(mark, common_len),
                ahead_end_len = mark.end_len,
                reused_prefix_tokens = common_len,
                "prefill_ahead: lượt thật dùng lại KV"
            );
        }
    }

    /// N25: prefill trước — dựng prompt như `generate_budgeted_completion` rồi CHỈ
    /// prefill phần đuôi khác KV hiện có (không sinh token). `should_cancel` được
    /// hỏi trước mỗi khúc `n_ubatch`; bị huỷ thì KV giữ phần đã decode xong (hợp lệ,
    /// lượt thật dùng lại phần chung). Không giữ `GeneratingGuard`, không đổi model.
    /// Người gọi giữ khoá engine ngắn nhất có thể (`try_lock`).
    pub fn prefill_ahead_budgeted(
        &mut self,
        messages: &[super::prompt::ChatMessage],
        should_cancel: &dyn Fn() -> bool,
    ) -> Result<PrefillAheadReport, String> {
        use super::prompt::dynamic_prompt::{ContextTokenBudget, DynamicPromptAssembler};

        if self.vocab_only {
            return Err("Cannot prefill on a vocab-only model".to_string());
        }
        let engine = self.engine.as_mut().ok_or(ERR_NO_MODEL)?;
        let budget = ContextTokenBudget::new(self.n_ctx, RESERVE_FOR_COMPLETION)
            .map_err(|error| error.to_string())?;
        let (slices, selection) = DynamicPromptAssembler::select_chat_messages(messages)
            .map_err(|error| error.to_string())?;
        let compiled = DynamicPromptAssembler::compile_exact_budgeted_prompt(
            &slices,
            &selection,
            &budget,
            super::prompt::compile_prompt,
            |prompt| {
                engine
                    .model
                    .str_to_token(prompt, AddBos::Always)
                    .map(|tokens| tokens.len())
                    .map_err(|_| "Token measurement failed".to_string())
            },
        )
        .map_err(|error| error.to_string())?;
        let prompt_tokens = engine
            .model
            .str_to_token(&compiled.prompt, AddBos::Always)
            .map_err(|e| format!("StringToTokenError: {:?}", e))?;
        check_prompt_fits(prompt_tokens.len(), self.n_ctx)?;
        if should_cancel() {
            return Err(ERR_LLM_CANCELLED.to_string());
        }

        let common_len = Self::reuse_kv_prefix(
            &mut engine.context,
            &mut self.last_tokens,
            &mut self.warm_up_token_count,
            &prompt_tokens,
        );
        let started = std::time::Instant::now();
        let result = prefill_tail_with(
            &mut engine.context,
            &mut self.last_tokens,
            &prompt_tokens,
            common_len,
            "Decode failed",
            should_cancel,
        );
        // `last_tokens` luôn khớp phần KV đã decode xong, kể cả khi bị huỷ giữa chừng.
        let end_len = self.last_tokens.len();
        self.ahead_mark = Some(merge_ahead_mark(
            self.ahead_mark.take(),
            common_len,
            end_len,
            std::time::Instant::now(),
        ));
        let cancelled = match result {
            Ok(_) => false,
            Err(e) if e == ERR_LLM_CANCELLED => true,
            Err(e) => return Err(e),
        };
        Ok(PrefillAheadReport {
            prompt_tokens: prompt_tokens.len(),
            prefilled_tokens: end_len.saturating_sub(common_len),
            elapsed_ms: started.elapsed().as_millis() as u64,
            cancelled,
        })
    }

    /// Set the vision-projector (mmproj) GGUF path used to lazily build the
    /// multimodal context for `answer_with_image`. Call before/after `swap_model`;
    /// the existing engine's cached `MtmdContext` (if any) is invalidated so the
    /// next vision request rebuilds it against the new projector.
    pub fn set_mmproj_path(&mut self, path: Option<PathBuf>) {
        if self.mmproj_path != path {
            self.mmproj_path = path;
            if let Some(engine) = self.engine.as_mut() {
                engine.mtmd = None;
            }
        }
    }

    pub async fn swap_model(
        &mut self,
        new_model_path: &Path,
        n_ctx: Option<usize>,
        n_gpu_layers: Option<u32>,
        vocab_only: Option<bool>,
    ) -> Result<(), String> {
        // 1. Release active model/context to drop VRAM instantly
        if self.engine.is_some() {
            self.engine = None;
            self.last_tokens.clear();
            self.warm_up_token_count = 0;
            self.warmed_persona_tokens = None;
        }

        // 2. Yield to Tokio runtime without artificial sleep penalty
        tokio::task::yield_now().await;

        // 3. Load parameters (enforce use_mmap=true, use_mlock=false)
        let target_n_gpu_layers = n_gpu_layers.unwrap_or(self.n_gpu_layers);
        let target_n_ctx = n_ctx.unwrap_or(self.n_ctx);
        let target_vocab_only = vocab_only.unwrap_or(false);

        // 4. Load weights and setup context in blocking thread pool
        let new_model_path_buf = new_model_path.to_path_buf();
        let threads = llm_thread_count();
        let threads_batch = llm_thread_batch_count(threads);

        let result = tokio::task::spawn_blocking(move || -> Result<(LlamaEngine, bool), String> {
            let mut model_params = LlamaModelParams::default();
            model_params = model_params.with_n_gpu_layers(target_n_gpu_layers);
            model_params = model_params.with_use_mmap(true);
            model_params = model_params.with_use_mlock(false);
            model_params = model_params.with_vocab_only(target_vocab_only);

            let backend = get_backend()?;
            let model = LlamaModel::load_from_file(backend, &new_model_path_buf, &model_params)
                .map_err(|e| format!("Failed to load GGUF file: {:?}", e))?;

            // Detect the model family from its embedded chat template so the prompt
            // compiler emits the format the model was trained on: ChatML
            // (`<|im_start|>`, Qwen3-VL), gemma-4 (`<|turn>`), or classic gemma
            // (`<start_of_turn>`).
            let chat_template = model
                .meta_val_str("tokenizer.chat_template")
                .unwrap_or_default();
            let is_chatml = chat_template.contains("<|im_start|>");
            let gemma4_markers = !is_chatml && chat_template.contains("<|turn>");
            super::prompt::CHATML.store(is_chatml, std::sync::atomic::Ordering::Relaxed);
            super::prompt::GEMMA4_MARKERS
                .store(gemma4_markers, std::sync::atomic::Ordering::Relaxed);
            tracing::info!(
                "Prompt format: {}",
                if is_chatml {
                    "ChatML (<|im_start|>) — Qwen-style"
                } else if gemma4_markers {
                    "gemma-4 (<|turn>)"
                } else {
                    "classic gemma (<start_of_turn>)"
                }
            );

            // 5. Setup context with Q8 KV Cache compression (type_k = 8, type_v = 8).
            //    KHÔNG bật embeddings: với `cparams.embeddings` llama.cpp coi MỌI token
            //    prompt là output (llama-context.cpp `output_all`), nên LM head chạy cho
            //    cả prompt và chép n_vocab × n_tokens logits — ~2,35 GB với 2 239 token
            //    trên gemma-4. Embedding RAG đi qua model ONNX riêng (`llm::embedder`).
            let ctx_params = LlamaContextParams::default()
                .with_n_ctx(Some(
                    std::num::NonZeroU32::new(target_n_ctx as u32).ok_or("Invalid n_ctx")?,
                ))
                .with_n_batch(target_n_ctx as u32)
                .with_type_k(KvCacheType::Q8_0)
                .with_type_v(KvCacheType::Q8_0)
                .with_n_threads(threads)
                .with_n_threads_batch(threads_batch);

            let context = model
                .new_context(backend, ctx_params)
                .map_err(|e| format!("Failed to create llama context: {:?}", e))?;
            log_load_system_info(&context, threads, threads_batch);

            // Safely transmute LlamaContext to have 'static lifetime
            let context_static =
                unsafe { std::mem::transmute::<LlamaContext<'_>, LlamaContext<'static>>(context) };

            // N14: Phát hiện khả năng dời KV cache từ RoPE type. Chỉ gọi
            // `rope_type()` MỘT lần vì với IMROPE nó ghi `tracing::error!`.
            let can_shift = matches!(
                model.rope_type(),
                Some(llama_cpp_2::model::RopeType::Norm) | Some(llama_cpp_2::model::RopeType::NeoX)
            );
            tracing::info!(
                "KV cache shift: {}",
                if can_shift {
                    "enabled"
                } else {
                    "disabled (non-shiftable RoPE)"
                }
            );

            Ok((
                LlamaEngine {
                    context: context_static,
                    mtmd: None,
                    model,
                },
                can_shift,
            ))
        })
        .await
        .map_err(|e| format!("Blocking model loading task panicked: {e}"))??;

        let (engine, can_shift) = result;
        self.engine = Some(engine);
        self.n_ctx = target_n_ctx;
        self.n_gpu_layers = target_n_gpu_layers;
        self.current_model_path = new_model_path.to_path_buf();
        self.vocab_only = target_vocab_only;
        self.can_shift_kv = can_shift;
        self.warm_up_token_count = 0;
        self.warmed_persona_tokens = None;
        update_active_metadata(
            &new_model_path.to_string_lossy(),
            true,
            target_n_ctx,
            target_n_gpu_layers,
        );

        Ok(())
    }

    /// Tráo đổi model một cách đồng bộ trên luồng hiện tại (dùng trong spawn_blocking hoặc khi đã giữ lock).
    ///
    /// Có đường lui: nạp model đích lỗi thì nạp lại model đang dùng (đường dẫn và tham số
    /// cũ). Đích lỗi mà lui được ⇒ `Ok(SwapOutcome::RolledBack(lý do))` (engine là model cũ);
    /// chỉ khi cả hai đều lỗi mới `Err` và engine trống.
    pub fn swap_model_blocking(
        &mut self,
        new_model_path: &Path,
        n_ctx: Option<usize>,
        n_gpu_layers: Option<u32>,
        vocab_only: Option<bool>,
    ) -> Result<SwapOutcome, String> {
        let target = SwapLoadParams {
            n_ctx: n_ctx.unwrap_or(self.n_ctx),
            n_gpu_layers: n_gpu_layers.unwrap_or(self.n_gpu_layers),
            vocab_only: vocab_only.unwrap_or(false),
        };
        let prev = self.engine.is_some().then(|| {
            (
                self.current_model_path.clone(),
                SwapLoadParams {
                    n_ctx: self.n_ctx,
                    n_gpu_layers: self.n_gpu_layers,
                    vocab_only: self.vocab_only,
                },
            )
        });
        self.last_tokens.clear();
        self.warm_up_token_count = 0;
        self.warmed_persona_tokens = None;
        // Giải phóng VRAM của model cũ trước khi nạp (không giữ hai model cùng lúc).
        self.engine = None;
        std::thread::yield_now();

        let mut slot: Option<(LlamaEngine, bool)> = None;
        let outcome = swap_with_fallback(
            &mut slot,
            new_model_path,
            &target,
            prev.as_ref().map(|(p, q)| (p.as_path(), q)),
            Self::load_engine_blocking,
        );
        match outcome {
            Ok(SwapOutcome::Target) => {
                let (engine, can_shift) = slot.take().ok_or_else(|| {
                    tracing::error!("swap: slot trống sau khi nạp đích; engine bị bỏ trống");
                    "swap: slot trống".to_string()
                })?;
                self.engine = Some(engine);
                self.n_ctx = target.n_ctx;
                self.n_gpu_layers = target.n_gpu_layers;
                self.current_model_path = new_model_path.to_path_buf();
                self.vocab_only = target.vocab_only;
                self.can_shift_kv = can_shift;
                self.warm_up_token_count = 0;
                self.warmed_persona_tokens = None;
                update_active_metadata(
                    &new_model_path.to_string_lossy(),
                    true,
                    target.n_ctx,
                    target.n_gpu_layers,
                );
                Ok(SwapOutcome::Target)
            }
            Ok(SwapOutcome::RolledBack(target_err)) => {
                let (engine, can_shift) = slot.take().ok_or_else(|| {
                    tracing::error!("swap: slot trống sau khi lui; engine bị bỏ trống");
                    "swap: slot trống".to_string()
                })?;
                self.engine = Some(engine);
                self.can_shift_kv = can_shift;
                self.warm_up_token_count = 0;
                self.warmed_persona_tokens = None;
                update_active_metadata(
                    &self.current_model_path.to_string_lossy(),
                    true,
                    self.n_ctx,
                    self.n_gpu_layers,
                );
                Ok(SwapOutcome::RolledBack(target_err))
            }
            Err(e) => Err(e),
        }
    }

    /// Nạp trọng số + context cho một model (không đụng trạng thái manager).
    fn load_engine_blocking(
        new_model_path: &Path,
        params: &SwapLoadParams,
    ) -> Result<(LlamaEngine, bool), String> {
        let target_n_gpu_layers = params.n_gpu_layers;
        let target_n_ctx = params.n_ctx;
        let target_vocab_only = params.vocab_only;

        // 4. Load weights and setup context
        let new_model_path_buf = new_model_path.to_path_buf();
        let threads = llm_thread_count();
        let threads_batch = llm_thread_batch_count(threads);

        let mut model_params = LlamaModelParams::default();
        model_params = model_params.with_n_gpu_layers(target_n_gpu_layers);
        model_params = model_params.with_use_mmap(true);
        model_params = model_params.with_use_mlock(false);
        model_params = model_params.with_vocab_only(target_vocab_only);

        let backend = get_backend()?;
        let model = LlamaModel::load_from_file(backend, &new_model_path_buf, &model_params)
            .map_err(|e| format!("Failed to load GGUF file: {:?}", e))?;

        let chat_template = model
            .meta_val_str("tokenizer.chat_template")
            .unwrap_or_default();
        let is_chatml = chat_template.contains("<|im_start|>");
        let gemma4_markers = !is_chatml && chat_template.contains("<|turn>");
        super::prompt::CHATML.store(is_chatml, std::sync::atomic::Ordering::Relaxed);
        super::prompt::GEMMA4_MARKERS.store(gemma4_markers, std::sync::atomic::Ordering::Relaxed);
        tracing::info!(
            "Prompt format: {}",
            if is_chatml {
                "ChatML (<|im_start|>) — Qwen-style"
            } else if gemma4_markers {
                "gemma-4 (<|turn>)"
            } else {
                "classic gemma (<start_of_turn>)"
            }
        );

        let ctx_params = LlamaContextParams::default()
            .with_n_ctx(Some(
                std::num::NonZeroU32::new(target_n_ctx as u32).ok_or("Invalid n_ctx")?,
            ))
            .with_n_batch(target_n_ctx as u32)
            // Không bật embeddings — xem lý do ở `swap_model`.
            .with_type_k(KvCacheType::Q8_0)
            .with_type_v(KvCacheType::Q8_0)
            .with_n_threads(threads)
            .with_n_threads_batch(threads_batch);

        let context = model
            .new_context(backend, ctx_params)
            .map_err(|e| format!("Failed to create llama context: {:?}", e))?;
        log_load_system_info(&context, threads, threads_batch);

        let context_static =
            unsafe { std::mem::transmute::<LlamaContext<'_>, LlamaContext<'static>>(context) };

        // N14: Phát hiện khả năng dời KV cache từ RoPE type (gọi một lần duy nhất).
        let can_shift = matches!(
            model.rope_type(),
            Some(llama_cpp_2::model::RopeType::Norm) | Some(llama_cpp_2::model::RopeType::NeoX)
        );
        tracing::info!(
            "KV cache shift: {}",
            if can_shift {
                "enabled"
            } else {
                "disabled (non-shiftable RoPE)"
            }
        );

        Ok((
            LlamaEngine {
                context: context_static,
                mtmd: None,
                model,
            },
            can_shift,
        ))
    }

    /// Tự động đánh giá và tráo đổi Router <-> Expert model một cách đồng bộ trong ngữ cảnh đã giữ lock.
    pub fn maybe_auto_swap_blocking(
        &mut self,
        do_kho: crate::agent::graph::DoKho,
    ) -> Result<PathBuf, String> {
        let expert_path_opt = crate::paths::configured_expert_model_path();
        let co_expert = expert_path_opt.as_ref().is_some_and(|p| p.exists());

        let mut decision = self.governor.evaluate_swap(do_kho, co_expert);
        if !matches!(decision, super::expert_governor::SwapDecision::Stay(_)) {
            if let Some(until) = self.swap_backoff_until {
                if std::time::Instant::now() < until {
                    // Vừa tráo lỗi: giữ model hiện có, không lặp chu trình gỡ/nạp.
                    decision =
                        super::expert_governor::SwapDecision::Stay(self.governor.current_role);
                }
            }
        }
        match decision {
            super::expert_governor::SwapDecision::Stay(role) => {
                self.governor.record_used(role);
                Ok(self.current_model_path.clone())
            }
            super::expert_governor::SwapDecision::SwapToExpert => {
                let expert_path = expert_path_opt
                    .ok_or_else(|| "Expert model path not configured".to_string())?;
                tracing::info!(
                    "[AutoSwap U14] Độ khó={do_kho:?} -> Tự động chuyển sang Expert Model: {:?}",
                    expert_path
                );
                let outcome = self.swap_model_blocking(&expert_path, None, None, None)?;
                self.finish_auto_swap(outcome, super::expert_governor::ModelRole::Expert)
            }
            super::expert_governor::SwapDecision::SwapToRouter => {
                let router_path = crate::paths::configured_router_model_path()
                    .ok_or_else(|| "Router model path not configured".to_string())?;
                tracing::info!(
                    "[AutoSwap U14] Cooldown TTL đã hết -> Tự động hoàn trả tài nguyên về Router Model: {:?}",
                    router_path
                );
                let outcome = self.swap_model_blocking(&router_path, None, None, None)?;
                self.finish_auto_swap(outcome, super::expert_governor::ModelRole::Router)
            }
        }
    }

    /// Cập nhật governor sau tráo: thành công ⇒ role đích; đã lui ⇒ giữ role khớp model thật,
    /// đặt backoff và trả `Err` (lý do) để người gọi ghi log; engine vẫn có model cũ.
    fn finish_auto_swap(
        &mut self,
        outcome: SwapOutcome,
        target_role: super::expert_governor::ModelRole,
    ) -> Result<PathBuf, String> {
        let env = std::env::var("LIVA_LLM_WARMUP").ok();
        self.finish_auto_swap_with(outcome, target_role, env.as_deref(), Self::warm_up_persona)
    }

    /// N16b: làm nóng persona thật (nạp file KV nếu có) sau khi tráo; `finish_auto_swap` gọi hàm này.
    fn warm_up_persona(&mut self) -> Result<usize, String> {
        #[cfg(test)]
        tests::WARM_UP_PERSONA_CALLS.with(|c| c.set(c.get() + 1));
        if self.engine.is_none() {
            return Err("chưa có model".to_string());
        }
        self.warm_up_prefix(crate::llm::persona::PERSONA_LIVA)
    }

    /// Phần nối thật của `finish_auto_swap`; `warm_up` được tiêm vào để test không cần GGUF.
    /// N16b: tráo xong KV trống (cả Target lẫn RolledBack) → làm nóng lại persona
    /// (nạp file KV nếu có). Lỗi chỉ cảnh báo, không làm hỏng lượt.
    fn finish_auto_swap_with(
        &mut self,
        outcome: SwapOutcome,
        target_role: super::expert_governor::ModelRole,
        warmup_env: Option<&str>,
        warm_up: impl FnOnce(&mut Self) -> Result<usize, String>,
    ) -> Result<PathBuf, String> {
        let started = std::time::Instant::now();
        match warm_up_after_swap(warmup_env, || warm_up(self)) {
            Some(Ok(tokens)) => tracing::info!(
                "LLM warm-up after swap: {tokens} persona tokens ready in {} ms",
                started.elapsed().as_millis()
            ),
            Some(Err(e)) => tracing::warn!("LLM warm-up after swap skipped: {e}"),
            None => {}
        }
        match outcome {
            SwapOutcome::Target => {
                self.swap_backoff_until = None;
                self.governor.record_used(target_role);
                Ok(self.current_model_path.clone())
            }
            SwapOutcome::RolledBack(reason) => {
                self.swap_backoff_until = Some(std::time::Instant::now() + SWAP_FAILURE_BACKOFF);
                let actual = self.governor.current_role;
                self.governor.record_used(actual);
                Err(format!(
                    "Nạp model đích thất bại, đã khôi phục model cũ {:?}: {reason}",
                    self.current_model_path
                ))
            }
        }
    }

    /// Tự động đánh giá và tráo đổi Router <-> Expert model theo độ khó câu hỏi và chính sách chống dao động (U14).
    pub async fn maybe_auto_swap(
        &mut self,
        do_kho: crate::agent::graph::DoKho,
    ) -> Result<PathBuf, String> {
        self.maybe_auto_swap_blocking(do_kho)
    }

    /// Cập nhật thời gian Cooldown TTL của ExpertSwapGovernor (phục vụ test hoặc cấu hình động).
    pub fn set_governor_cooldown(&mut self, duration: std::time::Duration) {
        self.governor.cooldown_duration = duration;
    }

    /// Bật hoặc tắt cơ chế auto-swap của ExpertSwapGovernor.
    pub fn set_auto_swap_enabled(&mut self, enabled: bool) {
        self.governor.auto_swap_enabled = enabled;
    }

    /// Compile, measure and evict optional history with the loaded tokenizer.
    /// The caller must hold the manager lock through this call so model swaps
    /// cannot separate budgeting from inference. The final engine guard remains.
    pub fn generate_budgeted_completion<F>(
        &mut self,
        messages: &[super::prompt::ChatMessage],
        temperature: f32,
        top_p: f32,
        token_callback: F,
    ) -> Result<CompletionOutput, String>
    where
        F: FnMut(&str) -> bool,
    {
        use super::prompt::dynamic_prompt::{ContextTokenBudget, DynamicPromptAssembler};

        if self.vocab_only {
            return Err("Cannot generate completions on a vocab-only model".to_string());
        }

        let _guard = GeneratingGuard::enter();

        let engine = self.engine.as_ref().ok_or(ERR_NO_MODEL)?;
        let budget = ContextTokenBudget::new(self.n_ctx, RESERVE_FOR_COMPLETION)
            .map_err(|error| error.to_string())?;
        let (slices, selection) = DynamicPromptAssembler::select_chat_messages(messages)
            .map_err(|error| error.to_string())?;
        let compiled = DynamicPromptAssembler::compile_exact_budgeted_prompt(
            &slices,
            &selection,
            &budget,
            super::prompt::compile_prompt,
            |prompt| {
                engine
                    .model
                    .str_to_token(prompt, AddBos::Always)
                    .map(|tokens| tokens.len())
                    .map_err(|_| "Token measurement failed".to_string())
            },
        )
        .map_err(|error| error.to_string())?;
        self.pending_dropped_slice_ids = compiled.dropped_slice_ids.clone();
        self.generate_completion(&compiled.prompt, temperature, top_p, token_callback)
    }

    /// Compile, measure and evict history using dynamic token budgeting with dual-channel CoT streaming.
    pub fn generate_budgeted_completion_dual_channel<F>(
        &mut self,
        messages: &[super::prompt::ChatMessage],
        temperature: f32,
        top_p: f32,
        token_callback: F,
    ) -> Result<CompletionOutput, String>
    where
        F: FnMut(&str, bool) -> bool,
    {
        use super::prompt::dynamic_prompt::{ContextTokenBudget, DynamicPromptAssembler};

        if self.vocab_only {
            return Err("Cannot generate completions on a vocab-only model".to_string());
        }

        let _guard = GeneratingGuard::enter();

        let engine = self.engine.as_ref().ok_or(ERR_NO_MODEL)?;
        let budget = ContextTokenBudget::new(self.n_ctx, RESERVE_FOR_COMPLETION)
            .map_err(|error| error.to_string())?;
        let (slices, selection) = DynamicPromptAssembler::select_chat_messages(messages)
            .map_err(|error| error.to_string())?;
        let compiled = DynamicPromptAssembler::compile_exact_budgeted_prompt(
            &slices,
            &selection,
            &budget,
            super::prompt::compile_prompt,
            |prompt| {
                engine
                    .model
                    .str_to_token(prompt, AddBos::Always)
                    .map(|tokens| tokens.len())
                    .map_err(|_| "Token measurement failed".to_string())
            },
        )
        .map_err(|error| error.to_string())?;
        self.pending_dropped_slice_ids = compiled.dropped_slice_ids.clone();
        self.generate_completion_dual_channel(&compiled.prompt, temperature, top_p, token_callback)
    }

    /// Compile and generate from discrete P0-P4 prompt slices under strict token budget constraints.
    pub fn generate_budgeted_completion_from_slices<F>(
        &mut self,
        slices: &[super::prompt::dynamic_prompt::PromptSlice],
        selection: &super::prompt::dynamic_prompt::PromptSelection,
        temperature: f32,
        top_p: f32,
        token_callback: F,
    ) -> Result<CompletionOutput, String>
    where
        F: FnMut(&str) -> bool,
    {
        use super::prompt::dynamic_prompt::{ContextTokenBudget, DynamicPromptAssembler};

        if self.vocab_only {
            return Err("Cannot generate completions on a vocab-only model".to_string());
        }

        let _guard = GeneratingGuard::enter();

        let engine = self.engine.as_ref().ok_or(ERR_NO_MODEL)?;
        let budget = ContextTokenBudget::new(self.n_ctx, RESERVE_FOR_COMPLETION)
            .map_err(|error| error.to_string())?;
        let compiled = DynamicPromptAssembler::compile_exact_budgeted_prompt(
            slices,
            selection,
            &budget,
            super::prompt::compile_prompt,
            |prompt| {
                engine
                    .model
                    .str_to_token(prompt, AddBos::Always)
                    .map(|tokens| tokens.len())
                    .map_err(|_| "Token measurement failed".to_string())
            },
        )
        .map_err(|error| error.to_string())?;
        self.pending_dropped_slice_ids = compiled.dropped_slice_ids.clone();
        self.generate_completion(&compiled.prompt, temperature, top_p, token_callback)
    }

    /// Compile and generate from discrete P0-P4 prompt slices with real-time dual-channel CoT streaming.
    pub fn generate_budgeted_completion_from_slices_dual_channel<F>(
        &mut self,
        slices: &[super::prompt::dynamic_prompt::PromptSlice],
        selection: &super::prompt::dynamic_prompt::PromptSelection,
        temperature: f32,
        top_p: f32,
        token_callback: F,
    ) -> Result<CompletionOutput, String>
    where
        F: FnMut(&str, bool) -> bool,
    {
        use super::prompt::dynamic_prompt::{ContextTokenBudget, DynamicPromptAssembler};

        if self.vocab_only {
            return Err("Cannot generate completions on a vocab-only model".to_string());
        }

        let _guard = GeneratingGuard::enter();

        let engine = self.engine.as_ref().ok_or(ERR_NO_MODEL)?;
        let budget = ContextTokenBudget::new(self.n_ctx, RESERVE_FOR_COMPLETION)
            .map_err(|error| error.to_string())?;
        let compiled = DynamicPromptAssembler::compile_exact_budgeted_prompt(
            slices,
            selection,
            &budget,
            super::prompt::compile_prompt,
            |prompt| {
                engine
                    .model
                    .str_to_token(prompt, AddBos::Always)
                    .map(|tokens| tokens.len())
                    .map_err(|_| "Token measurement failed".to_string())
            },
        )
        .map_err(|error| error.to_string())?;
        self.pending_dropped_slice_ids = compiled.dropped_slice_ids.clone();
        self.generate_completion_dual_channel(&compiled.prompt, temperature, top_p, token_callback)
    }

    /// N27: Chạy lời gọi phụ `f` (làm đổi KV chuỗi chính) rồi đưa KV, `last_tokens`
    /// và `warm_up_token_count` về như trước khi gọi, kể cả khi `f` trả lỗi hay panic.
    /// Không chụp khi `LIVA_KV_SNAPSHOT=0`, model vocab-only hoặc KV chính đang rỗng.
    /// N27g/N27h: khôi phục chỉ khi khoá N16 (`KvCacheKey`) trước/sau bằng nhau và
    /// persona không đổi; model/`n_ctx` đổi → bỏ bản chụp, xoá KV; persona đổi →
    /// bỏ bản chụp nhưng giữ nguyên KV và `last_tokens` của persona mới.
    pub fn with_kv_snapshot<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let mut key_tokens: Vec<LlamaToken> = Vec::new();
        let saved = if should_snapshot(
            kv_snapshot_enabled(),
            self.vocab_only,
            self.last_tokens.len(),
        ) {
            let warm = self.warm_up_token_count;
            let tokens = self.last_tokens.clone();
            key_tokens = snapshot_key_tokens(&tokens, warm).to_vec();
            self.engine
                .as_mut()
                .and_then(|e| take_kv_snapshot(&mut e.context, &tokens, warm))
        } else {
            None
        };
        let Some(saved) = saved else {
            return f(self);
        };
        let model_path = self.current_model_path.clone();
        let n_ctx = self.n_ctx;
        let warmed_before = self.warmed_persona_tokens.clone();
        let key_before = super::kv_cache_file::key_for_model(&model_path, &key_tokens, n_ctx);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(self)));
        let same_path_and_ctx = self.current_model_path == model_path && self.n_ctx == n_ctx;
        let key_after =
            super::kv_cache_file::key_for_model(&self.current_model_path, &key_tokens, self.n_ctx);
        let persona_changed = persona_changed_in_side_call(
            &key_tokens,
            &self.last_tokens,
            self.warm_up_token_count,
            warmed_before.as_deref(),
            self.warmed_persona_tokens.as_deref(),
        );
        let action = decide_snapshot_action(
            key_before.as_ref(),
            key_after.as_ref(),
            same_path_and_ctx,
            persona_changed,
        );
        if action == SnapshotAction::DiscardAndClear || self.engine.is_none() {
            self.warmed_persona_tokens = None;
        }
        finish_kv_snapshot(
            self.engine.as_mut().map(|e| &mut e.context),
            saved,
            &mut self.last_tokens,
            &mut self.warm_up_token_count,
            action,
        );
        match result {
            Ok(r) => r,
            Err(p) => std::panic::resume_unwind(p),
        }
    }

    /// Prefill sẵn phần mở đầu chung của mọi lượt — `system_prompt` cộng phần
    /// khung trước câu của người dùng — vào KV cache, không sinh token nào.
    ///
    /// [`Self::generate_completion`] chỉ prefill phần đuôi khác lượt trước, nên
    /// làm nóng ngay sau khi nạp model biến câu hỏi đầu tiên thành một lượt "ấm".
    /// Đo 10/10/2026 trên CPU (gemma-4-E4B, build debug, 4 luồng): lượt nguội với
    /// persona 2 239 token mất 101–149 s, các lượt ấm sau đó 2–5 s.
    ///
    /// Trả về số token đã nạp. Token hoá đúng như `generate_completion`
    /// (`compile_prompt` + `AddBos::Always`) để tiền tố khớp từng token.
    pub fn warm_up_prefix(&mut self, system_prompt: &str) -> Result<usize, String> {
        if self.vocab_only {
            return Ok(0);
        }
        let engine = self.engine.as_mut().ok_or(ERR_NO_MODEL)?;

        let tokens = persona_prefix_tokens(&engine.model, system_prompt)?;
        check_prompt_fits(tokens.len(), self.n_ctx)?;

        // N16: thử nạp KV persona từ đĩa trước khi prefill.
        let cache_key = if super::kv_cache_file::enabled() {
            super::kv_cache_file::key_for_model(&self.current_model_path, &tokens, self.n_ctx)
                .map(|k| k.digest())
        } else {
            None
        };
        let cache_dir = super::kv_cache_file::cache_dir();
        if let Some(key) = &cache_key {
            let path = super::kv_cache_file::cache_path_in(&cache_dir, key);
            if path.is_file() {
                engine.context.clear_kv_cache();
                self.last_tokens.clear();
                self.warm_up_token_count = 0;
                self.warmed_persona_tokens = None;
                let loaded = engine
                    .context
                    .state_seq_load_file(&path, 0, tokens.len())
                    .map(|(t, _)| t);
                let decision = match &loaded {
                    Ok(t) => super::kv_cache_file::decide_loaded(&tokens, t),
                    Err(_) => super::kv_cache_file::LoadDecision::Discard,
                };
                match decision {
                    super::kv_cache_file::LoadDecision::Use(n) => {
                        tracing::info!("KV persona: nạp {n} token từ file {path:?}");
                        self.last_tokens = tokens;
                        self.warm_up_token_count = n;
                        self.warmed_persona_tokens = Some(self.last_tokens.clone());
                        return Ok(n);
                    }
                    super::kv_cache_file::LoadDecision::Discard => {
                        match &loaded {
                            Ok(_) => tracing::warn!(
                                "KV persona: dãy token trong file không trùng tiền tố persona, bỏ file {path:?}"
                            ),
                            Err(e) => tracing::warn!(
                                "KV persona: không nạp được file {path:?}: {e}; bỏ file"
                            ),
                        }
                        if let Err(e) = std::fs::remove_file(&path) {
                            tracing::warn!("KV persona: không xoá được file {path:?}: {e}");
                        }
                        engine.context.clear_kv_cache();
                    }
                }
            }
        }

        engine.context.clear_kv_cache();
        self.last_tokens.clear();
        self.warm_up_token_count = 0;
        self.warmed_persona_tokens = None;
        prefill_tail(
            &mut engine.context,
            &mut self.last_tokens,
            &tokens,
            0,
            "Decode failed",
        )?;
        self.last_tokens = tokens;
        self.warm_up_token_count = self.last_tokens.len();
        self.warmed_persona_tokens = Some(self.last_tokens.clone());

        // N16: lưu KV vừa prefill; lỗi chỉ cảnh báo.
        if let Some(key) = &cache_key {
            let path = super::kv_cache_file::cache_path_in(&cache_dir, key);
            let tmp = super::kv_cache_file::temp_path_in(&cache_dir, key);
            let saved = std::fs::create_dir_all(&cache_dir)
                .map_err(|e| e.to_string())
                .and_then(|()| {
                    engine
                        .context
                        .state_seq_save_file(&tmp, 0, &self.last_tokens)
                        .map_err(|e| e.to_string())
                })
                .and_then(|bytes| {
                    std::fs::rename(&tmp, &path)
                        .map(|()| bytes)
                        .map_err(|e| e.to_string())
                });
            match saved {
                Ok(bytes) => tracing::info!("KV persona: đã lưu {bytes} byte vào {path:?}"),
                Err(e) => {
                    tracing::warn!("KV persona: không lưu được file {path:?}: {e}");
                    let _ = std::fs::remove_file(&tmp);
                }
            }
        }
        Ok(self.last_tokens.len())
    }

    /// Thực hiện định tuyến quyết định 1-step (Single-Pass Logit Decision Routing)
    /// theo kiến trúc IBM Granite Switch 4.1.
    ///
    /// Thay vì chạy vòng lặp sinh văn bản nhiều token, hàm này:
    /// 1. Tái sử dụng tiền tố KV cache (`self.last_tokens`) chung với lượt trước.
    /// 2. Chỉ chạy **1 lệnh `decode()` duy nhất** cho phần đuôi `tail_tokens`.
    /// 3. Trích xuất trực tiếp logits của các nhãn lựa chọn (`option_labels`, ví dụ `["A", "B", "C"]`)
    ///    tại vị trí token cuối cùng của prompt và trả về phân phối xác suất Softmax đã hiệu chuẩn.
    pub fn decide_single_pass(
        &mut self,
        prompt: &str,
        option_labels: &[&str],
    ) -> Result<super::decision::DecisionDistribution, String> {
        if self.vocab_only {
            return Err("Cannot run single-pass decision on a vocab-only model".to_string());
        }

        let _guard = GeneratingGuard::enter();
        let engine = self.engine.as_mut().ok_or(ERR_NO_MODEL)?;

        let resolved_options =
            super::decision::resolve_model_option_tokens(&engine.model, option_labels)?;

        let prompt_tokens = engine
            .model
            .str_to_token(prompt, AddBos::Always)
            .map_err(|e| format!("StringToTokenError: {:?}", e))?;
        let prompt_tokens_len = prompt_tokens.len();
        if prompt_tokens_len == 0 {
            return Err("Decision prompt tokenized into 0 tokens".to_string());
        }

        check_prompt_fits(prompt_tokens_len, self.n_ctx)?;

        // 1+2. Tìm tiền tố chung với `self.last_tokens` để tái sử dụng KV cache
        //    (đặc biệt hiệu quả khi nhiều quyết định cùng chia sẻ lượt `State:`),
        //    cắt KV lệch và kẹp warm-up — xem `reuse_kv_prefix`.
        let common_len = Self::reuse_kv_prefix(
            &mut engine.context,
            &mut self.last_tokens,
            &mut self.warm_up_token_count,
            &prompt_tokens,
        );

        // 3. Prefill phần đuôi theo khúc, chỉ bật tính logits ở token cuối cùng.
        // Theo khúc `n_ubatch`; chỉ số logits là của token cuối trong khúc cuối.
        let last_batch_idx = prefill_tail(
            &mut engine.context,
            &mut self.last_tokens,
            &prompt_tokens,
            common_len,
            "Decision prefill decode failed",
        )?;
        self.last_tokens = prompt_tokens;

        // 4. Đọc trực tiếp hàng logits của token cuối cùng trong batch và gom theo các nhãn lựa chọn.
        let logits = engine.context.get_logits_ith(last_batch_idx);

        let mut raw_options = Vec::with_capacity(resolved_options.len());
        for (label, token) in resolved_options {
            let vocab_idx = usize::try_from(token.0).map_err(|_| {
                format!("Invalid negative token ID {} for label '{label}'", token.0)
            })?;
            let &logit = logits.get(vocab_idx).ok_or_else(|| {
                format!(
                    "Token ID {} for label '{label}' out of vocabulary bounds ({})",
                    vocab_idx,
                    logits.len()
                )
            })?;
            raw_options.push((label, token.0, logit));
        }

        super::decision::compute_decision_distribution(raw_options, prompt_tokens_len, common_len)
    }

    /// Định tuyến quyết định 2 lượt (`State:` + `### DECISION`) tận dụng Prefix KV Cache.
    pub fn decide_options(
        &mut self,
        state_text: &str,
        question: &str,
        options: &[super::decision::DecisionOption],
    ) -> Result<super::decision::DecisionDistribution, String> {
        let prompt = super::decision::compile_decision_prompt(state_text, question, options)?;
        let label_refs: Vec<&str> = options.iter().map(|o| o.label.as_str()).collect();
        self.decide_single_pass(&prompt, &label_refs)
    }

    /// Generate one assistant response.
    ///
    /// Internal reasoning/control channels are removed before both the
    /// returned text and `token_callback`. While reasoning is hidden, the
    /// callback receives an empty heartbeat so cancellation-aware callers can
    /// still stop generation at the next token boundary.
    pub fn generate_completion<F>(
        &mut self,
        prompt: &str,
        temperature: f32,
        top_p: f32,
        token_callback: F,
    ) -> Result<CompletionOutput, String>
    where
        F: FnMut(&str) -> bool,
    {
        self.generate_completion_inner(prompt, temperature, top_p, None, token_callback)
    }

    /// Sinh có ràng buộc grammar GBNF, greedy (nhiệt độ 0), trần token nhỏ
    /// ([`TOOL_SELECTION_MAX_TOKENS`]) — dành cho câu trả lời chọn tool.
    ///
    /// Grammar không dựng được (llama.cpp từ chối) thì cảnh báo và rơi về đúng
    /// đường sinh không grammar như `generate_completion(prompt, 0.0, 1.0, ..)`;
    /// khi đó không áp trần nhỏ (caller vẫn phải parse khoan dung).
    pub fn generate_completion_grammar<F>(
        &mut self,
        prompt: &str,
        grammar: &str,
        token_callback: F,
    ) -> Result<CompletionOutput, String>
    where
        F: FnMut(&str) -> bool,
    {
        self.generate_completion_inner(prompt, 0.0, 1.0, Some(grammar), token_callback)
    }

    fn generate_completion_inner<F>(
        &mut self,
        prompt: &str,
        temperature: f32,
        top_p: f32,
        grammar: Option<&str>,
        mut token_callback: F,
    ) -> Result<CompletionOutput, String>
    where
        F: FnMut(&str) -> bool,
    {
        // N14: lấy trần của request NGAY, trước mọi `return Err`, để không rò sang lượt sau.
        let request_cap = self.request_max_tokens.take();
        let dropped_slice_ids = std::mem::take(&mut self.pending_dropped_slice_ids);
        if self.vocab_only {
            return Err("Cannot generate completions on a vocab-only model".to_string());
        }

        let _guard = GeneratingGuard::enter();

        let engine = self.engine.as_mut().ok_or(ERR_NO_MODEL)?;

        // Tokenize prompt
        let prompt_tokens = engine
            .model
            .str_to_token(prompt, AddBos::Always)
            .map_err(|e| format!("StringToTokenError: {:?}", e))?;
        let prompt_tokens_len = prompt_tokens.len();
        // Đo được thì mới quản được. Trước 16/08/2026 không chỗ nào ghi con số
        // này ra, nên không ai biết prompt nền đã **2237 token** ở lượt đầu —
        // chưa có lịch sử, RAG chưa có gì, người dùng mới gõ một câu 30 chữ.
        // Nó nằm ngay trên trần `n_batch` mặc định 2048, và đó là lý do lõi
        // `abort()` ở MỌI lượt thoại chứ không phải thỉnh thoảng.
        tracing::debug!(
            "prompt = {} token (n_ctx = {}, chừa {} cho câu trả lời)",
            prompt_tokens_len,
            self.n_ctx,
            RESERVE_FOR_COMPLETION
        );

        // Lớp 2 của F2 — guard cứng. Prefill ở bước 3 nạp toàn bộ tail_tokens
        // vào MỘT batch rồi mới tới vòng lặp có prune_kv_cache, nên prompt dài
        // hơn n_ctx làm `decode()` hỏng với thông báo khó hiểu ("Decode failed").
        // Guard này biến nó thành lỗi đọc được, và chặn cho MỌI caller —
        // chat:completion, task_plan_chat, vision:ask, agent graph, Telegram —
        // kể cả những chỗ quên cắt lịch sử.
        check_prompt_fits(prompt_tokens_len, self.n_ctx)?;

        // 1+2. Tìm tiền tố chung với token lượt trước, cắt KV phía sau, kẹp warm-up.
        let common_len = Self::reuse_kv_prefix(
            &mut engine.context,
            &mut self.last_tokens,
            &mut self.warm_up_token_count,
            &prompt_tokens,
        );

        Self::log_ahead_gain(self.ahead_mark.take(), common_len);
        let mut n_past = common_len as i32;
        let tail_tokens = &prompt_tokens[common_len..];

        // 3. Prefill tail tokens
        // `prefill_ms` đo bằng `Instant` quanh `decode` prefill (không dùng
        // `timings()`: bộ đếm đó cộng dồn cả decode từng token và phải reset
        // thủ công, dễ lẫn giữa các lượt). `decode` đồng bộ nên số đo là thật.
        let prefill_started = std::time::Instant::now();
        prefill_tail(
            &mut engine.context,
            &mut self.last_tokens,
            &prompt_tokens,
            common_len,
            "Decode failed",
        )?;
        n_past += tail_tokens.len() as i32;
        let prefill_ms = Some(prefill_started.elapsed().as_millis() as u64);

        self.last_tokens = prompt_tokens;

        // Grammar (nếu có) dựng trước để biết có áp trần nhỏ hay không.
        let grammar_sampler =
            grammar.and_then(
                |g| match super::sampler::create_grammar_sampler(&engine.model, g) {
                    Ok(s) => Some(s),
                    Err(e) => {
                        tracing::warn!("không dựng được grammar ({e}); sinh không grammar");
                        None
                    }
                },
            );
        let use_grammar = grammar_sampler.is_some();
        let request_cap = if use_grammar {
            Some(request_cap.map_or(TOOL_SELECTION_MAX_TOKENS, |r| {
                r.min(TOOL_SELECTION_MAX_TOKENS)
            }))
        } else {
            request_cap
        };

        // N14: Tính trần token sinh.
        let token_limit =
            max_new_tokens(self.n_ctx, prompt_tokens_len, env_max_tokens(), request_cap);

        let mut sampler =
            grammar_sampler.unwrap_or_else(|| super::sampler::create_sampler(temperature, top_p));
        let mut decoder = encoding_rs::UTF_8.new_decoder();
        let mut response_text = String::with_capacity(1024);
        let mut raw_response_bytes = 0usize;
        let mut output_filter = super::output_filter::VisibleOutputFilter::from_prompt_tail(prompt);
        let mut callback_active = true;
        let mut completion_tokens_count = 0;
        let mut stop_reason = StopReason::EndOfTurn;

        // 4. Token generation loop
        loop {
            if is_cancel_requested() {
                tracing::info!("Generation cancelled via atomic cancellation token");
                callback_active = false;
                break;
            }

            prune_kv_cache(
                &mut engine.context,
                &mut n_past,
                self.n_ctx as i32,
                &mut self.last_tokens,
                self.can_shift_kv,
                self.warm_up_token_count,
            );

            // -1 = "last logits row" (canonical llama.cpp usage). Index 0 is
            // only coincidentally correct for single-token batches and reads
            // the wrong row right after a multi-token prefill.
            let token = sampler.sample(&engine.context, -1);
            // `LlamaSampler::sample` (llama_sampler_sample) đã tự accept token.
            // Grammar có trạng thái: accept lần hai sẽ lệch và có thể ném
            // ngoại lệ C++ qua FFI, nên với grammar không accept thủ công.
            if !use_grammar {
                sampler.accept(token);
            }
            completion_tokens_count += 1;

            // is_eog_token covers <eos> plus chat-turn terminators like
            // Gemma's <end_of_turn>; matching only token_eos() lets chat
            // models generate past their turn until the safety valve.
            if engine.model.is_eog_token(token) {
                break;
            }

            if let Ok(piece) = engine
                .model
                .token_to_piece(token, &mut decoder, false, None)
                && !piece.is_empty()
            {
                raw_response_bytes = raw_response_bytes.saturating_add(piece.len());
                let keep_running = super::output_filter::forward_filtered_piece(
                    &mut output_filter,
                    &piece,
                    &mut |visible| {
                        response_text.push_str(visible);
                        token_callback(visible)
                    },
                );
                if !keep_running {
                    callback_active = false;
                    stop_reason = StopReason::CallbackStopped;
                    break;
                }
            }

            // N14: Trần token sinh. Kiểm SAU khi token này đã được phát ra (EOG đã
            // xử lý ở trên nên lượt kết thúc tự nhiên không bị báo nhầm là MaxTokens).
            if completion_tokens_count >= token_limit {
                tracing::info!(
                    "Generation stopped: max_tokens reached (prompt={}, generated={}, limit={})",
                    prompt_tokens_len,
                    completion_tokens_count,
                    token_limit
                );
                stop_reason = StopReason::MaxTokens;
                break;
            }

            self.last_tokens.push(token);

            let mut batch = llama_cpp_2::llama_batch::LlamaBatch::new(1, 1);
            batch
                .add(token, n_past, &[0], true)
                .map_err(|e| format!("Failed to add next token: {:?}", e))?;

            engine
                .context
                .decode(&mut batch)
                .map_err(|e| format!("Decode failed on next token: {:?}", e))?;

            n_past += 1;

            if raw_response_bytes > 100_000 || self.last_tokens.len() > self.n_ctx * 2 {
                stop_reason = StopReason::ByteLimit;
                break;
            }
        }

        if is_cancel_requested() {
            return Err("LLM generation cancelled: requested by user".to_string());
        }

        let tail = output_filter.finish();
        response_text.push_str(&tail);
        if callback_active && !tail.is_empty() {
            let _ = token_callback(&tail);
        }

        let output = CompletionOutput {
            text: response_text,
            prompt_tokens: prompt_tokens_len,
            completion_tokens: completion_tokens_count,
            stop_reason,
            reused_prefix_tokens: common_len,
            prefill_ms,
            dropped_slice_ids,
        };
        log_llm_turn(&output, self.n_ctx, &output.dropped_slice_ids);
        Ok(output)
    }

    /// Generate one assistant response using real-time Dual-Channel Chain-of-Thought (CoT) streaming.
    ///
    /// Tokens are demuxed via `ReasoningStreamSplitter` into visible text chunks (`is_thought: false`)
    /// and thought reasoning chunks (`is_thought: true`), dispatched directly to `token_callback(chunk, is_thought)`.
    /// The returned `CompletionOutput.text` contains exclusively the user-visible response text.
    pub fn generate_completion_dual_channel<F>(
        &mut self,
        prompt: &str,
        temperature: f32,
        top_p: f32,
        mut token_callback: F,
    ) -> Result<CompletionOutput, String>
    where
        F: FnMut(&str, bool) -> bool,
    {
        // N14: lấy trần của request NGAY, trước mọi `return Err`, để không rò sang lượt sau.
        let request_cap = self.request_max_tokens.take();
        let dropped_slice_ids = std::mem::take(&mut self.pending_dropped_slice_ids);
        if self.vocab_only {
            return Err("Cannot generate completions on a vocab-only model".to_string());
        }

        let _guard = GeneratingGuard::enter();

        let engine = self.engine.as_mut().ok_or(ERR_NO_MODEL)?;

        // Tokenize prompt
        let prompt_tokens = engine
            .model
            .str_to_token(prompt, AddBos::Always)
            .map_err(|e| format!("StringToTokenError: {:?}", e))?;
        let prompt_tokens_len = prompt_tokens.len();

        tracing::debug!(
            "prompt = {} token (n_ctx = {}, chừa {} cho câu trả lời)",
            prompt_tokens_len,
            self.n_ctx,
            RESERVE_FOR_COMPLETION
        );

        check_prompt_fits(prompt_tokens_len, self.n_ctx)?;

        // 1. Find common prefix with last processed tokens
        let common_len = Self::reuse_kv_prefix(
            &mut engine.context,
            &mut self.last_tokens,
            &mut self.warm_up_token_count,
            &prompt_tokens,
        );

        Self::log_ahead_gain(self.ahead_mark.take(), common_len);
        let mut n_past = common_len as i32;
        let tail_tokens = &prompt_tokens[common_len..];

        // 3. Prefill tail tokens (đo `prefill_ms` bằng `Instant`, như bản thường)
        let prefill_started = std::time::Instant::now();
        prefill_tail(
            &mut engine.context,
            &mut self.last_tokens,
            &prompt_tokens,
            common_len,
            "Decode failed",
        )?;
        n_past += tail_tokens.len() as i32;
        let prefill_ms = Some(prefill_started.elapsed().as_millis() as u64);

        self.last_tokens = prompt_tokens;

        // N14: Tính trần token sinh.
        let token_limit =
            max_new_tokens(self.n_ctx, prompt_tokens_len, env_max_tokens(), request_cap);

        let mut sampler = super::sampler::create_sampler(temperature, top_p);
        let mut decoder = encoding_rs::UTF_8.new_decoder();
        let mut response_text = String::with_capacity(1024);
        let mut raw_response_bytes = 0usize;
        let mut splitter = super::output_filter::ReasoningStreamSplitter::from_prompt_tail(prompt);
        let mut callback_active = true;
        let mut completion_tokens_count = 0;
        let mut stop_reason = StopReason::EndOfTurn;

        // 4. Token generation loop
        loop {
            if is_cancel_requested() {
                tracing::info!("Generation cancelled via atomic cancellation token");
                callback_active = false;
                break;
            }

            prune_kv_cache(
                &mut engine.context,
                &mut n_past,
                self.n_ctx as i32,
                &mut self.last_tokens,
                self.can_shift_kv,
                self.warm_up_token_count,
            );

            let token = sampler.sample(&engine.context, -1);
            sampler.accept(token);
            completion_tokens_count += 1;

            if engine.model.is_eog_token(token) {
                break;
            }

            if let Ok(piece) = engine
                .model
                .token_to_piece(token, &mut decoder, false, None)
                && !piece.is_empty()
            {
                raw_response_bytes = raw_response_bytes.saturating_add(piece.len());
                let chunks = splitter.process_token(&piece);
                for chunk in chunks {
                    match chunk {
                        super::output_filter::StreamChunk::Reasoning(thought) => {
                            if !token_callback(&thought, true) {
                                callback_active = false;
                                break;
                            }
                        }
                        super::output_filter::StreamChunk::VisibleText(visible) => {
                            response_text.push_str(&visible);
                            if !token_callback(&visible, false) {
                                callback_active = false;
                                break;
                            }
                        }
                        super::output_filter::StreamChunk::Heartbeat => {
                            if !token_callback("", false) {
                                callback_active = false;
                                break;
                            }
                        }
                    }
                }
                if !callback_active {
                    stop_reason = StopReason::CallbackStopped;
                    break;
                }
            }

            // N14: Trần token sinh (xem chú thích ở `generate_completion`).
            if completion_tokens_count >= token_limit {
                tracing::info!(
                    "Generation stopped: max_tokens reached (prompt={}, generated={}, limit={})",
                    prompt_tokens_len,
                    completion_tokens_count,
                    token_limit
                );
                stop_reason = StopReason::MaxTokens;
                break;
            }

            self.last_tokens.push(token);

            let mut batch = llama_cpp_2::llama_batch::LlamaBatch::new(1, 1);
            batch
                .add(token, n_past, &[0], true)
                .map_err(|e| format!("Failed to add next token: {:?}", e))?;

            engine
                .context
                .decode(&mut batch)
                .map_err(|e| format!("Decode failed on next token: {:?}", e))?;

            n_past += 1;

            if raw_response_bytes > 100_000 || self.last_tokens.len() > self.n_ctx * 2 {
                stop_reason = StopReason::ByteLimit;
                break;
            }
        }

        if is_cancel_requested() {
            return Err("LLM generation cancelled: requested by user".to_string());
        }

        let tail_chunks = splitter.flush();
        for chunk in tail_chunks {
            match chunk {
                super::output_filter::StreamChunk::Reasoning(thought) => {
                    if callback_active && !thought.is_empty() {
                        let _ = token_callback(&thought, true);
                    }
                }
                super::output_filter::StreamChunk::VisibleText(visible) => {
                    response_text.push_str(&visible);
                    if callback_active && !visible.is_empty() {
                        let _ = token_callback(&visible, false);
                    }
                }
                super::output_filter::StreamChunk::Heartbeat => {}
            }
        }

        let output = CompletionOutput {
            text: response_text,
            prompt_tokens: prompt_tokens_len,
            completion_tokens: completion_tokens_count,
            stop_reason,
            reused_prefix_tokens: common_len,
            prefill_ms,
            dropped_slice_ids,
        };
        log_llm_turn(&output, self.n_ctx, &output.dropped_slice_ids);
        Ok(output)
    }

    /// Answer a question about an image using the multimodal (vision) path of a
    /// VL model (e.g. Qwen3-VL). The `MtmdContext` is built lazily from
    /// `mmproj_path` on first use. Streams pieces to `token_callback` (return
    /// false to stop).
    ///
    /// NOTE: on Windows this requires a **release** build — see the CRT guard
    /// at the top of the body. (The doc link here used to point at
    /// `quiet_crt_assert`, a function that has never existed; rustdoc would
    /// flag it, but `cargo doc` is not a CI step so nothing did.)
    ///
    /// Measured 2026-07-26 on release, Qwen3-VL-2B + mmproj-F16, CPU only:
    /// **~80 s per call** and flat across calls (80.2 / 81.3 / 79.0 s), i.e.
    /// this is per-image cost, not first-call warmup. llama.cpp attributes it
    /// to ~56 s encoding the image slice plus ~29 s decoding 2040 image tokens
    /// in four batches. A CUDA build is the obvious untested lever.
    pub fn answer_with_image<F>(
        &mut self,
        question: &str,
        image: VisionImage,
        temperature: f32,
        top_p: f32,
        mut token_callback: F,
    ) -> Result<CompletionOutput, String>
    where
        F: FnMut(&str) -> bool,
    {
        if self.vocab_only {
            return Err("Cannot generate on a vocab-only model".to_string());
        }
        // Vision needs a RELEASE build on Windows: the debug CRT asserts in the
        // clip/mmproj file loader (llama.cpp links the debug CRT, Rust the release
        // one → fd-table mismatch) and aborts the process. Return a clean error
        // instead of crashing (callers surface it as a spoken/UI apology).
        if cfg!(all(windows, debug_assertions)) {
            return Err(
                "Vision requires a release build (debug CRT assertion in the mmproj loader) — \
                 run the core with `cargo build --release`."
                    .to_string(),
            );
        }
        let _guard = GeneratingGuard::enter();
        let n_gpu_layers = self.n_gpu_layers;
        let mmproj_path = self
            .mmproj_path
            .clone()
            .ok_or("No mmproj (vision projector) configured")?;
        // A vision turn always starts a fresh sequence, so drop any KV-prefix
        // reuse state before borrowing the engine.
        self.last_tokens.clear();
        self.warm_up_token_count = 0;
        // N14: trần của request không áp cho đường thị giác (đã cắt ở 512); bỏ để không rò.
        self.request_max_tokens = None;
        let engine = self.engine.as_mut().ok_or(ERR_NO_MODEL)?;

        // Lazily build the multimodal context from the projector.
        if engine.mtmd.is_none() {
            if !mmproj_path.exists() {
                return Err(format!("mmproj not found: {:?}", mmproj_path));
            }
            let threads = llm_thread_count();
            let params = MtmdContextParams {
                use_gpu: n_gpu_layers > 0,
                print_timings: false,
                n_threads: threads,
                media_marker: CString::new(mtmd_default_marker()).map_err(|e| e.to_string())?,
                image_min_tokens: -1,
                image_max_tokens: 2048,
            };
            let mtmd_path = mmproj_path.to_str().ok_or("mmproj path not UTF-8")?;
            let ctx = MtmdContext::init_from_file(mtmd_path, &engine.model, &params)
                .map_err(|e| format!("mtmd init from {:?}: {}", mmproj_path, e))?;
            engine.mtmd = Some(ctx);
        }
        engine.context.clear_kv_cache();

        // Disjoint field borrows: mtmd (&), context (&mut), model (&mut→&).
        let LlamaEngine {
            context,
            mtmd,
            model,
        } = engine;
        let mtmd = mtmd
            .as_ref()
            .ok_or_else(|| "Multimodal context (mtmd) is not initialized".to_string())?;

        let bitmap = match image {
            VisionImage::Rgb {
                width,
                height,
                data,
            } => MtmdBitmap::from_image_data(width, height, data).map_err(|e| e.to_string())?,
            VisionImage::Encoded(bytes) => {
                MtmdBitmap::from_buffer(mtmd, bytes, false).map_err(|e| e.to_string())?
            }
        };

        // Đi qua `compile_prompt` để prompt thị giác dùng ĐÚNG họ template mà
        // `swap_model` đã nhận diện, thay vì hard-code một họ.
        //
        // **Bug đã sửa 02/08/2026, tìm ra bằng `gemma4_probe`.** Bản cũ ghi cứng
        // ChatML (`<|im_start|>…<|im_end|>`) — đúng khi Qwen3-VL là model VL duy
        // nhất, sai ngay khi có model thứ hai. Với gemma-4 nó vẫn "chạy" (model
        // đủ khoẻ để trả lời), nên KHÔNG có lỗi nào được ném ra; triệu chứng duy
        // nhất là chuỗi `<|im_end|>` rò vào câu trả lời người dùng đọc được, vì
        // `VisibleOutputFilter` dựng theo đuôi prompt nên nó canh sai token dừng.
        // Đây đúng loại hỏng "trông vẫn ổn" mà chỉ một phép khẳng định tường
        // minh về template mới bắt được.
        //
        // Marker media để TRẦN: mtmd tự bọc nó bằng token thị giác của model —
        // đừng viết tay `<|vision_start|>…`.
        use super::prompt::dynamic_prompt::{ContextTokenBudget, DynamicPromptAssembler};
        let messages = [
            super::ChatMessage {
                role: "system".to_string(),
                content: super::persona::PERSONA_LIVA.to_string(),
            },
            super::ChatMessage {
                role: "user".to_string(),
                content: format!("{} {}", mtmd_default_marker(), question),
            },
        ];
        let budget = ContextTokenBudget::new(self.n_ctx, RESERVE_FOR_COMPLETION)
            .map_err(|error| error.to_string())?;
        let (slices, selection) = DynamicPromptAssembler::select_chat_messages(&messages)
            .map_err(|error| error.to_string())?;
        // Both slices are mandatory. Never substitute a text-only measurement,
        // remove the image marker, or trim the current question to make it fit.
        let compiled = DynamicPromptAssembler::compile_exact_budgeted_prompt(
            &slices,
            &selection,
            &budget,
            super::prompt::compile_prompt,
            |prompt| {
                mtmd.tokenize(
                    MtmdInputText {
                        text: prompt.to_string(),
                        add_special: true,
                        parse_special: true,
                    },
                    &[&bitmap],
                )
                .map(|chunks| chunks.total_tokens())
                .map_err(|_| "Multimodal token measurement failed".to_string())
            },
        )
        .map_err(|error| error.to_string())?;
        let prompt = compiled.prompt;
        let mut output_filter =
            super::output_filter::VisibleOutputFilter::from_prompt_tail(&prompt);
        let input = MtmdInputText {
            text: prompt,
            add_special: true,
            parse_special: true,
        };
        let chunks = mtmd
            .tokenize(input, &[&bitmap])
            .map_err(|e| format!("mtmd tokenize: {}", e))?;
        let prompt_tokens = chunks.total_tokens();
        check_prompt_fits(prompt_tokens, self.n_ctx)?;
        let mut n_past = chunks
            .eval_chunks(mtmd, &*context, 0, 0, 512, true)
            .map_err(|e| format!("mtmd eval: {}", e))?;

        let mut sampler = super::sampler::create_sampler(temperature, top_p);
        let mut decoder = encoding_rs::UTF_8.new_decoder();
        let mut text = String::new();
        let mut callback_active = true;
        let mut completion_tokens = 0usize;
        loop {
            if is_cancel_requested() {
                tracing::info!("Vision generation cancelled via atomic cancellation token");
                callback_active = false;
                break;
            }
            if n_past as usize >= self.n_ctx {
                tracing::warn!(
                    "Vision generation reached context limit: n_past={} >= n_ctx={}",
                    n_past,
                    self.n_ctx
                );
                break;
            }
            let token = sampler.sample(&*context, -1);
            sampler.accept(token);
            completion_tokens += 1;
            if model.is_eog_token(token) {
                break;
            }
            if let Ok(piece) = model.token_to_piece(token, &mut decoder, false, None)
                && !piece.is_empty()
            {
                let keep_running = super::output_filter::forward_filtered_piece(
                    &mut output_filter,
                    &piece,
                    &mut |visible| {
                        text.push_str(visible);
                        token_callback(visible)
                    },
                );
                if !keep_running {
                    callback_active = false;
                    break;
                }
            }
            let mut batch = llama_cpp_2::llama_batch::LlamaBatch::new(1, 1);
            batch
                .add(token, n_past, &[0], true)
                .map_err(|e| format!("batch add: {:?}", e))?;
            context
                .decode(&mut batch)
                .map_err(|e| format!("decode: {:?}", e))?;
            n_past += 1;
            if completion_tokens >= RESERVE_FOR_COMPLETION || text.len() > 100_000 {
                break;
            }
        }

        if is_cancel_requested() {
            return Err("Vision generation cancelled: requested by user".to_string());
        }

        let tail = output_filter.finish();
        text.push_str(&tail);
        if callback_active && !tail.is_empty() {
            let _ = token_callback(&tail);
        }

        // Đường vision (mtmd) không dùng tiền tố KV của `last_tokens` và không
        // tách prefill riêng, nên không có số đo.
        Ok(CompletionOutput {
            text,
            prompt_tokens,
            completion_tokens,
            stop_reason: StopReason::EndOfTurn,
            reused_prefix_tokens: 0,
            prefill_ms: None,
            dropped_slice_ids: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// Đếm số lần `warm_up_persona` thật được gọi (test nối dây của `finish_auto_swap`).
        pub(super) static WARM_UP_PERSONA_CALLS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }
    use std::path::Path;

    #[test]
    fn reusable_prefix_len_cases() {
        let t = |v: &[i32]| v.iter().map(|&x| x as u32).collect::<Vec<_>>();
        assert_eq!(reusable_prefix_len::<u32>(&[], &[]), 0);
        assert_eq!(reusable_prefix_len(&[], &t(&[1, 2])), 0);
        assert_eq!(reusable_prefix_len(&t(&[1, 2]), &[]), 0);
        // Trùng hết: kẹp còn len - 1.
        assert_eq!(reusable_prefix_len(&t(&[1, 2, 3]), &t(&[1, 2, 3])), 2);
        // Khác từ token đầu.
        assert_eq!(reusable_prefix_len(&t(&[9, 2, 3]), &t(&[1, 2, 3])), 0);
        // Prompt ngắn hơn last_tokens, là tiền tố của nó.
        assert_eq!(reusable_prefix_len(&t(&[1, 2, 3, 4]), &t(&[1, 2])), 1);
        // Prompt dài hơn, chia sẻ tiền tố.
        assert_eq!(reusable_prefix_len(&t(&[1, 2]), &t(&[1, 2, 5, 6])), 2);
        // Lệch giữa chừng.
        assert_eq!(reusable_prefix_len(&t(&[1, 2, 7]), &t(&[1, 2, 3])), 2);
    }

    #[test]
    fn reuse_prefix_cat_duoc_giu_hanh_vi_cu() {
        let mut calls: Vec<Option<usize>> = Vec::new();
        let mut last = vec![1u32, 2, 3, 4];
        let mut warm = 4usize;
        let n = reuse_prefix_with(&mut last, &mut warm, &[1, 2, 9], &mut |f| {
            calls.push(f);
            true
        });
        assert_eq!(n, 2);
        assert_eq!(last, vec![1, 2]);
        assert_eq!(warm, 2);
        assert_eq!(calls, vec![Some(2)]);
    }

    #[test]
    fn reuse_prefix_cat_that_bai_xoa_het_va_tra_0() {
        let mut calls: Vec<Option<usize>> = Vec::new();
        let mut last = vec![1u32, 2, 3, 4];
        let mut warm = 3usize;
        let n = reuse_prefix_with(&mut last, &mut warm, &[1, 2, 9], &mut |f| {
            calls.push(f);
            f.is_none()
        });
        assert_eq!(n, 0);
        assert!(last.is_empty());
        assert_eq!(warm, 0);
        assert_eq!(calls, vec![Some(2), None]);
    }

    #[test]
    fn reuse_prefix_chung_bang_0_xoa_het() {
        let mut calls: Vec<Option<usize>> = Vec::new();
        let mut last = vec![1u32, 2];
        let mut warm = 2usize;
        let n = reuse_prefix_with(&mut last, &mut warm, &[9, 8], &mut |f| {
            calls.push(f);
            true
        });
        assert_eq!(n, 0);
        assert!(last.is_empty());
        assert_eq!(warm, 0);
        assert_eq!(calls, vec![None]);
    }

    #[test]
    fn reuse_prefix_khong_can_cat_thi_khong_goi_kv() {
        let mut last = vec![1u32, 2];
        let mut warm = 2usize;
        let n = reuse_prefix_with(&mut last, &mut warm, &[1, 2, 5], &mut |_| {
            panic!("không được gọi")
        });
        assert_eq!(n, 2);
        assert_eq!(last, vec![1, 2]);
        assert_eq!(warm, 2);
    }

    #[test]
    fn prefill_chunks_cac_truong_hop_bien() {
        // đuôi rỗng
        assert!(prefill_chunks(5, 0, 512).is_empty());
        // nhỏ hơn một khúc
        assert_eq!(prefill_chunks(0, 10, 512), vec![0..10]);
        // đúng bội số
        assert_eq!(prefill_chunks(0, 1024, 512), vec![0..512, 512..1024]);
        // lẻ, bắt đầu sau tiền tố dùng lại
        assert_eq!(
            prefill_chunks(100, 1100, 512),
            vec![100..612, 612..1124, 1124..1200]
        );
        // ubatch = 0 không lặp vô hạn
        assert_eq!(prefill_chunks(0, 3, 0), vec![0..1, 1..2, 2..3]);
    }

    #[test]
    fn prefill_chunks_phu_kin_khong_chong_lan() {
        for (start, len, ub) in [(0, 2239, 512), (7, 1, 1), (3, 64, 64), (0, 65, 64)] {
            let chunks = prefill_chunks(start, len, ub);
            assert_eq!(chunks.first().map(|r| r.start), Some(start));
            assert_eq!(chunks.last().map(|r| r.end), Some(start + len));
            for w in chunks.windows(2) {
                assert_eq!(w[0].end, w[1].start);
            }
            assert!(chunks.iter().all(|r| r.len() <= ub && !r.is_empty()));
        }
    }

    #[test]
    fn effective_ubatch_kep_ve_n_batch() {
        assert_eq!(effective_ubatch(512, 2048), 512);
        assert_eq!(effective_ubatch(0, 2048), 2048);
        assert_eq!(effective_ubatch(4096, 2048), 2048);
        assert_eq!(effective_ubatch(2048, 2048), 2048);
        assert_eq!(effective_ubatch(0, 0), 1);
    }

    #[test]
    fn normalize_system_info_gop_khoang_trang() {
        let raw = "system_info: n_threads = 8\n CPU : SSE3 = 1 | AVX2 = 1 | \n";
        assert_eq!(
            normalize_system_info(raw),
            "system_info: n_threads = 8 CPU : SSE3 = 1 | AVX2 = 1 |"
        );
        assert_eq!(normalize_system_info(""), "");
    }

    #[test]
    fn llama_system_info_lay_duoc_chuoi_mot_dong() {
        let info = llama_system_info();
        assert!(!info.is_empty());
        assert!(!info.contains('\n'));
    }

    #[test]
    fn chi_token_cuoi_cua_khuc_cuoi_co_logits() {
        let chunks = prefill_chunks(0, 10, 4); // 4 + 4 + 2
        let n = chunks.len();
        let flagged: Vec<(usize, usize)> = chunks
            .iter()
            .enumerate()
            .flat_map(|(k, r)| (0..r.len()).map(move |i| (k, i)))
            .filter(|&(k, i)| chunk_wants_logits(k, n, i, chunks[k].len()))
            .collect();
        assert_eq!(flagged, vec![(2, 1)]);
    }

    #[test]
    fn last_tokens_sau_khi_huy_giua_chung() {
        let chunks = prefill_chunks(100, 1100, 512);
        assert_eq!(prefilled_len_after(100, &chunks, 0), 100);
        assert_eq!(prefilled_len_after(100, &chunks, 1), 612);
        assert_eq!(prefilled_len_after(100, &chunks, 2), 1124);
        assert_eq!(prefilled_len_after(100, &chunks, 3), 1200);
        assert_eq!(prefilled_len_after(0, &[], 0), 0);
    }

    fn fake_params() -> SwapLoadParams {
        params(128)
    }

    #[test]
    fn llm_turn_fields_mang_n_ctx_va_dropped_slice_ids() {
        let out = CompletionOutput {
            text: String::new(),
            prompt_tokens: 900,
            completion_tokens: 40,
            stop_reason: StopReason::EndOfTurn,
            reused_prefix_tokens: 300,
            prefill_ms: None,
            dropped_slice_ids: Vec::new(),
        };
        let dropped = vec!["history-3".to_string(), "history-4".to_string()];
        let f = llm_turn_fields(&out, 8192, &dropped);
        assert_eq!(f.n_ctx, 8192);
        assert_eq!(f.prompt_tokens, 900);
        assert_eq!(f.reused_prefix_tokens, 300);
        assert_eq!(f.prefill_tokens, 600);
        assert_eq!(f.completion_tokens, 40);
        assert_eq!(f.dropped_slice_ids, dropped);
        assert!(
            llm_turn_fields(&out, 4096, &[])
                .dropped_slice_ids
                .is_empty()
        );
    }

    fn params(n_ctx: usize) -> SwapLoadParams {
        SwapLoadParams {
            n_ctx,
            n_gpu_layers: 0,
            vocab_only: false,
        }
    }

    fn fake_load(p: &Path, _: &SwapLoadParams) -> Result<String, String> {
        let name = p.to_string_lossy().to_string();
        if name.starts_with("bad") {
            Err(format!("lỗi nạp {name}"))
        } else {
            Ok(name)
        }
    }

    #[test]
    fn swap_fallback_target_fails_old_reloads() {
        let mut slot: Option<String> = None;
        let mut calls: Vec<(String, usize)> = Vec::new();
        let r = swap_with_fallback(
            &mut slot,
            Path::new("bad-expert"),
            &params(4096),
            Some((Path::new("router"), &params(128))),
            |p, q| {
                calls.push((p.to_string_lossy().to_string(), q.n_ctx));
                fake_load(p, q)
            },
        );
        assert!(matches!(r, Ok(SwapOutcome::RolledBack(ref e)) if e.contains("bad-expert")));
        assert_eq!(slot.as_deref(), Some("router"));
        // Model cũ phải được nạp lại với đúng tham số cũ (n_ctx=128), không phải của đích.
        assert_eq!(
            calls,
            vec![
                ("bad-expert".to_string(), 4096),
                ("router".to_string(), 128)
            ]
        );
    }

    #[test]
    fn swap_fallback_no_previous_model() {
        let mut slot: Option<String> = None;
        let params = fake_params();
        let r = swap_with_fallback(&mut slot, Path::new("bad-expert"), &params, None, fake_load);
        let err = r.unwrap_err();
        assert!(err.contains("lỗi nạp bad-expert") && err.contains("không có model cũ"));
        assert!(slot.is_none());
    }

    #[test]
    fn finish_auto_swap_rolled_back_sets_backoff_and_keeps_role() {
        use crate::llm::expert_governor::ModelRole;
        let mut m = LlamaRouterManager::new(128, 0).expect("manager");
        assert!(m.swap_backoff_until.is_none());
        let r = m.finish_auto_swap(SwapOutcome::RolledBack("x".into()), ModelRole::Expert);
        assert!(r.unwrap_err().contains('x'));
        assert_eq!(m.governor.current_role, ModelRole::Router);
        assert!(m.swap_backoff_until.is_some());
        let r = m.finish_auto_swap(SwapOutcome::Target, ModelRole::Expert);
        assert!(r.is_ok());
        assert_eq!(m.governor.current_role, ModelRole::Expert);
        assert!(m.swap_backoff_until.is_none());
    }

    #[test]
    fn finish_auto_swap_calls_warm_up_once_per_outcome_and_never_when_disabled() {
        use crate::llm::expert_governor::ModelRole;
        for (env, expected) in [(None, 1), (Some("1"), 1), (Some("0"), 0)] {
            for outcome in [SwapOutcome::Target, SwapOutcome::RolledBack("x".into())] {
                let mut m = LlamaRouterManager::new(128, 0).expect("manager");
                let mut calls = 0;
                let _ = m.finish_auto_swap_with(outcome, ModelRole::Expert, env, |_| {
                    calls += 1;
                    Ok(5)
                });
                assert_eq!(calls, expected, "env={env:?}");
            }
        }
    }

    #[test]
    fn finish_auto_swap_real_wiring_calls_warm_up_persona() {
        use crate::llm::expert_governor::ModelRole;
        for outcome in [SwapOutcome::Target, SwapOutcome::RolledBack("x".into())] {
            WARM_UP_PERSONA_CALLS.with(|c| c.set(0));
            let mut m = LlamaRouterManager::new(128, 0).expect("manager");
            let _ = m.finish_auto_swap(outcome, ModelRole::Expert);
            let n = WARM_UP_PERSONA_CALLS.with(|c| c.get());
            // Nếu môi trường chạy test đặt LIVA_LLM_WARMUP=0 thì không gọi; ngược lại đúng một lần.
            let off = std::env::var("LIVA_LLM_WARMUP").is_ok_and(|v| v.trim() == "0");
            assert_eq!(n, if off { 0 } else { 1 });
        }
    }

    #[test]
    fn finish_auto_swap_warm_up_error_keeps_result_semantics() {
        use crate::llm::expert_governor::ModelRole;
        let mut m = LlamaRouterManager::new(128, 0).expect("manager");
        let r = m.finish_auto_swap_with(SwapOutcome::Target, ModelRole::Expert, None, |_| {
            Err("hỏng".into())
        });
        assert!(r.is_ok());
        assert_eq!(m.governor.current_role, ModelRole::Expert);
        let r = m.finish_auto_swap_with(
            SwapOutcome::RolledBack("x".into()),
            ModelRole::Expert,
            None,
            |_| Err("hỏng".into()),
        );
        assert!(r.unwrap_err().contains('x'));
        assert!(m.swap_backoff_until.is_some());
    }

    #[test]
    fn swap_fallback_both_fail() {
        let mut slot: Option<String> = Some("stale".into());
        let params = fake_params();
        let r = swap_with_fallback(
            &mut slot,
            Path::new("bad-expert"),
            &params,
            Some((Path::new("bad-router"), &params)),
            fake_load,
        );
        let err = r.unwrap_err();
        assert!(err.contains("lỗi nạp bad-expert") && err.contains("lỗi nạp bad-router"));
        assert!(slot.is_none());
    }

    #[test]
    fn swap_fallback_target_ok() {
        let mut slot: Option<String> = None;
        let params = fake_params();
        let r = swap_with_fallback(
            &mut slot,
            Path::new("expert"),
            &params,
            Some((Path::new("router"), &params)),
            fake_load,
        );
        assert_eq!(r, Ok(SwapOutcome::Target));
        assert_eq!(slot.as_deref(), Some("expert"));
    }

    #[tokio::test]
    async fn test_llama_router_manager_swap_and_tokenize() {
        let model_path = Path::new("../models/ggml-vocab-llama-spm.gguf");
        if !model_path.exists() {
            println!("Skipping test: model file not found");
            return;
        }

        let mut manager = LlamaRouterManager::new(128, 0).unwrap();

        let res = manager
            .swap_model(model_path, Some(128), Some(0), Some(true))
            .await;
        assert!(res.is_ok(), "Failed to swap model: {:?}", res.err());

        assert!(manager.engine.is_some());
        assert_eq!(manager.current_model_path, model_path);

        let engine = manager.engine.as_ref().unwrap();
        let tokens = engine.model.str_to_token("Hello world", AddBos::Always);
        assert!(tokens.is_ok());
        let tokens_val = tokens.unwrap();
        assert!(!tokens_val.is_empty());

        let completion_res = manager.generate_completion("Hello", 0.7, 0.9, |_| true);
        assert!(completion_res.is_err());
        assert_eq!(
            completion_res.err().unwrap(),
            "Cannot generate completions on a vocab-only model"
        );
    }

    #[tokio::test]
    async fn test_swap_model_detects_chatml_for_qwen() {
        // Auto-detection of the Qwen ChatML family from the GGUF chat_template.
        // vocab_only load is fast (metadata only) and enough to read the template.
        let model_path = std::path::PathBuf::from(
            "E:\\AI_Models\\Qwen3-VL-2B-Instruct-GGUF\\Qwen3-VL-2B-Instruct-Q4_K_M.gguf",
        );
        if !model_path.exists() {
            eprintln!("skipping: Qwen3-VL GGUF not on disk");
            return;
        }
        let mut manager = LlamaRouterManager::new(128, 0).unwrap();
        manager
            .swap_model(&model_path, Some(128), Some(0), Some(true))
            .await
            .expect("swap Qwen model (vocab_only)");
        assert!(
            super::super::prompt::CHATML.load(std::sync::atomic::Ordering::Relaxed),
            "swap_model should set CHATML=true for a Qwen (<|im_start|>) chat template"
        );
        assert!(
            !super::super::prompt::GEMMA4_MARKERS.load(std::sync::atomic::Ordering::Relaxed),
            "GEMMA4_MARKERS must be false for a ChatML model"
        );
    }

    #[test]
    fn test_llm_threads_env_parsing() {
        // Biến môi trường thắng mặc định, kể cả khi có khoảng trắng.
        assert_eq!(llm_thread_count_from(Some("6"), 20), 6);
        assert_eq!(llm_thread_count_from(Some(" 12 "), 20), 12);
        // Giá trị rác, rỗng, 0 hay âm thì rơi về mặc định theo máy.
        for bad in ["", "abc", "0", "-3"] {
            assert_eq!(llm_thread_count_from(Some(bad), 20), 8, "{bad:?}");
        }
        assert_eq!(llm_thread_count_from(None, 20), 8);
    }

    #[test]
    fn llm_threads_batch_env_parsing() {
        // Không đặt hoặc rỗng: giữ số luồng sinh, không coi là lỗi.
        assert_eq!(llm_thread_batch_count_from(None, 8), (8, true));
        assert_eq!(llm_thread_batch_count_from(Some("  "), 8), (8, true));
        // Giá trị dương thắng, kể cả có khoảng trắng.
        assert_eq!(llm_thread_batch_count_from(Some("12"), 8), (12, true));
        assert_eq!(llm_thread_batch_count_from(Some(" 4 "), 8), (4, true));
        // Rác, 0, âm: về số luồng sinh và báo không hợp lệ.
        for bad in ["abc", "0", "-3", "1.5"] {
            assert_eq!(
                llm_thread_batch_count_from(Some(bad), 8),
                (8, false),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn default_llm_threads_kep_trong_4_den_8() {
        assert_eq!(default_llm_threads(1), 4);
        assert_eq!(default_llm_threads(8), 4);
        assert_eq!(default_llm_threads(12), 6);
        assert_eq!(default_llm_threads(16), 8);
        // i5-14600KF: 20 luồng logic — điểm tối ưu đo được là 8, không phải 10.
        assert_eq!(default_llm_threads(20), 8);
        assert_eq!(default_llm_threads(64), 8);
    }

    #[test]
    fn guard_cho_qua_khi_prompt_du_ngan() {
        // 4096 - 512 = 3584 la nguong; 3583 phai lot
        assert!(check_prompt_fits(3583, 4096).is_ok());
        assert!(check_prompt_fits(0, 4096).is_ok());
        assert!(check_prompt_fits(100, 1024).is_ok());
    }

    #[test]
    fn guard_chan_dung_tai_nguong() {
        // dung bang nguong da phai chan: khong con cho cho phan tra loi
        let r = check_prompt_fits(3584, 4096);
        assert!(r.is_err(), "prompt_len + RESERVE == n_ctx phai bi chan");
        let msg = r.unwrap_err();
        assert!(msg.contains("3584"), "phai neu so token that: {}", msg);
        assert!(msg.contains("4096"), "phai neu n_ctx: {}", msg);
        assert!(
            msg.contains("LIVA_MAX_HISTORY_MESSAGES") && msg.contains("LIVA_LLM_N_CTX"),
            "phai chi ra cach khac phuc: {}",
            msg
        );
    }

    #[test]
    fn guard_chan_khi_prompt_dai_hon_ca_n_ctx() {
        assert!(check_prompt_fits(10_000, 4096).is_err());
    }

    #[test]
    fn guard_chan_moi_thu_khi_n_ctx_qua_nho() {
        // n_ctx <= RESERVE_FOR_COMPLETION: khong sinh noi cau tra loi tu te
        assert!(check_prompt_fits(0, RESERVE_FOR_COMPLETION).is_err());
        assert!(check_prompt_fits(0, 16).is_err());
        assert!(check_prompt_fits(1, 128).is_err());
    }

    #[test]
    fn guard_khong_tran_so_khi_prompt_cuc_lon() {
        // cong truc tiep se tran va panic o debug build
        assert!(check_prompt_fits(usize::MAX - 1, 4096).is_err());
        assert!(check_prompt_fits(usize::MAX, usize::MAX).is_err());
    }

    // ─── N14: Tests cho max_new_tokens ──────────────────────────────────────

    #[test]
    fn max_new_tokens_chi_con_lai_cua_context() {
        // n_ctx=4096, prompt=3000 → 4096−3000−1 = 1095
        assert_eq!(max_new_tokens(4096, 3000, None, None), 1095);
    }

    #[test]
    fn max_new_tokens_env_cap_thang() {
        // env_cap nhỏ hơn phần còn lại → lấy env_cap
        assert_eq!(max_new_tokens(4096, 3000, Some(100), None), 100);
    }

    #[test]
    fn max_new_tokens_request_cap_thang() {
        // request_cap nhỏ hơn cả hai → lấy request_cap
        assert_eq!(max_new_tokens(4096, 3000, Some(200), Some(50)), 50);
    }

    #[test]
    fn max_new_tokens_ca_hai_cap() {
        // env_cap nhỏ hơn request_cap → lấy env_cap
        assert_eq!(max_new_tokens(4096, 3000, Some(80), Some(200)), 80);
    }

    #[test]
    fn max_new_tokens_toi_thieu_la_1() {
        // prompt >= n_ctx → context_remaining = 0, nhưng tối thiểu trả 1
        assert_eq!(max_new_tokens(100, 200, None, None), 1);
        assert_eq!(max_new_tokens(100, 200, Some(0), None), 1);
        assert_eq!(max_new_tokens(100, 100, None, None), 1);
    }

    #[test]
    fn max_new_tokens_khong_cap() {
        // Không có cap nào → lấy toàn bộ context_remaining
        assert_eq!(max_new_tokens(4096, 0, None, None), 4095);
    }

    #[test]
    fn max_new_tokens_cap_zero_van_la_1() {
        // cap = 0 → cap.max(1) = 1
        assert_eq!(max_new_tokens(4096, 3000, Some(0), None), 1);
        assert_eq!(max_new_tokens(4096, 3000, None, Some(0)), 1);
    }

    // ─── N14: Tests cho env_max_tokens_from ─────────────────────────────────

    #[test]
    fn env_max_tokens_phan_tich_so_duong() {
        assert_eq!(env_max_tokens_from(Some("512")), Some(512));
        assert_eq!(env_max_tokens_from(Some(" 100 ")), Some(100));
    }

    #[test]
    fn env_max_tokens_bo_qua_rac() {
        assert_eq!(env_max_tokens_from(Some("")), None);
        assert_eq!(env_max_tokens_from(Some("0")), None);
        assert_eq!(env_max_tokens_from(Some("abc")), None);
        assert_eq!(env_max_tokens_from(Some("-5")), None);
        assert_eq!(env_max_tokens_from(None), None);
    }

    // ─── N14: Tests cho prune_keep_position ─────────────────────────────────

    #[test]
    fn prune_keep_position_mac_dinh() {
        // n_ctx=4096 → default_s = min(512, 512) = 512, warm_up=0 → 512
        assert_eq!(prune_keep_position(4096, 0), 512);
    }

    #[test]
    fn prune_keep_position_n_ctx_nho() {
        // n_ctx=16 → default_s = min(2, 512) = 2, warm_up=0 → 2
        assert_eq!(prune_keep_position(16, 0), 2);
    }

    #[test]
    fn prune_keep_position_warm_up_lon_hon() {
        // n_ctx=4096, warm_up=2239 → max(512, 2239) = 2239
        assert_eq!(prune_keep_position(4096, 2239), 2239);
    }

    #[test]
    fn prune_keep_position_warm_up_nho_hon() {
        // n_ctx=4096, warm_up=100 → max(512, 100) = 512
        assert_eq!(prune_keep_position(4096, 100), 512);
    }

    #[test]
    fn prune_plan_warm_up_dai_khong_vuot_n_past() {
        // n_ctx=4096, persona 2239, n_past=4096: s=2239, k=512 → s+k=2751 ≤ 4096
        let (s, k) = prune_plan(4096, 4096, 2239).unwrap();
        assert_eq!((s, k), (2239, 512));
        assert!(s + k <= 4096);
    }

    #[test]
    fn prune_plan_bo_qua_khi_khong_du_cho() {
        // warm-up gần bằng n_ctx: s+k > n_past → không cắt
        assert_eq!(prune_plan(4096, 4096, 3900), None);
        assert_eq!(prune_plan(4096, 4096, 4096), None);
    }

    #[test]
    fn prune_plan_mac_dinh() {
        assert_eq!(prune_plan(4096, 4096, 0), Some((512, 512)));
        assert_eq!(prune_plan(16, 16, 0), Some((2, 2)));
    }

    #[test]
    fn prune_plan_luon_giu_s_cong_k_trong_n_past() {
        for warm in [0usize, 1, 100, 512, 2239, 3584, 3585, 4000, 5000] {
            if let Some((s, k)) = prune_plan(4096, 4096, warm) {
                assert!(s >= warm as i32);
                assert!(s + k <= 4096);
            }
        }
    }

    #[test]
    fn prune_keep_position_warm_up_bang_default() {
        // n_ctx=4096, warm_up=512 → max(512, 512) = 512
        assert_eq!(prune_keep_position(4096, 512), 512);
    }

    #[test]
    fn cancel_ticket_issued_before_cancel_is_cancelled_on_enter() {
        let _lock = CANCEL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let ticket = issue_turn_ticket();
        request_cancel();
        let _scope = adopt_turn_ticket(ticket);
        let guard = GeneratingGuard::enter();
        assert!(is_cancel_requested());
        assert!(is_ticket_cancelled(ticket));
        drop(guard);
        assert!(!is_cancel_requested());
    }

    #[test]
    fn cancel_when_idle_does_not_affect_later_tickets() {
        let _lock = CANCEL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        request_cancel();
        let ticket = issue_turn_ticket();
        assert!(!is_ticket_cancelled(ticket));
        let _scope = adopt_turn_ticket(ticket);
        let _guard = GeneratingGuard::enter();
        assert!(!is_cancel_requested());
    }

    #[test]
    fn cancel_nested_guard_shares_outer_ticket() {
        let _lock = CANCEL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let ticket = issue_turn_ticket();
        let _scope = adopt_turn_ticket(ticket);
        let outer = GeneratingGuard::enter();
        let inner = GeneratingGuard::enter();
        assert!(!is_cancel_requested());
        request_cancel();
        assert!(is_cancel_requested());
        drop(inner);
        // Guard trong đã rơi nhưng lượt ngoài vẫn giữ vé và vẫn bị huỷ.
        assert!(is_cancel_requested());
        drop(outer);
        assert!(!is_cancel_requested());
    }

    #[test]
    fn cancel_tickets_pure_semantics() {
        let t = CancelTickets::new();
        let queued = t.issue();
        t.cancel_all_issued();
        assert!(t.is_cancelled(queued));
        let later = t.issue();
        assert!(!t.is_cancelled(later));
        t.cancel_all_issued();
        assert!(t.is_cancelled(later));
        assert!(!t.is_cancelled(t.issue()));
    }

    #[test]
    fn cancel_enter_without_ticket_issues_its_own() {
        let _lock = CANCEL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let guard = GeneratingGuard::enter();
        assert!(!is_cancel_requested());
        request_cancel();
        assert!(is_cancel_requested());
        drop(guard);
    }
}
