---
title: "Mô hình AI và tài nguyên"
updated: 2026-12-12
commit: 9310d97b
status: living
covers:
  - data/models-manifest.json
  - data/liva-config.json
  - scripts/models.mjs
  - liva-native-core/src/artifact_trust.rs
  - liva-native-core/src/llm/trust_cache.rs
  - liva-native-core/src/paths.rs
  - liva-native-core/src/setup/mod.rs
---

# Mô hình AI và tài nguyên

Weights (`*.gguf`, `*.onnx`) bị gitignore nên không có trong repo hay trong bộ cài; chúng được tải riêng. Tài liệu này nói model nào là mặc định, tải bằng gì, đặt ở đâu, thiếu thì tính năng nào tắt, và lõi kiểm SHA-256 ở những chỗ nào. Nguồn sự thật là `data/models-manifest.json`; mọi kích thước dưới đây được **tính từ trường `bytes` của manifest** (1 GB = 10⁹ byte), không phải đo lại trên đĩa.

## 1. Model mặc định

### 1.1. LLM (GGUF qua llama.cpp)

Lõi đọc tên model từ `liva-config.json` (mục `ai`) và đặt chúng dưới `ai.localModelsDir` (`liva-native-core/src/paths.rs#configured_router_model_path`, `liva-native-core/src/paths.rs#configured_mmproj_path`, `liva-native-core/src/paths.rs#configured_expert_model_path`). Config trong repo (`data/liva-config.json:2-14`):

| Vai trò | File | Kích thước (manifest) | Profile |
|---|---|---|---|
| Router (chat) | `gemma-4-E4B-it-qat-GGUF/gemma-4-E4B-it-qat-UD-Q4_K_XL.gguf` | 4,22 GB | `minimal` (`data/models-manifest.json:174`) |
| Vision projector | `gemma-4-E4B-it-qat-GGUF/mmproj-F16.gguf` | 0,99 GB | `full` (`data/models-manifest.json:185`) |
| Expert | `gemma-4-12B-it-qat-UD-Q4_K_XL.gguf` | — | không có trong manifest |
| Router/vision thay thế | `Qwen3-VL-2B-Instruct-Q4_K_M.gguf` + `mmproj-F16.gguf` | 1,11 GB + 0,82 GB | `none` — không tải mặc định (`data/models-manifest.json:153`, `data/models-manifest.json:163`) |

Khi config không ghi `routerModel`, lõi dùng cùng tên router ở trên (`liva-native-core/src/paths.rs#DEFAULT_ROUTER_MODEL`). Khi config không ghi `mmprojModel` (hoặc để trống) và router đang là model mặc định, `liva-native-core/src/paths.rs#configured_mmproj_path` tự trả đường dẫn file projector nhóm `vision` từ `data/models-manifest.json` nếu file đó tồn tại trên đĩa (router khác mặc định giữ `None` vì projector phải khớp kiến trúc model; bước kiểm SHA-256 ở `liva-native-core/src/lib.rs#load_configured_router_model` vẫn chạy bình thường). Expert không có giá trị dự phòng: thiếu `ai.expertModel` (và `LIVA_EXPERT_MODEL_PATH`) thì không có expert. `ai.localModelsDir` trống thì thư mục LLM là `<cha của data_dir>/models/llm` (`liva-native-core/src/paths.rs#models_dir_fallback`).

### 1.2. Model ONNX và tài nguyên khác

Đặt dưới `models/` và được tìm qua `resolve_resource_path` (repo, thư mục dữ liệu người dùng, thư mục chứa exe).

