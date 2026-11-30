---
title: "Harness LLM và system prompt của trợ lý"
updated: 2026-11-30
commit: 3e4a3ba1
status: living
covers:
  - liva-native-core/src/llm/prompt/persona.rs
  - liva-native-core/src/llm/prompt/dynamic_prompt.rs
  - liva-native-core/src/llm/prompt/compact_assembler.rs
  - liva-native-core/src/llm/prompt/mod.rs
  - liva-native-core/src/agent/graph/intent.rs
  - liva-native-core/src/agent/graph/complexity.rs
  - liva-native-core/src/agent/graph/memory_scope.rs
  - liva-native-core/src/llm/tool_calling.rs
  - liva-native-core/src/tts/avatar_control.rs
---

# Harness LLM và system prompt của trợ lý

Tài liệu mô tả "harness" — phần mã bao quanh model để chạy trọn một lượt hội thoại (nhận đầu vào, định tuyến, truy hồi ký ức, dựng prompt, sinh, chạy công cụ, phát tiếng) — và system prompt (persona) của trợ lý. Viết từ code ở `0f369d95`, commit đưa vào hai thay đổi đi kèm tài liệu này: tên hiển thị trong persona là **Lyra** (hằng vẫn tên `PERSONA_LIVA`, tên nội bộ vẫn là "liva"), và phong cách nói gọn, ít cảm xúc chốt ngày 28/11/2026 (mục 6). `covers` chỉ liệt kê các file mà tài liệu này là nguồn chính; những file lớn đổi thường xuyên như `lib.rs`, `boot.rs`, `liva-native-core/src/llm/engine.rs`, `liva-native-core/src/agent/graph/pipeline.rs` được trích dẫn theo ký hiệu nhưng không đưa vào `covers`, để tài liệu không bị báo lỗi thời mỗi lần chúng đổi. Actor và hàng đợi ưu tiên đã có tài liệu riêng nên không lặp lại ở đây: xem [Mô hình actor](./02-nguyen-ly-cognitive-actor.md) và [Crate liva-llm](../02-thanh-phan/03-liva-llm.md).

## 1. Các lối vào

| Lối vào | Điểm vào trong code | Đường xử lý | Trạng thái |
|---|---|---|---|
| Thoại (widget) | `liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::ingest_mic_chunk` → `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::spawn_llm_and_tts` | `StateGraph` (mục 2) | **[OK]** |
| Chat gõ chữ (UI) | `liva-native-core/src/commands/llm.rs#handle` (`chat:completion`) → `liva-native-core/src/lib.rs#handle_chat_completion_scoped` | Mã tuần tự, không qua graph | **[OK]** |
| Telegram | `liva-native-core/src/telegram.rs` gọi `handle_chat_completion_scoped` | Như chat gõ chữ | **[OK]** |
| API tương thích OpenAI | `liva-native-core/src/openai_api.rs` gọi `handle_chat_completion_scoped` | Như chat gõ chữ; chỉ mở khi đặt `LIVA_OPENAI_PORT` | **[MỘT PHẦN]** |
| Đo/CLI nội bộ | `crates/liva-tools/src/main.rs` | Gửi qua actor `liva-llm` không backend | chỉ để đo, xem [liva-llm](../02-thanh-phan/03-liva-llm.md) |

Điểm cần nhớ: mọi đường đều khoá **cùng một engine llama.cpp** (`SharedRouter`, một `tokio::sync::Mutex`) bằng `spawn_blocking` rồi `blocking_lock`; actor `liva-llm` không nằm trên đường nào trong bảng trên (đã ghi ở tài liệu actor). Hệ quả cho harness: không có hàng đợi ưu tiên, hai lượt đồng thời xếp hàng theo thứ tự lấy khoá.

## 2. Vòng một lượt

Đường thoại (đầy đủ nhất). Mốc thời gian `TurnMilestone` (VC-4a) chỉ có trên đường này.

```mermaid
sequenceDiagram
    participant VAD as VoiceCoordinator (VAD, Smart Turn)
    participant P as WebRTCActor
    participant STT as STT (khoá riêng)
    participant G as StateGraph
    participant R as router (route_intent)
    participant M as Bộ nhớ (recall/persist)
    participant L as Engine llama.cpp (Mutex)
    participant T as TTS + AvatarSpeechFilter
    VAD->>P: on_vad_end(audio)
    P->>P: cancel_active_operations() (session_id += 1)
    Note over P: milestone vad_end
    P->>STT: feed_audio (kiểm epoch trước/sau khoá)
    STT-->>P: SttCompleted (bỏ nếu epoch cũ) — milestone stt_done
    P->>G: nạp checkpoint theo conversation_id, thêm lượt user
    G->>R: route_intent(text)
    alt Vision / Weather / OsControl / SmartHome / SendMessage
        R->>G: nhánh nhanh (vision, mcp_tool_exec, tool_exec, message_draft)
        G->>G: đẩy kết quả vào hội thoại với role tool
    else Chat
        R->>R: phân loại độ khó; select_tool (mặc định tắt)
    end
    G->>M: recall_context_scoped(user_text)
    G->>L: generate_budgeted_completion (cắt lát cho vừa n_ctx)
    L-->>T: từng mẩu chữ (kiểm epoch mỗi mẩu) — milestone first_token
    T-->>P: frame loa — milestone first_speaker_frame
    G->>M: persist_turn_scoped, lưu checkpoint
```

