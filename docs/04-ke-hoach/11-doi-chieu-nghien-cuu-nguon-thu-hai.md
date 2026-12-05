---
title: "Đối chiếu nguồn thứ hai: ba báo cáo nghiên cứu ngoài so với R2, R3, R6"
updated: 2026-12-02
commit: bdf30538
status: living
covers:
  - liva-native-core/src/llm/kv_cache_file.rs
  - liva-native-core/src/tts/mod.rs
  - liva-native-core/src/tts/normalizer.rs
  - liva-desktop/src-tauri/build.rs
  - scripts/stage-vc-runtime.mjs
---

# Đối chiếu nguồn thứ hai: ba báo cáo nghiên cứu ngoài so với R2, R3, R6

Tài liệu này đối chiếu ba báo cáo nghiên cứu nhận ngày 02/12/2026 với ba tài liệu nghiên cứu đã có cùng chủ đề: [05 prefill CPU](./05-nghien-cuu-prefill-cpu-windows.md) (R2), [06 ASR và TTS](./06-nghien-cuu-asr-tts-tieng-viet.md) (R3) và [09 phát hành Beta](./09-nghien-cuu-phat-hanh-beta-windows.md) (R6). Ba báo cáo là Google Docs do một công cụ nghiên cứu tự động sinh, không ghi tác giả. Đề bài của chúng gần như trùng đề bài của 05, 06, 09: G2 cũng tự sửa Nghị định 13/2023/NĐ-CP thành Luật 91/2025/QH15 như 09. Vì vậy chúng là **nguồn thứ hai** cho cùng câu hỏi chứ không phải chủ đề mới. Tài liệu trả lời ba câu: nguồn thứ hai có lật kết luận nào của 05, 06, 09 không, thêm được gì, và còn thiếu gì. Đề xuất mới mang tên tạm `R7-1`…`R7-8` và **chưa** được thêm vào [lộ trình](./01-lo-trinh.md).

**Cách đọc nguồn và giới hạn.**

- Ba báo cáo được đọc trọn qua connector Google Drive ngày 02/12/2026. Bản xuất văn bản dài 240 dòng (G1), 371 dòng (G2) và 253 dòng (G3).
- Phần đối chiếu từng mục do ba phiên đọc song song làm, mỗi phiên một báo cáo. Các điểm dùng làm căn cứ cho đề xuất (mục 3 N1, N2, N4, N8, N9; mục 4 M1–M3) đã được kiểm lại trực tiếp trên mã.
- Con số và tên phiên bản trong G1–G3 là **lời của báo cáo**. Không con số nào được mở lại ở trang gốc trong đợt này.
- Mã LIVA đối chiếu ở `origin/main` `bdf30538`. Mã llama.cpp đối chiếu là bản đóng gói trong crate `llama-cpp-sys-2` 0.1.156, trong thư mục registry của Cargo trên máy làm việc, giống nguồn S13 của 05.
- Các quyết định `QD-*` lấy từ `DECISIONS.md` của hub điều phối `LIVA_Agent_Hub` trên Google Drive. File đó không nằm trong repo.

## 1. Nguồn

| # | Báo cáo | URL | Danh mục nguồn của báo cáo | Đối chiếu với |
|---|---|---|---|---|
| G1 | "Nghiên cứu chuyên sâu các mô hình nhận dạng giọng nói (ASR) và tổng hợp giọng nói (TTS) tiếng Việt chạy ngoại tuyến trên máy tính Windows" (tên file "ASR TTS Việt Ngoại Tuyến") | https://docs.google.com/document/d/12IOdim1-zBcmXACcOa2Sl3w4-nEbQTPSj8x1e61DhzQ | 130 mục | 06 |
| G2 | "Checklist phát hành ứng dụng desktop Tauri v2 nhúng Rust, llama.cpp, ONNX Runtime và CUDA trên Windows 10/11" (tên file "Checklist Tauri v2 Windows ML") | https://docs.google.com/document/d/1csuJqAa8Nm0QRmzySM0izhsxbMoiafx7dPqZwfJPuXA | 156 mục | 09 |
| G3 | "Thực hành tốt nhất năm 2026 để giảm độ trễ prompt-prefill trong llama.cpp trên CPU x86 Windows" (tên file "Tối Ưu Prefill llama.cpp Windows") | https://docs.google.com/document/d/1_A8eCbWslcfrjcb7gnlF8WFo1DZ7MYn7KkpdU0sNhsE | 124 mục | 05 |

## 2. Kết luận

1. **Không kết luận chính nào của 05, 06, 09 bị lật.** Nguồn thứ hai đồng ý ở những điểm sau.
   - **ASR:** Parakeet-CTC tiếng Việt nằm trong nhóm đầu. Parakeet-TDT v3 không có tiếng Việt, như 06 mục 6.
   - **TTS:** VieNeu là tầng chất lượng, và INT8 chỉ dùng khi CPU có VNNI, như R3-3.
   - **Prefill:** dùng lại tiền tố KV là đòn bẩy lớn nhất. OpenBLAS và MKL không giúp. Speculative prefill chưa có trong nhánh chính, như 05 mục 3–4.
   - **Ký mã và nạp DLL:** ký bằng chứng thư OV, không mua EV chỉ vì SmartScreen, không dùng `/DELAYLOAD` cho CUDA, như 09.
