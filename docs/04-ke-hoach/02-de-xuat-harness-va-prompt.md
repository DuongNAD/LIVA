---
title: "Đề xuất cho harness LLM và system prompt"
updated: 2026-12-01
commit: 195fb46c
status: living
covers:
  - liva-native-core/src/llm/prompt/persona.rs
  - liva-native-core/src/llm/prompt/dynamic_prompt.rs
  - liva-native-core/src/agent/graph/complexity.rs
  - liva-native-core/src/llm/tool_calling.rs
  - liva-native-core/src/llm/engine.rs
  - liva-native-core/src/llm/sampler.rs
  - liva-native-core/src/agent/graph/pipeline.rs
  - liva-native-core/src/agent/graph/memory_scope.rs
---

# Đề xuất cho harness LLM và system prompt

Tài liệu này giữ các **vấn đề đã đối chiếu kèm đề xuất sửa** và **thiết kế chưa có code** cho phần harness quanh model. Nội dung được tách nguyên văn từ mục 10–11 của [Harness LLM và system prompt](../01-kien-truc/05-harness-va-system-prompt.md) ngày 30/11/2026, vì tài liệu kiến trúc chỉ mô tả hiện trạng đã xây; phần hiện trạng (bằng chứng, nhãn) vẫn tóm tắt ở mục "Hạn chế đã biết" bên đó. Mọi chỗ ghi "harness, mục N" dưới đây là mục N của tài liệu harness.

Mục 3 (thêm ngày 30/11/2026) đối chiếu harness với DeepSeek Harness và các nguyên tắc harness bền, kèm thiết kế cho từng khoảng trống.

Việc nào trong đây được nhận làm thì ghi vào [lộ trình](./01-lo-trinh.md); làm xong thì sửa tài liệu harness và gỡ mục tương ứng khỏi đây.

## 1. Vấn đề đã đối chiếu và đề xuất sửa

Mỗi mục dưới đây được đối chiếu với code ở `445e30ca` (ghi 28/11/2026).

**1. Hai hệ thẻ avatar song song, catalog JSON nhúng nguyên văn — ĐÚNG; ĐÃ KHẮC PHỤC ở N19 (`875a706f`, 30/11/2026), còn một điểm chưa đo.** Đã làm: chọn phương án (a) — thẻ tên là chuẩn cho model; `liva-native-core/src/llm/prompt/persona.rs#PERSONA_LIVA` không còn `include_str!` catalog và không còn nhắc `[anim:ID]`, `anim:ID` chỉ còn là cú pháp phía nhận; test `persona_khong_nhung_catalog_animation_va_khong_nhac_anim_id` và trần kích thước `liva-native-core/tests/adversarial_debt_challenge_tests.rs#test_persona_size_ceiling` (2275 byte theo `PERSONA_LIVA.len()`, cộng 10% làm tròn lên). Đã đo (30/11/2026, `scripts/e2e-gateway-ci.mjs`, macOS, bản debug): `prompt_tokens` của cả prompt chat từ 2 829 (`76321872`) xuống 1 198 (`05257689`). Chưa làm: tách số token của riêng persona. Phần "Bằng chứng" và "Đề xuất" dưới đây là bản gốc trước khi sửa, giữ để biết lý do.
- Bằng chứng (trước N19): `liva-native-core/src/llm/prompt/persona.rs#PERSONA_LIVA` liệt kê 11 thẻ tên và đồng thời nhúng toàn bộ `avatar-animations.json` (4037 byte, 15 mục, 4 mục `modelSelectable: false`). Đoạn dẫn nói "ưu tiên `[anim:ID]`" nhưng ví dụ hội thoại lại dùng thẻ tên (`[nod]`). Phía nhận chấp nhận cả hai (`liva-native-core/src/tts/avatar_control.rs#is_control_tag`, `liva-ui/src/utils/avatarControlTags.ts#toControl`). Bốn mục không chọn được (`idle`, `walk`, `run`, `thinking`) vẫn tốn token dù model bị dặn bỏ qua.
- Đề xuất, rủi ro thấp: (a) chọn một hệ làm chuẩn cho model (thẻ tên đã có ví dụ và test) và giữ `anim:ID` chỉ làm cú pháp phía nhận; hoặc nếu giữ ID thì (b) tạo đoạn catalog gọn chỉ gồm mục `modelSelectable` (id, key, context) tại thời điểm build thay vì nhúng JSON thô, kèm test đối chiếu với file gốc. Sửa lời dẫn cho khớp ví dụ. Cần đo lại số token persona trước/sau (con số tiết kiệm hiện là ước tính: chưa đo).

