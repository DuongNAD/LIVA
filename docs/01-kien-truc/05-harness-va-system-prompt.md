---
title: "Harness LLM và system prompt của trợ lý"
updated: 2026-11-30
commit: 158545ea
status: living
covers:
  - liva-native-core/src/llm/prompt/persona.rs
  - liva-native-core/src/llm/prompt/dynamic_prompt.rs
  - liva-native-core/src/llm/prompt/mod.rs
  - liva-native-core/src/agent/graph/intent.rs
  - liva-native-core/src/agent/graph/complexity.rs
  - liva-native-core/src/agent/graph/memory_scope.rs
  - liva-native-core/src/llm/tool_calling.rs
  - liva-native-core/src/tts/avatar_control.rs
---

# Harness LLM và system prompt của trợ lý

Tài liệu mô tả "harness" — phần mã bao quanh model để chạy trọn một lượt hội thoại (nhận đầu vào, định tuyến, truy hồi ký ức, dựng prompt, sinh, chạy công cụ, phát tiếng) — và system prompt (persona) của trợ lý. Viết từ code ở `0f369d95` và đối chiếu lại tới `158545ea` (30/11/2026; các thay đổi N10a–N10d, N11, N12, N13c, N13e, N16, N18, N19, N23, N23b, N24, N27 và C1 đã vào code và được ghi ở từng mục). Commit `0f369d95` đưa vào hai thay đổi đi kèm tài liệu này: tên hiển thị trong persona là **Lyra** (hằng vẫn tên `PERSONA_LIVA`, tên nội bộ vẫn là "liva"), và phong cách nói gọn, ít cảm xúc chốt ngày 28/11/2026 (mục 6). `covers` chỉ liệt kê các file mà tài liệu này là nguồn chính; những file lớn đổi thường xuyên như `lib.rs`, `boot.rs`, `liva-native-core/src/llm/engine.rs`, `liva-native-core/src/agent/graph/pipeline.rs` được trích dẫn theo ký hiệu nhưng không đưa vào `covers`, để tài liệu không bị báo lỗi thời mỗi lần chúng đổi. Actor và hàng đợi ưu tiên đã có tài liệu riêng nên không lặp lại ở đây: xem [Mô hình actor](./02-nguyen-ly-cognitive-actor.md) và [Crate liva-llm](../02-thanh-phan/03-liva-llm.md).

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
7. Sau khi sinh xong: ghi telemetry (`TurnTelemetryRecord`, `entry_path = "graph"`), `persist_turn_scoped`, thêm tin assistant, `trim_history` lần nữa (để checkpoint không phình). Lượt bị huỷ thì nút trả `Err`; từ N23 (`7532132d`) đồ thị có móc phục hồi (`liva-native-core/src/agent/graph.rs#StateGraph::set_error_recovery`, `liva-native-core/src/agent/graph/heard_reply.rs#interrupted_turn_recovery`): nếu `SpokenTracker` ghi nhận người dùng đã nghe k ≥ 1 mệnh đề thì checkpoint có thêm tin assistant gồm đúng k mệnh đề (cờ `interrupted_turn` lưu ở `context`, không nằm trong nội dung tin), k = 0 thì không thêm gì. Điều kiện "đã nghe" xem hạn chế 17.

Đường chat gõ chữ (`liva-native-core/src/lib.rs#handle_chat_completion_scoped`): đọc `messages`, dựng lát prompt (mục 5), thử Active Recall (`LIVA_ENABLE_ACTIVE_RECALL=1` mới chạy; trả lời thẳng không tốn token, không mở lượt trong sổ), rồi mở một dòng `turn_ledger` (`liva-native-core/src/agent/graph/turn_record.rs#ChatTurnGuard::open`), cấp vé huỷ theo lượt (`liva-native-core/src/llm/engine.rs#issue_turn_ticket`) trước khi chờ khoá engine, khoá engine, sinh với `generate_budgeted_completion_from_slices_dual_channel`, ghi telemetry với `entry_path` do người gọi truyền vào (`chat`, `telegram` hoặc `openai`, các hằng `CHAT_ENTRY_PATH`, `TELEGRAM_ENTRY_PATH`, `OPENAI_ENTRY_PATH` trong `liva-native-core/src/agent/graph/turn_record.rs`), `persist_turn_scoped`. Không có `route_intent`, không chạy công cụ, không có checkpoint: lịch sử do client gửi lên.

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

`liva-native-core/src/agent/graph/memory_scope.rs#recall_context_scoped`: bỏ qua nếu câu rỗng hoặc chưa có model embedding (`state.embedder`); khi đó trả `None` và lượt chạy như chưa có RAG. Còn lại: `embed_query` → `db::search_hybrid_vectors` với `top_k` = `LIVA_RAG_TOP_K` (mặc định 3, hợp lệ 1–20), lọc theo `ConversationMemoryScope::recall_filter` (owner `local`, category là conversation) → cộng thêm tri thức đồ thị từ `CsrGraph` (PageRank cá nhân hoá, tối đa 3 nút) → nối thành một chuỗi. Các ký ức được gia cố (`reinforce_memories`) mỗi lần được truy hồi. Chuỗi được bọc bởi `memory_system_message` rồi bởi thẻ `<recalled_memory>…</recalled_memory>` và, từ N10b/N10d/N10c, đưa vào **tin `user` mới nhất, sau câu của người dùng** (không còn là tin `system`): `liva-native-core/src/llm/prompt/chat_prompt.rs#user_turn_with_memory` dựng nội dung "câu gốc, hai dòng trống, khối ký ức".

- Đường thoại: `liva-native-core/src/llm/prompt/chat_prompt.rs#inject_memory_into_latest_user` gắn khối vào bản sao tin dùng để dựng prompt (`liva-native-core/src/agent/graph/pipeline.rs`, nút `chat_completion`); checkpoint, lịch sử và lưu lượt vào bộ nhớ dùng câu gốc.
- Đường chat gõ chữ: `liva-native-core/src/llm/prompt/chat_prompt.rs#build_chat_prompt_slices` gắn khối vào lượt người dùng cuối (lát P0 bắt buộc); không còn lát `p3_recalled_facts` (mục 5).
- Khối bị cắt ở `MAX_RECALLED_MEMORY_CHARS` = 1 500 **ký tự** (đúng ranh giới UTF-8; chưa đo, comment của hằng ghi rõ), thẻ mở/đóng trong nội dung ký ức bị vô hiệu bằng `&lt;` (không phân biệt hoa thường).

Trạng thái: **[MỘT PHẦN]** — phụ thuộc file embedding `models/embedding/{model.onnx,tokenizer.json}` (xem [bộ nhớ đa tầng](./03-kien-truc-bo-nho-da-tang.md)). Vì ký ức nay nằm trong nội dung `user`, nó đi qua `sanitize_untrusted` như mọi nội dung `user` khi dựng prompt (mục 7); test `liva-native-core/tests/chat_prompt_prefix_tests.rs#ky_uc_chua_the_dong_va_dau_luot_khong_thoat_khoi` cho ký ức chứa thẻ đóng và dấu lượt Gemma, prompt dựng ra vẫn chỉ có đúng một khối và một lượt `user`.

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
| `p1_active_tool_schemas` | P1 | 1 | lược đồ gọn của công cụ native; **chỉ có khi `LIVA_TOOL_CALLING` bật** (từ N10b, `607aee20`; vấn đề 2) |
| `turn_N` (lịch sử) | P4 | từ 11 | nhóm theo lượt; giữ câu gốc của người dùng |
| lượt user mới nhất | P0, bắt buộc | cuối | câu của người dùng, rồi khối ký ức nếu có (mục 4) |

Không còn lát `p3_recalled_facts` (N10b/N10d): ký ức nằm trong lượt người dùng cuối nên cùng bắt buộc, không bị cắt theo ưu tiên mà bị chặn bằng trần 1 500 ký tự (mục 4). Thứ tự cắt thực tế: lịch sử cũ nhất → lịch sử mới hơn → lược đồ công cụ (khi bật). Đường thoại không dựng lát riêng: `generate_budgeted_completion` gọi `select_chat_messages`, trong đó **mọi tin `system` đều là P0 bắt buộc** và tin `user` cuối cũng bắt buộc — nên ký ức truy hồi trên đường thoại không bao giờ bị cắt, chỉ lịch sử bị cắt. Hai đường nay cùng đặt ký ức vào lượt người dùng cuối; khác biệt còn lại là cách dựng (lát so với bản sao tin, mục 10 điểm 8).