2. **Nguồn thứ hai thêm được 13 điểm** (mục 3). Phần lớn là lời nhắc đo hay kiểm, không phải lý do đổi hướng. Hai điểm có cơ chế kiểm được ngay trong mã: KV `Q8_0` đẩy flash attention của bước prefill trên CPU ra khỏi kernel tiled (N1), và ggml tạo pool luồng mới cho mỗi lần tính graph (N2).
3. **Đợt đối chiếu làm lộ ra hai mâu thuẫn nội bộ của LIVA** (mục 4).
   - M1: 09 khuyên không chép DLL VC++ cạnh `.exe`, trong khi QD-VCRT làm đúng việc đó. 09 đã được sửa ngày 02/12/2026 (R7-1).
   - M2: R2-4 coi việc gắn threadpool là làm được, trong khi QD-7.1 ghi crate không cho với tới context.
4. **Đủ hay chưa.** Nghiên cứu trên giấy cho ba chủ đề đã đủ để hành động. Chỗ thiếu không nằm ở nguồn web. Nó nằm ở **số đo trên máy Windows của LIVA** (mục 6.1) và **hai quyết định nội bộ** (mục 6.2). Chạy thêm một vòng nghiên cứu rộng sẽ chỉ lặp lại 05, 06, 09 lần thứ ba. Chỉ còn bốn câu hỏi hẹp đáng hỏi tiếp, có prompt dán sẵn ở mục 8.

## 3. Điều mới đáng giữ

Cột "Mức tin" nói mức chắc chắn của **điểm đó áp vào LIVA**, không chấm cả báo cáo.

### 3.1 Prefill (G3 so với 05)

| # | Điểm | Nguồn thứ hai nói | LIVA ở `bdf30538` | Mức tin | Đi đâu |
|---|---|---|---|---|---|
| N1 | KV `Q8_0` và flash attention khi prefill | G3: lượng tử hoá KV làm chậm prefill trên CPU ở dải 500–1 500 token, nên giữ KV `f16`. G3 tự nhận không có số đo cho `q8_0` | `LlamaRouterManager::swap_model` đặt K và V là `Q8_0` (`liva-native-core/src/llm/engine.rs:1343-1344`); nhãn file KV là `liva-native-core/src/llm/kv_cache_file.rs#KV_TYPE_LABEL`. Trong bản llama.cpp đóng gói, V lượng tử bắt flash attention bật (`llama-context.cpp`, nhánh "required for quantized V cache"). Kernel CPU `ggml_compute_forward_flash_attn_ext_f16` (`ops.cpp`) chỉ chọn đường tiled khi K/V là F32 hoặc F16; `Q8_0` đi đường `..._one_chunk`. 05 mục 3.7 ghi "chưa có lý do đổi" vì chưa biết cơ chế này | Cơ chế: chắc, đã đọc mã. Lợi thực: chưa đo | R7-2 |
| N2 | Pool luồng dùng một lần | G3 không nói. Điểm này lộ ra khi đọc mã để kiểm G3 | LIVA tắt OpenMP (05 mục 2.2) và không gắn threadpool. Vì vậy `ggml_graph_compute` (`ggml-cpu.c` bản đóng gói) đi nhánh `disposable_threadpool`: tạo rồi huỷ một pool luồng ở mỗi khúc `n_ubatch` khi prefill và ở mỗi token khi sinh | Cơ chế: chắc. Chi phí: chưa đo | R7-7 |
| N3 | AVX-VNNI trong bản Windows | G3 khuyên build bằng Clang và bật đủ tập lệnh của CPU | `build.rs` của `llama-cpp-sys-2` 0.1.156 chỉ bật AVX-VNNI khi cờ đích Rust có `avxvnni`, và phần dò ISA của nhánh MSVC không dò VNNI. LIVA không đặt cờ đó | Suy từ mã, chưa có log Windows | R7-4 |
| N4 | Phiên bản ggml đóng gói | G3: PR #27851 thêm kernel tiled cho K-quant và làm prefill CPU nhanh hơn. Con số "3×–7×" là của tác giả PR, đo ở mức một phép toán, trích qua Reddit | Crate 0.1.156 đóng gói GGML 0.19.0 (`ggml/CMakeLists.txt` của crate). Điều này trả lời một nửa mục 6.5 của 05 | Phiên bản: chắc. Con số của G3: yếu | Câu hỏi P3 (mục 8) |
| N5 | Dùng lại KV làm lệch logprob trên Gemma-4 | G3 dẫn issue #28368 của llama.cpp | `kv_snapshot_probe` chỉ so ba token sinh tham lam (`liva-native-core/src/bin/kv_snapshot_probe.rs:9-11`), nên không bắt được lệch nhỏ ở logprob | Chưa mở issue | Mục 9 |

### 3.2 ASR và TTS (G1 so với 06)