Các bước, theo code:

1. `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::handle_vad_end` lấy `turn_t0`, gọi `cancel_active_operations` (huỷ STT/LLM/TTS cũ, tăng `session_id`, dừng `tts_player`, gửi `OP_FLUSH`) rồi mới đọc epoch mới để ghép với `TurnMilestone::at_turn`. Thứ tự này là bẫy đã được ghi chú trong code: đọc epoch trước khi huỷ thì bộ gom số loại cả lượt mà không báo lỗi.
2. STT chạy trong `spawn_blocking`, kiểm `active_session_id` trước và sau khi lấy khoá; kết quả của epoch cũ bị bỏ ở `handle_stt_completed`.
3. `spawn_llm_and_tts` nạp checkpoint theo `conversation_id` (không phải `session_id`, vì `session_id` tăng mỗi sự kiện VAD). Chưa có checkpoint thì khởi tạo với `PERSONA_LIVA` làm tin `system` đầu tiên. Dựng graph bằng `liva-native-core/src/agent/graph/pipeline.rs#build_pipeline_graph`, nút vào `router`.
4. Nút `router` gọi `liva-native-core/src/agent/graph/intent.rs#route_intent` (mục 3).
5. Nút `chat_completion`: `AgentState::trim_history` (trần mặc định 20 tin, `LIVA_MAX_HISTORY_MESSAGES`; vượt trần thì cắt theo bậc xuống `cap / 2`, mục 10 điểm 14), chèn persona nếu thiếu, truy hồi ký ức (mục 4), rồi `LlamaRouterManager::generate_budgeted_completion` trong `spawn_blocking` (mục 5). Trước đó có lần tráo model theo độ khó (`maybe_auto_swap_blocking`) nếu đã cấu hình model expert.
6. Token đi qua kênh tới `liva-native-core/src/agent/graph/pipeline.rs#send_llm_chunk_if_current` (bỏ mẩu nếu epoch đã đổi, hết hạn chờ sau `LLM_TTS_BACKPRESSURE_TIMEOUT` = 2 giây), sang `spawn_tts_receiver`: `AvatarSpeechFilter` nuốt tag điều khiển, `TtsChunker` cắt mệnh đề, tổng hợp từng mệnh đề.
7. Sau khi sinh xong: ghi telemetry (`TurnTelemetryRecord`, `entry_path = "graph"`), `persist_turn_scoped`, thêm tin assistant, `trim_history` lần nữa (để checkpoint không phình).

Đường chat gõ chữ (`liva-native-core/src/lib.rs#handle_chat_completion_scoped`): đọc `messages`, dựng lát prompt (mục 5), thử Active Recall (`LIVA_ENABLE_ACTIVE_RECALL=1` mới chạy; trả lời thẳng không tốn token), khoá engine, sinh với `generate_budgeted_completion_from_slices_dual_channel`, ghi telemetry `entry_path = "chat"`, `persist_turn_scoped`. Không có `route_intent`, không chạy công cụ, không có checkpoint: lịch sử do client gửi lên.

## 3. Định tuyến ý định

`liva-native-core/src/agent/graph/intent.rs#route_intent` là bảng từ khoá, không tốn token LLM. Thứ tự ưu tiên trong code:

1. `SendMessage` (đứng đầu có chủ đích, để thân tin nhắn không bị nhánh khác cướp) → `message_draft`: chỉ soạn bản nháp, việc gửi cần lệnh `message:confirm` riêng.
2. `Vision` (hỏi về màn hình) → `vision`, đi qua `answer_with_image`.
3. `Weather` → `mcp_tool_exec` gọi `get_weather`.
4. `OsControl` (âm lượng/nhạc, chỉ từ vựng tiếng Việt) → `mcp_tool_exec` (`control_volume`/`control_media`).
5. `SmartHome` (thiết bị + hành động) → `tool_exec`.
6. `Chat` — phân loại `DoKho` (`liva-native-core/src/agent/graph/complexity.rs#phan_loai_do_kho_with_embedder`), rồi `liva-native-core/src/llm/tool_calling.rs#select_tool`; hàm này trả `None` ngay nếu `LIVA_TOOL_CALLING` tắt, nên mặc định đi thẳng `chat_completion`.

