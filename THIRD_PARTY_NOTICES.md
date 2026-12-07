# Third-Party Notices (Bản nháp — LIVA / Lyra Windows Beta)

> **Trạng thái:** Bản nháp kỹ thuật được tạo tại thẻ **K42 (`VEC0-NOTICES`, `BL-39 / R6-10`)** từ `cargo metadata --format-version 1 --locked`, `package-lock.json`, `data/models-manifest.json`, `scripts/dll-allowlist.json`, `liva-desktop/src-tauri/tauri.conf.json` và các tài liệu nghiên cứu hiện hành trong `docs/04-ke-hoach/`.
> **Không phải ý kiến pháp lý.** Mọi mục có ghi **`chưa rõ`** là những thành phần mà kho mã chưa có nguyên văn giấy phép hoặc còn câu hỏi mở về điều khoản phân phối lại — **bắt buộc chủ dự án rà soát trước khi phát hành Beta công khai** và trước khi đưa tệp này vào `bundle.resources` của bộ cài NSIS.
> **Cách tái lập danh sách crate & gói npm (chỉ dùng công cụ sẵn có trên máy):** `cargo metadata --format-version 1 --locked` và đọc trực tiếp `package-lock.json`. Đề xuất công cụ bổ sung về sau (chưa tự cài trong K42): `cargo-about` để tự động gom nguyên văn văn bản `LICENSE` của từng crate trong CI.

---

## 1. Thành phần nhị phân đóng kèm bộ cài Windows (DLL, trình cài đặt & thư viện link tĩnh)

Theo `liva-desktop/src-tauri/tauri.conf.json` (`bundle.resources` và `bundle.windows.webviewInstallMode`) và `scripts/dll-allowlist.json`, bộ cài NSIS hiện đóng kèm các nhóm sau. **`vec0.dll` KHÔNG còn nằm trong bộ cài** (`sqlite-vec` được biên dịch tĩnh vào `crates/liva-storage` qua `cc = "1.2"`).

| Thành phần | Tệp / Cách đóng gói | Giấy phép | Nguồn thông tin giấy phép & lưu ý cần kiểm |
|---|---|---|---|
| **Microsoft VC++ Runtime (4 DLL retail x64)** | `msvcp140.dll`, `msvcp140_1.dll`, `vcruntime140.dll`, `vcruntime140_1.dll` (`scripts/stage-vc-runtime.mjs` → `bundle.resources: vc-runtime`) | **chưa rõ** (điều khoản phân phối lại khi lấy từ Visual Studio trên GitHub Actions runner) | `docs/04-ke-hoach/11-doi-chieu-nghien-cuu-nguon-thu-hai.md` mục 6.3 (**P4**) và `scripts/dll-allowlist.json` (`vc-runtime-dong-kem`). Nguồn S6 chỉ ghi *"licensed Visual Studio users"*; chưa đối chiếu nguyên văn điều khoản cho bản dựng CI. |
| **NVIDIA CUDA Runtime & cuBLAS (3 DLL, chỉ bản `--features cuda`)** | `cudart64_12.dll`, `cublas64_12.dll`, `cublasLt64_12.dll` (`scripts/stage-cuda-redist.mjs` → `bundle.resources: cuda-redist`) | **chưa rõ** (chưa đối chiếu nguyên văn CUDA Toolkit 12.x EULA Attachment A) | `docs/04-ke-hoach/09-nghien-cuu-phat-hanh-beta-windows.md` mục 6 điểm 5. Bản nghiên cứu mới đọc EULA v13.5 trên web (S9), chưa xác nhận nguyên văn bản 12.x và mức độ tương thích với giấy phép của LIVA. |
| **Microsoft Edge WebView2 Offline Installer** | Nhúng qua `tauri.conf.json` → `bundle.windows.webviewInstallMode.type = "offlineInstaller"` | **chưa rõ** (chưa đọc nguyên văn điều khoản phân phối lại WebView2) | `docs/04-ke-hoach/09-nghien-cuu-phat-hanh-beta-windows.md` mục 6 điểm 5 và `liva-desktop/src-tauri/tauri.conf.json`. |
| **sqlite-vec (mã C biên dịch tĩnh)** | `crates/liva-storage/c/sqlite-vec.c` + `sqlite-vec.h` (link tĩnh, không còn `vec0.dll` rời) | **chưa rõ** trong tệp cục bộ (30 dòng đầu `sqlite-vec.c` không mang header LICENSE) | `crates/liva-storage/Cargo.toml` (`liva-storage` của LIVA là `MIT OR Apache-2.0`); cần bổ sung bản sao `LICENSE` gốc của thượng nguồn `asg017/sqlite-vec` vào kho mã. |
| **ONNX Runtime (link tĩnh qua `ort-sys`)** | Link tĩnh vào `liva-native-core.exe` qua `ort 2.0.0-rc.11` / `ort-sys 2.0.0-rc.11` (không có `onnxruntime.dll` rời; bản Windows tải binary `ms@1.23.2` lúc build) | Crate wrapper: `MIT OR Apache-2.0`; bản nhị phân ONNX Runtime prebuilt: **chưa rõ** (chưa đính kèm nguyên văn `LICENSE`/`ThirdPartyNotices.txt` của Microsoft ONNX Runtime trong repo) | `cargo metadata --format-version 1 --locked` (`ort`, `ort-sys`); `scripts/dll-allowlist.json` (`ghiChu`). |
| **llama.cpp (link tĩnh qua `llama-cpp-sys-2`)** | Link tĩnh vào `liva-native-core.exe` qua `llama-cpp-2 0.1.156` / `llama-cpp-sys-2 0.1.156` | Crate wrapper: `MIT OR Apache-2.0`; thượng nguồn `ggml-org/llama.cpp`: `MIT` | `cargo metadata --format-version 1 --locked`; `docs/04-ke-hoach/07-nghien-cuu-llm-nho-tieng-viet.md` nguồn C1, C2. |
| **libsodium (link tĩnh qua `libsodium-sys-stable`)** | Link tĩnh qua `libsodium-sys-stable 1.24.0` (giải nén bản phát hành MSVC đã xác minh chữ ký minisign lúc build) | Crate wrapper: `MIT OR Apache-2.0`; văn bản thông báo nguyên văn của `libsodium` (ISC): **chưa rõ** (chưa đính kèm trong repo) | `cargo metadata --format-version 1 --locked`; `deny.toml` (`[advisories]`). |
| **SQLite (bundled qua `libsqlite3-sys`)** | Link tĩnh qua `libsqlite3-sys 0.28.0` (`features = ["bundled"]` trong `crates/liva-storage/Cargo.toml`) | Crate wrapper: `MIT`; mã C SQLite bundled đi kèm crate (miền công cộng theo thượng nguồn, nhưng chưa đính kèm nguyên văn tuyên bố trong repo) | `cargo metadata --format-version 1 --locked`; `crates/liva-storage/Cargo.toml`. |
| **Công cụ ngoài tiến trình `espeak-ng` / `ffmpeg` (nếu máy người dùng có sẵn)** | Không đóng kèm bộ cài NSIS; lõi gọi ngoài tiến trình nếu có trên `PATH` | **chưa rõ** (chưa kiểm trong đợt nghiên cứu 06; không phân phối cùng bộ cài) | `docs/04-ke-hoach/06-nghien-cuu-asr-tts-tieng-viet.md` mục 2.2. |

---

## 2. Mô hình AI trong `data/models-manifest.json` (16 nhóm, 40 mục tệp)

Các mô hình AI **không** đóng gói sẵn trong bộ cài NSIS mà được tải về theo `data/models-manifest.json` ở lần chạy đầu (trừ 4 tệp classifier wake-word đặt `url: null` — không tải tự động). Cột **Giấy phép** chỉ ghi những gì có nguồn trực tiếp trong `data/models-manifest.json` hoặc các tài liệu nghiên cứu đã kiểm (`02`, `06`, `07`); các mục còn lại ghi trung thực **`chưa rõ`**.

| Nhóm (`profile`) | Mô hình / Tệp trong manifest | Phân phối | Giấy phép | Nguồn thông tin giấy phép & lưu ý |
|---|---|---|---|---|
| `chat` (`minimal`, bắt buộc) | `gemma-4-E4B-it-qat-GGUF/gemma-4-E4B-it-qat-UD-Q4_K_XL.gguf` | Tải lúc setup (HF `unsloth/gemma-4-E4B-it-qat-GGUF`) | `Apache-2.0` (theo thẻ model; manifest không ghi) | `docs/04-ke-hoach/07-nghien-cuu-llm-nho-tieng-viet.md` nguồn G1, G3 (đọc 30/11/2026; chưa đọc văn bản pháp lý đầy đủ). |
| `vision` (`full`) | `gemma-4-E4B-it-qat-GGUF/mmproj-F16.gguf` | Tải lúc setup (cùng repo QAT với `chat`) | `Apache-2.0` (theo thẻ model; manifest không ghi) | `docs/04-ke-hoach/07-nghien-cuu-llm-nho-tieng-viet.md` nguồn G1, G3. |
| `chat-alt` (`none`), `vision-alt` (`none`) | `Qwen3-VL-2B-Instruct-Q4_K_M.gguf`, `mmproj-F16.gguf` (router dự phòng, không tải mặc định) | Không tải mặc định (HF `unsloth/Qwen3-VL-2B-Instruct-GGUF`) | **chưa rõ** | `data/models-manifest.json` không ghi giấy phép; `07-nghien-cuu-llm-nho-tieng-viet.md` chỉ kiểm Qwen3.5, chưa kiểm thẻ `Qwen3-VL-2B-Instruct`. |
| `stt` (`minimal`, bắt buộc) | `models/nemotron-asr/*` (7 tệp: encoder/decoder/joint ONNX INT4 + tokenizer) | Tải lúc setup (HF `onnx-community/nemotron-3.5-asr-streaming-0.6b-onnx-int4`) | **chưa rõ** (mâu thuẫn giữa thượng nguồn & bản chuyển ONNX) | `docs/04-ke-hoach/06-nghien-cuu-asr-tts-tieng-viet.md` nguồn A3 (NVIDIA gốc ghi `OpenMDW-1.1`) vs A4 (repo `onnx-community` ghi `MIT`, chưa giải thích). Manifest không ghi. |
| `stt-vi-hq` (`full`) | `models/parakeet_vi.onnx`, `model.onnx_data`, `parakeet_vi_vocab.json` | Tải lúc setup (HF `OpenVoiceOS/nvidia-parakeet-ctc-0.6b-vietnamese-onnx`) | **chưa rõ** ở bản chuyển ONNX (thượng nguồn NVIDIA: `NVIDIA Open Model License`) | `docs/04-ke-hoach/06-nghien-cuu-asr-tts-tieng-viet.md` nguồn A1 (NVIDIA Open Model License) vs A2 (bản ONNX OpenVoiceOS ghi `other`, không có điều khoản riêng). Manifest không ghi. |
| `tts-vi` (`minimal`, bắt buộc) | `models/piper/vi_VN-vais1000-medium.onnx` | Tải lúc setup (HF `rhasspy/piper-voices`) | Kho `piper-voices`: `MIT`; dữ liệu VAIS-1000: `CC-BY-4.0` (Piper không cấp giấy phép riêng cho giọng; manifest không ghi) | `docs/04-ke-hoach/06-nghien-cuu-asr-tts-tieng-viet.md` nguồn T1, T2 và mục 2.2. Lyra không dùng mã nguồn GPL-3.0 của Piper. |
| `tts-en` (`full`) | `models/piper/en_US-lessac-medium.onnx` | Tải lúc setup (HF `rhasspy/piper-voices`) | **chưa rõ / RỦI RO PHI THƯƠNG MẠI** (dữ liệu `lessac` giới hạn *research and exploration*) | `docs/04-ke-hoach/06-nghien-cuu-asr-tts-tieng-viet.md` nguồn T2 và mục 2.2 (`LICENSING.md` của Piper nêu dự án không có quyền thương mại cho giọng này). Manifest không ghi. |
| `tts-kokoro` (`full`) | `models/af_heart.bin` | Tải lúc setup (HF `onnx-community/Kokoro-82M-v1.0-ONNX`) | `Apache-2.0` (theo model gốc `hexgrad/Kokoro-82M`; manifest không ghi) | `docs/04-ke-hoach/06-nghien-cuu-asr-tts-tieng-viet.md` nguồn T9; cần kiểm thêm tệp `LICENSE` trực tiếp trên repo `onnx-community`. |
| `tts-premium` (`full`) | `models/vieneu/*` (5 tệp VieNeu-TTS v3 Turbo + 2 tệp MOSS decode + `sea_g2p.bin`) | Tải lúc setup (HF `pnnbao-ump`, `OpenMOSS-Team`; GitHub `pnnbao97/sea-g2p`) | VieNeu & MOSS decode: `Apache-2.0`; kho `sea-g2p`: `Apache-2.0`, riêng tệp `sea_g2p.bin`: **chưa rõ** giấy phép riêng | `docs/04-ke-hoach/06-nghien-cuu-asr-tts-tieng-viet.md` nguồn T4, T5, T6. Manifest không ghi. |
| `tts-voice-clone` (`full`, tuỳ chọn) | `moss_audio_tokenizer_encode.{onnx,data}`, `speaker_encoder.onnx`, `denoiser.onnx` | Chỉ tải khi người dùng bật Clone giọng | MOSS encode: `Apache-2.0`; CAM++ `speaker_encoder.onnx`: `Apache-2.0`; `resemble-enhance` `denoiser.onnx`: `MIT` | **Ghi trực tiếp trong `data/models-manifest.json` (`groups.tts-voice-clone.note`)**. |
| `rag` (`minimal`, bắt buộc) | `models/embedding/model.onnx`, `models/embedding/tokenizer.json` | Tải lúc setup (HF `intfloat/multilingual-e5-small`) | **chưa rõ** | `data/models-manifest.json` không ghi; chưa có tài liệu kiểm giấy phép riêng trong `docs/`. |
| `vad` (`minimal`, bắt buộc) | `models/silero_vad_v6.onnx` | Tải lúc setup (GitHub `snakers4/silero-vad`) | **chưa rõ** | `data/models-manifest.json` không ghi; chưa đọc trực tiếp tệp `LICENSE` của `snakers4/silero-vad` tại commit `76e3dc40`. |
| `denoise` (`minimal`) | `models/gtcrn_simple.onnx` | Tải lúc setup (GitHub release `k2-fsa/sherpa-onnx`) | **chưa rõ** | `data/models-manifest.json` không ghi; `06-nghien-cuu-asr-tts-tieng-viet.md` (A10) nêu mã `sherpa-onnx` là `Apache-2.0` nhưng danh sách model không ghi giấy phép model. |
| `turn-shadow` (`full`) | `models/smart_turn_v3.2_cpu.onnx` | Tải lúc setup (HF `pipecat-ai/smart-turn-v3`) | **chưa rõ** | `data/models-manifest.json` không ghi; chưa có tài liệu kiểm giấy phép trong `docs/`. |
| `wake` (`full` — feature extractors) | `models/wakeword_melspec.onnx`, `models/wakeword_embedding.onnx` | Tải lúc setup (GitHub `livekit/rust-sdks`) | **chưa rõ** (tệp nhị phân ONNX chưa kiểm tệp LICENSE riêng tại commit `06371a33`; kiến trúc `livekit-wakeword`/`openWakeWord` được tài liệu 02 nêu `Apache-2.0`) | `data/models-manifest.json`; `docs/03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md`. |
| `wake` (`full` — `wake_lyra_best_medium.onnx`) | `models/wake_lyra_best_medium.onnx` (`url: null`, opt-in cục bộ) | **KHÔNG phân phối công khai** (`url: null`, `QD-C17`) | **Phi thương mại (`CC-BY-NC-SA-4.0`)** do chứa đặc trưng ACAV100M (+ FLEURS / Speech Commands v2 / MUSAN / MIT RIR đều `CC-BY-4.0`) | **Ghi trực tiếp trong `data/models-manifest.json` (`groups.wake.note` & `files[].manual`)** và `docs/03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md`. |
| `wake` (`full` — các bản tự huấn luyện cũ) | `wake_liva_en_v3.onnx`, `wake_liva_en_v2.onnx`, `wake_liva_en.onnx` (`url: null`) | **KHÔNG phân phối công khai** (`url: null`) | **chưa rõ** (tự huấn luyện cục bộ trên FLEURS + `data/wake-enrollment/` của chủ dự án) | `data/models-manifest.json` (`files[].manual`). |

---

## 3. Thư viện Rust (`890` crate ngoài workspace từ `cargo metadata --format-version 1 --locked`)

- **Tổng số crate ngoài workspace trong `Cargo.lock`:** `890` (mọi crate đều có trường `license` trong `Cargo.toml`; **`0` crate thiếu giấy phép**).
- **Lưu ý copyleft yếu / giấy phép đặc biệt (cần giữ thông báo hoặc kiểm tra nếu chỉnh sửa mã nguồn crate):**
  - `colored 3.1.1` — `MPL-2.0`
  - `cssparser 0.36.0` — `MPL-2.0`
  - `cssparser 0.37.0` — `MPL-2.0`
  - `cssparser-macros 0.6.1` — `MPL-2.0`
  - `cssparser-macros 0.7.1` — `MPL-2.0`
  - `dtoa-short 0.3.5` — `MPL-2.0`
  - `option-ext 0.2.0` — `MPL-2.0`
  - `r-efi 5.3.0` — `MIT OR Apache-2.0 OR LGPL-2.1-or-later`
  - `r-efi 6.0.0` — `MIT OR Apache-2.0 OR LGPL-2.1-or-later`
  - `ryu 1.0.23` — `Apache-2.0 OR BSL-1.0`
  - `selectors 0.36.1` — `MPL-2.0`
  - `selectors 0.38.0` — `MPL-2.0`
  - `symphonia 0.5.5` — `MPL-2.0`
  - `symphonia-bundle-mp3 0.5.5` — `MPL-2.0`
  - `symphonia-core 0.5.5` — `MPL-2.0`
  - `symphonia-metadata 0.5.5` — `MPL-2.0`
  - `webpki-root-certs 1.0.12` — `CDLA-Permissive-2.0`

