---
title: "Nghiên cứu: LLM nhỏ cho trợ lý giọng nói tiếng Việt trên CPU"
updated: 2026-11-30
commit: 79907642
status: living
covers:
  - data/models-manifest.json
  - data/liva-config.json
  - liva-native-core/src/paths.rs
  - liva-native-core/src/boot.rs
  - liva-native-core/src/llm/engine.rs
  - liva-native-core/src/llm/prompt/mod.rs
  - liva-native-core/src/llm/tool_calling.rs
  - liva-native-core/src/llm/expert_governor.rs
  - liva-native-core/src/bin/model_compare.rs
---

# Nghiên cứu: LLM nhỏ cho trợ lý giọng nói tiếng Việt trên CPU

Tài liệu này so sánh các LLM nhỏ đã tinh chỉnh theo chỉ dẫn (khoảng 5B tham số trở xuống, cộng vài ứng viên cho vai expert) để chạy bằng llama.cpp trên CPU ở GGUF 4–5 bit, cho một trợ lý **giọng nói** tiếng Việt. Câu hỏi cần trả lời: giữ hay đổi router `gemma-4-E4B` và expert `gemma-4-12B` mà Lyra đang dùng. Đề xuất mang tên tạm `R4-1`…`R4-6` và **chưa** được thêm vào [lộ trình](./01-lo-trinh.md).

**Cách đọc nguồn và giới hạn.** Mọi nguồn ngoài được đọc ngày 30/11/2026 qua công cụ đọc web của phiên làm việc (WebFetch, WebSearch). Công cụ này trả **bản tóm lược do model sinh**, không trả nguyên văn; tên trường và con số dưới đây lấy từ bản tóm lược và chưa so từng dòng với trang gốc. Model card đọc ở nhánh mặc định tại ngày đọc, không ghim commit. **Mọi con số của nguồn ngoài là số của họ** (bộ đánh giá, harness, chế độ suy nghĩ, máy của họ), không phải số đo trên Lyra; số từ hai harness khác nhau không so trực tiếp được. Không đọc được mã llama.cpp đóng gói trong crate `llama-cpp-sys-2` 0.1.156 trong đợt này (thư mục registry của Cargo nằm ngoài quyền đọc của phiên), nên mọi khẳng định về việc bản llama.cpp của Lyra có hỗ trợ một kiến trúc hay không đều ghi "chưa kiểm". Phần "Lyra" đối chiếu với code ở `79907642` bằng grep và đọc trực tiếp. Không giấy phép nào được đọc ở mức văn bản pháp lý đầy đủ; tên giấy phép lấy từ thẻ model. Đây không phải ý kiến pháp lý. Chưa chạy model nào trong đợt này.

## 1. Nguồn

| # | Nguồn | URL đã đọc | Giấy phép (theo trang) | Loại | Ngày đọc |
|---|---|---|---|---|---|
| G1 | Gemma 4 model card (Google) | https://gemma.ai/models/gemma-4/model-card/ (địa chỉ cũ https://ai.google.dev/gemma/docs/core/model_card_4 trả 301 tới đây) | Apache-2.0 | Model card | 30/11/2026 |
| G2 | LiteRT-LM, trang Gemma 4 (bảng hiệu năng thiết bị) | https://developers.google.com/edge/litert-lm/models/gemma-4 | Tài liệu công khai; runtime là LiteRT-LM, **không phải llama.cpp** | Tài liệu chính thức | 30/11/2026 |
| G3 | Unsloth, `gemma-4-E4B-it-qat-GGUF` | https://huggingface.co/unsloth/gemma-4-E4B-it-qat-GGUF | Apache-2.0 | Thẻ GGUF | 30/11/2026 |
| G4 | Unsloth, `gemma-4-E2B-it-qat-GGUF` | https://huggingface.co/unsloth/gemma-4-E2B-it-qat-GGUF | Apache-2.0 | Thẻ GGUF | 30/11/2026 |
| G5 | Unsloth, `gemma-4-26B-A4B-it-GGUF` | https://huggingface.co/unsloth/gemma-4-26B-A4B-it-GGUF | Apache-2.0 | Thẻ GGUF | 30/11/2026 |
| Q1 | Qwen3.5-4B (có bảng so với 9B) | https://huggingface.co/Qwen/Qwen3.5-4B | Apache-2.0 | Model card | 30/11/2026 |
| Q2 | Qwen3.5-2B (có bảng so với 0.8B) | https://huggingface.co/Qwen/Qwen3.5-2B | Apache-2.0 | Model card | 30/11/2026 |
| L1 | Llama-3.2-3B-Instruct (Meta) | https://huggingface.co/meta-llama/Llama-3.2-3B-Instruct | Llama 3.2 Community License | Model card | 30/11/2026 |
| P1 | Phi-4-mini-instruct (Microsoft) | https://huggingface.co/microsoft/Phi-4-mini-instruct | MIT | Model card | 30/11/2026 |
| V1 | Bảng xếp hạng VMLU (Zalo AI, JAIST) | https://vmlu.ai/leaderboard | Bảng số liệu; chưa kiểm điều khoản | Bảng xếp hạng | 30/11/2026 |
| V2 | SEA-HELM, bảng tiếng Việt (AI Singapore), trang ghi "Data last updated Nov 24, 2026" | https://leaderboard.sea-lion.ai/detailed/VI | Bảng số liệu; chưa kiểm điều khoản | Bảng xếp hạng | 30/11/2026 |
| V3 | AI Singapore, bài giới thiệu SEA-LION v4.5 (20/05/2026) | https://sea-lion.ai/blog/introducing-the-sea-lion-v4-5-suite-agentic-power-and-speed/ | Bài không ghi giấy phép | Bài của nhà phát triển | 30/11/2026 |
| V4 | `aisingapore/Gemma-SEA-LION-v5-E2B` | https://huggingface.co/aisingapore/Gemma-SEA-LION-v5-E2B | MIT | Model card | 30/11/2026 |
| V5 | `aisingapore/Nemotron-SEA-LION-v5-E4B` và bản GGUF chính chủ | https://huggingface.co/aisingapore/Nemotron-SEA-LION-v5-E4B, https://huggingface.co/aisingapore/Nemotron-SEA-LION-v5-E4B-GGUF | MIT | Model card, thẻ GGUF | 30/11/2026 |
| V6 | `nvidia/NVIDIA-Nemotron-3.5-Bolt-E4B-BF16` (gốc của V5) | https://huggingface.co/nvidia/NVIDIA-Nemotron-3.5-Bolt-E4B-BF16 | OpenMDW-1.1; thẻ ghi phần Gemma 4 vẫn theo Apache-2.0 | Model card | 30/11/2026 |
| V7 | `zinzinmit/Qwen3.5-4B-InstructTool` (bản tinh chỉnh tiếng Việt cho gọi tool) | https://huggingface.co/zinzinmit/Qwen3.5-4B-InstructTool | Apache-2.0 | Model card | 30/11/2026 |
| K1 | Gist "Multilingual Wikipedia and Source Code Tokenizer Efficiency Comparison" (trang ghi hoạt động cuối 13/10/2026) | https://gist.github.com/saturnsky/27b3284c251983df34fa7f15ce8a86c6 | Không ghi giấy phép | Thí nghiệm cá nhân | 30/11/2026 |
| C1 | llama.cpp PR #19504 "ggml: add GATED_DELTA_NET op" (merge 07/03/2026) | https://github.com/ggml-org/llama.cpp/pull/19504 | MIT | PR | 30/11/2026 |
| C2 | llama.cpp issue #22384 "server: fix context checkpoint restore for hybrid/recurrent models (DeltaNet/Mamba)" (mở và đóng 26/04/2026) | https://github.com/ggml-org/llama.cpp/issues/22384 | MIT | Issue | 30/11/2026 |