| # | Điểm | Nguồn thứ hai nói | LIVA ở `bdf30538` | Mức tin | Đi đâu |
|---|---|---|---|---|---|
| N6 | Ứng viên `viet-asr` (Zipformer2 86M) | G1: gói ONNX int8 78 MB, xuất thẳng chữ hoa, chữ số và dấu câu; Apache-2.0; công bố 04/11/2026. WER định dạng thô dẫn đầu nhóm trọng số mở trên các bộ VLSP, **theo bảng do chính nhóm tác giả chấm**, đo trên một nhân AMD EPYC 9334 | 06 không liệt kê model này. Profile tối thiểu hiện chỉ có Nemotron (nhóm `stt` bắt buộc trong `data/models-manifest.json`); Parakeet nằm ở nhóm tuỳ chọn `stt-vi-hq`. Chạy Zipformer cần sherpa-onnx hoặc tự viết bước giải mã transducer trên `ort`, và 06 mục 6 phản đối thêm sherpa-onnx | Số do tác giả tự công bố, có xung đột lợi ích | R7-8, câu hỏi P2 |
| N7 | Nemotron hỏng với đoạn nói dưới 1 giây | G1 dẫn một bài phân tích năm 2026 không ghi ngày: Nemotron dễ trả rỗng hoặc mất từ đầu với đoạn ngắn hơn 1 s. Cách khắc phục được nêu là chèn khoảng 1 s im lặng ở đầu luồng | Đệm trước của lượt là `TurnAudioBuffer::new(1536)` trong `liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::build_coordinator_internal`. Nemotron là đường từ đánh thức và đường lùi; lệnh ngắn như "dừng" (N35) đúng là loại đoạn này | Một nguồn, chưa kiểm | R7-5 |
| N8 | RAM của VieNeu | G1 ghi hai số khác nhau: khoảng 0,55 GB cho bản ONNX trên CPU (LocalClaw, 09/2026) và khoảng 2,3 GB RAM đỉnh, đo trên một máy ảo 8 GB ngày 23/11/2026 (Duy AI Lab). Không rõ số sau đo đường chạy nào | Comment trong mã ghi "~500 MB" (`liva-native-core/src/tts/mod.rs#load_vieneu_engine`, `liva-native-core/src/tts/mod.rs#TtsManager::load_vieneu`), khớp số thứ nhất. 06 không có số RAM | Chưa đo trên LIVA | R7-6 |
| N9 | Chuẩn hoá văn bản và lợi thế song ngữ của VieNeu | G1: VieNeu tự đọc đúng số, ngày và từ tiếng Anh từ văn bản thô, còn Piper đọc sai "email", "deadline" | `liva-native-core/src/tts/mod.rs#TtsManager::synthesis_plan` gọi `normalizer::normalize` **trước** khi dựng kế hoạch cho cả VieNeu lẫn Piper, kể cả phiên âm từ tiếng Anh (ví dụ `"zoom" => "zum"` trong `liva-native-core/src/tts/normalizer.rs`). Bảng từ ngoại không có "email" và "deadline" | Hành vi LIVA: chắc. Lợi thế của VieNeu: lời tác giả | R7-6 |

### 3.3 Phát hành Windows (G2 so với 09)

| # | Điểm | Nguồn thứ hai nói | LIVA ở `bdf30538` | Mức tin | Đi đâu |
|---|---|---|---|---|---|
| N10 | Bẫy ABI `std::mutex` | G2: mã C++ biên dịch bằng Visual Studio 2022 17.10 trở lên (toolset ≥ 14.40) sập `0xC0000005` ở lần gọi `std::mutex` đầu tiên nếu chạy với `msvcp140.dll` cũ hơn | Với QD-VCRT, bốn DLL đóng kèm cạnh `.exe` đứng trước System32 trong thứ tự tìm DLL (09 mục 3.3). Rủi ro vì thế đổi thành: bản đóng kèm phải mới ít nhất bằng toolset đã dựng mọi phần C++, gồm llama.cpp và gói ONNX Runtime dựng sẵn. `scripts/stage-vc-runtime.mjs` chọn bản redist mới nhất có trên máy build nhưng không so với toolset đó | Cơ chế: G2 dẫn issue công khai. Áp vào LIVA: suy luận | R7-3 |
| N11 | Đường dẫn có dấu tiếng Việt và `MAX_PATH` | G2: tên tài khoản có dấu làm hỏng thư viện C/C++ dùng API ANSI | Checklist U2 và 09 chưa có mục này | Chưa kiểm trên LIVA | R7-3 |
| N12 | Ký mã: giữ chữ ký gốc của DLL bên thứ ba; thời hạn chứng thư | G2: không ký đè lên DLL của Microsoft hay NVIDIA. Chứng thư cấp từ 01/03/2026 có thời hạn tối đa 460 ngày | R6-4 chưa có hai ý này; `release.yml` chưa có bước ký | Thời hạn 460 ngày: chưa kiểm | Ghi chú cho R6-4, kiểm ở R7-3 |
| N13 | Nâng lên CUDA 13 thì bỏ hỗ trợ GPU Pascal | G2 | LIVA dùng DLL CUDA 12 (`scripts/dll-allowlist.json`) | Chưa kiểm | Ghi chú khi nâng CUDA; không thành đề xuất |

**Không thành đề xuất.** `SetDefaultDllDirectories` (G2) chỉ có tác dụng với DLL nạp bằng `LoadLibrary`, mà LIVA chỉ có `nvml.dll` thuộc loại đó; giá trị thấp. `If-Range` khi tải model tiếp (G2) là một cải tiến nhỏ, để khi sửa đường tải. Đường GPU cho ASR/TTS (G1) không áp dụng, vì `ort` của LIVA không bật execution provider GPU và GPU chỉ dành cho llama.cpp.

## 4. Mâu thuẫn và cách xử lý