### 3.1 Phân bố giấy phép crate Rust

| Biểu thức SPDX (`Cargo.toml`) | Số crate |
|---|---:|
| `MIT OR Apache-2.0` | 399 |
| `MIT` | 190 |
| `Apache-2.0 OR MIT` | 85 |
| `MIT/Apache-2.0` | 47 |
| `Zlib OR Apache-2.0 OR MIT` | 27 |
| `Apache-2.0` | 25 |
| `Unicode-3.0` | 18 |
| `BSD-3-Clause` | 16 |
| `MPL-2.0` | 13 |
| `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | 8 |
| `Apache-2.0/MIT` | 6 |
| `Unlicense OR MIT` | 5 |
| `ISC` | 5 |
| `Zlib` | 3 |
| `Apache-2.0 WITH LLVM-exception` | 3 |
| `CC0-1.0 OR MIT-0 OR Apache-2.0` | 3 |
| `MIT OR Apache-2.0 OR Zlib` | 3 |
| `BSD-2-Clause` | 2 |
| `BSD-3-Clause AND MIT` | 2 |
| `BSD-3-Clause/MIT` | 2 |
| `CC0-1.0` | 2 |
| `Apache-2.0 OR ISC OR MIT` | 2 |
| `Apache-2.0 OR MIT OR Zlib` | 2 |
| `BSD-3-Clause OR Apache-2.0` | 2 |
| `BSD-3-Clause OR MIT OR Apache-2.0` | 2 |
| `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | 2 |
| `Unlicense/MIT` | 2 |
| `BSD-2-Clause OR Apache-2.0 OR MIT` | 2 |
| `0BSD OR MIT OR Apache-2.0` | 1 |
| `CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception` | 1 |
| `Apache-2.0 AND MIT` | 1 |
| `(Apache-2.0 OR MIT) AND BSD-3-Clause` | 1 |
| `MIT OR Apache-2.0 OR BSD-1-Clause` | 1 |
| `Apache-2.0 / MIT` | 1 |
| `BSD-2-Clause OR MIT OR Apache-2.0` | 1 |
| `MIT OR Zlib OR Apache-2.0` | 1 |
| `Apache-2.0 AND ISC` | 1 |
| `Apache-2.0 OR BSL-1.0` | 1 |
| `(MIT OR Apache-2.0) AND Unicode-3.0` | 1 |
| `CDLA-Permissive-2.0` | 1 |

### 3.2 Danh sách đầy đủ crate Rust ngoài workspace

<details>
<summary>Xem toàn bộ 890 crate Rust từ <code>cargo metadata --format-version 1 --locked</code></summary>