Không đọc được hoặc không dùng: trang kết quả MetriLLM cho Qwen3.5-4B trên i5-10400 (404); trang llm-benchmark.de có số CPU cho gemma-4-E4B nhưng nhãn biểu đồ hỏng, không biết là prefill hay sinh, nên không dùng. Không tìm được thẻ Hugging Face của "SEA-LION v5 (Qwen) 9B" (chỉ có một trang tổng hợp bên thứ ba), nên giấy phép của nó chưa kiểm. Không tìm được bảng nào đo **số token trên mỗi từ tiếng Việt** cho các tokenizer đang xét; K1 chỉ có tổng số token trên một bộ văn bản.

## 2. Hiện trạng của Lyra

### 2.1 Model đang dùng

- **Router:** `liva-native-core/src/paths.rs#DEFAULT_ROUTER_MODEL` là `gemma-4-E4B-it-qat-GGUF/gemma-4-E4B-it-qat-UD-Q4_K_XL.gguf`; `data/liva-config.json` (khoá `ai.routerModel`) trỏ cùng file. Trong `data/models-manifest.json`, file này thuộc nhóm `chat` (bắt buộc, profile `minimal`), 4 215 695 776 byte, URL ghim commit, có `sha256`. Cỡ này khớp con số 4,22 GB của bản `UD-Q4_K_XL` trên G3.
- **Vision:** projector `gemma-4-E4B-it-qat-GGUF/mmproj-F16.gguf` (nhóm `vision`, profile `full`, 990 372 672 byte), đọc qua `liva-native-core/src/paths.rs#configured_mmproj_path`. Manifest ghi projector phải lấy từ **cùng** repo QAT. Nghĩa là đổi router sang một file khác thì vision chỉ còn chạy nếu có projector khớp với model đó.
- **Router thay thế đã có sẵn:** Qwen3-VL-2B-Instruct Q4_K_M (nhóm `chat-alt`, profile `none`, 1 107 410 624 byte) cùng projector F16 (nhóm `vision-alt`, 819 395 232 byte). Đây là router cũ trước 02/08/2026.
- **Expert:** `liva-native-core/src/paths.rs#DEFAULT_EXPERT_MODEL` là `gemma-4-12B-it-qat-UD-Q4_K_XL.gguf`, đọc qua `liva-native-core/src/paths.rs#configured_expert_model_path`. **Không có trong manifest** (grep `12B` trong `data/models-manifest.json` không ra kết quả), đúng như [mô hình AI và tài nguyên](../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md) đã ghi. Đổi giữa router và expert do `liva-native-core/src/llm/expert_governor.rs#ExpertSwapGovernor::evaluate_swap` quyết định theo độ khó; comment của `ModelRole` mô tả router "2B-4B" và expert "12B+".

### 2.2 Tham số chạy

- `n_ctx` đọc từ `LIVA_LLM_N_CTX`, mặc định 4096, trong `liva-native-core/src/boot.rs#build_app_state`. Phần chừa cho câu trả lời là `liva-native-core/src/llm/engine.rs#RESERVE_FOR_COMPLETION` = 512 token.
- `liva-native-core/src/llm/engine.rs#LlamaRouterManager::load_engine_blocking` dựng context với KV `Q8_0` cho cả K và V, `n_batch` = `n_ctx`, số luồng sinh và prefill bằng nhau.
- Số luồng mặc định `liva-native-core/src/llm/engine.rs#default_llm_threads` là nửa số luồng logic, kẹp 4–8. Comment trên hàm có bảng đo ngày 10/10/2026 trên i5-14600KF (6 lõi P + 8 lõi E), gemma-4-E4B Q4_K_XL chạy CPU, **prefill 2 220 token**: 8 luồng mất 51,1 s, 4 luồng 69,4 s. Tính từ hai số đó: khoảng 43 token/s prefill ở 8 luồng. Đây là số duy nhất trong repo về prefill gemma-4-E4B trên CPU x86, và nó cho thấy vì sao số token của prompt quyết định độ trễ lượt đầu (mục 4).
- Số đo lưu trữ (không phải nguồn sự thật hiện hành, đo bằng CUDA chứ không phải CPU): khi đổi router ngày 02/08/2026, [`05-nang-cap-toan-dien.md`](../99-luu-tru/bao-cao-lich-su/05-nang-cap-toan-dien.md) ghi `model_compare` cho thông lượng text 167,8 tok/s (Qwen3-VL-2B) và 75,6 tok/s (gemma-4-E4B), số token ảnh mỗi màn hình 2 279 và 513.