Ba nhánh công cụ đều đẩy kết quả vào hội thoại dưới role `tool`; `chat_completion` sinh câu nói lại cho người dùng. `compile_prompt` bọc tin `tool` giữa hội thoại trong `<tool_result>…</tool_result>` (mục 7).

## 4. Truy hồi ký ức

`liva-native-core/src/agent/graph/memory_scope.rs#recall_context_scoped`: bỏ qua nếu câu rỗng hoặc chưa có model embedding (`state.embedder`); khi đó trả `None` và lượt chạy như chưa có RAG. Còn lại: `embed_query` → `db::search_hybrid_vectors` với `top_k` = `LIVA_RAG_TOP_K` (mặc định 3, hợp lệ 1–20), lọc theo `ConversationMemoryScope::recall_filter` (owner `local`, category là conversation) → cộng thêm tri thức đồ thị từ `CsrGraph` (PageRank cá nhân hoá, tối đa 3 nút) → nối thành một chuỗi. Các ký ức được gia cố (`reinforce_memories`) mỗi lần được truy hồi. Chuỗi được bọc bởi `memory_system_message` và đưa vào dưới dạng **tin `system`**:

- Đường thoại: chèn ở vị trí 1, ngay sau persona.
- Đường chat gõ chữ: lát `p3_recalled_facts` ưu tiên P3 (mục 5).

Trạng thái: **[MỘT PHẦN]** — phụ thuộc file embedding `models/embedding/{model.onnx,tokenizer.json}` (xem [bộ nhớ đa tầng](./03-kien-truc-bo-nho-da-tang.md)). Không thấy `sanitize_untrusted` áp dụng riêng cho nội dung ký ức; nội dung này nằm trong dãy `system` đầu và được ghép nguyên văn (mục 7).

## 5. Lát prompt, ưu tiên, ngân sách

`liva-native-core/src/llm/prompt/dynamic_prompt.rs`: mỗi lát (`PromptSlice`) có `SlicePriority` P0–P4 và `sequence_order`. Việc cắt ở `DynamicPromptAssembler::compile_exact_budgeted_prompt`:

- Biên: `ContextTokenBudget::new(n_ctx, RESERVE_FOR_COMPLETION)`, `RESERVE_FOR_COMPLETION = 512` (`liva-native-core/src/llm/engine.rs`); prompt tối đa `n_ctx − 512 − 1` token. Với `n_ctx` mặc định 4096 là **3583** token (phép tính từ hằng số).
- Đo **bằng tokenizer thật** sau mỗi lần cắt (biên dịch template rồi `str_to_token`), không dùng ước lượng `len/4`.
- **Bắt buộc, không bao giờ bị cắt:** mọi lát có `mandatory_ids` hoặc ưu tiên P0 (persona, lượt người dùng mới nhất). Nếu chỉ riêng phần này đã quá biên, hàm trả `RequiredContentTooLarge` thay vì cắt thêm.
- **Cắt trước:** nhóm tuỳ chọn có số ưu tiên **lớn nhất** (P4 rồi P3…), trong cùng mức thì `sequence_order` **nhỏ nhất** (cũ nhất) trước. Mỗi lượt hỏi–đáp trong lịch sử là một nhóm nguyên tử (`atomic_groups`): giữ cả hoặc bỏ cả.

Bố cục ở đường chat gõ chữ (`handle_chat_completion_scoped`):

| Lát | Ưu tiên | Số thứ tự | Ghi chú |
|---|---|---|---|
| `p0_core_persona` | P0, bắt buộc | 0 | tin `system` đầu tiên của client, nếu không có thì `PERSONA_LIVA` |
| `p1_active_tool_schemas` | P1 | 1 | lược đồ gọn của toàn bộ công cụ native (xem vấn đề 2) |
| `p3_recalled_facts` | P3 | 2 | ký ức truy hồi |
| `turn_N` (lịch sử) | P4 | từ 11 | nhóm theo lượt |
| lượt user mới nhất | P0, bắt buộc | cuối | |

Thứ tự cắt thực tế: lịch sử cũ nhất → lịch sử mới hơn → ký ức → lược đồ công cụ. Đường thoại không dựng lát riêng: `generate_budgeted_completion` gọi `select_chat_messages`, trong đó **mọi tin `system` đều là P0 bắt buộc** — nên ký ức truy hồi trên đường thoại không bao giờ bị cắt, chỉ lịch sử bị cắt. Đây là khác biệt giữa hai đường (xem mục 10).

`PromptBudget` và `assemble_prompt` (cùng file) không có call-site ngoài file; ngân sách nhìn thấy trong runtime chỉ là `ContextTokenBudget`. **[THIẾU]** (code mồ côi, theo định nghĩa ở `docs/README.md` §4.2).