| Crate | Phiên bản | Giấy phép (SPDX) | Kho nguồn |
|---|---|---|---|
| `adler2` | `2.0.1` | `0BSD OR MIT OR Apache-2.0` | https://github.com/oyvindln/adler2 |
| `adler32` | `1.2.0` | `Zlib` | https://github.com/remram44/adler32-rs |
| `aead` | `0.5.2` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/traits |
| `aes` | `0.8.4` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/block-ciphers |
| `aes-gcm` | `0.10.3` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/AEADs |
| `ahash` | `0.8.12` | `MIT OR Apache-2.0` | https://github.com/tkaitchuck/ahash |
| `aho-corasick` | `1.1.4` | `Unlicense OR MIT` | https://github.com/BurntSushi/aho-corasick |
| `alloc-no-stdlib` | `2.0.4` | `BSD-3-Clause` | https://github.com/dropbox/rust-alloc-no-stdlib |
| `alloc-no-stdlib` | `3.0.0` | `BSD-3-Clause` | https://github.com/dropbox/rust-alloc-no-stdlib |
| `alloc-stdlib` | `0.2.4` | `BSD-3-Clause` | https://github.com/dropbox/rust-alloc-no-stdlib |
| `alloc-stdlib` | `0.3.0` | `BSD-3-Clause` | https://github.com/dropbox/rust-alloc-no-stdlib |
| `allocator-api2` | `0.2.21` | `MIT OR Apache-2.0` | https://github.com/zakarumych/allocator-api2 |
| `alsa` | `0.9.1` | `Apache-2.0/MIT` | https://github.com/diwic/alsa-rs |
| `alsa-sys` | `0.3.1` | `MIT` | https://github.com/diwic/alsa-sys |
| `android_system_properties` | `0.1.5` | `MIT/Apache-2.0` | https://github.com/nical/android_system_properties |
| `annotate-snippets` | `0.11.5` | `MIT OR Apache-2.0` | https://github.com/rust-lang/annotate-snippets-rs |
| `anstream` | `1.0.0` | `MIT OR Apache-2.0` | https://github.com/rust-cli/anstyle.git |
| `anstyle` | `1.0.14` | `MIT OR Apache-2.0` | https://github.com/rust-cli/anstyle.git |
| `anstyle-parse` | `1.0.0` | `MIT OR Apache-2.0` | https://github.com/rust-cli/anstyle.git |
| `anstyle-query` | `1.1.5` | `MIT OR Apache-2.0` | https://github.com/rust-cli/anstyle.git |
| `anstyle-wincon` | `3.0.11` | `MIT OR Apache-2.0` | https://github.com/rust-cli/anstyle.git |
| `anyhow` | `1.0.102` | `MIT OR Apache-2.0` | https://github.com/dtolnay/anyhow |
| `aquamarine` | `0.6.0` | `MIT` | https://github.com/mersinvald/aquamarine |
| `ar_archive_writer` | `0.5.3` | `Apache-2.0 WITH LLVM-exception` | https://github.com/rust-lang/ar_archive_writer |
| `arc-swap` | `1.9.2` | `MIT OR Apache-2.0` | https://github.com/vorner/arc-swap |
| `arrayref` | `0.3.9` | `BSD-2-Clause` | https://github.com/droundy/arrayref |
| `arrayvec` | `0.7.7` | `MIT OR Apache-2.0` | https://github.com/bluss/arrayvec |
| `asn1-rs` | `0.7.2` | `MIT OR Apache-2.0` | https://github.com/rusticata/asn1-rs.git |
| `asn1-rs-derive` | `0.6.0` | `MIT OR Apache-2.0` | https://github.com/rusticata/asn1-rs.git |
| `asn1-rs-impl` | `0.2.0` | `MIT/Apache-2.0` | https://github.com/rusticata/asn1-rs.git |
| `async-broadcast` | `0.7.2` | `MIT OR Apache-2.0` | https://github.com/smol-rs/async-broadcast |
| `async-channel` | `2.5.0` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/async-channel |
| `async-executor` | `1.14.0` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/async-executor |
| `async-io` | `2.6.0` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/async-io |
| `async-lock` | `3.4.2` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/async-lock |
| `async-process` | `2.5.0` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/async-process |
| `async-recursion` | `1.1.1` | `MIT OR Apache-2.0` | https://github.com/dcchut/async-recursion |
| `async-signal` | `0.2.14` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/async-signal |
| `async-task` | `4.7.1` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/async-task |
| `async-trait` | `0.1.89` | `MIT OR Apache-2.0` | https://github.com/dtolnay/async-trait |
| `atk` | `0.18.2` | `MIT` | https://github.com/gtk-rs/gtk3-rs |
| `atk-sys` | `0.18.2` | `MIT` | https://github.com/gtk-rs/gtk3-rs |
| `atomic-waker` | `1.1.2` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/atomic-waker |
| `autocfg` | `1.5.1` | `Apache-2.0 OR MIT` | https://github.com/cuviper/autocfg |
| `base16ct` | `0.2.0` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/formats/tree/master/base16ct |
| `base64` | `0.13.1` | `MIT/Apache-2.0` | https://github.com/marshallpierce/rust-base64 |
| `base64` | `0.21.7` | `MIT OR Apache-2.0` | https://github.com/marshallpierce/rust-base64 |
| `base64` | `0.22.1` | `MIT OR Apache-2.0` | https://github.com/marshallpierce/rust-base64 |
| `base64ct` | `1.8.3` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/formats |
| `bincode` | `1.3.3` | `MIT` | https://github.com/servo/bincode |
| `bindgen` | `0.72.1` | `BSD-3-Clause` | https://github.com/rust-lang/rust-bindgen |
| `bit-set` | `0.8.0` | `Apache-2.0 OR MIT` | https://github.com/contain-rs/bit-set |
| `bit-vec` | `0.8.0` | `Apache-2.0 OR MIT` | https://github.com/contain-rs/bit-vec |
| `bit-vec` | `0.9.1` | `Apache-2.0 OR MIT` | https://github.com/contain-rs/bit-vec |
| `bitflags` | `1.3.2` | `MIT/Apache-2.0` | https://github.com/bitflags/bitflags |
| `bitflags` | `2.13.0` | `MIT OR Apache-2.0` | https://github.com/bitflags/bitflags |
| `blake2` | `0.10.6` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/hashes |
| `blake2b_simd` | `1.0.4` | `MIT` | https://github.com/oconnor663/blake2_simd |
| `blake3` | `1.8.7` | `CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception` | https://github.com/BLAKE3-team/BLAKE3 |
| `block-buffer` | `0.10.4` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/utils |
| `block-buffer` | `0.12.1` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/utils |
| `block-padding` | `0.3.3` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/utils |
| `block2` | `0.6.2` | `MIT` | https://github.com/madsmtm/objc2 |
| `blocking` | `1.6.2` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/blocking |
| `brotli` | `8.0.4` | `BSD-3-Clause AND MIT` | https://github.com/dropbox/rust-brotli |
| `brotli` | `9.1.3` | `BSD-3-Clause AND MIT` | https://github.com/dropbox/rust-brotli |
| `brotli-decompressor` | `5.0.3` | `BSD-3-Clause/MIT` | https://github.com/dropbox/rust-brotli-decompressor |
| `brotli-decompressor` | `6.4.1` | `BSD-3-Clause/MIT` | https://github.com/dropbox/rust-brotli-decompressor |
| `bs58` | `0.5.1` | `MIT/Apache-2.0` | https://github.com/Nullus157/bs58-rs |
| `bumpalo` | `3.20.3` | `MIT OR Apache-2.0` | https://github.com/fitzgen/bumpalo |
| `bytemuck` | `1.25.0` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/Lokathor/bytemuck |
| `bytemuck_derive` | `1.10.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/Lokathor/bytemuck |
| `byteorder` | `1.5.0` | `Unlicense OR MIT` | https://github.com/BurntSushi/byteorder |
| `byteorder-lite` | `0.1.0` | `Unlicense OR MIT` | https://github.com/image-rs/byteorder-lite |
| `bytes` | `1.12.0` | `MIT` | https://github.com/tokio-rs/bytes |
| `cairo-rs` | `0.18.5` | `MIT` | https://github.com/gtk-rs/gtk-rs-core |
| `cairo-sys-rs` | `0.18.2` | `MIT` | https://github.com/gtk-rs/gtk-rs-core |
| `camino` | `1.2.3` | `MIT OR Apache-2.0` | https://github.com/camino-rs/camino |
| `cargo-platform` | `0.1.9` | `MIT OR Apache-2.0` | https://github.com/rust-lang/cargo |
| `cargo_metadata` | `0.19.2` | `MIT` | https://github.com/oli-obk/cargo_metadata |
| `cargo_toml` | `1.0.1` | `Apache-2.0 OR MIT` | https://gitlab.com/lib.rs/cargo_toml |
| `castaway` | `0.2.4` | `MIT` | https://github.com/sagebind/castaway |
| `cc` | `1.2.65` | `MIT OR Apache-2.0` | https://github.com/rust-lang/cc-rs |
| `cesu8` | `1.1.0` | `Apache-2.0/MIT` | https://github.com/emk/cesu8-rs |
| `cexpr` | `0.6.0` | `Apache-2.0/MIT` | https://github.com/jethrogb/rust-cexpr |
| `cfb` | `0.14.0` | `MIT` | https://github.com/mdsteele/rust-cfb |
| `cfg-expr` | `0.15.8` | `MIT OR Apache-2.0` | https://github.com/EmbarkStudios/cfg-expr |
| `cfg-expr` | `0.20.8` | `MIT OR Apache-2.0` | https://github.com/EmbarkStudios/cfg-expr |
| `cfg-if` | `1.0.4` | `MIT OR Apache-2.0` | https://github.com/rust-lang/cfg-if |
| `cfg_aliases` | `0.2.1` | `MIT` | https://github.com/katharostech/cfg_aliases |
| `chacha20` | `0.10.1` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/stream-ciphers |
| `chacha20` | `0.9.1` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/stream-ciphers |
| `chacha20poly1305` | `0.10.1` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/AEADs/tree/master/chacha20poly1305 |
| `chrono` | `0.4.45` | `MIT OR Apache-2.0` | https://github.com/chronotope/chrono |
| `cipher` | `0.4.4` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/traits |
| `clang-sys` | `1.8.1` | `Apache-2.0` | https://github.com/KyleMayes/clang-sys |
| `clap` | `4.6.7` | `MIT OR Apache-2.0` | https://github.com/clap-rs/clap |
| `clap_builder` | `4.6.7` | `MIT OR Apache-2.0` | https://github.com/clap-rs/clap |
| `clap_derive` | `4.6.7` | `MIT OR Apache-2.0` | https://github.com/clap-rs/clap |
| `clap_lex` | `1.1.1` | `MIT OR Apache-2.0` | https://github.com/clap-rs/clap |
| `claxon` | `0.4.3` | `Apache-2.0` | https://github.com/ruuda/claxon |
| `cmake` | `0.1.58` | `MIT OR Apache-2.0` | https://github.com/rust-lang/cmake-rs |
| `cmov` | `0.5.4` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/utils |
| `colorchoice` | `1.0.5` | `MIT OR Apache-2.0` | https://github.com/rust-cli/anstyle.git |
| `colored` | `3.1.1` | `MPL-2.0` | https://github.com/mackwic/colored |
| `combine` | `4.6.7` | `MIT` | https://github.com/Marwes/combine |
| `compact_str` | `0.9.1` | `MIT` | https://github.com/ParkMyCar/compact_str |
| `concurrent-queue` | `2.5.0` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/concurrent-queue |
| `const-oid` | `0.10.2` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/formats |
| `const-oid` | `0.9.6` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/formats/tree/master/const-oid |
| `constant_time_eq` | `0.1.5` | `CC0-1.0` | https://github.com/cesarb/constant_time_eq |
| `constant_time_eq` | `0.3.1` | `CC0-1.0 OR MIT-0 OR Apache-2.0` | https://github.com/cesarb/constant_time_eq |
| `constant_time_eq` | `0.4.2` | `CC0-1.0 OR MIT-0 OR Apache-2.0` | https://github.com/cesarb/constant_time_eq |
| `convert_case` | `0.8.0` | `MIT` | https://github.com/rutrum/convert-case |
| `cookie` | `0.18.3` | `MIT OR Apache-2.0` | https://github.com/SergioBenitez/cookie-rs |
| `cookie-factory` | `0.3.3` | `MIT` | https://github.com/rust-bakery/cookie-factory |
| `core-foundation` | `0.10.1` | `MIT OR Apache-2.0` | https://github.com/servo/core-foundation-rs |
| `core-foundation` | `0.9.4` | `MIT OR Apache-2.0` | https://github.com/servo/core-foundation-rs |
| `core-foundation-sys` | `0.8.7` | `MIT OR Apache-2.0` | https://github.com/servo/core-foundation-rs |
| `core-graphics` | `0.25.0` | `MIT OR Apache-2.0` | https://github.com/servo/core-foundation-rs |
| `core-graphics-types` | `0.2.0` | `MIT OR Apache-2.0` | https://github.com/servo/core-foundation-rs |
| `core_detect` | `1.0.0` | `MIT/Apache-2.0` | https://github.com/thomcc/core_detect |
| `coreaudio-rs` | `0.11.3` | `MIT/Apache-2.0` | https://github.com/RustAudio/coreaudio-rs.git |
| `coreaudio-sys` | `0.2.18` | `MIT` | https://github.com/RustAudio/coreaudio-sys.git |
| `cpal` | `0.15.3` | `Apache-2.0` | https://github.com/rustaudio/cpal |
| `cpufeatures` | `0.2.17` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/utils |
| `cpufeatures` | `0.3.0` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/utils |
| `crc32fast` | `1.5.0` | `MIT OR Apache-2.0` | https://github.com/srijs/rust-crc32fast |
| `crossbeam-channel` | `0.5.15` | `MIT OR Apache-2.0` | https://github.com/crossbeam-rs/crossbeam |
| `crossbeam-deque` | `0.8.6` | `MIT OR Apache-2.0` | https://github.com/crossbeam-rs/crossbeam |
| `crossbeam-epoch` | `0.9.20` | `MIT OR Apache-2.0` | https://github.com/crossbeam-rs/crossbeam |
| `crossbeam-utils` | `0.8.21` | `MIT OR Apache-2.0` | https://github.com/crossbeam-rs/crossbeam |
| `crunchy` | `0.2.4` | `MIT` | https://github.com/eira-fransham/crunchy |
| `crypto-bigint` | `0.5.5` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/crypto-bigint |
| `crypto-common` | `0.1.7` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/traits |
| `crypto-common` | `0.2.2` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/traits |
| `cssparser` | `0.36.0` | `MPL-2.0` | https://github.com/servo/rust-cssparser |
| `cssparser` | `0.37.0` | `MPL-2.0` | https://github.com/servo/rust-cssparser |
| `cssparser-macros` | `0.6.1` | `MPL-2.0` | https://github.com/servo/rust-cssparser |
| `cssparser-macros` | `0.7.1` | `MPL-2.0` | https://github.com/servo/rust-cssparser |
| `ctor` | `1.0.14` | `Apache-2.0 OR MIT` | https://github.com/mmastrac/linktime |
| `ctr` | `0.9.2` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/block-modes |
| `ctutils` | `0.4.8` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/utils |
| `curve25519-dalek` | `4.1.3` | `BSD-3-Clause` | https://github.com/dalek-cryptography/curve25519-dalek/tree/main/curve25519-dalek |
| `curve25519-dalek-derive` | `0.1.1` | `MIT/Apache-2.0` | https://github.com/dalek-cryptography/curve25519-dalek |
| `darling` | `0.20.11` | `MIT` | https://github.com/TedDriggs/darling |
| `darling` | `0.23.0` | `MIT` | https://github.com/TedDriggs/darling |
| `darling_core` | `0.20.11` | `MIT` | https://github.com/TedDriggs/darling |
| `darling_core` | `0.23.0` | `MIT` | https://github.com/TedDriggs/darling |
| `darling_macro` | `0.20.11` | `MIT` | https://github.com/TedDriggs/darling |
| `darling_macro` | `0.23.0` | `MIT` | https://github.com/TedDriggs/darling |
| `dary_heap` | `0.3.9` | `MIT OR Apache-2.0` | https://github.com/hanmertens/dary_heap |
| `dasp_sample` | `0.11.0` | `MIT OR Apache-2.0` | https://github.com/rustaudio/sample.git |
| `data-encoding` | `2.11.0` | `MIT` | https://github.com/ia0/data-encoding |
| `dbus` | `0.9.11` | `Apache-2.0/MIT` | https://github.com/diwic/dbus-rs |
| `der` | `0.7.10` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/formats/tree/master/der |
| `der` | `0.8.0` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/formats |
| `der-parser` | `10.0.0` | `MIT OR Apache-2.0` | https://github.com/rusticata/der-parser.git |
| `deranged` | `0.5.8` | `MIT OR Apache-2.0` | https://github.com/jhpratt/deranged |
| `derive_builder` | `0.20.2` | `MIT OR Apache-2.0` | https://github.com/colin-kiegel/rust-derive-builder |
| `derive_builder_core` | `0.20.2` | `MIT OR Apache-2.0` | https://github.com/colin-kiegel/rust-derive-builder |
| `derive_builder_macro` | `0.20.2` | `MIT OR Apache-2.0` | https://github.com/colin-kiegel/rust-derive-builder |
| `derive_more` | `1.0.0` | `MIT` | https://github.com/JelteF/derive_more |
| `derive_more` | `2.1.1` | `MIT` | https://github.com/JelteF/derive_more |
| `derive_more-impl` | `1.0.0` | `MIT` | https://github.com/JelteF/derive_more |
| `derive_more-impl` | `2.1.1` | `MIT` | https://github.com/JelteF/derive_more |
| `digest` | `0.10.7` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/traits |
| `digest` | `0.11.3` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/traits |
| `dirs` | `4.0.0` | `MIT OR Apache-2.0` | https://github.com/soc/dirs-rs |
| `dirs` | `6.0.0` | `MIT OR Apache-2.0` | https://github.com/soc/dirs-rs |
| `dirs` | `7.0.0` | `MIT OR Apache-2.0` | https://codeberg.org/dirs/dirs-rs |
| `dirs-next` | `2.0.0` | `MIT OR Apache-2.0` | https://github.com/xdg-rs/dirs |
| `dirs-sys` | `0.3.7` | `MIT OR Apache-2.0` | https://github.com/dirs-dev/dirs-sys-rs |
| `dirs-sys` | `0.5.0` | `MIT OR Apache-2.0` | https://github.com/dirs-dev/dirs-sys-rs |
| `dirs-sys-next` | `0.1.2` | `MIT OR Apache-2.0` | https://github.com/xdg-rs/dirs/tree/master/dirs-sys |
| `dispatch2` | `0.3.1` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `displaydoc` | `0.2.6` | `MIT OR Apache-2.0` | https://github.com/yaahc/displaydoc |
| `dlib` | `0.5.3` | `MIT` | https://github.com/elinorbgr/dlib |
| `dlopen2` | `0.8.2` | `MIT` | https://github.com/OpenByteDev/dlopen2 |
| `dlopen2_derive` | `0.4.3` | `MIT` | https://github.com/OpenByteDev/dlopen2 |
| `dom_query` | `0.27.0` | `MIT` | https://github.com/niklak/dom_query |
| `dom_query` | `0.28.0` | `MIT` | https://github.com/niklak/dom_query |
| `downcast-rs` | `1.2.1` | `MIT/Apache-2.0` | https://github.com/marcianx/downcast-rs |
| `dpi` | `0.1.2` | `Apache-2.0 AND MIT` | https://github.com/rust-windowing/winit |
| `dptree` | `0.5.1` | `MIT` | https://github.com/teloxide/dptree |
| `drm` | `0.14.1` | `MIT` | https://github.com/Smithay/drm-rs |
| `drm-ffi` | `0.9.1` | `MIT` | https://github.com/Smithay/drm-rs |
| `drm-fourcc` | `2.2.0` | `MIT` | https://github.com/danielzfranklin/drm-fourcc-rs |
| `drm-sys` | `0.8.1` | `MIT` | https://github.com/Smithay/drm-rs |
| `dtoa` | `1.0.11` | `MIT OR Apache-2.0` | https://github.com/dtolnay/dtoa |
| `dtoa-short` | `0.3.5` | `MPL-2.0` | https://github.com/upsuper/dtoa-short |
| `dunce` | `1.0.5` | `CC0-1.0 OR MIT-0 OR Apache-2.0` | https://gitlab.com/kornelski/dunce |
| `dyn-clone` | `1.0.20` | `MIT OR Apache-2.0` | https://github.com/dtolnay/dyn-clone |
| `ecdsa` | `0.16.9` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/signatures/tree/master/ecdsa |
| `ed25519` | `2.2.3` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/signatures/tree/master/ed25519 |
| `ed25519-zebra` | `4.2.0` | `MIT OR Apache-2.0` | https://github.com/ZcashFoundation/ed25519-zebra |
| `either` | `1.16.0` | `MIT OR Apache-2.0` | https://github.com/rayon-rs/either |
| `elliptic-curve` | `0.13.8` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/traits/tree/master/elliptic-curve |
| `embed-resource` | `3.0.9` | `MIT` | https://github.com/nabijaczleweli/rust-embed-resource |
| `embed_plist` | `1.2.2` | `MIT OR Apache-2.0` | https://github.com/nvzqz/embed-plist-rs |
| `encoding_rs` | `0.8.35` | `(Apache-2.0 OR MIT) AND BSD-3-Clause` | https://github.com/hsivonen/encoding_rs |
| `endi` | `1.1.1` | `MIT` | https://github.com/zeenix/endi |
| `enumflags2` | `0.7.12` | `MIT OR Apache-2.0` | https://github.com/meithecatte/enumflags2 |
| `enumflags2_derive` | `0.7.12` | `MIT OR Apache-2.0` | https://github.com/meithecatte/enumflags2 |
| `equivalent` | `1.0.2` | `Apache-2.0 OR MIT` | https://github.com/indexmap-rs/equivalent |
| `erasable` | `1.3.0` | `MIT OR Apache-2.0` | https://github.com/CAD97/pointer-utils/tree/master/crates/erasable |
| `erased-serde` | `0.4.10` | `MIT OR Apache-2.0` | https://github.com/dtolnay/erased-serde |
| `errno` | `0.3.14` | `MIT OR Apache-2.0` | https://github.com/lambda-fairy/rust-errno |
| `esaxx-rs` | `0.1.10` | `Apache-2.0` | https://github.com/Narsil/esaxx-rs |
| `event-listener` | `5.4.1` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/event-listener |
| `event-listener-strategy` | `0.5.4` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/event-listener-strategy |
| `fallible-iterator` | `0.3.0` | `MIT/Apache-2.0` | https://github.com/sfackler/rust-fallible-iterator |
| `fallible-streaming-iterator` | `0.1.9` | `MIT/Apache-2.0` | https://github.com/sfackler/fallible-streaming-iterator |
| `fastrand` | `2.4.1` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/fastrand |
| `fdeflate` | `0.3.7` | `MIT OR Apache-2.0` | https://github.com/image-rs/fdeflate |
| `ff` | `0.13.1` | `MIT/Apache-2.0` | https://github.com/zkcrypto/ff |
| `fiat-crypto` | `0.2.9` | `MIT OR Apache-2.0 OR BSD-1-Clause` | https://github.com/mit-plv/fiat-crypto |
| `field-offset` | `0.3.6` | `MIT OR Apache-2.0` | https://github.com/Diggsey/rust-field-offset |
| `filetime` | `0.2.29` | `MIT/Apache-2.0` | https://github.com/alexcrichton/filetime |
| `find-msvc-tools` | `0.1.9` | `MIT OR Apache-2.0` | https://github.com/rust-lang/cc-rs |
| `find_cuda_helper` | `0.2.0` | `MIT OR Apache-2.0` | https://github.com/Rust-GPU/Rust-CUDA |
| `flate2` | `1.1.9` | `MIT OR Apache-2.0` | https://github.com/rust-lang/flate2-rs |
| `fnv` | `1.0.7` | `Apache-2.0 / MIT` | https://github.com/servo/rust-fnv |
| `foldhash` | `0.2.0` | `Zlib` | https://github.com/orlp/foldhash |
| `foreign-types` | `0.3.2` | `MIT/Apache-2.0` | https://github.com/sfackler/foreign-types |
| `foreign-types` | `0.5.0` | `MIT/Apache-2.0` | https://github.com/sfackler/foreign-types |
| `foreign-types-macros` | `0.2.3` | `MIT/Apache-2.0` | https://github.com/sfackler/foreign-types |
| `foreign-types-shared` | `0.1.1` | `MIT/Apache-2.0` | https://github.com/sfackler/foreign-types |
| `foreign-types-shared` | `0.3.1` | `MIT/Apache-2.0` | https://github.com/sfackler/foreign-types |
| `form_urlencoded` | `1.2.3` | `MIT OR Apache-2.0` | https://github.com/servo/rust-url |
| `futures` | `0.3.32` | `MIT OR Apache-2.0` | https://github.com/rust-lang/futures-rs |
| `futures-channel` | `0.3.32` | `MIT OR Apache-2.0` | https://github.com/rust-lang/futures-rs |
| `futures-core` | `0.3.32` | `MIT OR Apache-2.0` | https://github.com/rust-lang/futures-rs |
| `futures-executor` | `0.3.32` | `MIT OR Apache-2.0` | https://github.com/rust-lang/futures-rs |
| `futures-io` | `0.3.32` | `MIT OR Apache-2.0` | https://github.com/rust-lang/futures-rs |
| `futures-lite` | `2.6.1` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/futures-lite |
| `futures-macro` | `0.3.32` | `MIT OR Apache-2.0` | https://github.com/rust-lang/futures-rs |
| `futures-sink` | `0.3.32` | `MIT OR Apache-2.0` | https://github.com/rust-lang/futures-rs |
| `futures-task` | `0.3.32` | `MIT OR Apache-2.0` | https://github.com/rust-lang/futures-rs |
| `futures-util` | `0.3.32` | `MIT OR Apache-2.0` | https://github.com/rust-lang/futures-rs |
| `gbm` | `0.18.0` | `MIT` | https://github.com/Smithay/gbm.rs |
| `gbm-sys` | `0.4.0` | `MIT` | https://github.com/Drakulix/gbm.rs/tree/master/gbm-sys |
| `gdk` | `0.18.2` | `MIT` | https://github.com/gtk-rs/gtk3-rs |
| `gdk-pixbuf` | `0.18.5` | `MIT` | https://github.com/gtk-rs/gtk-rs-core |
| `gdk-pixbuf-sys` | `0.18.0` | `MIT` | https://github.com/gtk-rs/gtk-rs-core |
| `gdk-sys` | `0.18.2` | `MIT` | https://github.com/gtk-rs/gtk3-rs |
| `gdkwayland-sys` | `0.18.2` | `MIT` | https://github.com/gtk-rs/gtk3-rs |
| `gdkx11` | `0.18.2` | `MIT` | https://github.com/gtk-rs/gtk3-rs |
| `gdkx11-sys` | `0.18.2` | `MIT` | https://github.com/gtk-rs/gtk3-rs |
| `generic-array` | `0.14.7` | `MIT` | https://github.com/fizyk20/generic-array.git |
| `getrandom` | `0.2.17` | `MIT OR Apache-2.0` | https://github.com/rust-random/getrandom |
| `getrandom` | `0.3.4` | `MIT OR Apache-2.0` | https://github.com/rust-random/getrandom |
| `getrandom` | `0.4.3` | `MIT OR Apache-2.0` | https://github.com/rust-random/getrandom |
| `ghash` | `0.5.1` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/universal-hashes |
| `gio` | `0.18.4` | `MIT` | https://github.com/gtk-rs/gtk-rs-core |
| `gio-sys` | `0.18.1` | `MIT` | https://github.com/gtk-rs/gtk-rs-core |
| `gl` | `0.14.0` | `Apache-2.0` | https://github.com/brendanzab/gl-rs/ |
| `gl_generator` | `0.14.0` | `Apache-2.0` | https://github.com/brendanzab/gl-rs/ |
| `glib` | `0.18.5` | `MIT` | https://github.com/gtk-rs/gtk-rs-core |
| `glib-macros` | `0.18.5` | `MIT` | https://github.com/gtk-rs/gtk-rs-core |
| `glib-sys` | `0.18.1` | `MIT` | https://github.com/gtk-rs/gtk-rs-core |
| `glob` | `0.3.3` | `MIT OR Apache-2.0` | https://github.com/rust-lang/glob |
| `gobject-sys` | `0.18.0` | `MIT` | https://github.com/gtk-rs/gtk-rs-core |
| `gpiocdev` | `0.8.0` | `Apache-2.0 OR MIT` | https://github.com/warthog618/gpiocdev-rs |
| `gpiocdev-uapi` | `0.7.0` | `Apache-2.0 OR MIT` | https://github.com/warthog618/gpiocdev-rs |
| `group` | `0.13.0` | `MIT/Apache-2.0` | https://github.com/zkcrypto/group |
| `gtk` | `0.18.2` | `MIT` | https://github.com/gtk-rs/gtk3-rs |
| `gtk-sys` | `0.18.2` | `MIT` | https://github.com/gtk-rs/gtk3-rs |
| `gtk3-macros` | `0.18.2` | `MIT` | https://github.com/gtk-rs/gtk3-rs |
| `h2` | `0.4.19` | `MIT` | https://github.com/hyperium/h2 |
| `hashbrown` | `0.12.3` | `MIT OR Apache-2.0` | https://github.com/rust-lang/hashbrown |
| `hashbrown` | `0.14.5` | `MIT OR Apache-2.0` | https://github.com/rust-lang/hashbrown |
| `hashbrown` | `0.16.1` | `MIT OR Apache-2.0` | https://github.com/rust-lang/hashbrown |
| `hashbrown` | `0.17.1` | `MIT OR Apache-2.0` | https://github.com/rust-lang/hashbrown |
| `hashlink` | `0.9.1` | `MIT OR Apache-2.0` | https://github.com/kyren/hashlink |
| `heck` | `0.4.1` | `MIT OR Apache-2.0` | https://github.com/withoutboats/heck |
| `heck` | `0.5.0` | `MIT OR Apache-2.0` | https://github.com/withoutboats/heck |
| `hermit-abi` | `0.5.2` | `MIT OR Apache-2.0` | https://github.com/hermit-os/hermit-rs |
| `hex` | `0.4.3` | `MIT OR Apache-2.0` | https://github.com/KokaKiwi/rust-hex |
| `hkdf` | `0.12.4` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/KDFs/ |
| `hkdf` | `0.13.0` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/KDFs/ |
| `hmac` | `0.12.1` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/MACs |
| `hmac` | `0.13.0` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/MACs |
| `hmac-sha256` | `1.1.14` | `ISC` | https://github.com/jedisct1/rust-hmac-sha256 |
| `hound` | `3.5.1` | `Apache-2.0` | https://github.com/ruuda/hound |
| `html5ever` | `0.38.0` | `MIT OR Apache-2.0` | https://github.com/servo/html5ever |
| `html5ever` | `0.39.0` | `MIT OR Apache-2.0` | https://github.com/servo/html5ever |
| `http` | `0.2.12` | `MIT OR Apache-2.0` | https://github.com/hyperium/http |
| `http` | `1.4.2` | `MIT OR Apache-2.0` | https://github.com/hyperium/http |
| `http-body` | `0.4.6` | `MIT` | https://github.com/hyperium/http-body |
| `http-body` | `1.0.1` | `MIT` | https://github.com/hyperium/http-body |
| `http-body-util` | `0.1.3` | `MIT` | https://github.com/hyperium/http-body |
| `httparse` | `1.10.1` | `MIT OR Apache-2.0` | https://github.com/seanmonstar/httparse |
| `httpdate` | `1.0.3` | `MIT OR Apache-2.0` | https://github.com/pyfisch/httpdate |
| `hybrid-array` | `0.4.13` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/hybrid-array |
| `hyper` | `0.14.32` | `MIT` | https://github.com/hyperium/hyper |
| `hyper` | `1.10.1` | `MIT` | https://github.com/hyperium/hyper |
| `hyper-rustls` | `0.27.9` | `Apache-2.0 OR ISC OR MIT` | https://github.com/rustls/hyper-rustls |
| `hyper-tls` | `0.6.0` | `MIT/Apache-2.0` | https://github.com/hyperium/hyper-tls |
| `hyper-util` | `0.1.20` | `MIT` | https://github.com/hyperium/hyper-util |
| `iana-time-zone` | `0.1.65` | `MIT OR Apache-2.0` | https://github.com/strawlab/iana-time-zone |
| `iana-time-zone-haiku` | `0.1.2` | `MIT OR Apache-2.0` | https://github.com/strawlab/iana-time-zone |
| `ico` | `0.5.0` | `MIT` | https://github.com/mdsteele/rust-ico |
| `icu_collections` | `2.2.0` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `icu_locale_core` | `2.2.0` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `icu_normalizer` | `2.2.0` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `icu_normalizer_data` | `2.2.0` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `icu_properties` | `2.2.0` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `icu_properties_data` | `2.2.0` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `icu_provider` | `2.2.0` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `ident_case` | `1.0.1` | `MIT/Apache-2.0` | https://github.com/TedDriggs/ident_case |
| `idna` | `1.1.0` | `MIT OR Apache-2.0` | https://github.com/servo/rust-url/ |
| `idna_adapter` | `1.2.2` | `Apache-2.0 OR MIT` | https://github.com/hsivonen/idna_adapter |
| `image` | `0.25.10` | `MIT OR Apache-2.0` | https://github.com/image-rs/image |
| `include_dir` | `0.7.4` | `MIT` | https://github.com/Michael-F-Bryan/include_dir |
| `include_dir_macros` | `0.7.4` | `MIT` | https://github.com/Michael-F-Bryan/include_dir |
| `indexmap` | `1.9.3` | `Apache-2.0 OR MIT` | https://github.com/bluss/indexmap |
| `indexmap` | `2.14.0` | `Apache-2.0 OR MIT` | https://github.com/indexmap-rs/indexmap |
| `infer` | `0.22.0` | `MIT` | https://github.com/bojand/infer |
| `inout` | `0.1.4` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/utils |
| `ioctl-sys` | `0.8.0` | `MIT OR Apache-2.0` | https://github.com/jmesmon/ioctl |
| `iota-crypto` | `0.23.2` | `Apache-2.0` | https://github.com/iotaledger/crypto.rs |
| `iota_stronghold` | `2.1.0` | `Apache-2.0` | https://github.com/iotaledger/stronghold.rs |
| `ipnet` | `2.12.0` | `MIT OR Apache-2.0` | https://github.com/krisprice/ipnet |
| `is-docker` | `0.2.0` | `MIT` | https://github.com/TheLarkInn/is-docker |
| `is-wsl` | `0.4.0` | `MIT` | https://github.com/TheLarkInn/is-wsl |
| `is_terminal_polyfill` | `1.70.2` | `MIT OR Apache-2.0` | https://github.com/polyfill-rs/is_terminal_polyfill |
| `iterator-sorted` | `0.1.0` | `Apache-2.0` | https://github.com/iotaledger/common-rs |
| `itertools` | `0.10.5` | `MIT/Apache-2.0` | https://github.com/rust-itertools/itertools |
| `itertools` | `0.13.0` | `MIT OR Apache-2.0` | https://github.com/rust-itertools/itertools |
| `itertools` | `0.14.0` | `MIT OR Apache-2.0` | https://github.com/rust-itertools/itertools |
| `itoa` | `1.0.18` | `MIT OR Apache-2.0` | https://github.com/dtolnay/itoa |
| `javascriptcore-rs` | `1.1.2` | `MIT` | https://github.com/tauri-apps/javascriptcore-rs |
| `javascriptcore-rs-sys` | `1.1.1` | `MIT` | https://github.com/tauri-apps/javascriptcore-rs |
| `jni` | `0.21.1` | `MIT/Apache-2.0` | https://github.com/jni-rs/jni-rs |
| `jni-sys` | `0.3.1` | `MIT OR Apache-2.0` | https://github.com/jni-rs/jni-sys |
| `jni-sys` | `0.4.1` | `MIT OR Apache-2.0` | https://github.com/jni-rs/jni-sys |
| `jni-sys-macros` | `0.4.1` | `MIT OR Apache-2.0` | https://github.com/jni-rs/jni-sys |
| `jobserver` | `0.1.34` | `MIT OR Apache-2.0` | https://github.com/rust-lang/jobserver-rs |
| `js-sys` | `0.3.103` | `MIT OR Apache-2.0` | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/js-sys |
| `json-patch` | `3.0.1` | `MIT/Apache-2.0` | https://github.com/idubrov/json-patch |
| `json-patch` | `4.2.0` | `MIT/Apache-2.0` | https://github.com/idubrov/json-patch |
| `jsonptr` | `0.6.3` | `MIT OR Apache-2.0` | https://github.com/chanced/jsonptr |
| `jsonptr` | `0.7.1` | `MIT OR Apache-2.0` | https://github.com/chanced/jsonptr |
| `k256` | `0.13.4` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/elliptic-curves/tree/master/k256 |
| `keyboard-types` | `0.7.0` | `MIT OR Apache-2.0` | https://github.com/pyfisch/keyboard-types |
| `khronos-egl` | `6.0.0` | `MIT/Apache-2.0` | https://github.com/timothee-haudebourg/khronos-egl |
| `khronos_api` | `3.1.0` | `Apache-2.0` | https://github.com/brendanzab/gl-rs/ |
| `lazy_static` | `1.5.0` | `MIT OR Apache-2.0` | https://github.com/rust-lang-nursery/lazy-static.rs |
| `lewton` | `0.10.2` | `MIT OR Apache-2.0` | https://github.com/RustAudio/lewton |
| `libappindicator` | `0.9.0` | `Apache-2.0 OR MIT` | — |
| `libappindicator-sys` | `0.9.0` | `Apache-2.0 OR MIT` | — |
| `libc` | `0.2.186` | `MIT OR Apache-2.0` | https://github.com/rust-lang/libc |
| `libdbus-sys` | `0.2.7` | `Apache-2.0/MIT` | https://github.com/diwic/dbus-rs |
| `libflate` | `2.3.0` | `MIT` | https://github.com/sile/libflate |
| `libflate_lz77` | `2.3.0` | `MIT` | https://github.com/sile/libflate |
| `libloading` | `0.7.4` | `ISC` | https://github.com/nagisa/rust_libloading/ |
| `libloading` | `0.8.9` | `ISC` | https://github.com/nagisa/rust_libloading/ |
| `libredox` | `0.1.17` | `MIT` | https://gitlab.redox-os.org/redox-os/libredox.git |
| `libsodium-sys-stable` | `1.24.0` | `MIT OR Apache-2.0` | https://github.com/jedisct1/libsodium-sys-stable |
| `libspa` | `0.9.2` | `MIT` | https://gitlab.freedesktop.org/pipewire/pipewire-rs |
| `libspa-sys` | `0.9.2` | `MIT` | https://gitlab.freedesktop.org/pipewire/pipewire-rs |
| `libsqlite3-sys` | `0.28.0` | `MIT` | https://github.com/rusqlite/rusqlite |
| `libwayshot-xcap` | `0.3.2` | `BSD-2-Clause` | https://github.com/nashaofu/wayshot |
| `link-section` | `0.19.4` | `Apache-2.0 OR MIT` | https://github.com/mmastrac/linktime |
| `linux-raw-sys` | `0.12.1` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | https://github.com/sunfishcode/linux-raw-sys |
| `linux-raw-sys` | `0.4.15` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | https://github.com/sunfishcode/linux-raw-sys |
| `linux-raw-sys` | `0.9.4` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | https://github.com/sunfishcode/linux-raw-sys |
| `litemap` | `0.8.2` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `llama-cpp-2` | `0.1.156` | `MIT OR Apache-2.0` | https://github.com/utilityai/llama-cpp-rs |
| `llama-cpp-sys-2` | `0.1.156` | `MIT OR Apache-2.0` | https://github.com/utilityai/llama-cpp-rs |
| `lock_api` | `0.4.14` | `MIT OR Apache-2.0` | https://github.com/Amanieu/parking_lot |
| `log` | `0.4.33` | `MIT OR Apache-2.0` | https://github.com/rust-lang/log |
| `lzma-rust2` | `0.15.8` | `Apache-2.0` | https://github.com/hasenbanck/lzma-rust2/ |
| `mach2` | `0.4.3` | `BSD-2-Clause OR MIT OR Apache-2.0` | https://github.com/JohnTitor/mach2 |
| `macro_rules_attribute` | `0.2.2` | `Apache-2.0 OR MIT OR Zlib` | https://github.com/danielhenrymantilla/macro_rules_attribute-rs |
| `macro_rules_attribute-proc_macro` | `0.2.2` | `Apache-2.0 OR MIT OR Zlib` | https://github.com/danielhenrymantilla/macro_rules_attribute-rs |
| `markup5ever` | `0.38.0` | `MIT OR Apache-2.0` | https://github.com/servo/html5ever |
| `markup5ever` | `0.39.0` | `MIT OR Apache-2.0` | https://github.com/servo/html5ever |
| `matchers` | `0.2.0` | `MIT` | https://github.com/hawkw/matchers |
| `matrixmultiply` | `0.3.10` | `MIT/Apache-2.0` | https://github.com/bluss/matrixmultiply/ |
| `memchr` | `2.8.2` | `Unlicense OR MIT` | https://github.com/BurntSushi/memchr |
| `memmap2` | `0.9.11` | `MIT OR Apache-2.0` | https://github.com/RazrFalcon/memmap2-rs |
| `memoffset` | `0.6.5` | `MIT` | https://github.com/Gilnaa/memoffset |
| `memoffset` | `0.9.1` | `MIT` | https://github.com/Gilnaa/memoffset |
| `mime` | `0.3.17` | `MIT OR Apache-2.0` | https://github.com/hyperium/mime |
| `mime_guess` | `2.0.5` | `MIT` | https://github.com/abonander/mime_guess |
| `minimal-lexical` | `0.2.1` | `MIT/Apache-2.0` | https://github.com/Alexhuszagh/minimal-lexical |
| `minisign-verify` | `0.2.5` | `MIT` | https://github.com/jedisct1/rust-minisign-verify |
| `miniz_oxide` | `0.8.9` | `MIT OR Zlib OR Apache-2.0` | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| `mio` | `1.2.1` | `MIT` | https://github.com/tokio-rs/mio |
| `monostate` | `0.1.18` | `MIT OR Apache-2.0` | https://github.com/dtolnay/monostate |
| `monostate-impl` | `0.1.18` | `MIT OR Apache-2.0` | https://github.com/dtolnay/monostate |
| `moxcms` | `0.8.1` | `BSD-3-Clause OR Apache-2.0` | https://github.com/awxkee/moxcms.git |
| `muda` | `0.19.3` | `Apache-2.0 OR MIT` | https://github.com/tauri-apps/muda |
| `native-tls` | `0.2.18` | `MIT OR Apache-2.0` | https://github.com/rust-native-tls/rust-native-tls |
| `ndarray` | `0.15.6` | `MIT OR Apache-2.0` | https://github.com/rust-ndarray/ndarray |
| `ndarray` | `0.17.2` | `MIT OR Apache-2.0` | https://github.com/rust-ndarray/ndarray |
| `ndarray-npy` | `0.8.1` | `MIT OR Apache-2.0` | https://github.com/jturner314/ndarray-npy |
| `ndk` | `0.8.0` | `MIT OR Apache-2.0` | https://github.com/rust-mobile/ndk |
| `ndk` | `0.9.0` | `MIT OR Apache-2.0` | https://github.com/rust-mobile/ndk |
| `ndk-context` | `0.1.1` | `MIT OR Apache-2.0` | https://github.com/rust-windowing/android-ndk-rs |
| `ndk-sys` | `0.5.0+25.2.9519653` | `MIT OR Apache-2.0` | https://github.com/rust-mobile/ndk |
| `ndk-sys` | `0.6.0+11769913` | `MIT OR Apache-2.0` | https://github.com/rust-mobile/ndk |
| `new_debug_unreachable` | `1.0.6` | `MIT` | https://github.com/mbrubeck/rust-debug-unreachable |
| `nix` | `0.24.3` | `MIT` | https://github.com/nix-rust/nix |
| `nix` | `0.30.1` | `MIT` | https://github.com/nix-rust/nix |
| `no_std_io2` | `0.9.4` | `Apache-2.0 OR MIT` | https://github.com/wcampbell0x2a/no-std-io2 |
| `nom` | `7.1.3` | `MIT` | https://github.com/Geal/nom |
| `nom` | `8.0.0` | `MIT` | https://github.com/rust-bakery/nom |
| `nu-ansi-term` | `0.50.3` | `MIT` | https://github.com/nushell/nu-ansi-term |
| `num-bigint` | `0.4.6` | `MIT OR Apache-2.0` | https://github.com/rust-num/num-bigint |
| `num-complex` | `0.4.6` | `MIT OR Apache-2.0` | https://github.com/rust-num/num-complex |
| `num-conv` | `0.2.2` | `MIT OR Apache-2.0` | https://github.com/jhpratt/num-conv |
| `num-derive` | `0.4.2` | `MIT OR Apache-2.0` | https://github.com/rust-num/num-derive |
| `num-integer` | `0.1.46` | `MIT OR Apache-2.0` | https://github.com/rust-num/num-integer |
| `num-traits` | `0.2.19` | `MIT OR Apache-2.0` | https://github.com/rust-num/num-traits |
| `num_enum` | `0.7.6` | `BSD-3-Clause OR MIT OR Apache-2.0` | https://github.com/illicitonion/num_enum |
| `num_enum_derive` | `0.7.6` | `BSD-3-Clause OR MIT OR Apache-2.0` | https://github.com/illicitonion/num_enum |
| `nvml-wrapper` | `0.12.1` | `MIT OR Apache-2.0` | https://github.com/Cldfire/nvml-wrapper |
| `nvml-wrapper-sys` | `0.9.1` | `MIT OR Apache-2.0` | https://github.com/Cldfire/nvml-wrapper |
| `objc2` | `0.6.4` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2-app-kit` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-av-foundation` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-avf-audio` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-cloud-kit` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-core-audio` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-core-audio-types` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-core-data` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-core-foundation` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-core-graphics` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-core-image` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-core-location` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-core-media` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-core-text` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-core-video` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-encode` | `4.1.0` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2-exception-helper` | `0.1.1` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-foundation` | `0.3.2` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2-image-io` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-io-surface` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-media-toolbox` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-metal` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-quartz-core` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-ui-kit` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-user-notifications` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-web-kit` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `object` | `0.39.1` | `Apache-2.0 OR MIT` | https://github.com/gimli-rs/object |
| `oboe` | `0.6.1` | `Apache-2.0` | https://github.com/katyo/oboe-rs |
| `oboe-sys` | `0.6.1` | `Apache-2.0` | https://github.com/katyo/oboe-rs |
| `ogg` | `0.8.0` | `BSD-3-Clause` | https://github.com/RustAudio/ogg |
| `oid-registry` | `0.8.1` | `MIT OR Apache-2.0` | https://github.com/rusticata/oid-registry.git |
| `once_cell` | `1.21.4` | `MIT OR Apache-2.0` | https://github.com/matklad/once_cell |
| `once_cell_polyfill` | `1.70.2` | `MIT OR Apache-2.0` | https://github.com/polyfill-rs/once_cell_polyfill |
| `onig` | `6.5.3` | `MIT` | https://github.com/iwillspeak/rust-onig |
| `onig_sys` | `69.9.3` | `MIT` | https://github.com/rust-onig/rust-onig |
| `opaque-debug` | `0.3.1` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/utils |
| `open` | `5.3.5` | `MIT` | https://github.com/Byron/open-rs |
| `openssl` | `0.10.81` | `Apache-2.0` | https://github.com/rust-openssl/rust-openssl |
| `openssl-macros` | `0.1.1` | `MIT/Apache-2.0` | — |
| `openssl-probe` | `0.2.1` | `MIT OR Apache-2.0` | https://github.com/rustls/openssl-probe |
| `openssl-sys` | `0.9.117` | `MIT` | https://github.com/rust-openssl/rust-openssl |
| `option-ext` | `0.2.0` | `MPL-2.0` | https://github.com/soc/option-ext.git |
| `ordered-stream` | `0.2.0` | `MIT OR Apache-2.0` | https://github.com/danieldg/ordered-stream |
| `ort` | `2.0.0-rc.11` | `MIT OR Apache-2.0` | https://github.com/pykeio/ort |
| `ort-sys` | `2.0.0-rc.11` | `MIT OR Apache-2.0` | https://github.com/pykeio/ort |
| `pango` | `0.18.3` | `MIT` | https://github.com/gtk-rs/gtk-rs-core |
| `pango-sys` | `0.18.0` | `MIT` | https://github.com/gtk-rs/gtk-rs-core |
| `parking` | `2.2.1` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/parking |
| `parking_lot` | `0.12.5` | `MIT OR Apache-2.0` | https://github.com/Amanieu/parking_lot |
| `parking_lot_core` | `0.9.12` | `MIT OR Apache-2.0` | https://github.com/Amanieu/parking_lot |
| `paste` | `1.0.15` | `MIT OR Apache-2.0` | https://github.com/dtolnay/paste |
| `pathdiff` | `0.2.3` | `MIT/Apache-2.0` | https://github.com/Manishearth/pathdiff |
| `pbkdf2` | `0.12.2` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/password-hashes/tree/master/pbkdf2 |
| `pem-rfc7468` | `1.0.0` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/formats |
| `percent-encoding` | `2.3.2` | `MIT OR Apache-2.0` | https://github.com/servo/rust-url/ |
| `pest` | `2.8.7` | `MIT OR Apache-2.0` | https://github.com/pest-parser/pest |
| `pest_derive` | `2.8.7` | `MIT OR Apache-2.0` | https://github.com/pest-parser/pest |
| `pest_generator` | `2.8.7` | `MIT OR Apache-2.0` | https://github.com/pest-parser/pest |
| `pest_meta` | `2.8.7` | `MIT OR Apache-2.0` | https://github.com/pest-parser/pest |
| `phf` | `0.13.1` | `MIT` | https://github.com/rust-phf/rust-phf |
| `phf_codegen` | `0.13.1` | `MIT` | https://github.com/rust-phf/rust-phf |
| `phf_generator` | `0.13.1` | `MIT` | https://github.com/rust-phf/rust-phf |
| `phf_macros` | `0.13.1` | `MIT` | https://github.com/rust-phf/rust-phf |
| `phf_shared` | `0.13.1` | `MIT` | https://github.com/rust-phf/rust-phf |
| `pin-project` | `1.1.13` | `Apache-2.0 OR MIT` | https://github.com/taiki-e/pin-project |
| `pin-project-internal` | `1.1.13` | `Apache-2.0 OR MIT` | https://github.com/taiki-e/pin-project |
| `pin-project-lite` | `0.2.17` | `Apache-2.0 OR MIT` | https://github.com/taiki-e/pin-project-lite |
| `piper` | `0.2.5` | `MIT OR Apache-2.0` | https://github.com/smol-rs/piper |
| `pipewire` | `0.9.2` | `MIT` | https://gitlab.freedesktop.org/pipewire/pipewire-rs |
| `pipewire-sys` | `0.9.2` | `MIT` | https://gitlab.freedesktop.org/pipewire/pipewire-rs |
| `pkcs8` | `0.10.2` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/formats/tree/master/pkcs8 |
| `pkg-config` | `0.3.33` | `MIT OR Apache-2.0` | https://github.com/rust-lang/pkg-config-rs |
| `plist` | `1.10.0` | `MIT` | https://github.com/ebarnard/rust-plist/ |
| `png` | `0.17.16` | `MIT OR Apache-2.0` | https://github.com/image-rs/image-png |
| `png` | `0.18.1` | `MIT OR Apache-2.0` | https://github.com/image-rs/image-png |
| `polling` | `3.11.0` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/polling |
| `poly1305` | `0.8.0` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/universal-hashes |
| `polyval` | `0.6.2` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/universal-hashes |
| `portable-atomic` | `1.13.1` | `Apache-2.0 OR MIT` | https://github.com/taiki-e/portable-atomic |
| `portable-atomic-util` | `0.2.7` | `Apache-2.0 OR MIT` | https://github.com/taiki-e/portable-atomic-util |
| `potential_utf` | `0.1.5` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `powerfmt` | `0.2.0` | `MIT OR Apache-2.0` | https://github.com/jhpratt/powerfmt |
| `ppv-lite86` | `0.2.21` | `MIT OR Apache-2.0` | https://github.com/cryptocorrosion/cryptocorrosion |
| `precomputed-hash` | `0.1.1` | `MIT` | https://github.com/emilio/precomputed-hash |
| `prettyplease` | `0.2.37` | `MIT OR Apache-2.0` | https://github.com/dtolnay/prettyplease |
| `primal-check` | `0.3.4` | `MIT OR Apache-2.0` | https://github.com/huonw/primal |
| `proc-macro-crate` | `1.3.1` | `MIT OR Apache-2.0` | https://github.com/bkchr/proc-macro-crate |
| `proc-macro-crate` | `2.0.2` | `MIT OR Apache-2.0` | https://github.com/bkchr/proc-macro-crate |
| `proc-macro-crate` | `3.5.0` | `MIT OR Apache-2.0` | https://github.com/bkchr/proc-macro-crate |
| `proc-macro-error` | `1.0.4` | `MIT OR Apache-2.0` | https://gitlab.com/CreepySkeleton/proc-macro-error |
| `proc-macro-error-attr` | `1.0.4` | `MIT OR Apache-2.0` | https://gitlab.com/CreepySkeleton/proc-macro-error |
| `proc-macro-error-attr2` | `2.0.0` | `MIT OR Apache-2.0` | https://github.com/GnomedDev/proc-macro-error-2 |
| `proc-macro-error2` | `2.0.1` | `MIT OR Apache-2.0` | https://github.com/GnomedDev/proc-macro-error-2 |
| `proc-macro2` | `1.0.106` | `MIT OR Apache-2.0` | https://github.com/dtolnay/proc-macro2 |
| `proptest` | `1.12.0` | `MIT OR Apache-2.0` | https://github.com/proptest-rs/proptest |
| `psm` | `0.1.32` | `MIT OR Apache-2.0` | https://github.com/rust-lang/stacker/ |
| `pxfm` | `0.1.29` | `BSD-3-Clause OR Apache-2.0` | https://github.com/awxkee/pxfm |
| `py_literal` | `0.4.0` | `MIT OR Apache-2.0` | https://github.com/jturner314/py_literal |
| `quick-xml` | `0.41.0` | `MIT` | https://github.com/tafia/quick-xml |
| `quote` | `1.0.46` | `MIT OR Apache-2.0` | https://github.com/dtolnay/quote |
| `r-efi` | `5.3.0` | `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | https://github.com/r-efi/r-efi |
| `r-efi` | `6.0.0` | `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | https://github.com/r-efi/r-efi |
| `r2d2` | `0.8.10` | `MIT/Apache-2.0` | https://github.com/sfackler/r2d2 |
| `r2d2_sqlite` | `0.24.0` | `MIT` | https://github.com/ivanceras/r2d2-sqlite |
| `rand` | `0.10.1` | `MIT OR Apache-2.0` | https://github.com/rust-random/rand |
| `rand` | `0.8.6` | `MIT OR Apache-2.0` | https://github.com/rust-random/rand |
| `rand` | `0.9.4` | `MIT OR Apache-2.0` | https://github.com/rust-random/rand |
| `rand_chacha` | `0.3.1` | `MIT OR Apache-2.0` | https://github.com/rust-random/rand |
| `rand_chacha` | `0.9.0` | `MIT OR Apache-2.0` | https://github.com/rust-random/rand |
| `rand_core` | `0.10.1` | `MIT OR Apache-2.0` | https://github.com/rust-random/rand_core |
| `rand_core` | `0.6.4` | `MIT OR Apache-2.0` | https://github.com/rust-random/rand |
| `rand_core` | `0.9.5` | `MIT OR Apache-2.0` | https://github.com/rust-random/rand |
| `rand_xorshift` | `0.5.0` | `MIT OR Apache-2.0` | https://github.com/rust-random/rngs |
| `raw-window-handle` | `0.6.2` | `MIT OR Apache-2.0 OR Zlib` | https://github.com/rust-windowing/raw-window-handle |
| `rawpointer` | `0.2.1` | `MIT/Apache-2.0` | https://github.com/bluss/rawpointer/ |
| `rayon` | `1.12.0` | `MIT OR Apache-2.0` | https://github.com/rayon-rs/rayon |
| `rayon-cond` | `0.4.0` | `Apache-2.0/MIT` | https://github.com/cuviper/rayon-cond |
| `rayon-core` | `1.13.0` | `MIT OR Apache-2.0` | https://github.com/rayon-rs/rayon |
| `rc-box` | `1.3.0` | `MIT OR Apache-2.0` | https://github.com/CAD97/pointer-utils/tree/master/crates/rc-box |
| `rcgen` | `0.14.10` | `MIT OR Apache-2.0` | https://github.com/rustls/rcgen |
| `redox_syscall` | `0.5.18` | `MIT` | https://gitlab.redox-os.org/redox-os/syscall |
| `redox_users` | `0.4.6` | `MIT` | https://gitlab.redox-os.org/redox-os/users |
| `redox_users` | `0.5.2` | `MIT` | https://gitlab.redox-os.org/redox-os/users |
| `ref-cast` | `1.0.25` | `MIT OR Apache-2.0` | https://github.com/dtolnay/ref-cast |
| `ref-cast-impl` | `1.0.25` | `MIT OR Apache-2.0` | https://github.com/dtolnay/ref-cast |
| `regex` | `1.12.4` | `MIT OR Apache-2.0` | https://github.com/rust-lang/regex |
| `regex-automata` | `0.4.14` | `MIT OR Apache-2.0` | https://github.com/rust-lang/regex |
| `regex-syntax` | `0.8.11` | `MIT OR Apache-2.0` | https://github.com/rust-lang/regex |
| `reqwest` | `0.12.28` | `MIT OR Apache-2.0` | https://github.com/seanmonstar/reqwest |
| `reqwest` | `0.13.4` | `MIT OR Apache-2.0` | https://github.com/seanmonstar/reqwest |
| `rfc6979` | `0.4.0` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/signatures/tree/master/rfc6979 |
| `rfd` | `0.16.0` | `MIT` | https://github.com/PolyMeilex/rfd |
| `rgb` | `0.8.53` | `MIT` | https://github.com/kornelski/rust-rgb |
| `ring` | `0.17.14` | `Apache-2.0 AND ISC` | https://github.com/briansmith/ring |
| `rle-decode-fast` | `1.0.3` | `MIT OR Apache-2.0` | https://github.com/WanzenBug/rle-decode-helper |
| `rodio` | `0.17.3` | `MIT OR Apache-2.0` | https://github.com/RustAudio/rodio |
| `rusqlite` | `0.31.0` | `MIT` | https://github.com/rusqlite/rusqlite |
| `rust-argon2` | `1.0.0` | `MIT/Apache-2.0` | https://github.com/sru-systems/rust-argon2 |
| `rust-argon2` | `2.1.0` | `MIT/Apache-2.0` | https://github.com/sru-systems/rust-argon2 |
| `rustc-hash` | `2.1.2` | `Apache-2.0 OR MIT` | https://github.com/rust-lang/rustc-hash |
| `rustc_version` | `0.4.1` | `MIT OR Apache-2.0` | https://github.com/djc/rustc-version-rs |
| `rustfft` | `6.4.1` | `MIT OR Apache-2.0` | https://github.com/ejmahler/RustFFT |
| `rusticata-macros` | `4.1.0` | `MIT/Apache-2.0` | https://github.com/rusticata/rusticata-macros.git |
| `rustix` | `0.38.44` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | https://github.com/bytecodealliance/rustix |
| `rustix` | `1.1.4` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | https://github.com/bytecodealliance/rustix |
| `rustls` | `0.23.46` | `Apache-2.0 OR ISC OR MIT` | https://github.com/rustls/rustls |
| `rustls-pki-types` | `1.14.1` | `MIT OR Apache-2.0` | https://github.com/rustls/pki-types |
| `rustls-webpki` | `0.103.16` | `ISC` | https://github.com/rustls/webpki |
| `rustversion` | `1.0.22` | `MIT OR Apache-2.0` | https://github.com/dtolnay/rustversion |
| `ryu` | `1.0.23` | `Apache-2.0 OR BSL-1.0` | https://github.com/dtolnay/ryu |
| `salsa20` | `0.10.2` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/stream-ciphers |
| `same-file` | `1.0.6` | `Unlicense/MIT` | https://github.com/BurntSushi/same-file |
| `schannel` | `0.1.29` | `MIT` | https://github.com/steffengy/schannel-rs |
| `scheduled-thread-pool` | `0.2.7` | `MIT/Apache-2.0` | https://github.com/sfackler/scheduled-thread-pool |
| `schemars` | `0.8.22` | `MIT` | https://github.com/GREsau/schemars |
| `schemars` | `0.9.0` | `MIT` | https://github.com/GREsau/schemars |
| `schemars` | `1.2.1` | `MIT` | https://github.com/GREsau/schemars |
| `schemars_derive` | `0.8.22` | `MIT` | https://github.com/GREsau/schemars |
| `scoped-tls` | `1.0.1` | `MIT/Apache-2.0` | https://github.com/alexcrichton/scoped-tls |
| `scopeguard` | `1.2.0` | `MIT OR Apache-2.0` | https://github.com/bluss/scopeguard |
| `scrypt` | `0.11.0` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/password-hashes/tree/master/scrypt |
| `sec1` | `0.7.3` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/formats/tree/master/sec1 |
| `security-framework` | `3.7.0` | `MIT OR Apache-2.0` | https://github.com/kornelski/rust-security-framework |
| `security-framework-sys` | `2.17.0` | `MIT OR Apache-2.0` | https://github.com/kornelski/rust-security-framework |
| `selectors` | `0.36.1` | `MPL-2.0` | https://github.com/servo/stylo |
| `selectors` | `0.38.0` | `MPL-2.0` | https://github.com/servo/stylo |
| `semver` | `1.0.28` | `MIT OR Apache-2.0` | https://github.com/dtolnay/semver |
| `serde` | `1.0.228` | `MIT OR Apache-2.0` | https://github.com/serde-rs/serde |
| `serde-untagged` | `0.1.9` | `MIT OR Apache-2.0` | https://github.com/dtolnay/serde-untagged |
| `serde_core` | `1.0.228` | `MIT OR Apache-2.0` | https://github.com/serde-rs/serde |
| `serde_derive` | `1.0.228` | `MIT OR Apache-2.0` | https://github.com/serde-rs/serde |
| `serde_derive_internals` | `0.29.1` | `MIT OR Apache-2.0` | https://github.com/serde-rs/serde |
| `serde_json` | `1.0.150` | `MIT OR Apache-2.0` | https://github.com/serde-rs/json |
| `serde_repr` | `0.1.20` | `MIT OR Apache-2.0` | https://github.com/dtolnay/serde-repr |
| `serde_spanned` | `0.6.9` | `MIT OR Apache-2.0` | https://github.com/toml-rs/toml |
| `serde_spanned` | `1.1.1` | `MIT OR Apache-2.0` | https://github.com/toml-rs/toml |
| `serde_urlencoded` | `0.7.1` | `MIT/Apache-2.0` | https://github.com/nox/serde_urlencoded |
| `serde_with` | `3.21.0` | `MIT OR Apache-2.0` | https://github.com/jonasbb/serde_with/ |
| `serde_with_macros` | `3.21.0` | `MIT OR Apache-2.0` | https://github.com/jonasbb/serde_with/ |
| `serialize-to-javascript` | `0.1.2` | `MIT OR Apache-2.0` | https://github.com/chippers/serialize-to-javascript |
| `serialize-to-javascript-impl` | `0.1.2` | `MIT OR Apache-2.0` | https://github.com/chippers/serialize-to-javascript |
| `servo_arc` | `0.4.3` | `MIT OR Apache-2.0` | https://github.com/servo/stylo |
| `sha1` | `0.10.6` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/hashes |
| `sha2` | `0.10.9` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/hashes |
| `sha2` | `0.11.0` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/hashes |
| `sharded-slab` | `0.1.7` | `MIT` | https://github.com/hawkw/sharded-slab |
| `shlex` | `1.3.0` | `MIT OR Apache-2.0` | https://github.com/comex/rust-shlex |
| `shlex` | `2.0.1` | `MIT OR Apache-2.0` | https://github.com/comex/rust-shlex |
| `signal-hook-registry` | `1.4.8` | `MIT OR Apache-2.0` | https://github.com/vorner/signal-hook |
| `signature` | `2.2.0` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/traits/tree/master/signature |
| `simd-adler32` | `0.3.9` | `MIT` | https://github.com/mcountryman/simd-adler32 |
| `siphasher` | `1.0.3` | `MIT/Apache-2.0` | https://github.com/jedisct1/rust-siphash |
| `slab` | `0.4.12` | `MIT` | https://github.com/tokio-rs/slab |
| `smallvec` | `1.15.2` | `MIT OR Apache-2.0` | https://github.com/servo/rust-smallvec |
| `socket2` | `0.5.10` | `MIT OR Apache-2.0` | https://github.com/rust-lang/socket2 |
| `socket2` | `0.6.4` | `MIT OR Apache-2.0` | https://github.com/rust-lang/socket2 |
| `socks` | `0.3.4` | `MIT/Apache-2.0` | https://github.com/sfackler/rust-socks |
| `softbuffer` | `0.4.8` | `MIT OR Apache-2.0` | https://github.com/rust-windowing/softbuffer |
| `sonora` | `0.3.0` | `BSD-3-Clause` | https://github.com/dignifiedquire/sonora |
| `sonora-aec3` | `0.3.0` | `BSD-3-Clause` | https://github.com/dignifiedquire/sonora |
| `sonora-agc2` | `0.3.0` | `BSD-3-Clause` | https://github.com/dignifiedquire/sonora |
| `sonora-common-audio` | `0.3.0` | `BSD-3-Clause` | https://github.com/dignifiedquire/sonora |
| `sonora-fft` | `0.3.0` | `BSD-3-Clause` | https://github.com/dignifiedquire/sonora |
| `sonora-ns` | `0.3.0` | `BSD-3-Clause` | https://github.com/dignifiedquire/sonora |
| `sonora-simd` | `0.3.0` | `BSD-3-Clause` | https://github.com/dignifiedquire/sonora |
| `soup3` | `0.5.0` | `MIT` | https://gitlab.gnome.org/World/Rust/soup3-rs |
| `soup3-sys` | `0.5.0` | `MIT` | https://gitlab.gnome.org/World/Rust/soup3-rs |
| `spake2` | `0.4.0` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/PAKEs/tree/master/spake2 |
| `spki` | `0.7.3` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/formats/tree/master/spki |
| `spm_precompiled` | `0.1.4` | `Apache-2.0` | https://github.com/huggingface/spm_precompiled |
| `stable_deref_trait` | `1.2.1` | `MIT OR Apache-2.0` | https://github.com/storyyeller/stable_deref_trait |
| `stacker` | `0.1.25` | `MIT OR Apache-2.0` | https://github.com/rust-lang/stacker |
| `static_assertions` | `1.1.0` | `MIT OR Apache-2.0` | https://github.com/nvzqz/static-assertions-rs |
| `static_vcruntime` | `3.0.0` | `MIT OR Apache-2.0 OR Zlib` | https://github.com/ChrisDenton/static_vcruntime |
| `strength_reduce` | `0.2.4` | `MIT OR Apache-2.0` | http://github.com/ejmahler/strength_reduce |
| `string_cache` | `0.9.0` | `MIT OR Apache-2.0` | https://github.com/servo/string-cache |
| `string_cache_codegen` | `0.6.1` | `MIT OR Apache-2.0` | https://github.com/servo/string-cache |
| `stronghold-derive` | `1.0.0` | `Apache-2.0` | https://github.com/iotaledger/stronghold.rs |
| `stronghold-runtime` | `2.0.1` | `Apache-2.0` | https://github.com/iotaledger/stronghold.rs |
| `stronghold-utils` | `1.0.0` | `Apache-2.0` | https://github.com/iotaledger/stronghold.rs |
| `stronghold_engine` | `2.0.1` | `Apache-2.0` | https://github.com/iotaledger/stronghold.rs |
| `strsim` | `0.11.1` | `MIT` | https://github.com/rapidfuzz/strsim-rs |
| `subtle` | `2.6.1` | `BSD-3-Clause` | https://github.com/dalek-cryptography/subtle |
| `swift-rs` | `1.0.9` | `MIT OR Apache-2.0` | https://github.com/Brendonovich/swift-rs |
| `symphonia` | `0.5.5` | `MPL-2.0` | https://github.com/pdeljanov/Symphonia |
| `symphonia-bundle-mp3` | `0.5.5` | `MPL-2.0` | https://github.com/pdeljanov/Symphonia |
| `symphonia-core` | `0.5.5` | `MPL-2.0` | https://github.com/pdeljanov/Symphonia |
| `symphonia-metadata` | `0.5.5` | `MPL-2.0` | https://github.com/pdeljanov/Symphonia |
| `syn` | `1.0.109` | `MIT OR Apache-2.0` | https://github.com/dtolnay/syn |
| `syn` | `2.0.118` | `MIT OR Apache-2.0` | https://github.com/dtolnay/syn |
| `syn` | `3.0.6` | `MIT OR Apache-2.0` | https://github.com/dtolnay/syn |
| `sync_wrapper` | `1.0.2` | `Apache-2.0` | https://github.com/Actyx/sync_wrapper |
| `synstructure` | `0.13.2` | `MIT` | https://github.com/mystor/synstructure |
| `system-configuration` | `0.7.0` | `MIT OR Apache-2.0` | https://github.com/mullvad/system-configuration-rs |
| `system-configuration-sys` | `0.6.0` | `MIT OR Apache-2.0` | https://github.com/mullvad/system-configuration-rs |
| `system-deps` | `6.2.2` | `MIT OR Apache-2.0` | https://github.com/gdesmott/system-deps |
| `system-deps` | `7.0.8` | `MIT OR Apache-2.0` | https://github.com/gdesmott/system-deps |
| `take_mut` | `0.2.2` | `MIT` | https://github.com/Sgeo/take_mut |
| `takecell` | `0.1.1` | `MIT` | https://github.com/wafflelapkin/takecell |
| `tao` | `0.35.3` | `Apache-2.0` | https://github.com/tauri-apps/tao |
| `tao-macros` | `0.1.3` | `MIT OR Apache-2.0` | https://github.com/tauri-apps/tao |
| `tar` | `0.4.46` | `MIT OR Apache-2.0` | https://github.com/composefs/tar-rs |
| `target-lexicon` | `0.12.16` | `Apache-2.0 WITH LLVM-exception` | https://github.com/bytecodealliance/target-lexicon |
| `target-lexicon` | `0.13.5` | `Apache-2.0 WITH LLVM-exception` | https://github.com/bytecodealliance/target-lexicon |
| `tauri` | `2.11.3` | `Apache-2.0 OR MIT` | https://github.com/tauri-apps/tauri |
| `tauri-build` | `2.7.6` | `Apache-2.0 OR MIT` | https://github.com/tauri-apps/tauri |
| `tauri-codegen` | `2.6.3` | `Apache-2.0 OR MIT` | https://github.com/tauri-apps/tauri |
| `tauri-macros` | `2.6.3` | `Apache-2.0 OR MIT` | https://github.com/tauri-apps/tauri |
| `tauri-plugin` | `2.6.3` | `Apache-2.0 OR MIT` | https://github.com/tauri-apps/tauri |
| `tauri-plugin-dialog` | `2.7.1` | `Apache-2.0 OR MIT` | https://github.com/tauri-apps/plugins-workspace |
| `tauri-plugin-fs` | `2.5.1` | `Apache-2.0 OR MIT` | https://github.com/tauri-apps/plugins-workspace |
| `tauri-plugin-opener` | `2.5.4` | `Apache-2.0 OR MIT` | https://github.com/tauri-apps/plugins-workspace |
| `tauri-plugin-process` | `2.3.1` | `Apache-2.0 OR MIT` | https://github.com/tauri-apps/plugins-workspace |
| `tauri-plugin-stronghold` | `2.3.1` | `Apache-2.0 OR MIT` | https://github.com/tauri-apps/plugins-workspace |
| `tauri-runtime` | `2.11.3` | `Apache-2.0 OR MIT` | https://github.com/tauri-apps/tauri |
| `tauri-runtime-wry` | `2.11.3` | `Apache-2.0 OR MIT` | https://github.com/tauri-apps/tauri |
| `tauri-utils` | `2.10.4` | `Apache-2.0 OR MIT` | https://github.com/tauri-apps/tauri |
| `tauri-winres` | `0.3.6` | `MIT` | https://github.com/tauri-apps/winres |
| `teloxide` | `0.17.0` | `MIT` | https://github.com/teloxide/teloxide |
| `teloxide-core` | `0.13.0` | `MIT` | https://github.com/teloxide/teloxide |
| `teloxide-macros` | `0.10.0` | `MIT` | https://github.com/teloxide/teloxide |
| `tempfile` | `3.27.0` | `MIT OR Apache-2.0` | https://github.com/Stebalien/tempfile |
| `tendril` | `0.5.0` | `MIT OR Apache-2.0` | https://github.com/servo/html5ever |
| `thiserror` | `1.0.69` | `MIT OR Apache-2.0` | https://github.com/dtolnay/thiserror |
| `thiserror` | `2.0.18` | `MIT OR Apache-2.0` | https://github.com/dtolnay/thiserror |
| `thiserror-impl` | `1.0.69` | `MIT OR Apache-2.0` | https://github.com/dtolnay/thiserror |
| `thiserror-impl` | `2.0.18` | `MIT OR Apache-2.0` | https://github.com/dtolnay/thiserror |
| `thread_local` | `1.1.9` | `MIT OR Apache-2.0` | https://github.com/Amanieu/thread_local-rs |
| `time` | `0.3.51` | `MIT OR Apache-2.0` | https://github.com/time-rs/time |
| `time-core` | `0.1.9` | `MIT OR Apache-2.0` | https://github.com/time-rs/time |
| `time-macros` | `0.2.30` | `MIT OR Apache-2.0` | https://github.com/time-rs/time |
| `tiny-keccak` | `2.0.2` | `CC0-1.0` | — |
| `tinystr` | `0.8.3` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `tinyvec` | `1.11.0` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/Lokathor/tinyvec |
| `tinyvec_macros` | `0.1.1` | `MIT OR Apache-2.0 OR Zlib` | https://github.com/Soveu/tinyvec_macros |
| `tokenizers` | `0.21.4` | `Apache-2.0` | https://github.com/huggingface/tokenizers |
| `tokio` | `1.52.3` | `MIT` | https://github.com/tokio-rs/tokio |
| `tokio-macros` | `2.7.0` | `MIT` | https://github.com/tokio-rs/tokio |
| `tokio-native-tls` | `0.3.1` | `MIT` | https://github.com/tokio-rs/tls |
| `tokio-rustls` | `0.26.5` | `MIT OR Apache-2.0` | https://github.com/rustls/tokio-rustls |
| `tokio-stream` | `0.1.18` | `MIT` | https://github.com/tokio-rs/tokio |
| `tokio-tungstenite` | `0.21.0` | `MIT` | https://github.com/snapview/tokio-tungstenite |
| `tokio-util` | `0.7.18` | `MIT` | https://github.com/tokio-rs/tokio |
| `toml` | `0.8.2` | `MIT OR Apache-2.0` | https://github.com/toml-rs/toml |
| `toml` | `1.1.2+spec-1.1.0` | `MIT OR Apache-2.0` | https://github.com/toml-rs/toml |
| `toml_datetime` | `0.6.3` | `MIT OR Apache-2.0` | https://github.com/toml-rs/toml |
| `toml_datetime` | `1.1.1+spec-1.1.0` | `MIT OR Apache-2.0` | https://github.com/toml-rs/toml |
| `toml_edit` | `0.19.15` | `MIT OR Apache-2.0` | https://github.com/toml-rs/toml |
| `toml_edit` | `0.20.2` | `MIT OR Apache-2.0` | https://github.com/toml-rs/toml |
| `toml_edit` | `0.25.12+spec-1.1.0` | `MIT OR Apache-2.0` | https://github.com/toml-rs/toml |
| `toml_parser` | `1.1.2+spec-1.1.0` | `MIT OR Apache-2.0` | https://github.com/toml-rs/toml |
| `toml_writer` | `1.1.1+spec-1.1.0` | `MIT OR Apache-2.0` | https://github.com/toml-rs/toml |
| `tower` | `0.5.3` | `MIT` | https://github.com/tower-rs/tower |
| `tower-http` | `0.6.11` | `MIT` | https://github.com/tower-rs/tower-http |
| `tower-layer` | `0.3.3` | `MIT` | https://github.com/tower-rs/tower |
| `tower-service` | `0.3.3` | `MIT` | https://github.com/tower-rs/tower |
| `tracing` | `0.1.44` | `MIT` | https://github.com/tokio-rs/tracing |
| `tracing-attributes` | `0.1.31` | `MIT` | https://github.com/tokio-rs/tracing |
| `tracing-core` | `0.1.36` | `MIT` | https://github.com/tokio-rs/tracing |
| `tracing-log` | `0.2.0` | `MIT` | https://github.com/tokio-rs/tracing |
| `tracing-subscriber` | `0.3.23` | `MIT` | https://github.com/tokio-rs/tracing |
| `transpose` | `0.2.3` | `MIT OR Apache-2.0` | https://github.com/ejmahler/transpose |
| `tray-icon` | `0.24.1` | `MIT OR Apache-2.0` | https://github.com/tauri-apps/tray-icon |
| `try-lock` | `0.2.5` | `MIT` | https://github.com/seanmonstar/try-lock |
| `tungstenite` | `0.21.0` | `MIT OR Apache-2.0` | https://github.com/snapview/tungstenite-rs |
| `typed-path` | `0.12.3` | `MIT OR Apache-2.0` | https://github.com/chipsenkbeil/typed-path |
| `typeid` | `1.0.3` | `MIT OR Apache-2.0` | https://github.com/dtolnay/typeid |
| `typenum` | `1.20.1` | `MIT OR Apache-2.0` | https://github.com/paholg/typenum |
| `ucd-trie` | `0.1.7` | `MIT OR Apache-2.0` | https://github.com/BurntSushi/ucd-generate |
| `uds_windows` | `1.2.1` | `MIT` | https://github.com/haraldh/rust_uds_windows |
| `unarray` | `0.1.4` | `MIT OR Apache-2.0` | https://github.com/cameron1024/unarray |
| `unicase` | `2.9.0` | `MIT OR Apache-2.0` | https://github.com/seanmonstar/unicase |
| `unicode-ident` | `1.0.24` | `(MIT OR Apache-2.0) AND Unicode-3.0` | https://github.com/dtolnay/unicode-ident |
| `unicode-normalization` | `0.1.25` | `MIT OR Apache-2.0` | https://github.com/unicode-rs/unicode-normalization |
| `unicode-normalization-alignments` | `0.1.12` | `MIT/Apache-2.0` | https://github.com/n1t0/unicode-normalization |
| `unicode-segmentation` | `1.13.3` | `MIT OR Apache-2.0` | https://github.com/unicode-rs/unicode-segmentation |
| `unicode-width` | `0.2.2` | `MIT OR Apache-2.0` | https://github.com/unicode-rs/unicode-width |
| `unicode-xid` | `0.2.6` | `MIT OR Apache-2.0` | https://github.com/unicode-rs/unicode-xid |
| `unicode_categories` | `0.1.1` | `MIT OR Apache-2.0` | https://github.com/swgillespie/unicode-categories |
| `universal-hash` | `0.5.1` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/traits |
| `untrusted` | `0.9.0` | `ISC` | https://github.com/briansmith/untrusted |
| `ureq` | `3.3.0` | `MIT OR Apache-2.0` | https://github.com/algesten/ureq |
| `ureq-proto` | `0.6.0` | `MIT OR Apache-2.0` | https://github.com/algesten/ureq-proto |
| `url` | `2.5.9` | `MIT OR Apache-2.0` | https://github.com/servo/rust-url |
| `urlpattern` | `0.6.0` | `MIT` | https://github.com/denoland/rust-urlpattern |
| `utf-8` | `0.7.6` | `MIT OR Apache-2.0` | https://github.com/SimonSapin/rust-utf8 |
| `utf8-zero` | `0.8.1` | `MIT OR Apache-2.0` | https://github.com/algesten/utf8-zero |
| `utf8_iter` | `1.0.4` | `Apache-2.0 OR MIT` | https://github.com/hsivonen/utf8_iter |
| `utf8parse` | `0.2.2` | `Apache-2.0 OR MIT` | https://github.com/alacritty/vte |
| `uuid` | `1.23.4` | `Apache-2.0 OR MIT` | https://github.com/uuid-rs/uuid |
| `valuable` | `0.1.1` | `MIT` | https://github.com/tokio-rs/valuable |
| `vcpkg` | `0.2.15` | `MIT/Apache-2.0` | https://github.com/mcgoo/vcpkg-rs |
| `version-compare` | `0.2.1` | `MIT` | https://gitlab.com/timvisee/version-compare |
| `version_check` | `0.9.5` | `MIT/Apache-2.0` | https://github.com/SergioBenitez/version_check |
| `vswhom` | `0.1.0` | `MIT` | https://github.com/nabijaczleweli/vswhom.rs |
| `vswhom-sys` | `0.1.3` | `MIT` | https://github.com/nabijaczleweli/vswhom-sys.rs |
| `walkdir` | `2.5.0` | `Unlicense/MIT` | https://github.com/BurntSushi/walkdir |
| `want` | `0.3.1` | `MIT` | https://github.com/seanmonstar/want |
| `wasi` | `0.11.1+wasi-snapshot-preview1` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | https://github.com/bytecodealliance/wasi |
| `wasip2` | `1.0.4+wasi-0.2.12` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | https://github.com/bytecodealliance/wasi-rs |
| `wasm-bindgen` | `0.2.126` | `MIT OR Apache-2.0` | https://github.com/wasm-bindgen/wasm-bindgen |
| `wasm-bindgen-futures` | `0.4.76` | `MIT OR Apache-2.0` | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/futures |
| `wasm-bindgen-macro` | `0.2.126` | `MIT OR Apache-2.0` | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/macro |
| `wasm-bindgen-macro-support` | `0.2.126` | `MIT OR Apache-2.0` | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/macro-support |
| `wasm-bindgen-shared` | `0.2.126` | `MIT OR Apache-2.0` | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/shared |
| `wasm-streams` | `0.4.2` | `MIT OR Apache-2.0` | https://github.com/MattiasBuelens/wasm-streams/ |
| `wasm-streams` | `0.5.0` | `MIT OR Apache-2.0` | https://github.com/MattiasBuelens/wasm-streams/ |
| `wayland-backend` | `0.3.15` | `MIT` | https://github.com/smithay/wayland-rs |
| `wayland-client` | `0.31.14` | `MIT` | https://github.com/smithay/wayland-rs |
| `wayland-protocols` | `0.32.13` | `MIT` | https://github.com/smithay/wayland-rs |
| `wayland-protocols-wlr` | `0.3.12` | `MIT` | https://github.com/smithay/wayland-rs |
| `wayland-scanner` | `0.31.11` | `MIT` | https://github.com/smithay/wayland-rs |
| `wayland-server` | `0.31.13` | `MIT` | https://github.com/smithay/wayland-rs |
| `wayland-sys` | `0.31.11` | `MIT` | https://github.com/smithay/wayland-rs |
| `web-sys` | `0.3.103` | `MIT OR Apache-2.0` | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/web-sys |
| `web-time` | `1.1.0` | `MIT OR Apache-2.0` | https://github.com/daxpedda/web-time |
| `web_atoms` | `0.2.5` | `MIT OR Apache-2.0` | https://github.com/servo/html5ever |
| `webkit2gtk` | `2.0.2` | `MIT` | https://github.com/tauri-apps/webkit2gtk-rs |
| `webkit2gtk-sys` | `2.0.2` | `MIT` | https://github.com/tauri-apps/webkit2gtk-rs |
| `webpki-root-certs` | `1.0.12` | `CDLA-Permissive-2.0` | https://github.com/rustls/webpki-roots |
| `webview2-com` | `0.38.2` | `MIT` | https://github.com/wravery/webview2-rs |
| `webview2-com-macros` | `0.8.1` | `MIT` | https://github.com/wravery/webview2-rs |
| `webview2-com-sys` | `0.38.2` | `MIT` | https://github.com/wravery/webview2-rs |
| `widestring` | `1.2.1` | `MIT OR Apache-2.0` | https://github.com/VoidStarKat/widestring-rs |
| `winapi` | `0.3.9` | `MIT/Apache-2.0` | https://github.com/retep998/winapi-rs |
| `winapi-i686-pc-windows-gnu` | `0.4.0` | `MIT/Apache-2.0` | https://github.com/retep998/winapi-rs |
| `winapi-util` | `0.1.11` | `Unlicense OR MIT` | https://github.com/BurntSushi/winapi-util |
| `winapi-x86_64-pc-windows-gnu` | `0.4.0` | `MIT/Apache-2.0` | https://github.com/retep998/winapi-rs |
| `window-vibrancy` | `0.6.0` | `Apache-2.0 OR MIT` | https://github.com/tauri-apps/tauri-plugin-vibrancy |
| `windows` | `0.36.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows` | `0.54.0` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows` | `0.61.3` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows` | `0.62.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-collections` | `0.2.0` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-collections` | `0.3.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-core` | `0.54.0` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-core` | `0.61.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-core` | `0.62.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-future` | `0.2.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-future` | `0.3.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-implement` | `0.60.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-interface` | `0.59.3` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-link` | `0.1.3` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-link` | `0.2.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-numerics` | `0.2.0` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-numerics` | `0.3.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-registry` | `0.6.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-result` | `0.1.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-result` | `0.3.4` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-result` | `0.4.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-strings` | `0.4.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-strings` | `0.5.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-sys` | `0.45.0` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-sys` | `0.52.0` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-sys` | `0.59.0` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-sys` | `0.60.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-sys` | `0.61.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-targets` | `0.42.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-targets` | `0.52.6` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-targets` | `0.53.5` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-threading` | `0.1.0` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-threading` | `0.2.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-version` | `0.1.7` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_aarch64_gnullvm` | `0.42.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_aarch64_gnullvm` | `0.52.6` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_aarch64_gnullvm` | `0.53.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_aarch64_msvc` | `0.36.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_aarch64_msvc` | `0.42.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_aarch64_msvc` | `0.52.6` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_aarch64_msvc` | `0.53.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_i686_gnu` | `0.36.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_i686_gnu` | `0.42.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_i686_gnu` | `0.52.6` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_i686_gnu` | `0.53.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_i686_gnullvm` | `0.52.6` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_i686_gnullvm` | `0.53.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_i686_msvc` | `0.36.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_i686_msvc` | `0.42.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_i686_msvc` | `0.52.6` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_i686_msvc` | `0.53.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_x86_64_gnu` | `0.36.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_x86_64_gnu` | `0.42.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_x86_64_gnu` | `0.52.6` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_x86_64_gnu` | `0.53.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_x86_64_gnullvm` | `0.42.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_x86_64_gnullvm` | `0.52.6` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_x86_64_gnullvm` | `0.53.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_x86_64_msvc` | `0.36.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_x86_64_msvc` | `0.42.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_x86_64_msvc` | `0.52.6` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_x86_64_msvc` | `0.53.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `winnow` | `0.5.40` | `MIT` | https://github.com/winnow-rs/winnow |
| `winnow` | `1.0.3` | `MIT` | https://github.com/winnow-rs/winnow |
| `winreg` | `0.55.0` | `MIT` | https://github.com/gentoo90/winreg-rs |
| `wit-bindgen` | `0.57.1` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | https://github.com/bytecodealliance/wit-bindgen |
| `wrapcenum-derive` | `0.4.1` | `MIT/Apache-2.0` | https://github.com/Cldfire/wrapcenum-derive |
| `writeable` | `0.6.3` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `wry` | `0.55.1` | `Apache-2.0 OR MIT` | https://github.com/tauri-apps/wry |
| `x11` | `2.21.0` | `MIT` | https://github.com/AltF02/x11-rs.git |
| `x11-dl` | `2.21.0` | `MIT` | https://github.com/AltF02/x11-rs.git |
| `x25519-dalek` | `2.0.1` | `BSD-3-Clause` | https://github.com/dalek-cryptography/curve25519-dalek/tree/main/x25519-dalek |
| `x509-parser` | `0.18.1` | `MIT OR Apache-2.0` | https://github.com/rusticata/x509-parser.git |
| `xattr` | `1.6.1` | `MIT OR Apache-2.0` | https://github.com/Stebalien/xattr |
| `xcap` | `0.9.6` | `Apache-2.0` | https://github.com/nashaofu/xcap.git |
| `xcb` | `1.7.0` | `MIT` | https://github.com/rust-x-bindings/rust-xcb |
| `xml-rs` | `0.8.28` | `MIT` | https://github.com/kornelski/xml-rs |
| `yasna` | `0.6.0` | `MIT OR Apache-2.0` | https://github.com/qnighy/yasna.rs |
| `yoke` | `0.8.3` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `yoke-derive` | `0.8.2` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `zbus` | `5.16.0` | `MIT` | https://github.com/z-galaxy/zbus/ |
| `zbus_macros` | `5.16.0` | `MIT` | https://github.com/z-galaxy/zbus/ |
| `zbus_names` | `4.3.2` | `MIT` | https://github.com/z-galaxy/zbus/ |
| `zerocopy` | `0.8.52` | `BSD-2-Clause OR Apache-2.0 OR MIT` | https://github.com/google/zerocopy |
| `zerocopy-derive` | `0.8.52` | `BSD-2-Clause OR Apache-2.0 OR MIT` | https://github.com/google/zerocopy |
| `zerofrom` | `0.1.8` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `zerofrom-derive` | `0.1.7` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `zeroize` | `1.9.0` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/utils |
| `zeroize_derive` | `1.5.0` | `Apache-2.0 OR MIT` | https://github.com/RustCrypto/utils |
| `zerotrie` | `0.2.4` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `zerovec` | `0.11.6` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `zerovec-derive` | `0.11.3` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `zip` | `0.5.13` | `MIT` | https://github.com/zip-rs/zip.git |
| `zip` | `8.6.0` | `MIT` | https://github.com/zip-rs/zip2 |
| `zlib-rs` | `0.6.4` | `Zlib` | https://github.com/trifectatechfoundation/zlib-rs |
| `zmij` | `1.0.21` | `MIT` | https://github.com/dtolnay/zmij |
| `zopfli` | `0.8.3` | `Apache-2.0` | https://github.com/zopfli-rs/zopfli |
| `zvariant` | `5.12.0` | `MIT` | https://github.com/z-galaxy/zbus/ |
| `zvariant_derive` | `5.12.0` | `MIT` | https://github.com/z-galaxy/zbus/ |
| `zvariant_utils` | `3.4.0` | `MIT` | https://github.com/z-galaxy/zbus/ |