`PromptBudget` và `assemble_prompt` (cùng file) không có call-site ngoài file; ngân sách nhìn thấy trong runtime chỉ là `ContextTokenBudget`. **[THIẾU]** (code mồ côi, theo định nghĩa ở `docs/README.md` §4.2).

Lát bị cắt **không được ghi log**: `BudgetedPrompt::dropped_slice_ids` được điền nhưng không nơi nào ngoài `dynamic_prompt.rs` đọc nó (tìm bằng grep), và engine chỉ lấy `compiled.prompt`. Xem vấn đề 4.

## 6. Cấu trúc persona

`liva-native-core/src/llm/prompt/persona.rs#PERSONA_LIVA` là một chuỗi hằng duy nhất (từ N19, `875a706f`, không còn `concat!` và không còn `include_str!`). Theo thứ tự, nó dặn:

1. Vai trò: trợ lý giọng nói cá nhân chạy cục bộ trên PC người dùng, tên hiển thị Lyra, "calm, precise".
2. **Chính sách ngôn ngữ:** ưu tiên tiếng Việt; trả lời theo ngôn ngữ người dùng đang nói; lẫn lộn hoặc không rõ thì mặc định tiếng Việt.
3. **Hình thức nói:** câu trả lời được TTS đọc to, nên chỉ câu hội thoại thuần, không markdown, gạch đầu dòng, emoji, khối mã, không đọc URL hay đường dẫn.
4. **Phong cách Lyra** (chốt 28/11/2026, cảm hứng từ một trợ lý AI điềm tĩnh kiểu Jarvis, nhưng không nhái giọng hay câu thoại của ai): nói câu trả lời trước, thường một đến hai câu ngắn; không rào đón, không chuyện phiếm trừ khi người dùng mở lời, không dấu chấm than, không xin lỗi lặp lại; cảm xúc thấp và đều. Trong tiếng Việt tự xưng **"tôi"** và **không xưng hô** với người dùng (không "anh", "chị", "bạn", "ngài", "sir"). Xác nhận yêu cầu bằng vài chữ ("Đã rõ.", "Tôi đang nghe."). Khi có lỗi hoặc không giúp được thì nói cái gì hỏng và bước tiếp theo trong một câu. Test `persona_giu_phong_cach_gon_tu_xung_toi_khong_xung_ho` khoá các quy tắc này.
5. **Trung thực về công cụ:** không giả vờ tự thực hiện thao tác thiết bị; hệ thống chạy công cụ và đưa kết quả trong thẻ `<tool_result>`; có `<tool_result>` thì báo kết quả ngắn gọn; không biết thì nói thật.
6. **Thẻ điều khiển avatar:** chỉ ở đầu câu trả lời, trước chữ được nói. Sáu thẻ cảm xúc (`[happy]`, `[sad]`, `[angry]`, `[surprised]`, `[neutral]`, `[relaxed]`) và năm thẻ hành động (`[wave]`, `[nod]`, `[jump]`, `[come_closer]`, `[step_back]`); không dùng thẻ ở mọi câu, không rải giữa câu, và giữ biểu cảm kín đáo (ưu tiên `[nod]`/`[neutral]`). Kèm bốn ví dụ hội thoại theo phong cách mới ("Bằng 4.", "Tôi đang nghe.").

Câu đáp khi nghe thấy wake word trên giao diện (`wg_wake_word_ack` trong `liva-ui/src/composables/useI18n.ts`) đổi theo cùng phong cách: "Tôi đang nghe." / "I am listening.".

**Catalog avatar đã bỏ khỏi persona (N19, `875a706f`).** Trước đó persona nối thêm đoạn "Animation catalog" và nhúng nguyên văn `liva-ui/src/assets/avatar-animations.json` (4037 byte, 15 mục). Nay persona không còn nhắc `[anim:` hay "animation catalog"; test `liva-native-core/src/llm/prompt/persona.rs#persona_khong_nhung_catalog_animation_va_khong_nhac_anim_id` khoá điều đó. Kích thước hiện tại là **2275 byte** (`PERSONA_LIVA.len()`); `liva-native-core/tests/adversarial_debt_challenge_tests.rs#test_persona_size_ceiling` đặt trần bằng 2275 cộng 10% làm tròn lên, để persona không phình lại mà không có lý do ghi trong commit.

Phía nhận: `liva-native-core/src/tts/avatar_control.rs#AvatarSpeechFilter::push` nuốt tag trước khi vào TTS (tập tag chấp nhận là 11 tên cố định cộng cú pháp `anim:` + tối đa 6 chữ số); `liva-ui/src/utils/avatarControlTags.ts` phân tích cùng tập tag và chỉ phát hoạt ảnh `anim:ID` khi mục đó `modelSelectable`. Cú pháp `anim:ID` còn lại chỉ ở phía nhận (model không còn được dặn dùng nó). Hai danh sách tên phải khớp tay (ghi chú trong cả hai file; có test đối chiếu ở `avatar_control.rs`).

Persona dùng ở: fallback khi thiếu tin `system` ở hai đường, checkpoint mới của thoại, `warm_up_prefix` (mục 8), `answer_with_image` (vision). `SYS_TASK_PLANNER` là prompt riêng cho `task_plan_chat`, không thuộc luồng thoại.

Số token của persona: ghi chú trong `liva-native-core/src/llm/engine.rs` nêu **2 239 token** (đo 10/10/2026, gemma-4-E4B) và prompt nền 2 237 token ở lượt đầu. Đó là số đo của persona **trước** khi đổi tên Lyra, thêm các câu phong cách ở mục 4 và bỏ catalog avatar (N19). **Đo lại ngày 30/11/2026** bằng `node scripts/e2e-gateway-ci.mjs` (bản debug trên macOS, model gemma-4-E4B-it-qat-UD-Q4_K_XL, cùng một câu hỏi của bộ kiểm): `prompt_tokens` = **2 829** ở commit `76321872` (ngay trước N19) và **1 198** ở `05257689` (sau N19), tức bớt 1 631 token (khoảng 58 %). Giữa hai commit chỉ N19 đổi nội dung prompt. Đây là token của **cả prompt** đường `chat:completion` (persona, các lát khác và câu hỏi), không phải của riêng persona; số token của riêng persona vẫn chưa tách đo.

## 7. Làm sạch văn bản không tin cậy

`liva-native-core/src/llm/prompt/persona.rs#sanitize_untrusted` thay `<` đầu của từng chuỗi trong `FORBIDDEN_SEQUENCES` (14 chuỗi: dấu lượt Gemma cổ điển và gemma-4, dấu ChatML, các dấu kênh/gọi công cụ, `</tool_result>`, `</user_task_title>`, `</user_task_description>`) bằng `&lt;`. Chỉ thay thế, không xoá, nên không ghép được chuỗi cấm mới từ phần còn lại. `liva-native-core/src/llm/prompt/mod.rs#compile_gemma_prompt` và `#compile_chatml_prompt` áp dụng cho: nội dung user, và tin `system`/`tool` **xuất hiện giữa hội thoại** (bọc `<tool_result>`). Không áp dụng cho: dãy tin `system` đứng đầu (persona, lược đồ công cụ, ký ức) và nội dung assistant. Dưới Gemma, dãy `system` đầu được gộp vào lượt user đầu tiên vì Gemma không có role system. Nơi khác dùng hàm này: `active_recall.rs`, `liva-native-core/src/commands/llm.rs` (tiêu đề/mô tả task).

## 8. KV prefix warm-up và tái sử dụng

