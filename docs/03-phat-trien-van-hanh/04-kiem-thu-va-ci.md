---
title: "Kiểm thử tự động và CI"
updated: 2026-11-28
commit: 2772cf35
stale-ok: 7e434c21
status: living
covers:
  - .github/workflows/test.yml
  - .github/workflows/release.yml
  - liva-native-core/tests/harness.rs
  - liva-native-core/Cargo.toml
  - crates/liva-cua/Cargo.toml
  - package.json
  - scripts/e2e-gateway-ci.mjs
---

# Kiểm thử tự động và CI

Tài liệu này mô tả cách tổ chức kiểm thử trong repo, lệnh chạy tại máy, và hai workflow GitHub Actions (`test.yml`, `release.yml`) đúng như file cấu hình hiện tại. Điểm cần biết trước: CI được định nghĩa đầy đủ nhưng lần chạy gần nhất trên `main` đỏ ở cả ba job ubuntu, và `main` không có branch protection nên CI không chặn merge (mục 5).

## 1. Cách tổ chức kiểm thử

**Kiểm thử đơn vị** nằm cùng file mã nguồn trong khối `#[cfg(test)]`, ví dụ bộ test lượt nói trong `liva-native-core/src/webrtc/turn_taking.rs#tests` và test của cây tiền tố `FactTrie` (`crates/liva-storage/src/lib.rs#FactTrie::search`) trong khối `#[cfg(test)]` cuối cùng file. Hàng đợi ưu tiên của actor LLM (`crates/liva-llm/src/actor.rs#PriorityQueue::push`) không có test trong file; nó được kiểm ở `crates/liva-llm/tests/actor_tests.rs`.

**Kiểm thử tích hợp** — mỗi crate tổ chức khác nhau:

| Crate | Cách tổ chức | Nguồn |
|---|---|---|
| `liva-native-core` | `autotests = false`, đúng một target `harness`. `tests/harness.rs` gom 7 module suite (storage, llm, voice, vision, agent, security, adversarial); mỗi suite kéo các tệp `tests/*.rs` vào bằng `#[path]` | `liva-native-core/Cargo.toml:7`, `liva-native-core/Cargo.toml:137-139`, `liva-native-core/tests/harness.rs:10-29` |
| `liva-cua` | `autotests = false`, 5 target: `cua_harness`, `perception_tests`, `som_perception_challenge`, `execution_profile_tests`, `adb_driver_tests` | `crates/liva-cua/Cargo.toml:38-56` |
| `liva-storage`, `liva-llm` | Để `autotests` mặc định: mỗi tệp trong `tests/` là một target riêng (6 tệp mỗi crate) | thư mục `crates/liva-storage/tests/`, `crates/liva-llm/tests/` |

Lý do gom target trong `liva-native-core` là giảm số lần liên kết và dung lượng `target/`; mức tiết kiệm chưa được đo.

**Kiểm thử đầu-cuối** **[OK]** (được gọi ở bước cuối job Windows của CI) — `scripts/e2e-gateway-ci.mjs` khởi động binary `liva-native-core` thật, giữ stdin mở, dùng DB trong bộ nhớ (`scripts/e2e-gateway-ci.mjs:69`) và kiểm **nội dung** câu trả lời qua IPC stdin/stdout. Không có model thì `chat:completion` phải trả lỗi "No model loaded"; có model thì kiểm thêm câu trả lời thật. Thoát 1 nếu một mục trượt.

**Kiểm thử giao diện** — Vitest trong `liva-ui` (`npm run test`, `npm run test:coverage`).

## 2. Lệnh chạy tại máy

Quy tắc dự án: chạy tuần tự, luôn `-j 2` và `-- --test-threads 2` (`AGENTS.md`, mục "RAM Guardrails"). Kiểm RAM trống trước khi chạy bộ test lớn bằng `scripts/ram-guard.ps1` (Windows, mặc định cần ≥ 4 GB trống và tải RAM ≤ 80%, `scripts/ram-guard.ps1:2-5`) hoặc `cargo run -p liva-tools -- doctor` (`crates/liva-tools/src/main.rs#DoctorArgs`). Không script npm hay job CI nào gọi hai công cụ này; chạy tay.

