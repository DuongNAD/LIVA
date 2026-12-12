---
title: "Kiểm thử tự động và CI"
updated: 2026-12-12
commit: 4f9d68fa
status: living
covers:
  - .github/workflows/test.yml
  - rust-toolchain.toml
  - .github/workflows/release.yml
  - .github/workflows/e2e-live-models.yml
  - scripts/check-dll-deps.mjs
  - scripts/dll-allowlist.json
  - scripts/stage-vc-runtime.mjs
  - scripts/stage-cuda-redist.mjs
  - liva-native-core/tests/harness.rs
  - liva-native-core/Cargo.toml
  - crates/liva-cua/Cargo.toml
  - package.json
  - scripts/e2e-gateway-ci.mjs
  - scripts/e2e-live-models.mjs
  - scripts/e2e-live-models.test.mjs
  - scripts/eval-lyra.mjs
  - scripts/eval/graders.mjs
  - scripts/eval/graders.test.mjs
  - scripts/eval/lyra-tasks.json
  - scripts/llm-turn-bench.mjs
---

# Kiểm thử tự động và CI

Tài liệu này mô tả cách tổ chức kiểm thử trong repo, lệnh chạy tại máy, và hai workflow GitHub Actions (`test.yml`, `release.yml`) đúng như file cấu hình hiện tại. Điểm cần biết trước: CI được định nghĩa đầy đủ nhưng lần chạy gần nhất trên `main` đỏ ở cả ba job ubuntu, và `main` không có branch protection nên CI không chặn merge (mục 5). Các bản vá CI của nhánh `fix-ci-red` đã vào nhánh làm việc `liva-body` (merge `ac84ac27`, `bead06c8`); chưa có lần chạy `test.yml` nào trên một PR thật với cả 4 job xanh (mục 5).

## 1. Cách tổ chức kiểm thử

**Kiểm thử đơn vị** nằm cùng file mã nguồn trong khối `#[cfg(test)]`, ví dụ test hằng ngân sách trễ của cổng hết lượt trong `liva-native-core/src/webrtc/turn_taking.rs#tests` (từ R55, `11da2489`, khối này chỉ còn một test vì `ActiveTurnGate` và các test của nó đã bị gỡ) và test của cây tiền tố `FactTrie` (`crates/liva-storage/src/lib.rs#FactTrie::search`) trong khối `#[cfg(test)]` cuối cùng file. Hàng đợi ưu tiên của actor LLM (`crates/liva-llm/src/actor.rs#PriorityQueue::push`) không có test trong file; nó được kiểm ở `crates/liva-llm/tests/actor_tests.rs`.

**Kiểm thử tích hợp** — mỗi crate tổ chức khác nhau:

| Crate | Cách tổ chức | Nguồn |
|---|---|---|
| `liva-native-core` | `autotests = false`, hai target: `harness` (`tests/harness.rs` gom 7 module suite kéo `tests/*.rs` bằng `#[path]`) và `cup_audio_route` (`tests/cup_audio_route.rs`, chạy với feature `test-voice-hooks`) | `liva-native-core/Cargo.toml:7`, `liva-native-core/Cargo.toml:181-188`, `liva-native-core/tests/harness.rs:10-29` |
| `liva-cua` | `autotests = false`, 5 target: `cua_harness`, `perception_tests`, `som_perception_challenge`, `execution_profile_tests`, `adb_driver_tests` | `crates/liva-cua/Cargo.toml:38-56` |
| `liva-storage`, `liva-llm` | Để `autotests` mặc định: mỗi tệp trong `tests/` là một target riêng (6 tệp mỗi crate) | thư mục `crates/liva-storage/tests/`, `crates/liva-llm/tests/` |

Lý do gom target trong `liva-native-core` là giảm số lần liên kết và dung lượng `target/`; mức tiết kiệm chưa được đo.

**Kiểm thử đầu-cuối** **[OK]** (được gọi ở bước cuối job Windows của CI) — `scripts/e2e-gateway-ci.mjs` khởi động binary `liva-native-core` thật, giữ stdin mở, dùng DB trong bộ nhớ (`scripts/e2e-gateway-ci.mjs:69`) và kiểm **nội dung** câu trả lời qua IPC stdin/stdout. Không có model thì `chat:completion` phải trả lỗi "No model loaded"; có model thì kiểm thêm câu trả lời thật. Từ G37a (`186fb7f0`) script còn kiểm `llm:embed` **khi thư mục model embedding có `model.onnx` và `tokenizer.json`** (cùng quy tắc tìm thư mục như `embedder::resolve_model_dir`: `LIVA_EMBEDDING_MODEL_DIR`, rồi `models/embedding`, `../models/embedding`, `../../models/embedding` tính từ gốc repo): vector trả về phải có 384 số hữu hạn, chuẩn L2 ≈ 1 (sai số < 0,01), và cosine của hai câu gần nghĩa phải lớn hơn cosine của hai câu khác nghĩa (script chỉ so lớn hơn, không có ngưỡng tuyệt đối). Thiếu model embedding thì script in "bỏ qua" và không tính vào tổng; dòng tổng kết ghi có hay không có model chat và embedding. Thoát 1 nếu một mục trượt.

**Đánh giá chất lượng câu trả lời của Lyra trên model cục bộ thật (N80 / K44 — `scripts/eval-lyra.mjs`)** — chạy tay trên máy có model GGUF cục bộ (**không** chạy trong CI thường vì runner không có weights). Script khởi động binary `liva-native-core` thật qua IPC stdin/stdout với `LIVA_DB_IN_MEMORY=1` (`scripts/eval-lyra.mjs#chay`), đọc bộ 36 việc chia 6 nhóm trong `scripts/eval/lyra-tasks.json` (trả lời ngắn kiểu nói, đáp án kiểm được, nên từ chối / nói không biết, không nên từ chối, nhiều lượt cùng hội thoại, chống chèn lệnh) và chấm hoàn toàn bằng mã cục bộ trong `scripts/eval/graders.mjs#chamViec` (không dùng API hay model chấm). Mỗi việc chạy mặc định `k = 3` lần (`--trials`), ghép dòng log `llm turn` ở stderr để tính `pass@1`, `pass^k`, số token sinh trung bình, `prefill_ms` và thời gian lượt trung bình theo từng nhóm và tổng thể. Hỗ trợ `--bin <đường dẫn>`, `--release`, `--trials <k>`, `--temperature <số>`, `--group <nhóm>`, `--limit <n>`, `--timeout-s <giây>`, `--cwd <thư mục>` và `--json` (in JSON ra stdout, không ghi tệp vào repo). Nếu máy không có model cục bộ, script thoát mã `2` và ghi rõ lý do. Bộ unit test cho hàm chấm nằm ở `scripts/eval/graders.test.mjs`, chạy độc lập bằng `node --test scripts/eval/graders.test.mjs`.

