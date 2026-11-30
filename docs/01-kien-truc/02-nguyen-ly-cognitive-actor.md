---
title: "Mô hình actor và vòng một lượt hội thoại"
updated: 2026-11-30
commit: 158545ea
status: living
covers:
  - crates/liva-llm/src/actor.rs
  - liva-native-core/src/db_actor.rs
  - liva-native-core/src/lib.rs
  - liva-native-core/src/agent/graph/pipeline.rs
  - liva-native-core/src/webrtc/voice_coordinator.rs
  - liva-native-core/src/webrtc/turn_shadow.rs
  - liva-native-core/src/webrtc/pipeline.rs
  - liva-native-core/src/cognitive/policy.rs
---

# Mô hình actor và vòng một lượt hội thoại

Tài liệu này mô tả một lượt hội thoại đi qua lõi như thế nào, các actor nào thực sự chạy và cách lõi quyết định người dùng đã nói xong. Dành cho người sửa đường xử lý chat, thoại hoặc ghi DB. Khác biệt quan trọng nhất so với thiết kế: lõi có **hai đường xử lý riêng** (văn bản và giọng nói), và actor LLM ưu tiên ba cấp tuy được khởi động nhưng **không lệnh runtime nào gửi việc qua nó**.

## 1. Hai đường xử lý một lượt

| | Văn bản (`chat:completion`) | Giọng nói (widget) |
|---|---|---|
| Lối vào | `liva-native-core/src/commands/llm.rs#handle` (cũng như Telegram và API OpenAI) → `liva-native-core/src/lib.rs#handle_chat_completion_scoped` | `liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::ingest_mic_chunk` (VAD, ngắt lượt) → STT → `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::spawn_llm_and_tts` |
| Điều phối | Mã tuần tự trong một hàm | `StateGraph` dựng bởi `liva-native-core/src/agent/graph/pipeline.rs#build_pipeline_graph`, nút vào là `router`, các nút khác: `mcp_tool_exec`, `message_draft`, `tool_exec`, `chat_completion`, `vision` |
| Phạm vi bộ nhớ | `local`/`default` (lệnh IPC); Telegram dùng `telegram:<id>`, API OpenAI dùng hằng `MEMORY_OWNER`/`MEMORY_CONVERSATION` | `local`/`<conversation_id>` của phiên thoại |
| Trạng thái | **[OK]** | **[OK]** |

Đường văn bản, theo thứ tự trong `handle_chat_completion_scoped`:

1. Ghép các lát prompt theo độ ưu tiên: persona (P0), lược đồ công cụ MCP (P1, chỉ khi `LIVA_TOOL_CALLING` bật — từ N10b), lịch sử (P4), lượt người dùng mới nhất (bắt buộc giữ, kèm khối ký ức nếu có; từ N10b/N10d không còn lát ký ức P3 riêng). Dựng bằng `liva-native-core/src/llm/prompt/chat_prompt.rs#build_chat_prompt_slices`.
2. Truy hồi ký ức bằng `liva-native-core/src/agent/graph/memory_scope.rs#recall_context_scoped` — chỉ chạy khi có model embedding, không có thì bỏ qua (xem [bộ nhớ](./03-kien-truc-bo-nho-da-tang.md)). Kết quả vào khối `<recalled_memory>` đặt **sau** câu của người dùng trong lượt cuối, để lịch sử (dựng bằng câu gốc) vẫn là tiền tố KV của lượt sau (chi tiết ở [harness](./05-harness-va-system-prompt.md) mục 4 và 8). **[MỘT PHẦN]**
3. Active Recall: `liva-native-core/src/active_recall.rs#ActiveRecallManager::try_intercept_turn` có thể trả lời thẳng mà không gọi LLM; chỉ bật khi `LIVA_ENABLE_ACTIVE_RECALL=1` (`liva-native-core/src/active_recall.rs#ActiveRecallConfig::from_env`). **[MỘT PHẦN]**
4. Khoá engine llama.cpp dùng chung (`liva-native-core/src/llm/service.rs#LlmService::require_router`), tự tráo sang model expert theo độ khó nếu file model expert đã được cấu hình và tồn tại, rồi sinh có ngân sách token; khi `stream: true` từng mảnh được đẩy qua kênh `tx` (xem [IPC](./04-giao-thuc-ipc-tauri-v2.md)).
5. Lưu lượt hội thoại qua DbActor bằng `liva-native-core/src/agent/graph/memory_scope.rs#persist_turn_scoped` — cũng cần model embedding; thiếu thì lượt không được lưu vào bộ nhớ dài hạn.