| Mục tiêu | Lệnh | Có trong CI |
|---|---|---|
| Test lõi (unit + harness) | `cargo test -p liva-native-core -j 2 -- --test-threads 2` | Có (Windows) |
| Chỉ test đơn vị của lõi | `cargo test -p liva-native-core --lib -j 2 -- --test-threads 2` | — |
| Chỉ harness tích hợp | `cargo test -p liva-native-core --test harness -j 2 -- --test-threads 2` | — |
| Test vỏ Tauri | `cargo test -p liva-desktop -j 2 -- --test-threads 2` | Có (Windows) |
| Test `liva-storage` / `liva-llm` / `liva-cua` | `cargo test -p <crate> -j 2 -- --test-threads 2` | **Không** |
| Kiểm biên dịch workspace | `cargo check --workspace -j 2` | Có |
| Module `experimental` | `cd liva-native-core; cargo check --all-targets --features experimental` | Có |
| Clippy | `cd liva-native-core; cargo clippy --all-targets -- -D warnings` | Có |
| Định dạng Rust | `cargo fmt --all -- --check` | Có |
| Giấy phép, lỗ hổng, nguồn crate | `cargo deny check -W unmaintained -W unsound advisories licenses sources` | Có |
| Kiểu TypeScript/Vue | `cd liva-ui; npx vue-tsc --noEmit -p tsconfig.app.json` | Có |
| Test giao diện + độ phủ | `npm run test:coverage -w liva-ui` | Có |
| ESLint | `cd liva-ui; npx eslint . --max-warnings 0 --no-warn-ignored` | Có |
| Bộ gom độ trễ lượt thoại | `npm run test:voice-turn` | Có |
| Hợp đồng ai-devkit + actionlint | `npm run devkit:lint` (`package.json:49-50`) | Có |
| Lỗ hổng npm | `npm audit --audit-level=high` | Có |
| Đầu-cuối qua stdin | `cargo build --bin liva-native-core -j 2`, rồi `npm run e2e:gateway` (chạy `scripts/e2e-gateway-ci.mjs`) | Có (bản debug) |
| Tài liệu | `node scripts/docs-check.mjs --strict-stale=docs/01-kien-truc,docs/02-thanh-phan` | Có |
| Trích dẫn mã nguồn | `node scripts/docs-citations.mjs --max-unchecked=207` (= `npm run docs:cite`, `package.json:40`) | Có |

`npm run docs:check` (script `docs:check` trong `package.json` gốc) chạy thêm các test Node của script tài liệu nhưng gọi `docs-check.mjs` **không** có `--strict-stale`, nên kết quả có thể xanh trong khi CI đỏ. Muốn tái hiện CI thì dùng đúng lệnh trong bảng.

## 3. Workflow `test.yml` — 4 job

Kích hoạt khi push hoặc mở PR vào `main` (file còn liệt kê `master`, nhánh này không tồn tại) (`.github/workflows/test.yml:3-7`). Ba job đầu chạy song song trên `ubuntu-latest`; job Windows chỉ chạy khi cả ba xanh (`.github/workflows/test.yml:138`).

```
lint-and-docs (ubuntu) ─┐
web-and-ui    (ubuntu) ─┼──► native-core-and-tauri (windows)
rust-check    (ubuntu) ─┘
```

| Job | Các bước theo thứ tự | Nguồn |
|---|---|---|
| `lint-and-docs` | checkout đủ lịch sử → `docs-check --strict-stale=docs/01-kien-truc,docs/02-thanh-phan` → `docs-citations --max-unchecked=207` → `npm ci` → `npm run devkit:lint` (gồm actionlint) → `npm audit --audit-level=high` → `cargo fmt --all -- --check` → `npm run test:voice-turn` → ESLint trong `liva-ui` | `.github/workflows/test.yml:10-61` |
| `web-and-ui` | `npm ci` → `vue-tsc --noEmit -p tsconfig.app.json` → `npm run test:coverage -w liva-ui` → build `liva-ui`, `liva-desktop`, `liva-mobile-client` → typecheck và test `obsidian-llm-wiki` | `.github/workflows/test.yml:63-95` |
| `rust-check` | cài `cargo-deny` → `cargo deny check …` → `cargo check --workspace -j 2` → `cargo clippy --all-targets -- -D warnings` trong `liva-native-core` → `cargo check --all-targets --features experimental` | `.github/workflows/test.yml:97-134` |
| `native-core-and-tauri` | `LIBCLANG_PATH`, sccache, `choco install llvm` → `npm ci` → build `liva-ui` → `cargo test -p liva-native-core` → `cargo test -p liva-desktop` → `cargo check -p liva-desktop` → `cargo build --bin liva-native-core` → `node scripts/e2e-gateway-ci.mjs` | `.github/workflows/test.yml:136-194` |

Bước `npm run test:voice-turn` được thêm vào `lint-and-docs` ở commit `2772cf35` (`.github/workflows/test.yml:56-57`); nó chạy `node --test scripts/voice-turn-latency.test.mjs`.

Phạm vi mà CI **không** phủ:

- Test của `liva-storage`, `liva-llm`, `liva-cua`, `liva-tools`, `liva-core-types` không được chạy; `cargo check --workspace` không biên dịch mã test.
- Job Windows không có model weights, không cài `espeak-ng`, và checkout không có dữ liệu bị `.gitignore` loại (mục 6).

## 4. Workflow `release.yml`