Lát bị cắt **không được ghi log**: `BudgetedPrompt::dropped_slice_ids` được điền nhưng không nơi nào ngoài `dynamic_prompt.rs` đọc nó (tìm bằng grep), và engine chỉ lấy `compiled.prompt`. Xem vấn đề 4.

## 6. Cấu trúc persona

`liva-native-core/src/llm/prompt/persona.rs#PERSONA_LIVA` là một `concat!` hai phần. Phần văn bản, theo thứ tự, dặn:

1. Vai trò: trợ lý giọng nói cá nhân chạy cục bộ trên PC người dùng, tên hiển thị Lyra, "calm, precise".
2. **Chính sách ngôn ngữ:** ưu tiên tiếng Việt; trả lời theo ngôn ngữ người dùng đang nói; lẫn lộn hoặc không rõ thì mặc định tiếng Việt.
3. **Hình thức nói:** câu trả lời được TTS đọc to, nên chỉ câu hội thoại thuần, không markdown, gạch đầu dòng, emoji, khối mã, không đọc URL hay đường dẫn.
4. **Phong cách Lyra** (chốt 28/11/2026, cảm hứng từ một trợ lý AI điềm tĩnh kiểu Jarvis, nhưng không nhái giọng hay câu thoại của ai): nói câu trả lời trước, thường một đến hai câu ngắn; không rào đón, không chuyện phiếm trừ khi người dùng mở lời, không dấu chấm than, không xin lỗi lặp lại; cảm xúc thấp và đều. Trong tiếng Việt tự xưng **"tôi"** và **không xưng hô** với người dùng (không "anh", "chị", "bạn", "ngài", "sir"). Xác nhận yêu cầu bằng vài chữ ("Đã rõ.", "Tôi đang nghe."). Khi có lỗi hoặc không giúp được thì nói cái gì hỏng và bước tiếp theo trong một câu. Test `persona_giu_phong_cach_gon_tu_xung_toi_khong_xung_ho` khoá các quy tắc này.
5. **Trung thực về công cụ:** không giả vờ tự thực hiện thao tác thiết bị; hệ thống chạy công cụ và đưa kết quả trong thẻ `<tool_result>`; có `<tool_result>` thì báo kết quả ngắn gọn; không biết thì nói thật.
6. **Thẻ điều khiển avatar:** chỉ ở đầu câu trả lời, trước chữ được nói. Sáu thẻ cảm xúc (`[happy]`, `[sad]`, `[angry]`, `[surprised]`, `[neutral]`, `[relaxed]`) và năm thẻ hành động (`[wave]`, `[nod]`, `[jump]`, `[come_closer]`, `[step_back]`); không dùng thẻ ở mọi câu, không rải giữa câu, và giữ biểu cảm kín đáo (ưu tiên `[nod]`/`[neutral]`). Kèm bốn ví dụ hội thoại theo phong cách mới ("Bằng 4.", "Tôi đang nghe.").

Câu đáp khi nghe thấy wake word trên giao diện (`wg_wake_word_ack` trong `liva-ui/src/composables/useI18n.ts`) đổi theo cùng phong cách: "Tôi đang nghe." / "I am listening.".

Phần hai nối thêm đoạn "Animation catalog" dặn ưu tiên thẻ số ổn định `[anim:ID]` và chỉ chọn mục có `modelSelectable: true`, rồi nhúng nguyên văn `liva-ui/src/assets/avatar-animations.json` qua `include_str!`. File này đo được 4037 byte, 15 mục, trong đó 4 mục `modelSelectable: false` (id 101, 102, 103, 105: `idle`, `walk`, `run`, `thinking`).

Phía nhận: `liva-native-core/src/tts/avatar_control.rs#AvatarSpeechFilter::push` nuốt tag trước khi vào TTS (tập tag chấp nhận là 11 tên cố định cộng cú pháp `anim:` + tối đa 6 chữ số); `liva-ui/src/utils/avatarControlTags.ts` phân tích cùng tập tag và chỉ phát hoạt ảnh `anim:ID` khi mục đó `modelSelectable`. Hai danh sách tên phải khớp tay (ghi chú trong cả hai file; có test đối chiếu ở `avatar_control.rs`).

Persona dùng ở: fallback khi thiếu tin `system` ở hai đường, checkpoint mới của thoại, `warm_up_prefix` (mục 8), `answer_with_image` (vision). `SYS_TASK_PLANNER` là prompt riêng cho `task_plan_chat`, không thuộc luồng thoại.