</details>

---

## 4. Gói JavaScript / npm runtime (`361` gói không phải `dev` từ `package-lock.json`)

- **Tổng số gói npm không gắn `dev: true` trong `package-lock.json`:** `361` (gồm `360` gói trong `node_modules/` gốc cho `liva-ui`/`liva-desktop` và `1` gói `@capacitor/core` thuộc `mobile_client/` không nằm trong bộ cài Windows; **`0` gói thiếu giấy phép**).
- **Lưu ý giấy phép khác MIT/Apache/BSD/ISC:**
  - `argparse 2.0.1` — `Python-2.0`
  - `lightningcss 1.32.0` — `MPL-2.0`
  - `lightningcss-android-arm64 1.32.0` — `MPL-2.0`
  - `lightningcss-darwin-arm64 1.32.0` — `MPL-2.0`
  - `lightningcss-darwin-x64 1.32.0` — `MPL-2.0`
  - `lightningcss-freebsd-x64 1.32.0` — `MPL-2.0`
  - `lightningcss-linux-arm-gnueabihf 1.32.0` — `MPL-2.0`
  - `lightningcss-linux-arm64-gnu 1.32.0` — `MPL-2.0`
  - `lightningcss-linux-arm64-musl 1.32.0` — `MPL-2.0`
  - `lightningcss-linux-x64-gnu 1.32.0` — `MPL-2.0`
  - `lightningcss-linux-x64-musl 1.32.0` — `MPL-2.0`
  - `lightningcss-win32-arm64-msvc 1.32.0` — `MPL-2.0`
  - `lightningcss-win32-x64-msvc 1.32.0` — `MPL-2.0`
  - `mdn-data 2.27.1` — `CC0-1.0`