Kích hoạt khi push tag `v*`, khi chạy tay (`workflow_dispatch`), và hằng tuần lúc 03:00 UTC thứ Hai (`.github/workflows/release.yml:3-9`). Một job trên `windows-latest`:

1. `npm run check:installer` và `npm run test:installer`.
2. `cargo build --release -j 2` trong `liva-native-core` (bản CPU, không bật `cuda`).
3. `node scripts/e2e-gateway-ci.mjs --release` trên binary release.
4. `npx tauri build` trong `liva-desktop`, kiểm chỉ sinh bộ cài NSIS (không MSI), tạo `SHA256SUMS.txt`, tải bộ cài và binary lõi lên làm artifact.

Nguồn: `.github/workflows/release.yml:38-108`.

## 5. Hiện trạng đo được

**Đo ngày 28/11/2026.**

GitHub Actions (`gh run list`, `gh run view`, `gh api`):

- Lần chạy `test.yml` gần nhất trên `main` (01/11/2026, commit `3057d35c`, run 41273522790) đỏ ở cả ba job ubuntu: `lint-and-docs` dừng ở bước "Check Documentation", `web-and-ui` ở "Build Web Clients", `rust-check` ở "Audit Rust Dependencies (cargo-deny)". Job Windows bị bỏ qua.
- `release.yml`: lần chạy định kỳ ngày 02/11 và 09/11 xanh, ngày 16/11 và 23/11 đỏ.
- `main` không có branch protection (API trả "Branch not protected"), nên một commit đỏ vẫn vào được `main`.
- Việc sửa CI đang được làm ở nhánh riêng.

Chạy tại máy (macOS, không có model, không có `espeak-ng`):

| Lệnh | Kết quả |
|---|---|
| Test đơn vị `liva-native-core` (`--lib`) | 833 đạt |
| Harness `liva-native-core` | 786 đạt / 21 hỏng — phần lớn do thiếu dữ liệu (mục 6) |
| `liva-ui` Vitest | 57 tệp / 625 test đạt; độ phủ 72,49% câu lệnh / 60,01% nhánh |
| `cargo clippy -- -D warnings` cho cả workspace | Hỏng: 20 lỗi trong `crates/liva-cua` (import chỉ dùng trong khối `cfg(windows)`) |

`liva-native-core` phụ thuộc `liva-cua` (`liva-native-core/Cargo.toml:15`), nên bước clippy trên ubuntu của `rust-check` nhiều khả năng gặp cùng lỗi; chưa xác minh trên CI vì job đã dừng ở bước cargo-deny.

## 6. Hạn chế đã biết

- **[MỘT PHẦN]** Một số test trong harness cần dữ liệu không có trong repo và **hỏng hẳn** (assert/panic, không bỏ qua) khi thiếu: `data/wake-enrollment/` và `data/benchmarks/` bị `.gitignore` loại, cùng tệp `models/vieneu/*.npz`. Ví dụ `liva-native-core/tests/wake_empirical_benchmark.rs#benchmark_2a_standalone_short_human_voice_clips` assert tệp WAV tồn tại; `liva-native-core/tests/stt_latency_bench.rs#bench_parakeet_first_chunk_latency_budget` đọc `data/benchmarks/fleurs-vi/audio/`. Một số test TTS cần `espeak-ng` trên `PATH`. Trên checkout sạch các test này sẽ đỏ, kể cả trong job Windows của CI vì checkout ở đó cũng không có các tệp trên.
- **[THIẾU]** CI không chạy test của `liva-storage`, `liva-llm`, `liva-cua`, `liva-tools`, `liva-core-types`.
- **[THIẾU]** Không có branch protection trên `main`; CI chỉ báo, không chặn.
- **[MỘT PHẦN]** Clippy `-D warnings` không sạch trên hệ không phải Windows: `crates/liva-cua` có import chỉ dùng trong khối `cfg(windows)` (20 lỗi trên macOS, đo 28/11/2026). Trên Windows chưa đo lại.
- **[THIẾU]** `npm run test:e2e` dùng gateway WebSocket đã xoá; kiểm thử đầu-cuối còn sống là `npm run e2e:gateway`.

## Liên quan

- [03-huong-dan-phat-trien-va-debug.md](./03-huong-dan-phat-trien-va-debug.md) — dựng môi trường, build và log
- [05-sao-luu-va-xu-ly-su-co.md](./05-sao-luu-va-xu-ly-su-co.md) — sao lưu và xử lý sự cố
- [../02-thanh-phan/01-liva-native-core.md](../02-thanh-phan/01-liva-native-core.md) — crate lõi và bộ test của nó
- [../02-thanh-phan/05-liva-cua.md](../02-thanh-phan/05-liva-cua.md) — crate `liva-cua`
- [../README.md](../README.md) — quy ước tài liệu và hai gate tài liệu
