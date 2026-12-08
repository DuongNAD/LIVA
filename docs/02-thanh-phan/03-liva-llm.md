---
title: "Crate liva-llm"
updated: 2026-12-08
commit: 750d3e1d
stale-ok: 6ef79bb6
status: living
covers:
  - crates/liva-llm/Cargo.toml
  - crates/liva-llm/src/lib.rs
  - crates/liva-llm/src/actor.rs
  - liva-native-core/src/boot.rs
  - liva-native-core/src/llm/service.rs
  - liva-native-core/src/llm/prompt/dynamic_prompt.rs
  - liva-native-core/src/artifact_trust.rs
  - liva-native-core/src/llm/trust_cache.rs
---

# Crate liva-llm

`crates/liva-llm` là một actor xếp lịch cho lệnh sinh văn bản: hàng đợi ba mức ưu tiên, chạy suy luận trong `spawn_blocking`, và cờ huỷ để ngắt lượt đang chạy khi có lệnh ưu tiên cao hơn. Crate **không chứa engine suy luận** — phần gọi llama.cpp do `liva-native-core` cắm vào dưới dạng closure. Ở HEAD, actor được dựng trong `AppState` nhưng **không lệnh runtime nào gửi việc qua nó** (mục 4), nên toàn bộ cơ chế ưu tiên là **[THIẾU]** trên đường chạy mặc định.

## 1. Thành phần

Phụ thuộc chỉ gồm `tokio` (features `sync`, `rt`, `rt-multi-thread`, `macros`, `time`), `anyhow`, `tracing` (`crates/liva-llm/Cargo.toml`). Toàn bộ mã nằm trong `crates/liva-llm/src/actor.rs`, `lib.rs` chỉ re-export.

| Ký hiệu | Vai trò |
|---|---|
| `crates/liva-llm/src/actor.rs#Priority` | `Low = 0`, `Normal = 1`, `High = 2`, có `Ord` |
| `LlmCommand` | `GenerateText { prompt, priority, token_tx, responder, cancel_token }` và `Shutdown`; `Shutdown` luôn mang mức `High` (`crates/liva-llm/src/actor.rs#LlmCommand::priority`) |
| `PriorityQueue` (riêng tư) | Ba `VecDeque` `high`/`normal`/`low`; `crates/liva-llm/src/actor.rs#PriorityQueue::pop` lấy theo thứ tự High → Normal → Low, FIFO trong cùng mức |
| `crates/liva-llm/src/actor.rs#LlmBackendFn` | Backend không streaming: `FnMut(&str) -> anyhow::Result<String>` |
| `crates/liva-llm/src/actor.rs#LlmStreamingBackendFn` | Backend streaming: nhận prompt, `Option<mpsc::Sender<String>>` cho từng mẩu chữ, và `Arc<AtomicBool>` cờ huỷ |
| `LlmActor` | Giữ receiver, hàng đợi và backend tuỳ chọn; gắn backend bằng `crates/liva-llm/src/actor.rs#LlmActor::with_backend` hoặc `crates/liva-llm/src/actor.rs#LlmActor::with_streaming_backend` |
| `LlmActorHandle` | `#[derive(Clone)]`, bọc `mpsc::Sender<LlmCommand>` |

## 2. Vòng lặp và cơ chế ngắt

`crates/liva-llm/src/actor.rs#LlmActor::run`:

1. Mỗi vòng, rút hết lệnh đang chờ bằng `try_recv` vào hàng đợi, rồi lấy lệnh ưu tiên cao nhất. Hàng đợi rỗng thì `recv().await` lệnh kế tiếp và rút tiếp những lệnh tới cùng lúc.
2. `crates/liva-llm/src/actor.rs#LlmActor::handle_command` chạy backend trong `tokio::task::spawn_blocking`.
3. Trong lúc chờ, `tokio::select!` vừa đợi tác vụ xong vừa nhận lệnh mới. Lệnh mới luôn được đẩy vào hàng đợi; nếu nó là `Shutdown` hoặc có mức **cao hơn hẳn** lượt đang chạy thì actor đặt `cancel.store(true, Ordering::SeqCst)`. Lệnh cùng mức không ngắt.
4. Kết quả (kể cả lỗi do bị huỷ) trả về người gọi qua `oneshot`. Lượt bị huỷ không được xếp lại.
5. Gặp `Shutdown` khi đã tới lượt xử lý, vòng lặp thoát.