### 4.1 Phụ thuộc trực tiếp của `liva-ui` và `liva-desktop`

| Workspace | Gói | Phiên bản (`package-lock.json`) | Giấy phép |
|---|---|---|---|
| `liva-ui` | `@mediapipe/tasks-vision` | `0.10.34` | `Apache-2.0` |
| `liva-ui` | `@pixiv/three-vrm` | `3.5.2` | `MIT` |
| `liva-ui` | `@pixiv/three-vrm-animation` | `3.5.2` | `MIT` |
| `liva-ui` | `@tauri-apps/api` | `2.11.0` | `Apache-2.0 OR MIT` |
| `liva-ui` | `@tauri-apps/plugin-dialog` | `2.7.1` | `MIT OR Apache-2.0` |
| `liva-ui` | `@tauri-apps/plugin-process` | `2.3.1` | `MIT OR Apache-2.0` |
| `liva-ui` | `msgpackr` | `2.0.2` | `MIT` |
| `liva-ui` | `pixi-live2d-display` | `0.4.0` | `MIT` |
| `liva-ui` | `pixi.js` | `6.5.10` | `MIT` |
| `liva-ui` | `three` | `0.184.0` | `MIT` |
| `liva-ui` | `unocss` | `66.6.8` | `MIT` |
| `liva-ui` | `vue` | `3.5.43` | `MIT` |
| `liva-desktop` | `@tauri-apps/api` | `2.11.0` | `Apache-2.0 OR MIT` |
| `liva-desktop` | `@tauri-apps/plugin-opener` | `2.5.4` | `MIT OR Apache-2.0` |
| `liva-desktop` | `@tauri-apps/plugin-stronghold` | `2.3.1` | `MIT OR Apache-2.0` |