Số token của persona: ghi chú trong `liva-native-core/src/llm/engine.rs` nêu **2 239 token** (đo 10/10/2026, gemma-4-E4B) và prompt nền 2 237 token ở lượt đầu. Đây là con số trong comment, **chưa đo lại** sau khi đổi tên Lyra và thêm các câu phong cách ở mục 4 (persona dài thêm vài dòng, nên số token nhiều khả năng tăng nhẹ: cần đo lại bằng log số token prompt trước khi trích con số mới).

## 7. Làm sạch văn bản không tin cậy

`liva-native-core/src/llm/prompt/persona.rs#sanitize_untrusted` thay `<` đầu của từng chuỗi trong `FORBIDDEN_SEQUENCES` (14 chuỗi: dấu lượt Gemma cổ điển và gemma-4, dấu ChatML, các dấu kênh/gọi công cụ, `</tool_result>`, `</user_task_title>`, `</user_task_description>`) bằng `&lt;`. Chỉ thay thế, không xoá, nên không ghép được chuỗi cấm mới từ phần còn lại. `liva-native-core/src/llm/prompt/mod.rs#compile_gemma_prompt` và `#compile_chatml_prompt` áp dụng cho: nội dung user, và tin `system`/`tool` **xuất hiện giữa hội thoại** (bọc `<tool_result>`). Không áp dụng cho: dãy tin `system` đứng đầu (persona, lược đồ công cụ, ký ức) và nội dung assistant. Dưới Gemma, dãy `system` đầu được gộp vào lượt user đầu tiên vì Gemma không có role system. Nơi khác dùng hàm này: `active_recall.rs`, `liva-native-core/src/commands/llm.rs` (tiêu đề/mô tả task), `compact_assembler.rs`.

## 8. KV prefix warm-up và tái sử dụng

- `liva-native-core/src/lib.rs#warm_up_router_prefix` chạy sau mỗi lần nạp/tráo model, giữ khoá engine, gọi `LlamaRouterManager::warm_up_prefix(PERSONA_LIVA)`. Tắt bằng `LIVA_LLM_WARMUP=0`. Hàm dựng prompt thật với một ký tự mốc làm câu user, cắt ngay trước mốc, token hoá giống `generate_completion` (`AddBos::Always`), xoá KV rồi `decode` một batch, ghi `last_tokens`.
- `generate_completion` so `last_tokens` với prompt mới, lấy **tiền tố chung dài nhất**, xoá phần KV lệch, chỉ prefill phần đuôi, và luôn decode lại ít nhất token cuối. Số đo trong comment (10/10/2026, CPU, 4 luồng): lượt nguội với persona 2 239 token mất 101–149 giây, lượt ấm sau đó 2–5 giây. Đây là số đo của người viết code, chưa chạy lại cho tài liệu này.
- `n_batch` được đặt bằng `n_ctx` (`with_n_batch(target_n_ctx)`) để prefill một batch không vượt trần; KV cache dùng kiểu `Q8_0`.
- Hệ quả bố cục (suy luận từ code, chưa đo): phần dùng lại được là tiền tố chung theo token. Persona ổn định nên luôn dùng lại; ký ức nằm ngay sau persona và đổi theo từng câu hỏi, nên phần lịch sử đứng sau nó phải prefill lại mỗi khi ký ức đổi. Với lược đồ công cụ (chỉ đường chat) đứng trước ký ức thì nó vẫn nằm trong phần dùng lại.
- Cảnh báo: checkpoint thoại lưu cả tin `system` đầu tiên và `trim_messages` luôn giữ tin đó, nên hội thoại có checkpoint cũ giữ nguyên **bản persona cũ** (kể cả trước khi đổi tên Lyra) và không khớp tiền tố đã warm-up. Chưa kiểm tra bằng chạy thật.

## 9. Công cụ, phân quyền, huỷ

**Gọi công cụ** (`liva-native-core/src/llm/tool_calling.rs`): `LIVA_TOOL_CALLING` mặc định **tắt** (`enabled`, qua `env_flag(…, false)`) vì thêm một lượt LLM cho mỗi câu chat. **[MỘT PHẦN]**. Khi bật: dựng catalog (`build_catalog`) từ công cụ native của `liva-native-core/src/mcp/server.rs#NativeMcpServer::list_tools` cộng các server MCP ngoài liệt kê trong `LIVA_TOOL_CALLING_SERVERS` (mặc định rỗng, vì liệt kê công cụ ngoài sẽ spawn tiến trình con); xếp hạng bằng embedder lấy `DEFAULT_TOP_K = 11`; LLM chọn công cụ **bằng số** theo hợp đồng hai dòng `TOOL:`/`ARGS:` (không có grammar); `validate_arguments` kiểm tham số; mọi lỗi rơi về `chat_completion`. Catalog native hiện có 11 công cụ (`read_markdown`, `write_markdown`, `search_vault`, `control_smarthome`, `control_volume`, `control_media`, `get_weather`, `cua_inspect_ui`, `cua_execute_som`, `cua_run_profile`, `cua_emergency_halt`), bằng đúng `DEFAULT_TOP_K`; có test cưỡng chế catalog nội bộ không dài hơn top-k.