| Nhóm manifest | Bắt buộc | File | Kích thước | Profile | Thiếu thì |
|---|---|---|---|---|---|
| `stt` — Nemotron (streaming, wake-word ASR, fallback) | có | `models/nemotron-asr/{encoder,decoder,joint}.onnx(.data)`, `tokenizer.json` | 0,79 GB | `minimal` | Không nghe được |
| `stt-vi-hq` — Parakeet CTC 0.6B tiếng Việt (cả câu sau VAD) | không | `models/parakeet_vi.onnx`, `models/model.onnx_data`, `models/parakeet_vi_vocab.json` | 2,48 GB | `full` | Tiếng Việt lùi về Nemotron |
| `tts-vi` — Piper tiếng Việt | có | `models/piper/vi_VN-vais1000-medium.onnx` | 63 MB | `minimal` | Không nói tiếng Việt |
| `tts-en` — Piper tiếng Anh | không | `models/piper/en_US-lessac-medium.onnx` | 63 MB | `full` | |
| `tts-kokoro` — voice Kokoro `af_heart` (từ U7t2, `4873af3b`) | không | `models/af_heart.bin` | 0,52 MB (522 240 byte) | `full` | Kokoro không có voice embedding; Piper vẫn nói được |
| `tts-premium` — VieNeu | không | 8 file trong `models/vieneu/` | 0,57 GB | `full` | Opt-in `LIVA_TTS_VIENEU`; thiếu thì dùng Piper |
| `tts-voice-clone` — nhân bản giọng VieNeu (U17b, PR `#92` `9101c4bb`) | không | 4 file trong `models/vieneu/` (`moss_audio_tokenizer_encode.onnx`, `.data`, `speaker_encoder.onnx`, `denoiser.onnx`) | 0,12 GB (116 287 748 byte) | `full` | Không nhân bản giọng mới từ `.wav`; giọng sẵn có của VieNeu/Piper vẫn chạy |
| `rag` — multilingual-e5-small (ONNX, 384 chiều) | có | `models/embedding/model.onnx`, `tokenizer.json` | 0,49 GB | `minimal` | Bộ nhớ dài hạn không ghi/tìm được, phần còn lại vẫn chạy |
| `vad` — Silero VAD v6 | có | `models/silero_vad_v6.onnx` | 2,3 MB | `minimal` | Lùi về `silero_vad.onnx` trong thư mục Nemotron |
| `denoise` — GTCRN | không | `models/gtcrn_simple.onnx` | 0,5 MB | `minimal` | Chạy không khử ồn |
| `turn-shadow` — Smart Turn v3.2 | không | `models/smart_turn_v3.2_cpu.onnx` | 8,7 MB | `full` | Lượt nói chỉ kết thúc theo VAD, không cắt sớm |
| `wake` — wake-word | không | `models/wakeword_melspec.onnx`, `models/wakeword_embedding.onnx`, mặc định `models/wake_liva_en_v3.onnx` (+ tuỳ chọn opt-in `wake_lyra_best_medium.onnx`, `wake_liva_en_v2/v1`) | 5,4 MB | `full` | Thiếu file classifier cục bộ thì `trained_model`/`hybrid` tự lùi về `asr_prefix` kèm `WARN` |

Dòng cụ thể trong manifest: Nemotron `data/models-manifest.json:195`, Piper vi `data/models-manifest.json:253`, voice clone `data/models-manifest.json:342`, embedding `data/models-manifest.json:374`, Silero `data/models-manifest.json:390`, Parakeet `data/models-manifest.json:465`. File model embedding là bản ONNX gốc (FP32) của `intfloat/multilingual-e5-small`; phần `int8` chỉ là cột vector `vec_idx` trong SQLite. Manifest còn ghim SHA-256 cho `vec0.dll` (sqlite-vec) trong `runtimeArtifacts` (`data/models-manifest.json:3`).

**Kokoro có trong manifest một nửa: chỉ voice embedding, chưa có model.** `LIVA_TTS_MODEL_PATH` mặc định trỏ `models/kokoro-v1.0.onnx` và voice embedding `models/af_heart.bin` (từ U7t, `ba1f183f`; trước đó trỏ vào `node_modules/kokoro-js/voices/`; `liva-native-core/src/paths.rs#tts_voice_path`, `liva-native-core/src/boot.rs#build_app_state`). Từ U7t2 (`4873af3b`) manifest có nhóm `tts-kokoro` (không bắt buộc, profile `full`) với đúng một mục `models/af_heart.bin`: lấy từ repo `onnx-community/Kokoro-82M-v1.0-ONNX`, URL ghim commit `1939ad2a8e416c0acfeecc08a694d14ef25f2231`, 522 240 byte (`exactSize`), SHA-256 `d583ccff…8f0b` (`data/models-manifest.json`, mục `"dest": "models/af_heart.bin"`; test `scripts/models.test.mjs`, ca "manifest có models/af_heart.bin ghim commit và sha256"). K8 (PR `#161`, `be0ee7be`) đã tải thật tệp này bằng `models.mjs fetch --only tts-kokoro` và xác minh dòng log `Loaded Kokoro voice embedding` trên bản cài NSIS sạch (đóng U7 (đuôi) ở [lộ trình](../04-ke-hoach/01-lo-trinh.md)). `models/kokoro-v1.0.onnx` vẫn không có trong manifest, nên Kokoro vẫn chưa chạy được chỉ bằng `npm run setup:models`. Thiếu file thì chỉ Kokoro hỏng; Piper và VieNeu vẫn chạy (`liva-native-core/src/tts/mod.rs#TtsManager::from_bin`).