Việc dừng sinh token phụ thuộc backend có đọc cờ huỷ hay không. Backend do `build_app_state` cắm vào đọc cờ này cùng `llm::engine::is_cancel_requested()` (từ N11, `92850962`, kiểm vé huỷ của lượt đang giữ engine thay vì một cờ toàn cục) sau mỗi mẩu chữ (`liva-native-core/src/boot.rs#build_app_state`).

**Không có backend:** actor trả `"Simulated response to: <prompt>"` (và stream ba mẩu chữ giả nếu có `token_tx`). Đây là nguồn của lỗi lịch sử từ `f041c08` tới 10/10/2026, khi mọi câu trả lời chat đều là chuỗi này. `liva-native-core/src/lib.rs#AppState::mock_llm` vẫn dựng actor không backend cho test.

## 3. Giao diện `LlmActorHandle`

```rust
impl LlmActorHandle {
    pub fn new(sender: mpsc::Sender<LlmCommand>) -> Self;
    pub async fn generate_text(&self, prompt: impl Into<String>, priority: Priority)
        -> anyhow::Result<String>;
    pub async fn generate_text_stream(&self, prompt: impl Into<String>, priority: Priority,
        token_tx: Option<mpsc::Sender<String>>) -> anyhow::Result<String>;
    pub async fn generate_text_stream_cancellable(&self, prompt: impl Into<String>,
        priority: Priority, token_tx: Option<mpsc::Sender<String>>,
        cancel_token: Option<Arc<AtomicBool>>) -> anyhow::Result<String>;
    pub async fn shutdown(&self) -> anyhow::Result<()>;
}
```

Hai hàm đầu ủy quyền cho `crates/liva-llm/src/actor.rs#LlmActorHandle::generate_text_stream_cancellable`. Không truyền `cancel_token` thì actor tự tạo một cờ riêng; người gọi khi đó không huỷ được từ bên ngoài.

## 4. Cách `liva-native-core` dùng crate này

- `build_app_state` tạo kênh 128 phần tử, dựng `LlmActor::new(rx).with_streaming_backend(backend)` với backend khoá engine llama.cpp dùng chung, `tokio::spawn` vòng lặp, rồi gói handle vào `LlmService` (`liva-native-core/src/boot.rs#build_app_state`).
- `LlmService` `Deref` sang `LlmActorHandle`, nhưng các lệnh cần model lấy thẳng engine qua `liva-native-core/src/llm/service.rs#LlmService::require_router` rồi gọi `liva-native-core/src/llm/engine.rs#LlamaRouterManager::generate_completion`. Từ K87 (N74), `LlmService` còn cung cấp `liva-native-core/src/llm/service.rs#LlmService::unload_vlm_projector_guarded` để giải phóng thật `MtmdContext` (`mmproj`) khỏi RAM/VRAM ngoài mutex router khi `VisualGovernor` hết cooldown mà giữ nguyên `mmproj_path` cho lượt `vision:ask` kế tiếp.
- Ở HEAD không có call-site `generate_text*` nào trong `liva-native-core/src` hay `liva-desktop/src-tauri/src` (tìm bằng grep ngày 28/11/2026). Nơi duy nhất gọi là hai lệnh đo của `crates/liva-tools/src/main.rs`, với `Priority::Normal` và actor **không backend**, tức chỉ đo chi phí điều phối trên câu trả lời giả.

Hệ quả: vai trò dự kiến của từng mức (High cho lệnh ngắt, Normal cho lượt hội thoại, Low cho việc nền) chưa được hiện thực ở đâu. **[THIẾU]** — cần chuyển `chat:completion`, đường thoại và các tác vụ nền sang gửi qua handle với mức ưu tiên tương ứng.

