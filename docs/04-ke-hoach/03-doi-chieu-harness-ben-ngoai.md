---
title: "Đối chiếu harness Lyra với harness mã nguồn mở và tài liệu công khai"
updated: 2026-11-30
commit: 92850962
status: living
covers:
  - liva-native-core/src/llm/engine.rs
  - liva-native-core/src/lib.rs
  - liva-native-core/src/commands/llm.rs
  - liva-native-core/src/webrtc/pipeline.rs
  - liva-native-core/src/webrtc/voice_coordinator.rs
  - liva-native-core/src/webrtc/session.rs
  - liva-native-core/src/webrtc/vad.rs
  - liva-native-core/src/webrtc/turn_taking.rs
  - liva-native-core/src/webrtc/turn_shadow.rs
  - liva-native-core/src/webrtc/frame.rs
  - liva-native-core/src/agent/graph.rs
  - liva-native-core/src/agent/graph/pipeline.rs
  - liva-native-core/src/agent/graph/turn_record.rs
  - liva-native-core/src/agent/graph/memory_scope.rs
  - liva-native-core/src/agent/graph/intent.rs
  - liva-native-core/src/agent/state.rs
  - liva-native-core/src/db/turn_ledger.rs
  - liva-native-core/src/llm/prompt/dynamic_prompt.rs
  - liva-native-core/src/llm/tool_calling.rs
---

# Đối chiếu harness Lyra với harness mã nguồn mở và tài liệu công khai

Tài liệu này tìm **cơ chế** đáng mượn từ năm nhóm nguồn bên ngoài cho harness của Lyra, không liệt kê tính năng. Nó bổ sung cho mục 3 của [đề xuất harness](./02-de-xuat-harness-va-prompt.md) (đã đối chiếu với DeepSeek Harness) và dùng chung đánh số: "thiết kế A–E", "mục 3.8 kỹ thuật N" là của tài liệu đó; "hạn chế N" là mục 10 "Hạn chế đã biết" của [tài liệu harness](../01-kien-truc/05-harness-va-system-prompt.md); "N10", "N18"… là hàng của [lộ trình](./01-lo-trinh.md). Đề xuất mới mang tên tạm `R1-1`…`R1-5` và **chưa** được thêm vào lộ trình.

Nhãn mượn từ tài liệu khác, ghi lại để đọc tài liệu này không cần mở chỗ khác:

| Nhãn | Nghĩa | Ở đâu |
|---|---|---|
| Thiết kế A | Prompt giữ tiền tố KV: ký ức chuyển vào lượt người dùng mới nhất, không đứng trước lịch sử (N10) | [đề xuất harness, mục 3.3](./02-de-xuat-harness-va-prompt.md#33-thiết-kế-a--prompt-giữ-tiền-tố-kv) |
| A.5 | Bước 5 của thiết kế A: mỗi lượt log số token prompt, số token dùng lại (`common_len`) và `dropped_slice_ids` | như trên |
| Thiết kế B | Huỷ theo lượt và tập đóng lý do kết thúc lượt | mục 3.4 của đề xuất harness |
| Thiết kế C | Chọn công cụ bằng grammar, prompt mở đầu bằng đúng persona (N12) | mục 3.5 |
| Thiết kế D | Sổ sự kiện theo lượt (`turn_ledger`, N13) | mục 3.6 |
| Thiết kế E | Trần token sinh và dịch ngữ cảnh (N14) | mục 3.7 |
| Kỹ thuật 5 | Prefill theo khúc để huỷ được giữa chừng, giữ phần đã decode | mục 3.8, bảng kỹ thuật |
| Kỹ thuật 6 | Lời gọi phụ không đè KV của lượt chính (cách rẻ: mở đầu bằng persona; cách đầy đủ: chuỗi riêng) | mục 3.8 |
| Kỹ thuật 7 | Dời KV để bỏ lượt cũ mà không prefill lại; tài liệu đó ghi việc dời khoá K lượng tử hoá `Q8_0` không khớp từng bit, rút ra khi đọc mã crate `llama-cpp-2`/`llama-cpp-sys-2` 0.1.156 | mục 3.8 |

Bối cảnh cần nhớ khi mượn: Lyra là trợ lý **giọng nói** chạy cục bộ, một engine llama.cpp (crate `llama-cpp-2` 0.1.156) sau một mutex, `n_ctx` mặc định 4096, CPU là trường hợp thường gặp, một lượt sinh là chính, tối đa một lần chọn công cụ, có ngắt lời. Nút thắt là **prefill**: comment ở `liva-native-core/src/llm/engine.rs#LlamaRouterManager::warm_up_prefix` ghi lượt nguội 101–149 s trên CPU (số đo của người viết code, chưa đo lại). Phần lớn nguồn dưới đây được thiết kế cho model gọi qua API, có prompt cache phía nhà cung cấp hoặc nhiều chuỗi song song; cơ chế nào chỉ có lợi trong bối cảnh đó được gom vào [mục 8](#8-không-nên-mượn).

**Cách đọc nguồn và giới hạn.** Mọi nguồn được đọc ngày 30/11/2026 qua công cụ đọc web của phiên làm việc (WebFetch), từ github.com hoặc raw.githubusercontent.com cho mã nguồn và từ trang chính chủ cho tài liệu. Với file dài, công cụ này trả **bản tóm lược do model sinh** cho từng đoạn khoảng 100 000 ký tự, không trả nguyên văn. Vì vậy tên hàm, tên trường và hằng số dưới đây lấy từ bản tóm lược, và chưa so từng dòng. Chỗ nào bản tóm lược không phủ tới thì ghi "chưa kiểm". Mã nguồn đọc ở nhánh mặc định của từng kho tại ngày đọc, không ghim commit (trừ OpenCode, đọc ở thẻ `v1.0.0`, xem mục 1). Mọi con số của nguồn ngoài là **số mặc định hoặc số của họ**, kèm link, không phải số đo trên máy Lyra. Không chép code của bên ngoài. Claude Code chỉ dựa trên tài liệu công khai; không dùng mã nguồn gói npm. Phần "Lyra" ở từng mục đã đối chiếu với code ở `92850962` bằng grep và đọc trực tiếp; chỗ nào chỉ suy từ code mà chưa chạy thì ghi rõ.

## 1. Nguồn

| # | Nguồn | URL đã đọc | Giấy phép (kiểm ở file LICENSE) | Loại | Ngày đọc |
|---|---|---|---|---|---|
| 1 | llama.cpp `tools/server` | https://github.com/ggml-org/llama.cpp/tree/master/tools/server (README, `server-context.cpp`, `server-queue.cpp`) | MIT, LICENSE ở gốc kho | Mã nguồn và README | 30/11/2026 |
| 2a | Pipecat | https://github.com/pipecat-ai/pipecat (`src/pipecat/turns/` gồm `speculation_gate.py`, `eager_end_of_turn_mixin.py`, `user_start/min_words_user_turn_start_strategy.py`; `src/pipecat/processors/aggregators/llm_response_universal.py`; `src/pipecat/services/tts_service.py`) | BSD-2-Clause | Mã nguồn | 30/11/2026 |
| 2b | LiveKit Agents | https://github.com/livekit/agents (`livekit-agents/livekit/agents/voice/` gồm `turn.py`, `generation.py`, `agent_activity.py`) | Apache-2.0 | Mã nguồn | 30/11/2026 |
| 3 | OpenAI Codex CLI | https://github.com/openai/codex (`codex-rs/protocol/src/protocol.rs`, `codex-rs/core/src/compact.rs`, `codex-rs/rollout/src/recorder.rs`) | Apache-2.0 | Mã nguồn | 30/11/2026 |
| 4a | OpenCode | https://github.com/anomalyco/opencode (địa chỉ cũ github.com/sst/opencode nay mở ra kho này). Mã đọc ở thẻ `v1.0.0`: `packages/opencode/src/session/compaction.ts`, `session/message-v2.ts`, `provider/transform.ts`. Nhánh `dev` đã đổi cấu trúc thư mục, không tìm được file tương ứng, nên hành vi hiện tại lấy từ tài liệu https://opencode.ai/v2/docs/compaction/ | MIT | Mã nguồn (bản `v1.0.0`) và tài liệu (V2) | 30/11/2026 |
| 4b | Aider | https://github.com/Aider-AI/aider (`aider/coders/chat_chunks.py`, `aider/history.py`, `aider/coders/base_coder.py`) | Apache-2.0 (LICENSE.txt) | Mã nguồn | 30/11/2026 |
| 5a | Anthropic, "Effective context engineering for AI agents" (đăng 29/09/2025) | https://www.anthropic.com/engineering/effective-context-engineering-for-ai-agents | Bài viết công khai, không phải mã nguồn mở | Tài liệu | 30/11/2026 |
| 5b | Anthropic, "Building effective agents" (đăng 19/12/2024) | https://www.anthropic.com/engineering/building-effective-agents | Bài viết công khai | Tài liệu | 30/11/2026 |
| 5c | Tài liệu API về prompt caching | https://platform.claude.com/docs/en/build-with-claude/prompt-caching (địa chỉ docs.claude.com chuyển hướng tới đây) | Tài liệu công khai | Tài liệu | 30/11/2026 |
| 5d | Tài liệu Claude Code | https://code.claude.com/docs/en/prompt-caching, https://code.claude.com/docs/en/context-window, https://code.claude.com/docs/en/memory, https://code.claude.com/docs/en/sub-agents, https://code.claude.com/docs/en/hooks, https://code.claude.com/docs/en/permissions | Tài liệu công khai; **không** dùng mã nguồn gói npm | Tài liệu | 30/11/2026 |

Trang `permissions` và `memory` dài; nội dung về thứ tự luật quyền lấy từ kết quả tìm kiếm giới hạn trong code.claude.com (trích các trang `permissions`, `permission-modes`, `hooks`), không phải từ một lần đọc trọn trang.

## 2. llama.cpp `tools/server`

Liên hệ trực tiếp N10, N16, N18 và hạn chế 8, 10, 13.

### 2.1 Dùng lại prompt cache giữa các request (`cache_prompt`)

- **Cơ chế.** README: tuỳ chọn `cache_prompt` mặc định bật, dùng lại KV của request trước. README cảnh báo logits "not guaranteed to be bit-for-bit identical" giữa kích thước batch khác nhau (lúc xử lý prompt và lúc sinh), nên bật tuỳ chọn này có thể cho kết quả không tất định.
- **Lyra.** Đã có cơ chế tương đương: `liva-native-core/src/llm/engine.rs#LlamaRouterManager::generate_completion` so `last_tokens` với prompt mới, xoá KV từ chỗ lệch và prefill phần đuôi. Persona được nạp sẵn bằng `liva-native-core/src/lib.rs#warm_up_router_prefix`. Token sinh ra được nối vào `last_tokens`, nên lượt sau cũng dùng lại được phần câu trả lời nếu lịch sử lưu đúng văn bản đó (suy từ code, chưa đo).
- **Áp dụng: Có, đã có.** Điều đáng mượn là lời cảnh báo: bộ đánh giá hay test so đầu ra không nên giả định lượt ấm và lượt nguội cho kết quả giống từng bit.

### 2.2 Dùng lại khúc KV nằm sau chỗ lệch (`--cache-reuse`, `n_cache_reuse`)

- **Cơ chế.** README: ngưỡng `--cache-reuse` là độ dài khúc tối thiểu để thử dùng lại "via KV shifting", mặc định 0 tức tắt (số mặc định của họ). Trong `server-context.cpp`: bắt đầu từ cuối tiền tố chung, hai con trỏ chạy song song trên dãy token cũ và prompt mới; khúc nào trùng dài từ ngưỡng trở lên thì đoạn lệch phía trước bị xoá và khúc đó được dời về vị trí mới; ngắn hơn thì con trỏ trên dãy cũ tiến một token. Lúc nạp model, server tự đặt ngưỡng về 0 kèm cảnh báo khi bộ nhớ KV không dời được hoặc khi bật đa phương thức.
- **Lyra.** Chỉ dùng tiền tố chung: mọi thứ sau chỗ lệch bị xoá (`clear_kv_cache_seq` trong `generate_completion`) rồi prefill lại. Đây đúng là hạn chế 8: ký ức đổi theo từng câu và đứng trước lịch sử, nên lịch sử phía sau phải prefill lại.
- **Áp dụng: Một phần, không thành hàng mới.** (a) Chính llama.cpp tắt cơ chế này khi model không dời được KV hoặc là đa phương thức; với Qwen3-VL của Lyra, cờ `can_shift_kv` tắt (`liva-native-core/src/llm/engine.rs#prune_kv_cache` bỏ qua việc dời, xem N14). (b) Theo đề xuất harness (mục 3.8 kỹ thuật 7), dời khoá K đã lượng tử hoá `Q8_0` không khớp từng bit; tài liệu này không kiểm lại điều đó. (c) N10 chữa tận gốc: không đặt phần hay đổi trước lịch sử. Cách đó rẻ hơn và tất định. Chỉ giữ cơ chế này làm phương án dự phòng cho model dời được, nếu N10 không làm được ở một đường nào đó.

### 2.3 `n_keep` và context shift

- **Cơ chế.** README: `--context-shift` mặc định **tắt**. Trong `server-context.cpp`, khi một slot đang sinh chạm `n_ctx`: nếu context shift tắt (hoặc đa phương thức, hoặc model không dời được) thì dừng sinh và đánh dấu kết quả bị cắt (`STOP_TYPE_LIMIT`); nếu bật thì giữ `n_keep` token đầu (cộng một nếu có BOS, trần `n_ctx - 4`), bỏ một khối mặc định bằng nửa phần còn lại rồi dời phần sau lên. Prompt dài hơn `n_ctx` bị **từ chối**, không bị cắt.
- **Lyra.** Tương đương đã có từ N14: trần `liva-native-core/src/llm/engine.rs#max_new_tokens`, vị trí giữ lại `liva-native-core/src/llm/engine.rs#prune_keep_position` không nhỏ hơn số token đã warm-up (đóng vai `n_keep` = persona), cờ `can_shift_kv`, và `liva-native-core/src/llm/engine.rs#check_prompt_fits` từ chối prompt không vừa.
- **Áp dụng: Có, đã có.** Nguồn này củng cố hướng N14: mặc định an toàn là dừng có lý do (giống `max_tokens` của thiết kế E), không âm thầm dời.

### 2.4 Lưu/nạp slot ra file

- **Cơ chế.** README: `--slot-save-path` mặc định tắt; endpoint `POST /slots/{id}?action=save|restore|erase`. Trong `server-context.cpp`: hai handler kiểm tên file bằng `fs_validate_filename` và trả lỗi "Invalid filename" nếu không hợp lệ; đường dẫn file là thư mục cấu hình nối với tên file. Khi lưu, server ghi dãy token của slot cùng KV (qua `llama_state_seq_save_file`), rồi nối thêm checkpoint và trạng thái model nháp. Khi nạp, nó kiểm số token không vượt `n_ctx` của slot và kiểm dãy token hợp lệ với context; lỗi thì xoá slot. Trong đoạn mã đã đọc **không thấy** bước kiểm file do model nào ghi.
- **Lyra.** Chưa có (N16). Warm-up chạy lại sau mỗi lần nạp model; không có `state_seq_save_file` nào trong `liva-native-core/src`.
- **Áp dụng: Có, củng cố N16 và thêm một điều kiện.** Việc server không kiểm model là lý do để giữ cách khoá file của N16 (theo model, mã token persona, kiểu KV, phiên bản crate) chứ không làm đơn giản như server. Điều nên mượn là **ranh giới đường dẫn**: server chỉ nhận tên file đã kiểm và luôn đặt nó trong thư mục cố định. Lyra còn chặt hơn được: tên file do lõi dựng từ khoá băm, không bao giờ lấy từ IPC hay cấu hình người dùng. Đề xuất thêm vào nghiệm thu N16 ở [mục 7](#7-bảng-tổng-hợp).

### 2.5 Chia khúc prefill và huỷ task

- **Cơ chế.** Trong `server-context.cpp`, mỗi vòng `update_slots` chỉ nạp vào batch tối đa `n_batch` token rồi decode; prompt dài đi qua nhiều vòng. README ghi `--batch-size` mặc định 2048 và `--ubatch-size` mặc định 512 (số mặc định của họ). Task huỷ (`SERVER_TASK_TYPE_CANCEL`) được `server-queue.cpp` đẩy lên **đầu** hàng đợi; trong lúc đang decode, task này bị hoãn, và được xử lý ở giữa hai vòng: slot bị giải phóng. Hàm `release()` không xoá dãy token đã xử lý (trừ một số loại task), nên phần KV đã tính vẫn ở lại cho request sau có cùng tiền tố. Chưa kiểm: đường đi từ lúc client HTTP ngắt kết nối tới chỗ gửi task huỷ (`server_response_reader::stop()` là nơi tạo task huỷ, nhưng chỗ gọi nó khi mất kết nối nằm ngoài đoạn đã đọc).
- **Lyra.** Đã đọc thân hàm `liva-native-core/src/llm/engine.rs#LlamaRouterManager::generate_completion`: bước 3 dựng **một** `LlamaBatch` cỡ bằng toàn bộ phần đuôi và gọi `decode` đúng một lần; comment ngay trước `check_prompt_fits` cũng ghi prefill "nạp toàn bộ tail_tokens vào MỘT batch". Context được tạo với `n_batch` bằng `n_ctx` (`with_n_batch(target_n_ctx …)` ở hai chỗ nạp model). Cờ huỷ chỉ được kiểm trong vòng sinh (`liva-native-core/src/llm/engine.rs#is_cancel_requested`), không kiểm trong lúc prefill (hạn chế 13). Từ N11 (`92850962`), huỷ đã đi theo vé của từng lượt: `liva-native-core/src/llm/engine.rs#issue_turn_ticket`, `liva-native-core/src/llm/engine.rs#request_cancel` huỷ mọi vé đã cấp, và `liva-native-core/src/llm/engine.rs#GeneratingGuard::enter` nhận vé của lượt. Đường chat ghi `aborted` cho lượt bị huỷ (`liva-native-core/src/lib.rs#err_turn_outcome`).
- **Áp dụng: Có, củng cố N18 nguyên trạng.** Cách server làm đúng là mục 3.8 kỹ thuật 5: kiểm huỷ giữa các khúc, không giữa một lần decode, và giữ phần đã decode. N11 đã xong, nên điều kiện "cần cờ huỷ theo lượt của N11" ghi ở hàng N18 không còn chặn nữa.

### 2.6 Chụp trạng thái KV vào RAM và nạp lại

- **Cơ chế.** README: `--cache-ram` (mặc định 8192 MiB theo README) bật một prompt cache trong RAM; `--cache-idle-slots` (mặc định bật, cần `--cache-ram`) lưu slot đang rảnh vào cache đó khi có task mới. Trong `server-context.cpp`, hàm lưu dùng `llama_state_seq_get_data_ext` để chép trạng thái chuỗi ra bộ nhớ, coi lệch kích thước là lỗi. Chưa đọc kỹ cách server chọn mục để nạp lại cho một request.
- **Lyra.** Bộ chọn công cụ, tiến hoá và thị giác sinh trên cùng chuỗi KV với prompt không có persona, nên lượt chat sau phải prefill lại persona (hạn chế 9, N18). Crate `llama-cpp-2` 0.1.156 có sẵn `state_seq_get`, `state_seq_set`, `state_seq_get_data_ext`, `state_seq_set_data_ext` và `copy_kv_cache_seq` trên `LlamaContext` (kiểm trên https://docs.rs/llama-cpp-2/0.1.156/llama_cpp_2/context/struct.LlamaContext.html, 30/11/2026). Grep `liva-native-core/src` không thấy chỗ nào dùng chúng.
- **Áp dụng: Một phần, đề xuất mới R1-5.** Thêm một cách thứ ba cho kỹ thuật 6, giữa "mở đầu bằng persona" (rẻ, nhưng chỉ đúng khi lời gọi phụ chịu được persona) và "chuỗi riêng" (cần thêm chuỗi trong context): trước lời gọi phụ, chụp trạng thái KV của tiền tố persona vào RAM; sau lời gọi phụ, nạp lại. Chỉ đáng làm nếu chụp và nạp nhanh hơn rõ so với prefill lại persona trên CPU. Chưa có số đo nào cho việc đó, nên nghiệm thu bắt đầu bằng phép đo.

## 3. Pipecat và LiveKit Agents: ngắt lời và lượt nói

Hai khung này chạy STT, LLM và TTS thành dịch vụ riêng (thường qua API), nên phần "áp dụng" luôn phải tính lại cho một máy CPU dùng chung cho STT, LLM và TTS.

### 3.1 Cắt câu trả lời trong lịch sử về phần người dùng đã nghe

- **Cơ chế (Pipecat).** Trong `tts_service.py`: dịch vụ TTS có mốc thời gian theo từ tạo frame chữ cho từng từ, định thời theo lúc phát (tính từ khi audio đầu tiên tới). Dịch vụ không có mốc thì tạo frame chữ cho cả câu sau khi tổng hợp xong câu đó, xếp **sau** audio của câu trong cùng hàng đợi. Khi bị ngắt, hàng đợi audio đang phát bị dừng và mốc từ chưa phát bị bỏ. Trong `llm_response_universal.py`, bộ gom phía trợ lý (`LLMAssistantAggregator`) gom chữ từ các frame văn bản. Khi bị ngắt, nó xếp một frame nội bộ báo "lượt trợ lý bị ngắt" **sau** các frame chữ đã nằm trong hàng; comment ghi lý do là người dùng đã nghe những chữ đó. Rồi nó chốt phần đã gom vào ngữ cảnh như một tin `assistant` thường. Cờ bị ngắt chỉ có ở sự kiện phát ra ngoài, **không** có dấu nào trong nội dung tin. Chưa kiểm: lần tới tầng xuất âm thanh để xác nhận frame chữ chỉ đi tiếp sau khi audio của nó đã phát xong.
- **Cơ chế (LiveKit).** Trong `generation.py`, LiveKit theo dõi riêng hai thứ: toàn bộ chữ LLM sinh, và bản chép đồng bộ với tiến độ phát (`synchronized_transcript`, `playback_position`). Khi bị ngắt, nó xoá bộ đệm audio, chờ phát dừng, rồi gán trạng thái phát: đủ, một phần, hoặc bỏ qua (audio chưa tới loa). Chữ được đưa đi (`forwarded_text`) là rỗng nếu bỏ qua, là bản chép đồng bộ nếu phát một phần, và là toàn bộ chữ nếu không có mốc. Trong `agent_activity.py`, tin `assistant` được thêm vào chat context với đúng chữ đó và cờ `interrupted`; không phát được gì thì không thêm tin. Chưa kiểm: cờ `interrupted` có được đưa vào prompt gửi LLM hay không.
- **Lyra.** Khi bị ngắt, `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::cancel_active_operations` huỷ ba tác vụ STT/LLM/TTS. Nút `chat_completion` trong `liva-native-core/src/agent/graph/pipeline.rs#build_pipeline_graph` thoát lỗi trước khi thêm tin trợ lý, nên **không phần nào** của câu trả lời dở vào lịch sử. `liva-native-core/src/agent/graph.rs#StateGraph::run_internal` lưu checkpoint sau mỗi nút, nên sau nút `router` checkpoint đã chứa tin user mới. Suy từ code (chưa dựng lại bằng test): lượt sau nạp checkpoint đó rồi thêm một tin user nữa (`liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::spawn_llm_and_tts`), nên lịch sử có hai tin user liền nhau, và model không biết mình vừa nói dở câu gì. Cột `partial_reply` của `turn_ledger` luôn trống (`liva-native-core/src/agent/graph/turn_record.rs#build_close`). Lõi biết mệnh đề nào đã tổng hợp và frame nào đã vào hàng đợi loa (`liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::spawn_tts_receiver`), nhưng không biết client đã phát tới đâu: opcode `liva-native-core/src/webrtc/frame.rs#OP_ACK_PLAYING` có trong giao thức, nhưng comment ghi server chưa đọc nó.
- **Áp dụng: Có, đề xuất mới R1-1.** Cả hai nguồn cùng một nguyên tắc: lịch sử chỉ chứa phần đã phát, và phần chưa phát bị bỏ. Lyra làm được ở mức **mệnh đề** (đơn vị của `TtsChunker`), tương ứng chế độ "không có mốc theo từ" của Pipecat; chưa kiểm backend TTS nào của Lyra có trả mốc theo từ. Cận trên của "đã nghe" là các mệnh đề đã đẩy hết frame vào hàng đợi loa; khi client gửi `OP_ACK_PLAYING` thì dùng mốc đó. Theo cách LiveKit làm, không phát được gì thì không thêm tin `assistant`. Cờ bị ngắt lưu **ngoài** nội dung tin (như cả hai nguồn), không chèn chữ đánh dấu vào câu model đọc lại. Có thêm một lợi ích cho KV (suy luận, chưa đo): phần đã nghe là tiền tố của các token đã sinh, vốn nằm sẵn trong `last_tokens`, nên lượt sau có thể dùng lại KV tới hết phần đó. Tài liệu Claude Code mô tả cùng hiện tượng ở `/rewind`: cắt về một tiền tố đã có trong cache thì trúng cache cũ (5d, trang `prompt-caching`).

### 3.2 Ngưỡng để coi là ngắt lời; ngắt lời giả

- **Cơ chế (LiveKit).** `turn.py` khai báo các mặc định (số của họ): `interruption.min_duration` 0,5 s, `min_words` 0 (chỉ dùng khi có STT), `resume_false_interruption` bật, `false_interruption_timeout` 2,0 s. Trong `agent_activity.py`, khi VAD báo, chỉ ngắt nếu thời lượng tiếng nói từ `min_duration` trở lên; nếu có STT và `min_words` lớn hơn 0 thì còn cần đủ số từ trong bản chép hiện tại. Khi ngắt mà đầu ra cho phép tạm dừng, LiveKit **tạm dừng** audio thay vì huỷ, rồi hẹn giờ ngắt lời giả khi tiếng nói kết thúc. Chưa kiểm: thân hàm hẹn giờ quyết định phát tiếp.
- **Cơ chế (Pipecat).** `MinWordsUserTurnStartStrategy`: ngưỡng `min_words` chỉ áp dụng khi bot đang nói (theo dõi bằng frame bot bắt đầu và dừng nói); khi bot im lặng, một từ là đủ. Từ được đếm theo khoảng trắng (tiếng Trung, Nhật đếm theo ký tự), và có thể dùng bản chép tạm (`use_interim` mặc định bật). Chưa đủ ngưỡng thì bỏ phần đã gom, không mở lượt.
- **Lyra.** `liva-native-core/src/webrtc/session.rs#TurnAudioBuffer::ingest` phát `Started` ngay khi VAD báo `SpeechStart`. `liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::ingest_mic_chunk` chuyển `Started` thành `on_vad_start` (khi cổng đánh thức đang mở). `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::handle_vad_start` gọi `cancel_active_operations` ngay, dù Lyra đang nói hay đang rảnh. `liva-native-core/src/webrtc/vad.rs#VadConfig::default` bật `fast_start_enabled` với `high_confidence_threshold` 0,85. Nghĩa là chỉ một khung `frame_size` 512 mẫu có độ tin cậy từ 0,85 đã đủ phát `SpeechStart`: 32 ms ở 16 kHz, tính từ hằng số. Không có ngưỡng thời lượng hay số từ, không có tạm dừng. Theo comment trong `spawn_tts_receiver`, AEC là tuỳ chọn, tắt mặc định. Chưa xác minh trên máy thật xem tiếng của chính Lyra qua loa có làm VAD phát `SpeechStart` hay không.
- **Áp dụng: Một phần, đề xuất mới R1-2.** Mượn hai điểm chung của hai nguồn: ngưỡng chỉ áp dụng **khi trợ lý đang nói**, và ngưỡng **thời lượng** (kiểu `min_duration` của LiveKit) đứng trước ngưỡng số từ. Ở Lyra: khi đang `LlmGenerating` hoặc `TtsSpeaking`, `SpeechStart` chưa huỷ ngay; chỉ huỷ khi tiếng nói kéo dài quá ngưỡng, hoặc khi `SpeechEnd` đến với đoạn âm thanh dài hơn ngưỡng. Lúc rảnh, hành vi giữ nguyên. Giá trị ngưỡng chốt bằng đo trên Lyra, không lấy 0,5 s của LiveKit. Ngưỡng **số từ** cần chạy STT tạm trong lúc LLM và TTS đang dùng CPU, nên để sau khi có số đo; với tiếng Việt, đếm theo khoảng trắng như Pipecat là đếm âm tiết. "Tạm dừng rồi phát tiếp" kiểu LiveKit cần client hỗ trợ, trong khi giao thức hiện chỉ có `OP_FLUSH`, nên bước đầu chỉ **hoãn huỷ**.

### 3.3 Phát hiện kết thúc lượt

- **Cơ chế.** LiveKit (`turn.py`): chế độ phát hiện `stt`, `vad`, `realtime_llm`, `manual` hoặc một bộ phát hiện tuỳ biến; endpointing mặc định chờ tối thiểu 0,5 s và tối đa 3,0 s (số của họ), có chế độ `dynamic` điều chỉnh độ chờ theo trung bình trượt. Pipecat (`src/pipecat/turns/user_stop/`) có nhiều chiến lược dừng lượt, gồm theo thời gian im lặng, theo bộ phân tích lượt và theo LLM; chưa mở từng file để xem mô hình cụ thể.
- **Lyra.** Đã có Smart Turn với ba tầng và một khoảng giữ cho các tiếng ngập ngừng của tiếng Việt: `liva-native-core/src/webrtc/turn_taking.rs` `ActiveTurnGate::evaluate_with_timing` (đã gỡ ở R55, `11da2489`; hằng `SLA_DEADLINE_MS` còn ở mức module) (thăm dò ở khung `DEFAULT_PROBE_FRAMES` = 6, hết hạn ở khung `DEFAULT_TIMEOUT_FRAMES` = 14, mỗi khung 32 ms theo `FRAME_DURATION_MS`), mô hình ở `liva-native-core/src/webrtc/turn_shadow.rs#SmartTurnClassifier::evaluate_turn`.
- **Áp dụng: Không cần mượn.** Lyra đã có cơ chế cùng họ. Bộ phát hiện chạy trên văn bản đòi STT tạm chạy liên tục, tốn CPU. Độ chờ `dynamic` chỉ cân nhắc khi có số đo tỷ lệ cắt lượt nhầm trên câu tiếng Việt.

### 3.4 Sinh trước khi chốt kết thúc lượt (preemptive generation)

- **Cơ chế (LiveKit).** `turn.py`: `preemptive_generation` mặc định bật nhưng **chỉ chạy LLM** sớm (`preemptive_tts` mặc định tắt), bỏ qua khi tiếng nói dài hơn 10 s, tối đa 3 lần mỗi lượt (số của họ). `agent_activity.py`: kết quả sinh trước chỉ được dùng khi bản chép cuối "tương đương" bản đã dùng (so từ, bỏ dấu câu, không phân biệt hoa thường) **và** chat context, danh sách công cụ, `tool_choice` giống hệt; không thì huỷ. Nó còn huỷ sớm khi bản chép tạm đã lệch.
- **Cơ chế (Pipecat).** `SpeculationGate` giữ lại đầu ra LLM của một lượt chưa chốt, thả ra khi người dùng dừng nói, và bỏ khi người dùng nói tiếp. Mixin STT bật tính năng này mặc định **tắt**; chính docstring của nó nói mỗi lần dự đoán tốn một lần suy luận, kể cả lần bị rút lại.
- **Lyra.** Có khung "SpeculativePrefill" ở mốc 140 ms (`liva-native-core/src/webrtc/turn_taking.rs` `ActiveTurnGate::new` đọc `LIVA_TURN_SPECULATIVE_MS`; đã gỡ ở R55, `11da2489`). `VoiceCoordinator::ingest_mic_chunk` chạy STT tạm và gửi kết quả tới `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::handle_speculative_prefill`. Hàm này chỉ lưu chuỗi vào trường `speculative_prompt`. Grep trong `liva-native-core/src` cho thấy trường đó chỉ được khai báo, gán và xoá, **không nơi nào đọc**. Tức là STT tạm chạy mà kết quả bị bỏ. Đây là code nối dây dở **[THIẾU]** và chưa có trong mục "Hạn chế đã biết" của tài liệu harness.
- **Áp dụng: Một phần, đề xuất mới R1-3 (có điều kiện).** Sinh trước cả câu trả lời không hợp với Lyra vì hai lẽ. (a) Chỉ có một engine sau mutex: lần sinh nhầm giữ khoá cho tới lần kiểm huỷ kế tiếp. (b) Trên CPU, mỗi lần sinh bị bỏ đi tốn đúng tài nguyên đang là nút thắt; Pipecat tắt mặc định vì cùng lý do chi phí. Ngược lại, **prefill trước** thì hợp, vì nút thắt là prefill. Cách làm: dùng bản STT tạm để prefill phần prompt sẽ không đổi (persona, lịch sử, và theo N10 là phần trước khối ký ức), không sinh token nào. Lượt thật sau đó dùng lại tiền tố chung như thường, nên không cần phép so "tương đương" của LiveKit: phần khác nhau tự bị prefill lại. Chỉ làm sau N10 và N18 (prefill phải huỷ được theo khúc), và chỉ khi số đo A.5 cho thấy phần đuôi phải prefill ở đầu lượt là đáng kể. Nếu số đo cho thấy không đáng, việc rẻ hơn là gỡ hẳn đường STT tạm cho khỏi tốn CPU.

## 4. OpenAI Codex CLI

Liên hệ N11 và N13.

### 4.1 Sự kiện vòng đời lượt

- **Cơ chế.** Trong `codex-rs/protocol/src/protocol.rs`, mỗi lượt có ba sự kiện. `TurnStarted` mang `turn_id`, thời điểm bắt đầu và kích thước cửa sổ ngữ cảnh của model. `TurnComplete` mang tin cuối của agent, lỗi (nếu có), `duration_ms` và `time_to_first_token_ms`. `TurnAborted` mang lý do thuộc tập đóng `TurnAbortReason` gồm `Interrupted`, `Replaced`, `ReviewEnded`, `BudgetLimited`, kèm lỗi tuỳ chọn và `duration_ms`.
- **Lyra.** Đường thoại mở và đóng một dòng sổ cho mỗi lượt: `liva-native-core/src/db/turn_ledger.rs#open_turn`, `liva-native-core/src/db/turn_ledger.rs#close_turn`, kết cục lấy từ `liva-native-core/src/agent/graph/turn_record.rs#map_turn_result` (`completed`, `aborted`, `error`). Lượt dở được đóng thành `interrupted` lúc khởi động (`liva-native-core/src/db/turn_ledger.rs#repair_open_turns`). Đường chat từ N11 ghi `aborted` vào `turn_telemetry`, nhưng chưa ghi `turn_ledger` (N13). Về lý do huỷ: `liva-native-core/src/agent/graph/turn_record.rs#classify_error` **đã** tách ba nhãn huỷ từ chuỗi lỗi: `session_cancelled` (đường thoại trả lỗi "session cancelled" khi `session_id` đổi), `user_cancelled` (engine trả lỗi "requested by user" khi vé bị huỷ; nơi duy nhất gọi `request_cancel` là lệnh `llm:cancel` trong `liva-native-core/src/commands/llm.rs`) và `cancelled_before_generation`. Nhưng `map_turn_result` gộp cả ba thành `(Aborted, None)`, nên cột `err_kind` của lượt `aborted` luôn trống. Đường chat cũng vậy: `liva-native-core/src/lib.rs#err_turn_outcome` trả `("aborted", None)`. Ngoài ra `session_cancelled` không tách được ngắt lời bằng giọng với đổi phiên vì cả hai đều đi qua việc đổi `session_id` (suy từ code, chưa lần hết mọi chỗ đổi `session_id`).
- **Áp dụng: Có, củng cố N11 và N13, thêm một điểm.** Lyra đã có tập kết cục đóng. Điểm đáng mượn là Codex **giữ lý do** của lượt bị huỷ thành một trường riêng có tập giá trị đóng, tách "bị ngắt" (`Interrupted`) với "bị lượt mới thay thế" (`Replaced`). Ở Lyra, ba trường hợp người dùng bấm dừng, ngắt lời bằng giọng và phiên đổi cần xử lý khác nhau: chỉ ngắt lời bằng giọng mới cần phần đã nghe của R1-1. Việc rẻ nhất là cho `map_turn_result` trả nhãn của `classify_error` vào `err_kind` khi kết cục là `Aborted`; tách ngắt lời với đổi phiên thì cần thêm một nguồn lý do ở chỗ đổi `session_id`. Đề xuất thêm vào nghiệm thu N13 ở mục 7.

### 4.2 Ghi lượt ra JSONL

- **Cơ chế.** `codex-rs/rollout/src/recorder.rs`: mỗi phiên là một file JSONL dưới thư mục phiên theo ngày; dòng đầu là thông tin phiên (`SessionMeta`), các dòng sau là từng mục (tin, sự kiện, mục đã nén, số token…). Một tác vụ Tokio riêng giữ file và nhận lệnh ghi qua kênh có giới hạn; `flush()` ghi phần chờ và đồng bộ xuống đĩa cho một số sự kiện.
- **Lyra.** SQLite: `turn_ledger` và checkpoint mã hoá của `liva-native-core/src/agent/graph.rs#StateGraph::run_internal`.
- **Áp dụng: Không (về định dạng).** Thiết kế D đã chọn SQLite qua một actor ghi, cùng mẫu "một tác vụ duy nhất giữ nơi ghi" với Codex nhưng ghi nguyên tử. Ý "lưu đủ để dựng lại đúng request" thì Lyra chưa có: prompt đã dựng không được lưu. Không đề xuất, vì prompt chứa ký ức truy hồi: lưu nó thì phải mã hoá và có chính sách giữ, là việc lớn hơn lợi ích hiện tại.

### 4.3 Nén ngữ cảnh

- **Cơ chế.** `codex-rs/core/src/compact.rs`: nén chạy theo lệnh người dùng hoặc tự động. Lõi gửi lịch sử kèm một prompt tóm tắt. Lịch sử mới gồm các mục được đánh dấu giữ lại, các tin user gần nhất trong ngân sách `COMPACT_USER_MESSAGE_MAX_TOKENS` (khoảng 20 000 token, hằng số của họ), rồi bản tóm tắt ở cuối; lời dặn gốc được chèn lại. Khi request vượt cửa sổ ngữ cảnh, lõi bỏ mục cũ nhất rồi thử lại.
- **Lyra.** Chỉ cắt, không tóm tắt: `liva-native-core/src/agent/state.rs#trim_messages` cắt theo bậc (N17), còn `liva-native-core/src/llm/prompt/dynamic_prompt.rs#DynamicPromptAssembler::compile_exact_budgeted_prompt` cắt theo token. Mỗi lượt được lưu thành ký ức dài hạn qua `liva-native-core/src/agent/graph/memory_scope.rs#persist_turn_scoped` trước khi cắt, nên phần bị cắt vẫn truy hồi được qua `recall_context_scoped` khi có model embedding.
- **Áp dụng: Không, trên đường nóng.** Một lần sinh tóm tắt trên CPU cộng thẳng vào độ trễ và giữ mutex. Bản tóm tắt còn thay phần đầu lịch sử, nên tiền tố đổi và phải prefill lại. RAG đã giữ được phần bị cắt. Tóm tắt lúc rảnh để sau, và chỉ xét khi có bằng chứng RAG không đủ.

### 4.4 Báo dùng token theo lượt

- **Cơ chế.** Sự kiện `TokenCount` mang `TokenUsageInfo`: số của lần gọi cuối, số cộng dồn và `model_context_window`. Mỗi bản ghi số token tách `input_tokens`, `cached_input_tokens` (phần đọc từ cache), `output_tokens` và vài trường khác.
- **Lyra.** `turn_telemetry` ghi `prompt_tokens` và `completion_tokens`. Số token dùng lại (`common_len` trong `generate_completion`, tương đương `cached_input_tokens`) và các lát bị cắt (`liva-native-core/src/llm/prompt/dynamic_prompt.rs#BudgetedPrompt`, trường `dropped_slice_ids`) chưa được ghi ở đâu: đó là A.5 của N10 và các cột trống của N13.
- **Áp dụng: Có, củng cố N10 và N13.** Thêm một điểm: ghi `n_ctx` của engine cùng với số token của lượt, như Codex ghi kích thước cửa sổ, để tính được tỷ lệ lấp đầy mà không phải đoán cấu hình lúc chạy.

## 5. OpenCode và Aider

### 5.1 Dọn kết quả công cụ cũ (OpenCode)

- **Cơ chế (bản `v1.0.0`).** `compaction.ts` có bước "prune" tách khỏi bước tóm tắt. Nó quét tin từ mới về cũ, bỏ qua các lượt user gần nhất, dừng khi gặp bản tóm tắt hoặc phần đã dọn. Kết quả công cụ cũ được cộng dồn số token ước lượng; phần nằm ngoài `PRUNE_PROTECT` = 40 000 token gần nhất được đánh dấu đã dọn, nhưng chỉ khi tổng phần dọn được vượt `PRUNE_MINIMUM` = 20 000 (hằng số của họ). Khi dựng prompt (`message-v2.ts`), nội dung phần đã dọn được thay bằng câu "[Old tool result content cleared]".
- **Cơ chế (tài liệu V2).** Trang compaction của V2 ghi V2 thay hành vi cắt đuôi và dọn của V1 bằng tóm tắt cộng một phần hội thoại gần nhất giữ nguyên (`keep.tokens`, mặc định 15 000 theo tài liệu). Trong phần giữ nguyên, kết quả công cụ dài bị rút ngắn. Bản tóm tắt có thể được viết trước ở nền.
- **Lyra.** Các nút công cụ trong `build_pipeline_graph` (`mcp_tool_exec`, `message_draft`, `tool_exec`) đẩy tin role `tool` vào lịch sử nguyên văn. Đọc code các nút đó không thấy trần độ dài nào. Tin `tool` nằm trong checkpoint và bị cắt như tin thường.
- **Áp dụng: Một phần, đề xuất mới R1-4.** Thay nội dung một tin cũ là đổi token ở giữa prompt, nên mọi thứ từ đó phải prefill lại, ngược với N10 và N17. OpenCode V1 giảm hại này bằng ngưỡng tối thiểu (chỉ dọn khi dọn được nhiều), tức mất cache theo từng đợt lớn chứ không theo từng tin. Có hai phần mượn được. (a) Đặt **trần độ dài lúc chèn** kết quả công cụ, như V2 rút ngắn kết quả dài: chỉ làm một lần, không bao giờ viết lại token đã nằm trong KV. (b) Nếu vẫn cần dọn tin cũ, chỉ dọn **đúng lúc** `trim_messages` cắt bậc, vì lúc đó tiền tố đã đổi rồi.

### 5.2 Tóm tắt lịch sử chạy nền (Aider)

- **Cơ chế.** `aider/history.py` (`ChatSummary`): khi phần lịch sử đã xong vượt ngân sách token, nó tách phần đầu và phần đuôi (đuôi khoảng nửa ngân sách), tóm tắt phần đầu, đệ quy nếu vẫn quá. Nó thử lần lượt các model trong danh sách được truyền vào. Trong `base_coder.py`, việc tóm tắt chạy trong một luồng riêng, và chỉ được thay vào nếu lịch sử **không đổi** kể từ lúc chụp. Chưa kiểm coder truyền model nào vào danh sách.
- **Áp dụng: Không.** Lyra có một engine và một mutex: luồng nền sẽ tranh khoá với lượt kế tiếp, và trên CPU nó tốn đúng tài nguyên đang là nút thắt. Ý "chỉ thay nếu lịch sử không đổi từ lúc chụp" thì đúng, nhưng chỉ cần khi có tóm tắt.

### 5.3 Sắp prompt phần tĩnh trước (Aider, OpenCode)

- **Cơ chế.** `aider/coders/chat_chunks.py`: prompt ghép theo thứ tự cố định gồm lời dặn hệ thống, ví dụ, file chỉ đọc, bản đồ repo, lịch sử đã xong, file đang sửa, tin hiện tại, lời nhắc cuối. Dấu cache đặt sau khối ví dụ (hoặc lời dặn hệ thống), sau bản đồ repo (hoặc file chỉ đọc) và sau file đang sửa; lịch sử, tin hiện tại và lời nhắc cuối không bao giờ có dấu. OpenCode `v1.0.0` (`transform.ts`): đặt dấu cache lên hai tin hệ thống đầu và hai tin cuối, chỉ với model Anthropic/Claude.
- **Lyra.** Persona đứng đầu và được warm-up. Nhưng ngay sau persona là ký ức, thứ đổi mỗi lượt (`liva-native-core/src/agent/graph/memory_scope.rs#memory_system_message`, chèn ở vị trí 1 trong `build_pipeline_graph`), rồi mới tới lịch sử: ngược nguyên tắc (hạn chế 8).
- **Áp dụng: Có, củng cố N10 nguyên trạng.** Aider đặt phần đổi theo từng lượt (lời nhắc) ở **cuối**, sau tin hiện tại: đúng hướng của thiết kế A khi chuyển ký ức vào lượt người dùng mới nhất. KV cục bộ không có "điểm đánh dấu cache": tiền tố chung theo token là cơ chế duy nhất, nên thứ tự các khối quyết định toàn bộ lợi ích.

### 5.4 Giữ cache nóng (Aider)

- **Cơ chế.** `base_coder.py`: một luồng nền gửi request `max_tokens = 1` với các tin có thể cache, mặc định khoảng mỗi 295 giây (số của họ, ngay dưới thời hạn 5 phút của cache phía nhà cung cấp), tối đa số lần cấu hình.
- **Lyra.** KV cục bộ không hết hạn theo thời gian. Nó chỉ mất khi bị ghi đè: lời gọi phụ như bộ chọn công cụ, tiến hoá hay thị giác (hạn chế 9, N18), tráo model (N15), hoặc nạp lại model.
- **Áp dụng: Không theo nghĩa đen.** Phần tương ứng ở máy cục bộ là "không để lời gọi phụ đè tiền tố persona", tức N18 (kỹ thuật 6) và R1-5. Củng cố N18.

## 6. Claude Code: chỉ tài liệu công khai

Chỉ dựa trên tài liệu và bài viết công khai ở mục 1 (5a–5d); không dùng, không giải nén, không trích mã nguồn gói npm.

### 6.1 Thứ tự prompt cho cache; thay đổi thì nối vào cuối

- **Nguyên tắc.** Tài liệu API (5c): cache khớp theo tiền tố theo thứ tự công cụ → system → messages, và đổi một tầng làm mất cache của tầng đó cùng mọi tầng sau. Tài liệu Claude Code (5d, trang `prompt-caching`) mô tả ba tầng: system prompt (kèm định nghĩa công cụ), ngữ cảnh dự án (CLAUDE.md, bộ nhớ tự động), rồi hội thoại. Điều đáng chú ý là cách giữ tiền tố. Chế độ lập kế hoạch, skill và đổi kiểu đầu ra được đưa vào dưới dạng **tin nối vào cuối**, không sửa system prompt. Sửa CLAUDE.md giữa phiên không có hiệu lực cho tới `/clear`, `/compact` hoặc khởi động lại. Luật từ chối có phạm vi hẹp được kiểm **lúc gọi công cụ**, không làm đổi danh sách công cụ trong prompt. Khi phải bỏ ảnh cũ, Claude Code bỏ **theo lô**, nên chỉ có một lượt chậm cho mỗi lô.
- **Lyra.** Ký ức chèn ở vị trí 1 (`build_pipeline_graph`), ngay sau persona. Chính sách công cụ được kiểm lại ngay trước khi chạy (`liva-native-core/src/llm/tool_calling.rs#execute_call`). Lịch sử bị cắt theo bậc (`liva-native-core/src/agent/state.rs#trim_messages`, N17).
- **Áp dụng: Có, củng cố N10, N12 và N17.** "Thay đổi thì nối vào cuối, không sửa phần đầu" là đúng thiết kế A. Kiểm quyền lúc gọi thay vì đổi danh sách công cụ trong prompt khớp với cách Lyra đã làm và với việc N10 bỏ lược đồ công cụ ở đường chat. Bỏ theo lô để mỗi lô chỉ mất cache một lần là đúng lý do của N17 cắt theo bậc.

### 6.2 Nén ngữ cảnh

- **Nguyên tắc.** Bài 5a: khi gần đầy cửa sổ, tóm tắt lịch sử rồi mở cửa sổ mới từ bản tóm tắt; dọn kết quả công cụ không còn cần là dạng nén nhẹ nhất. Tài liệu Claude Code (trang `context-window`): `/compact` thay hội thoại bằng bản tóm tắt có cấu trúc; phần tĩnh (CLAUDE.md gốc dự án, bộ nhớ tự động) được **nạp lại từ đĩa** chứ không tóm tắt. Trang `prompt-caching` ghi nén làm mất cache của tầng hội thoại.
- **Áp dụng: Một phần.** Phần nhẹ (trần và dọn kết quả công cụ) đã có trong R1-4. Phần tóm tắt thì không, lý do như 4.3. Ý "phần tĩnh nạp lại nguyên văn, chỉ phần động bị nén" khớp với việc Lyra giữ persona làm tiền tố cố định.

### 6.3 Ghi nhớ bằng file

- **Nguyên tắc.** Trang `memory`: CLAUDE.md ở các phạm vi dự án, người dùng, tổ chức được nạp vào mọi phiên; bộ nhớ tự động nạp tối đa 200 dòng đầu hoặc 25 KB của `MEMORY.md` (giới hạn của họ). CLAUDE.md ở thư mục con và luật có `paths:` chỉ nạp khi cần. Bài 5a mô tả việc agent ghi chú có cấu trúc ra ngoài cửa sổ ngữ cảnh rồi đọc lại khi cần.
- **Lyra.** Ký ức dài hạn trong SQLite, truy hồi qua RAG (`liva-native-core/src/agent/graph/memory_scope.rs#recall_context_scoped`). Vault Markdown đọc qua công cụ `read_markdown`/`search_vault` khi bật gọi công cụ.
- **Áp dụng: Không, cho phần "nạp file cố định vào đầu prompt".** Khối đó phải nằm trong tiền tố đã warm-up, đổi file là phải warm-up lại. Với `n_ctx` 4096, persona đã chiếm phần lớn ngân sách (hạn chế 4), nên không còn chỗ cho thêm một khối tĩnh. Ý "ghi chú ra ngoài rồi đọc lại khi cần" thì Lyra đã có ở dạng RAG.

### 6.4 Cô lập ngữ cảnh bằng agent con

- **Nguyên tắc.** Trang `sub-agents`: agent con chạy với cửa sổ ngữ cảnh và system prompt riêng, chỉ trả bản kết quả cho agent chính. Bài 5a nêu agent con có thể dùng hàng chục nghìn token khi tìm, nhưng trả về bản tóm gọn khoảng 1 000–2 000 token (số của họ). Trang `prompt-caching`: agent con có cache riêng, còn "fork" thừa kế nguyên tiền tố của cha nên đọc được cache của cha.
- **Áp dụng: Không.** Lyra có một engine. Cô lập ngữ cảnh ở mức KV nghĩa là một chuỗi riêng, tức cách đầy đủ của kỹ thuật 6 (N18); "fork thừa kế tiền tố" tương ứng việc chép chuỗi KV (`copy_kv_cache_seq`), đã nằm trong N18. Agent con chạy nối tiếp trên CPU thì nhân độ trễ lên.

### 6.5 Nạp ngữ cảnh đúng lúc; bắt đầu từ workflow đơn giản

- **Nguyên tắc.** Bài 5a khuyên giữ định danh nhẹ (đường dẫn, truy vấn đã lưu, link) và chỉ nạp nội dung khi cần, đổi lại tốc độ chậm hơn truy hồi tính sẵn. Bài 5b khuyên tìm giải pháp đơn giản nhất và chỉ tăng độ phức tạp khi cần; trong các mẫu workflow có "routing": phân loại đầu vào rồi chuyển sang một nhánh chuyên biệt, hợp khi các loại đầu vào tách bạch và phân loại được chính xác bằng LLM hoặc bộ phân loại truyền thống.
- **Lyra.** `liva-native-core/src/agent/graph/intent.rs#route_intent` là bộ định tuyến bằng bảng từ khoá, đúng mẫu routing với bộ phân loại truyền thống. Mục 2 của đề xuất harness (định tuyến lát prompt) là "nạp đúng lúc" ở mức lát prompt.
- **Áp dụng: Có ở dạng định tuyến tất định, củng cố mục 2 của đề xuất harness. Không ở dạng agent tự gọi công cụ để lấy ngữ cảnh**, vì mỗi lần như vậy thêm một lần sinh trên CPU.

### 6.6 Quyền và hook

- **Nguyên tắc.** Luật quyền được xét theo thứ tự từ chối → hỏi → cho phép, luật khớp đầu tiên quyết định; một luật từ chối ở bất kỳ phạm vi cấu hình nào đều thắng. Hook (trang `hooks`) là lệnh do người dùng cấu hình, chạy ở các mốc vòng đời (trước và sau công cụ, khi gửi prompt, khi dừng, trước và sau khi nén…). Hook chặn được hành động (mã thoát 2 hoặc trả quyết định "deny"), nhưng **không** cho phép được một lời gọi mà hệ thống quyền đã chặn.
- **Lyra.** `liva-native-core/src/llm/tool_calling.rs#ExecPolicy::for_tool` (`auto`/`ask`/`block`). `liva-native-core/src/llm/tool_calling.rs#execute_call` kiểm lại chính sách ngay trước khi chạy, và `liva-native-core/src/llm/tool_calling.rs#guard_direct_call` bảo vệ đường gọi công cụ trực tiếp.
- **Áp dụng: Một phần.** Phần quyền: Lyra đã có cơ chế tương đương, và nguyên tắc "mọi lớp phụ chỉ được siết thêm, không được nới" nên giữ khi thêm lớp mới (ví dụ cặp sự kiện hỏi/quyết định của N13). Phần hook chạy lệnh do người dùng cấu hình: không, vì nó mở một bề mặt thực thi mới cho một trợ lý nghe lệnh bằng giọng. Mốc vòng đời tất định viết trong code thì Lyra đã có (`turn_ledger`).

## 7. Bảng tổng hợp

"Củng cố" nghĩa là nguồn ngoài dùng cùng cơ chế và không đổi thiết kế đã có. "Đề xuất mới" là việc chưa có hàng N; người điều phối quyết định có thêm vào lộ trình hay không. Mọi điều kiện nghiệm thu chỉ nói về hành vi của Lyra.

| Cơ chế | Nguồn | Hàng N hoặc đề xuất | Nghiệm thu kiểm chứng được | Rủi ro |
|---|---|---|---|---|
| Thứ tự prompt: phần tĩnh trước, phần đổi theo lượt nối vào cuối | llama.cpp (2.1), Aider/OpenCode (5.3), Claude Code (6.1) | Củng cố N10, N12 | Như N10 và N12 hiện có | Không thêm |
| Dừng có lý do khi chạm `n_ctx`, không âm thầm dời; giữ `n_keep` khi dời | llama.cpp (2.3) | Đã có ở N14 | Không có gì mới | Không thêm |
| Cắt lịch sử theo lô để mỗi lô chỉ mất cache một lần | Claude Code (6.1), OpenCode V1 (5.1) | Củng cố N17 | Không có gì mới | Không thêm |
| Prefill theo khúc, kiểm huỷ giữa khúc, giữ phần đã tính | llama.cpp (2.5) | Củng cố N18; N11 đã xong nên hết phụ thuộc | Như N18, thêm: huỷ giữa prefill thì `last_tokens` bằng đúng phần đã decode, và lượt sau dùng lại phần đó (test với engine giả lập hoặc log số token dùng lại) | Như N18 |
| Lưu KV ra file trong thư mục cố định, tên file do lõi dựng | llama.cpp (2.4) | Củng cố N16, thêm một điều kiện | Thêm vào N16: đường dẫn file KV chỉ dựng từ thư mục dữ liệu của lõi và khoá băm; test với khoá chứa `..` hoặc dấu phân cách vẫn cho đường dẫn nằm trong thư mục đó; không lệnh IPC nào nhận tên file | Thấp |
| Dùng lại khúc KV sau chỗ lệch bằng cách dời | llama.cpp (2.2) | Không thành hàng; dự phòng nếu N10 không đủ | Không áp dụng | llama.cpp tự tắt với model không dời được và đa phương thức, tức trường hợp Qwen3-VL; KV `Q8_0` dời không khớp từng bit (theo đề xuất harness, kỹ thuật 7) |
| Lý do huỷ trong tập đóng, ghi thành trường riêng | Codex (4.1) | Củng cố N13, thêm một điều kiện | Thêm vào N13: (1) `map_turn_result` không còn bỏ nhãn của `classify_error` với lượt `aborted`: test cho `session_cancelled`, `user_cancelled`, `cancelled_before_generation` thấy `err_kind` tương ứng trong `turn_ledger`; (2) tách ngắt lời bằng giọng với đổi phiên, có test cho từng loại | Thấp. Hiện `err_kind` trống nghĩa là "không lỗi"; ghi nhãn cho `aborted` đổi quy ước đó, phải ghi rõ trong tài liệu harness và kiểm truy vấn nào đang lọc theo `err_kind IS NULL` |
| Báo số token theo lượt kèm kích thước cửa sổ và số token đọc từ cache | Codex (4.4) | Củng cố N10 (A.5) và N13 | Thêm vào A.5: log mỗi lượt có `n_ctx` cạnh số token prompt, dùng lại và sinh | Không đáng kể |
| **R1-1** Lịch sử chỉ chứa phần người dùng đã nghe khi bị ngắt lời | Pipecat, LiveKit (3.1) | Đề xuất mới; liên quan N11, N13 (`partial_reply`), thiết kế B | (0) Trước khi sửa: một test đồ thị tái hiện hiện trạng suy từ code (lượt bị huỷ sau nút `router` để lại checkpoint không có tin `assistant` nào cho lượt đó). Test không tái hiện được thì sửa lại mô tả ở 3.1 trước khi làm tiếp. (1) Hàm thuần: cho danh sách mệnh đề kèm `seq_id` cuối và mốc đã phát, trả đúng phần đã nghe; có test. (2) Test đồ thị: lượt bị ngắt sau k ≥ 1 mệnh đề thì checkpoint có tin `assistant` gồm đúng k mệnh đề; k = 0 thì không thêm tin `assistant`. (3) Cờ bị ngắt lưu ngoài nội dung tin (trạng thái hoặc `turn_ledger`), nội dung tin không chứa chữ đánh dấu. (4) `turn_ledger.partial_reply` có giá trị, đã cắt độ dài hoặc mã hoá theo N13 | Không có `OP_ACK_PLAYING` thì cận trên mức "đã vào hàng đợi loa" đánh giá cao phần đã nghe. Đọc `OP_ACK_PLAYING` cần sửa `liva-ui`. Không có dấu trong nội dung thì model không biết mình bị ngắt; có nên báo cho model hay không là quyết định riêng, cả hai nguồn đều không chèn dấu vào nội dung |
| **R1-2** Ngưỡng thời lượng trước khi coi là ngắt lời, chỉ khi trợ lý đang nói | LiveKit, Pipecat (3.2) | Đề xuất mới | (1) Test actor: đang `TtsSpeaking`, `SpeechStart` rồi `SpeechEnd` với âm thanh ngắn hơn ngưỡng thì `session_id` không đổi và TTS chạy tiếp; dài hơn ngưỡng thì huỷ như cũ. (2) Lúc `Idle`, hành vi không đổi. (3) `verify_duplex` vẫn qua. (4) Đo độ trễ từ `SpeechStart` tới `OP_FLUSH` trước và sau bằng `tracing`. Giá trị ngưỡng chốt sau khi đo trên Lyra, chưa có số | Ngắt lời thật chậm thêm đúng bằng ngưỡng. Khi AEC tắt, tiếng của chính Lyra có thể vượt ngưỡng; điều này không làm tình hình tệ hơn hiện nay |
| **R1-3** Prefill trước từ bản STT tạm, không sinh trước | LiveKit, Pipecat (3.4, chỉ lấy ý); khung `SpeculativePrefill` có sẵn của Lyra | Đề xuất mới; chỉ làm sau N10, N18 và số đo A.5 | (1) Log cho thấy số token phải prefill sau `stt_done` giảm trên cùng bộ câu. (2) Bản STT tạm khác bản cuối thì câu trả lời vẫn đúng, chỉ phần tiền tố chung được dùng lại. (3) Người dùng nói tiếp thì prefill trước dừng trong khoảng một khúc. (4) p50 `stt_done` → `first_token` trên CPU không tăng | Giữ mutex đúng lúc lượt thật tới (cần N18). Tranh CPU với STT cuối. Nếu số đo cho thấy không đáng thì thay bằng việc gỡ STT tạm |
| **R1-4** Trần độ dài kết quả công cụ lúc chèn; chỉ dọn kết quả cũ lúc cắt bậc | OpenCode (5.1), bài 5a (6.2) | Đề xuất mới; liên quan N17, N10 | (1) Test: kết quả dài hơn trần bị cắt đúng ranh giới ký tự UTF-8, kèm dấu đã cắt. (2) Test: không có lần cắt bậc nào thì prompt lượt N+1 bắt đầu bằng trọn prompt lượt N (dùng chung test tiền tố của N10). (3) Giá trị trần chốt sau khi đo độ dài kết quả công cụ thật, chưa có số | Cắt mất thông tin model cần. Mức rủi ro thấp vì mỗi lượt có tối đa một công cụ |
| **R1-5** Chụp KV tiền tố persona vào RAM trước lời gọi phụ, nạp lại sau | llama.cpp (2.6) | Đề xuất mới; một cách làm cho kỹ thuật 6 của N18 | (0) Trước khi làm: đo trên cùng máy thời gian `state_seq_get` + `state_seq_set` cho tiền tố persona so với warm-up lại persona; chỉ làm tiếp nếu nhanh hơn rõ. (1) Test với engine thật hoặc giả lập: sau một lời gọi phụ, `last_tokens` của chuỗi chính bằng đúng dãy token persona đã chụp, và lượt chat kế tiếp có số token dùng lại không nhỏ hơn độ dài persona. (2) Trạng thái chụp bị bỏ khi model, persona hoặc kiểu KV đổi (cùng khoá với N16) | Tốn RAM bằng kích thước KV của persona. Nạp nhầm trạng thái của model khác cho kết quả sai mà không báo lỗi, nên phải dùng chung khoá với N16 |

Ngoài bảng: `speculative_prompt` được gán mà không ai đọc (3.4), barge-in không có ngưỡng (3.2), và lượt bị ngắt không để lại tin `assistant` nào trong checkpoint (3.1, suy từ code). Thêm vào đó là việc `map_turn_result` bỏ nhãn lý do huỷ (4.1). Đây là hiện trạng, nên ghi vào mục "Hạn chế đã biết" của [tài liệu harness](../01-kien-truc/05-harness-va-system-prompt.md). Việc R1 không được sửa file đó: **người điều phối cần giao một việc riêng** để ghi bốn điểm này.

## 8. Không nên mượn

- **Nhiều slot song song, chọn slot theo độ giống prompt** (llama.cpp, `--slot-prompt-similarity`): chỉ có lợi khi phục vụ nhiều chuỗi cùng lúc. Lyra có một mutex, mỗi lúc một lượt, và trên CPU các chuỗi song song chia nhau cùng số nhân.
- **Giữ cache nóng bằng request định kỳ, điểm đánh dấu cache, thời hạn cache 5 phút/1 giờ** (Aider 5.4, OpenCode 5.3, tài liệu prompt caching 5c): chỉ có nghĩa với prompt cache phía nhà cung cấp, nơi cache hết hạn theo thời gian và có giới hạn số điểm đánh dấu. KV cục bộ chỉ mất khi bị ghi đè.
- **Tóm tắt lịch sử bằng model** (Codex 4.3, OpenCode V2 5.1, Aider 5.2, `/compact` của Claude Code 6.2): trên đường nóng thì thêm một lần sinh CPU và đổi tiền tố; chạy nền thì tranh mutex.
- **Agent con, cô lập ngữ cảnh bằng một lượt model riêng** (Claude Code 6.4): một engine, chạy nối tiếp sẽ nhân độ trễ.
- **Sinh trước cả câu trả lời** (LiveKit 3.4): lần sinh nhầm giữ mutex và đốt CPU; chỉ lấy ý prefill trước (R1-3).
- **Bộ phát hiện kết thúc lượt chạy trên văn bản STT liên tục** (LiveKit 3.3): cần STT tạm liên tục, trong khi Lyra đã có Smart Turn trên âm thanh.
- **Tạm dừng phát rồi phát tiếp sau ngắt lời giả** (LiveKit 3.2): cần client hỗ trợ tạm dừng, giao thức hiện chỉ có `OP_FLUSH`; để sau R1-2.
- **Hook chạy lệnh do người dùng cấu hình** (Claude Code 6.6): mở bề mặt thực thi mới cho một trợ lý nghe lệnh bằng giọng.
- **Ghi lượt ra JSONL** (Codex 4.2): SQLite qua actor ghi đã đủ và nguyên tử.
- **Nạp file bộ nhớ cố định vào đầu prompt** (Claude Code 6.3): không còn chỗ trong 4096 token, và đổi file là mất warm-up.
- **Dời KV để dùng lại khúc sau chỗ lệch** (llama.cpp `--cache-reuse`, 2.2): chỉ để dự phòng, không làm trước N10.

## 9. Điều chưa kiểm

1. Mọi tên hàm, tên trường và hằng số của nguồn ngoài lấy từ bản tóm lược của công cụ đọc web, không phải đọc nguyên văn từng dòng (xem đoạn "Cách đọc nguồn" ở đầu). Trước khi trích một hằng số làm căn cứ cho thiết kế, nên mở lại đúng file đó.
2. Mã nguồn đọc ở nhánh mặc định, không ghim commit; nhánh có thể đã đổi sau ngày đọc. OpenCode đọc mã ở thẻ `v1.0.0`; hành vi hiện tại (V2) chỉ lấy từ tài liệu.
3. Các điểm cụ thể chưa kiểm, đã ghi tại chỗ: llama.cpp gửi task huỷ khi client ngắt kết nối từ đâu (2.5) và cách chọn mục prompt cache trong RAM để nạp lại (2.6); Pipecat có giữ frame chữ tới khi audio phát xong hay không (3.1); LiveKit có đưa cờ `interrupted` vào prompt hay không (3.1) và thân hàm phát tiếp sau ngắt lời giả (3.2); mô hình cụ thể trong các chiến lược dừng lượt của Pipecat (3.3); Aider truyền model nào cho bước tóm tắt (5.2).
4. Thứ tự luật quyền của Claude Code (6.6) lấy từ kết quả tìm kiếm giới hạn trong code.claude.com, vì trang `permissions` quá dài để đọc trọn bằng công cụ của phiên.

## Liên quan

- [Đề xuất cho harness LLM và system prompt](./02-de-xuat-harness-va-prompt.md): thiết kế A–E, kỹ thuật ở mục 3.8, đối chiếu với DeepSeek Harness
- [Harness LLM và system prompt](../01-kien-truc/05-harness-va-system-prompt.md): hiện trạng và "Hạn chế đã biết"
- [Lộ trình và việc còn mở](./01-lo-trinh.md): hàng N10–N18
- [Mô hình actor và vòng một lượt hội thoại](../01-kien-truc/02-nguyen-ly-cognitive-actor.md)
- [Crate liva-native-core](../02-thanh-phan/01-liva-native-core.md): đường ống thoại