**2. Chat gõ chữ luôn chèn lược đồ công cụ native dù `LIVA_TOOL_CALLING` tắt — ĐÚNG, và ảnh hưởng cả Telegram/OpenAI API; ĐÃ KHẮC PHỤC ở N10b (`607aee20`, 30/11/2026).** Từ N10b `liva-native-core/src/llm/prompt/chat_prompt.rs#build_chat_prompt_slices` chỉ nhận lược đồ khi người gọi truyền vào (chỉ khi `LIVA_TOOL_CALLING` bật); test `liva-native-core/tests/chat_prompt_prefix_tests.rs#khong_co_luoc_do_tool_khi_tat_tool_calling` khoá điều đó. Số đo: prompt lượt 1 của bộ đo từ 1 197 xuống 563 token (bảng ở [harness, mục 8](../01-kien-truc/05-harness-va-system-prompt.md#8-kv-prefix-warm-up-và-tái-sử-dụng)). Phần "Bằng chứng" và "Đề xuất" dưới đây là bản trước khi sửa.
- Bằng chứng: `liva-native-core/src/lib.rs#handle_chat_completion_scoped` gọi `state.mcp_server.list_tools()` rồi thêm lát `p1_active_tool_schemas` mà không kiểm `llm::tool_calling::enabled()` (hàm này chỉ được `select_tool` kiểm). Đường thoại không có lát này: `chat_completion` trong `liva-native-core/src/agent/graph/pipeline.rs` chỉ chèn persona và ký ức. Cùng hàm phục vụ Telegram và `liva-native-core/src/openai_api.rs`, nên chủ thể ít tin cậy cũng thấy lược đồ 11 công cụ (gồm `write_markdown`, `cua_*`) dù đường chat không chạy công cụ nào, và `DynamicToolPruner` không được gọi.
- Đề xuất: bọc lát P1 bằng `if llm::tool_calling::enabled()` (một dòng, hành vi mặc định đổi theo hướng giống đường thoại, giải phóng token trong ngân sách 3583). Test: lát vắng mặt khi cờ tắt, có mặt khi bật. Nếu muốn giữ khi bật cờ cho chủ thể không phải owner thì cần thêm lọc `DynamicToolPruner` (việc riêng).

**3. `CompactPromptAssembler` không có call-site runtime; "TTFT < 45ms" không có số đo — ĐÚNG; ĐÃ KHẮC PHỤC ở C1 (`ccd4df02`, 30/11/2026).** Đã làm: chọn phương án xoá. Module `compact_assembler.rs`, hai chỗ re-export, test riêng và các đoạn test chỉ dùng nó đã bị gỡ (8 file đổi, 11 dòng thêm, 1 477 dòng bớt theo `git show --stat`). `DynamicToolPruner`, `PromptBudget` và `assemble_prompt` **không** bị gỡ, vẫn không có call-site runtime. Phần dưới là bản gốc trước khi sửa, giữ để biết lý do; đường dẫn `compact_assembler.rs` trong đó không còn tồn tại.
- Bằng chứng (trước C1): file `compact_assembler.rs` (trong `liva-native-core/src/llm/prompt/`) chỉ được re-export ở `liva-native-core/src/llm/prompt/mod.rs`; grep trong `liva-native-core/src` không thấy nơi gọi nào ngoài chính file; tham chiếu duy nhất ngoài file là bài test trong bản sao worktree `.claude/worktrees/…`. Dòng "TTFT drops to <45ms" ở đầu file là lời hứa trong comment, không có benchmark nào đi kèm; số đo có thật trong code là 2–5 giây cho lượt ấm trên CPU (comment ở `liva-native-core/src/llm/engine.rs#LlamaRouterManager::warm_up_prefix`, gemma-4-E4B, khác phần cứng và model). Nhãn: **[THIẾU]** (code mồ côi).
- Đề xuất: sửa comment thành "mục tiêu thiết kế, chưa đo" (hoặc xoá con số), và hoặc xoá module cùng `DynamicToolPruner`, `PromptBudget`, `assemble_prompt`, hoặc ghi rõ trong tài liệu là không nối dây. Nếu muốn dùng, đo bằng `liva-native-core/src/bin/ttft_bench.rs` trước khi giữ lời hứa.

**4. `n_ctx` mặc định 4096 chật so với persona, ký ức, lịch sử — ĐÚNG về cấu hình; mức độ chật cần đo lại.**
- Bằng chứng: `liva-native-core/src/boot.rs#build_app_state` (`LIVA_LLM_N_CTX` mặc định 4096) và `liva-native-core/src/llm/engine.rs#RESERVE_FOR_COMPLETION` = 512 cho tối đa 3583 token prompt. Persona ghi nhận 2 239 token (comment, chưa đo lại) chiếm khoảng hai phần ba; phần còn lại khoảng 1 344 token (phép trừ hai số trên, ước tính) phải chứa tới 20 tin lịch sử (`max_history_messages`), top-3 ký ức, và ở đường chat thêm lược đồ 11 công cụ. Trên đường thoại ký ức là P0 nên khi chật thì chỉ lịch sử bị mất, và trước N10e (`f58957f3`) `dropped_slice_ids` không được log nên việc mất này im lặng (nay dòng `llm turn` có `dropped_slice_ids` và `n_ctx`; điểm (a) bên dưới đã làm).
- Đề xuất, rủi ro thấp theo thứ tự: (a) log `dropped_slice_ids` và `prompt_tokens` ở mức `info`/`debug` khi cắt, để có số đo thật; (b) làm vấn đề 1 và 2 để giải phóng token; (c) cho ký ức đường thoại mang ưu tiên P3 như đường chat để hai đường nhất quán; (d) sau khi có số đo mới cân nhắc nâng mặc định `n_ctx` (ảnh hưởng RAM KV và thời gian prefill lượt nguội, cần đo trên máy beta).

**Phát hiện thêm (chưa trong danh sách ban đầu):** `dropped_slice_ids` không được đọc (harness, mục 5); cờ huỷ toàn cục bị `reset_cancel` ở đầu lượt (harness, mục 9; đã sửa ở N11, `92850962`, xem thiết kế B); checkpoint giữ persona cũ (harness, mục 8); đường chat gõ chữ phân loại độ khó mà không dùng embedder (mục 2.1 dưới đây).

## 2. Thiết kế: định tuyến lát prompt theo từng lượt

Nhãn: **[THIẾU]**. Mục này là thiết kế, chưa có code. Ghi ngày 28/11/2026.

Mục tiêu: mỗi lượt chỉ nạp những lát prompt mà lượt đó cần. Hiện tại lõi nạp đủ mọi lát rồi để `ContextTokenBudget` cắt, bắt đầu từ lịch sử cũ nhất (harness, mục 5). Một câu chào hay một phép tính không cần lược đồ công cụ hay ký ức. Bỏ hai lát đó thì còn chỗ cho lịch sử và bớt phần phải prefill.

### 2.1 Những gì code đã có

- `liva-native-core/src/agent/graph/intent.rs#route_intent` chọn nhánh bằng bảng từ khoá, không tốn token (harness, mục 3). Comment ở `Intent::OsControl` giải thích vì sao giữ từ khoá: model 2B chọn sai các câu đa nghĩa.
- `liva-native-core/src/agent/graph/complexity.rs#phan_loai_do_kho_with_embedder` là bộ phân loại hai lớp, `DoKho::Thuong` và `DoKho::Kho`, chạy theo ba tầng:
  1. Câu dài từ 280 ký tự hoặc có khối code thì xếp Khó ngay.
  2. Nếu có embedder, so câu với hai tâm (`ComplexityCentroids`). Mỗi tâm tính từ 10 câu mỏ neo song ngữ: `ANCHOR_COMPLEX_QUERIES` cho tâm Khó, `ANCHOR_SIMPLE_QUERIES` cho tâm Thường. Ngưỡng là `LIVA_ROUTING_THRESHOLD` (mặc định `0.02`) và `LIVA_ROUTING_ABS_THRESHOLD` (mặc định `0.95`).
  3. Còn lại thì dùng heuristic.

  Kết quả hiện chỉ quyết định hai việc: có tráo router ↔ expert không (`liva-native-core/src/llm/engine.rs#maybe_auto_swap_blocking`, mặc định tắt từ U14a, `1b9c94fc`; bật bằng `LIVA_ENABLE_EXPERT_AUTOSWAP`) và cờ `goi_y_expert`. Nó không đổi nội dung prompt.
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

## 3. Đối chiếu với DeepSeek Harness và các nguyên tắc harness bền (30/11/2026)

**Cập nhật theo HEAD `750d3e1d` (30/11/2026):** các phần sau đã có code và được đánh dấu **[OK]** hoặc **[MỘT PHẦN]** ở chỗ của chúng: thiết kế B (N11, `92850962`), thiết kế C (N12, `41b48ca4`), thiết kế D (N13a `4f914ff8`, N13b `b27d1198`, N13c `7fad0203`; còn cặp sự kiện hỏi/quyết định), thiết kế E (N14, `3e4a3ba1`), điểm 5 của thiết kế A (số đo, N10a `63ff5a79`), và ở mục 3.8: kỹ thuật 1 (N15, `9d4ba960`, một phần), 3 (N17, `fd23ca0c`, một phần), 4 (N10a), 5 (N18, `fbf6c96d`). Phần còn lại của thiết kế A (điểm 1–4) và các kỹ thuật còn lại vẫn **[THIẾU]**.

**Cập nhật theo HEAD `158545ea` (30/11/2026):** thiết kế A điểm 1–4 đã có ở cả hai đường (N10b `607aee20`, N10d `488392ea`, N10c `ccb523e7`) và đã đo đường chat trên model thật (mục 3.3); kỹ thuật 2 (N16, `16719925`) đã có cho lúc khởi động; cặp sự kiện hỏi/quyết định của thiết kế D đã có (N13e, `f5a00a85`); lời gọi phụ của tiến hoá và thị giác đã chụp/khôi phục KV (N27e, `bfad2ad0`, kỹ thuật 6). Các phần này vẫn ghi **[MỘT PHẦN]** ở chỗ của chúng khi còn điều kiện chưa chạy.

**Cập nhật theo HEAD `186fb7f0` (30/11/2026):** thiết kế D có thêm nhãn lý do huỷ trong `err_kind` của lượt `aborted` ở đường thoại (N13f, `d00da2c2`; đường chữ chưa); trần độ dài kết quả công cụ (N26, `c367280e`: 1 500 ký tự lúc chèn, 300 ký tự cho kết quả cũ lúc `trim_messages` cắt bậc; hai trần chưa đo) và prefill trước từ bản STT tạm (N25, `7413a786`: chỉ prefill, không sinh; tắt mặc định, chưa đo) — hai việc này thuộc đề xuất R1-4 và R1-3 của [đối chiếu harness bên ngoài](./03-doi-chieu-harness-ben-ngoai.md). Điều kiện nghiệm thu từng việc và phần còn thiếu nằm ở hàng tương ứng của [lộ trình](./01-lo-trinh.md), không chép lại ở đây.

Nhãn **[THIẾU]** cho các thiết kế chưa được đánh dấu khác: chưa có dòng code nào. Ghi ngày 30/11/2026, đối chiếu với code ở `0f369d95` (mục 3.1–3.2 và 3.8 giữ nguyên văn lúc viết, chỉ đổi chỗ có ghi commit). Hiện trạng tương ứng (có trích dẫn) nằm ở mục 10 "Hạn chế đã biết" của [tài liệu harness](../01-kien-truc/05-harness-va-system-prompt.md), các mục 5 và 8–14.

### 3.1 Nguồn

- **DeepSeek Harness (`dsh`)**: [github.com/deepseek-ai/deepseek-harness](https://github.com/deepseek-ai/deepseek-harness), giấy phép MIT, TypeScript, bản preview (README báo API còn đổi). Đọc ngày 30/11/2026 qua `gh api`, không clone, không chạy. Kho có bộ ghi chú quyết định kiến trúc trong `.agents/notes/`; chỗ nào ghi chú cũ lệch với mã nguồn thì mục này theo mã nguồn. Mọi con số của `dsh` dưới đây là mặc định trong mã nguồn của họ, không phải số đo trên máy Lyra.
- **Đối chiếu với các harness khác** (llama.cpp `tools/server`, Pipecat, LiveKit Agents, Codex CLI, OpenCode, Aider, tài liệu công khai của Claude Code): xem [Đối chiếu harness Lyra với harness mã nguồn mở và tài liệu công khai](./03-doi-chieu-harness-ben-ngoai.md). Các nguồn đọc ngày 30/11/2026 qua web; tài liệu đó ghi rõ phần nào chưa kiểm.
- **Nguyên tắc harness bền** do người dùng cung cấp ngày 30/11/2026: LLM là thành phần không tất định nằm trong một bộ điều phối tất định; ranh giới trạng thái, quyền, chi phí, định dạng đầu ra phải được code ở tầng harness thực thi, không trông vào việc model tự tuân thủ prompt.

Bối cảnh khác nhau cần nhớ khi mượn: `dsh` là agent nhiều bước cho lập trình, gọi model qua API có prompt cache phía nhà cung cấp; Lyra là trợ lý giọng nói, một lượt sinh là chính, tối đa một lần chọn công cụ, một engine llama.cpp sau một mutex, `n_ctx` mặc định 4096, chạy CPU là trường hợp thường gặp.

### 3.2 Bảng đối chiếu

| Nguyên tắc | Lyra hiện có | `dsh` làm thế nào | Khoảng trống |
|---|---|---|---|
| Giới hạn cứng (bước, token, thời gian) | Ngân sách prompt `ContextTokenBudget` đo bằng tokenizer thật; một lần chọn công cụ mỗi lượt nên không có vòng lặp nhiều bước | Không có trần số bước (vòng lặp chạy tới khi một bước không còn lời gọi công cụ, chủ ý); timeout theo từng công cụ; kết thúc lượt mang lý do `max-tokens` | Không có trần token sinh cho văn bản (harness, hạn chế 10) → thiết kế E |
| Ép cấu trúc đầu ra | Hợp đồng hai dòng `TOOL:`/`ARGS:` và bộ parse khoan dung `liva-native-core/src/llm/tool_calling.rs#parse_selection` | Kiểm tham số theo schema trước khi chạy công cụ, lỗi trả lại cho model như kết quả sửa được (`INVALID_ARGS`) | Đã khắc phục ở N12 (`41b48ca4`): bộ chọn công cụ dùng grammar (thiết kế C); chưa đo trên model thật |
| Tách điều phối và worker | Không áp dụng: một lượt, một engine | Agent con có vòng đời và quyền sở hữu riêng | Không cần |
| Nạp công cụ theo nhu cầu | Bộ chọn công cụ xếp hạng bằng embedder (`DEFAULT_TOP_K`); nhưng đường chat luôn chèn lược đồ 11 công cụ dù không chạy công cụ nào (hạn chế 2) | Lược đồ công cụ dựng cùng một lượt ghép prompt, nên lọc công cụ chỉ là sửa bản ghép đó | Bỏ lát lược đồ ở đường chat → thiết kế A |
| Tách trạng thái khỏi lịch sử | Checkpoint hội thoại thoại; ký ức dài hạn trong SQLite | Mọi thứ model thấy đều được ghi bền; request là hàm thuần của sổ sự kiện | Không có sổ sự kiện theo lượt → thiết kế D |
| Nén ngữ cảnh | Cắt lịch sử cũ nhất theo nhóm nguyên tử | Đo áp lực sau mỗi lần gọi; cắt bớt kết quả công cụ quá dài trước, chỉ tóm tắt khi vẫn còn quá ngưỡng; mặc định `headroomTokens` 65 536 | Mặc định của `dsh` vô nghĩa với 4096 token; với Lyra ưu tiên cắt theo cửa sổ hơn là để model tóm tắt (tốn thêm một lần sinh) |
| Thứ tự prompt thân thiện KV-cache | Warm-up persona sau mỗi lần nạp model; engine dùng lại tiền tố token chung | Phần đầu prompt cố định; ngữ cảnh động (giờ, chính sách) thêm vào **cuối** lịch sử và chỉ khi nội dung đổi; không bao giờ viết lại token đã gửi | Ký ức đứng trước lịch sử (hạn chế 8) → thiết kế A, đã làm ở cả hai đường (N10b/N10d, N10c); bộ chọn công cụ đè tiền tố (hạn chế 9) đã sửa ở N12 (thiết kế C) |
| Cô lập thực thi | JobObject cho tiến trình con, chế độ quyền CUA, công tắc ngắt Esc | Sandbox và thư mục làm việc theo phiên | Không thuộc phạm vi mục này |
| Cổng kiểm chứng tất định | `liva-native-core/src/llm/tool_calling.rs#validate_arguments` kiểm tham số trước khi chạy | Kiểm tham số, rồi hợp đồng đầu ra chuẩn của công cụ (giá trị có kiểu, chỉ lưu bản đã render) | Đủ cho một lần gọi công cụ |
| Phân tầng rủi ro và người duyệt | `liva-native-core/src/llm/tool_calling.rs#ExecPolicy::for_tool` (`auto`/`ask`/`block`); nhắn tin đi qua hai pha nháp/xác nhận | Quyết định trước khi chạy: cho phép, từ chối, huỷ, hoặc hỏi; **đóng khi lỗi**: không có người trả lời, người trả lời lỗi hay lựa chọn lạ đều là từ chối; mỗi lần hỏi ghi một cặp sự kiện hỏi/quyết định | Ghi cặp hỏi/quyết định vào sổ sự kiện (thiết kế D) |
| Huỷ lượt | Từ N11 (`92850962`): vé huỷ theo lượt ở đường chat (hạn chế 5); trước đó là cờ huỷ toàn cục bị xoá khi vào lượt mới | Một tín hiệu huỷ cho mỗi lượt, tạo trước khi lượt báo "đang chạy", truyền tường minh tới mọi bước; nguyên nhân huỷ là một tập đóng; chỉ lưu `aborted` | Đường thoại chưa cấp vé trước khi chờ khoá; nhãn lý do huỷ chưa ghi (hạn chế 18) → thiết kế B, N13 |
| Sổ sự kiện, phục hồi khi sập | `turn_telemetry` chỉ ghi lúc lượt xong; từ N13a/N13b/N13c, cả đường thoại và đường chữ (chat, Telegram, OpenAI) ghi `turn_ledger` và lượt dở thành `interrupted` lúc khởi động | Mọi sự kiện nằm giữa `turn/start` và `turn/end`; khi nạp lại, lượt dở được đóng bằng `interrupted` chứ không bị cắt | → thiết kế D |

### 3.3 Thiết kế A — prompt giữ tiền tố KV

**Trạng thái: [OK] về nối dây — điểm 1–4 đã hiện thực ở cả hai đường: đường chat gõ chữ ở N10b (`607aee20`) và N10d (`488392ea`), đường thoại ở N10c (`ccb523e7`); điểm 5 xong ở N10a (`63ff5a79`, số token prompt/dùng lại, `prefill_ms`) và N10e (`f58957f3`, thêm `n_ctx` và `dropped_slice_ids` vào dòng `llm turn`), nên hàng N10 ở [lộ trình](./01-lo-trinh.md) đã chuyển sang §4. Chưa có: số đo riêng của đường thoại trên máy có model (chỉ có test dựng prompt), và `dropped_slice_ids=[]` không phân biệt "không cắt lát nào" với "đường không dựng theo ngân sách".** Điểm 1–4, theo code hiện tại: khối ký ức nằm trong tin người dùng mới nhất và nằm **sau** câu người dùng (`liva-native-core/src/llm/prompt/chat_prompt.rs#user_turn_with_memory`); đường chat dựng bằng `liva-native-core/src/llm/prompt/chat_prompt.rs#build_chat_prompt_slices`, đường thoại gắn vào bản sao tin dùng để dựng prompt bằng `liva-native-core/src/llm/prompt/chat_prompt.rs#inject_memory_into_latest_user` (checkpoint và lịch sử giữ câu gốc); khối bị cắt ở `MAX_RECALLED_MEMORY_CHARS` = 1 500 ký tự (chưa đo, ghi trong comment của hằng); lát `p1_active_tool_schemas` chỉ có khi tool-calling bật. Test không cần model: `liva-native-core/tests/chat_prompt_prefix_tests.rs` (đường chat) và `liva-native-core/tests/voice_prompt_prefix_tests.rs` (đường thoại). Số đo trước/sau trên máy có model ở [harness, mục 8](../01-kien-truc/05-harness-va-system-prompt.md#8-kv-prefix-warm-up-và-tái-sử-dụng). Điểm 5 đã có: `liva-native-core/src/llm/engine.rs#CompletionOutput` mang `reused_prefix_tokens` và `prefill_ms`, và mỗi lượt sinh ghi một dòng log `llm turn` (`liva-native-core/src/llm/engine.rs#log_llm_turn`) với `prompt_tokens`, `reused_prefix_tokens`, `prefill_tokens`, `prefill_ms`, `completion_tokens`, `stop_reason`. **N10e (`f58957f3`) thêm hai trường còn thiếu của điểm 5:** `dropped_slice_ids` (bốn hàm `generate_budgeted_completion*` của `LlamaRouterManager` (`liva-native-core/src/llm/engine.rs#LlamaRouterManager::generate_budgeted_completion` và ba biến thể) chép `compiled.dropped_slice_ids` vào `pending_dropped_slice_ids`, lượt sinh lấy ra để log) và `n_ctx` (điều kiện bổ sung của N10 theo [đối chiếu harness bên ngoài](./03-doi-chieu-harness-ben-ngoai.md)); các trường dựng ở hàm thuần `liva-native-core/src/llm/engine.rs#llm_turn_fields`, có test `llm_turn_fields_mang_n_ctx_va_dropped_slice_ids`. Bằng chứng log thật (người điều phối, model gemma-4-E4B, macOS, bản debug, `f58957f3`; `scripts/e2e-gateway-ci.mjs` 13/13): `llm turn n_ctx=4096 prompt_tokens=564 reused_prefix_tokens=545 prefill_tokens=19 prefill_ms=Some(250) completion_tokens=2 dropped_slice_ids=[] stop_reason=EndOfTurn`. Đã có số đo **đường cơ sở** (trước thiết kế A) trên máy có model: ngày 30/11/2026, `scripts/llm-turn-bench.mjs`, `ccd4df02`, macOS, bản debug (bảng ở [harness, mục 8](../01-kien-truc/05-harness-va-system-prompt.md#8-kv-prefix-warm-up-và-tái-sử-dụng)): ở kịch bản A phần dùng lại đứng ở 1 241–1 271 token từ lượt 3 đến lượt 6 trong khi prompt dài thêm từ 1 357 lên 1 466. Số **sau** đã đo ngày 30/11/2026 (sau N10b rồi sau N10d, cùng máy và lệnh; hai bảng ở harness mục 8): wall lượt 3–6 từ 4 045 / 3 635 / 3 219 / 3 113 ms xuống 2 040 / 2 291 / 2 227 / 2 313 ms. Đo đó là **đường chat** qua `scripts/llm-turn-bench.mjs`; đường thoại (N10c) chưa có số đo riêng trên máy có model, chỉ có test dựng prompt.

Mục tiêu: giữa hai lượt liên tiếp của cùng một hội thoại, phần dùng lại được của KV-cache là persona **cộng toàn bộ lịch sử trước lượt mới**, thay vì chỉ persona như hiện nay mỗi khi ký ức đổi.

1. **Ký ức đi vào lượt người dùng mới nhất**, không còn là tin `system` thứ hai. *Thứ tự trong lượt đã đổi so với bản thiết kế đầu (khối đặt trước câu) vì lý do KV: lượt sau chỉ dựng lại tin này bằng câu gốc, nên nếu khối đứng trước thì nội dung tin lệch ngay từ đầu và tiền tố của lịch sử không khớp; đặt khối sau câu thì tiền tố khớp tới hết câu người dùng (phản biện N10d). Số đo sau N10b, trước N10d, cho thấy lịch sử chưa được dùng lại, và sau N10d thì có.* Nội dung lượt cuối thành một khối có thẻ bao (ví dụ `<recalled_memory>`), đặt **sau** câu của người dùng (N10d, N10c), giữ lời dặn hiện có của `liva-native-core/src/agent/graph/memory_scope.rs#memory_system_message` ("dùng nếu hữu ích, bỏ qua nếu không liên quan"). Vì nội dung `user` đi qua `liva-native-core/src/llm/prompt/persona.rs#sanitize_untrusted` khi dựng prompt, ký ức được làm sạch luôn — hiện nay thì không (harness, mục 4). Thẻ đóng của chính khối này cũng phải được vô hiệu hoá bên trong nội dung ký ức để không thoát khối được.
2. **Chỉ lượt đang hỏi mang ký ức.** Lịch sử, checkpoint và việc lưu lượt vào bộ nhớ dùng câu gốc của người dùng, không dùng bản có khối ký ức; nếu không, lượt sau sẽ không khớp tiền tố và ký ức cũ bị lưu chồng thành ký ức mới.
3. **Ngân sách.** Ở đường chat, ký ức hiện là P3, bị cắt trước persona nhưng sau lịch sử; khi gộp vào lượt cuối (bắt buộc) thì không cắt được nữa. Cần một trần độ dài cho khối ký ức, cắt theo ranh giới ký tự UTF-8 (tiếng Việt nhiều byte), con số chốt sau khi đo độ dài ký ức thật; ở đường thoại mọi tin `system` đã là P0 nên ngân sách không đổi.
4. **Bỏ lát `p1_active_tool_schemas` khỏi đường chat**, vì đường này không chạy công cụ (vấn đề 2 ở mục 1); giải phóng token và bớt việc model nói như thể đã thao tác thiết bị.
5. **Ghi số đo** (đã làm: số token prompt, số token dùng lại, `prefill_ms` ở N10a; `n_ctx` và `dropped_slice_ids` ở N10e, `f58957f3`): mỗi lượt log số token prompt, số token dùng lại được (`common_len` trong `generate_completion`) và danh sách `dropped_slice_ids`. Đây là số đo cần có để chứng minh lợi ích của thiết kế này, và là vấn đề 4a ở mục 1.

Nghiệm thu: test dựng prompt cho lượt N và N+1 của cùng hội thoại, có ký ức khác nhau, khẳng định chuỗi đã dựng của lượt N+1 bắt đầu bằng toàn bộ phần persona + lịch sử của lượt N; test ký ức chứa thẻ đóng và dấu lượt không thoát khối; log có ba số đo trên; đo trên máy có model: số token prefill ở lượt thứ hai trước/sau. Tình trạng: hai test dựng prompt (đường chat, đường thoại) và test thẻ đóng đã có; số prefill trước/sau đã đo cho đường chat (harness mục 8); log có đủ cả `n_ctx` và `dropped_slice_ids` từ N10e (`f58957f3`), với dòng log thật ở trên, nên nghiệm thu của đường chat đủ. Đường thoại chưa có số prefill trước/sau trên máy có model.

### 3.4 Thiết kế B — huỷ theo lượt và lý do kết thúc lượt

**Trạng thái: [OK] cho đường chat — đã hiện thực ở N11 (`92850962`).** Đã có: vé huỷ tăng dần cấp ngay khi nhận request (`liva-native-core/src/llm/engine.rs#issue_turn_ticket`, `liva-native-core/src/lib.rs#handle_chat_completion_scoped`), `request_cancel()` huỷ mọi vé đã cấp, `is_cancel_requested()` so vé của lượt đang giữ engine, `reset_cancel` đã bỏ; lượt bị huỷ ghi `aborted` ở `turn_ledger` và ở `turn_telemetry` (`outcome = "aborted"`, không `err_kind`); `test_llm_cancel_sets_atomic_flag` được viết lại theo ngữ nghĩa mới. Lệch so với thiết kế: lý do kết thúc đã có đủ `completed`/`aborted`/`error`/`max_tokens`/`interrupted` trong `turn_ledger` nhưng `aborted` không mang nhãn nguyên nhân (harness, hạn chế 18); đường thoại chưa dùng vé (vẫn epoch `session_id`); phần đã nói khi bị ngắt lời: lõi đã có (N23 `7532132d`, nối tracker N23b `4b3a10ed`) nhưng chưa có đường production nào đưa `OP_ACK_PLAYING` của client vào lõi, nên chưa hoạt động ở bản chạy thật (harness, hạn chế 17). Ngưỡng ngắt lời cũng đã có (N24 `ca15e598`, mặc định 300 ms, chưa đo; harness, hạn chế 16). Chưa chạy trên máy có model.

Theo hướng của `dsh`: một tín hiệu huỷ cho mỗi lượt, tạo **trước khi** lượt chờ khoá engine.

- Mỗi lượt lấy một số thứ tự tăng dần ngay khi nhận request (trước `blocking_lock`). Lệnh `llm:cancel` (`liva-native-core/src/commands/llm.rs#cancel`) huỷ mọi lượt có số thứ tự nhỏ hơn hoặc bằng số đã cấp gần nhất, kể cả lượt đang xếp hàng. Lượt cấp số sau lệnh huỷ không bị ảnh hưởng, nên không cần `reset_cancel()` ở `liva-native-core/src/llm/engine.rs#GeneratingGuard::enter` nữa — đó chính là chỗ làm mất lệnh huỷ đến sớm (harness, hạn chế 5).
- Giữ chữ ký `request_cancel()` / `is_cancel_requested()` để không phải sửa mọi chỗ gọi; `is_cancel_requested()` so số của lượt đang giữ engine với mốc huỷ. `GeneratingGuard` lồng nhau (các hàm `generate_budgeted_*` gọi `generate_completion`) dùng chung số của lượt ngoài.
- **Lý do kết thúc lượt** là một tập đóng, lấy theo `dsh`: `completed`, `aborted`, `error`, `max_tokens`, `interrupted`. Huỷ không còn là `Err` chung: telemetry ghi `aborted` và không lẫn với lỗi thật (harness, hạn chế 11).
- **Phần đã nói khi bị ngắt lời**: `dsh` lưu phần văn bản đã giao cho người dùng thành tin trợ lý có cờ `interrupted`. Với Lyra, "đã giao" là phần đã gửi sang TTS; lưu phần đó (có cờ) giúp câu hỏi kiểu "bạn đang nói gì dở?" có ngữ cảnh. Không đưa lỗi hay vết ngăn xếp vào ngữ cảnh model.

Nghiệm thu: test huỷ trong lúc lượt còn chờ khoá thì lượt đó kết thúc `aborted` ngay khi vào engine; huỷ lúc rảnh không ảnh hưởng lượt kế tiếp; test hiện có `test_llm_cancel_sets_atomic_flag` vẫn qua hoặc được viết lại theo ngữ nghĩa mới; telemetry của lượt bị ngắt lời ghi `aborted`.

### 3.5 Thiết kế C — chọn công cụ bằng grammar, dùng chung tiền tố persona

**Trạng thái: [OK] cho điểm 1 và 2 — đã hiện thực ở N12 (`41b48ca4`); chưa đo trên model thật.** Đã có: `liva-native-core/src/llm/tool_calling.rs#build_selection_grammar` (liệt kê tường minh các số `1..=n`, nhánh `NONE`, object JSON chung), `liva-native-core/src/llm/sampler.rs#create_grammar_sampler` (grammar rồi greedy), `liva-native-core/src/llm/engine.rs#LlamaRouterManager::generate_completion_grammar` (grammar lỗi thì rơi về đường không grammar), `liva-native-core/src/llm/tool_calling.rs#compile_selection_prompt` mở đầu bằng `PERSONA_LIVA`; test dựng grammar cho 1, 3, 11 công cụ và test tiền tố persona. Điểm 3 (thử lại một lần khi đầu ra rỗng) và 4 (grammar theo schema từng công cụ) chưa làm. Chưa chạy: `tool_calling_probe` trên máy có model, log số token dùng lại ở lượt chat sau bước chọn.

Chỉ ảnh hưởng đường `LIVA_TOOL_CALLING=1` (`liva-native-core/src/llm/tool_calling.rs#enabled`, mặc định tắt).

1. **Grammar GBNF** ép đầu ra đúng hợp đồng hiện có: `TOOL: ` theo sau là `NONE` hoặc một trong các số **đang có trong prompt** (liệt kê tường minh, không cho số ngoài phạm vi), xuống dòng, `ARGS: ` và một object JSON. Sampler thêm `LlamaSampler::grammar` trước bước chọn token tham lam (nhiệt độ 0 như hiện nay). Grammar kết thúc thì model buộc phải dừng, nên không còn lời dẫn, khối ``` hay câu thừa; `parse_selection` vẫn giữ làm lớp phòng thủ, và `validate_arguments` vẫn bắt lỗi ngữ nghĩa (thiếu tham số bắt buộc, sai kiểu).
2. **Prompt chọn công cụ mở đầu bằng đúng persona** (tin `system`), lời dặn chọn công cụ thành tin `user` sau đó. Khi đó lần sinh chọn công cụ và lượt chat ngay sau dùng chung tiền tố đã warm-up, thay vì đè nó (harness, hạn chế 9). Đổi lại prompt chọn công cụ dài thêm đúng bằng persona, nhưng phần đó đã nằm sẵn trong KV-cache.
3. **Thử lại**: `dsh` lấy mẫu lại khi JSON lời gọi công cụ không hợp lệ hoặc đầu ra rỗng. Có grammar thì JSON không thể sai cú pháp; giữ tối đa một lần thử lại cho trường hợp đầu ra rỗng, không đưa lỗi vào prompt.
4. `json_schema_to_grammar` của crate cho phép sinh grammar theo đúng schema tham số của từng công cụ. Để sau: grammar chung cho object JSON đã đủ cho bước đầu, và grammar theo từng schema làm prompt khó dùng lại hơn nếu dựng lại mỗi lượt.

Nghiệm thu: unit test dựng chuỗi grammar cho 1, 3 và 11 công cụ; chạy `liva-native-core/src/bin/tool_calling_probe.rs` trên máy có model, so tỷ lệ `Unreadable` trước/sau trên cùng bộ câu; log số token dùng lại ở lượt chat ngay sau bước chọn công cụ.

### 3.6 Thiết kế D — sổ sự kiện theo lượt

**Trạng thái: [MỘT PHẦN] — đã hiện thực N13a (`4f914ff8`), N13b (`b27d1198`) cho đường thoại và N13c (`7fad0203`) cho đường chat, Telegram, OpenAI; cặp sự kiện hỏi/quyết định đã làm ở N13e (`f5a00a85`: bảng `turn_events`, `liva-native-core/src/db/turn_events.rs`, ghi khi `ExecPolicy` trả `ask`, gắn mã lượt, chỉ lưu tên công cụ; test `liva-native-core/tests/turn_events_tests.rs`); nhãn lý do huỷ trong `err_kind` đã làm ở đường thoại (N13f, `d00da2c2`: `aborted` giữ nhãn thuộc `liva-native-core/src/db/turn_ledger.rs#ABORT_ERR_KINDS`, nên `err_kind` khác rỗng không còn đồng nghĩa với lỗi); phần còn lại (đường chữ vẫn trống, tách ngắt lời bằng giọng với đổi phiên chưa có bằng chứng, các cột số token dùng lại và lát bị cắt của đường thoại vẫn trống) ở N13 (đuôi) trong [lộ trình](./01-lo-trinh.md).** N13c: `liva-native-core/src/lib.rs#handle_chat_completion_scoped` nhận `entry_path` và mở/đóng một dòng qua `liva-native-core/src/agent/graph/turn_record.rs#ChatTurnGuard::open`, đóng bằng `liva-native-core/src/agent/graph/turn_record.rs#chat_close` kèm `reused_prefix_tokens` và `outcome = 'max_tokens'`; test `liva-native-core/tests/chat_turn_ledger_tests.rs`. Phần "Đã có" và "Chưa có" dưới đây là bản của N13b, đọc cùng đoạn này. Đã có: bảng `turn_ledger` qua migration 13 (`liva-native-core/src/db.rs#MIGRATIONS`), `liva-native-core/src/db/turn_ledger.rs#repair_open_turns` đóng lượt dở thành `interrupted` lúc khởi động (giả định một tiến trình chủ trên một file DB), đường thoại mở và đóng một dòng cho mỗi lượt (`liva-native-core/src/agent/graph/turn_record.rs`). Lệch so với thiết kế: bảng riêng, `turn_telemetry` không đổi (đúng hướng đã chọn ở dưới). Chưa có: đường `chat`, `telegram`, `openai`; các cột số token dùng lại, lát bị cắt và phần đã nói đều để trống; cặp sự kiện hỏi/quyết định.

Theo bất biến "bao lượt" của `dsh`: mọi sự kiện của một lượt nằm giữa sự kiện mở và đóng lượt.

- **Bảng mới** qua khung `liva-native-core/src/db.rs#MIGRATIONS` (đã có `PRAGMA user_version`): mỗi lượt một dòng, ghi lúc **bắt đầu** (mã lượt, đường vào `chat`/`voice`/`telegram`/`openai`, thời điểm bắt đầu) và cập nhật lúc kết thúc (lý do kết thúc ở thiết kế B, số token prompt, số token dùng lại, số token sinh, lát bị cắt, phần đã nói nếu bị ngắt). Có thể gộp với `turn_telemetry` bằng cách thêm cột, nhưng `liva-native-core/src/db.rs#TurnTelemetryRecord` đang được dựng ở hơn hai mươi chỗ (kể cả test), nên bảng riêng ít đụng chạm hơn.
- **Phục hồi khi khởi động**: lượt nào còn mở (chưa có thời điểm kết thúc) được đóng với lý do `interrupted`; không xoá, không cắt.
- **Sự kiện duyệt**: mỗi lần `ExecPolicy` trả `ask`, hoặc nhắn tin chờ xác nhận, ghi một cặp hỏi/quyết định gắn với mã lượt; không đưa vào ngữ cảnh model.
- Không cần JSONL + zstd như `dsh`: SQLite đã cho ghi nguyên tử qua `DbActor`. Lấy ý tưởng, không lấy định dạng.
- Mọi ghi đi qua actor ghi hiện có, không chặn đường sinh.

Nghiệm thu: test migration trên DB cũ và DB mới; test mở lượt, "sập" (không đóng), khởi động lại thì lượt thành `interrupted`; lệnh đọc telemetry hiện có không đổi kết quả.

### 3.7 Thiết kế E — trần token sinh và dịch ngữ cảnh

**Trạng thái: [OK] cho phần chính — đã hiện thực ở N14 (`3e4a3ba1`).** Đã có: trần `liva-native-core/src/llm/engine.rs#max_new_tokens` (= nhỏ nhất của `n_ctx − prompt − 1`, biến `LIVA_LLM_MAX_TOKENS` và `max_tokens` của request; tối thiểu 1), lý do dừng `liva-native-core/src/llm/engine.rs#StopReason`, cờ `can_shift_kv` từ `rope_type()` (`prune_kv_cache` bỏ qua với model không cho dời), vị trí giữ lại không nhỏ hơn tiền tố warm-up (`liva-native-core/src/llm/engine.rs#prune_keep_position`), API OpenAI đọc `max_completion_tokens`/`max_tokens` và trả `finish_reason: "length"`. Lệch so với thiết kế: `prune_kv_cache` vẫn còn (không còn chạm persona và không chạy với model không dời được) thay vì không bao giờ tới; tên biến chốt là `LIVA_LLM_MAX_TOKENS`. Chưa có: ngân sách thời gian cho mỗi lần sinh; trần của request chưa áp cho đường thị giác; kiểm trên máy có Qwen3-VL (một câu dài kết thúc `max_tokens`) chưa chạy; test đã thấy là test đơn vị cho các hàm thuần, không phải một vòng sinh thật.

Thêm, ngoài bốn nhóm trên, theo nguyên tắc "giới hạn cứng".

- **Trần mặc định** cho mỗi lần sinh văn bản: phần ngữ cảnh còn lại, `n_ctx − số token prompt − 1`. Con số này suy ra từ chính lượt đó, không phải số đặt tay: sinh tới đó thì dừng với lý do `max_tokens`, không bao giờ chạm `prune_kv_cache`. Cho phép hạ thấp bằng một biến môi trường (tên chốt khi làm) cho các đường cần câu ngắn như thoại.
- **Không dịch ngữ cảnh vào giữa persona, và không dịch với model không cho dời.** Với trần ở trên, `prune_kv_cache` không còn chạy tới trên đường mặc định. Nếu vẫn giữ nó cho đường nào cần sinh dài, (a) chỉ bật khi `LlamaModel::rope_type()` của crate trả kiểu dời được (kiểu `IMROPE` của Qwen3-VL trả `None`; dời ở đó làm llama.cpp `abort`, harness hạn chế 10), và (b) vị trí giữ lại tính từ độ dài tiền tố đã warm-up (persona), không phải `min(n_ctx/8, 512)`.
- **Đọc `max_tokens` của request** ở API tương thích OpenAI (hiện bị bỏ qua) và lấy giá trị nhỏ hơn giữa nó và trần ở trên.
- **Ngân sách thời gian** cho mỗi lần sinh (tuỳ chọn, mặc định tắt) cho đường Telegram và API OpenAI, nơi không có người bấm dừng.

Nghiệm thu: test vòng sinh dừng ở trần và trả `max_tokens`; test vị trí cắt của `prune_kv_cache` không rơi vào tiền tố persona; trên máy có Qwen3-VL, một yêu cầu trả lời dài (vượt quá phần ngữ cảnh còn lại) kết thúc `max_tokens` thay vì làm lõi chết.

### 3.8 Kỹ thuật khác (nghiên cứu thêm)

Đọc mã nguồn crate `llama-cpp-2` 0.1.156 và `llama-cpp-sys-2` 0.1.156 (bản trong `Cargo.lock`) ngày 30/11/2026, đối chiếu với code ở `0f369d95`. Chưa đo cái nào; mọi lợi ích ghi "ước tính" là suy từ con số 101–149 s cho lượt nguội trong comment của `liva-native-core/src/llm/engine.rs#LlamaRouterManager::warm_up_prefix`.

| # | Kỹ thuật | API của crate | Lyra đã có chưa | Lợi ích, rủi ro |
|---|---|---|---|---|
| 1 | **Tráo model có đường lui, warm-up sau khi tráo** | Không cần API mới | **Một phần (N15, `9d4ba960`)**: đường lui đã có, warm-up sau tráo chưa (harness hạn chế 12) | Nạp expert lỗi thì nạp lại router thay vì để engine trống; warm-up persona sau mỗi lần tráo (hoặc giữ trạng thái KV của router trong RAM bằng `state_seq_get`/`state_seq_set` trong lúc expert chạy). Rủi ro thấp |
| 2 | **Lưu KV persona ra đĩa**, nạp lại lúc khởi động và sau khi tráo | `state_seq_save_file(path, seq_id, tokens)` và `state_seq_load_file(path, seq_id, max_tokens)`; bản cả context `state_save_file`/`state_load_file` | **Đã làm (N16, `16719925` lúc khởi động; N16b, `38ca1dd4` sau tự tráo)**: `liva-native-core/src/llm/engine.rs#LlamaRouterManager::warm_up_prefix` nạp file KV từ `data/kv_cache/` (khoá và đường dẫn ở `liva-native-core/src/llm/kv_cache_file.rs`), không có file thì warm-up rồi lưu; đo 30/11/2026: lượt 1 wall 4 974 ms (chưa có file) → 413 ms (nạp file), harness mục 8. Sau tự tráo, `finish_auto_swap` làm nóng lại persona (nạp file nếu có; `LIVA_LLM_WARMUP=0` tắt); số đo với model thật (một lần chạy mỗi bản): prefill 5 031 ms, dùng lại 0 token → prefill 366 ms, dùng lại 545 token (hạn chế 12 của harness) | Lượt nguội thành một lần đọc file, mỗi cặp model + persona một lần (ước tính). Rủi ro: file KV lạ hoặc cũ cho câu trả lời sai mà không báo; llama.cpp chỉ kiểm magic, phiên bản và số token, không kiểm model nào đã ghi. Khoá file theo định danh model, mã token của persona, kiểu KV (`Q8_0`) và phiên bản crate; chỉ dùng khi dãy token trả về trùng khớp đúng tiền tố vừa token hoá, không thì warm-up như thường |
| 3 | **Cắt lịch sử theo bậc** (có trễ) | Không cần API | **Đã làm một phần ở N17 (`fd23ca0c`)**: `liva-native-core/src/agent/state.rs#trim_messages` cắt xuống `cap / 2` (chưa đo) và giữ ranh giới lượt; cắt theo ngân sách token ở `compile_exact_budgeted_prompt` chưa đổi (harness hạn chế 14) | Khi phải cắt thì cắt xuống một mốc thấp (ví dụ một tỷ lệ của trần prompt, chốt khi đo), rồi để lịch sử mọc lại tới trần mà không cắt; giữa hai lần cắt, tiền tố đứng yên và được dùng lại. Rủi ro: mất ngữ cảnh sớm hơn |
| 4 | **Số đo prefill thật** cho từng lượt | `LlamaContext::timings()` / `reset_timings()` cho số token đã prefill và thời gian prefill | **Đã làm ở N10a (`63ff5a79`), không dùng `timings()`**: `prefill_ms` đo bằng `Instant` quanh `decode` và `reused_prefix_tokens` lấy từ tiền tố chung, ghi vào `CompletionOutput` và dòng log `llm turn` (có thêm `n_ctx` và `dropped_slice_ids` từ N10e, `f58957f3`); bản giả lập trong `liva-native-core/src/bin/ttft_bench.rs` vẫn còn | Là phép nghiệm thu cho thiết kế A, C và kỹ thuật 1–3, 5. Rủi ro không đáng kể |
| 5 | **Prefill theo khúc** để huỷ được giữa chừng | `LlamaContext::n_ubatch()` và `decode` | **Đã làm ở N18 (`fbf6c96d`)**: `liva-native-core/src/llm/engine.rs#prefill_tail` (harness hạn chế 13); kiểm cờ huỷ theo vé của N11 giữa các khúc; ngân sách thời gian (thiết kế E) chưa có; chưa chạy huỷ trên lượt nguội thật | Decode từng khúc `n_ubatch`, chỉ lấy logits ở token cuối, kiểm cờ huỷ (thiết kế B) và ngân sách thời gian (thiết kế E) giữa các khúc; bị huỷ thì giữ phần đã decode làm tiền tố cho lượt sau. Rủi ro thấp: llama.cpp vốn đã chia khúc bên trong |
| 6 | **Lời gọi phụ không đè KV của lượt chính** | Cách rẻ: lời gọi phụ mở đầu bằng đúng persona (thiết kế C). Cách đầy đủ: chuỗi riêng với `with_n_seq_max` + `with_kv_unified(true)`, chép tiền tố bằng `copy_kv_cache_seq`, dọn bằng `clear_kv_cache_seq` | **Một phần (N12, cách rẻ)**: bộ chọn công cụ mở đầu bằng đúng persona. **Thêm (N27e, `bfad2ad0`, cách chụp RAM):** `liva-native-core/src/llm/engine.rs#LlamaRouterManager::with_kv_snapshot` chụp KV chuỗi 0 bằng `state_seq_get` rồi khôi phục sau lời gọi phụ; nối vào `liva-native-core/src/evolution/mod.rs` và `liva-native-core/src/commands/vision.rs`; tắt bằng `LIVA_KV_SNAPSHOT=0`. Test dùng context giả (`liva-native-core/tests/kv_snapshot_tests.rs`); từ N27g (`195fb46c`) khôi phục theo khoá N16 và `kv_side_call_probe` đo lượt chat thật sau lời gọi phụ: dùng lại 545 token khi có `with_kv_snapshot` ở 4/4 lần, 4 token khi không có ở 4/4 lần (harness mục 8; chưa đo đường tiến hoá và thị giác). Số đo bước (0) ở `kv_snapshot_probe` (`daa08910`, 30/11/2026, macOS M5, bản debug, CPU, gemma-4-E4B, persona 545 token, `--repeat 5`): warm-up lại persona p50 5 511,3 ms (min 5 354,9; max 6 861,7); chụp RAM `state_seq_get` + `state_seq_set` p50 1,1 ms (min 1,0; max 2,6); file save + load p50 5,2 ms (min 4,2; max 5,6); chụp RAM 15 898 100 byte, file KV 15 900 284 byte; sau nạp lại (RAM và file) 3 token tham lam trùng tham chiếu `[108, 236840, 43879]`. Nhận định (suy từ số đo): chụp RAM nhanh hơn warm-up lại khoảng 5 000 lần trên máy này (5 511,3 / 1,1) | Tránh prefill lại persona sau mỗi lời gọi phụ (ước tính tới cả lượt nguội trên CPU). Rủi ro trung bình: mỗi chuỗi cần `last_tokens` riêng; không bật KV hợp nhất thì llama.cpp chia `n_ctx` cho các chuỗi |
| 7 | Dời KV để bỏ lượt cũ mà không prefill lại | `kv_cache_seq_rm`, `kv_cache_seq_add` | Chỉ có bản trong `prune_kv_cache` (từ N14 bỏ qua với model không cho dời, harness hạn chế 10) | Không làm được với Qwen3-VL; với Gemma chỉ khi giữ mặc định `swa_full`; dời khoá K đã lượng tử hoá `Q8_0` không khớp từng bit. Để sau kỹ thuật 3, nếu còn cần |
| 8 | Phạt lặp (`penalties`, DRY) | `LlamaSampler::penalties`, `LlamaSampler::dry` | Chưa: `liva-native-core/src/llm/sampler.rs#create_sampler` | Có thể phạt nhầm token tiếng Việt lặp hợp lệ; chỉ bật sau khi chạy bộ đánh giá tiếng Việt trong `liva-native-core/src/eval/` |
| 9 | Chỉnh `n_ubatch` | `with_n_ubatch` | Chưa đặt, dùng mặc định của llama.cpp; `n_batch` đã đặt bằng `n_ctx` | Chưa biết; đo bằng `ttft_bench` trước khi đổi |

Đã có hoặc không đáng làm lúc này: flash attention đã tự bật vì KV cache lượng tử hoá; KV cache đã là `Q8_0`, xuống mức thấp hơn là đổi chất lượng lấy RAM; giải mã suy đoán (speculative) trong crate chỉ có dạng MTP, cần bật feature `common` (Lyra tắt), cần model có đầu MTP hoặc model nháp phù hợp, và giải mã không phải nút thắt của Lyra — prefill mới là.

### 3.9 Thứ tự làm đề xuất

Trạng thái ngày 30/11/2026 (HEAD `750d3e1d`), theo thứ tự đã đề xuất:

1. Thiết kế E trước: nó chặn một đường làm lõi chết với Qwen3-VL, và rủi ro thấp. **Đã làm ở N14 (`3e4a3ba1`)**; còn kiểm trên Qwen3-VL thật.
2. Số đo (A.5 và mục 3.8, kỹ thuật 4). **Đã làm ở N10a (`63ff5a79`)**; `n_ctx` và `dropped_slice_ids` đã vào log ở N10e (`f58957f3`); đo trước/sau trên model thật đã có cho đường chat, chưa có cho đường thoại.
3. Thiết kế A (đường thoại là đường chính), rồi sửa tráo model hỏng (mục 3.8, kỹ thuật 1). **Thiết kế A điểm 1–4 đã làm ở N10b/N10d (đường chat) và N10c (đường thoại)**, log `n_ctx` và `dropped_slice_ids` đã có ở N10e (`f58957f3`, N10 đã đóng); đường lui của tráo model đã làm ở N15 (`9d4ba960`), warm-up sau tráo chưa.
4. Thiết kế B, rồi D (D dùng lý do kết thúc lượt của B). **B đã làm ở N11 (`92850962`); D đã làm tới N13c (`7fad0203`) và cặp sự kiện hỏi/quyết định ở N13e (`f5a00a85`)**, nhãn lý do huỷ ở đường thoại ở N13f (`d00da2c2`); còn đường chữ và tách ngắt lời bằng giọng.
5. Lưu KV persona ra đĩa và cắt lịch sử theo bậc (mục 3.8, kỹ thuật 2 và 3). Cắt theo bậc ở `trim_messages` đã làm ở N17 (`fd23ca0c`); lưu KV ra đĩa đã làm cho lúc khởi động ở N16 (`16719925`), chưa nối sau tráo model.
6. Thiết kế C khi có kế hoạch bật `LIVA_TOOL_CALLING` mặc định. **Đã làm trước ở N12 (`41b48ca4`)** vì chi phí thấp; việc bật mặc định vẫn là U12.
7. Prefill theo khúc, huỷ được giữa chừng (mục 3.8, kỹ thuật 5). **Đã làm ở N18 (`fbf6c96d`)**; phần "lời gọi phụ không đè KV" cho tiến hoá và thị giác (kỹ thuật 6) đã làm bằng chụp/khôi phục KV ở N27e (`bfad2ad0`), chưa kiểm bằng lượt chat thật.

## Liên quan

- [Harness LLM và system prompt](../01-kien-truc/05-harness-va-system-prompt.md) — hiện trạng mà các đề xuất này nhắm tới
- [Lộ trình và việc còn mở](./01-lo-trinh.md)
- [Đối chiếu harness Lyra với harness mã nguồn mở và tài liệu công khai](./03-doi-chieu-harness-ben-ngoai.md): cơ chế đáng mượn và đề xuất R1-1 đến R1-5
- [Nghiên cứu: giảm độ trễ prefill của llama.cpp trên CPU Windows](./05-nghien-cuu-prefill-cpu-windows.md): đề xuất R2-1 đến R2-7, bổ sung cho kỹ thuật prefill ở mục 3.8
- [Nghiên cứu: ASR và TTS tiếng Việt chạy cục bộ](./06-nghien-cuu-asr-tts-tieng-viet.md): đề xuất R3-1 đến R3-7
- [Nghiên cứu: LLM nhỏ cho tiếng Việt trên CPU](./07-nghien-cuu-llm-nho-tieng-viet.md): đề xuất R4-1 đến R4-6, về chọn router và expert
- [Nghiên cứu: nhận biết hết lượt và ngắt lời cho tiếng Việt](./08-nghien-cuu-luot-noi-tieng-viet.md): đề xuất R5-1 đến R5-6, bổ sung cho thiết kế B và D
- [Nghiên cứu: phát hành bản Beta trên Windows](./09-nghien-cuu-phat-hanh-beta-windows.md): đề xuất R6-1 đến R6-10
- [Crate liva-llm](../02-thanh-phan/03-liva-llm.md)
- [Mô hình AI và tài nguyên](../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md)