### 2.3 Định dạng prompt: Lyra tự dựng, chỉ nhận ba họ

- Lyra **không** chạy chat template Jinja trong GGUF. `liva-native-core/src/llm/engine.rs#LlamaRouterManager::swap_model` và `liva-native-core/src/llm/engine.rs#LlamaRouterManager::load_engine_blocking` đọc metadata `tokenizer.chat_template` rồi đặt hai cờ `liva-native-core/src/llm/prompt/mod.rs#CHATML` (template chứa `<|im_start|>`) và `liva-native-core/src/llm/prompt/mod.rs#GEMMA4_MARKERS` (chứa `<|turn>`). `liva-native-core/src/llm/prompt/mod.rs#compile_prompt` chọn `compile_chatml_prompt` hoặc `compile_gemma_prompt`.
- Hệ quả đọc từ code: mọi template **khác** ba họ đó (Llama 3 dùng `<|start_header_id|>`, Phi-4-mini dùng `<|system|>`/`<|user|>`/`<|assistant|>` theo P1) rơi vào nhánh cuối, tức bị dựng theo kiểu `<start_of_turn>` của Gemma cũ. Comment trên `liva-native-core/src/llm/tool_calling.rs#compile_selection_prompt` ghi một phép đo 26/07/2026: prompt không đúng template làm gemma-4-E4B trả chuỗi rỗng cho cả 13 câu của bộ thử. Vậy Llama hay Phi muốn chạy trong Lyra phải có thêm một nhánh dựng prompt, không chỉ đổi đường dẫn file.
- `compile_gemma_prompt` gộp các tin `system` đầu vào lượt `user` đầu tiên. G1 ghi Gemma 4 bật chế độ suy nghĩ bằng token `<|think|>` ở đầu system prompt; Lyra không chèn token đó (grep `<|think|>` trong `liva-native-core/src/llm/` không ra kết quả), nên suy từ code: router đang chạy **không** suy nghĩ. Chưa kiểm hành vi này với các bản tinh chỉnh có thinking bật mặc định trong template (V5, V6, Q1).

### 2.4 Gọi tool: hợp đồng riêng của Lyra, tắt mặc định

- Vòng LLM chọn tool tắt mặc định: `liva-native-core/src/llm/tool_calling.rs#enabled` đọc `LIVA_TOOL_CALLING`, mặc định `false`. Nhãn: **[MỘT PHẦN]**.
- Khi bật, `liva-native-core/src/llm/tool_calling.rs#render_selection_prompt` liệt kê tool đánh số (tối đa `liva-native-core/src/llm/tool_calling.rs#DEFAULT_TOP_K` = 11) và đòi đúng hai dòng `TOOL:`/`ARGS:`; `liva-native-core/src/llm/tool_calling.rs#select_tool` ép output bằng ngữ pháp GBNF từ `liva-native-core/src/llm/tool_calling.rs#build_selection_grammar`. Lyra **không** dùng định dạng gọi tool gốc của model (`gemma4` parser, `<|tool|>` của Phi, `qwen3_coder`).
- Hệ quả cho việc chọn model: điểm BFCL hay Tau2 trong model card đo định dạng gốc của model, nên chỉ là chỉ báo gián tiếp. Phép thử đúng là probe sẵn có của Lyra (`liva-native-core/src/bin/tool_calling_probe.rs`, `liva-native-core/src/bin/router_gate_probe.rs`).

### 2.5 Dùng lại tiền tố KV: giả định cache attention thuần

- `liva-native-core/src/llm/engine.rs#LlamaRouterManager::reuse_kv_prefix` tìm tiền tố chung giữa lượt trước và prompt mới, gọi `clear_kv_cache_seq` để xoá phần KV phía sau, rồi cắt `last_tokens`. **Kết quả của `clear_kv_cache_seq` bị bỏ** (`let _ = …`).
- Với model attention thuần (Gemma, Qwen3-VL), xoá một đoạn đuôi của KV là thao tác hợp lệ. Với model lai có trạng thái hồi quy (Qwen3.5 dùng Gated DeltaNet ở 3/4 số lớp theo Q1, Q2), trạng thái đó không cắt lùi được theo vị trí token. Suy luận, **chưa kiểm** trên mã llama.cpp mà Lyra biên dịch: lời xoá một phần sẽ thất bại, và vì kết quả bị bỏ, `last_tokens` bị cắt trong khi trạng thái hồi quy vẫn chứa phần đuôi cũ, tức lượt sau sinh từ một trạng thái sai mà không báo lỗi. C2 cho thấy chính `llama-server` cũng phải dùng "context checkpoint" cho loại model này, và người báo lỗi ghi Qwen3.6-27B bị prefill lại toàn bộ hội thoại mỗi lượt (12 146 token, khoảng 11 s, RTX 3090).

### 2.6 Công cụ so model đã có

`liva-native-core/src/bin/model_compare.rs` chạy hai GGUF trên cùng bộ câu qua `compile_prompt`, greedy, với các mục: tiếng Việt tự nhiên, bám ràng buộc độ dài ("ĐÚNG một câu, không quá 15 từ"), sinh JSON cho tool, thừa nhận không biết, suy luận ngắn. Bộ này **không chấm điểm**, chỉ in câu trả lời và số đo. Đây là điểm xuất phát cho các đề xuất ở mục 7.

## 3. So sánh phương án

Cột "Tiếng Việt" chỉ ghi điểm có nguồn và nêu tên bộ đánh giá. "Không có trong bảng" nghĩa là đã mở bảng đó mà không thấy model. Cột "Đa ngữ, chỉ dẫn, tool" là số do nhà phát triển tự công bố, khác harness giữa các hàng.

### 3.1 Ứng viên router (khoảng 5B trở xuống)