### 4.2 Phân bố giấy phép gói npm runtime

| Giấy phép (`package-lock.json`) | Số gói |
|---|---:|
| `MIT` | 323 |
| `MPL-2.0` | 12 |
| `ISC` | 10 |
| `MIT OR Apache-2.0` | 4 |
| `Apache-2.0` | 3 |
| `BSD-3-Clause` | 3 |
| `BSD-2-Clause` | 2 |
| `Apache-2.0 OR MIT` | 1 |
| `Python-2.0` | 1 |
| `CC0-1.0` | 1 |
| `0BSD` | 1 |

### 4.3 Danh sách đầy đủ gói npm runtime

<details>
<summary>Xem toàn bộ 361 gói npm (không gắn <code>dev: true</code>) từ <code>package-lock.json</code></summary>

| Gói | Phiên bản | Giấy phép |
|---|---|---|
| `@capacitor/core` | `8.5.3` | `MIT` |
| `@antfu/install-pkg` | `1.1.0` | `MIT` |
| `@babel/helper-string-parser` | `7.29.7` | `MIT` |
| `@babel/helper-validator-identifier` | `7.29.7` | `MIT` |
| `@babel/parser` | `7.29.9` | `MIT` |
| `@babel/types` | `7.29.8` | `MIT` |
| `@emnapi/core` | `1.11.1` | `MIT` |
| `@emnapi/runtime` | `1.11.1` | `MIT` |
| `@emnapi/wasi-threads` | `1.2.2` | `MIT` |
| `@esbuild/aix-ppc64` | `0.28.1` | `MIT` |
| `@esbuild/android-arm` | `0.28.1` | `MIT` |
| `@esbuild/android-arm64` | `0.28.1` | `MIT` |
| `@esbuild/android-x64` | `0.28.1` | `MIT` |
| `@esbuild/darwin-arm64` | `0.28.1` | `MIT` |
| `@esbuild/darwin-x64` | `0.28.1` | `MIT` |
| `@esbuild/freebsd-arm64` | `0.28.1` | `MIT` |
| `@esbuild/freebsd-x64` | `0.28.1` | `MIT` |
| `@esbuild/linux-arm` | `0.28.1` | `MIT` |
| `@esbuild/linux-arm64` | `0.28.1` | `MIT` |
| `@esbuild/linux-ia32` | `0.28.1` | `MIT` |
| `@esbuild/linux-loong64` | `0.28.1` | `MIT` |
| `@esbuild/linux-mips64el` | `0.28.1` | `MIT` |
| `@esbuild/linux-ppc64` | `0.28.1` | `MIT` |
| `@esbuild/linux-riscv64` | `0.28.1` | `MIT` |
| `@esbuild/linux-s390x` | `0.28.1` | `MIT` |
| `@esbuild/linux-x64` | `0.28.1` | `MIT` |
| `@esbuild/netbsd-arm64` | `0.28.1` | `MIT` |
| `@esbuild/netbsd-x64` | `0.28.1` | `MIT` |
| `@esbuild/openbsd-arm64` | `0.28.1` | `MIT` |
| `@esbuild/openbsd-x64` | `0.28.1` | `MIT` |
| `@esbuild/openharmony-arm64` | `0.28.1` | `MIT` |
| `@esbuild/sunos-x64` | `0.28.1` | `MIT` |
| `@esbuild/win32-arm64` | `0.28.1` | `MIT` |
| `@esbuild/win32-ia32` | `0.28.1` | `MIT` |
| `@esbuild/win32-x64` | `0.28.1` | `MIT` |
| `@hono/node-server` | `2.0.11` | `MIT` |
| `@iconify/types` | `2.0.0` | `MIT` |
| `@iconify/utils` | `3.1.0` | `MIT` |
| `@jridgewell/gen-mapping` | `0.3.13` | `MIT` |
| `@jridgewell/remapping` | `2.3.5` | `MIT` |
| `@jridgewell/resolve-uri` | `3.1.2` | `MIT` |
| `@jridgewell/sourcemap-codec` | `1.5.5` | `MIT` |
| `@jridgewell/trace-mapping` | `0.3.31` | `MIT` |
| `@mediapipe/tasks-vision` | `0.10.34` | `Apache-2.0` |
| `@modelcontextprotocol/sdk` | `1.32.1` | `MIT` |
| `@msgpackr-extract/msgpackr-extract-darwin-arm64` | `3.0.4` | `MIT` |
| `@msgpackr-extract/msgpackr-extract-darwin-x64` | `3.0.4` | `MIT` |
| `@msgpackr-extract/msgpackr-extract-linux-arm` | `3.0.4` | `MIT` |
| `@msgpackr-extract/msgpackr-extract-linux-arm64` | `3.0.4` | `MIT` |
| `@msgpackr-extract/msgpackr-extract-linux-x64` | `3.0.4` | `MIT` |
| `@msgpackr-extract/msgpackr-extract-win32-x64` | `3.0.4` | `MIT` |
| `@napi-rs/wasm-runtime` | `1.1.6` | `MIT` |
| `@oxc-parser/binding-android-arm-eabi` | `0.124.0` | `MIT` |
| `@oxc-parser/binding-android-arm64` | `0.124.0` | `MIT` |
| `@oxc-parser/binding-darwin-arm64` | `0.124.0` | `MIT` |
| `@oxc-parser/binding-darwin-x64` | `0.124.0` | `MIT` |
| `@oxc-parser/binding-freebsd-x64` | `0.124.0` | `MIT` |
| `@oxc-parser/binding-linux-arm-gnueabihf` | `0.124.0` | `MIT` |
| `@oxc-parser/binding-linux-arm-musleabihf` | `0.124.0` | `MIT` |
| `@oxc-parser/binding-linux-arm64-gnu` | `0.124.0` | `MIT` |
| `@oxc-parser/binding-linux-arm64-musl` | `0.124.0` | `MIT` |
| `@oxc-parser/binding-linux-ppc64-gnu` | `0.124.0` | `MIT` |
| `@oxc-parser/binding-linux-riscv64-gnu` | `0.124.0` | `MIT` |
| `@oxc-parser/binding-linux-riscv64-musl` | `0.124.0` | `MIT` |
| `@oxc-parser/binding-linux-s390x-gnu` | `0.124.0` | `MIT` |
| `@oxc-parser/binding-linux-x64-gnu` | `0.124.0` | `MIT` |
| `@oxc-parser/binding-linux-x64-musl` | `0.124.0` | `MIT` |
| `@oxc-parser/binding-openharmony-arm64` | `0.124.0` | `MIT` |
| `@oxc-parser/binding-wasm32-wasi` | `0.124.0` | `MIT` |
| `@oxc-parser/binding-win32-arm64-msvc` | `0.124.0` | `MIT` |
| `@oxc-parser/binding-win32-ia32-msvc` | `0.124.0` | `MIT` |
| `@oxc-parser/binding-win32-x64-msvc` | `0.124.0` | `MIT` |
| `@oxc-project/types` | `0.124.0` | `MIT` |
| `@pixi/accessibility` | `6.5.10` | `MIT` |
| `@pixi/app` | `6.5.10` | `MIT` |
| `@pixi/compressed-textures` | `6.5.10` | `MIT` |
| `@pixi/constants` | `6.5.10` | `MIT` |
| `@pixi/core` | `6.5.10` | `MIT` |
| `@pixi/display` | `6.5.10` | `MIT` |
| `@pixi/extensions` | `6.5.10` | `MIT` |
| `@pixi/extract` | `6.5.10` | `MIT` |
| `@pixi/filter-alpha` | `6.5.10` | `MIT` |
| `@pixi/filter-blur` | `6.5.10` | `MIT` |
| `@pixi/filter-color-matrix` | `6.5.10` | `MIT` |
| `@pixi/filter-displacement` | `6.5.10` | `MIT` |
| `@pixi/filter-fxaa` | `6.5.10` | `MIT` |
| `@pixi/filter-noise` | `6.5.10` | `MIT` |
| `@pixi/graphics` | `6.5.10` | `MIT` |
| `@pixi/interaction` | `6.5.10` | `MIT` |
| `@pixi/loaders` | `6.5.10` | `MIT` |
| `@pixi/math` | `6.5.10` | `MIT` |
| `@pixi/mesh` | `6.5.10` | `MIT` |
| `@pixi/mesh-extras` | `6.5.10` | `MIT` |
| `@pixi/mixin-cache-as-bitmap` | `6.5.10` | `MIT` |
| `@pixi/mixin-get-child-by-name` | `6.5.10` | `MIT` |
| `@pixi/mixin-get-global-position` | `6.5.10` | `MIT` |
| `@pixi/particle-container` | `6.5.10` | `MIT` |
| `@pixi/polyfill` | `6.5.10` | `MIT` |
| `@pixi/prepare` | `6.5.10` | `MIT` |
| `@pixi/runner` | `6.5.10` | `MIT` |
| `@pixi/settings` | `6.5.10` | `MIT` |
| `@pixi/sprite` | `6.5.10` | `MIT` |
| `@pixi/sprite-animated` | `6.5.10` | `MIT` |
| `@pixi/sprite-tiling` | `6.5.10` | `MIT` |
| `@pixi/spritesheet` | `6.5.10` | `MIT` |
| `@pixi/text` | `6.5.10` | `MIT` |
| `@pixi/text-bitmap` | `6.5.10` | `MIT` |
| `@pixi/ticker` | `6.5.10` | `MIT` |
| `@pixi/utils` | `6.5.10` | `MIT` |
| `eventemitter3` | `3.1.2` | `MIT` |
| `@pixiv/three-vrm` | `3.5.2` | `MIT` |
| `@pixiv/three-vrm-animation` | `3.5.2` | `MIT` |
| `@pixiv/three-vrm-core` | `3.5.2` | `MIT` |
| `@pixiv/three-vrm-materials-hdr-emissive-multiplier` | `3.5.2` | `MIT` |
| `@pixiv/three-vrm-materials-mtoon` | `3.5.2` | `MIT` |
| `@pixiv/three-vrm-materials-v0compat` | `3.5.2` | `MIT` |
| `@pixiv/three-vrm-node-constraint` | `3.5.2` | `MIT` |
| `@pixiv/three-vrm-springbone` | `3.5.2` | `MIT` |
| `@pixiv/types-vrm-0.0` | `3.5.2` | `MIT` |
| `@pixiv/types-vrmc-materials-hdr-emissive-multiplier-1.0` | `3.5.2` | `MIT` |
| `@pixiv/types-vrmc-materials-mtoon-1.0` | `3.5.2` | `MIT` |
| `@pixiv/types-vrmc-node-constraint-1.0` | `3.5.2` | `MIT` |
| `@pixiv/types-vrmc-springbone-1.0` | `3.5.2` | `MIT` |
| `@pixiv/types-vrmc-springbone-extended-collider-1.0` | `3.5.2` | `MIT` |
| `@pixiv/types-vrmc-vrm-1.0` | `3.5.2` | `MIT` |
| `@pixiv/types-vrmc-vrm-animation-1.0` | `3.5.2` | `MIT` |
| `@polka/url` | `1.0.0-next.29` | `MIT` |
| `@quansync/fs` | `1.0.0` | `MIT` |
| `@rolldown/binding-android-arm64` | `1.1.8` | `MIT` |
| `@rolldown/binding-darwin-arm64` | `1.1.8` | `MIT` |
| `@rolldown/binding-darwin-x64` | `1.1.8` | `MIT` |
| `@rolldown/binding-freebsd-x64` | `1.1.8` | `MIT` |
| `@rolldown/binding-linux-arm-gnueabihf` | `1.1.8` | `MIT` |
| `@rolldown/binding-linux-arm64-gnu` | `1.1.8` | `MIT` |
| `@rolldown/binding-linux-arm64-musl` | `1.1.8` | `MIT` |
| `@rolldown/binding-linux-ppc64-gnu` | `1.1.8` | `MIT` |
| `@rolldown/binding-linux-s390x-gnu` | `1.1.8` | `MIT` |
| `@rolldown/binding-linux-x64-gnu` | `1.1.8` | `MIT` |
| `@rolldown/binding-linux-x64-musl` | `1.1.8` | `MIT` |
| `@rolldown/binding-openharmony-arm64` | `1.1.8` | `MIT` |
| `@rolldown/binding-wasm32-wasi` | `1.1.8` | `MIT` |
| `@rolldown/binding-win32-arm64-msvc` | `1.1.8` | `MIT` |
| `@rolldown/binding-win32-x64-msvc` | `1.1.8` | `MIT` |
| `@tauri-apps/api` | `2.11.0` | `Apache-2.0 OR MIT` |
| `@tauri-apps/plugin-dialog` | `2.7.1` | `MIT OR Apache-2.0` |
| `@tauri-apps/plugin-opener` | `2.5.4` | `MIT OR Apache-2.0` |
| `@tauri-apps/plugin-process` | `2.3.1` | `MIT OR Apache-2.0` |
| `@tauri-apps/plugin-stronghold` | `2.3.1` | `MIT OR Apache-2.0` |
| `@tybys/wasm-util` | `0.10.3` | `MIT` |
| `@types/earcut` | `2.1.4` | `MIT` |
| `@types/estree` | `1.0.8` | `MIT` |
| `@types/node` | `24.12.2` | `MIT` |
| `@types/offscreencanvas` | `2019.7.3` | `MIT` |
| `@unocss/cli` | `66.6.8` | `MIT` |
| `@unocss/config` | `66.6.8` | `MIT` |
| `@unocss/core` | `66.6.8` | `MIT` |
| `@unocss/extractor-arbitrary-variants` | `66.6.8` | `MIT` |
| `@unocss/inspector` | `66.6.8` | `MIT` |
| `@unocss/preset-attributify` | `66.6.8` | `MIT` |
| `@unocss/preset-icons` | `66.6.8` | `MIT` |
| `@unocss/preset-mini` | `66.6.8` | `MIT` |
| `@unocss/preset-tagify` | `66.6.8` | `MIT` |
| `@unocss/preset-typography` | `66.6.8` | `MIT` |
| `@unocss/preset-uno` | `66.6.8` | `MIT` |
| `@unocss/preset-web-fonts` | `66.6.8` | `MIT` |
| `@unocss/preset-wind` | `66.6.8` | `MIT` |
| `@unocss/preset-wind3` | `66.6.8` | `MIT` |
| `@unocss/preset-wind4` | `66.6.8` | `MIT` |
| `@unocss/rule-utils` | `66.6.8` | `MIT` |
| `@unocss/transformer-attributify-jsx` | `66.6.8` | `MIT` |
| `@unocss/transformer-compile-class` | `66.6.8` | `MIT` |
| `@unocss/transformer-directives` | `66.6.8` | `MIT` |
| `@unocss/transformer-variant-group` | `66.6.8` | `MIT` |
| `@unocss/vite` | `66.6.8` | `MIT` |
| `@vue/compiler-core` | `3.5.43` | `MIT` |
| `@vue/compiler-dom` | `3.5.43` | `MIT` |
| `@vue/compiler-sfc` | `3.5.43` | `MIT` |
| `@vue/compiler-ssr` | `3.5.43` | `MIT` |
| `@vue/reactivity` | `3.5.43` | `MIT` |
| `@vue/runtime-core` | `3.5.43` | `MIT` |
| `@vue/runtime-dom` | `3.5.43` | `MIT` |
| `@vue/server-renderer` | `3.5.43` | `MIT` |
| `@vue/shared` | `3.5.43` | `MIT` |
| `accepts` | `2.0.0` | `MIT` |
| `acorn` | `8.16.0` | `MIT` |
| `ajv` | `8.20.0` | `MIT` |
| `ajv-formats` | `3.0.1` | `MIT` |
| `argparse` | `2.0.1` | `Python-2.0` |
| `body-parser` | `2.4.0` | `MIT` |
| `content-type` | `2.1.0` | `MIT` |
| `bytes` | `3.1.2` | `MIT` |
| `cac` | `7.0.0` | `MIT` |
| `call-bind-apply-helpers` | `1.0.2` | `MIT` |
| `call-bound` | `1.0.4` | `MIT` |
| `chokidar` | `5.0.0` | `MIT` |
| `colorette` | `2.0.20` | `MIT` |
| `confbox` | `0.1.8` | `MIT` |
| `consola` | `3.4.2` | `MIT` |
| `content-disposition` | `1.1.0` | `MIT` |
| `content-type` | `1.0.5` | `MIT` |
| `cookie` | `0.7.2` | `MIT` |
| `cookie-signature` | `1.2.2` | `MIT` |
| `cors` | `2.8.6` | `MIT` |
| `cross-spawn` | `7.1.2` | `MIT` |
| `css-tree` | `3.2.1` | `MIT` |
| `csstype` | `3.2.3` | `MIT` |
| `debug` | `4.4.3` | `MIT` |
| `defu` | `6.1.7` | `MIT` |
| `depd` | `2.0.0` | `MIT` |
| `destr` | `2.0.5` | `MIT` |
| `detect-libc` | `2.1.2` | `Apache-2.0` |
| `dunder-proto` | `1.0.1` | `MIT` |
| `duplexer` | `0.1.2` | `MIT` |
| `earcut` | `2.2.4` | `ISC` |
| `ee-first` | `1.1.1` | `MIT` |
| `encodeurl` | `2.0.0` | `MIT` |
| `entities` | `7.0.1` | `BSD-2-Clause` |
| `es-define-property` | `1.0.1` | `MIT` |
| `es-errors` | `1.3.0` | `MIT` |
| `es-object-atoms` | `1.1.2` | `MIT` |
| `esbuild` | `0.28.1` | `MIT` |
| `escape-html` | `1.0.3` | `MIT` |
| `estree-walker` | `2.0.2` | `MIT` |
| `etag` | `1.8.1` | `MIT` |
| `eventsource` | `3.0.7` | `MIT` |
| `eventsource-parser` | `3.0.8` | `MIT` |
| `express` | `5.2.1` | `MIT` |
| `express-rate-limit` | `8.6.0` | `MIT` |
| `fast-deep-equal` | `3.1.3` | `MIT` |
| `fast-uri` | `3.1.9` | `BSD-3-Clause` |
| `fdir` | `6.5.0` | `MIT` |
| `finalhandler` | `2.1.1` | `MIT` |
| `forwarded` | `0.2.0` | `MIT` |
| `fresh` | `2.0.0` | `MIT` |
| `fsevents` | `2.3.3` | `MIT` |
| `function-bind` | `1.1.2` | `MIT` |
| `get-intrinsic` | `1.3.0` | `MIT` |
| `get-proto` | `1.0.1` | `MIT` |
| `gopd` | `1.2.0` | `MIT` |
| `gzip-size` | `6.0.0` | `MIT` |
| `has-symbols` | `1.1.0` | `MIT` |
| `hasown` | `2.0.4` | `MIT` |
| `hono` | `4.13.0` | `MIT` |
| `http-errors` | `2.0.1` | `MIT` |
| `iconv-lite` | `0.7.3` | `MIT` |
| `inherits` | `2.0.4` | `ISC` |
| `ip-address` | `10.7.7` | `MIT` |
| `ipaddr.js` | `1.9.1` | `MIT` |
| `is-promise` | `4.0.0` | `MIT` |
| `isexe` | `2.0.0` | `ISC` |
| `jiti` | `2.6.1` | `MIT` |
| `jose` | `6.2.2` | `MIT` |
| `js-yaml` | `4.3.2` | `MIT` |
| `json-schema-traverse` | `1.0.0` | `MIT` |
| `json-schema-typed` | `8.0.2` | `BSD-2-Clause` |
| `lightningcss` | `1.32.0` | `MPL-2.0` |
| `lightningcss-android-arm64` | `1.32.0` | `MPL-2.0` |
| `lightningcss-darwin-arm64` | `1.32.0` | `MPL-2.0` |
| `lightningcss-darwin-x64` | `1.32.0` | `MPL-2.0` |
| `lightningcss-freebsd-x64` | `1.32.0` | `MPL-2.0` |
| `lightningcss-linux-arm-gnueabihf` | `1.32.0` | `MPL-2.0` |
| `lightningcss-linux-arm64-gnu` | `1.32.0` | `MPL-2.0` |
| `lightningcss-linux-arm64-musl` | `1.32.0` | `MPL-2.0` |
| `lightningcss-linux-x64-gnu` | `1.32.0` | `MPL-2.0` |
| `lightningcss-linux-x64-musl` | `1.32.0` | `MPL-2.0` |
| `lightningcss-win32-arm64-msvc` | `1.32.0` | `MPL-2.0` |
| `lightningcss-win32-x64-msvc` | `1.32.0` | `MPL-2.0` |
| `magic-regexp` | `0.10.0` | `MIT` |
| `estree-walker` | `3.0.3` | `MIT` |
| `magic-string` | `0.30.21` | `MIT` |
| `math-intrinsics` | `1.1.0` | `MIT` |
| `mdn-data` | `2.27.1` | `CC0-1.0` |
| `media-typer` | `1.1.0` | `MIT` |
| `merge-descriptors` | `2.0.0` | `MIT` |
| `mime-db` | `1.54.0` | `MIT` |
| `mime-types` | `3.0.2` | `MIT` |
| `mlly` | `1.8.2` | `MIT` |
| `mrmime` | `2.0.1` | `MIT` |
| `ms` | `2.1.3` | `MIT` |
| `msgpackr` | `2.0.2` | `MIT` |
| `msgpackr-extract` | `3.0.4` | `MIT` |
| `nanoid` | `3.3.18` | `MIT` |
| `negotiator` | `1.0.0` | `MIT` |
| `node-fetch-native` | `1.6.7` | `MIT` |
| `node-gyp-build-optional-packages` | `5.2.2` | `MIT` |
| `object-assign` | `4.1.1` | `MIT` |
| `object-inspect` | `1.13.4` | `MIT` |
| `ofetch` | `1.5.1` | `MIT` |
| `on-finished` | `2.4.1` | `MIT` |
| `once` | `1.4.0` | `ISC` |
| `oxc-parser` | `0.124.0` | `MIT` |
| `oxc-walker` | `0.7.0` | `MIT` |
| `package-manager-detector` | `1.6.0` | `MIT` |
| `parseurl` | `1.3.3` | `MIT` |
| `path-key` | `3.1.1` | `MIT` |
| `path-to-regexp` | `8.4.2` | `MIT` |
| `pathe` | `2.0.3` | `MIT` |
| `perfect-debounce` | `2.1.0` | `MIT` |
| `picocolors` | `1.1.1` | `ISC` |
| `picomatch` | `4.0.5` | `MIT` |
| `pixi-live2d-display` | `0.4.0` | `MIT` |
| `pixi.js` | `6.5.10` | `MIT` |
| `pkce-challenge` | `5.0.1` | `MIT` |
| `pkg-types` | `1.3.1` | `MIT` |
| `postcss` | `8.5.29` | `MIT` |
| `promise-polyfill` | `8.3.0` | `MIT` |
| `proxy-addr` | `2.0.8` | `MIT` |
| `punycode` | `1.4.1` | `MIT` |
| `qs` | `6.17.1` | `BSD-3-Clause` |
| `quansync` | `1.0.0` | `MIT` |
| `range-parser` | `1.2.1` | `MIT` |
| `raw-body` | `3.0.2` | `MIT` |
| `readdirp` | `5.0.0` | `MIT` |
| `regexp-tree` | `0.1.27` | `MIT` |
| `require-from-string` | `2.0.2` | `MIT` |
| `rolldown` | `1.1.8` | `MIT` |
| `@oxc-project/types` | `0.139.0` | `MIT` |
| `@rolldown/pluginutils` | `1.1.1` | `MIT` |
| `router` | `2.2.0` | `MIT` |
| `safer-buffer` | `2.1.2` | `MIT` |
| `send` | `1.2.1` | `MIT` |
| `serve-static` | `2.2.1` | `MIT` |
| `setprototypeof` | `1.2.0` | `ISC` |
| `shebang-command` | `2.0.0` | `MIT` |
| `shebang-regex` | `3.0.0` | `MIT` |
| `side-channel` | `1.1.1` | `MIT` |
| `side-channel-list` | `1.0.1` | `MIT` |
| `side-channel-map` | `1.0.1` | `MIT` |
| `side-channel-weakmap` | `1.0.2` | `MIT` |
| `sirv` | `3.0.2` | `MIT` |
| `source-map-js` | `1.2.2` | `BSD-3-Clause` |
| `statuses` | `2.0.2` | `MIT` |
| `three` | `0.184.0` | `MIT` |
| `tinyexec` | `1.1.1` | `MIT` |
| `tinyglobby` | `0.2.17` | `MIT` |
| `toidentifier` | `1.0.1` | `MIT` |
| `totalist` | `3.0.1` | `MIT` |
| `tslib` | `2.8.1` | `0BSD` |
| `tsx` | `4.22.3` | `MIT` |
| `type-is` | `2.1.0` | `MIT` |
| `content-type` | `2.0.0` | `MIT` |
| `type-level-regexp` | `0.1.17` | `MIT` |
| `typescript` | `6.0.3` | `Apache-2.0` |
| `ufo` | `1.6.3` | `MIT` |
| `unconfig` | `7.5.0` | `MIT` |
| `unconfig-core` | `7.5.0` | `MIT` |
| `undici-types` | `7.16.0` | `MIT` |
| `unocss` | `66.6.8` | `MIT` |
| `unpipe` | `1.0.0` | `MIT` |
| `unplugin` | `2.3.11` | `MIT` |
| `unplugin-utils` | `0.3.1` | `MIT` |
| `url` | `0.11.4` | `MIT` |
| `vary` | `1.1.2` | `MIT` |
| `vite` | `8.1.7` | `MIT` |
| `vue` | `3.5.43` | `MIT` |
| `webpack-virtual-modules` | `0.6.2` | `MIT` |
| `which` | `2.0.2` | `ISC` |
| `wrappy` | `1.0.2` | `ISC` |
| `yaml` | `2.9.0` | `ISC` |
| `zod` | `4.6.7` | `MIT` |
| `zod-to-json-schema` | `3.25.2` | `ISC` |

