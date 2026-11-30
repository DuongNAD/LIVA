---
title: "Nghiên cứu: giảm độ trễ prefill của llama.cpp trên CPU Windows"
updated: 2026-11-30
commit: 6c7357cf
status: living
covers:
  - liva-native-core/src/llm/engine.rs
  - liva-native-core/src/llm/kv_cache_file.rs
  - liva-native-core/src/governor.rs
  - liva-native-core/Cargo.toml
  - .cargo/config.toml
---

# Nghiên cứu: giảm độ trễ prefill của llama.cpp trên CPU Windows

Tài liệu này tìm các cách đang có để rút ngắn **prefill** (xử lý prompt trước token đầu) của llama.cpp trên CPU x86 chạy Windows: Intel lai lõi P/E, AMD Zen 4/5, AVX2 và AVX-512. Bối cảnh của Lyra: prompt 500–1 500 token, tiền tố hệ thống (persona) ổn định, một engine sau một mutex, `n_ctx` mặc định 4096, crate `llama-cpp-2` 0.1.156 (bản khoá trong `Cargo.lock`). Đề xuất mang tên tạm `R2-1`…`R2-7` và **chưa** được thêm vào [lộ trình](./01-lo-trinh.md).

**Cách đọc nguồn và giới hạn.** Nguồn web được đọc ngày 30/11/2026 qua công cụ đọc web của phiên (WebFetch). Công cụ đó trả **bản tóm lược do model sinh**, không trả nguyên văn, và với trang dài chỉ đọc khoảng 100 000 ký tự đầu (PR #8672 và #6414 bị cắt như vậy). Tên tuỳ chọn, hằng số và số đo của nguồn ngoài lấy từ bản tóm lược đó; chỗ nào cần làm căn cứ thiết kế thì nên mở lại đúng trang. Riêng mã llama.cpp **mà Lyra thực sự biên dịch** được đọc trực tiếp từ gói `llama-cpp-sys-2` 0.1.156 trong thư mục registry của Cargo trên máy phiên làm việc (nguồn S13), không qua công cụ tóm lược. Mọi con số của nguồn ngoài là **số của họ, trên máy của họ**, kèm link; tài liệu này không suy ra số cho Lyra. Chưa chạy benchmark nào trên Windows trong đợt này.

## 1. Nguồn

| # | Nguồn | URL | Giấy phép | Loại | Ngày đọc |
|---|---|---|---|---|---|
| S1 | llama.cpp, tài liệu build | https://github.com/ggml-org/llama.cpp/blob/master/docs/build.md và bản raw cùng đường dẫn | MIT (LICENSE ở gốc kho) | Tài liệu chính thức | 30/11/2026 |
| S2 | llama.cpp discussion #572 "Performance 3x better when use performance core only on Intel gen 12th cpu" (mở 28/03/2023) | https://github.com/ggml-org/llama.cpp/discussions/572 | Thảo luận trên kho MIT; số đo là của người đăng | Thảo luận | 30/11/2026 |
| S3 | llama.cpp PR #8672 "Threadpool: take 2" (merge 29/08/2024) | https://github.com/ggml-org/llama.cpp/pull/8672 | MIT | PR | 30/11/2026 |
| S4 | llama.cpp PR #6414 "Improve cpu prompt eval speed" (llamafile sgemm, merge 16/04/2024) | https://github.com/ggml-org/llama.cpp/pull/6414 | MIT | PR | 30/11/2026 |
| S5 | llama.cpp PR #12332 "Block interleaving support for Q4_K quantization for x86 AVX2 architecture" (merge 20/03/2025) | https://github.com/ggml-org/llama.cpp/pull/12332 | MIT | PR | 30/11/2026 |
| S6 | llama.cpp PR #17690 "ggml-zendnn : add ZenDNN backend for AMD CPUs" (merge 06/12/2025) | https://github.com/ggml-org/llama.cpp/pull/17690 | MIT (phần llama.cpp) | PR | 30/11/2026 |
| S7 | README của ZenDNN | https://github.com/amd/ZenDNN | Trang chỉ trỏ tới file LICENSE, **chưa kiểm** loại giấy phép | README | 30/11/2026 |
| S8 | llama.cpp PR #16391 "server : host-memory prompt caching" (mở 02/10/2025, trang ghi đã merge) | https://github.com/ggml-org/llama.cpp/pull/16391 | MIT | PR | 30/11/2026 |
| S9 | README của `tools/server` | https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md | MIT | Tài liệu chính thức | 30/11/2026 |
| S10 | Justine Tunney, "LLaMA Now Goes Faster on CPUs" (31/03/2024; địa chỉ cũ justine.lol/matmul chuyển hướng tới đây) | https://jart.dev/matmul/ | Bài viết; bài ghi các kernel khi đưa vào llama.cpp đã đổi giấy phép từ Apache 2.0 sang MIT | Bài của tác giả kernel | 30/11/2026 |
| S11 | Microsoft Learn, "Quality of Service" (ms.date 14/07/2025) | https://learn.microsoft.com/en-us/windows/win32/procthread/quality-of-service | Tài liệu công khai | Tài liệu chính thức | 30/11/2026 |
| S12 | Liu, Chen, Zhang, "Speculative Prefill: Turbocharging TTFT with Lightweight and Training-Free Token Importance Estimation", arXiv:2502.02789 (ICML 2025) | https://arxiv.org/abs/2502.02789 | Bài báo; chưa kiểm giấy phép | Bài báo (chỉ đọc tóm tắt qua kết quả tìm kiếm) | 30/11/2026 |
| S13 | Mã llama.cpp đóng gói trong crate `llama-cpp-sys-2` 0.1.156 và crate `llama-cpp-2` 0.1.156 (kho https://github.com/utilityai/llama-cpp-rs) | Thư mục registry của Cargo trên máy phiên làm việc: `build.rs` và `Cargo.toml` của `llama-cpp-sys-2`; trong `llama.cpp/`: `ggml/CMakeLists.txt`, `ggml/src/ggml-cpu/CMakeLists.txt`, `ggml/src/ggml-cpu/ggml-cpu.c`, `ggml/src/ggml-cpu/repack.cpp`, `ggml/src/ggml.c`, `src/llama-context.cpp`, `src/models/gemma4.cpp`, `common/common.cpp`, `common/arg.cpp`, `include/llama.h`; `src/context/params/get_set.rs` của `llama-cpp-2` | llama.cpp: MIT; hai crate: `MIT OR Apache-2.0` (trường `license` trong `Cargo.toml` của crate) | Mã nguồn, đọc nguyên văn | 30/11/2026 |

Hai nguồn **không đọc được** và không dùng số nào từ chúng: bài của AMD "Accelerate llama.cpp on AMD EPYC: ZenDNN…" (công cụ hết thời gian chờ hai lần) và bài Phoronix so llama.cpp trên Windows với Linux (trả 403). Không tìm được bảng số nào của llama.cpp quét `n_ubatch` trên CPU, cũng không tìm được bảng so KV `f16` với `q8_0` cho prefill trên CPU; ba lần tìm chỉ ra số của GPU hoặc của nhánh khác (`ik_llama.cpp`).

## 2. Hiện trạng của LIVA

Đối chiếu ở `6c7357cf` bằng grep và đọc trực tiếp.

### 2.1 Tham số context

- Hai chỗ tạo context, `liva-native-core/src/llm/engine.rs#LlamaRouterManager::swap_model` và `liva-native-core/src/llm/engine.rs#LlamaRouterManager::load_engine_blocking`, cùng đặt: `n_batch` = `n_ctx`, KV `Q8_0` cho cả K và V, `n_threads` = `n_threads_batch` = cùng một số. **Không** gọi `with_n_ubatch` và `with_flash_attention_policy` (dù crate có hai hàm này, S13 `get_set.rs`).
- Vì vậy `n_ubatch` lấy mặc định của `llama_context_default_params`: **512** (S13, `src/llama-context.cpp`). Prefill theo khúc của N18 chia đúng theo cỡ này: `liva-native-core/src/llm/engine.rs#effective_ubatch` và `liva-native-core/src/llm/engine.rs#prefill_tail_with` hỏi cờ huỷ trước mỗi khúc.
- Flash attention: mặc định của C API là `LLAMA_FLASH_ATTN_TYPE_AUTO`; khi V là kiểu lượng tử hoá, llama.cpp tự chuyển sang bật và ghi log "enabling flash_attn since it is required for quantized V cache"; nếu FA bị tắt hẳn thì tạo context thất bại (S13, `src/llama-context.cpp`). Suy từ code: Lyra **đang chạy FA trên CPU** do chọn V `Q8_0`, không phải do cấu hình riêng.
- `swa_full` mặc định của C API là `true` (S13). Gemma 4 dùng attention cửa sổ trượt xen kẽ (`swa_type = LLAMA_SWA_TYPE_STANDARD` trong `src/models/gemma4.cpp`, S13). Lyra không đổi `swa_full`, nên bộ nhớ KV cửa sổ trượt giữ đủ độ dài; suy luận (chưa kiểm bằng test): đây là điều kiện để việc dùng lại tiền tố chung của `generate_completion` đúng với gemma-4, nên không được tắt để tiết kiệm RAM.
- Số luồng: `liva-native-core/src/llm/engine.rs#llm_thread_count` đọc `LIVA_LLM_THREADS`, mặc định `liva-native-core/src/llm/engine.rs#default_llm_threads` = nửa số luồng logic, kẹp 4–8. Comment trên hàm đó có bảng đo 10/10/2026 trên i5-14600KF (6 P + 8 E, 20 luồng logic), gemma-4-E4B Q4_K_XL, prefill 2 220 token: 4 luồng 69,4 s; 6 luồng 55,6 s; 8 luồng 51,1 s; 12 luồng 53,0 s; 14 luồng 71,5 s (số của người viết code, chưa đo lại). Không có ghim luồng, không có số luồng riêng cho prefill.

### 2.2 Bản build llama.cpp

- `liva-native-core/Cargo.toml:83` khai báo `llama-cpp-2` với `default-features = false` và chỉ bật `mtmd`. Crate `llama-cpp-2` mặc định bật `openmp`, nên Lyra **tắt OpenMP** và dùng threadpool riêng của ggml (S13, `Cargo.toml` của `llama-cpp-2`).
- `build.rs` của `llama-cpp-sys-2` (S13): nếu không có `-C target-cpu=native` thì đặt `GGML_NATIVE=OFF` và chỉ bật cờ ISA theo `CARGO_CFG_TARGET_FEATURE`. Bảng ánh xạ có `avx`, `avx2`, `avx512bf16`, `avx512vbmi`, `avx512vnni`, `avxvnni`, `bmi2`, `f16c`, `fma`, `sse4.2`, **không có `avx512f`**, nên cờ `GGML_AVX512` không bao giờ được bật từ đây. `.cargo/config.toml` của repo không đặt `target-cpu` hay `RUSTFLAGS`, và grep `target-cpu`, `RUSTFLAGS` trong repo (ngoài lưu trữ) không ra kết quả.
- Trong `ggml/CMakeLists.txt` (S13), khi `GGML_NATIVE` bị đặt OFF trên máy không biên dịch chéo, các tuỳ chọn `GGML_SSE42`, `GGML_AVX`, `GGML_AVX2`, `GGML_BMI2` mặc định ON, còn `GGML_AVX512` mặc định OFF; với MSVC, `GGML_AVX2` thêm `/arch:AVX2` và định nghĩa `GGML_AVX2 GGML_FMA GGML_F16C` (`ggml/src/ggml-cpu/CMakeLists.txt`). Suy từ hai file đó (**chưa kiểm bằng log build Windows**): bản Windows của Lyra có kernel AVX2 nhưng **không có kernel AVX-512**, kể cả trên Zen 4/5; và binary đòi CPU có AVX2.
- `GGML_LLAMAFILE` (kernel tinyBLAS của S4) mặc định ON trong `CMakeLists.txt` gốc của llama.cpp; `build.rs` chỉ tắt nó cho Android (S13). Biến `LLAMA_LIB_PROFILE` mặc định `Release`, nên phần C++ luôn biên dịch Release kể cả khi Rust build debug (S13, `build.rs`).
- **Cargo feature `openblas` của Lyra rỗng:** `liva-native-core/Cargo.toml:125` là `openblas = []`, không bật gì của `llama-cpp-2`, và grep `openblas` trong mã Rust không ra chỗ nào đọc nó. Vậy `cargo build --features openblas` mà `CLAUDE.md` và [tổng quan kiến trúc](../01-kien-truc/01-tong-quan-va-tam-nhin.md) nhắc tới cho ra **đúng bản CPU mặc định**. Thêm nữa, danh sách `include` trong `Cargo.toml` của `llama-cpp-sys-2` 0.1.156 không chứa thư mục `ggml/src/ggml-blas/`, và tìm file trong gói không thấy thư mục đó; suy luận (chưa thử build): feature `mkl` của crate (đặt `GGML_BLAS=ON`) khó biên dịch được từ gói đã phát hành.

### 2.3 Những gì đã có để tránh prefill

| Cơ chế | Ở đâu | Số đo đã có (số của người điều phối, macOS M5, bản debug, gemma-4-E4B) |
|---|---|---|
| Dùng lại tiền tố chung theo token | `liva-native-core/src/llm/engine.rs#LlamaRouterManager::generate_completion` | Sau N10d: mỗi lượt còn prefill khoảng 140–180 token, `prefill_ms` 1 443–1 886 ở lượt 3–6 ([harness §8](../01-kien-truc/05-harness-va-system-prompt.md#8-kv-prefix-warm-up-và-tái-sử-dụng)) |
| Prefill theo khúc `n_ubatch`, huỷ giữa khúc (N18) | `liva-native-core/src/llm/engine.rs#prefill_tail_with` | Không có số riêng |
| Lưu/nạp KV persona ra file (N16) | `liva-native-core/src/llm/engine.rs#LlamaRouterManager::warm_up_prefix`, khoá ở `liva-native-core/src/llm/kv_cache_file.rs#key_for_model` (có `liva-native-core/src/llm/kv_cache_file.rs#KV_TYPE_LABEL`) | Lượt 1 sau khởi động: wall 4 974 ms → 413 ms |
| Chụp KV vào RAM quanh lời gọi phụ (N27) | `liva-native-core/src/llm/engine.rs#LlamaRouterManager::with_kv_snapshot` | Persona 545 token: warm-up lại p50 5 511,3 ms, chụp + nạp RAM p50 1,1 ms |
| Prefill trước từ bản STT tạm (N25, tắt mặc định) | `liva-native-core/src/llm/engine.rs#LlamaRouterManager::prefill_ahead_budgeted`, gọi từ `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::handle_speculative_prefill` | Chưa có số |

Hệ quả cho nghiên cứu này (suy từ bảng): sau N16, N27 và N10d, phần prefill còn lại ở lượt ấm là **đuôi ngắn hơn một khúc 512 token**. Cách làm prefill nhanh hơn cho đuôi đó là kernel matmul, số luồng và cách xếp luồng; `n_ubatch` chỉ còn tác dụng khi đuôi dài hơn 512 (lần khởi động chưa có file KV, kết quả công cụ dài, sau khi `trim_messages` cắt bậc). **Mọi số đo ở bảng trên là của macOS M5**; chưa có số nào của Lyra trên Windows (hàng U2 của lộ trình).

### 2.4 Ưu tiên tiến trình trên Windows

- Hàm `set_process_below_normal` (bản `cfg(windows)` ở `liva-native-core/src/governor.rs:622-635`) hạ tiến trình xuống `BELOW_NORMAL_PRIORITY_CLASS` khi phát hiện game toàn màn hình. S11 ghi Windows có thể suy ra mức QoS thấp hơn từ việc luồng chạy ở ưu tiên thấp, và mức QoS thấp có thể đưa luồng sang lõi hiệu quả.
- Ngược lại, luồng worker của ggml ở mức ưu tiên mặc định tự gọi `SetThreadInformation(ThreadPowerThrottling)` với `StateMask = 0`, tức xin không bị tiết lưu tốc độ; comment ở đó ghi Windows 11 mới "park" lõi mạnh tay và hay dồn mọi luồng vào 4 lõi đầu (S13, `ggml_thread_apply_priority` trong `ggml-cpu.c`). Theo S11, gắn nhãn luồng bằng `SetThreadInformation` là một nguồn xếp mức QoS High. Đoạn đó nằm sau `#if _WIN32_WINNT >= 0x0602`; chưa kiểm giá trị `_WIN32_WINNT` lúc Lyra biên dịch.

## 3. Các phương án

Cột "Lợi theo nguồn" chỉ chép số của nguồn kèm máy; ô trống nghĩa là không tìm được số. Cột "Áp cho Lyra" là đánh giá của tài liệu này.

| # | Phương án | Lợi theo nguồn | Hiện trạng LIVA | Áp cho Lyra |
|---|---|---|---|---|
| 3.1 | Kernel matmul CPU cho batch (tinyBLAS/llamafile sgemm) | S4: Ryzen 5950X 16 luồng, llama 7B Q4_0 pp512 24,60 → 32,34 t/s, F16 pp512 27,70 → 42,74 t/s; tg128 gần như không đổi. S10: i9-14900K, Mistral 7B q8_0 prompt 40 (llama.cpp 26/03/2024) → 63 t/s (llamafile 0.7). Chỉ q8_0, f16, q4_1, q4_0, f32 (và bf16), không có K-quant | Đã bật mặc định (§2.2) | Không còn gì để bật. File chat của Lyra là `UD-Q4_K_XL` (`data/models-manifest.json`), tức K-quant, nên phần lớn lợi của tinyBLAS không áp trực tiếp; chưa kiểm tỷ lệ kiểu tensor trong file |
| 3.2 | Đóng gói lại trọng số Q4_K thành khối xen kẽ cho AVX2 (repack) | S5: Ryzen 5 7600X 6 luồng, Llama 7B Q4_K_M pp512 45,80 → 73,77 t/s (+61,06 %), Q4_K_S 46,60 → 81,87 t/s (+75,68 %); tg128 giảm 1,77–2,01 % | Có trong mã đóng gói (S13, `repack.cpp`: `Q4_K` → `q4_K_8x8_q8_K` khi CPU có AVX2 và số hàng chia hết cho 8; `Q5_K`, `Q6_K`, `Q8_0` chỉ được repack trên ARM) | Đã có nếu bản build có AVX2 (§2.2). Tensor Q5_K/Q6_K trong file UD không được repack trên x86. Không cần làm gì ngoài xác nhận bằng log (R2-1) |
| 3.3 | Kernel AVX-512 (Zen 4/5, Intel đời có AVX-512) | S10: Threadripper PRO 7995WX, Mistral 7B q8_0 prompt 283 (llama.cpp 29/03/2024) → 382 t/s (llamafile 0.7), f16 197 → 485 t/s; S4 ghi tinyBLAS có AVX-512 nhờ thanh ghi rộng hơn. Không tìm được số AVX-512 cho Q4_K | **Không có**: `build.rs` không bật `GGML_AVX512` (§2.2) | Có thể đáng trên Zen 4/5, nhưng lợi cho Q4_K chưa có nguồn. Bật bằng `target-cpu=native` làm binary không chạy được trên máy thiếu AVX-512; cách phát hành được là nhiều biến thể CPU nạp lúc chạy (`GGML_CPU_ALL_VARIANTS` cần `GGML_BACKEND_DL`, S13 `ggml/CMakeLists.txt`; crate có feature `dynamic-backends` bật cả hai). R2-5 |
| 3.4 | Số luồng prefill riêng (`n_threads_batch`) | S4: Xeon v2 4 lõi/8 luồng, llama 1B F16 pp512 52,88 t/s (4 luồng) và 60,47 t/s (8 luồng). S3: Max Krasnyansky ghi dùng `std::thread::hardware_concurrency()` làm khởi động cả luồng của lõi E trên Intel đời 13/14 | Prefill và sinh dùng cùng một số (§2.1) | Có. Bảng 10/10/2026 của chính Lyra (§2.1) chỉ đo prefill và lượt chat cùng lúc theo một số luồng; prefill và sinh có thể có điểm tối ưu khác nhau, chưa đo tách. R2-3 |
| 3.5 | Ghim luồng lên lõi P (cpumask, strict) | S2 (Linux, `numactl -C 0-5 -t 6`, i7-12700H, 03/2023): **sinh** 7B q4_0 481,99 → 201,83 ms mỗi lượt chạy 32 token, 65B 4 068,66 → 1 357,09 ms; không có số prefill. Một bình luận 01/2025 trên Windows 10 (12700F): ép affinity vào lõi P vẫn không chặn hết việc dùng lõi E. S3: threadpool có mask CPU, đặt chặt hay lỏng, mức poll, ưu tiên; số pp512 trên Xeon W-2225 17,46 → 17,51 (ngang) | Không ghim. `llama-cpp-2` 0.1.156 không có API threadpool an toàn (grep `threadpool` trong `src/` của crate: không có); C API có `llama_attach_threadpool` (S13, `llama.h`). Phát hiện lõi E trong `common/common.cpp` chỉ chạy trên Linux x86-64, Windows rơi về số lõi vật lý (S13) | Chỉ trên Intel lai, sau R2-3, vì nguồn chỉ có số của bước sinh và trên Linux. R2-4 |
| 3.6 | Tăng `n_ubatch` (256/1024/2048 so với 512) | Không tìm được số CPU. S1: BLAS chỉ giúp prefill với batch lớn hơn 32 (mặc định 512). Theo S13, bộ đệm tính toán được dự trữ cho `min(n_ctx, n_ubatch)` token, nên lớn theo `n_ubatch` | Mặc định 512 (§2.1) | Chỉ có tác dụng với đuôi dài hơn 512 (§2.3). Tăng thì khúc huỷ của N18/N25 thô hơn và RAM tăng. R2-6, chỉ đo |
| 3.7 | KV `f16` thay `Q8_0` | Không tìm được số CPU có nguồn | `Q8_0`, kéo theo FA bắt buộc (§2.1) | Chưa có lý do đổi. Đổi kiểu KV làm mọi file của N16 thành vô hiệu (khoá có `KV_TYPE_LABEL`), gấp đôi kích thước chụp của N27, và FA chuyển về `auto`. R2-7, chỉ đo, ưu tiên thấp |
| 3.8 | Flash attention trên CPU bật/tắt | Không tìm được số CPU của nhánh chính llama.cpp | Đang bật, do V `Q8_0` (§2.1) | Không tắt được khi còn V `Q8_0`. Chỉ cân nhắc trong R2-7 |
| 3.9 | Lưu/nạp trạng thái chuỗi (`llama_state_seq_*`) | S8: prompt cache trong RAM của server (`--cache-ram`, mặc định 8192 MiB theo S9), chọn mục theo độ giống tiền tố; trang PR không có số đo | Đã có: N16 (file) và N27 (RAM), số đo ở §2.3 | Không có gì mới. Phần còn mở là của N16 (nạp lại sau tráo model) |
| 3.10 | Dùng lại khúc sau chỗ lệch bằng dời KV (`--cache-reuse`) | S9: mặc định 0 (tắt) | Không dùng; đã xét ở [đối chiếu harness bên ngoài §2.2](./03-doi-chieu-harness-ben-ngoai.md#22-dùng-lại-khúc-kv-nằm-sau-chỗ-lệch---cache-reuse-n_cache_reuse) | Không, như kết luận ở đó |
| 3.11 | Prefill suy đoán | S12: chọn token quan trọng bằng model nhỏ, chỉ đưa token đó cho model lớn; bài báo ghi tới 87 % giảm TTFT (số của họ, trên cụm GPU với Llama-3.1-405B) | N25: prefill trước nguyên văn từ bản STT tạm, tắt mặc định, chưa có số | Lấy hướng của N25 (không bỏ token), không lấy S12 (xem mục 4) |
| 3.12 | BLAS ngoài (OpenBLAS, oneMKL) | S1: "may lead to some performance improvements in prompt processing", "doesn't affect the generation performance"; không có số | Feature `openblas` của Lyra rỗng; gói crate không chứa `ggml-blas` (§2.2) | Không, xem mục 4 |
| 3.13 | Backend ZenDNN (AMD) | S6: EPYC 9004 (Zen 4) 96 luồng, LLaMA 3.1 8B BF16 pp512 423,40 → 624,61 t/s; chỉ F32/BF16, không nhận trọng số lượng tử hoá | Không có | Không, xem mục 4 |
| 3.14 | OpenMP thay threadpool ggml | S3: slaren ghi dưới WSL threadpool chậm hơn OpenMP nhiều; trên các máy khác số pp gần ngang | Tắt OpenMP (§2.2) | Chưa có số Windows; chỉ đo nếu R2-3/R2-4 cho thấy vấn đề ở đồng bộ luồng |

## 4. Không nên làm

- **Bật `-C target-cpu=native` cho bản phát hành.** Nó bật `GGML_NATIVE` và AVX-512 trên máy build, nhưng binary sẽ dùng lệnh mà máy người dùng có thể không có; S1 ghi bản build mặc định "built for the hardware that is connected to the system at that time". Chỉ dùng cho phép đo trên máy dev (R2-5).
- **Bỏ phần lớn token prompt theo kiểu Speculative Prefill (S12).** Cách đó cần thêm một model nháp chạy trên cùng CPU đang là nút thắt, và kết quả của model lớn đổi theo token bị bỏ. Với Lyra, persona và lịch sử đã được dùng lại qua KV (§2.3), phần còn phải prefill là câu mới và khối ký ức, đúng phần không nên bỏ. N25 đã đi theo hướng không bỏ token.
- **Giải mã suy đoán và tra cứu n-gram (`--spec-type`, S9) để làm nhanh prefill.** Các cơ chế đó chỉ tăng tốc bước sinh, không đụng tới prefill.
- **ZenDNN.** README của ZenDNN chỉ liệt kê build trên Ubuntu và RHEL, không có Windows (S7); backend chỉ nhận trọng số F32/BF16 (S6), trong khi Lyra chạy file 4-bit. Giấy phép chưa kiểm.
- **OpenBLAS hoặc oneMKL trước khi có số.** Gói `llama-cpp-sys-2` 0.1.156 không chứa mã `ggml-blas` (§2.2), nên muốn dùng phải tự vendor llama.cpp; S1 không đưa số nào, và Lyra đã có tinyBLAS cùng repack AVX2. Feature `openblas` rỗng hiện tại nên được gỡ hoặc ghi đúng (R2-2), không nên "nối cho đủ".
- **Tắt `swa_full` để giảm RAM KV của gemma-4.** Suy luận ở §2.1: dùng lại tiền tố cần đủ KV của các lớp cửa sổ trượt.
- **Đổi KV sang 4-bit cho nhanh.** comment đầu `liva-native-core/src/llm/sidecar.rs` (grep `liva-native-core/src` ngoài chính file đó chỉ thấy lời re-export trong `llm/mod.rs`, tức không thuộc đường chạy của engine) ghi bất biến KV không thấp hơn `Q8_0`; không có nguồn nào cho thấy KV 4-bit làm prefill CPU nhanh hơn.
- **Tăng số luồng quá số lõi P trên Intel lai mà không đo.** Bảng 10/10/2026 của Lyra (12 và 14 luồng chậm hơn 8) và S2 cùng chiều.
- **Lấy số của nguồn làm mục tiêu nghiệm thu.** Mọi số ở mục 3 là của máy và model khác; nghiệm thu chỉ so Lyra trước và sau trên cùng máy.

## 5. Bảng đề xuất

Xếp theo ưu tiên. "Lợi theo nguồn" chép lại số của mục 3, không phải dự báo cho Lyra. Mọi phép đo dùng công cụ đã có: `liva-native-core/src/bin/kv_snapshot_probe.rs` (pha (a) là warm-up lại persona, tức một phép đo prefill thuần), `scripts/llm-turn-bench.mjs` (cột `prefill_ms` của dòng log `llm turn`, `liva-native-core/src/llm/engine.rs#log_llm_turn`). Đo ở bản release, cắm điện, cùng một model, `--repeat` ít nhất 5, ghi p50 và min–max.

| Tên tạm | Việc | Lợi theo nguồn | Nghiệm thu kiểm chứng được | Rủi ro |
|---|---|---|---|---|
| **R2-1** | Ghi một dòng log thông tin hệ thống của llama.cpp khi nạp model (`llama_print_system_info` qua `llama_cpp_sys_2`, S13 `llama.h`), để biết bản đang chạy có AVX2, AVX-512, LLAMAFILE, REPACK hay không | Điều kiện để mọi mục khác có nghĩa; §2.2 mới chỉ suy từ CMake | (1) Khi nạp model, log có đúng một dòng chứa chuỗi trả về của `llama_print_system_info`. (2) Trên bản Windows x86-64 build theo cách hiện tại, dòng đó cho thấy AVX2 bật và AVX-512 tắt; nếu khác, sửa §2.2 trước khi làm tiếp. (3) Kết quả (máy, commit, dòng log) ghi vào hàng U2 hoặc §2 của lộ trình | Một lời gọi FFI `unsafe` trả chuỗi C; rất thấp |
| **R2-2** | Gỡ hoặc ghi đúng Cargo feature `openblas` rỗng (`liva-native-core/Cargo.toml:125`) và câu "`cuda`, `vulkan`, `openblas`" trong `CLAUDE.md` và tổng quan kiến trúc | Không phải tối ưu; sửa một khẳng định sai | (1) `liva-native-core/Cargo.toml` không còn feature `openblas`, hoặc có comment nói rõ nó không làm gì. (2) `CLAUDE.md` và [tổng quan kiến trúc](../01-kien-truc/01-tong-quan-va-tam-nhin.md) không còn liệt kê `openblas` như một backend. (3) `cargo check -p liva-native-core` xanh | Ai đó đang gọi `--features openblas` trong script sẽ lỗi khi gỡ; grep `openblas` trong `scripts/` và `.github/` trước |
| **R2-3** | Tách số luồng prefill và sinh: thêm `LIVA_LLM_THREADS_BATCH` cho `with_n_threads_batch`, mặc định giữ như cũ; rồi quét trên Windows | S4: Xeon v2, 8 luồng so với 4 luồng cho pp512 F16 60,47 và 52,88 t/s. Bảng 10/10/2026 của Lyra: prefill nhanh nhất ở 8 luồng | (1) Hàm thuần đọc biến có test (giá trị hợp lệ, rỗng, 0, âm, như `llm_thread_count_from`). (2) Trên i5-14600KF (máy của bảng 10/10/2026) và nếu có, một máy Zen 4: bảng `kv_snapshot_probe` pha (a) và `llm-turn-bench` với luồng batch 4/6/8/12 trong khi luồng sinh cố định; ghi máy, commit, p50. (3) Chỉ đổi mặc định nếu p50 prefill tốt hơn ngoài khoảng min–max của mặc định cũ, và p50 `wall_ms` lượt ấm không xấu đi | Thêm một biến môi trường; số tốt nhất phụ thuộc máy nên mặc định có thể chỉ hợp với máy đo |
| **R2-4** | Ghim luồng prefill lên lõi P trên Intel lai: tạo threadpool ggml có mask CPU rồi `llama_attach_threadpool` qua `llama_cpp_sys_2`; lõi P xác định bằng API CPU set của Windows (chưa kiểm API cụ thể) | S2: chỉ có số của bước **sinh**, trên Linux, 2023: i7-12700H 7B q4_0 481,99 → 201,83 ms. S3: số pp512 khi dùng threadpool ngang với trước | (0) Chỉ làm sau R2-3. (1) Trên i5-14600KF, A/B cùng số luồng: không ghim và ghim lõi P, p50 `kv_snapshot_probe` (a) và `prefill_ms`; chỉ giữ nếu tốt hơn ngoài khoảng min–max. (2) Máy không lai (AMD) và máy không phải Windows đi đường cũ, có test cho hàm chọn mask. (3) Không ghim khi governor đang hạ ưu tiên tiến trình vì có game (`set_process_below_normal`, §2.4) | FFI `unsafe` và vòng đời threadpool phải sống lâu hơn context; một bình luận trong S2 ghi trên Windows affinity không chặn hết lõi E; tranh lõi P với STT/TTS chạy cùng lúc |
| **R2-5** | Đo lợi của AVX-512 trên Zen 4/5 trước khi đổi cách build: so bản mặc định với bản build tay `-C target-cpu=native` (chỉ trên máy đo); nếu đáng thì xét feature `dynamic-backends` (`GGML_BACKEND_DL` + `GGML_CPU_ALL_VARIANTS`) | S10: 7995WX q8_0 283 → 382 t/s, f16 197 → 485 t/s (llama.cpp 03/2024 so với llamafile 0.7, không tách riêng phần AVX-512). Không có số cho Q4_K | (1) Trên một máy Zen 4 hoặc Zen 5, dòng log R2-1 của bản `native` cho thấy AVX-512 bật. (2) Bảng p50 `kv_snapshot_probe` (a) của hai bản, cùng model `UD-Q4_K_XL`. (3) Chỉ mở việc `dynamic-backends` nếu bản `native` nhanh hơn ngoài khoảng min–max; việc đó phải có thêm nghiệm thu đóng gói (DLL biến thể nằm cạnh exe, chạy được trên máy chỉ có AVX2) | `dynamic-backends` đổi cách liên kết (thư viện động, thư mục backend), có thể vướng đường build `cuda` và bộ cài (U2); lợi cho K-quant có thể nhỏ vì repack Q4_K hiện chỉ có đường AVX2 |
| **R2-6** | Quét `n_ubatch` (256, 512, 1024, 2048) cho đuôi dài: thêm biến môi trường gọi `with_n_ubatch`, mặc định giữ 512 | Không có số CPU (mục 3.6) | (1) Bảng `prefill_ms` cho một prompt có đuôi trên 1 000 token (khởi động với `LIVA_KV_CACHE_FILE=0`) và cho lượt ấm thường, trên một máy Windows. (2) Ghi thêm thời gian từ lúc đặt cờ huỷ tới lúc `prefill_tail_with` trả lỗi huỷ ở mỗi cỡ, vì cỡ khúc là độ trễ huỷ tối đa (N18, N25). (3) Chỉ đổi mặc định nếu prefill đuôi dài tốt hơn ngoài khoảng min–max mà độ trễ huỷ vẫn chấp nhận được | Khúc lớn hơn làm ngắt lời chậm hơn; RAM bộ đệm tính toán tăng theo `n_ubatch` |
| **R2-7** | Đo KV `f16` so với `Q8_0` cho prefill trên CPU (ưu tiên thấp) | Không có số CPU (mục 3.7, 3.8) | (1) Bảng `kv_snapshot_probe` (a) và kích thước chụp (b) cho hai kiểu, cùng máy. (2) Chỉ đổi nếu prefill nhanh hơn ngoài khoảng min–max; khi đổi, `KV_TYPE_LABEL` đổi theo để file N16 cũ tự bị bỏ, và có test cho điều đó | KV gấp đôi; file N16 cũ vô hiệu; flash attention chuyển sang `auto` nên hành vi phụ thuộc bản build |

Ngoài bảng, ba điểm thuộc phạm vi tài liệu as-built, tài liệu này không được sửa nên **người điều phối cần giao việc riêng**: (a) `CLAUDE.md` và [tổng quan kiến trúc](../01-kien-truc/01-tong-quan-va-tam-nhin.md) gọi `openblas` là một backend, trong khi feature đó rỗng (§2.2, R2-2); (b) [harness §8](../01-kien-truc/05-harness-va-system-prompt.md#8-kv-prefix-warm-up-và-tái-sử-dụng) chưa ghi rằng flash attention đang bật do V `Q8_0` và `n_ubatch` là 512 mặc định; (c) [liva-native-core](../02-thanh-phan/01-liva-native-core.md) chưa ghi rằng bản build không có AVX-512 và đòi AVX2 (sau khi R2-1 xác nhận).

## 6. Điều chưa kiểm

1. Mọi kết luận về cờ ISA của bản Windows (§2.2) suy từ `build.rs` và các file CMake trong gói crate, chưa đối chiếu với log build hay log chạy trên Windows. R2-1 để kiểm việc này.
2. Chưa kiểm `_WIN32_WINNT` lúc biên dịch, nên chưa chắc đoạn ggml tắt tiết lưu luồng (§2.4) có trong bản của Lyra.
3. Chưa kiểm phân bố kiểu tensor trong `gemma-4-E4B-it-qat-UD-Q4_K_XL.gguf`, nên chưa biết bao nhiêu phần matmul đi qua repack Q4_K (mục 3.2).
4. Không tìm được số của nhánh chính llama.cpp cho: `n_ubatch` trên CPU, KV `f16` so với `q8_0` khi prefill trên CPU, flash attention bật/tắt trên CPU, OpenMP so với threadpool trên Windows. Các hàng tương ứng chỉ đề xuất đo.
5. Số của S2 là bước sinh trên Linux năm 2023; số của S4, S5, S10 là bản llama.cpp cũ hơn bản trong crate 0.1.156; chưa xác định số build llama.cpp đóng gói trong crate.
6. S12 chỉ đọc qua kết quả tìm kiếm, chưa mở bài báo.
7. Không kiểm khẳng định ở §2.2 rằng feature `mkl` không build được; chỉ dựa trên danh sách file của gói.

## Liên quan

- [Lộ trình và việc còn mở](./01-lo-trinh.md): N16, N18, N25, N27, U2 (đo trên Windows)
- [Đối chiếu harness bên ngoài](./03-doi-chieu-harness-ben-ngoai.md): mẫu tài liệu nghiên cứu, mục 2 về llama.cpp server
- [Đề xuất harness và prompt](./02-de-xuat-harness-va-prompt.md): kỹ thuật ở mục 3.8
- [Harness LLM và system prompt](../01-kien-truc/05-harness-va-system-prompt.md): mục 8, số đo prefill và KV
- [Crate liva-native-core](../02-thanh-phan/01-liva-native-core.md)
- [Mô hình AI và tài nguyên](../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md)