Trần token sinh (N14, `3e4a3ba1`): trước khi sinh, bước 4 đặt `request_max_tokens` từ trường `max_tokens` của payload (chỉ API OpenAI điền trường này) và xoá nó sau lượt; kết quả trả thêm `stop_reason` (`liva-native-core/src/llm/engine.rs#StopReason`). Trần thực tế còn tính với `LIVA_LLM_MAX_TOKENS` và phần ngữ cảnh còn lại (`liva-native-core/src/llm/engine.rs#max_new_tokens`; chi tiết ở [cấu hình](../03-phat-trien-van-hanh/01-cau-hinh-va-bien-moi-truong.md)). Đường thoại không có `max_tokens` của request nên chỉ chịu hai ràng buộc còn lại.

Sổ lượt (N13a/N13b, `4f914ff8`, `b27d1198`; N13c, `7fad0203`): nút `chat_completion` của đường thoại mở một dòng `turn_ledger` khi vào nút và đóng ở mọi lối ra với lý do `completed`, `aborted` hoặc `error` (`liva-native-core/src/agent/graph/turn_record.rs#map_turn_result`; `aborted` không mang nhãn lý do, xem [harness](./05-harness-va-system-prompt.md) mục 10 điểm 18). Từ N13c, đường văn bản (chat, Telegram, OpenAI) cũng ghi sổ này qua `liva-native-core/src/agent/graph/turn_record.rs#ChatTurnGuard::open`. Khi tráo model tự động lỗi, nút `chat_completion` ghi `tracing::warn!` rồi dùng model hiện có (N15, `9d4ba960`). Nút `router` cấp mã lượt (`turn_id`) và `chat_completion` dùng lại mã đó (N13e, `f5a00a85`), để cặp sự kiện hỏi/quyết định khi `ExecPolicy` trả `ask` gắn đúng lượt (bảng `turn_events`). Đường thoại lúc bị ngắt: nếu người dùng đã nghe ≥ 1 mệnh đề thì checkpoint có tin `assistant` gồm đúng các mệnh đề đó (N23, `7532132d`; `SpokenTracker` nối vào đường phát ở N23b, `4b3a10ed`), nhưng điều kiện "đã nghe" cần khung `OP_ACK_PLAYING` từ client mà chưa có đường production nào đưa vào lõi (harness mục 10 điểm 17). Ngắt lời khi trợ lý đang nói chỉ có hiệu lực sau khi đoạn nói đủ ngưỡng thời lượng (N24, `ca15e598`, harness mục 10 điểm 16). **[MỘT PHẦN]**

## 2. Actor LLM và engine dùng chung

**Actor `liva-llm`** (`crates/liva-llm/src/actor.rs#LlmActor::run`):

- Hàng đợi ba cấp `High`/`Normal`/`Low` (`crates/liva-llm/src/actor.rs#Priority`); trước mỗi lệnh, vòng lặp rút hết kênh vào hàng đợi để lệnh ưu tiên cao được lấy trước.
- Mỗi lệnh sinh chạy trong `tokio::task::spawn_blocking`; trong lúc chờ, lệnh mới có ưu tiên cao hơn (hoặc `Shutdown`) bật cờ huỷ `Arc<AtomicBool>` của lệnh đang chạy (`crates/liva-llm/src/actor.rs#LlmActor::handle_command`).
- Được khởi động trong `liva-native-core/src/boot.rs#build_app_state` với kênh dung lượng 128.

**[THIẾU]** trên đường chạy: không có mã runtime nào gửi `GenerateText` vào actor. Chat văn bản, đường thoại và `vision:ask` đều khoá thẳng engine dùng chung `liva-native-core/src/llm/service.rs#SharedRouter` (`Arc<tokio::sync::Mutex<LlamaRouterManager>>`) và giữ khoá suốt lượt sinh. Vì vậy hai lượt đồng thời xếp hàng ở mutex này, không theo độ ưu tiên; huỷ lượt đang sinh đi qua lệnh `llm:cancel`, không qua cờ huỷ của actor.

## 3. DbActor: một luồng ghi SQLite duy nhất

Actor ghi đang chạy là của `liva-native-core`, không phải của `liva-storage`:

- `liva-native-core/src/db_actor.rs#DbActorHandle::try_new` mở kênh bounded dung lượng 1024 và một luồng hệ điều hành riêng tên `liva-db-writer-actor`.
- Gom lô: lấy lệnh đầu tiên, rồi rút **ngay** các lệnh đang chờ sẵn trong kênh, tối đa 50 lệnh; không chờ thêm theo thời gian. Lệnh `Execute` (closure tuỳ ý) và `Flush` cắt lô.
- Mỗi lô chạy trong `BEGIN IMMEDIATE … COMMIT`; một lệnh lỗi làm `ROLLBACK` cả lô và báo lỗi cho mọi lệnh trong lô (`liva-native-core/src/db_actor.rs#process_transactional_batch`).
- Sau `COMMIT`, nếu lô có thay đổi đồ thị tri thức, actor cập nhật bản dựng `CsrGraph` của nó và công bố ảnh chụp mới qua `ArcSwap` cho luồng đọc.
- `liva-cua` ghi nhật ký qua `liva_storage::DbActorHandle`; lõi cầu nối handle đó sang actor thật bằng `liva-native-core/src/db_actor.rs#DbActorHandle::to_storage_handle`.

`crates/liva-storage/src/lib.rs#run_db_actor` (async, có tham số cửa sổ thời gian) chỉ được dùng trong test. Ghi qua một luồng duy nhất làm giảm tranh chấp ghi, nhưng các kết nối vẫn đặt `busy_timeout = 5000` (`crates/liva-storage/src/pragmas.rs#configure_connection`) và lõi vẫn có nhánh nhận diện lỗi khoá tạm thời (`liva-native-core/src/db.rs#is_transient_sqlite_lock_error`).

## 4. Ngắt lượt thoại

VAD Silero chạy trên khung 512 mẫu ở 16 kHz (32 ms). Ba mốc đếm theo số khung im lặng liên tiếp, đều đổi được bằng biến môi trường (`liva-native-core/src/webrtc/vad.rs#VadConfig::from_env`):

| Mốc | Mặc định | Việc xảy ra |
|---|---|---|
| `LIVA_VAD_SPECULATIVE_FRAMES` | 4 khung (~128 ms) | Chạy STT từng phần trên đoạn âm thanh đã có |
| `LIVA_VAD_PROBE_FRAMES` | 6 khung (~192 ms) | Hỏi bộ phân loại Smart Turn |
| `LIVA_VAD_END_FRAMES` | 14 khung (~448 ms) | VAD tự kết thúc lượt nếu chưa bị cắt sớm |

Mốc 4 và 6 khung còn có công tắc `LIVA_SPECULATIVE_PREFILL_ENABLED` / `LIVA_SILENCE_PROBE_ENABLED` (mặc định bật; tắt thì mốc tương ứng là `None`).

**Cổng từ đánh thức `WakeGate`** **[MỘT PHẦN]**. `liva-native-core/src/wake.rs#WakeGate::from_env` nằm giữa lúc VAD kết thúc lượt và `on_vad_end` trong `liva-native-core/src/webrtc/voice_coordinator.rs`: khi cổng chưa mở thì ở chế độ `asr_prefix`/`hybrid` lượt được chép STT một lần (`transcribe_for_wake`) và đối chiếu cụm đánh thức, còn ở `trained_model` cổng chỉ mở qua classifier chạy theo dòng âm thanh (`check_streaming`); không khớp thì lượt bị bỏ, không tới LLM. Tắt mặc định (`LIVA_WAKE_MODE=off`, mọi lượt đi tiếp); `asr_prefix`, `trained_model` hoặc `hybrid` mới bật cổng. Cụm mặc định là "hey liva" (`LIVA_WAKE_PHRASES` ghi đè được), cổng mở `LIVA_WAKE_WINDOW_SECS` mặc định 45 s sau khớp; chế độ dùng model cần file classifier (mặc định `wake_liva_en_v3.onnx`).

**Smart Turn v3.2** (`liva-native-core/src/webrtc/turn_shadow.rs#SmartTurnClassifier::evaluate_turn`) là bộ phân loại **âm thanh** dạng ONNX: nhận log-mel 80×800 của 8 giây cuối, trả xác suất người nói đã xong. `crates/liva-core-types/src/lib.rs#AdaptiveTurnDecision::from_probability` chia ba nhánh:

- `p > 0.92` — `ImmediateCutoff`: kết thúc lượt ngay ở mốc dò.
- `0.50 ≤ p ≤ 0.92` — `HesitationWait`; `p < 0.50` — `Incomplete`: chỉ phát sự kiện `voice:turn_arbitration`, chờ tiếp tới mốc kết thúc của VAD.