</details>

---

## 5. Đề xuất hoàn thiện trước Beta công khai (không tự cài công cụ trong K42)

1. **Đóng các mục `chưa rõ` ở Mục 1 và Mục 2:** ưu tiên P4 (điều khoản phân phối 4 DLL VC++ từ runner GitHub Actions), nguyên văn EULA CUDA Toolkit 12.x Attachment A, điều khoản phân phối WebView2 offline installer, rủi ro thương mại của `en_US-lessac-medium.onnx`, sự khác biệt giấy phép Nemotron (`OpenMDW-1.1` vs `MIT`), và bản sao tệp `LICENSE` gốc của `sqlite-vec`, `ONNX Runtime`, `libsodium`.
2. **Tự động hoá sinh nguyên văn `LICENSE`:** hiện máy chỉ có sẵn `cargo metadata` và `cargo-deny` (chưa cài `cargo-about`, `cargo-license`, `license-checker`). Khi chuẩn bị phát hành Beta rộng, đề xuất chủ dự án duyệt cài `cargo-about` trong CI để xuất nguyên văn toàn bộ thông báo bản quyền crate Rust, kèm một script Node đọc `package-lock.json` để gắn nguyên văn giấy phép gói UI, rồi bổ sung `THIRD_PARTY_NOTICES.md` vào `bundle.resources` của `liva-desktop/src-tauri/tauri.conf.json`.