**Native và ngoài:** native chạy trong tiến trình (`state.mcp_server.call_tool`), ngoài đi qua `liva-native-core/src/mcp/client.rs#McpClientRegistry::new` (client stdio, cấu hình `mcp_config.json`). Chọn tool và được chạy tool là hai việc tách nhau: `ExecPolicy::for_tool` cho `auto`/`ask`/`block`; thứ tự quyết định là cấu hình người dùng, rồi `LIVA_MCP_AUTOEXEC`, rồi mặc định, trong đó chỉ danh sách `NATIVE_AUTOEXEC` (8 công cụ native, không có `write_markdown`) tự chạy, còn lại là `ask`. `execute_call` kiểm lại chính sách ngay trước khi chạy, và `guard_direct_call` bảo vệ hai lệnh IPC gọi công cụ trực tiếp.

**Phân quyền:** `liva-native-core/src/authorization/mod.rs#authorize_command` là allow-list lệnh theo `CommandPrincipal` (widget, dashboard, Telegram, setup…); danh sách cho Telegram là `ping`, `status`, `chat:completion`, nhưng bot không đi qua `authorize_command`: `liva-native-core/src/telegram.rs` gọi thẳng `handle_chat_completion_scoped`, ranh giới thật là `TELEGRAM_ALLOWED_IDS` (rỗng thì từ chối tất cả). `liva-native-core/src/authorization/tool_pruning.rs#DynamicToolPruner::prune_tools` (cắt công cụ theo cấp quyền của chủ thể lượt) **[THIẾU]** trên đường chạy: chỉ `compact_assembler.rs` gọi nó, và bộ này không có call-site (vấn đề 3). Các thành phần còn lại trong `liva-native-core/src/authorization/` (capability, session_mode, taint, kill_switch) không được đọc kỹ cho bản nháp này, chưa xác minh trạng thái nối dây.

**Huỷ / barge-in:** hai cơ chế song song. (a) Thoại: `session_id` (epoch) trong `AtomicU64` dùng chung; mọi bước (STT, trước/sau khoá engine, mỗi mẩu token, mỗi mệnh đề TTS, mỗi frame loa) so epoch, và `cancel_active_operations` `abort()` ba tác vụ. `VoiceCoordinator::interrupt` → `on_interrupted` cũng đi qua hàm này. (b) Chat: lệnh `llm:cancel` đặt cờ toàn cục `request_cancel()`; callback sinh kiểm `is_cancel_requested()`. Cờ này là **một cờ toàn cục**, và `GeneratingGuard::enter` gọi `reset_cancel()` khi vào lượt sinh mới, nên một lệnh huỷ đến trước khi lượt bắt đầu sẽ bị xoá (đọc từ code, chưa dựng lại bằng test).

**Đo độ trễ lượt thoại (VC-4a):** `liva-native-core/src/webrtc/pipeline.rs#TurnMilestone::fire` phát đúng một lần mỗi mốc dưới dạng sự kiện `tracing`: `vad_end`, `stt_done`, `first_token`, `first_speaker_frame`. Bộ gom p50/p95 là `scripts/voice-turn-latency.mjs` (theo comment trong code; không mở script này ở bản nháp).

## 10. Hạn chế đã biết

Bằng chứng chi tiết và đề xuất sửa cho từng mục nằm ở [Đề xuất cho harness LLM và system prompt](../04-ke-hoach/02-de-xuat-harness-va-prompt.md); ở đây chỉ ghi hiện trạng. Các chỗ "vấn đề N" trong tài liệu này trỏ tới danh sách dưới đây.