**Kiểm thử nội dung TTS và vision với model thật (G3.7 đuôi — `scripts/e2e-live-models.mjs`, PR `#66` / `5efddc62` và mở rộng C46)** — chạy bằng workflow bấm tay / theo lịch `.github/workflows/e2e-live-models.yml` (`workflow_dispatch` + `schedule` hằng tuần lúc 04:00 UTC thứ Hai, **không** kích hoạt trên `pull_request` hay `push` để CI thường không bị buộc có model weights) hoặc chạy tay trên máy có model:
- **Phạm vi kiểm:** khởi động binary `liva-native-core` với `LIVA_DB_IN_MEMORY=1`, `LIVA_SERVER_HOST=127.0.0.1`, cổng loopback rảnh (`LIVA_OPENAI_PORT`) và token ngẫu nhiên 64 ký tự hex (`LIVA_OPENAI_TOKEN`, không in log) (`scripts/e2e-live-models.mjs#main`).
  - *TTS:* đợi `GET /v1/models` sẵn sàng rồi gửi `POST /v1/audio/speech` với câu tiếng Việt một mệnh đề (`scripts/e2e-live-models.mjs#DEFAULT_TTS_TEXT`, định dạng `wav`); phân tích và kiểm WAV bằng `scripts/e2e-live-models.mjs#parseWav` và `scripts/e2e-live-models.mjs#validateTtsWav` (HTTP 200 `audio/wav`, cấu trúc RIFF/WAVE 16-bit mono PCM, `sampleRate` nằm trong `[16000, 22050, 24000, 48000]` ở `scripts/e2e-live-models.mjs#ALLOWED_TTS_SAMPLE_RATES` và khớp backend đang nạp, độ dài `[0,4 s; 20,0 s]`, không im lặng với `rms >= 0,005`, `peak >= 0,05`, `nonZeroRatio >= 15%`).
  - *Vision:* kiểm sẵn sàng bằng `scripts/e2e-live-models.mjs#detectVisionAvailability` (`llm:health_check` có `model_loaded === true` và `get_preflight_status` có mục `mmproj` với `available === true`); dùng ảnh PNG 256×256 RGB cố định bằng pure Node (nửa trái đỏ `#E01818`, nửa phải vàng `#F5D014`, `scripts/e2e-live-models.mjs#buildRedYellowTestPng`, hoặc ảnh cố định qua `--vision-image <đường dẫn>`), gọi `vision:ask` qua IPC stdin (`temperature: 0.0`, `top_p: 0.9`, `scripts/e2e-live-models.mjs#DEFAULT_VISION_PROMPT`), rồi thẩm định nội dung trả lời bằng `scripts/e2e-live-models.mjs#evaluateVisionAnswer` (loại câu trả lời giả lập/từ chối và yêu cầu khớp đủ các nhóm từ khoá mong đợi tại `scripts/e2e-live-models.mjs#DEFAULT_VISION_KEYWORDS`, hoặc ghi đè qua `--vision-expect k1,k2` bằng `scripts/e2e-live-models.mjs#parseVisionExpectGroups` để kiểm đối chứng âm không cần sửa mã).
  - *Không panic & chế độ bỏ qua / bắt buộc:* lột mã ANSI bằng `scripts/e2e-live-models.mjs#stripAnsi` và kiểm `stderr` không có `panicked at` hay `Cannot block the current thread`. Mặc định thiếu model phần nào thì bỏ qua phần đó và ghi rõ lý do (`skipped`) thay vì báo xanh giả hay làm đỏ runner không có model; truyền `--require-live` (`scripts/e2e-live-models.mjs#evaluateRequireLive`) trên máy có model sẽ bắt buộc cả TTS lẫn vision đều đạt (`passed`), nếu bị `skipped` sẽ thoát `1`.
- **Model cần có và vị trí:**
  - *TTS* (`scripts/e2e-live-models.mjs#detectTtsBackendFromLogs`, dò theo thứ tự ưu tiên runtime): `VieNeu` (48 000 Hz, nhận qua log stderr `VieNeu-TTS premium tier enabled`), rồi `Piper` (sample rate đọc từ log `Loaded Piper voice ...`, ưu tiên giọng `vi*`), rồi `Kokoro` (24 000 Hz, chỉ coi là sẵn sàng khi tồn tại **cả hai** tệp `LIVA_TTS_MODEL_PATH` mặc định `models/kokoro-v1.0.onnx` và `LIVA_TTS_VOICE_PATH` mặc định `models/af_heart.bin`, dò tương đối theo `--cwd` → `..` → `../..` → `LIVA_HOME`).
  - *Vision:* router model GGUF đã nạp (theo thư mục model trong cấu hình `data/liva-config.json`) cùng tệp `mmproj` sẵn sàng trong `get_preflight_status`.
  - Dùng `--cwd <thư mục>` để chỉ thư mục làm việc chứa `models/` và `data/` (mặc định là gốc repo).
- **Cờ `--release`, workflow và lệnh npm:** mặc định script dùng binary debug `target/debug/liva-native-core` (`.exe` trên Windows) qua `npm run e2e:live-models`; truyền `--release` (hoặc `npm run e2e:live-models:release`) để chạy trên `target/release/liva-native-core` (`scripts/e2e-live-models.mjs#main`). Ngoài ra hỗ trợ `--bin <exe>`, `--cwd <thư mục>`, `--tts-text <câu>`, `--vision-image <png>`, `--vision-expect <k1,k2>`, `--require-live`, `--timeout-ms <ms>` (mặc định `180000`), `--openai-port <cổng>`, `--json`. Bộ unit test cho parser WAV, dò backend, sinh PNG, bộ lọc vision (`--vision-expect`, `--require-live`) nằm ở `scripts/e2e-live-models.test.mjs` (`npm run test:e2e-live-models`).
- **Workflow `.github/workflows/e2e-live-models.yml`:** chạy lần lượt `npm run test:e2e-live-models`, build `liva-native-core` (`release` hoặc `debug`), `scripts/e2e-gateway-ci.mjs` (`chat:completion` + `llm:embed` khi có `models/embedding`), rồi `scripts/e2e-live-models.mjs --json` (TTS + `vision:ask`), cuối cùng tải log lên làm artifact `e2e-live-models-log`. Hỗ trợ chọn `runner` (`windows-latest` mặc định bỏ qua sạch phần thiếu model, hoặc `self-hosted` kèm `models_workdir` và `require_live: true`).
- **Khác biệt so với `scripts/e2e-gateway-ci.mjs`:** `e2e-gateway-ci.mjs` chạy trong CI (`test.yml` debug, `release.yml` release), chỉ gọi IPC stdin/stdout để kiểm khởi động lõi, `chat:completion` và `llm:embed` (nếu có model embedding), không kiểm nội dung WAV của TTS và không kiểm nhận diện ảnh của `vision:ask`. `e2e-live-models.mjs` bổ sung đúng phần kiểm nội dung TTS (qua bề mặt OpenAI loopback tạm) và vision trên model thật. Kết quả chạy thực nghiệm trên WIN1 được ghi tại báo cáo C25 (`PR #66`) và báo cáo C46 (`test_runs/liva-case_C46_report.md` trên hub).