| # | Mâu thuẫn | Bên có cơ sở hơn | Xử lý |
|---|---|---|---|
| M1 | 09 mục 3.2 và mục 4 khuyên **không** chép DLL VC++ cạnh `.exe`. QD-VCRT (01/12/2026) chọn đúng phương án đó, và nó đã vào `main`: `scripts/stage-vc-runtime.mjs`, `bundle.resources` trong `liva-desktop/src-tauri/tauri.conf.json`, `static_vc_runtime(false)` trong `liva-desktop/src-tauri/build.rs`. G2 cũng nói cài theo người dùng (`currentUser`) thì đặt DLL cạnh ứng dụng tránh được UAC | QD-VCRT: dựa trên bảng import đo thật trên Windows (thẻ C1: `release.yml` run 46601974868 đỏ, run 46639136875 xanh, cả hai trên nhánh `case/vcrt-fix`). Lý do của 09 (Windows Update không vá DLL cạnh `.exe`) vẫn đúng, nhưng đó là cái giá đã chấp nhận, không phải lý do để tài liệu nói ngược quyết định | R7-1 |
| M2 | 05 R2-4 ghim luồng bằng `llama_attach_threadpool` trên context. QD-7.1 ghi việc đổi luồng lúc chạy là "không làm" vì `llama-cpp-2` không mở con trỏ context | Mã crate xác nhận QD-7.1: trường `context` của `LlamaContext` là `pub(crate)` trong `llama-cpp-2` 0.1.156. R2-4 vì vậy bị chặn cùng chỗ | R7-7 |
| M3 | G3 nói `-fa auto` để flash attention tắt trên CPU | Mã đóng gói bật flash attention khi V lượng tử (N1), và ở chế độ auto thì dò thiết bị rồi bật nếu được. 05 đúng | Bỏ câu của G3 |
| M4 | G3 nói `-ngl 0` vẫn có thể đặt KV lên GPU | Mã đóng gói cấp bộ nhớ KV theo thiết bị của từng lớp | Bỏ. Không áp dụng cho LIVA, vì mặc định chạy CPU |
| M5 | G1 xếp Nemotron vào lựa chọn cho trợ lý thời gian thực | Số `wer_bench` của LIVA (04/08/2026, lưu trữ, 06 mục 2.1): Parakeet WER 12,00%, p50 cuối câu 667 ms; Nemotron 15,01%, 3 772 ms | Giữ 06 |
| M6 | G1 ghi `sherpa-onnx-zipformer-vi-2025-04-20` mang Apache-2.0 | 06 (A12): README trống, xuất xứ dữ liệu chưa rõ | Giữ 06 |
| M7 | G1 ghi giọng Piper `vais1000` là "MIT / CC-BY-4.0" | 06 (T1, T2): CC BY 4.0, phải ghi công | Giữ 06 |
| M8 | G2 khuyên WebView2 `embedBootstrapper` làm mặc định | 09 mục 3.1 giữ `offlineInstaller` vì bộ cài không được đòi mạng | Giữ 09 |
| M9 | G2 khuyên bật `load-dynamic` của `ort` để tránh `onnxruntime.dll` cũ trong System32 | LIVA dùng `ort` với `download-binaries`, không gói `onnxruntime.dll`; DLL đó không có trong `scripts/dll-allowlist.json` | Không làm: sẽ thêm một DLL phải gói |

## 5. Độ tin của ba báo cáo

- **Nhiều số do tác giả model tự công bố:** `viet-asr`, VieNeu, ZeroTTS.
- **Số đo phần lớn trên CPU máy chủ:** EPYC 9334, Xeon E5-2696 v4, 25 vCPU Xeon E5-2680 v4, một máy x86 20 nhân. Số trên CPU phổ thông rất ít. Không có số nào cho gemma-4-E4B trên CPU desktop như máy của LIVA.
- **G3 dùng một nguồn có ngày nằm sau ngày nhận báo cáo.** Nguồn 7 có địa chỉ chứa `b-2026-12-12`, và mọi số về flash attention với KV lượng tử của G3 dựa vào nguồn này.
- **Số Clang của G3 không áp được cho LIVA.** Con số "Clang nhanh hơn MSVC +69,2%" đo trên i7-6700K với một fork. Nguồn 22 của chính G3 lại có tiêu đề "Windows Clang CPU-only builds doesn't run Gemma 4 models", mà Gemma 4 là họ model LIVA đang dùng.
- **G2 có nhiều lỗi về nguồn và tên.**
  - Nguồn 3 chỉ là "unknown_url", nhưng nó đỡ các con số dung lượng.
  - Tên khoá Tauri bị viết sai: `fixedVersion` thay cho `fixedRuntime`, `perUser` thay cho `currentUser`.
  - Tiêu đề file có "Windows ML", nhưng thân bài không có nội dung nào về nó.
- **G1 có lỗi tính và lỗi ghép chú thích.**
  - Ghi ZipVoice nhanh gấp 32,6 lần F5-TTS, nhưng tính từ chính hai số của G1 chỉ ra khoảng 30,6.
  - Có chỗ chỉ số chú thích dính vào số liệu ("Compute Capability ≥8.06").