1. **Hai hệ thẻ avatar song song.** Persona liệt kê 11 thẻ tên và đồng thời nhúng nguyên văn `avatar-animations.json` (15 mục, trong đó 4 mục `modelSelectable: false` vẫn tốn token); phía nhận chấp nhận cả hai cú pháp (mục 6).
2. **Chat gõ chữ luôn chèn lược đồ công cụ native** (`p1_active_tool_schemas`) kể cả khi `LIVA_TOOL_CALLING` tắt; cùng hàm phục vụ Telegram và API OpenAI nên hai đường đó cũng nhận lược đồ (mục 5, mục 9).
3. **`CompactPromptAssembler` là code mồ côi** **[THIẾU]**: không có call-site runtime; con số "TTFT < 45ms" trong comment đầu file không có số đo.
4. **`n_ctx` mặc định 4096 chật**: persona chiếm khoảng hai phần ba ngân sách 3583 token (số trong comment, chưa đo lại), và lát bị cắt không được log nên việc mất lịch sử là im lặng (mục 5).
5. Cờ huỷ toàn cục bị `reset_cancel` khi vào lượt sinh mới (mục 9); checkpoint thoại giữ bản persona cũ (mục 8).
6. **Đường chat gõ chữ phân loại độ khó mà không dùng embedder**: `liva-native-core/src/lib.rs#handle_chat_completion_scoped` gọi `phan_loai_do_kho`, còn đường thoại gọi `phan_loai_do_kho_with_embedder`.
7. **Không có bộ định tuyến lát prompt theo lượt** **[THIẾU]**: mọi lát được nạp rồi để `ContextTokenBudget` cắt. Thiết kế đề xuất ở mục 2 của tài liệu đề xuất.
8. **Ký ức đứng trước lịch sử nên lịch sử khó dùng lại KV-cache.** Đường thoại chèn tin ký ức ngay sau persona (`liva-native-core/src/agent/graph/pipeline.rs:429-437`); đường chat đặt lát `p3_recalled_facts` số thứ tự 2, lịch sử bắt đầu từ 11 (`liva-native-core/src/lib.rs#handle_chat_completion_scoped`). Engine chỉ dùng lại tiền tố token chung dài nhất (mục 8), nên lượt nào có ký ức khác lượt trước thì toàn bộ lịch sử phía sau phải prefill lại. Không chuyển được ký ức xuống cuối dưới dạng tin `system`: dưới Gemma, tin `system` giữa hội thoại được dựng thành `<tool_result>` (`liva-native-core/src/llm/prompt/mod.rs#compile_gemma_prompt`). Suy từ code, chưa đo số token prefill lại.
9. **Bộ chọn tool đè tiền tố đã warm-up.** Khi bật `LIVA_TOOL_CALLING`, `liva-native-core/src/llm/tool_calling.rs#select_tool` gọi `generate_completion` với prompt của `liva-native-core/src/llm/tool_calling.rs#compile_selection_prompt`, mở đầu bằng lời dặn chọn công cụ chứ không phải persona; tiền tố chung với prompt chat chỉ còn dấu mở lượt, nên lượt chat ngay sau phải prefill lại persona. Lần sinh này cũng không có grammar (`liva-native-core/src/llm/sampler.rs#create_sampler` chỉ dựng chuỗi top-k/top-p/min-p/temp), dù crate `llama-cpp-2` 0.1.156 trong `Cargo.lock` có `LlamaSampler::grammar` và `json_schema_to_grammar`. Suy từ code, chưa đo.
10. **Trần token sinh và dời KV cache — đã khắc phục ở N14 (`3e4a3ba1`), còn vài chỗ hở.** Đã làm: vòng sinh của `liva-native-core/src/llm/engine.rs#LlamaRouterManager::generate_completion` có thêm một lối dừng, trần `liva-native-core/src/llm/engine.rs#max_new_tokens` = nhỏ nhất của `n_ctx − prompt − 1`, `LIVA_LLM_MAX_TOKENS` (nếu đặt) và `max_tokens` của request (tối thiểu 1); dừng vì trần thì `StopReason::MaxTokens`. API OpenAI đọc `max_completion_tokens` rồi `max_tokens` (`liva-native-core/src/openai_api.rs#doc_tran_token`) và trả `finish_reason: "length"` (chuỗi và SSE). Với model không cho dời KV (RoPE không phải `Norm`/`NeoX`, như `IMROPE` của Qwen3-VL), cờ `can_shift_kv` tắt và `liva-native-core/src/llm/engine.rs#prune_kv_cache` bỏ qua việc cắt thay vì gọi `kv_cache_seq_add` (nguyên nhân `GGML_ABORT` đọc từ llama.cpp ngày 30/11/2026). Vị trí giữ lại không nhỏ hơn số token đã warm-up (`liva-native-core/src/llm/engine.rs#prune_keep_position`), nên khối bị bỏ không còn cắt vào persona đã prefill. Chưa làm / chưa chắc: (a) trần của request chỉ do API OpenAI đặt; chat gõ chữ, Telegram và đường thoại chỉ có `LIVA_LLM_MAX_TOKENS` và phần ngữ cảnh còn lại, mặc định không đặt biến nghĩa là không có trần riêng; (b) `max_tokens` của request không áp cho đường thị giác (vẫn cắt cố định 512 token); (c) các hàm thuần có test, nhưng chưa dựng lại bằng một lượt sinh dài thật trên Qwen3-VL để xác nhận hết `GGML_ABORT`; (d) bỏ qua việc cắt thì không có cách nào lấy lại chỗ trống trong KV cache cho model loại này, nên chỉ trần `n_ctx − prompt − 1` giữ cho lượt không tràn.
11. **Lý do kết thúc lượt — [MỘT PHẦN]: đường thoại đã xong ở N13a/N13b (`4f914ff8`, `b27d1198`), các đường khác chưa.** Đã làm: bảng `turn_ledger` (migration 13) mở một dòng lúc nút `chat_completion` của đường thoại bắt đầu và đóng ở mọi lối ra với `outcome` là `completed`, `aborted` (phiên đổi, ngắt lời, huỷ) hoặc `error` kèm `err_kind` (`liva-native-core/src/agent/graph/turn_record.rs#map_turn_result`); lượt còn mở khi tiến trình chết được `liva-native-core/src/db/turn_ledger.rs#repair_open_turns` đóng thành `interrupted` lúc khởi động (giả định một tiến trình chủ trên một file DB). Chưa làm: đường chat gõ chữ, Telegram và API OpenAI không ghi `turn_ledger`; ở đó lượt bị huỷ vẫn trả `Err` và bỏ phần đã sinh, telemetry `outcome` chỉ là `"ok"`/`"err"` (`liva-native-core/src/db.rs#record_turn_telemetry`), và lượt chết giữa chừng không có dấu vết. Trên đường thoại, các cột `reused_prefix_tokens`, `dropped_slices`, `partial_reply` luôn trống, `outcome = 'max_tokens'` chưa được ánh xạ, và `turn_telemetry` không đổi (lượt bị ngắt lời vẫn ghi `"err"` ở đó).