| Mô hình | Tham số, ngữ cảnh | Ảnh | Tiếng Việt (nguồn) | Đa ngữ, chỉ dẫn, tool (nguồn) | GGUF 4 bit | Chạy trong Lyra hiện tại | Giấy phép |
|---|---|---|---|---|---|---|---|
| **gemma-4-E4B-it** (đang dùng) | 4,5B hiệu dụng, 8B kể cả bảng embedding; 42 lớp; 128K (G1) | Có, cùng âm thanh (G1) | VMLU: không có trong bảng (V1). SEA-HELM VI: không có trong bảng (V2) | G1: MMMLU 76,6; MMLU Pro 69,4; Tau2 42,2; MMMU Pro 52,6. V6 (harness của NVIDIA, chế độ suy nghĩ): IFBench 42,84; BFCL-v3 66,39; Tau2 38,50; Brevity Benchmark 79,99 | `UD-Q4_K_XL` QAT 4,22 GB (G3) | Có, đang là mặc định; template `<|turn>` | Apache-2.0 |
| **Nemotron-SEA-LION-v5-E4B** | Tinh chỉnh từ Nemotron 3.5 Bolt E4B, tức từ gemma-4-E4B-it; 8B (4B hiệu dụng); 64K (V5) | Thẻ mâu thuẫn: mô tả nói text vào, text ra, nhưng thẻ HF có nhãn image-text-to-text; bản GGUF không có mmproj (V5) | SEA-HELM VI **69,46** (cao nhất trong nhóm ≤ 12B của V2); trong đó làm theo chỉ dẫn 93,24, hội thoại nhiều lượt 82,49 | Không có bảng riêng; gốc V6 xem hàng dưới | Chính chủ: Q4_K_M 5,34 GB, Q6_K 6,22 GB; thẻ ghi GGUF "chưa được đánh giá riêng" (V5); không phải QAT | Suy luận chạy được: V5 ghi template giữ nguyên của gốc, gốc là Gemma 4. Chưa thử; vision mất nếu không có projector khớp | MIT (V5), trên nền OpenMDW-1.1 (V6) và Apache-2.0 (Gemma 4) |
| Nemotron 3.5 Bolt E4B (NVIDIA) | gemma-4-E4B-it hậu huấn luyện thêm; 64K (V6) | Thẻ ghi text vào, text ra (V6) | SEA-HELM VI 60,91 (V2). V6 liệt kê ngôn ngữ hỗ trợ: Anh, Tây Ban Nha, Pháp, Đức, Ý, Nhật; không có tiếng Việt | V6 (harness NVIDIA): IFBench 63,79; BFCL-v3 68,51; Tau2 55,10; Brevity 82,52; MultiChallenge 53,10 | V6 trỏ tới một bản Q4_K_M riêng, cỡ chưa kiểm | Như hàng trên | OpenMDW-1.1 |
| **gemma-4-E2B-it** | 2,3B hiệu dụng, 5,1B kể cả embedding; 35 lớp; 128K (G1) | Có, cùng âm thanh (G1) | SEA-HELM VI 55,45; làm theo chỉ dẫn 86,79 (V2) | G1: MMMLU 67,4; MMLU Pro 60,0; Tau2 24,5; MMMU Pro 44,2. V7 (bộ LifeMate của tác giả V7, tiếng Việt, gọi tool nhiều lượt): điểm tổng 7,42% | `UD-Q4_K_XL` QAT 2,62 GB (G4); G4 không liệt kê mmproj | Suy luận chạy được (cùng họ template); chưa thử | Apache-2.0 |
| Gemma-SEA-LION-v5-E2B | Tinh chỉnh từ gemma-4-E2B-it; 128K; hậu huấn luyện chỉ trên text (V4) | Thừa kế của gốc, chưa kiểm sau tinh chỉnh | SEA-HELM VI 61,52 (V2) | V4 không ghi số theo ngôn ngữ | Có repo GGUF chính chủ (V4), cỡ chưa kiểm | Suy luận chạy được; chưa thử | MIT |
| **Qwen3.5-4B** | 4B (safetensors ghi 5B); 32 lớp, 8 khối mỗi khối 3 lớp Gated DeltaNet và 1 lớp attention; 262 144 token (Q1) | Có, ảnh và video (Q1) | VMLU, SEA-HELM VI: không có trong bảng (V1, V2) | Q1: MMMLU 76,1; MMLU-ProX 71,5; IFEval 89,8; IFBench 59,2; BFCL-V4 50,3; TAU2 79,9 (Q1 không ghi rõ chế độ suy nghĩ cho từng hàng của 4B); thinking bật mặc định | Có nhiều bản cộng đồng; bản chính chủ và cỡ: chưa kiểm | Template ChatML, Lyra nhận được. **Rủi ro trạng thái hồi quy** (mục 2.5); hỗ trợ kiến trúc trong llama.cpp của Lyra: chưa kiểm | Apache-2.0 |
| Qwen3.5-2B | 24 lớp, cùng bố cục lai; 262 144 token (Q2) | Có (Q2) | Không có trong V1, V2 | Q2: MMMLU 56,9 (không suy nghĩ) và 63,1 (suy nghĩ); IFEval 61,2 (không suy nghĩ); BFCL-V4 43,6 (suy nghĩ). Q2 ghi 2B "dễ rơi vào vòng lặp suy nghĩ" hơn các bản khác | Chưa kiểm | Như Qwen3.5-4B | Apache-2.0 |
| Qwen3.5-0.8B | (Q2 không có kiến trúc riêng) | Có | Không có trong V1, V2 | Q2: MMMLU 34,1 (không suy nghĩ); IFEval 52,1; TAU2 11,6 | Chưa kiểm | Như trên | Apache-2.0 |
| Qwen3-VL-2B-Instruct (router thay thế có sẵn) | Không đọc lại thẻ trong đợt này | Có | Không có trong V1, V2 | Không đọc lại | Q4_K_M 1,11 GB (manifest) | Có, nhánh ChatML; đã từng là router | Chưa kiểm lại trong đợt này (manifest không ghi giấy phép) |
| Llama-3.2-3B-Instruct | 3,21B; 128K (L1) | Không (bản text) | L1: tiếng Việt **không** nằm trong 8 ngôn ngữ hỗ trợ chính thức; không có trong V1, V2 | L1: MMLU 63,4; IFEval 77,4; BFCL V2 67,0; MMLU tiếng Thái 44,5 (không có tiếng Việt) | Chưa kiểm | **Không**: template Llama 3 không được nhận (mục 2.3) | Llama 3.2 Community License: phải kèm "Built with Llama", model phái sinh phải mở đầu tên bằng "Llama" (L1) |
| Phi-4-mini-instruct | 3,8B; từ vựng 200 064; 128K (P1) | Không (có bản multimodal riêng, chưa đọc) | P1: tiếng Việt **không** nằm trong 23 ngôn ngữ liệt kê; không có trong V1, V2 | P1: Multilingual MMLU 49,3; MGSM 63,9 | Chưa kiểm | **Không**: template Phi không được nhận | MIT |
| Bản tinh chỉnh tiếng Việt cũ (Vintern-3B-beta trên Qwen2.5-3B, ViGPT-1.6B, vietcuna-3b…) | 1,6–3B | Vintern là VLM | VMLU: Vintern-3B-beta 54,81; ViGPT-1.6B-v1 42,34; vietcuna-3b 34,79 (V1, ngày nộp 2024) | — | Chưa kiểm | Chưa kiểm | Chưa kiểm |

