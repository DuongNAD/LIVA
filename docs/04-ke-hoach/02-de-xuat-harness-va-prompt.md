---
title: "Đề xuất cho harness LLM và system prompt"
updated: 2026-11-30
commit: 0f369d95
status: living
covers:
  - liva-native-core/src/llm/prompt/persona.rs
  - liva-native-core/src/llm/prompt/dynamic_prompt.rs
  - liva-native-core/src/llm/prompt/compact_assembler.rs
  - liva-native-core/src/agent/graph/complexity.rs
  - liva-native-core/src/llm/tool_calling.rs
---

# Đề xuất cho harness LLM và system prompt

Tài liệu này giữ các **vấn đề đã đối chiếu kèm đề xuất sửa** và **thiết kế chưa có code** cho phần harness quanh model. Nội dung được tách nguyên văn từ mục 10–11 của [Harness LLM và system prompt](../01-kien-truc/05-harness-va-system-prompt.md) ngày 30/11/2026, vì tài liệu kiến trúc chỉ mô tả hiện trạng đã xây; phần hiện trạng (bằng chứng, nhãn) vẫn tóm tắt ở mục "Hạn chế đã biết" bên đó. Mọi chỗ ghi "harness, mục N" dưới đây là mục N của tài liệu harness.

Việc nào trong đây được nhận làm thì ghi vào [lộ trình](./01-lo-trinh.md); làm xong thì sửa tài liệu harness và gỡ mục tương ứng khỏi đây.

## 1. Vấn đề đã đối chiếu và đề xuất sửa

Mỗi mục dưới đây được đối chiếu với code ở `445e30ca` (ghi 28/11/2026).

**1. Hai hệ thẻ avatar song song, catalog JSON nhúng nguyên văn — ĐÚNG.**
- Bằng chứng: `liva-native-core/src/llm/prompt/persona.rs#PERSONA_LIVA` liệt kê 11 thẻ tên và đồng thời nhúng toàn bộ `avatar-animations.json` (4037 byte, 15 mục, 4 mục `modelSelectable: false`). Đoạn dẫn nói "ưu tiên `[anim:ID]`" nhưng ví dụ hội thoại lại dùng thẻ tên (`[nod]`). Phía nhận chấp nhận cả hai (`liva-native-core/src/tts/avatar_control.rs#is_control_tag`, `liva-ui/src/utils/avatarControlTags.ts#toControl`). Bốn mục không chọn được (`idle`, `walk`, `run`, `thinking`) vẫn tốn token dù model bị dặn bỏ qua.
- Đề xuất, rủi ro thấp: (a) chọn một hệ làm chuẩn cho model (thẻ tên đã có ví dụ và test) và giữ `anim:ID` chỉ làm cú pháp phía nhận; hoặc nếu giữ ID thì (b) tạo đoạn catalog gọn chỉ gồm mục `modelSelectable` (id, key, context) tại thời điểm build thay vì nhúng JSON thô, kèm test đối chiếu với file gốc. Sửa lời dẫn cho khớp ví dụ. Cần đo lại số token persona trước/sau (con số tiết kiệm hiện là ước tính: chưa đo).

**2. Chat gõ chữ luôn chèn lược đồ công cụ native dù `LIVA_TOOL_CALLING` tắt — ĐÚNG, và ảnh hưởng cả Telegram/OpenAI API.**
- Bằng chứng: `liva-native-core/src/lib.rs#handle_chat_completion_scoped` gọi `state.mcp_server.list_tools()` rồi thêm lát `p1_active_tool_schemas` mà không kiểm `llm::tool_calling::enabled()` (hàm này chỉ được `select_tool` kiểm). Đường thoại không có lát này: `chat_completion` trong `liva-native-core/src/agent/graph/pipeline.rs` chỉ chèn persona và ký ức. Cùng hàm phục vụ Telegram và `liva-native-core/src/openai_api.rs`, nên chủ thể ít tin cậy cũng thấy lược đồ 11 công cụ (gồm `write_markdown`, `cua_*`) dù đường chat không chạy công cụ nào, và `DynamicToolPruner` không được gọi.
- Đề xuất: bọc lát P1 bằng `if llm::tool_calling::enabled()` (một dòng, hành vi mặc định đổi theo hướng giống đường thoại, giải phóng token trong ngân sách 3583). Test: lát vắng mặt khi cờ tắt, có mặt khi bật. Nếu muốn giữ khi bật cờ cho chủ thể không phải owner thì cần thêm lọc `DynamicToolPruner` (việc riêng).