Trạng thái **[MỘT PHẦN]**: code bật mặc định (`LIVA_TURN_GATE_ENABLED`, rơi về `LIVA_TURN_SHADOW_ENABLED`, mặc định `true` — `liva-native-core/src/webrtc/session.rs#VoiceRuntimeConfig::from_env`) nhưng cần file `models/smart_turn_v3.2_cpu.onnx`; thiếu file thì chỉ còn VAD. Hằng `liva-native-core/src/webrtc/turn_taking.rs#ActiveTurnGate::SLA_DEADLINE_MS` (225 ms) chỉ dùng để ghi cờ `sla_met` vào log; độ trễ suy luận thực tế của Smart Turn chưa đo.

**Prefill suy đoán** **[THIẾU]**. Bản chép STT từng phần ở mốc 4 khung được gửi vào `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::handle_speculative_prefill`, nhưng hàm này chỉ lưu chuỗi vào một trường và trường đó bị xoá ở `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::cancel_active_operations`; không có gì được nạp trước vào KV cache của LLM.

## 5. Chính sách chạy công cụ

Cổng thật trên mọi lời gọi công cụ tới `mcp_tool_exec` là `ExecPolicy` (`auto` / `ask` / `block`) trong `liva-native-core/src/llm/tool_calling.rs#ExecPolicy::for_tool`: cấu hình người dùng thắng, rồi tới `LIVA_MCP_AUTOEXEC`, còn lại chỉ vài công cụ native trong `liva-native-core/src/llm/tool_calling.rs#NATIVE_AUTOEXEC` được tự chạy, mọi công cụ khác mặc định là `ask` (chỉ đề xuất). `liva-native-core/src/llm/tool_calling.rs#execute_call` từ chối công cụ không phải `auto`. **[OK]** cho nhánh từ khóa (`liva-native-core/src/agent/graph/intent.rs#route_intent`), là nhánh chạy mặc định. Nhánh để LLM tự chọn công cụ từ lược đồ (`liva-native-core/src/llm/tool_calling.rs#select_tool`) là **[MỘT PHẦN]**: tắt mặc định, bật bằng `LIVA_TOOL_CALLING=1` (`liva-native-core/src/llm/tool_calling.rs#enabled`); server MCP ngoài chỉ vào catalog qua `LIVA_TOOL_CALLING_SERVERS`.

Gửi tin nhắn đi theo hai pha: nút `message_draft` của đồ thị chỉ gọi `message:draft`; việc gửi chỉ xảy ra khi UI phát `message:confirm`. **[OK]**

Phân hạng rủi ro `RiskTier` (`liva-native-core/src/cognitive/policy.rs:9-28`) có năm mức: R0 (chỉ đọc), R1 (thay đổi hoàn tác được), R2 (quyền cấp sẵn trong phạm vi hẹp), R3 (bắt buộc người dùng duyệt), R4 (cấm hẳn). Bộ phân loại `liva-native-core/src/cognitive/policy.rs#PolicyEngine::classify_tool` chỉ được gọi từ `ScopedToolRegistry` và `ExecutorPolicy`, mà cả hai không có call-site runtime. **[THIẾU]** trên đường chạy.

## 6. Hạn chế đã biết

- Hai đường văn bản và giọng nói tách rời nên hành vi lệch nhau: chat văn bản không đi qua `StateGraph`, không chạy công cụ MCP mà chỉ đưa lược đồ của chúng vào prompt.
- Actor `liva-llm` và hàng đợi ưu tiên của nó là code chạy được nhưng chưa nối dây (mục 2).
- `.env.example` ghi Smart Turn ở "shadow mode" và đặt `LIVA_TURN_SHADOW_ENABLED=0`, trong khi code mặc định bật và dùng kết quả để cắt lượt (mục 4) — code là nguồn sự thật.
- Prefill suy đoán và `RiskTier` mới có phần khung (mục 4, 5).

## Liên quan

- [Tổng quan kiến trúc](./01-tong-quan-va-tam-nhin.md) — workspace và bề mặt chạy
- [Bộ nhớ đa tầng](./03-kien-truc-bo-nho-da-tang.md) — những gì DbActor ghi và RAG đọc
- [IPC Tauri và giao thức stdin/stdout](./04-giao-thuc-ipc-tauri-v2.md) — cách lệnh và luồng token tới được lõi
- [Crate liva-llm](../02-thanh-phan/03-liva-llm.md) — chi tiết actor
- [Crate liva-native-core](../02-thanh-phan/01-liva-native-core.md)