Nhận xét:

1. **Không có bộ điểm tiếng Việt chung cho mọi ứng viên.** VMLU (V1) không có model nào ra sau 2025 trong nhóm ≤ 5B; bảng SEA-HELM tiếng Việt (V2) có Gemma 4 E2B và các bản tinh chỉnh SEA-LION, nhưng không có gemma-4-E4B gốc, không có Qwen3.5 nhỏ, Llama hay Phi. Vì vậy chưa có cách nói từ nguồn rằng Qwen3.5-4B hơn hay kém gemma-4-E4B ở tiếng Việt.
2. **Bằng chứng mạnh nhất có nguồn là trong cùng một họ.** Trên V2, cùng một bảng và cùng harness: Gemma 4 E2B gốc 55,45, bản SEA-LION v5 của nó 61,52; bản Bolt E4B 60,91, bản SEA-LION v5 của Bolt 69,46. Nghĩa là tinh chỉnh tiếng Đông Nam Á của AI Singapore tăng điểm tiếng Việt rõ trên cả hai cỡ. Nemotron-SEA-LION-v5-E4B có cùng kiến trúc, cùng tokenizer (suy luận từ việc là bản tinh chỉnh, chưa kiểm) và cùng họ template với router hiện tại, nên là ứng viên thay thế rẻ nhất để thử.
3. **Tham số "hiệu dụng" không phải chi phí RAM.** Gemma 4 E4B có 8B tham số kể cả bảng embedding theo lớp (G1); file `UD-Q4_K_XL` là 4,22 GB, gần gấp bốn lần Qwen3-VL-2B Q4_K_M (1,11 GB).
4. **Gọi tool:** các số BFCL/Tau2 đo định dạng gốc mà Lyra không dùng (mục 2.4). Số đáng tin hơn cho Lyra là probe của chính Lyra; số LifeMate của V7 là bộ của một cá nhân, không định nghĩa cách tính điểm tổng, chỉ đủ để ghi nhận "gemma-4-E2B gốc kém ở gọi tool tiếng Việt nhiều lượt theo bộ đó".

### 3.2 Ứng viên expert

| Mô hình | Tham số, ngữ cảnh | Tiếng Việt (nguồn) | Số của nhà phát triển | GGUF 4 bit | Ghi chú cho Lyra | Giấy phép |
|---|---|---|---|---|---|---|
| **gemma-4-12B-it** (đang dùng) | 11,95B; 48 lớp; 256K; text, ảnh, âm thanh (G1) | Không có trong V1, V2 | G1: MMMLU 83,4; MMLU Pro 77,2; Tau2 69,0; MMMU Pro 69,1 | Chưa kiểm cỡ (file không có trong manifest) | Cùng họ template, cùng tokenizer 262K với router (G1), nên tiền tố persona dùng chung cách đếm token | Apache-2.0 |
| Qwen3.5-9B | Chưa kiểm số lớp; Q1 có bảng | Không có trong V1, V2 | Q1: MMMLU 81,2; MMLU-ProX 76,3; IFEval 91,5; IFBench 64,5; BFCL-V4 66,1; TAU2 79,1 | Chưa kiểm | Cùng rủi ro trạng thái hồi quy (mục 2.5); đổi template khi đổi router ↔ expert | Apache-2.0 |
| SEA-LION v5 (Qwen) 9B | — | SEA-HELM VI 68,13 (V2) | — | Chưa kiểm | Thẻ chính chủ không tìm thấy | **Chưa kiểm** |
| gemma-4-26B-A4B (MoE) | 25,2B tổng, 3,8B hoạt động; 256K (G1) | Không có trong V1, V2 | G1: MMMLU 86,3; MMLU Pro 82,6; Tau2 68,2 | `UD-Q4_K_M` 16,9 GB, `UD-IQ4_XS` 13,6 GB (G5) | Số tham số hoạt động gần router, nhưng file lớn hơn RAM của một PC 16 GB | Apache-2.0 |

### 3.3 Tốc độ trên CPU từ nguồn công khai

| Nguồn | Máy, runtime | Model | Prefill | Sinh | Ghi chú |
|---|---|---|---|---|---|
| G2 | Windows, Intel Lunar Lake, backend CPU, **LiteRT-LM** | Gemma-4-E2B (file 2,58 GB) | 435 tk/s | 30 tk/s | TTFT 2,4 s; bộ nhớ CPU đỉnh 3 505 MB; không ghi độ dài prompt, không ghi lượng tử hoá |
| G2 | Như trên | Gemma-4-E4B (file 3,65 GB) | 173 tk/s | 17 tk/s | TTFT 6,0 s; bộ nhớ CPU đỉnh 9 372 MB |
| G2 | Raspberry Pi 5 16 GB, CPU, LiteRT-LM | E2B / E4B | 133 / 51 tk/s | 8 / 3 tk/s | Cận dưới phần cứng |
| C1 | CPU, 16 luồng, llama.cpp, tên CPU không ghi | qwen35moe 34,66B Q4_K_S | không có | 11,08 tk/s (tg32) | Chỉ cho thấy đường CPU của kiến trúc Qwen3.5 có trong llama.cpp từ 03/2026; không phải model nhỏ |
| Lyra (comment của `default_llm_threads`) | i5-14600KF, llama.cpp qua `llama-cpp-2`, 8 luồng | gemma-4-E4B `UD-Q4_K_XL` | khoảng 43 tk/s (2 220 token trong 51,1 s) | không tách riêng | Số của người viết code, 10/10/2026, chưa đo lại |