**3. `CompactPromptAssembler` không có call-site runtime; "TTFT < 45ms" không có số đo — ĐÚNG.**
- Bằng chứng: `liva-native-core/src/llm/prompt/compact_assembler.rs` chỉ được re-export ở `liva-native-core/src/llm/prompt/mod.rs`; grep trong `liva-native-core/src` không thấy nơi gọi nào ngoài chính file; tham chiếu duy nhất ngoài file là bài test trong bản sao worktree `.claude/worktrees/…`. Dòng "TTFT drops to <45ms" ở đầu file là lời hứa trong comment, không có benchmark nào đi kèm; số đo có thật trong code là 2–5 giây cho lượt ấm trên CPU (comment ở `liva-native-core/src/llm/engine.rs#LlamaRouterManager::warm_up_prefix`, gemma-4-E4B, khác phần cứng và model). Nhãn: **[THIẾU]** (code mồ côi).
- Đề xuất: sửa comment thành "mục tiêu thiết kế, chưa đo" (hoặc xoá con số), và hoặc xoá module cùng `DynamicToolPruner`, `PromptBudget`, `assemble_prompt`, hoặc ghi rõ trong tài liệu là không nối dây. Nếu muốn dùng, đo bằng `liva-native-core/src/bin/ttft_bench.rs` trước khi giữ lời hứa.

**4. `n_ctx` mặc định 4096 chật so với persona, ký ức, lịch sử — ĐÚNG về cấu hình; mức độ chật cần đo lại.**
- Bằng chứng: `liva-native-core/src/boot.rs#build_app_state` (`LIVA_LLM_N_CTX` mặc định 4096) và `liva-native-core/src/llm/engine.rs#RESERVE_FOR_COMPLETION` = 512 cho tối đa 3583 token prompt. Persona ghi nhận 2 239 token (comment, chưa đo lại) chiếm khoảng hai phần ba; phần còn lại khoảng 1 344 token (phép trừ hai số trên, ước tính) phải chứa tới 20 tin lịch sử (`max_history_messages`), top-3 ký ức, và ở đường chat thêm lược đồ 11 công cụ. Trên đường thoại ký ức là P0 nên khi chật thì chỉ lịch sử bị mất, và vì `dropped_slice_ids` không được log nên việc mất này im lặng.
- Đề xuất, rủi ro thấp theo thứ tự: (a) log `dropped_slice_ids` và `prompt_tokens` ở mức `info`/`debug` khi cắt, để có số đo thật; (b) làm vấn đề 1 và 2 để giải phóng token; (c) cho ký ức đường thoại mang ưu tiên P3 như đường chat để hai đường nhất quán; (d) sau khi có số đo mới cân nhắc nâng mặc định `n_ctx` (ảnh hưởng RAM KV và thời gian prefill lượt nguội, cần đo trên máy beta).

**Phát hiện thêm (chưa trong danh sách ban đầu):** `dropped_slice_ids` không được đọc (harness, mục 5); cờ huỷ toàn cục bị `reset_cancel` ở đầu lượt (harness, mục 9); checkpoint giữ persona cũ (harness, mục 8); đường chat gõ chữ phân loại độ khó mà không dùng embedder (mục 2.1 dưới đây).

## 2. Thiết kế: định tuyến lát prompt theo từng lượt

Nhãn: **[THIẾU]**. Mục này là thiết kế, chưa có code. Ghi ngày 28/11/2026.