- `liva-native-core/src/lib.rs#warm_up_router_prefix` chạy sau mỗi lần nạp/tráo model, giữ khoá engine, gọi `LlamaRouterManager::warm_up_prefix(PERSONA_LIVA)`. Tắt bằng `LIVA_LLM_WARMUP=0`. Hàm dựng prompt thật với một ký tự mốc làm câu user, cắt ngay trước mốc, token hoá giống `generate_completion` (`AddBos::Always`), xoá KV rồi `decode` một batch, ghi `last_tokens`. **File KV trên đĩa (N16, `16719925`):** trước khi prefill, `warm_up_prefix` tìm file `data/kv_cache/<khoá>.kvseq`; khoá là băm blake3 của đường dẫn, kích thước và mtime của file model, mã băm dãy token persona, kiểu KV (`Q8_0`), `n_ctx` và phiên bản crate (struct `KvCacheKey` trong `liva-native-core/src/llm/kv_cache_file.rs`). Có file thì nạp bằng `state_seq_load_file`; dãy token trong file không trùng đúng tiền tố persona vừa token hoá, hoặc nạp lỗi, thì xoá file và warm-up như thường (`liva-native-core/src/llm/kv_cache_file.rs#decide_loaded`). Không có file thì warm-up xong rồi lưu (ghi file tạm rồi đổi tên). Tên file chỉ dựng từ thư mục dữ liệu của lõi cộng khoá đã lọc về ký tự chữ-số (test `liva-native-core/tests/kv_cache_file_tests.rs#hostile_keys_stay_inside_dir`), không lệnh IPC nào nhận tên file. Tắt bằng `LIVA_KV_CACHE_FILE=0`. `warm_up_router_prefix` chỉ chạy sau khi nạp router và sau khi đổi số lớp GPU, **không** chạy sau tráo model (hạn chế 12), nên file KV chưa được nạp lại sau tráo dù tên commit nhắc tới. Số đo hai lần khởi động liền ở cuối mục này.
- **Chụp KV vào RAM quanh lời gọi phụ (N27e, `bfad2ad0`):** `liva-native-core/src/llm/engine.rs#LlamaRouterManager::with_kv_snapshot` chụp KV chuỗi 0 (`state_seq_get`), chạy lời gọi phụ rồi khôi phục KV, `last_tokens` và `warm_up_token_count`, kể cả khi lời gọi lỗi hoặc panic; lỗi khôi phục thì xoá KV và lượt sau prefill lại. Đã nối vào lời gọi sửa code của tiến hoá (`liva-native-core/src/evolution/mod.rs`) và hai nhánh ảnh (ảnh đã mã hoá và ảnh RGB) của `liva-native-core/src/commands/vision.rs`. Tắt bằng `LIVA_KV_SNAPSHOT=0`. Test dùng context giả (`liva-native-core/tests/kv_snapshot_tests.rs`); chưa chạy một lượt chat thật sau lời gọi phụ. Công cụ đo `liva-native-core/src/bin/kv_snapshot_probe.rs` (N27a–N27d) và số đo ở cuối mục này.
- `generate_completion` so `last_tokens` với prompt mới, lấy **tiền tố chung dài nhất**, xoá phần KV lệch, chỉ prefill phần đuôi, và luôn decode lại ít nhất token cuối (`liva-native-core/src/llm/engine.rs#reusable_prefix_len` kẹp phần dùng lại ở `độ dài prompt − 1`). Phần đuôi được prefill theo khúc (`liva-native-core/src/llm/engine.rs#prefill_tail`, cỡ khúc là `n_ubatch` thực của context, xem mục 10 điểm 13; `warm_up_prefix` cũng đi qua hàm này). **Số đo theo lượt (N10a, `63ff5a79`):** `liva-native-core/src/llm/engine.rs#CompletionOutput` có `reused_prefix_tokens` và `prefill_ms` (`None` ở đường thị giác, không có bước prefill riêng), và mỗi lượt sinh ghi một dòng `tracing::info!` với thông điệp `llm turn` kèm `prompt_tokens`, `reused_prefix_tokens`, `prefill_tokens`, `prefill_ms`, `completion_tokens`, `stop_reason` (`liva-native-core/src/llm/engine.rs#log_llm_turn`). Dòng này **chưa có `n_ctx`** và chưa nói lát nào bị cắt (mục 5). Số đo trong comment (10/10/2026, CPU, 4 luồng): lượt nguội với persona 2 239 token mất 101–149 giây, lượt ấm sau đó 2–5 giây. Đây là số đo của người viết code, chưa chạy lại cho tài liệu này.
- `n_batch` được đặt bằng `n_ctx` (`with_n_batch(target_n_ctx)`) để prefill một batch không vượt trần; KV cache dùng kiểu `Q8_0`.
- Hệ quả bố cục: phần dùng lại được là tiền tố chung theo token. Persona ổn định nên luôn dùng lại. Trước N10b/N10d ký ức nằm ngay sau persona và đổi theo từng câu hỏi, nên phần lịch sử đứng sau nó phải prefill lại mỗi khi ký ức đổi (số đo cơ sở ở `ccd4df02` bên dưới). Từ N10b ký ức vào lượt người dùng cuối nhưng đặt **trước** câu; vì lượt sau dựng lại tin đó bằng câu gốc nên nội dung tin lệch ngay đầu và lịch sử vẫn không dùng lại được (số đo sau N10b). N10d đặt khối **sau** câu người dùng nên tiền tố khớp tới hết câu của lượt trước (số đo sau N10d). Chi phí còn lại mỗi lượt: khối ký ức của lượt trước (không còn nằm trong lịch sử), câu trả lời trước, câu mới và khối ký ức mới.
- Cảnh báo: checkpoint thoại lưu cả tin `system` đầu tiên và `trim_messages` luôn giữ tin đó, nên hội thoại có checkpoint cũ giữ nguyên **bản persona cũ** (kể cả trước khi đổi tên Lyra) và không khớp tiền tố đã warm-up. Chưa kiểm tra bằng chạy thật.

**Số đo nhiều lượt với model thật (30/11/2026) — đường cơ sở, trước N10b.** Người điều phối chạy `node scripts/llm-turn-bench.mjs --bin target/debug/liva-native-core --turns 6` ở commit `ccd4df02`, macOS, bản **debug**, model gemma-4-E4B-it-qat-UD-Q4_K_XL đặt trên SSD ngoài, có embedding multilingual-e5-small. Kịch bản A: 6 lượt cùng một hội thoại, mỗi lượt gửi toàn bộ lịch sử cộng câu hỏi mới; kịch bản B: 2 hội thoại mới. Các cột lấy từ dòng log `llm turn` (`prefill` = `prefill_tokens`, `compl` = `completion_tokens`, `wall_ms` là thời gian cả lượt do script đo):

| Lượt | KB | prompt | reused | prefill | prefill_ms | compl | stop | wall_ms |
|---|---|---|---|---|---|---|---|---|
| 1 | A | 1197 | 544 | 653 | 6835 | 6 | EndOfTurn | 11343 |
| 2 | A | 1289 | 1178 | 111 | 1277 | 13 | EndOfTurn | 1695 |
| 3 | A | 1357 | 1241 | 116 | 1338 | 19 | EndOfTurn | 1956 |
| 4 | A | 1430 | 1246 | 184 | 2271 | 10 | EndOfTurn | 2587 |
| 5 | A | 1447 | 1246 | 201 | 2424 | 12 | EndOfTurn | 2820 |
| 6 | A | 1466 | 1271 | 195 | 2388 | 20 | EndOfTurn | 3060 |
| 7 | B | 1324 | 1219 | 105 | 1286 | 19 | EndOfTurn | 1908 |
| 8 | B | 1306 | 1219 | 87 | 1119 | 10 | EndOfTurn | 1441 |

Nhận định, **suy từ bảng trên** (một lần chạy, một máy, bản debug; không phải phép đo lặp, không có khoảng tin cậy):