## 2. Tải model

### 2.1. Từ cây nguồn: `npm run setup:models`

`npm run setup:models` (script `setup:models` trong `package.json` gốc) chạy `node scripts/models.mjs fetch` (`scripts/models.mjs#fetchModels`). Script đọc chính `data/models-manifest.json` (`scripts/models.mjs#docManifest`).

- Profile `minimal` (mặc định): chỉ các mục `profile: minimal`, tổng 5,56 GB, gồm cả router GGUF 4,22 GB.
- `--profile full`: **mọi** mục trong manifest, kể cả hai file Qwen3-VL đánh dấu `none`, tổng 11,72 GB (11 718 749 857 byte, sau khi thêm nhóm `tts-voice-clone`). Các file classifier tự huấn luyện (`wake_lyra_best_medium.onnx`, `wake_liva_en*.onnx`) để `url: null` (chỉ dùng cục bộ, không phân phối công khai) nên không tải tự động được.
- Tuỳ chọn khác: `--only <nhóm,...>`, `--llm-dir <đường dẫn>` (khi `ai.localModelsDir` trỏ vào ổ không tồn tại), `--dry-run`, `--force` (`scripts/models.mjs:15-22`).
- Nguồn tải là URL gốc trên HuggingFace và GitHub, phần lớn ghim theo commit; không có kho riêng của dự án.
- Mỗi file tải về được băm SHA-256 trong lúc ghi và bị từ chối nếu lệch; mục có URL mà thiếu hash hợp lệ thì script dừng (fail closed) (`scripts/models.mjs#docManifest`, `scripts/models.mjs#taiMotFile`).
- Tải có resume và thử lại; chỉ tải file thiếu hoặc sai kích thước.

### 2.2. Từ bộ cài: cửa sổ setup

Bản cài không có Node và `scripts/`. Vỏ desktop mở cửa sổ `setup` khi thiếu model bắt buộc của profile `minimal`; cửa sổ gọi `setup:status`, `setup:paths`, `setup:fetch` (`liva-native-core/src/commands/setup.rs#handle`), dùng cùng manifest và cùng quy tắc profile (`liva-native-core/src/setup/mod.rs#for_profile`, `liva-native-core/src/setup/mod.rs#status`). Binary độc lập có cờ `--setup-models` cho cùng việc (`liva-native-core/src/main.rs#main`).

## 3. Kiểm tra model: `npm run doctor`

`npm run doctor` (script `doctor` trong `package.json` gốc) chạy `node scripts/models.mjs doctor` (`scripts/models.mjs#doctor`). Với mỗi nhóm manifest, lệnh báo "sẵn sàng", "tắt" (nhóm tuỳ chọn thiếu file) hoặc "HỎNG" (nhóm bắt buộc thiếu file), kèm file thiếu, dung lượng cần tải và hệ quả; thoát mã 1 khi thiếu model bắt buộc. Lệnh chỉ kiểm sự tồn tại và kích thước, **không** băm SHA-256, không kiểm GPU và không nạp phiên ONNX.

`cargo run -p liva-tools -- doctor` là một lệnh khác, hẹp hơn: chỉ kiểm router GGUF và ba file `parakeet_vi.onnx`, `silero_vad_v6.onnx`, `smart_turn_v3.2_cpu.onnx` (xem [liva-tools](../02-thanh-phan/06-liva-tools.md)).