Không tìm được số **llama.cpp trên CPU x86** có ghi phần cứng cho gemma-4-E2B/E4B hay Qwen3.5 nhỏ. Số của G2 là runtime khác (LiteRT-LM), không dùng làm số của llama.cpp. Khoảng cách giữa 173 tk/s (G2, Lunar Lake) và khoảng 43 tk/s (Lyra, i5-14600KF) chưa được giải thích; hai phép đo khác runtime, khác lượng tử hoá và khác độ dài prompt.

## 4. Hiệu quả tokenizer với tiếng Việt

| Tokenizer | Cỡ từ vựng (nguồn) | Số đo tiếng Việt có nguồn |
|---|---|---|
| Gemma 4 (mọi cỡ) | 262K (G1) | K1: 639 142 token trên 50 bài Wikipedia tiếng Việt (chỉ đoạn văn xuôi) |
| Qwen3.5 | 248 320, đã đệm (Q1, Q2) | K1 đo tokenizer của **Qwen 3.8** (không phải 3.5): 620 896 token trên cùng bộ, tức ít hơn khoảng 2,9% so với Gemma 4 (tính từ hai số trên). Qwen3.5 có dùng cùng tokenizer hay không: chưa kiểm |
| Phi-4-mini | 200 064 (P1) | Không có |
| Llama 3.2 | L1 không ghi | Không có |

Không nguồn nào trong đợt này cho **số token trên mỗi từ tiếng Việt**. K1 chỉ cho tổng token và là thí nghiệm cá nhân. Vì prefill tỉ lệ với số token (mục 2.2: 2 220 token persona mất khoảng 51 s trên CPU ở lần khởi động chưa có file KV), con số này phải được Lyra tự đo trên chính persona và câu nói tiếng Việt của mình trước khi so ứng viên khác họ (R4-1). Trong cùng họ Gemma 4 (E2B, E4B, 12B, các bản SEA-LION/Bolt) tokenizer được kỳ vọng giống nhau; R4-1 kiểm điều đó thay vì giả định.

## 5. Đánh giá theo tiêu chí

| Tiêu chí | Kết luận từ nguồn | Mức chắc chắn |
|---|---|---|
| Điểm tiếng Việt | Trong nhóm ≤ 5B, chỉ họ Gemma 4 E2B/E4B có điểm SEA-HELM tiếng Việt; bản SEA-LION v5 cao hơn gốc ở cả hai cỡ (V2). Qwen3.5 nhỏ, Llama 3.2, Phi-4-mini không có điểm tiếng Việt nào | Trung bình: một bảng xếp hạng, số bootstrap của họ |
| Làm theo chỉ dẫn, trả lời ngắn kiểu nói | V2: làm theo chỉ dẫn tiếng Việt 93,24 (SEA-LION v5 E4B), 90,77 (Bolt), 86,79 (Gemma 4 E2B). V6: Brevity 82,52 (Bolt) so với 79,99 (gemma-4-E4B-it); V6 còn có chế độ `conversational_mode` cho câu trả lời ngắn hơn, nhưng đó là cờ của template Jinja mà Lyra không chạy | Thấp cho Lyra: chưa đo bằng `model_compare` |
| Gọi tool | Lyra dùng hợp đồng riêng có GBNF (mục 2.4); số của nguồn là chỉ báo gián tiếp | Thấp |
| Vision | Gemma 4 E2B/E4B/12B và Qwen3.5 có; bản SEA-LION/Bolt hậu huấn luyện chỉ trên text và GGUF không kèm projector | Cao cho "có/không"; chất lượng ảnh của bản tinh chỉnh: chưa kiểm |
| Ngữ cảnh | Mọi ứng viên ≥ 64K, vượt xa `n_ctx` 4096 của Lyra. Không phải yếu tố phân biệt | Cao |
| Tokenizer | Gemma 4 và Qwen gần nhau trên K1; Llama, Phi chưa có số | Thấp |
| Hỗ trợ trong llama.cpp | Gemma 4: Lyra đang chạy. Qwen3.5: op Gated DeltaNet vào llama.cpp 07/03/2026 (C1); bản trong `llama-cpp-sys-2` 0.1.156 có hỗ trợ hay không: chưa kiểm; dùng lại tiền tố KV là rủi ro (mục 2.5) | Trung bình |
| Giấy phép | Apache-2.0 (Gemma 4, Qwen3.5), MIT (Phi-4-mini, bản SEA-LION v5), OpenMDW-1.1 (Bolt), Llama 3.2 Community License có điều khoản đặt tên | Theo thẻ, chưa đọc văn bản đầy đủ |
| Tốc độ CPU | Chỉ có số LiteRT-LM (G2) và một số của Lyra; không có số llama.cpp x86 có nguồn | Thấp |

## 6. Không nên làm