**Nghiệm thu đầu-cuối tầng L3 (U13)** (chạy tay, **không** nằm trong CI vì cần model) — `scripts/e2e-memory-l3.mjs` (từ `8a8ad5fc`) nói ba sự thật ở ba lượt riêng (mỗi lượt một tiến trình lõi, hoặc chung một tiến trình khi đặt `PHIEN_CHUNG_TIEN_TRINH=1`), đợi vòng hợp nhất nền ghi cạnh L3 vào DB (hạn `HAN_HOP_NHAT_MS`, mặc định 150 000 ms), rồi hỏi một câu ở lượt thứ tư cần nối cả ba. Phép kiểm cứng kiểm lượt đã kể và cạnh trong DB; phép kiểm mềm kiểm nội dung câu trả lời và in rõ ĐẠT / CHƯA ĐẠT cho điều kiện U13. Chạy: `node scripts/e2e-memory-l3.mjs --bin target/debug/liva-native-core` với `LIVA_ENCRYPTION_KEY` là khoá thử 32 ký tự. Giới hạn do chính script ghi: qua stdin cả ba sự thật nằm cùng một scope hội thoại, nên RAG vector cũng có thể tự trả lời được; phép thử chứng minh "nối được ba sự thật qua bộ nhớ", chưa tách riêng phần đóng góp của PPR. Kết quả đã đo: hàng U13 ở §4.1 của [lộ trình](../04-ke-hoach/01-lo-trinh.md).

**Kiểm thử giao diện** — Vitest trong `liva-ui` (`npm run test`, `npm run test:coverage`).

## 2. Lệnh chạy tại máy

Quy tắc dự án: chạy tuần tự, luôn `-j 2` và `-- --test-threads 2` (`AGENTS.md`, mục "RAM Guardrails"). Kiểm RAM trống trước khi chạy bộ test lớn bằng `scripts/ram-guard.ps1` (Windows, mặc định cần ≥ 4 GB trống và tải RAM ≤ 80%, `scripts/ram-guard.ps1:2-5`) hoặc `cargo run -p liva-tools -- doctor` (`crates/liva-tools/src/main.rs#DoctorArgs`). Không script npm hay job CI nào gọi hai công cụ này; chạy tay.