## 4. Kiểm SHA-256 lúc nạp

Manifest được nhúng vào binary lúc biên dịch (`liva-native-core/src/artifact_trust.rs#EMBEDDED_MANIFEST`), nên bản cài mang theo danh sách hash.

**[MỘT PHẦN]** Lõi chỉ kiểm hai loại artifact:

- **GGUF qua `verify_model_artifact` / `verify_model_artifact_async`** (`liva-native-core/src/artifact_trust.rs#verify_model_artifact`, `liva-native-core/src/artifact_trust.rs#verify_model_artifact_async` bọc `spawn_blocking` để không chặn luồng async từ M18 `e34b1cf9`): từ chối đường dẫn có `..`, file không phải `.gguf`, file nằm ngoài thư mục model; lấy hash từ các mục `llm: true` của manifest (`liva-native-core/src/artifact_trust.rs#embedded_model_hash`) rồi so với hash của file (`liva-native-core/src/artifact_trust.rs#verify_trusted_file`). Được gọi khi tự nạp router và mmproj lúc khởi động (`liva-native-core/src/lib.rs#load_configured_router_model`) và khi gọi `llm:swap_model` (`liva-native-core/src/commands/llm.rs#swap_model`).
- **Wake classifier mặc định** `models/wake_liva_en_v3.onnx`, so với hash của mục tương ứng trong manifest (`liva-native-core/src/artifact_trust.rs#embedded_file_hash`, `liva-native-core/src/wake.rs#WakeGate::load_trained_detector_from`). Bản tuỳ chọn (opt-in) `models/wake_lyra_best_medium.onnx` cũng được ghim SHA-256 trong manifest nhưng **không** đặt làm mặc định.

### Ghi công nguồn dữ liệu, cảnh báo nhạc nền và giới hạn phân phối wake-word (`wake_lyra_best_medium.onnx`, opt-in)

Model classifier tuỳ chọn `models/wake_lyra_best_medium.onnx` (bản C28c, `958 691` byte, SHA-256 `c0c702cd…38f9b`, bật tay bằng `LIVA_WAKE_MODEL_PATHS=models/wake_lyra_best_medium.onnx` và **bắt buộc tự đặt** `LIVA_WAKE_THRESHOLD=0.85` vì mã không tự đổi ngưỡng mặc định `0,58`) được huấn luyện cục bộ theo kiến trúc `livekit-wakeword` / openWakeWord (Apache-2.0) từ các nguồn dữ liệu sau:

- **Kết quả đo và lý do giữ opt-in (C28c / `QD-C28C`):** sau khi huấn luyện lại với hard-negative nhạc nền MUSAN tách biệt (shard 1–3, validation shard 4), ở ngưỡng khuyến nghị `0,85` trên `8,192 h` tập held-out chưa thấy (`6.893` tệp), `wake_lyra_best_medium.onnx` đạt `0,00 FPPH` trên toàn bộ tiếng Việt (`4,889 h`), lời nói `musan_speech` (`1,000 h`), và tập C28 (`fleurs_vi` / `musan_noise` / `speech_commands_v2`, `1,301 h`), đồng thời giảm nhạc nền `musan_music` shard 0 từ `23,96` xuống **`1,00 FPPH`**. Tuy nhiên `1,00 FPPH` vẫn cao hơn đích `0,50 FPPH`, nên model này **giữ ở mức opt-in** (không đổi mặc định `wake_liva_en_v3.onnx` / `LIVA_WAKE_MODE=off`); khuyến nghị dùng `LIVA_WAKE_MODE=asr_prefix` trong môi trường nhiều nhạc nền.
- **Con số `1,00 FPPH` trên nhạc đến từ cách cắt lát, không từ nhạc phát liên tục (đo lại C41, 04/12/2026).** Tập `musan_music` shard 0 dùng cho con số trên là `366` lát 10 s (`1,0018 h`), mỗi lát chèn `1,5 s` im lặng tuyệt đối ở đầu; các khung vượt ngưỡng cách nhau không quá `2,0 s` gộp làm một sự kiện. Ở `0,85` có `1` sự kiện, ở `0,80` có `3`. Lần đo lại thấy cả `3` sự kiện đều rơi vào `0,70–1,02 s` ngay sau chỗ nhảy từ im lặng sang giữa bài; bỏ phần đệm thì điểm của chính ba tệp đó còn `0,012–0,034`. Phát trọn `66` bài gốc của shard 0 (`4,2701 h`) thì có `0` sự kiện ở cả `0,80`, `0,85` và `0,90` (điểm cao nhất `0,575`). Gộp với `4,8891 h` tiếng Việt và `1,0002 h` `musan_speech`, tổng `10,1594 h` có `0` báo nhầm, cận trên Poisson 95 % một phía `3,00 / 10,1594 ≈ 0,295 FPPH`. Riêng nhạc, `0` sự kiện trên `4,2701 h` cho cận trên `≈ 0,70 FPPH`, nên **chưa đủ** để khẳng định dưới đích `0,50` trên nhạc (với `0` báo nhầm cần khoảng `6 h` mỗi loại âm thanh). Số C41 do máy case đo và báo lại, chưa được chạy lại độc lập; quyết định opt-in ở trên chưa được xét lại theo số này.
- **Đặc trưng âm tính ACAV100M** từ kho `openWakeWord` / `livekit-wakeword` (David Scripka): giấy phép **`CC-BY-NC-SA-4.0`** (phi thương mại). Vì điều khoản NC, model này **chỉ dùng cục bộ** trong dự án cá nhân phi thương mại, đặt `url: null` trong `data/models-manifest.json` và **không phân phối công khai** trên release hay HuggingFace.
- **Google FLEURS (tiếng Việt)** (`google/fleurs`, `vi_vn`): giấy phép **`CC-BY-4.0`** (âm tính tiếng Việt và đối chứng).
- **Speech Commands v2** (Pete Warden / Google): giấy phép **`CC-BY-4.0`** (âm tính tiếng Anh).
- **MUSAN** (Snyder et al., OpenSLR SLR17): trang OpenSLR ghi **`CC-BY-4.0`** cho cả bộ (nhiễu nền, nhạc và lời nói nền tăng cường). Riêng phần **nhạc**, file `LICENSE` trong từng thư mục ghi giấy phép theo từng album hoặc bài, lẫn CC BY, **CC BY-SA**, **CC BY-ND**, public domain và vài mục không ghi rõ. C28c dùng nhạc MUSAN shard 1–3 làm hard-negative.
- **MIT Environmental Impulse Response Survey (RIR)**: giấy phép **chưa rõ**. Trang gốc của phòng lab McDermott, repo GitHub `jtraer/IR_Analysis_Synthesis` (không có file `LICENSE`) và bài báo PNAS đều không ghi giấy phép; bản Hugging Face `davidscripka/MIT_environmental_impulse_responses` ghi `unknown`; notebook huấn luyện của microWakeWord coi model học với dữ liệu tải về là chỉ hợp cho dùng cá nhân phi thương mại. Trước 12/12/2026 mục này ghi nhầm `CC-BY-4.0`.
- **Mẫu dương tổng hợp & đối chứng gần âm**: tạo cục bộ bằng Piper TTS / edge-tts trên các cụm *"Hey Lyra"* / *"Lyra"* và câu gần âm. Mã Piper theo MIT, nhưng giấy phép của mỗi **giọng** Piper đi theo dữ liệu của giọng đó (ví dụ `vi_VN-vais1000-medium` dữ liệu CC BY 4.0, `vi_VN-vivos-x_low` CC BY-NC-SA 4.0); tài liệu này không ghi C28c đã dùng giọng nào. edge-tts gọi dịch vụ đọc văn bản trực tuyến của Microsoft Edge: điều khoản giấy phép của Edge cấm dùng riêng token mà phần mềm dùng để gọi dịch vụ Microsoft, và Thỏa thuận dịch vụ Microsoft (mục 14.s.iv) cấm dùng dữ liệu từ dịch vụ AI để tạo, huấn luyện hay cải thiện công nghệ AI, nên mẫu tạo bằng edge-tts không dùng được cho model phát tán.