- **Đổi router sang Qwen3.5 (mọi cỡ) trước khi xử lý mục 2.5.** `reuse_kv_prefix` bỏ kết quả của `clear_kv_cache_seq`; với trạng thái hồi quy, suy luận là lượt sau chạy trên trạng thái sai mà không báo lỗi. Dù sửa thành "xoá hết khi không xoá được một phần", mỗi lượt sẽ prefill lại toàn bộ prompt, tức mất phần lợi của dùng lại tiền tố, file KV persona và chụp KV mà Lyra đã xây. C2 cho thấy ngay cả `llama-server` cũng gặp việc prefill lại toàn bộ với họ model này.
- **Dùng Llama 3.2 hay Phi-4-mini làm router.** Tiếng Việt không có trong danh sách ngôn ngữ hỗ trợ của cả hai (L1, P1); P1 tự ghi ngôn ngữ ngoài tiếng Anh sẽ kém hơn. Lyra không nhận template của hai họ này (mục 2.3), nên phải viết thêm nhánh dựng prompt chỉ để chạy một model không có bằng chứng tiếng Việt. Với Llama còn có điều khoản "Built with Llama" và đặt tên model phái sinh (L1).
- **Dùng Qwen3.5-0.8B hoặc 2B làm router mặc định.** Số đa ngữ của nguồn thấp (MMMLU không suy nghĩ 34,1 và 56,9, Q2), và Q2 tự cảnh báo 2B dễ rơi vào vòng lặp suy nghĩ.
- **Bật chế độ suy nghĩ cho router thoại.** Mỗi token suy nghĩ là thời gian chờ trước khi TTS có chữ để nói. Bản Bolt và SEA-LION v5 bật thinking mặc định trong template Jinja; Lyra không chạy template đó, nhưng khi thử phải kiểm output không chứa khối suy nghĩ (R4-2).
- **Đặt gemma-4-26B-A4B làm expert mặc định.** Bản 4 bit nhỏ nhất của G5 là 13,6 GB, quá lớn cho PC 16 GB khi còn STT, TTS và embedding cùng chạy.
- **Đưa bản tinh chỉnh cá nhân vào bản phân phối** (V7 và các bản LoRA/DPO tìm thấy trên Hugging Face). V7 không ghi nguồn và giấy phép của dữ liệu huấn luyện, điểm số dùng bộ tự đặt không định nghĩa cách tính.
- **Thay bản QAT `UD-Q4_K_XL` bằng Q4_K_M không QAT mà không đo.** G3 ghi QAT nhằm giữ chất lượng gần bfloat16 ở 4 bit; bản GGUF của V5 không phải QAT, lớn hơn (5,34 GB so với 4,22 GB) và thẻ ghi chưa được đánh giá riêng.
- **Lấy điểm VMLU, SEA-HELM hay số tok/s của nguồn làm số của Lyra.** Lyra dựng prompt riêng, không suy nghĩ, dùng GBNF cho tool và chạy KV `Q8_0`; mọi kết luận cho Lyra phải đến từ `model_compare`, probe tool và bench của chính Lyra.

## 7. Bảng đề xuất

"Đo" nghĩa là build release, chạy CPU (`LIVA_LLM_N_GPU_LAYERS=0`), ghi tên CPU, số luồng, commit và đường dẫn file GGUF cạnh kết quả.

| Đề xuất | Căn cứ | Nghiệm thu kiểm chứng được | Rủi ro |
|---|---|---|---|
| **R4-1** Đo số token trên mỗi từ tiếng Việt cho các tokenizer ứng viên, bằng chính llama.cpp của Lyra | Mục 4 | (1) Một binary hoặc test nạp GGUF ở chế độ `vocab_only` (tham số đã có trong `LlamaRouterManager::swap_model`) và đếm token cho: persona `PERSONA_LIVA`, một bộ câu trả lời kiểu nói tiếng Việt cố định lưu trong repo, và câu hỏi của `model_compare`. (2) Bảng ra: số token, số từ (tách theo khoảng trắng), token/từ, cho ít nhất gemma-4-E4B, gemma-4-E2B, Nemotron-SEA-LION-v5-E4B, Qwen3-VL-2B (có sẵn) và một bản Qwen3.5-4B. (3) Khẳng định có test: hai GGUF cùng họ Gemma 4 cho cùng số token trên cùng chuỗi; nếu khác, ghi rõ | Cần tải file GGUF để đọc từ vựng; nạp `vocab_only` của kiến trúc mà llama.cpp đóng gói chưa hỗ trợ có thể lỗi, và lỗi đó tự nó là kết quả của R4-4 |
| **R4-2** Thử Nemotron-SEA-LION-v5-E4B làm router, A/B với gemma-4-E4B QAT hiện tại | Mục 3.1 nhận xét 2; V2 | (1) Log khi nạp có dòng `Prompt format: gemma-4 (<|turn>)`. (2) `model_compare` với `LIVA_CMP_A`/`LIVA_CMP_B` là hai file, in kết quả cạnh nhau; người đọc chấm theo năm mục của bộ đó, ghi số người chấm. (3) Câu trả lời không chứa khối suy nghĩ. (4) `router_gate_probe` và `tool_calling_probe` (`LIVA_TOOL_CALLING=1`) cho số câu đúng không thấp hơn router hiện tại trên cùng bộ. (5) Prefill persona và token/s sinh trên cùng máy CPU. (6) RAM sau khi nạp. (7) Vision: hoặc chứng minh projector của gemma-4-E4B QAT dùng được với file này bằng `vision:ask` trên ảnh cố định, hoặc ghi rõ "đổi router thì mất vision" và giữ đường lùi. Chỉ khi (2)–(4) không xấu hơn mới thêm vào manifest với URL ghim revision và `sha256` | File lớn hơn 1,1 GB và không có QAT; mất vision nếu projector không khớp; MIT xếp trên OpenMDW-1.1 và Apache-2.0, cần đọc văn bản OpenMDW trước khi phân phối |
| **R4-3** Router hạng nhẹ cho máy ít RAM: gemma-4-E2B QAT hoặc Gemma-SEA-LION-v5-E2B | Mục 3.1; G4 (2,62 GB); V2 (55,45 và 61,52) | Cùng các bước (1)–(6) của R4-2, so với gemma-4-E4B. Thêm: tìm projector khớp cho E2B (G4 không liệt kê mmproj) hoặc ghi rõ không có vision. Nếu nhận, thêm một profile hoặc một nhóm manifest tuỳ chọn, không đổi mặc định | Gọi tool tiếng Việt của E2B gốc kém theo V7; nếu R4-2 và R4-3 cùng đạt, phải chọn một giữa hai thay vì nhân đôi số file |
| **R4-4** Làm cho `reuse_kv_prefix` an toàn với bộ nhớ không cắt được, trước mọi thử nghiệm với Qwen3.5 | Mục 2.5; C2 | (1) Một hàm thuần quyết định "dùng lại tiền tố" hay "xoá hết" từ kết quả của lời xoá một phần, có test cho cả hai nhánh. (2) `LlamaRouterManager::reuse_kv_prefix` dùng hàm đó: khi `clear_kv_cache_seq` báo thất bại thì xoá hết KV, xoá `last_tokens` và trả 0. (3) Với gemma-4-E4B, `scripts/llm-turn-bench.mjs` cho `prefill_ms` ở lượt ấm không đổi so với trước (vì đường thành công không đổi). (4) Ghi vào tài liệu kết quả thật của việc nạp một GGUF Qwen3.5 trong llama.cpp đóng gói: nạp được hay không, và lời xoá một phần thành công hay thất bại | Thay đổi chạm đường nóng của mọi lượt chat; nếu một model attention thuần vì lý do khác cũng trả thất bại, lượt sẽ chậm đi mà không lỗi, nên cần log mức cảnh báo khi rơi vào nhánh xoá hết |
| **R4-5** Đưa expert gemma-4-12B vào manifest và đo trên CPU | Mục 2.1; [mô hình AI và tài nguyên](../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md) | (1) Mục manifest có URL ghim revision, `bytes`, `sha256`, profile không bắt buộc. (2) `scripts/check-installer-config.test.mjs` vẫn qua. (3) Trên một máy CPU 16 GB: thời gian tráo router → expert, RAM đỉnh khi expert nạp cùng STT và TTS, token/s sinh. (4) Chỉ so Qwen3.5-9B sau khi R4-4 xong | Tráo model trên CPU có thể mất nhiều giây; RAM 16 GB có thể không đủ khi Parakeet cũng đang nạp |
| **R4-6** Bộ câu tiếng Việt kiểu nói cho `model_compare` | Mục 2.6, 5 | (1) Thêm vào `model_compare` các câu thoại tiếng Việt có ràng buộc "trả lời một hai câu", câu có số, ngày, tên riêng, và câu cần từ chối. (2) Với mỗi câu, in số từ và số câu của câu trả lời để người đọc thấy ngay câu nào vượt độ dài. (3) Vẫn không chấm điểm tự động, theo nguyên tắc ghi ở đầu file | Bộ câu nhỏ cho kết quả nhiễu; người chấm biết model nào thì có thiên kiến, nên nên trộn thứ tự khi chấm |