## 5. Phần liên quan nằm ngoài crate

Hai cơ chế từng được ghi vào tài liệu này nhưng thực ra nằm trong `liva-native-core`:

- **Ngân sách prompt — [OK]** — `chat:completion` dựng các lát prompt rồi gọi `liva-native-core/src/llm/engine.rs#LlamaRouterManager::generate_budgeted_completion_from_slices_dual_channel`. Hàm này tạo `ContextTokenBudget::new(n_ctx, RESERVE_FOR_COMPLETION)` (`liva-native-core/src/llm/prompt/dynamic_prompt.rs#ContextTokenBudget::new`): giữ chỗ cố định 512 token cho câu trả lời (`liva-native-core/src/llm/engine.rs#RESERVE_FOR_COMPLETION`), prompt được tối đa `n_ctx − 512 − 1` token, đếm bằng tokenizer thật (`liva-native-core/src/llm/prompt/dynamic_prompt.rs#DynamicPromptAssembler::compile_exact_budgeted_prompt`). Khi thiếu chỗ, các lát bị loại theo `liva-native-core/src/llm/prompt/dynamic_prompt.rs#SlicePriority` từ P4 (ngữ cảnh hội thoại) ngược về P0 (persona lõi, không bao giờ bị loại). `n_ctx` mặc định 4096 (`LIVA_LLM_N_CTX`). Kiểu `PromptBudget` chia theo tỉ lệ (55% system trong `liva-native-core/src/llm/prompt/dynamic_prompt.rs#PromptBudget::for_dialogue`, 40%/30% trong `from_context_window`) có trong code nhưng không có call-site ngoài file của nó — **[THIẾU]**.
- **Kiểm tin cậy model — [OK]** — `liva-native-core/src/artifact_trust.rs#verify_model_artifact` từ chối đường dẫn chứa `..` hoặc không phải `.gguf`, chuẩn hoá đường dẫn trong thư mục models, rồi so SHA-256 với giá trị ghim trong `data/models-manifest.json` nhúng vào binary (`liva-native-core/src/artifact_trust.rs#EMBEDDED_MANIFEST`). `liva-native-core/src/llm/trust_cache.rs#check_or_verify_artifact` nhớ kết quả theo đường dẫn + kích thước + mtime, trong RAM và trong bảng `artifact_trust_cache`, để không băm lại file lớn. Áp dụng cho GGUF/mmproj khi nạp model router, cho `llm:swap_model`, và cho model wake (`liva-native-core/src/artifact_trust.rs#verify_trusted_file`); không tìm thấy call-site kiểm SHA-256 khi nạp các model ONNX khác (STT, TTS, VAD).

## 6. Hạn chế đã biết

- Hàng đợi ưu tiên và cơ chế ngắt không chạy trên đường mặc định (mục 4).
- Engine dùng chung nằm sau một `tokio::sync::Mutex`; mọi lệnh cần model xếp hàng theo thứ tự lấy khoá, không theo mức ưu tiên.
- Hàng đợi nội bộ (`VecDeque`) không giới hạn; actor rút hết kênh vào đó, nên sức chứa kênh không chặn được số lệnh tồn đọng.
- Chưa có số đo độ trễ ngắt trên backend thật.

## Liên quan

- [liva-native-core](./01-liva-native-core.md) — `LlmService`, trình tự khởi động, định tuyến lệnh
- [liva-tools](./06-liva-tools.md) — lệnh đo dùng actor
- [Nguyên lý cognitive actor](../01-kien-truc/02-nguyen-ly-cognitive-actor.md) — mô hình actor của hệ thống
- [Mô hình AI và tài nguyên](../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md) — file model, manifest
- [Cấu hình và biến môi trường](../03-phat-trien-van-hanh/01-cau-hinh-va-bien-moi-truong.md) — `LIVA_LLM_*`