**Quy tắc dùng:** không số nào của G1–G3 được chép vào tài liệu as-built hay cột nghiệm thu của lộ trình khi chưa mở lại trang gốc hoặc đo lại trên LIVA ([không bịa số liệu](../README.md#44-không-bịa-số-liệu)).

## 6. Còn thiếu gì

### 6.1 Cần đo, nghiên cứu thêm không thay được

| Cần biết | Cách đo | Máy | Hàng liên quan |
|---|---|---|---|
| ISA thật của bản Windows: AVX2, AVX-512, AVX-VNNI | Dòng log của `liva-native-core/src/llm/engine.rs#log_load_system_info` | `liva-case` | R2-1 (2), R7-4 |
| Số luồng prefill tốt nhất | Quét `LIVA_LLM_THREADS_BATCH` (`liva-native-core/src/llm/engine.rs#llm_thread_batch_count`) bằng `scripts/llm-turn-bench.mjs` | `liva-case` | R2-3, thẻ C5 |
| KV F16 so với `Q8_0` | Mục 7, R7-2 | `liva-case` và macOS | R2-7, R7-2 |
| Parakeet INT8 so với FP32 | `wer_bench --engine parakeet` | `liva-case` | N31 |
| RTF của VieNeu khi LLM đang sinh, và RAM đỉnh | `vieneu_probe` | `liva-case` | R3-3 (3), R7-6 |
| Nemotron với đoạn dưới 1 s | Mục 7, R7-5 | Bất kỳ | R7-5, N35 |
| `release.yml` chạy trên `main` sau QD-VCRT-STATIC và QD-WAITONADDRESS | `workflow_dispatch`. Lần chạy gần nhất trên `main` là 46544406662 (đỏ, 01/12/2026). Lần xanh duy nhất sau bản sửa là 46639136875, trên nhánh `case/vcrt-fix` | CI | U2 (N36 đã đóng ngày 02/12/2026 bằng hai run này, [lộ trình §4.4](./01-lo-trinh.md#44-từ-các-hàng-n-của-đợt-đối-chiếu-30112026)) |
| Checklist máy sạch | Windows Sandbox theo QD-U2-SANDBOX, thêm các mục của R7-3 | `liva-case` | U2 |

### 6.2 Cần quyết định

- **R7-1:** sửa 09 cho khớp QD-VCRT. **Đã làm ngày 02/12/2026**, cùng đợt với tài liệu này.
- **R7-7:** vá crate để lấy con trỏ context, hay ghi R2-4 là "không làm" như QD-7.1.

### 6.3 Còn đáng nghiên cứu: bốn câu hỏi hẹp

| # | Câu hỏi | Vì sao chưa có câu trả lời | Ai làm |
|---|---|---|---|
| P1 | VieNeu v3 Turbo dùng speaker encoder nào để sinh vector giọng 192 chiều; giấy phép và bản ONNX của nó | Chặn U17b. 06 mục 8.6 để ngỏ, G1 không trả lời | Nghiên cứu web (prompt ở mục 8) |
| P2 | `viet-asr`: file LICENSE thật, dữ liệu huấn luyện, số đo độc lập, và cách chạy transducer Zipformer2 bằng ONNX Runtime mà không cần sherpa-onnx | Số của G1 là số tự công bố. Chưa biết có tránh được runtime thứ hai không | Nghiên cứu web (prompt ở mục 8) |
| P3 | Bản `llama-cpp-2` / `llama-cpp-sys-2` đầu tiên đóng gói ggml có kernel tiled cho K-quant, và có bản nào mở con trỏ context hoặc API threadpool không | Cần đọc mã các bản crate, không phải đọc web | Agent có repo (prompt ở mục 8) |
| P4 | Điều khoản phân phối lại bốn DLL VC++ lấy từ Visual Studio trên runner GitHub, và thông báo bên thứ ba phải kèm | 09 nguồn S6 chỉ ghi "licensed Visual Studio users"; G2 không nói | Nghiên cứu web (prompt ở mục 8) |

Câu hỏi pháp lý về dữ liệu cá nhân ngoài 09 mục 3.10 không đáng nghiên cứu tiếp cho Beta kín. G2 có nêu thêm Nghị định 330/2026, nhưng chưa kiểm.

## 7. Bảng đề xuất

Xếp theo ưu tiên. R7-1 là sửa tài liệu, làm ngay, không cần hàng lộ trình. Nếu lấy đề xuất lên lộ trình theo quy tắc tối đa hai đề xuất mỗi tài liệu ([lộ trình §1](./01-lo-trinh.md#1-cách-dùng), mục 5), thì nên lấy R7-2 và R7-3. R7-3 gộp vào U2 chứ không thành hàng riêng.

Đo theo cách của 05 mục 5: bản release, cắm điện, cùng model. `scripts/llm-turn-bench.mjs` chưa có cờ lặp, nên chạy năm lần mỗi mốc, ghi p50 và khoảng min–max.

| Đề xuất | Căn cứ | Nghiệm thu kiểm chứng được | Rủi ro |
|---|---|---|---|
| **R7-1** Sửa 09 cho khớp QD-VCRT và QD-VCRT-STATIC. **Đã làm 02/12/2026:** 09 viết lại mục 2, 3.2, 3.5, 4 và 6, đối chiếu ở `bdf30538` | M1 | (1) 09 mục 3.2, 3.5, mục 4 và mục 6 (điểm 2) không còn khuyên ngược quyết định đã thi hành. Mỗi chỗ dẫn QD-VCRT, nêu cái giá đã chấp nhận (không được Windows Update vá) và cách bù (cập nhật DLL theo bản phát hành). (2) Hai cổng tài liệu thoát 0 với đúng cờ CI | Không đáng kể |
| **R7-2** A/B KV F16 với flash attention bật tường minh (nâng ưu tiên R2-7) | N1 | (1) Một biến môi trường chọn kiểu KV, mặc định giữ `Q8_0`. Có test cho hàm đọc biến. (2) Trên `liva-case` và trên macOS: `prefill_ms` p50 và min–max của lượt nguội (`LIVA_KV_CACHE_FILE=0`) và lượt 2–6, cộng `kv_snapshot_probe` pha (a) và kích thước chụp (b), cho cả hai kiểu. (3) Chỉ đổi mặc định khi p50 prefill tốt hơn ra ngoài khoảng min–max của `Q8_0` mà RAM vẫn chấp nhận được. Khi đổi thì `KV_TYPE_LABEL` đổi theo, có test chứng minh file KV cũ bị bỏ, và `node scripts/e2e-gateway-ci.mjs` có model đạt 10/10 | KV F16 gấp đôi bộ nhớ; file KV cũ (N16) vô hiệu |
| **R7-3** Mở rộng checklist máy sạch của U2 | N10, N11, N12 | Checklist do chạy thật sinh ra có thêm: (a) máy đã cài sẵn một VC++ Redistributable cũ hơn bản đóng kèm, rồi cài Lyra: không sập, và Process Monitor cho thấy `msvcp140.dll` được nạp từ thư mục cài; (b) mở Lyra từ một thư mục làm việc khác thư mục cài; (c) một tài khoản có dấu tiếng Việt trong đường dẫn hồ sơ, dùng VM khác nếu Windows Sandbox không đổi được tên; (d) thông báo preflight khi thiếu `espeak-ng` và `ffmpeg`. Khi R6-4 bật ký mã: `Get-AuthenticodeSignature` trên các DLL VC++ và CUDA trong thư mục cài vẫn ra chữ ký của Microsoft và NVIDIA | Windows Sandbox có thể không làm được (c); cần một VM thường |
| **R7-4** Xác nhận ISA của bản Windows, gồm AVX-VNNI | N3 | (1) Ghi dòng log thông tin hệ thống trên `liva-case` vào hàng U2 hoặc §2 của lộ trình (gộp với R2-1 điều kiện 2). (2) Nếu AVX-VNNI tắt: dựng một bản chỉ để đo với `RUSTFLAGS="-C target-feature=+avxvnni"`, log xác nhận AVX-VNNI bật, rồi A/B `prefill_ms`. (3) Bản đòi VNNI không được phát hành; nếu nó thắng thì đưa kết quả vào quyết định `dynamic-backends` của R2-5 | Thấp; chỉ là bản đo |
| **R7-5** Đo Nemotron với đoạn nói dưới 1 s | N7 | (1) Ít nhất 20 clip dưới 1 s ("dừng", "thôi", "hey Lyra"…) lưu trong repo hoặc tạo lại được bằng lệnh. (2) Bảng tỉ lệ trả rỗng và tỉ lệ mất từ đầu, chạy có và không chèn 1 s im lặng ở đầu, cùng máy. (3) Chỉ khi chèn im lặng giảm lỗi thì thêm đệm vào đường đánh thức, kèm test | Chèn im lặng làm tăng độ trễ của đường lùi |
| **R7-6** RAM của VieNeu và chuẩn hoá văn bản cho VieNeu | N8, N9 | (1) RAM đỉnh của tiến trình khi `LIVA_TTS_VIENEU=1`, có và không nạp LLM, ghi tên CPU và số luồng. Comment "~500 MB" sửa theo số đo (gộp R3-3 điều kiện 3). (2) Thêm "email" và "deadline" vào bảng từ ngoại, có test. (3) Trong bộ thử nghe R3-6, thêm năm câu có từ tiếng Anh hoặc số; VieNeu sinh hai bản, có và không phiên âm từ tiếng Anh; ghi điểm của từng bản | Bỏ phiên âm cho VieNeu thì Piper và VieNeu nhận văn bản khác nhau; cần test cho cả hai đường |
| **R7-7** Gỡ mâu thuẫn R2-4 / QD-7.1 | M2, N2 | (1) Ghi một quyết định ở §4 của lộ trình: vá crate (`[patch.crates-io]`) để lấy con trỏ context rồi gắn threadpool bền, hoặc ghi R2-4 là "không làm". (2) Nếu chọn vá crate: A/B pool dùng một lần với pool bền ở cùng số luồng, đo `prefill_ms` và tốc độ sinh. Chỉ giữ bản vá khi tốt hơn ra ngoài khoảng min–max | Một bản vá crate phải mang theo mỗi lần nâng `llama-cpp-2` |
| **R7-8** Đo `viet-asr` ngoài lõi, có điều kiện | N6, P2 | (0) Đọc file LICENSE và nguồn dữ liệu huấn luyện; không phải Apache-2.0 rõ ràng thì dừng. (1) Chạy bằng sherpa-onnx Python ngoài lõi trên đúng 100 câu FLEURS của `wer_bench`, cùng hàm chuẩn hoá `normalize_words`. Ghi WER, RTF ở 1 và 4 luồng, RAM, tên CPU. (2) Chỉ mở hàng lộ trình (STT cho profile tối thiểu) khi WER không cao hơn số `wer_bench` của Nemotron (15,01%) | Đưa vào lõi cần runtime thứ hai hoặc tự viết giải mã transducer; đó là việc lớn, chỉ bàn sau khi có số |

## 8. Prompt cho các câu hỏi còn mở

P1, P2 và P4 viết cho công cụ nghiên cứu web, nên tự chứa đủ bối cảnh vì công cụ đó không đọc được repo. P3 viết cho một agent có repo. Kết quả nhận về được đối chiếu theo đúng cách của tài liệu này trước khi sửa 05, 06, 09 hay lộ trình.

**P1. Speaker encoder của VieNeu-TTS v3 Turbo**

```text
Bối cảnh: Tôi phát triển một trợ lý giọng nói tiếng Việt chạy ngoại tuyến (Rust, ONNX Runtime, không Python lúc chạy). Tôi đã port VieNeu-TTS v3 Turbo sang Rust và đọc giọng từ file voices_v3_turbo.json, trong đó mỗi giọng có một vector speaker_emb 192 chiều. Tôi muốn người dùng tự nhân bản giọng từ một file wav 3–8 giây, nên cần sinh được vector đó từ âm thanh.

Câu hỏi:
1. VieNeu-TTS v3 Turbo (và v3 Nano) sinh speaker_emb 192 chiều bằng mô hình speaker encoder nào (tên, kho, commit hoặc revision)? Trích đúng dòng mã hoặc tài liệu chứng minh.
2. Giấy phép của speaker encoder đó, và giấy phép của dữ liệu huấn luyện nó (nếu nêu).
3. Có bản ONNX chính thức hoặc cộng đồng không? URL, kích thước, đầu vào (tần số lấy mẫu, đặc trưng fbank hay waveform) và đầu ra.
4. moss_audio_tokenizer có nhánh encode (âm thanh → mã) ở dạng ONNX không? URL và giấy phép.
5. Quy trình chính chủ để thêm một giọng mới: bước nào, cần mẫu dài bao nhiêu, có bước chuẩn hoá âm lượng hay khử ồn không.

Quy tắc trả lời:
- Chỉ dùng nguồn chính chủ: kho mã, model card, tài liệu của tác giả. Mỗi khẳng định kèm URL và ngày đọc.
- Không tìm thấy thì ghi "không tìm thấy" kèm nơi đã tìm; không suy đoán.
- Tách rõ điều đọc được trong mã với điều tác giả viết trong README.
- Không đưa số đo chất lượng hay tốc độ nếu không có nguồn ghi rõ máy đo.
- Trả lời theo đúng năm mục trên, mỗi mục một đoạn ngắn, cuối cùng là bảng nguồn (tên, URL, giấy phép, ngày đọc).
```

**P2. Model ASR `viet-asr` (Zipformer2)**

```text
Bối cảnh: Trợ lý giọng nói tiếng Việt chạy ngoại tuyến trên PC Windows, lõi Rust, đã có ONNX Runtime (crate ort) cho STT, TTS và VAD; không có sherpa-onnx và không muốn thêm runtime C++ thứ hai. ASR hiện tại: NVIDIA parakeet-ctc-0.6b-Vietnamese (ONNX FP32, khoảng 2,5 GB) và Nemotron 3.5 ASR streaming 0.6B INT4 (khoảng 0,8 GB). Tôi đang xét coflar-ai/viet-asr (kho dangvansam/viet-asr, Zipformer2 transducer khoảng 86M tham số, gói ONNX int8 khoảng 78 MB, công bố khoảng 04/11/2026) làm ASR cho bộ cài nhẹ.

Câu hỏi:
1. Giấy phép thật: mở file LICENSE của kho mã và của kho model (Hugging Face); ghi nguyên văn tên giấy phép. Có điều khoản nào riêng cho trọng số không?
2. Dữ liệu huấn luyện: liệt kê từng bộ và giấy phép của từng bộ. Có bộ nào phi thương mại (CC-BY-NC hoặc tương đương) không?
3. Số đo độc lập (không phải của nhóm tác giả) về WER và tốc độ trên CPU phổ thông (Intel Core / AMD Ryzen desktop hoặc laptop). Ghi rõ bộ dữ liệu, cách chuẩn hoá văn bản, máy đo, ngày.
4. Gói ONNX gồm những file nào (encoder, decoder, joiner, tokens)? Hình dạng đầu vào và đầu ra của từng đồ thị; đặc trưng đầu vào (fbank bao nhiêu chiều, tham số).
5. Có hiện thực công khai nào chạy Zipformer transducer bằng ONNX Runtime trực tiếp, không qua sherpa-onnx (Rust, C++ hoặc Python thuần onnxruntime)? URL, giấy phép, mức hoàn thiện (greedy search, modified beam search, streaming).

Quy tắc trả lời:
- Mỗi khẳng định kèm URL và ngày đọc.
- Tách bảng "số do tác giả công bố" và bảng "số đo độc lập".
- Không dùng số đo trên CPU máy chủ (EPYC, Xeon) để kết luận cho PC.
- Không tìm thấy thì ghi "không tìm thấy"; không suy đoán.
- Kết thúc bằng một đoạn: có chạy được trên ONNX Runtime thuần không, cần tự viết những phần nào.
```

**P3. Phiên bản crate `llama-cpp-2` (cho agent có repo)**

```text
Repo LIVA, đọc tài liệu docs/04-ke-hoach/11-doi-chieu-nghien-cuu-nguon-thu-hai.md mục 3.1 và mục 4 (M2) trước. Chỉ đọc, không sửa file nào, không đổi Cargo.lock.

Hiện tại Cargo.lock khoá llama-cpp-2 và llama-cpp-sys-2 bản 0.1.156; bản đó đóng gói GGML 0.19.0 và LlamaContext giữ con trỏ context ở dạng pub(crate).

Trả lời, mỗi ý kèm bằng chứng (tên bản crate, đường dẫn file trong gói, dòng):
1. Bản llama-cpp-sys-2 đầu tiên (nếu có) mà ggml đóng gói có kernel tiled cho K-quant trên CPU (tìm theo PR llama.cpp #27851 hoặc theo mã trong ggml/src/ggml-cpu). Ghi GGML_VERSION của bản đó.
2. Bản llama-cpp-2 nào (nếu có) mở được con trỏ llama_context, hoặc có API gắn threadpool (llama_attach_threadpool) hay đặt số luồng sau khi tạo context.
3. Từ 0.1.156 lên bản ở ý 1: API nào LIVA đang gọi bị đổi hoặc bị bỏ (tìm trong liva-native-core/src/llm/engine.rs). Liệt kê, không sửa.
4. Bản crate mới nhất còn hỗ trợ Gemma 4 (prompt format <|turn>) mà không đổi Cargo feature của LIVA.

Cách làm: tải mã nguồn crate bằng `cargo download` hoặc lấy từ crates.io vào thư mục tạm ngoài repo; không chạy `cargo update` trong repo.
Báo kết quả theo mẫu: bảng (ý, bản crate, bằng chứng, kết luận), rồi mục "chưa kiểm".
```

**P4. Phân phối lại DLL VC++ đóng kèm ứng dụng**

```text
Bối cảnh: Ứng dụng desktop Windows (Tauri v2, Rust, có mã C++ biên dịch bằng MSVC) được dựng trên runner GitHub Actions windows-latest có sẵn Visual Studio. Bộ cài NSIS cài theo người dùng (không cần quyền quản trị) và chép bốn DLL msvcp140.dll, msvcp140_1.dll, vcruntime140.dll, vcruntime140_1.dll từ thư mục redist của Visual Studio trên runner vào cạnh file .exe (cài app-local, không chạy vc_redist). Ứng dụng phát hành miễn phí, mã nguồn mở.

Câu hỏi:
1. Điều khoản giấy phép Visual Studio (Distributable Code, danh sách REDIST) hiện hành cho phép phân phối bốn DLL trên theo cách app-local không? Trích nguyên văn điều khoản và URL.
2. Bản Visual Studio có sẵn trên runner GitHub-hosted (bản Enterprise do GitHub cấp phép) có cho người dùng runner quyền phân phối lại Distributable Code không? Tìm điều khoản của GitHub hoặc Microsoft nói về việc này.
3. Bộ cài phải kèm thông báo hay điều khoản gì cho bốn DLL (ví dụ yêu cầu EULA cuối không kém bảo vệ hơn, cấm đổi tên file)?
4. Microsoft có tài liệu nào về rủi ro khi DLL VC++ app-local cũ hơn toolset đã dựng các DLL C++ khác trong cùng tiến trình (ví dụ lỗi std::mutex với toolset 14.40 trở lên)? Phiên bản tối thiểu cần đóng kèm là bao nhiêu?

Quy tắc trả lời:
- Chỉ dùng nguồn của Microsoft, GitHub, hoặc văn bản giấy phép. Mỗi ý kèm URL và ngày đọc.
- Không tìm thấy thì ghi "không tìm thấy"; không suy đoán.
- Đây không phải ý kiến pháp lý; ghi rõ chỗ nào cần người có chuyên môn đọc lại.
```

## 9. Điều chưa kiểm

1. Không con số nào của G1–G3 được mở lại ở trang gốc.
2. Issue #28368 của llama.cpp (N5) chưa mở.
3. Kết luận "bản Windows không có AVX-VNNI" (N3) suy từ `build.rs` của crate và các file CMake, chưa có log chạy trên Windows.
4. Chi phí của pool luồng dùng một lần (N2) chưa đo trên máy nào.
5. RAM đỉnh 2,3 GB của VieNeu (N8) chưa đo trên LIVA; không rõ nguồn đo đường chạy nào.
6. Thời hạn chứng thư 460 ngày, việc CUDA 13 bỏ Pascal và Nghị định 330/2026 (đều từ G2) chưa kiểm.
7. Các quyết định `QD-*` và số run của thẻ C1 lấy từ `DECISIONS.md` trên Google Drive (đọc 02/12/2026) và từ `gh run list`; `DECISIONS.md` không nằm trong repo.
8. Phần đối chiếu từng dòng do ba phiên đọc song song làm. Những dòng không nằm trong danh sách đã kiểm lại ở đầu tài liệu thì mang mức tin của phiên đọc.

## Liên quan

- [Lộ trình và việc còn mở](./01-lo-trinh.md): U2, N31, N35, N36, mục 4 (đã đóng) và mục 5.3 (không làm)
- [Nghiên cứu prefill CPU trên Windows](./05-nghien-cuu-prefill-cpu-windows.md): R2-1…R2-7, đặc biệt R2-4 và R2-7
- [Nghiên cứu ASR và TTS tiếng Việt](./06-nghien-cuu-asr-tts-tieng-viet.md): R3-1…R3-7, mục 8 (điều chưa kiểm)
- [Nghiên cứu phát hành Beta trên Windows](./09-nghien-cuu-phat-hanh-beta-windows.md): R6-1…R6-10, mục 3.2 đã sửa theo R7-1
- [Harness và system prompt](../01-kien-truc/05-harness-va-system-prompt.md#8-kv-prefix-warm-up-và-tái-sử-dụng): KV prefix, warm-up và file KV
- [Crate liva-desktop (src-tauri)](../02-thanh-phan/07-liva-desktop-src-tauri.md): cấu hình đóng gói hiện tại