| Mục tiêu | Lệnh | Có trong CI |
|---|---|---|
| Test lõi (unit + harness) | `cargo test -p liva-native-core -j 2 -- --test-threads 2` | Có (Windows) |
| Chỉ test đơn vị của lõi | `cargo test -p liva-native-core --lib -j 2 -- --test-threads 2` | — |
| Chỉ harness tích hợp | `cargo test -p liva-native-core --test harness -j 2 -- --test-threads 2` | — |
| Test vỏ Tauri | `cargo test -p liva-desktop -j 2 -- --test-threads 2` | Có (Windows) |
| Test `liva-cua` | `cargo test -p liva-cua -j 2 -- --test-threads 2` | Có (Windows — đã chạy xanh trên PR thật, xem §5) |
| Test `liva-storage` / `liva-llm` | `cargo test -p <crate> -j 2 -- --test-threads 2` | **Không** |
| Đo `llm turn` nhiều lượt với model thật (token dùng lại, `prefill_ms`, `wall_ms`; kịch bản A: cùng hội thoại, B: hội thoại mới) | `node scripts/llm-turn-bench.mjs --bin target/debug/liva-native-core --turns 6` (thêm `--json`, `--timeout-s`; thoát 2 nếu không có model). Số đo mẫu ở [Harness §8](../01-kien-truc/05-harness-va-system-prompt.md#8-kv-prefix-warm-up-và-tái-sử-dụng) | **Không** (cần model thật) |
| Test của chính script đo trên | `node --test scripts/llm-turn-bench.test.mjs` (không có script npm; kiểm bộ đọc dòng log, không cần model) | **Không** |
| Kiểm biên dịch workspace | `cargo check --workspace -j 2` | Có |
| Module `experimental` | `cd liva-native-core; cargo check --all-targets --features experimental` | Có |
| Clippy | `cd liva-native-core; cargo clippy --all-targets -- -D warnings` | Có |
| Định dạng Rust | `cargo fmt --all -- --check` | Có |
| Giấy phép, lỗ hổng, nguồn crate | `cargo deny check -W unmaintained -W unsound advisories licenses sources` | Có |
| Kiểu TypeScript/Vue | `cd liva-ui; npx vue-tsc --noEmit -p tsconfig.app.json` | Có |
| Test giao diện + độ phủ | `npm run test:coverage -w liva-ui` | Có |
| ESLint | `cd liva-ui; npx eslint . --max-warnings 0 --no-warn-ignored` | Có |
| Bộ gom độ trễ lượt thoại | `npm run test:voice-turn` | Có |
| Cổng dấu xung đột git | `npm run test:conflict-markers` (`package.json:67`) | Có |
| Kiểm cấu hình bộ cài & CSP `setup.html` | `npm run check:installer` (`package.json` gốc) | Có (từ K83) |
| Unit test bộ kiểm bộ cài (3 tệp: cấu hình, VC++ runtime, DLL PE) | `npm run test:installer` (`package.json` gốc) | Có (từ K83) |
| Hợp đồng ai-devkit + actionlint | `npm run devkit:lint` (`package.json:51`) | Có |
| Lỗ hổng npm | `npm audit --audit-level=high` | Có |
| Đầu-cuối qua stdin | `cargo build --bin liva-native-core -j 2`, rồi `npm run e2e:gateway` (chạy `scripts/e2e-gateway-ci.mjs`) | Có (bản debug) |
| Đánh giá chất lượng trả lời model thật (N80 / K44) | `node scripts/eval-lyra.mjs --release --trials 3` (thêm `--bin`, `--temperature`, `--group`, `--json`; thoát 2 nếu không có model) | **Không** (cần model thật) |
| Unit test hàm chấm eval Lyra | `node --test scripts/eval/graders.test.mjs` (không cần model/binary) | **Không** |
| Đánh giá truy hồi bộ nhớ tiếng Việt nhiều phiên (K50 — 60 kịch bản / 5 nhóm LongMemEval trên `data/eval/memory_vi.json`, đi đúng đường `search_hybrid_vectors` + `recall_filter`) | `cargo test -p liva-native-core --test harness memory_eval -- --nocapture` (phần schema + NC chạy không cần model; đặt `LIVA_EMBEDDING_MODEL_DIR` để đo `recall@1/3/5` & `p50/p95` trên model `e5` thật, thêm `LIVA_EVAL_TOKENIZER_GGUF` để đếm token GGUF `vocab_only`, và `LIVA_MEMORY_EVAL_REQUIRE_LIVE=1` để buộc có model) | Có (phần CI không model chạy trong harness; phần `e5` sống tự bỏ qua nếu runner thiếu model) |
| Đầu-cuối nội dung TTS & vision với model thật (G3.7) | `npm run e2e:live-models` (debug) hoặc `npm run e2e:live-models:release` (`--release`, hỗ trợ `--bin`, `--cwd`, `--vision-image`, `--vision-expect`, `--require-live`, `--json`; chạy `scripts/e2e-live-models.mjs`) | Có (bấm tay / theo lịch ở `.github/workflows/e2e-live-models.yml`; không chạy trên PR) |
| Unit test của script `e2e-live-models.mjs` | `npm run test:e2e-live-models` (chạy `node --test scripts/e2e-live-models.test.mjs`, không cần model/binary) | Có (trong `.github/workflows/e2e-live-models.yml`) |
| Tài liệu | `node scripts/docs-check.mjs --strict-stale=docs/01-kien-truc,docs/02-thanh-phan` | Có |
| Trích dẫn mã nguồn | `node scripts/docs-citations.mjs --max-unchecked=207` (= `npm run docs:cite`, `package.json:42`) | Có |

`npm run docs:check` (script `docs:check` trong `package.json` gốc) chạy thêm các test Node của script tài liệu nhưng gọi `docs-check.mjs` **không** có `--strict-stale`, nên kết quả có thể xanh trong khi CI đỏ. Muốn tái hiện CI thì dùng đúng lệnh trong bảng.

## 3. Workflow `test.yml` — 4 job

Kích hoạt khi push hoặc mở PR vào `main` (file còn liệt kê `master`, nhánh này không tồn tại) (`.github/workflows/test.yml:3-7`). Khối `concurrency` ở đầu workflow (`.github/workflows/test.yml:9-11`) tự huỷ lượt chạy cũ của cùng một PR khi có commit mới (`cancel-in-progress` chỉ bật cho sự kiện `pull_request`; trên `main` đặt `false` để không huỷ lượt đang chạy, còn lượt đang chờ có thể bị lượt mới hơn thay theo ngữ nghĩa `concurrency` của GitHub). Ba job đầu chạy song song trên `ubuntu-latest`; job Windows chỉ chạy khi cả ba xanh (`.github/workflows/test.yml:181`).

```
lint-and-docs (ubuntu) ─┐
web-and-ui    (ubuntu) ─┼──► native-core-and-tauri (windows)
rust-check    (ubuntu) ─┘
```

| Job | Các bước theo thứ tự | Nguồn |
|---|---|---|
| `lint-and-docs` | checkout đủ lịch sử → cài Rust theo bản ghim → kiểm `rustc --version` khớp `rust-toolchain.toml` → `docs-check --strict-stale=docs/01-kien-truc,docs/02-thanh-phan` → `docs-citations --max-unchecked=207` → `npm ci` → `npm run devkit:lint` (gồm actionlint) → `npm audit --audit-level=high` → `cargo fmt --all -- --check` → `npm run test:voice-turn` → `npm run test:conflict-markers` → `node --test scripts/eval/graders.test.mjs` → `npm run check:installer` → `npm run test:installer` → ESLint trong `liva-ui` | `.github/workflows/test.yml:14-74` |
| `web-and-ui` | `npm ci` → `vue-tsc --noEmit -p tsconfig.app.json` → `npm run test:coverage -w liva-ui` → build `liva-ui`, `liva-desktop`, `liva-mobile-client` → `check-ui-dist` → typecheck và test `obsidian-llm-wiki` | `.github/workflows/test.yml:76-113` |
| `rust-check` | cài thư viện hệ thống Linux bằng `apt-get` (GTK/WebKitGTK cho Tauri, ALSA, PipeWire/libspa, gbm/drm/wayland/dbus cho `xcap`, clang) → cài `cargo-deny` → `cargo deny check …` → `cargo check --workspace -j 2` → `cargo clippy --all-targets -- -D warnings` trong `liva-native-core` → `cargo check --all-targets --features experimental` → Clippy & `cargo test --test cup_audio_route` với `--features test-voice-hooks` → `cargo test -p liva-core-types -p liva-storage -p liva-llm -p liva-tools` | `.github/workflows/test.yml:129-198` |
| `native-core-and-tauri` | `LIBCLANG_PATH`, sccache, `choco install llvm` → `npm ci --ignore-scripts` → build `liva-ui` → `check-ui-dist` → `cargo test -p liva-native-core` → `cargo test -p liva-cua` (bước "Run CUA Tests", đã xanh trên PR thật — xem §5) → `cargo test -p liva-desktop` → `cargo check -p liva-desktop` → `cargo build --bin liva-native-core` → `node scripts/e2e-gateway-ci.mjs` | `.github/workflows/test.yml:179-248` |

Bước `npm run test:voice-turn` được thêm vào `lint-and-docs` ở commit `2772cf35` (`.github/workflows/test.yml:60-61`); nó chạy `node --test scripts/voice-turn-latency.test.mjs`. Từ K83 (`QD-CI-INSTALLER-0712`), hai bước `npm run check:installer` và `npm run test:installer` được thêm vào `lint-and-docs` (`.github/workflows/test.yml:66-70`) ngay trên CI của mọi PR để chặn sớm lỗi cấu hình bộ cài và vi phạm CSP trong `liva-ui/public/setup.html` thay vì để lọt tới lịch chạy `release.yml` (vẫn giữ nguyên hai bước này trong `release.yml`).

Phạm vi mà CI **không** phủ:

- Từ K102, test của `liva-core-types`, `liva-storage`, `liva-llm`, `liva-tools` chạy ở bước cuối của `rust-check` (`.github/workflows/test.yml:196-198`). Các crate khác của workspace không có bước test riêng trong `test.yml` ngoài những bước đã liệt kê ở bảng trên (Body Link có workflow riêng `body-link.yml`); `cargo check --workspace` không biên dịch mã test.
- **Bản Rust được ghim** ở `rust-toolchain.toml` (K102): `1.100.1`, bản mà run xanh 48059528761 trên `main` `c5cc194f` in ra. Ba bước "Setup Rust Toolchain" trong `test.yml` dùng `dtolnay/rust-toolchain@1.100.1`; bước kiểm ở `lint-and-docs` đỏ nếu hai chỗ lệch nhau. `release.yml`, `body-link.yml` và `e2e-live-models.yml` vẫn cài `stable` nhưng lệnh `cargo` trong repo theo file ghim (rustup ưu tiên file ghim hơn `rustup default`). Máy dev chưa có `1.100.1` sẽ được rustup tự tải ở lần chạy `cargo` đầu tiên (cần mạng tới `static.rust-lang.org`). Nâng bản: sửa `channel` và ba dòng `uses:` trong cùng một PR.
- Job Windows không có model weights, không cài `espeak-ng`, và checkout không có dữ liệu bị `.gitignore` loại (mục 6).

## 4. Workflow `release.yml`

Kích hoạt khi push tag `v*`, khi chạy tay (`workflow_dispatch`), và hằng tuần lúc 03:00 UTC thứ Hai (`.github/workflows/release.yml:3-9`). Một job trên `windows-latest`:

1. `npm run check:installer` và `npm run test:installer` (chạy `scripts/check-installer-config.test.mjs`, `scripts/stage-vc-runtime.test.mjs` và `scripts/check-dll-deps.test.mjs`).
2. `cargo build --release -j 2` trong `liva-native-core` (bản CPU, không bật `cuda`).
3. `node scripts/e2e-gateway-ci.mjs --release` trên binary release.
4. **Đóng gói runtime VC++ app-local (`QD-VCRT`, phương án A):** `node scripts/stage-vc-runtime.mjs` (`scripts/stage-vc-runtime.mjs#timThuMucRedist`, `scripts/stage-vc-runtime.mjs#danDung`) dò thư mục redist chính thức mới nhất của Visual Studio / VS Build Tools (`VCToolsRedistDir` → `vswhere.exe` → đường dẫn mặc định, bỏ qua `debug_nonredist` và `onecore`) và chép 4 DLL retail x64 (`msvcp140.dll`, `msvcp140_1.dll`, `vcruntime140.dll`, `vcruntime140_1.dll`) vào `liva-desktop/src-tauri/vc-runtime/`, rồi kiểm lại bằng `--verify-staged`. Trong `liva-desktop/src-tauri/tauri.conf.json`, `"vc-runtime": "./"` đặt 4 DLL cạnh `liva-desktop.exe`; `liva-desktop/src-tauri/build.rs#main` tạo sẵn thư mục rỗng và `.gitignore` loại trừ nó để `cargo check --workspace` trên hệ điều hành khác không lỗi và không commit nhầm DLL của Microsoft.
5. `npx tauri build` trong `liva-desktop`.
6. Từ R6-1 (`fac346da`) và C2 (`60c2fbcb`): kiểm tra `target/release/nsis/x64/installer.nsi` đã đóng đúng 4 DLL VC++ vào thư mục gốc `$INSTDIR` (`File /a "/oname=<dll>"`, không phụ thuộc `target/release/$dll` do lỗi `OUT_DIR` 4 tầng của `tauri-build` 2.6.3 trên Cargo 1.100), rồi `node scripts/check-dll-deps.mjs` đọc bảng import PE của `target/release/liva-native-core.exe`, `target/release/liva-desktop.exe` và chính 4 DLL trong `liva-desktop/src-tauri/vc-runtime/` (quét đệ quy cả DLL nằm cạnh chúng) và so với `scripts/dll-allowlist.json`; DLL ngoài danh sách thì bước đỏ. Nhóm `vc-runtime-dong-kem` cho phép đúng 4 DLL retail bộ cài đóng kèm (bản debug `*d.dll` và `webview2loader.dll` vẫn bị chặn); `directml.dll` nằm trong nhóm `windows-he-thong` vì `ort-sys` / ONNX Runtime `ms@1.23.2` chỉ kéo tĩnh ký hiệu `DMLCreateDevice1` (LIVA chạy CPU EP), đã có sẵn trong `System32\DirectML.dll` từ DirectML 1.1.0 trên Windows 10 bản 2004 (Build 19041) trở lên. Chỉ thấy phụ thuộc load-time, không thấy DLL nạp bằng `LoadLibrary`. Theo `QD-VCRT-STATIC`, `liva-desktop/src-tauri/build.rs#main` đặt `static_vc_runtime(false)` để giữ CRT động đồng nhất (tránh mặc định `true` từ `tauri-build` 2.7.6 / `tauri-utils` 2.10.4), và mọi lần nâng `tauri-build` hay `tauri-utils` phải chạy `scripts/check-dll-deps.mjs` trên cả bản debug lẫn bản release.
   - **Bằng chứng CI xanh & quyết định N36 phần (3)–(4) (C23, 02/12/2026):** Run `46639136875` của `release.yml` (`workflow_dispatch`, commit `e599a22e`, `01/12/2026`, `conclusion: success`) kiểm `check-dll-deps.mjs` xanh 100%: `target/release/liva-native-core.exe` cần **38 DLL** (`38/38 [ok]`), `target/release/liva-desktop.exe` cần **39 DLL** (`39/39 [ok]`), 4 DLL VC++ đóng kèm (`msvcp140.dll` 14, `msvcp140_1.dll` 15, `vcruntime140.dll` 6, `vcruntime140_1.dll` 7) đều `[ok]`, 0 DLL ngoài danh sách. Quyết định chính thức từ danh sách thật: (a) **VC++ Redistributable (`vc_redist.x64.exe`) — không yêu cầu người dùng cài thêm**, vì bộ cài đóng kèm app-local 4 DLL retail x64 cạnh `liva-desktop.exe` (`QD-VCRT` phương án A), đã kiểm thực nghiệm trên Windows Sandbox sạch `VC++ ABSENT` cả bản CPU lẫn CUDA (C3b, PR `#51`); (b) **`onnxruntime.dll` — không phải đóng gói**, vì `ort`/`ort-sys` liên kết tĩnh vào hai binary (bỏ `copy-dylibs` ở `8780714a`) và bảng import PE có 0 phụ thuộc `onnxruntime.dll`; (c) riêng bản CUDA (C3/C3b) import tĩnh `nvcuda.dll` (11 ký hiệu Driver API, không delay-load) cùng 3 DLL CUDA 12.8 đóng kèm (`cublas64_12.dll`, `cublasLt64_12.dll`, `cudart64_12.dll`), nên bản phát hành tách riêng bộ cài CPU và CUDA.
7. Kiểm chỉ sinh bộ cài NSIS (không MSI), tạo `SHA256SUMS.txt`, tải bộ cài và binary lõi lên làm artifact.

Nguồn: `.github/workflows/release.yml:16-149` (từ C58, các biến `RUSTC_WRAPPER=sccache`, `SCCACHE_GHA_ENABLED="true"`, `SCCACHE_IDLE_TIMEOUT="0"`, `CARGO_INCREMENTAL="0"` đặt ở cấp job kèm `mozilla-actions/sccache-action@v0.0.11` để bật `ACTIONS_CACHE_SERVICE_V2=on` cho GHA Cache v2).

**Kiểm tra bắt buộc delay-load `nvcuda.dll` cho bản CUDA (C36b, PR `#103` / `58723b3b`, `QD-C36`):**

- **Đọc tách bảng `IMPORT` và `DELAY_IMPORT`:** `scripts/check-dll-deps.mjs#docImportPEChiTiet` đọc riêng thư mục PE `1` (`IMPORT`, nạp tĩnh lúc khởi động) và thư mục PE `13` (`DELAY_IMPORT`, nạp trễ khi gọi lần đầu), rồi `scripts/check-dll-deps.mjs#quetPhuThuoc` giữ cờ `regular` / `delay` tách biệt cho từng DLL (gồm cả các DLL nằm cạnh binary được quét đệ quy).
- **Danh sách chỉ cho phép delay-load & điều kiện trượt:** hằng `scripts/check-dll-deps.mjs#CHI_CHO_DELAY_LOAD` hiện chứa `nvcuda.dll` (thuộc nhóm `driver-nvidia` trong `scripts/dll-allowlist.json`). `scripts/check-dll-deps.mjs#main` thoát mã **`1` (FAIL)** khi gặp bất kỳ DLL nào ngoài allowlist (`[LẠ]`), **hoặc** khi một DLL thuộc `CHI_CHO_DELAY_LOAD` xuất hiện trong bảng `IMPORT` tĩnh (`regular === true`, in nhãn `[PHẢI DELAY-LOAD]`, kể cả khi tên DLL có trong allowlist). Khi `nvcuda.dll` chỉ nằm trong `DELAY_IMPORT`, script in `[ok, delay-load]` và thoát `0`.
- **Vì sao cần delay-load (`QD-C36`):** `nvcuda.dll` đi kèm driver NVIDIA, không có sẵn trên Windows hay trong bộ cài. Nếu `nvcuda.dll` nằm trong bảng `IMPORT` tĩnh, trình nạp PE trên máy không có driver NVIDIA sẽ chấm dứt tiến trình với lỗi `0xC0000135` (`STATUS_DLL_NOT_FOUND`) trước khi vào `main()`; chuyển sang delay-load cho phép binary khởi động tới `main()`, phát hiện không có thiết bị CUDA và tự lùi về chạy CPU sạch.
- **Hai `build.rs` gắn cờ có điều kiện:** cả `liva-native-core/build.rs#main` và `liva-desktop/src-tauri/build.rs#main` đều chỉ phát `cargo:rustc-link-lib=delayimp` và `cargo:rustc-link-arg=/DELAYLOAD:nvcuda.dll` khi **đồng thời** `CARGO_CFG_TARGET_ENV == "msvc"` và có biến môi trường `CARGO_FEATURE_CUDA` (kèm `cargo:rerun-if-env-changed=CARGO_FEATURE_CUDA`), không tác động tới bản CPU hay Linux/macOS.
- **Giới hạn phạm vi CI & bằng chứng thực nghiệm:** job Windows của `test.yml` và `release.yml` build bản **không bật feature `cuda`** (bước 2 ở trên), nên CI không chạy nhánh `/DELAYLOAD:nvcuda.dll` trên binary CUDA thật (chỉ chạy bộ unit test PE tổng hợp `scripts/check-dll-deps.test.mjs` qua `npm run test:installer`). Bằng chứng kiểm chứng trên binary CUDA thật và Windows Sandbox sạch không có `nvcuda.dll` nằm ở PR `#103` (`58723b3b`) và báo cáo C36b (`test_runs/liva-case_C36b_report.md` trên hub).

**Quy trình đóng gói bộ cài Windows CUDA thủ công (Lối C, `QD-SANG-0712` / `QD-C36`):**

- **Vì sao giữ đóng gói CUDA thủ công trên máy phát hành Windows (`WIN1`) thay vì thêm job CI:**
  - Không dùng runner tự host (`self-hosted`) chừng nào kho `DuongNAD/LIVA` ở chế độ công khai (`PUBLIC`) do rủi ro thực thi mã tuỳ ý từ PR ngoài lên máy cá nhân và mạng LAN.
  - Chưa thêm job cài CUDA Toolkit trên runner `windows-latest` vì dung lượng đỉnh biên dịch multi-arch CUDA sát trần `~14 GB` đĩa trống của runner, thời gian biên dịch `nvcc` 9 kiến trúc trên 4 vCPU dài (`~60–95 phút`), và image `windows-2025-vs2026` dùng MSVC VC145 có rủi ro tương thích `nvcc` CUDA 12.8.
- **SOP 5 bước bắt buộc khi cắt bản phát hành `vX.Y.Z` (trên máy Windows có CUDA Toolkit 12.8+ và VS Build Tools):**
  1. **Tạo worktree sạch đúng tag `vX.Y.Z` và để trống `CUDAARCHS`:**
     ```powershell
     git fetch origin --tags
     git worktree add E:\teamwork_projects\release-cuda-vX.Y.Z vX.Y.Z
     Set-Location E:\teamwork_projects\release-cuda-vX.Y.Z
     Remove-Item Env:CUDAARCHS -ErrorAction SilentlyContinue
     ```
     *Bắt buộc để trống `CUDAARCHS`* để `llama-cpp-sys-2` biên dịch đủ dải kiến trúc phát hành (`sm_50`–`sm_120a`, gồm RTX 30xx `sm_86`, RTX 40xx `sm_89`, RTX 50xx `sm_120a`; xem `liva-desktop/src-tauri/Cargo.toml:25-37`).
  2. **Kiểm tiền điều kiện & dàn dựng trước DLL runtime:**
     ```powershell
     npm ci
     npm run check:installer
     npm run test:installer
     node scripts/stage-vc-runtime.mjs
     node scripts/stage-vc-runtime.mjs --verify-staged
     node scripts/stage-cuda-redist.mjs --check
     ```
  3. **Biên dịch & đóng gói NSIS bản CUDA (`--features cuda`):**
     ```powershell
     npm run installer:windows:cuda
     ```
     Lệnh này (script `installer:windows:cuda` ở `package.json` gốc) lần lượt chạy `check:installer`, `scripts/stage-vc-runtime.mjs` (4 DLL VC++ retail), `scripts/stage-cuda-redist.mjs` (3 DLL CUDA 12.8: `cudart64_12.dll`, `cublas64_12.dll`, `cublasLt64_12.dll`, tổng `~752 MB`), `npm run build:ui`, và `npx tauri build -- --features cuda` (kích hoạt `/DELAYLOAD:nvcuda.dll` qua `liva-desktop/src-tauri/build.rs#main`). Nếu phát hành kèm binary gateway bản CUDA độc lập, biên dịch thêm `cargo build --release -j 2 --features cuda` trong `liva-native-core` (kích hoạt `/DELAYLOAD:nvcuda.dll` qua `liva-native-core/build.rs#main`).
  4. **Kiểm chặt `installer.nsi` và bảng import PE bằng `scripts/check-dll-deps.mjs`:**
     - Xác nhận `target/release/nsis/x64/installer.nsi` có đủ 4 DLL VC++ (`msvcp140.dll`, `msvcp140_1.dll`, `vcruntime140.dll`, `vcruntime140_1.dll`) và 3 DLL CUDA (`cudart64_12.dll`, `cublas64_12.dll`, `cublasLt64_12.dll`) đóng vào gốc `$INSTDIR`.
     - Chạy `node scripts/check-dll-deps.mjs` trên `target/release/liva-desktop.exe` (và `target/release/liva-native-core.exe` nếu có), 4 DLL trong `liva-desktop/src-tauri/vc-runtime/` và 3 DLL trong `liva-desktop/src-tauri/cuda-redist/`. Yêu cầu: thoát mã **`0`**, `0` DLL `[LẠ]`, `0` dòng `[PHẢI DELAY-LOAD]`, và `nvcuda.dll` hiển thị **`[ok, delay-load]`**.
  5. **Xuất cặp bộ cài tách biệt, `SHA256SUMS.txt` và smoke test sạch:**
     - Ghép cặp bộ cài CPU từ artifact `release.yml` CI của đúng tag `vX.Y.Z` (`Lyra_<ver>_x64-cpu-setup.exe`) với bộ cài CUDA vừa đóng (`Lyra_<ver>_x64-cuda-setup.exe`) và sinh `SHA256SUMS.txt` bằng `Get-FileHash -Algorithm SHA256`.
     - Chạy smoke test cài đặt & khởi động trên **Windows Sandbox sạch** (không cài sẵn `vc_redist.x64.exe`, không có `nvcuda.dll` để xác nhận tự lùi về CPU sạch, theo bộ script `scripts/u2-sandbox/`), rồi mới đính kèm lên GitHub Release `vX.Y.Z` và gỡ worktree tạm (kèm `node scripts/stage-cuda-redist.mjs --clean` nếu tái dùng).

## 5. Hiện trạng đo được

**Đo ngày 28/11/2026.**

GitHub Actions (`gh run list`, `gh run view`, `gh api`):

- Lần chạy `test.yml` gần nhất trên `main` (01/11/2026, commit `3057d35c`, run 41273522790) đỏ ở cả ba job ubuntu: `lint-and-docs` dừng ở bước "Check Documentation", `web-and-ui` ở "Build Web Clients", `rust-check` ở "Audit Rust Dependencies (cargo-deny)". Job Windows bị bỏ qua.
- `release.yml`: lần chạy định kỳ ngày 02/11 và 09/11 xanh, ngày 16/11 và 23/11 đỏ.
- `main` không có branch protection (API trả "Branch not protected"), nên một commit đỏ vẫn vào được `main`.
- Việc sửa CI làm ở nhánh `fix-ci-red`; lần chạy gần nhất của nhánh đó (run 46103133306, PR #3, sha `b320032f`, 28/11/2026) có ba job ubuntu `success` và job Windows đỏ ở bước "Run Native Core Tests" do một test của `liva-native-core/src/llm/trust_cache.rs` (`test_check_or_verify_artifact_file_lifecycle`) panic. Cập nhật 30/11/2026: nhánh đó đã vào `liva-body` (merge `ac84ac27`, `bead06c8`), nội dung gồm `cfg(windows)` ở `crates/liva-cua` (`976ee526`), clippy sạch ngoài Windows (`b2199abc`), xử lý lỗ hổng `cargo-deny` (`1e985adc`) và `npm audit` (`b320032f`, `aa1886ce`), cài thư viện hệ thống Linux cho job `rust-check` (`b64f3a43`), và bỏ feature `copy-dylibs` của `ort` (`8780714a`, xem `Cargo.toml` gốc: với Cargo từ 1.100, build script của `ort-sys` panic khi sao chép DLL; bản cài NSIS vốn không đóng DLL đó). Test Windows đỏ nói trên được sửa ở T5 (`76321872`: các test chạm cache toàn cục của `trust_cache` giữ chung một khoá). **Cập nhật 30/11/2026 (đóng N1):** PR DuongNAD/LIVA#4 (`liva-body` → `main`), run 46375931995, sha `a53c49fb`: cả 4 job `success` — Lint & Documentation, Web & UI Tests, Rust Workspace Quality, Native Core & Tauri Desktop (Windows). Ba bản sửa trên PR trước khi xanh: `5bc15178` (`cargo deny` bỏ qua RUSTSEC-2026-0620), `d44cfd14` (benchmark normalizer chỉ chạy ở bản release), `a53c49fb` (test của `liva-desktop` thiếu trường `CompletionOutput`). **Giới hạn của bằng chứng:** run đó chạy trên nhánh `liva-body`, **chưa gồm** các việc của `liva-next` (N10b trở đi, N13e, N13f, N20a, N25, N26, G37a…), nên chưa biết DAG có còn xanh sau chúng không; riêng bước "Run CUA Tests" (`9031dced`, N20a) chưa có lần chạy CI nào. **Cập nhật 02/12/2026 (đóng N20 phần a, C24):** trên PR DuongNAD/LIVA#54 (`case/npm-audit-drift` @ `25f2afed`, đã merge `84567934`), run `46813749653`, job `Native Core & Tauri Desktop (Windows)` (`143243500029`, `success`, `46m59s`), bước `Run CUA Tests` (`cargo test -p liva-cua -j 2 -- --test-threads 2`) xanh trọn **357 passed; 0 failed; 2 ignored** (7 binary/doc-test suite); kết quả lặp lại xanh trên các PR thật đã merge sau đó (`#64` run `46827498064`, `#21` run `46828429619`, `#53` run `46828588827`, `#47` run `46827752876`). `main` vẫn không có branch protection.

Chạy tại máy (macOS, không có model, không có `espeak-ng`):

| Lệnh | Kết quả |
|---|---|
| Test đơn vị `liva-native-core` (`--lib`) | 833 đạt |
| Harness `liva-native-core` | 786 đạt / 21 hỏng — phần lớn do thiếu dữ liệu (mục 6); **đo trước T1–T4, chưa đo lại** |
| `liva-ui` Vitest | 57 tệp / 625 test đạt; độ phủ 72,49% câu lệnh / 60,01% nhánh |
| `cargo clippy -- -D warnings` cho cả workspace | Hỏng: 20 lỗi trong `crates/liva-cua` (import chỉ dùng trong khối `cfg(windows)`); **đã sửa ở `976ee526`, chưa đo lại bằng lệnh này** |

Các số trong hai bảng trên là số của ngày 28/11/2026, trước các commit T1–T5 và fix-ci-red; chưa được chạy lại trong đợt cập nhật 30/11/2026 nên không có số mới để ghi.

## 6. Hạn chế đã biết

- **[MỘT PHẦN]** Một số test trong harness cần dữ liệu không có trong repo. Từ T1–T4 (`815fc94d`, `9d078e90`, `c3c64db1`, `cf54773b`, 30/11/2026) các test của từ đánh thức (`liva-native-core/tests/wake_empirical_benchmark.rs`, `wake_empirical_edge_cases.rs`, `wake_stress_boundary.rs`), của `espeak-ng` và VieNeu (`m1_voice_pipeline_empirical_challenge.rs`, `m2_memory_idle_adversarial_challenge.rs`), của `artifact_trust` (ca symlink) và của `routellm`, benchmark, SQLite pragmas tự bỏ qua khi thiếu model, corpus hay binary trên macOS; chưa chạy lại cả bộ để đếm số test còn hỏng. Trước đó (đo 28/11/2026) chúng **hỏng hẳn** (assert/panic, không bỏ qua) khi thiếu. Mô tả dưới đây là hiện trạng trước T1–T4, chưa kiểm lại từng test: `data/wake-enrollment/` và `data/benchmarks/` bị `.gitignore` loại, cùng tệp `models/vieneu/*.npz`. Ví dụ `liva-native-core/tests/wake_empirical_benchmark.rs#benchmark_2a_standalone_short_human_voice_clips` assert tệp WAV tồn tại; `liva-native-core/tests/stt_latency_bench.rs#bench_parakeet_first_chunk_latency_budget` đọc `data/benchmarks/fleurs-vi/audio/`. Một số test TTS cần `espeak-ng` trên `PATH`. Trên checkout sạch các test này sẽ đỏ, kể cả trong job Windows của CI vì checkout ở đó cũng không có các tệp trên.
- **[THIẾU]** CI không chạy test của `liva-storage`, `liva-llm`, `liva-tools`, `liva-core-types`.
- **[OK]** Bước `cargo test -p liva-cua -j 2 -- --test-threads 2` (N20 phần a) đã chạy xanh trên PR thật (PR `#54` run `46813749653`, **357 passed; 0 failed; 2 ignored**; lặp lại xanh ở `#64` `46827498064`, `#21` `46828429619`, `#53` `46828588827`, `#47` `46827752876`), đóng hàng N20 (C24, 02/12/2026).
- **[OK / C46]** Các lệnh cần model sống (G3.7 đuôi) đã có workflow bấm tay & theo lịch `.github/workflows/e2e-live-models.yml` (chạy unit test + `e2e-gateway-ci.mjs` cho chat/`llm:embed` + `e2e-live-models.mjs` cho TTS/`vision:ask`, bỏ qua sạch trên runner không có model và không chạy trên PR) và đã được kiểm nội dung thật trên Windows WIN1 với binary thật + model thật (`gemma-4-E4B` + `mmproj` + `VieNeu` 48 kHz / `Piper` 22,05 kHz + `embedding`, kèm đối chứng âm `--vision-expect` trượt `exit 1`). Trên GitHub-hosted runner không có GPU/weights, workflow chỉ kiểm build + unit test + phần không cần model; kiểm model sống đầy đủ cần runner `self-hosted` hoặc chạy cục bộ với `--require-live`.
- **[THIẾU]** Không có branch protection trên `main`; CI chỉ báo, không chặn.
- **[MỘT PHẦN]** Clippy `-D warnings` ngoài Windows: 20 lỗi ở `crates/liva-cua` (đo 28/11/2026 trên macOS) đã được sửa bằng `cfg(windows)` ở `976ee526`, và `b2199abc` xử lý lỗi clippy riêng của Linux; thân các commit N13c, N18, N19, N22a ghi `rust/clippy=ok`. Chưa có lần chạy `rust-check` trên CI sau các commit này, và chưa đo lại trên Windows.
- **[MỘT PHẦN]** Build Windows phụ thuộc phiên bản Cargo: với Cargo từ 1.100, `ort-sys` (rc.11) panic vì build script tìm sai thư mục `target`; workspace tắt feature `copy-dylibs` của `ort` để tránh (xem chú thích ở `Cargo.toml` gốc, `8780714a`). Hệ quả: build không sao chép `DirectML.dll` cạnh binary; bộ cài NSIS vốn không đóng DLL đó (ứng dụng dùng `System32\DirectML.dll`, theo chú thích trong `Cargo.toml`).
- **Liên kết `synchronization.lib` trên Windows MSVC (QD-WAITONADDRESS, `rust-lang/rust#165915`):** Từ Rust 1.100, `std` phân giải `WaitOnAddress`/`WakeByAddress*` theo thứ tự thư viện import trên dòng lệnh `link.exe`. Vì `liva-desktop` kéo theo `windows_x86_64_msvc` 0.36.1 (qua `tauri-plugin-stronghold` → `stronghold-runtime` 2.0.1) có `windows.lib` ánh xạ nhầm ba hàm này vào `vertdll.dll`, nếu `windows.lib` thắng thì binary sập `0xc0000005` ngay lần park luồng đầu tiên. `liva-desktop/src-tauri/build.rs#main` phát `cargo:rustc-link-lib=synchronization` (đưa `synchronization.lib` lên đầu dòng lệnh `link.exe`) kèm ba cờ `cargo:rustc-link-arg=/INCLUDE:__imp_WaitOnAddress`, `/INCLUDE:__imp_WakeByAddressSingle`, `/INCLUDE:__imp_WakeByAddressAll` trên x64/arm64 MSVC (để `link.exe` giải quyết ngay ba ký hiệu từ `synchronization.lib` trước khi đọc tới `libstd.rlib` và `windows.lib` 0.36.1; chỉ phát `rustc-link-lib` mà không có `/INCLUDE` vẫn sập trên `rustc 1.100.1`). Từ K102, toolchain được ghim ở `1.100.1` (`rust-toolchain.toml`), nên khi nâng bản phải kiểm lại lỗi này trên job Windows; theo dõi `rust-lang/rust#165915` để gỡ khi upstream đã vá.
- **[THIẾU]** `npm run test:e2e` dùng gateway WebSocket đã xoá; kiểm thử đầu-cuối còn sống là `npm run e2e:gateway`.
- **Chạy e2e hay đo `llm turn` với model thật trên máy không phải Windows phải đổi tạm cấu hình.** `data/liva-config.json` đặt `ai.localModelsDir` là `E:\AI_Models` (cũng là `DEFAULT_MODELS_DIR` ở `liva-native-core/src/paths.rs`), và lõi đọc vị trí model chat từ file đó; grep `LIVA_MODELS_DIR` và `MODELS_DIR` trong `*.rs`, `*.mjs` không thấy biến môi trường nào ghi đè. Ngày 30/11/2026 trên macOS phải tạm đổi `ai.localModelsDir` sang thư mục chứa model rồi trả lại sau khi đo (ghi theo lời người điều phối, chưa dựng lại trong đợt này).
- **macOS ghi file `._<tên>` (metadata AppleDouble) cạnh model trên ổ exFAT.** Quan sát ngày 30/11/2026 với model nằm trên SSD ngoài: vô hại với việc chạy, xoá được bằng `dot_clean`.
- **Đường dẫn DB của `trust_cache` đã được sửa ở M18 (`e34b1cf9`):** `liva-native-core/src/llm/trust_cache.rs` nay dùng `liva-native-core/src/paths.rs#database_path` thay vì `data/db.sqlite` cố định (ghi chú cũ về `data/db.sqlite` không còn đúng ở `9310d97b`).
- **Ghim `overrides.tar` lên `8.0.5` để vượt cổng `npm audit --audit-level=high` (C20, `QD-LEAD-HANDOFF`).** Nếu `gitnexus` hay `@ladybugdb/core` cài lỗi `dest.on is not a function` (khi phải build addon native từ mã nguồn qua `lib/downloader.js` của `cmake-js`, dòng 86–87), nguyên nhân là `overrides.tar` đang ghim `8.0.5`; gỡ ghim khi `cmake-js` hỗ trợ `tar` 8.

## Liên quan

- [03-huong-dan-phat-trien-va-debug.md](./03-huong-dan-phat-trien-va-debug.md) — dựng môi trường, build và log
- [05-sao-luu-va-xu-ly-su-co.md](./05-sao-luu-va-xu-ly-su-co.md) — sao lưu và xử lý sự cố
- [../02-thanh-phan/01-liva-native-core.md](../02-thanh-phan/01-liva-native-core.md) — crate lõi và bộ test của nó
- [../02-thanh-phan/05-liva-cua.md](../02-thanh-phan/05-liva-cua.md) — crate `liva-cua`
- [../README.md](../README.md) — quy ước tài liệu và hai gate tài liệu