12. **Tráo model hỏng thì không còn model nào.** `liva-native-core/src/llm/engine.rs#LlamaRouterManager::swap_model_blocking` gán `engine = None` trước khi nạp model mới; nạp expert lỗi thì engine trống, và `liva-native-core/src/llm/engine.rs#LlamaRouterManager::maybe_auto_swap_blocking` được gọi với `let _ =` trong `liva-native-core/src/lib.rs#handle_chat_completion_scoped`, nên lượt đó và các lượt sau báo "No model loaded" mà không nạp lại router. Tráo xong cũng không warm-up lại persona, nên cả chiều router → expert lẫn chiều về đều trả trọn prefill nguội.
13. **Prefill là một lần `decode` duy nhất**, không kiểm cờ huỷ giữa chừng: lượt nguội (101–149 s theo comment) không huỷ được. Crate không mở callback huỷ của llama.cpp ra ngoài.
14. **Lịch sử bị cắt từng mẩu một — [MỘT PHẦN]: `trim_messages` đã cắt theo bậc ở N17 (`fd23ca0c`), cắt theo ngân sách token chưa.** Đã làm: `liva-native-core/src/agent/state.rs#trim_messages` khi số tin vượt trần (`LIVA_MAX_HISTORY_MESSAGES`, mặc định 20) cắt xuống mốc thấp `cap / 2` chứ không xuống đúng trần, rồi bỏ tiếp tới tin `user` đầu tiên để phần thân bắt đầu ở ranh giới lượt (không còn `user` thì giữ nguyên phần đã cắt). Giữa hai lần cắt, đầu lịch sử đứng yên nên tiền tố token chung giữ được. `cap / 2` là lựa chọn ban đầu, chưa đo; test chỉ chứng minh số lần đổi tin đầu ít hơn hành vi cũ, chưa đo số token prefill tiết kiệm. Chưa làm: `liva-native-core/src/llm/prompt/dynamic_prompt.rs#DynamicPromptAssembler::compile_exact_budgeted_prompt` vẫn bỏ từng lát cũ nhất khi vượt ngân sách token, nên lần cắt theo token vẫn làm đổi tiền tố.

Các mục 10, 11 và 14 đã được khắc phục một phần hoặc gần hết (ghi trong từng mục). Thiết kế khắc phục các mục 5 và 8–14, đối chiếu với DeepSeek Harness, ở mục 3 của [tài liệu đề xuất](../04-ke-hoach/02-de-xuat-harness-va-prompt.md).

## Liên quan

- [Mô hình actor và vòng một lượt hội thoại](./02-nguyen-ly-cognitive-actor.md)
- [Bộ nhớ đa tầng](./03-kien-truc-bo-nho-da-tang.md)
- [Giao thức IPC Tauri](./04-giao-thuc-ipc-tauri-v2.md)
- [Crate liva-native-core](../02-thanh-phan/01-liva-native-core.md)
- [Crate liva-llm](../02-thanh-phan/03-liva-llm.md)
- [Mô hình AI và tài nguyên](../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md)
- [Đề xuất cho harness LLM và system prompt](../04-ke-hoach/02-de-xuat-harness-va-prompt.md) — vấn đề kèm cách sửa, thiết kế định tuyến lát prompt
- [Cấu hình và biến môi trường](../03-phat-trien-van-hanh/01-cau-hinh-va-bien-moi-truong.md)