- Lượt ấm nhanh hơn lượt nguội theo `wall_ms`: lượt 1 (11 343 ms) chia cho lượt 2 và 3 của kịch bản A cho 6,7 và 5,8 lần, chia cho hai lượt của kịch bản B cho 5,9 và 7,9 lần. Chênh lệch thu hẹp ở lượt 4–6 của A (4,4, 4,0 và 3,7 lần) vì phần phải prefill tăng từ 111–116 lên 184–201 token.
- Ở kịch bản A, từ lượt 3 đến lượt 6 phần dùng lại đứng ở 1 241–1 271 token (lượt 4 và 5 cùng đúng 1 246) trong khi prompt dài thêm từ 1 357 lên 1 466. Điều này phù hợp với mô tả của thiết kế A, rằng một lát nằm trước lịch sử đổi theo lượt (mục 10 điểm 8) nên phần đứng sau nó phải prefill lại. Số đo **không cho biết đó là lát nào**; muốn khẳng định phải dựng prompt từng lượt và so từng token, việc chưa làm.
- Lượt 1 chỉ dùng lại 544 token dù engine đã warm-up persona sau khi nạp model (mục 8, điểm đầu). Chưa tách đo nguyên nhân; chưa kiểm số token riêng của persona.
- Hai lượt của kịch bản B (hội thoại mới) vẫn dùng lại 1 219 token, có lẽ do tiền tố chung với lượt trước đó còn trong KV (suy từ số đo, chưa kiểm bằng code); đây không phải số của một lượt nguội thật.
- Lượt đầu là lượt chậm nhất (dù đã dùng lại 544 token): 653 token prefill mất 6 835 ms, khoảng 10,5 ms/token (phép chia, bản debug). Con số 101–149 giây của comment trong `liva-native-core/src/llm/engine.rs` (CPU, 4 luồng, persona 2 239 token, 10/10/2026) không so trực tiếp được: khác phần cứng, bản build và độ dài prompt.

Cũng ngày đó, `node scripts/e2e-gateway-ci.mjs --bin target/debug/liva-native-core` đạt 10/10 với model thật (prompt 1 198 token, 21,4 giây).

**Số đo sau N10b (30/11/2026).** Người điều phối chạy tay ở `607aee20` (nhánh `liva-next`), macOS M5, bản debug, model gemma-4-E4B-it-qat-UD-Q4_K_XL đặt trên SSD (`ai.localModelsDir` trỏ sang SSD, worktree tạm), embedding e5-small, lệnh `node scripts/llm-turn-bench.mjs --bin target/debug/liva-native-core --turns N`; 6 lượt kịch bản A và 2 lượt kịch bản B (cột như bảng trước):

| Lượt | KB | prompt | reused | prefill | prefill_ms | compl | wall_ms |
|---|---|---|---|---|---|---|---|
| 1 | A | 563 | 545 | 18 | 277 | 2 | 6 429 |
| 2 | A | 662 | 564 | 98 | 1 330 | 13 | 1 830 |
| 3 | A | 730 | 569 | 161 | 2 329 | 27 | 4 045 |
| 4 | A | 819 | 605 | 214 | 3 076 | 14 | 3 635 |
| 5 | A | 844 | 653 | 191 | 2 752 | 12 | 3 219 |
| 6 | A | 855 | 683 | 172 | 2 538 | 13 | 3 113 |
| 7 | B | 709 | 545 | 164 | 2 459 | 27 | 3 706 |
| 8 | B | 687 | 592 | 95 | 1 481 | 14 | 1 974 |

Nhận định của người điều phối: prompt lượt 1 từ 1 197 (`ccd4df02`) xuống 563 do bỏ `p1_active_tool_schemas` khi tool-calling tắt. Lịch sử vẫn chưa được dùng lại: `reused` chỉ nhích quanh mức persona, vì khối ký ức đặt trước câu người dùng nên lượt trước được dựng lại bằng câu gốc và lệch ngay đầu nội dung `user` của lượt N; việc này dẫn tới N10d.

**N16 (`16719925`): khởi động hai lần liền, 2 lượt.** Lần 1 (chưa có file KV): lượt 1 wall **4 974 ms** (prefill 227 ms), lượt đầu chờ warm-up chạy nền. Lần 2 (nạp KV từ `data/kv_cache/`): lượt 1 wall **413 ms** (prefill 255 ms). Nhận định (suy từ số đo): wall lượt 1 sau khởi động nhanh khoảng 12 lần (4 974 / 413); giải thích con số "lượt 1 mất 6,4 s dù prefill 0,28 s" ở phép đo trước (lượt đầu chờ warm-up).

**Số đo sau N10d (30/11/2026).** Như trên nhưng ở `488392ea`, và có file KV của N16 từ lần chạy trước:

| Lượt | KB | prompt | reused | prefill | prefill_ms | compl | wall_ms |
|---|---|---|---|---|---|---|---|
| 1 | A | 563 | 545 | 18 | 239 | 2 | 308 |
| 2 | A | 662 | 564 | 98 | 994 | 11 | 1 331 |
| 3 | A | 725 | 583 | 142 | 1 443 | 19 | 2 040 |
| 4 | A | 798 | 615 | 183 | 1 858 | 14 | 2 291 |
| 5 | A | 826 | 650 | 176 | 1 860 | 12 | 2 227 |
| 6 | A | 845 | 680 | 165 | 1 886 | 13 | 2 313 |
| 7 | B | 701 | 545 | 156 | 1 864 | 19 | 2 547 |
| 8 | B | 687 | 545 | 142 | 1 776 | 14 | 2 279 |

Nhận định (suy từ số đo): wall lượt 3–6 giảm 25–50 % so với sau N10b (4 045 / 3 635 / 3 219 / 3 113 → 2 040 / 2 291 / 2 227 / 2 313). `reused(k)` ≈ `prompt(k−1)` trừ khối ký ức của lượt k−1, tức tiền tố khớp tới hết câu người dùng lượt trước; mỗi lượt còn prefill khoảng 140–180 token (khối ký ức cũ + trả lời trước + câu mới + khối ký ức mới). Giảm thêm chỉ được nếu giữ khối ký ức cũ trong lịch sử (đổi lại prompt dài, nhanh hơn) — chưa làm. Cả hai bảng đo ở bản debug; số liệu là một phép đo mỗi bảng, không có khoảng tin cậy.