Mục tiêu: mỗi lượt chỉ nạp những lát prompt mà lượt đó cần. Hiện tại lõi nạp đủ mọi lát rồi để `ContextTokenBudget` cắt, bắt đầu từ lịch sử cũ nhất (harness, mục 5). Một câu chào hay một phép tính không cần lược đồ công cụ hay ký ức. Bỏ hai lát đó thì còn chỗ cho lịch sử và bớt phần phải prefill.

### 2.1 Những gì code đã có

- `liva-native-core/src/agent/graph/intent.rs#route_intent` chọn nhánh bằng bảng từ khoá, không tốn token (harness, mục 3). Comment ở `Intent::OsControl` giải thích vì sao giữ từ khoá: model 2B chọn sai các câu đa nghĩa.
- `liva-native-core/src/agent/graph/complexity.rs#phan_loai_do_kho_with_embedder` là bộ phân loại hai lớp, `DoKho::Thuong` và `DoKho::Kho`, chạy theo ba tầng:
  1. Câu dài từ 280 ký tự hoặc có khối code thì xếp Khó ngay.
  2. Nếu có embedder, so câu với hai tâm (`ComplexityCentroids`). Mỗi tâm tính từ 10 câu mỏ neo song ngữ: `ANCHOR_COMPLEX_QUERIES` cho tâm Khó, `ANCHOR_SIMPLE_QUERIES` cho tâm Thường. Ngưỡng là `LIVA_ROUTING_THRESHOLD` (mặc định `0.02`) và `LIVA_ROUTING_ABS_THRESHOLD` (mặc định `0.95`).
  3. Còn lại thì dùng heuristic.

  Kết quả hiện chỉ quyết định hai việc: có tráo router ↔ expert không (`liva-native-core/src/llm/engine.rs#maybe_auto_swap_blocking`) và cờ `goi_y_expert`. Nó không đổi nội dung prompt.
- **Đường chat gõ chữ không dùng embedder khi phân loại.** `liva-native-core/src/lib.rs#handle_chat_completion_scoped` gọi `phan_loai_do_kho`, tức không truyền embedder. Vì vậy đường này luôn chỉ chạy heuristic, kể cả khi `state.embedder` đã nạp. Đường thoại thì có truyền (`liva-native-core/src/agent/graph/pipeline.rs`). Cách sửa: gọi `phan_loai_do_kho_with_embedder` với `state.embedder`, giống đường thoại.
- Embedding của câu hỏi có cache theo văn bản (`liva-native-core/src/llm/embedder.rs#EmbeddingEngine::embed_query`, tối đa 4096 mục). RAG và phân loại độ khó embed cùng một câu, nên lần gọi thứ hai lấy từ cache, không chạy lại model.
- Mọi tầng dùng embedder đều cần file `models/embedding/` (harness, mục 4). Thiếu file thì tầng tâm mỏ neo và RAG cùng tắt.

Nói cách khác, khung "embedder + tâm mỏ neo" đã có và đang chạy trên đường thoại. Đề xuất dưới đây mở rộng khung đó: từ một câu hỏi (khó hay không) thành vài câu hỏi có/không về từng lát prompt.

### 2.2 Thiết kế

Bộ định tuyến chạy sau `route_intent` và trước khi dựng prompt. Nó trả về một hồ sơ gồm các quyết định sau:

| Câu hỏi | Lát hoặc bước chịu ảnh hưởng | Khi không chắc |
|---|---|---|
| Lượt này có cần công cụ không? | `p1_active_tool_schemas` (đường chat), `select_tool` | Giữ hành vi hiện tại |
| Lượt này có cần ký ức không? | `p3_recalled_facts` hoặc tin ký ức trên đường thoại; khi "không" thì bỏ luôn bước `search_hybrid_vectors` | Truy hồi như hiện tại |
| Câu khó hay thường? | Đã có, là `DoKho` | Như hiện tại |

Ba tầng, tầng rẻ chạy trước:

1. **Tầng 0:** `route_intent` (đã có). Câu đã khớp một nhánh từ khoá thì không cần hỏi thêm.
2. **Tầng 1:** embedder + tâm mỏ neo, dùng lại mẫu `ComplexityCentroids`. Mỗi câu hỏi có một cặp tâm "có" và "không", dựng từ câu mỏ neo tiếng Việt và tiếng Anh.
3. **Tầng 2, tuỳ chọn:** một mô hình quyết định nhỏ, chỉ gọi khi biên (margin) của tầng 1 thấp. Ứng viên ở mục 2.3.

Ràng buộc:

- **Không đổi persona theo lượt.** KV warm-up dùng lại phần tiền tố token chung (harness, mục 8). Đổi persona thì mất phần dùng lại, lượt đó phải prefill lại từ đầu; comment trong code ghi lượt nguội mất 101–149 giây trên CPU. Vì vậy bộ định tuyến chỉ bật hoặc tắt các lát đứng sau persona. Muốn có persona gọn hơn thì phải thiết kế lại warm-up, đó là việc riêng.
- **Thời gian định tuyến cộng thẳng vào khoảng `stt_done` → `first_token`.** Đo bằng các mốc `TurnMilestone` (VC-4a) và `scripts/voice-turn-latency.mjs`.
- **Chạy hoàn toàn trên máy, không gọi mạng.**
- **Ghi log quyết định** cùng `dropped_slice_ids` và `prompt_tokens` (vấn đề 4a), để so được trước và sau.
- **Không nới quyền cho chủ thể ít tin cậy.** Telegram và OpenAI API vẫn theo chính sách hiện tại. Bộ định tuyến chỉ được bớt lát, không được mở thêm công cụ.

### 2.3 Ứng viên cho tầng 2

Nguồn: model card `huggingface.co/convaiinnovations/laya` và bài blog của Runware (tác giả Ally Nicoll, đăng 28/09/2026, cập nhật 03/11/2026), đọc ngày 28/11/2026. Mọi số trong mục này là **số của bên phát hành, chưa đo trên máy Lyra**. Runware bán dịch vụ chạy cả hai mô hình nêu dưới đây.

**Laya** (Convai Innovations) không sinh chữ. Đầu vào là một đoạn văn bản cùng các câu hỏi có kiểu. Đầu ra là phương án được chọn kèm xác suất.

| Mục | Theo model card |
|---|---|
| Giấy phép | Apache 2.0 cho trọng số và gói `laya`. Gói học liên tục `vegaml-learn` dùng PolyForm Noncommercial 1.0.0, tức không được dùng thương mại |
| Bản phù hợp với Lyra | `laya-multilingual`: dựng trên mmBERT-base, 322M tham số, khoảng 647 MB. Bản gốc `laya` chỉ hỗ trợ tiếng Anh (ModernBERT-large, 421M, khoảng 808 MB) |
| Kiểu câu hỏi | `choice` (chọn phương án), `score` (chấm theo mức có thứ tự), `noul` (có/không). Có thể từ chối trả lời (`abstain`) và trả về tập dự đoán (`prediction_set`) |
| Độ dài đầu vào | Bản đa ngữ mặc định 1 024 token |
| Tốc độ | Trên Tesla T4: 32,8 ms cho một câu hỏi (bản đa ngữ), 72,3 ms cho mười câu. Trên CPU: 193–464 ms mỗi lần gọi |
| Định dạng | safetensors. ONNX chỉ có qua gói phụ `laya[onnx]`. Không có GGUF |
| Ngôn ngữ | Card ghi "100+ languages"; benchmark của chính họ thấy 45/51 ngôn ngữ dùng được. **Không nhắc tiếng Việt** |
| Môi trường chạy | Python ≥ 3.10 (`pip install laya`) |
| Repo | `github.com/NandhaKishorM/laya` |

Điểm yếu do chính card nêu:

- **Zero-shot gần mức đoán bừa.** Trên bộ typed-decisions, bản đa ngữ đạt 0,342, thấp hơn mốc "luôn chọn lớp đông nhất" (0,461). Chỉ bản đã fine-tune trên chính bộ đó mới đạt 0,766.
- **Xác suất quá tự tin khi mới tải về.** Phải hiệu chỉnh temperature theo từng cặp (kiểu câu hỏi, số phương án). Sau hiệu chỉnh, ECE của bản đa ngữ giảm từ 0,314 xuống 0,106.
- **Yếu khi có nhiều phương án.** Bộ Banking77 (77 phương án) chỉ đạt 0,425. Kiểu `score` yếu nhất. Kiểu `noul` có lúc bám theo nhãn phương án thay vì nội dung (issue #156 của repo).

**Jev** (TypeSafe AI) chỉ có dạng API trên cloud, không có trọng số tải về. **Loại**, vì trái nguyên tắc chạy trên máy. Các số so sánh với Jev trong card Laya là số Jev tự công bố; Convai không đo lại.

Nhận định cho Lyra (suy luận từ các số trên, chưa đo):

- **Điểm hợp:** câu hỏi của bộ định tuyến là có/không hoặc chọn trong ít phương án, đúng vùng Laya mạnh. Khả năng `abstain` khớp với quy tắc "không chắc thì giữ hành vi hiện tại".
- **Điểm vướng:**
  - Thêm khoảng 647 MB dung lượng tải và RAM.
  - Trên máy chạy CPU, mỗi lượt có thể chậm thêm 0,2–0,5 giây, theo số đo CPU của card.
  - Zero-shot yếu, nên gần như chắc phải fine-tune, hoặc ít nhất hiệu chỉnh trên dữ liệu tiếng Việt.
  - Muốn nhúng vào lõi Rust thì phải tự xuất sang ONNX. Lõi đã chạy model ONNX cho embedder, nên phần runtime không mới.
  - Không dùng `vegaml-learn` nếu sản phẩm có thể thành thương mại.

### 2.4 Đo trước khi chọn

1. **Dựng bộ câu có nhãn:** khoảng 200 câu, chủ yếu là câu nói tiếng Việt, mỗi câu gắn nhãn cho từng câu hỏi ở mục 2.2. Bộ này chưa có; con số 200 là đề xuất.
2. **So ba cấu hình trên cùng bộ câu:**
   - (a) hiện tại, luôn nạp đủ;
   - (b) tầng 0 + tầng 1;
   - (c) thêm Laya đa ngữ, đo cả khi chạy thẳng (zero-shot) lẫn sau khi hiệu chỉnh.
3. **Chỉ số:**
   - Tỷ lệ bỏ nhầm lát cần. Chỉ số này nặng hơn tỷ lệ nạp thừa, vì bỏ nhầm làm sai câu trả lời, còn nạp thừa chỉ tốn token.
   - p50 và p95 thời gian định tuyến, trên cả CPU và GPU.
   - RAM tăng thêm.
   - Số `prompt_tokens` tiết kiệm được.
4. **Chốt ngưỡng chấp nhận trước khi đo.** Chỉ thêm tầng 2 khi (c) thắng (b) vượt ngưỡng đó mà p95 vẫn nằm trong ngân sách của một lượt thoại.

Thứ tự làm, việc rủi ro thấp trước:

1. Log `dropped_slice_ids` và `prompt_tokens` (vấn đề 4a).
2. Bọc lát công cụ theo `LIVA_TOOL_CALLING` (vấn đề 2).
3. Cho đường chat gõ chữ dùng embedder khi phân loại (mục 2.1).
4. Dựng bộ câu có nhãn, rồi làm tầng 1 cho hai câu hỏi công cụ và ký ức.
5. Chỉ sau đó mới thử Laya.

## Liên quan

- [Harness LLM và system prompt](../01-kien-truc/05-harness-va-system-prompt.md) — hiện trạng mà các đề xuất này nhắm tới
- [Lộ trình và việc còn mở](./01-lo-trinh.md)
- [Crate liva-llm](../02-thanh-phan/03-liva-llm.md)
- [Mô hình AI và tài nguyên](../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md)