**Hai model nền dùng chung cho mọi classifier** `models/wakeword_melspec.onnx` và `models/wakeword_embedding.onnx` (tải từ `livekit/rust-sdks` theo `data/models-manifest.json`) có SHA-256 trùng từng byte với asset của openWakeWord v0.5.1 và với hai file trong wheel `livekit-wakeword` 0.3.0 (`ba2b0e0f…b176f` và `70d16429…75c1f`). README của openWakeWord ghi model embedding là module TFHub `speech_embedding` của Google, theo giấy phép Apache-2.0; nhãn Apache-2.0 này chỉ đến từ README đó, trang model của Google không ghi giấy phép. README hiện tại của `livekit-wakeword` ghi bản dựa trên openWakeWord đã ngừng phát triển (deprecated), và wheel 2.1.4 không còn kèm file ONNX nào.

Công thức "sạch" ghi ở đây trước 12/12/2026 (FLEURS-vi + Speech Commands v2 + MUSAN + MIT RIR, "toàn bộ `CC-BY-4.0`") **không đúng**: MIT RIR chưa rõ giấy phép, phần nhạc MUSAN có bài CC BY-SA và CC BY-ND, và mẫu dương tạo bằng edge-tts không dùng được. Máy không có file classifier cục bộ vẫn chạy bình thường nhờ cơ chế tự lùi `trained_model`/`hybrid` → `asr_prefix` kèm dòng `WARN`.

Lệch hash, hoặc GGUF không có hash trong manifest, thì lõi ghi log lỗi và **không nạp** file đó (thông báo lệch SHA-256 ở `liva-native-core/src/llm/trust_cache.rs#format_sha256_mismatch_error` nêu rõ khả năng file tải lỗi, bị sửa đổi, hoặc lỗi bit RAM / page cache theo `QD-TRUST-MISMATCH`); ứng dụng vẫn chạy tiếp mà không có model ấy. Không có cơ chế tự tải lại.

Để không băm lại file nhiều GB mỗi lần, kết quả được nhớ theo (đường dẫn, kích thước, mtime), trước tiên trong RAM rồi trong bảng SQLite `artifact_trust_cache` tại đường dẫn DB hiện hành `liva-native-core/src/paths.rs#database_path` (`liva-native-core/src/llm/trust_cache.rs#check_or_verify_artifact`, `liva-native-core/src/db.rs#get_artifact_trust_cache`). File đổi kích thước hoặc mtime thì bị băm lại.

## 5. Hạn chế đã biết

- Model ONNX (Nemotron, Parakeet, Piper, VieNeu, embedding, Silero, GTCRN, Smart Turn) không được kiểm SHA-256 lúc nạp; chỉ được kiểm lúc tải bằng `setup:models` hoặc cửa sổ setup.
- Classifier wake-word chỉ định qua `LIVA_WAKE_MODEL_PATHS` không được kiểm hash.
- Expert không có trong manifest. Đường tự đổi router ↔ expert (từ U14a, `1b9c94fc`, mặc định **tắt**; bật bằng `LIVA_ENABLE_EXPERT_AUTOSWAP=1`) gọi thẳng `swap_model_blocking`, không qua `verify_model_artifact` (`liva-native-core/src/llm/engine.rs#maybe_auto_swap_blocking`), trong khi nạp expert bằng `llm:swap_model` thì bị từ chối vì không có hash.
- GGUF do người dùng tự chọn mà không có trong manifest sẽ bị từ chối nạp làm router.
- Profile `minimal` không có mmproj, nên `vision:ask` không dùng được cho tới khi tải profile `full`.

## Liên quan

- [01-cau-hinh-va-bien-moi-truong.md](01-cau-hinh-va-bien-moi-truong.md) — biến ghi đè đường dẫn model (`LIVA_*_MODEL_PATH`, `LIVA_EMBEDDING_MODEL_DIR`…)
- [../02-thanh-phan/07-liva-desktop-src-tauri.md](../02-thanh-phan/07-liva-desktop-src-tauri.md) — cửa sổ setup của vỏ desktop
- [../02-thanh-phan/06-liva-tools.md](../02-thanh-phan/06-liva-tools.md) — `liva-tools doctor`
- [../02-thanh-phan/03-liva-llm.md](../02-thanh-phan/03-liva-llm.md) — engine LLM nạp GGUF