**e2e trên `4b3a10ed`** (sau N10b, N16, N10d, N24, U7t, N9, N23, N10c, N23b): `node scripts/e2e-gateway-ci.mjs --bin target/debug/liva-native-core` → 10/10 với model thật; `prompt_tokens` = 564 (PR #4 ở `fe1ffd2c`: 1 198; trước N19: 2 829); `health_check` `healthy` ngay (warm-up = nạp file KV của N16). Ở `158545ea` (thêm N13e, N27a–e, N28): cùng lệnh, 10/10 với model thật; bench 4 lượt A cho wall 407 / 1 232 / 2 441 / 2 510 ms, cùng mức sau N10d (không hồi quy).

**N27 bước (0): `kv_snapshot_probe` (`daa08910`).** macOS M5, bản debug, CPU (`n_gpu_layers` 0), gemma-4-E4B, persona 545 token, `--repeat 5` (số đo của người điều phối, một lần chạy):

| Phép đo | min (ms) | p50 (ms) | max (ms) |
|---|---|---|---|
| (a) warm-up lại persona | 5 354,9 | 5 511,3 | 6 861,7 |
| (b) RAM `state_seq_get` + `state_seq_set` | 1,0 | 1,1 | 2,6 |
| (c) file save + load | 4,2 | 5,2 | 5,6 |

Trong (b), get p50 0,6 ms và set p50 0,5 ms; trong (c), save p50 3,7 ms và load p50 1,5 ms. Kích thước chụp RAM 15 898 100 byte; file KV 15 900 284 byte. Kiểm đúng: sau nạp lại (RAM và file), dãy 3 token sinh tham lam trùng tham chiếu `[108, 236840, 43879]`. Nhận định (suy từ số đo): điều kiện (0) của N27 đạt — chụp RAM nhanh hơn warm-up lại khoảng 5 000 lần trên máy này (5 511,3 / 1,1); làm tiếp bước (1).

## 9. Công cụ, phân quyền, huỷ

**Gọi công cụ** (`liva-native-core/src/llm/tool_calling.rs`): `LIVA_TOOL_CALLING` mặc định **tắt** (`enabled`, qua `env_flag(…, false)`) vì thêm một lượt LLM cho mỗi câu chat. **[MỘT PHẦN]**. Khi bật: dựng catalog (`build_catalog`) từ công cụ native của `liva-native-core/src/mcp/server.rs#NativeMcpServer::list_tools` cộng các server MCP ngoài liệt kê trong `LIVA_TOOL_CALLING_SERVERS` (mặc định rỗng, vì liệt kê công cụ ngoài sẽ spawn tiến trình con); xếp hạng bằng embedder lấy `DEFAULT_TOP_K = 11`; LLM chọn công cụ **bằng số** theo hợp đồng hai dòng `TOOL:`/`ARGS:`, và từ N12 (`41b48ca4`) lần sinh bị ràng buộc bằng grammar GBNF dựng ở `liva-native-core/src/llm/tool_calling.rs#build_selection_grammar` (chỉ cho `TOOL: NONE` hoặc một số trong `1..=n` đang có trong prompt, rồi `ARGS:` và một object JSON), qua `liva-native-core/src/llm/engine.rs#LlamaRouterManager::generate_completion_grammar` (greedy, trần `TOOL_SELECTION_MAX_TOKENS` = 256; grammar không dựng được thì cảnh báo và rơi về đường không grammar, nên `parse_selection` vẫn là lớp phòng thủ); prompt chọn công cụ mở đầu bằng đúng `PERSONA_LIVA` (`liva-native-core/src/llm/tool_calling.rs#compile_selection_prompt`) để dùng chung tiền tố đã warm-up, lời dặn chọn công cụ nằm ở tin `user`; `validate_arguments` kiểm tham số; mọi lỗi rơi về `chat_completion`. Catalog native hiện có 11 công cụ (`read_markdown`, `write_markdown`, `search_vault`, `control_smarthome`, `control_volume`, `control_media`, `get_weather`, `cua_inspect_ui`, `cua_execute_som`, `cua_run_profile`, `cua_emergency_halt`), bằng đúng `DEFAULT_TOP_K`; có test cưỡng chế catalog nội bộ không dài hơn top-k.

**Native và ngoài:** native chạy trong tiến trình (`state.mcp_server.call_tool`), ngoài đi qua `liva-native-core/src/mcp/client.rs#McpClientRegistry::new` (client stdio, cấu hình `mcp_config.json`). Chọn tool và được chạy tool là hai việc tách nhau: `ExecPolicy::for_tool` cho `auto`/`ask`/`block`; thứ tự quyết định là cấu hình người dùng, rồi `LIVA_MCP_AUTOEXEC`, rồi mặc định, trong đó chỉ danh sách `NATIVE_AUTOEXEC` (8 công cụ native, không có `write_markdown`) tự chạy, còn lại là `ask`. `execute_call` kiểm lại chính sách ngay trước khi chạy, và `guard_direct_call` bảo vệ hai lệnh IPC gọi công cụ trực tiếp. Từ N13e (`f5a00a85`), mỗi lần chính sách trả `ask` ghi một dòng "hỏi" vào bảng `turn_events` gắn mã lượt, và kết cục (đồng ý, từ chối, hết hạn) ghi một dòng "quyết định" cùng `ask_id`; câu hỏi quá hạn bị đóng thành `expired` khi ghi câu hỏi mới và lúc khởi động (`liva-native-core/src/db/turn_events.rs#expire_open_asks`). Chỉ lưu tên công cụ, không lưu tham số.

**Phân quyền:** `liva-native-core/src/authorization/mod.rs#authorize_command` là allow-list lệnh theo `CommandPrincipal` (widget, dashboard, Telegram, setup…); danh sách cho Telegram là `ping`, `status`, `chat:completion`, nhưng bot không đi qua `authorize_command`: `liva-native-core/src/telegram.rs` gọi thẳng `handle_chat_completion_scoped`, ranh giới thật là `TELEGRAM_ALLOWED_IDS` (rỗng thì từ chối tất cả). `liva-native-core/src/authorization/tool_pruning.rs#DynamicToolPruner::prune_tools` (cắt công cụ theo cấp quyền của chủ thể lượt) **[THIẾU]** trên đường chạy: từ khi `CompactPromptAssembler` bị gỡ ở C1 (`ccd4df02`, vấn đề 3), grep `prune_tools` trong `*.rs` chỉ còn định nghĩa, test trong chính file đó và test tích hợp, không có call-site runtime. Các thành phần còn lại trong `liva-native-core/src/authorization/` (capability, session_mode, taint, kill_switch) không được đọc kỹ cho bản nháp này, chưa xác minh trạng thái nối dây.

**Huỷ / barge-in:** hai cơ chế song song. (a) Thoại: `session_id` (epoch) trong `AtomicU64` dùng chung; mọi bước (STT, trước/sau khoá engine, mỗi mẩu token, mỗi mệnh đề TTS, mỗi frame loa) so epoch, và `cancel_active_operations` `abort()` ba tác vụ. `VoiceCoordinator::interrupt` → `on_interrupted` cũng đi qua hàm này. (b) Chat, từ N11 (`92850962`): **huỷ theo lượt bằng vé**. Mỗi lượt lấy một vé tăng dần ngay khi nhận request (`liva-native-core/src/llm/engine.rs#issue_turn_ticket`, trước khi chờ khoá engine), giao cho luồng chặn bằng `adopt_turn_ticket`; lệnh `llm:cancel` gọi `request_cancel()` huỷ mọi vé đã cấp tới lúc đó, kể cả lượt đang xếp hàng; lượt cấp vé sau lệnh huỷ không bị ảnh hưởng. `is_cancel_requested()` so vé của lượt đang giữ engine (`GeneratingGuard::enter` lấy vé đã giao, hoặc cấp vé mới nếu không có) với mốc huỷ; `reset_cancel` không còn. Lượt bị huỷ ghi `aborted` trong `turn_ledger` (mục 10 điểm 11). Đường thoại không cấp vé trước khi chờ khoá: nó vẫn dựa vào epoch ở (a), còn vé của nó chỉ được cấp khi `GeneratingGuard::enter` chạy (đọc từ code, chưa dựng lại bằng test).

**Đo độ trễ lượt thoại (VC-4a):** `liva-native-core/src/webrtc/pipeline.rs#TurnMilestone::fire` phát đúng một lần mỗi mốc dưới dạng sự kiện `tracing`: `vad_end`, `stt_done`, `first_token`, `first_speaker_frame`. Bộ gom p50/p95 là `scripts/voice-turn-latency.mjs` (theo comment trong code; không mở script này ở bản nháp).

## 10. Hạn chế đã biết

Bằng chứng chi tiết và đề xuất sửa cho từng mục nằm ở [Đề xuất cho harness LLM và system prompt](../04-ke-hoach/02-de-xuat-harness-va-prompt.md); ở đây chỉ ghi hiện trạng. Các chỗ "vấn đề N" trong tài liệu này trỏ tới danh sách dưới đây.

1. **Hai hệ thẻ avatar — đã khắc phục ở N19 (`875a706f`), còn một điểm chưa đo.** Đã làm: persona chỉ liệt kê 11 thẻ tên, không còn nhúng `avatar-animations.json` và không nhắc `[anim:ID]` (mục 6, test `liva-native-core/src/llm/prompt/persona.rs#persona_khong_nhung_catalog_animation_va_khong_nhac_anim_id`); `PERSONA_LIVA.len()` = 2275 byte, có test trần. Phía nhận vẫn chấp nhận cú pháp `anim:ID` (không còn nguồn sinh ra nó từ persona). Đã đo (30/11/2026, mục 6): prompt của bộ kiểm e2e từ 2 829 xuống 1 198 token sau N19. Chưa đo: số token của riêng persona.
2. **Chat gõ chữ chèn lược đồ công cụ native khi `LIVA_TOOL_CALLING` tắt — đã khắc phục ở N10b (`607aee20`).** Từ N10b lát `p1_active_tool_schemas` chỉ được dựng khi tool-calling bật; cùng hàm phục vụ Telegram và API OpenAI nên cả ba đường đều hết nhận lược đồ khi cờ tắt (mục 5, mục 9). Test `liva-native-core/tests/chat_prompt_prefix_tests.rs#khong_co_luoc_do_tool_khi_tat_tool_calling`. Đã đo (30/11/2026, mục 8): prompt lượt 1 của bộ đo từ 1 197 xuống 563 token; prompt của bộ kiểm e2e 564 token. Khi bật tool-calling lược đồ vẫn là lát P1, vẫn chưa đo số token của nó.
3. **`CompactPromptAssembler` là code mồ côi — đã khắc phục ở C1 (`ccd4df02`).** Module `compact_assembler.rs`, phần re-export ở `liva-native-core/src/llm/prompt/mod.rs` và `liva-native-core/src/llm/mod.rs`, test riêng của nó (`liva-native-core/tests/m2_compact_assembler_tests.rs`) và các đoạn test khác chỉ dùng nó đã bị gỡ (11 dòng thêm, 1 477 dòng bớt theo `git show --stat`). Con số "TTFT < 45ms" trong comment đầu file đi theo file. `DynamicToolPruner` và `PromptBudget`/`assemble_prompt` vẫn còn và vẫn không có call-site runtime (mục 5, mục 9).
4. **`n_ctx` mặc định 4096 chật — mức độ cần đo lại.** Trước N19, persona chiếm khoảng hai phần ba ngân sách 3583 token (số 2 239 trong comment, đo 10/10/2026). N19 đã bỏ catalog avatar khỏi persona (còn 2275 byte, mục 6) nên tỉ lệ đó không còn đúng: đo ngày 30/11/2026, cả prompt `chat:completion` của bộ kiểm e2e còn 1 198 token (trước N19 là 2 829, mục 6), tức khoảng 29 % của `n_ctx` 4096 thay vì khoảng 69 %. Lát bị cắt vẫn không được log (`BudgetedPrompt::dropped_slice_ids` không có người đọc, mục 5), nên việc mất lịch sử là im lặng; dòng log `llm turn` (mục 8) có `prompt_tokens` nhưng chưa có `n_ctx` hay lát bị cắt.
5. **Cờ huỷ — [MỘT PHẦN]: đã sửa ở đường chat (N11, `92850962`), checkpoint thoại vẫn giữ persona cũ.** Đã làm: `reset_cancel` không còn; huỷ theo vé của lượt (mục 9) nên lệnh huỷ đến lúc lượt còn chờ khoá engine vẫn trúng lượt đó, và huỷ lúc rảnh không ảnh hưởng lượt sau (test `liva-native-core/src/commands/llm.rs#test_llm_cancel_sets_atomic_flag` đã viết lại theo ngữ nghĩa này). Chưa làm: đường thoại không cấp vé trước khi chờ khoá (mục 9). Còn lại như cũ: checkpoint thoại giữ bản persona cũ (mục 8).
6. **Đường chat gõ chữ phân loại độ khó mà không dùng embedder**: `liva-native-core/src/lib.rs#handle_chat_completion_scoped` gọi `phan_loai_do_kho`, còn đường thoại gọi `phan_loai_do_kho_with_embedder`.
7. **Không có bộ định tuyến lát prompt theo lượt** **[THIẾU]**: mọi lát được nạp rồi để `ContextTokenBudget` cắt. Thiết kế đề xuất ở mục 2 của tài liệu đề xuất.
8. **Ký ức đứng trước lịch sử nên lịch sử khó dùng lại KV-cache — đã khắc phục ở N10b/N10d (đường chat) và N10c (đường thoại), còn log chưa đủ.** Trước đó, đường thoại chèn tin ký ức ngay sau persona và đường chat đặt lát `p3_recalled_facts` trước lịch sử, nên lượt nào có ký ức khác lượt trước thì toàn bộ lịch sử phía sau phải prefill lại. Đã làm: ký ức vào tin `user` mới nhất, **sau** câu người dùng (mục 4); lịch sử, checkpoint và việc lưu lượt dùng câu gốc, nên lượt N+1 bắt đầu bằng toàn bộ persona và lịch sử của lượt N. N10b đặt khối trước câu và chưa đủ (số đo sau N10b ở mục 8: `reused` chỉ nhích quanh mức persona); N10d đặt khối sau câu (`488392ea`) và số đo sau N10d cho `reused(k)` ≈ `prompt(k−1)` trừ khối ký ức của lượt k−1. Đường thoại (`liva-native-core/src/agent/graph/pipeline.rs`, nút `chat_completion`, N10c `ccb523e7`) chỉ có test dựng prompt (`liva-native-core/tests/voice_prompt_prefix_tests.rs`), chưa có số đo riêng trên máy có model. Test dựng prompt hai lượt liên tiếp: `liva-native-core/tests/chat_prompt_prefix_tests.rs#luot_n_cong_1_giu_tien_to_du_khac_ky_uc` và `liva-native-core/tests/voice_prompt_prefix_tests.rs#luot_n_cong_1_thoai_giu_tien_to_du_khac_ky_uc`. Chưa làm: log `llm turn` chưa có `n_ctx` và `dropped_slice_ids` (điểm 4); mỗi lượt vẫn prefill lại khối ký ức cũ không còn trong lịch sử cộng khối mới; trần 1 500 ký tự của khối chưa đo.
9. **Bộ chọn tool — đã khắc phục ở N12 (`41b48ca4`), chưa đo trên model thật.** Đã làm: `liva-native-core/src/llm/tool_calling.rs#compile_selection_prompt` mở đầu bằng đúng `PERSONA_LIVA` (tin `system`) nên dùng chung tiền tố đã warm-up (test `liva-native-core/src/llm/tool_calling.rs#prompt_chon_tool_bat_dau_bang_persona`: tiền tố trước dấu mở lượt giống hệt prompt chat có cùng persona); lần sinh dùng grammar GBNF (`liva-native-core/src/llm/tool_calling.rs#build_selection_grammar`, `liva-native-core/src/llm/sampler.rs#create_grammar_sampler`, test dựng grammar cho 1, 3, 11 công cụ). Chưa làm: `liva-native-core/src/bin/tool_calling_probe.rs` trên máy có model để so tỷ lệ `Unreadable` trước/sau chưa chạy; chưa đo số token dùng lại ở lượt chat sau bước chọn công cụ. Phần "lời gọi phụ không đè KV" của hai đường còn lại (tiến hoá, thị giác) chưa đổi (điểm 13). Chỉ ảnh hưởng khi bật `LIVA_TOOL_CALLING`.
10. **Trần token sinh và dời KV cache — đã khắc phục ở N14 (`3e4a3ba1`), còn vài chỗ hở.** Đã làm: vòng sinh của `liva-native-core/src/llm/engine.rs#LlamaRouterManager::generate_completion` có thêm một lối dừng, trần `liva-native-core/src/llm/engine.rs#max_new_tokens` = nhỏ nhất của `n_ctx − prompt − 1`, `LIVA_LLM_MAX_TOKENS` (nếu đặt) và `max_tokens` của request (tối thiểu 1); dừng vì trần thì `StopReason::MaxTokens`. API OpenAI đọc `max_completion_tokens` rồi `max_tokens` (`liva-native-core/src/openai_api.rs#doc_tran_token`) và trả `finish_reason: "length"` (chuỗi và SSE). Với model không cho dời KV (RoPE không phải `Norm`/`NeoX`, như `IMROPE` của Qwen3-VL), cờ `can_shift_kv` tắt và `liva-native-core/src/llm/engine.rs#prune_kv_cache` bỏ qua việc cắt thay vì gọi `kv_cache_seq_add` (nguyên nhân `GGML_ABORT` đọc từ llama.cpp ngày 30/11/2026). Vị trí giữ lại không nhỏ hơn số token đã warm-up (`liva-native-core/src/llm/engine.rs#prune_keep_position`), nên khối bị bỏ không còn cắt vào persona đã prefill. Chưa làm / chưa chắc: (a) trần của request chỉ do API OpenAI đặt; chat gõ chữ, Telegram và đường thoại chỉ có `LIVA_LLM_MAX_TOKENS` và phần ngữ cảnh còn lại, mặc định không đặt biến nghĩa là không có trần riêng; (b) `max_tokens` của request không áp cho đường thị giác (vẫn cắt cố định 512 token); (c) các hàm thuần có test, nhưng chưa dựng lại bằng một lượt sinh dài thật trên Qwen3-VL để xác nhận hết `GGML_ABORT`; (d) bỏ qua việc cắt thì không có cách nào lấy lại chỗ trống trong KV cache cho model loại này, nên chỉ trần `n_ctx − prompt − 1` giữ cho lượt không tràn.
11. **Lý do kết thúc lượt — [MỘT PHẦN]: đường thoại xong ở N13a/N13b (`4f914ff8`, `b27d1198`), đường chat, Telegram và OpenAI xong ở N13c (`7fad0203`); cặp sự kiện hỏi/quyết định xong ở N13e (`f5a00a85`); còn nhãn lý do huỷ.** Đã làm: bảng `turn_ledger` (migration 13) mở một dòng lúc nút `chat_completion` của đường thoại bắt đầu và đóng ở mọi lối ra với `outcome` là `completed`, `aborted` (phiên đổi, ngắt lời, huỷ) hoặc `error` kèm `err_kind` (`liva-native-core/src/agent/graph/turn_record.rs#map_turn_result`); lượt còn mở khi tiến trình chết được `liva-native-core/src/db/turn_ledger.rs#repair_open_turns` đóng thành `interrupted` lúc khởi động (giả định một tiến trình chủ trên một file DB). Từ N13c, `liva-native-core/src/lib.rs#handle_chat_completion_scoped` (chat, Telegram, OpenAI) mở dòng `turn_ledger` bằng `liva-native-core/src/agent/graph/turn_record.rs#ChatTurnGuard::open` với `entry_path` `chat`/`telegram`/`openai`, đóng bằng `liva-native-core/src/agent/graph/turn_record.rs#chat_close` kèm `reused_prefix_tokens` và `outcome = 'max_tokens'` khi `StopReason::MaxTokens`; guard bị drop sót thì tự đóng thành `aborted`. Telemetry chat nay phân biệt huỷ theo vé: `outcome = "aborted"` không có `err_kind` (`liva-native-core/src/lib.rs#err_turn_outcome`), còn lỗi thật là `"err"`/`llm_error`. Test: `liva-native-core/tests/chat_turn_ledger_tests.rs` (không có model thì mỗi đường vào đóng đúng một dòng `error`; đầu vào sai không mở lượt). Từ N13e: mỗi lần `ExecPolicy` trả `ask` có một dòng "hỏi" và khi có kết cục một dòng "quyết định" trong bảng `turn_events` (mục 9; test `liva-native-core/tests/turn_events_tests.rs`). Từ N23 (`7532132d`), `partial_reply` trên đường thoại có giá trị (đã cắt 2 000 ký tự và mã hoá, `liva-native-core/src/agent/graph/turn_record.rs#build_close_with_partial`) khi lượt bị huỷ sau khi người dùng đã nghe ≥ 1 mệnh đề; xem điểm 17 về điều kiện. Chưa làm: (a) trên đường thoại, `reused_prefix_tokens`, `dropped_slices` luôn trống và `outcome = 'max_tokens'` chưa được ánh xạ; trên đường chữ `dropped_slices` và `partial_reply` cũng trống; (b) lượt bị huỷ trả `Err` hoặc kết quả cắt cụt mà không lưu phần đã sinh (trừ phần đã nghe ở đường thoại); (c) nhãn lý do huỷ bị bỏ (điểm 18); (d) (đã làm ở N13e, xem trên); (e) `turn_telemetry` của đường thoại không đổi (lượt bị ngắt lời vẫn ghi `"err"` ở đó).

12. **Tráo model — [MỘT PHẦN]: đường lui đã có ở N15 (`9d4ba960`), warm-up sau tráo chưa.** Đã làm: `liva-native-core/src/llm/engine.rs#LlamaRouterManager::swap_model_blocking` vẫn giải phóng model cũ trước khi nạp (không giữ hai model cùng lúc) nhưng nhớ đường dẫn và tham số cũ; nạp model đích lỗi thì nạp lại model cũ (`SwapOutcome::RolledBack`), chỉ khi cả hai lỗi mới `Err` và engine trống; sau một lần tráo lỗi, tự tráo bị hoãn `SWAP_FAILURE_BACKOFF` (60 giây). Hai chỗ gọi `maybe_auto_swap_blocking` (`liva-native-core/src/lib.rs#handle_chat_completion_scoped` và nút `chat_completion` trong `liva-native-core/src/agent/graph/pipeline.rs`) ghi `tracing::warn!` thay vì `let _ =`. Test dùng bộ nạp giả lập, không cần GGUF; chưa chạy với model thật. Chưa làm: tráo xong vẫn không warm-up lại persona (`warm_up_router_prefix` chỉ được gọi sau khi nạp router và đổi số lớp GPU, `liva-native-core/src/lib.rs#reload_llm_gpu_layers`), `swap_model_blocking` đặt `warm_up_token_count = 0` và xoá `last_tokens`, nên cả chiều router → expert lẫn chiều về đều trả trọn prefill nguội.
13. **Prefill theo khúc, huỷ được giữa chừng — đã khắc phục ở N18 (`fbf6c96d`); lời gọi phụ không đè KV đã làm ở N27e (`bfad2ad0`), chưa kiểm bằng lượt thật.** Đã làm: `liva-native-core/src/llm/engine.rs#prefill_tail` chia phần đuôi cần prefill thành các khúc `n_ubatch` (`prefill_chunks`), chỉ token cuối của khúc cuối lấy logits, và kiểm `is_cancel_requested()` trước mỗi khúc; bị huỷ thì trả cùng lỗi huỷ như vòng sinh và `last_tokens` giữ đúng phần đã decode (lượt sau dùng lại làm tiền tố). Lỗi `decode` ở khúc k xoá KV từ đầu khúc k. Hàm này dùng cho cả `warm_up_prefix` lẫn hai đường sinh. Test là test đơn vị của các hàm thuần (`effective_ubatch`, `prefill_chunks`, `prefilled_len_after`); chưa chạy huỷ giữa một lượt nguội thật trên máy có model, nên chưa có số "huỷ dừng sau bao lâu". Số đo ngày 30/11/2026 (mục 8) có lượt đầu (dùng lại 544 token, nên chưa phải nguội hoàn toàn) chạy xong, không huỷ: prefill 653 token trong 6 835 ms, bản debug. Lời gọi phụ không đè KV: bộ chọn công cụ dùng chung tiền tố persona (điểm 9); lời gọi sửa code của tiến hoá (`liva-native-core/src/evolution/mod.rs`) và hai nhánh ảnh của đường thị giác (`liva-native-core/src/commands/vision.rs`) vẫn sinh trên cùng chuỗi KV nhưng từ N27e (`bfad2ad0`) được bọc bằng `liva-native-core/src/llm/engine.rs#LlamaRouterManager::with_kv_snapshot`: chụp KV vào RAM trước, khôi phục sau (mục 8). Chưa làm: chưa kiểm bằng lượt chat thật sau một lời gọi phụ (test chỉ dùng context giả); điều kiện "bỏ bản chụp khi persona hoặc kiểu KV đổi" chỉ kiểm model và `n_ctx` (code so `current_model_path` và `n_ctx` trước/sau lời gọi); chưa chạy đường thị giác trên model có ảnh.
14. **Lịch sử bị cắt từng mẩu một — [MỘT PHẦN]: `trim_messages` đã cắt theo bậc ở N17 (`fd23ca0c`), cắt theo ngân sách token chưa.** Đã làm: `liva-native-core/src/agent/state.rs#trim_messages` khi số tin vượt trần (`LIVA_MAX_HISTORY_MESSAGES`, mặc định 20) cắt xuống mốc thấp `cap / 2` chứ không xuống đúng trần, rồi bỏ tiếp tới tin `user` đầu tiên để phần thân bắt đầu ở ranh giới lượt (không còn `user` thì giữ nguyên phần đã cắt). Giữa hai lần cắt, đầu lịch sử đứng yên nên tiền tố token chung giữ được. `cap / 2` là lựa chọn ban đầu, chưa đo; test chỉ chứng minh số lần đổi tin đầu ít hơn hành vi cũ, chưa đo số token prefill tiết kiệm. Chưa làm: `liva-native-core/src/llm/prompt/dynamic_prompt.rs#DynamicPromptAssembler::compile_exact_budgeted_prompt` vẫn bỏ từng lát cũ nhất khi vượt ngân sách token, nên lần cắt theo token vẫn làm đổi tiền tố.

15. **`speculative_prompt` được gán mà không ai đọc.** `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::handle_speculative_prefill` nhận sự kiện `SpeculativePrefill` (bản STT tạm ở mốc 140 ms im lặng, sinh bởi `liva-native-core/src/webrtc/session.rs`) rồi chỉ ghi log và gán `self.speculative_prompt = Some(prompt)`; trường này chỉ còn được gán `None` ở `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::cancel_active_operations` và khai báo/khởi tạo, không có chỗ nào đọc (grep `speculative_prompt` trong `liva-native-core/src`: 4 dòng, đều trong `liva-native-core/src/webrtc/pipeline.rs` và đều là khai báo hoặc gán). Hệ quả: khung prefill sớm có đường vào nhưng không prefill gì; lượt thật vẫn prefill trọn sau `stt_done`. Chi tiết nguồn tham chiếu: mục 3.4 của [tài liệu đối chiếu](../04-ke-hoach/03-doi-chieu-harness-ben-ngoai.md); đề xuất R1-3.
16. **Barge-in không có ngưỡng — đã khắc phục ở N24 (`ca15e598`), còn chưa đo.** Trước N24, `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::handle_vad_start` gọi `cancel_active_operations` ngay ở `SpeechStart` đầu tiên (huỷ STT/LLM/TTS, tăng `session_id`, gửi `OP_FLUSH`), không đòi thời lượng tối thiểu và không phân biệt lúc trợ lý đang nói với lúc rảnh. Đã làm: `VadEngine` (`liva-native-core/src/webrtc/vad.rs`) phát thêm `VadEvent::SpeechSustained` khi đoạn nói đủ số khung có tiếng nói (`liva-native-core/src/webrtc/vad.rs#barge_in_sustained_frames`, đổi từ `LIVA_VAD_BARGE_IN_MIN_MS`, mặc định `DEFAULT_BARGE_IN_MIN_MS` = 300 ms, `0` = tắt); khi actor đang `TtsSpeaking` thì `SpeechStart` chỉ ghi nhận một `pending_barge_in` và giữ các chunk âm thanh, chỉ huỷ khi nhận `SpeechSustained`; đoạn nói kết thúc mà chưa đủ ngưỡng thì TTS chạy tiếp (log "Speech shorter than barge-in threshold"); lúc không phải `TtsSpeaking` hành vi không đổi (huỷ ngay). Log "Barge-in flush latency" tách `threshold_wait_us`, `cancel_flush_us`, `speech_start_to_flush_us`. Test: `liva-native-core/tests/barge_in_threshold_tests.rs` (tiếng ồn ngắn không huỷ TTS, nói quá ngưỡng thì huỷ, lúc rảnh huỷ ngay, `SpeechSustained` không có `SpeechStart` đang chờ thì bỏ qua). Chưa làm: giá trị 300 ms là mặc định ghi trong code, chưa chốt bằng đo trên Lyra; chưa có số độ trễ `SpeechStart` → `OP_FLUSH` trước/sau; chưa có bằng chứng đã chạy `verify_duplex` sau thay đổi. Đánh đổi (ghi trong code): đoạn nói ngắn hơn ngưỡng lúc đang nói (ví dụ "dừng") bị bỏ.
17. **Lượt bị ngắt không để lại tin `assistant` trong checkpoint — [MỘT PHẦN]: lõi đã sửa ở N23/N23b, nhưng chưa hoạt động ở bản chạy thật vì client chưa gửi xác nhận đã phát.** Hiện trạng trước N23 (đã dựng lại bằng test `hien_trang_luot_bi_huy_sau_router_khong_co_tin_assistant` ở `liva-native-core/tests/agent_graph_interrupted_history_tests.rs`): `liva-native-core/src/agent/graph.rs#StateGraph::run_internal` chỉ lưu checkpoint sau khi một nút trả `Ok`, nên lượt bị huỷ sau nút `router` để lại tin `user` mà không có tin `assistant`. Đã làm (N23 `7532132d`, N23b `4b3a10ed`): (1) hàm thuần `liva-native-core/src/agent/graph/heard_reply.rs#heard_assistant_message` cắt câu trả lời về các mệnh đề mà mốc đã phát ≥ `seq_id` cuối của mệnh đề (đơn vị là mệnh đề của `TtsChunker`); (2) móc `StateGraph::set_error_recovery` lưu checkpoint có tin `assistant` gồm đúng k mệnh đề khi nút lỗi, k = 0 thì không thêm tin (test `bi_ngat_sau_k_menh_de_thi_checkpoint_co_dung_k_menh_de`, `bi_ngat_khi_k_bang_0_thi_khong_them_tin_assistant`); (3) cờ bị ngắt ở `context["interrupted_turn"]`, không nằm trong nội dung tin; (4) `turn_ledger.partial_reply` đã cắt và mã hoá; (5) N23b nối `SpokenTracker` vào đường phát thật của `liva-native-core/src/webrtc/pipeline.rs` (ghi mệnh đề kèm dải `seq_id` đã gửi, nhận `AckPlaying`), test `n23b_ngat_loi_sau_2_ack_thi_lich_su_co_dung_2_menh_de` và `n23b_khong_ack_nao_thi_khong_them_tin_assistant` ở `liva-native-core/tests/duplex_bargein_stress.rs`. **Chưa làm, quan trọng:** mốc "đã phát" chỉ tăng khi lõi nhận khung `OP_ACK_PLAYING` (header `seq_id` + payload 4 byte `turn_epoch`, `liva-native-core/src/webrtc/frame.rs#parse_ack_playing`) qua `VoiceCoordinator::on_client_frame`; theo grep ngày 30/11/2026 không có chỗ nào ngoài test gọi hàm đó và `liva-ui/src` không gửi khung 0x04. Không có ack thì không mệnh đề nào được tính là đã nghe, nên ở bản chạy thật lượt bị ngắt vẫn không thêm tin `assistant`. Phần nối nhận khung client (`lib.rs`/`engine.rs`) và phần gửi ack ở `liva-ui` là việc còn mở của N23. Có ack thì mốc là cận trên của "đã nghe" chứ không phải bản ghi âm đã phát hết. Đề xuất R1-1.
18. **`map_turn_result` bỏ nhãn lý do huỷ.** `liva-native-core/src/agent/graph/turn_record.rs#map_turn_result` ánh xạ `classify_error` = `session_cancelled`, `user_cancelled` hoặc `cancelled_before_generation` thành `TurnOutcome::Aborted` với `err_kind = None`, nên mọi lượt `aborted` có `err_kind` trống (`err_kind` trống nghĩa là "không lỗi"); không phân biệt được ngắt lời bằng giọng, đổi phiên và lệnh `llm:cancel`. Đường chữ làm giống vậy: `liva-native-core/src/lib.rs#handle_chat_completion_scoped` đóng `aborted` với `err_kind = None`. Muốn ghi nhãn cho `aborted` thì phải đổi quy ước này và kiểm các truy vấn đang lọc theo `err_kind IS NULL`. Đề xuất ở N13 (cột lý do huỷ) trong [lộ trình](../04-ke-hoach/01-lo-trinh.md).

Các mục 1, 2, 3, 8, 9, 13 và 16 đã được khắc phục (nội dung ở từng mục, còn phần chưa đo); các mục 5, 10, 11, 12, 14 và 17 khắc phục một phần. Mục 15–18 là hiện trạng do [đối chiếu harness bên ngoài](../04-ke-hoach/03-doi-chieu-harness-ben-ngoai.md) (R1) tìm ra: mục 16 đã sửa (N24), mục 17 sửa một phần (N23, N23b), mục 15 và 18 chưa có việc sửa nào đã làm. Thiết kế khắc phục các mục 5 và 8–14 (mục 8 đã làm), đối chiếu với DeepSeek Harness, ở mục 3 của [tài liệu đề xuất](../04-ke-hoach/02-de-xuat-harness-va-prompt.md).

## Liên quan

- [Mô hình actor và vòng một lượt hội thoại](./02-nguyen-ly-cognitive-actor.md)
- [Bộ nhớ đa tầng](./03-kien-truc-bo-nho-da-tang.md)
- [Giao thức IPC Tauri](./04-giao-thuc-ipc-tauri-v2.md)
- [Crate liva-native-core](../02-thanh-phan/01-liva-native-core.md)
- [Crate liva-llm](../02-thanh-phan/03-liva-llm.md)
- [Mô hình AI và tài nguyên](../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md)
- [Đề xuất cho harness LLM và system prompt](../04-ke-hoach/02-de-xuat-harness-va-prompt.md) — vấn đề kèm cách sửa, thiết kế định tuyến lát prompt
- [Cấu hình và biến môi trường](../03-phat-trien-van-hanh/01-cau-hinh-va-bien-moi-truong.md)