**Đề xuất cho router và expert, tóm tắt.** Router: **giữ gemma-4-E4B QAT** làm mặc định; ứng viên thay thế đáng thử đầu tiên là Nemotron-SEA-LION-v5-E4B (R4-2), vì đây là bằng chứng tiếng Việt duy nhất có nguồn mà không đổi kiến trúc, tokenizer hay template. gemma-4-E2B (hoặc bản SEA-LION của nó) là lựa chọn cho máy ít RAM (R4-3). Qwen3.5 chỉ đáng xét sau R4-4 và R4-1. Llama 3.2 và Phi-4-mini không đề xuất. Expert: **giữ gemma-4-12B**, cùng họ với router nên không đổi template hay tokenizer khi tráo; việc cần làm là đưa nó vào manifest và có số CPU (R4-5).

**Ngoài bảng.** Mục 2.5 (kết quả `clear_kv_cache_seq` bị bỏ trong `reuse_kv_prefix`) là hiện trạng, nhưng hiện chưa gây lỗi với model mặc định; nếu R4-4 xác nhận lời xoá một phần thất bại với một kiến trúc nào đó, điểm này thuộc mục "Hạn chế đã biết" của [liva-native-core](../02-thanh-phan/01-liva-native-core.md). Việc R4 không được sửa file đó: **người điều phối cần giao việc riêng** nếu muốn ghi.

## 8. Điều chưa kiểm

1. Mọi con số và tên trường của nguồn ngoài lấy từ bản tóm lược của công cụ đọc web. Bảng V2 có một kết quả tìm kiếm cũ hơn ghi số khác cho Gemma 4 E2B (61,19) và một bản SEA-LION v4.5 (61,95); tài liệu này dùng số của trang V2 đọc trực tiếp (ghi cập nhật 24/11/2026), đã đọc hai lần cho cùng kết quả.
2. llama.cpp trong `llama-cpp-sys-2` 0.1.156 có kiến trúc Qwen3.5 (Gated DeltaNet) hay không, và lời xoá KV một phần có thất bại với bộ nhớ hồi quy hay không: chưa đọc mã đóng gói.
3. Bản GGUF của Nemotron-SEA-LION-v5-E4B có template `<|turn>` thật hay không (V5 chỉ nói "giữ nguyên của gốc"); projector của gemma-4-E4B có dùng được với nó hay không.
4. Tokenizer của Qwen3.5 có giống Qwen 3.8 mà K1 đo hay không; cỡ từ vựng của Llama 3.2.
5. Cỡ file và URL ghim của bản GGUF chính chủ cho Gemma-SEA-LION-v5-E2B, Qwen3.5-4B, Qwen3.5-9B và gemma-4-12B QAT.
6. Văn bản đầy đủ của OpenMDW-1.1 và Llama 3.2 Community License; giấy phép của SEA-LION v5 (Qwen) 9B.
7. Số tok/s của llama.cpp trên CPU x86 có ghi phần cứng cho mọi ứng viên: không tìm được.
8. Chế độ suy nghĩ của từng hàng điểm trong bảng của Q1 cho Qwen3.5-4B.

## Liên quan

- [Lộ trình và việc còn mở](./01-lo-trinh.md)
- [Nghiên cứu prefill llama.cpp trên CPU Windows](./05-nghien-cuu-prefill-cpu-windows.md): đề xuất R2-1…R2-7, bản build và số luồng
- [Nghiên cứu ASR và TTS tiếng Việt](./06-nghien-cuu-asr-tts-tieng-viet.md): các thành phần dùng chung CPU với LLM
- [Đối chiếu harness bên ngoài](./03-doi-chieu-harness-ben-ngoai.md): mẫu tài liệu nghiên cứu cùng loại
- [Harness và system prompt](../01-kien-truc/05-harness-va-system-prompt.md): persona, dựng prompt, dùng lại tiền tố KV
- [liva-llm](../02-thanh-phan/03-liva-llm.md) và [liva-native-core](../02-thanh-phan/01-liva-native-core.md)
- [Mô hình AI và tài nguyên](../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md): nhóm model trong manifest, expert ngoài manifest
