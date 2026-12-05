<!-- gitnexus:start -->
# GitNexus — Code Intelligence

This project is indexed by GitNexus as **LIVA**. Use the GitNexus MCP tools to understand code, assess impact, and navigate safely.

> Index stale? Run `node .gitnexus/run.cjs analyze` from the project root — it auto-selects an available runner. No `.gitnexus/run.cjs` yet? `npx gitnexus analyze` (npm 11 crash → `npm i -g gitnexus`; #1939).

## Always Do

- **MUST run impact analysis before editing any symbol.** Before modifying a function, class, or method, run `impact({target: "symbolName", direction: "upstream"})` and report the blast radius (direct callers, affected processes, risk level) to the user. For unified PDG impact, add `mode: "pdg"` with optional `line: <N>` — it returns statement-level `affectedStatements` over CDG + REACHING_DEF and inter-procedural symbols in `interproceduralByDepth`/`byDepth`; no-layer/degraded PDG results are UNKNOWN-risk notes (`--pdg` layer).
- **MUST run `detect_changes()` before committing** to verify your changes only affect expected symbols and execution flows. For regression review, compare against the default branch: `detect_changes({scope: "compare", base_ref: "main"})`.
- **MUST warn the user** if impact analysis returns HIGH or CRITICAL risk before proceeding with edits.
- When exploring unfamiliar code, use `query({search_query: "concept"})` to find execution flows instead of grepping. It returns process-grouped results ranked by relevance.
- When you need full context on a specific symbol — callers, callees, which execution flows it participates in — use `context({name: "symbolName"})`.
- For security review, `explain({target: "fileOrSymbol"})` lists taint findings (source→sink flows; needs `analyze --pdg`).
- For control/data dependence, `pdg_query({mode: "controls", target: "fileOrSymbol"})` answers "under what condition does X run?" (CDG, incl. guard clauses) and `pdg_query({mode: "flows", target, variable})` traces "where does variable Y flow?" (REACHING_DEF). `--pdg` layer.

## Never Do

- NEVER edit a function, class, or method without first running `impact` on it.
- NEVER ignore HIGH or CRITICAL risk warnings from impact analysis.
- NEVER rename symbols with find-and-replace — use `rename` which understands the call graph.
- NEVER commit changes without running `detect_changes()` to check affected scope.

## Resources

| Resource | Use for |
|----------|---------|
| `gitnexus://repo/LIVA/context` | Codebase overview, check index freshness |
| `gitnexus://repo/LIVA/clusters` | All functional areas |
| `gitnexus://repo/LIVA/processes` | All execution flows |
| `gitnexus://repo/LIVA/process/{name}` | Step-by-step execution trace |

## CLI

| Task | Read this skill file |
|------|---------------------|
| Understand architecture / "How does X work?" | `.claude/skills/gitnexus/gitnexus-exploring/SKILL.md` |
| Blast radius / "What breaks if I change X?" | `.claude/skills/gitnexus/gitnexus-impact-analysis/SKILL.md` |
| Trace bugs / "Why is X failing?" | `.claude/skills/gitnexus/gitnexus-debugging/SKILL.md` |
| Rename / extract / split / refactor | `.claude/skills/gitnexus/gitnexus-refactoring/SKILL.md` |
| Tools, resources, schema reference | `.claude/skills/gitnexus/gitnexus-guide/SKILL.md` |
| Index, status, clean, wiki CLI commands | `.claude/skills/gitnexus/gitnexus-cli/SKILL.md` |

<!-- gitnexus:end -->

# Start here — what to work on

- **Open work: [`docs/04-ke-hoach/01-lo-trinh.md`](docs/04-ke-hoach/01-lo-trinh.md).** Read it before proposing work of your own. It lists the baseline gates to re-measure first (a number that dropped is a regression and outranks everything else), the open items with *verifiable* acceptance conditions, and a "Không làm" list that exists to stop sessions burning time on plausible-looking non-work. Design proposals that are not code yet live next to it (`docs/04-ke-hoach/02-de-xuat-harness-va-prompt.md`), never in the as-built docs. `docs/04-ke-hoach/` is checked by both gates but staleness there only warns.
- The old backlog (`docs/99-luu-tru/bao-cao-lich-su/05-nang-cap-toan-dien.md`, U1–U33, last updated 2026-08-16) and bug-fix roadmap (`03-lo-trinh-sua-loi-va-nang-cap.md`, G0–G4) are frozen history since 2026-11-30: every item was triaged into `01-lo-trinh.md` as open, done or obsolete. Keep their U/G ids when you refer to an item; do not edit the archived files.
- Doc conventions (front-matter schema, `[OK]`/`[MỘT PHẦN]`/`[THIẾU]` labels, the "no invented numbers" rule): [`docs/README.md`](docs/README.md). Both `docs-check.mjs` and `docs-citations.mjs` are CI gates — run them after touching anything under `docs/`, and **pass the same flag CI does** or you will not reproduce its result:
  ```bash
  node scripts/docs-check.mjs --strict-stale=docs/01-kien-truc,docs/02-thanh-phan
  node scripts/docs-citations.mjs --max-unchecked=207
  ```
  Under `docs/01-kien-truc/` and `docs/02-thanh-phan/` a stale doc **fails the build** (the docs restructure `d3f9598` moved the old `docs/03-danh-gia/` into `docs/99-luu-tru/`, which is frozen and unchecked); everywhere else it still only warns. Right after that restructure every citation lived in a frozen doc and `docs-citations` checked **0** of them; since the as-built docs were rewritten it checks the living docs again (measured 2026-11-30: 22 docs, 939 citations, 0 broken). It still skips `docs/99-luu-tru/` and does not recognise `.py` files, so Python citations are checked by hand. Two distinct ways to clear it, and they are not interchangeable: `commit: <sha>` asserts "I reconciled this doc's *content* to that commit"; `stale-ok: <sha>` asserts "I *read the diff* and nothing needs changing." Bumping `commit:` when you changed nothing silences a real warning with a claim that never happened — the failure message prints both options with the sha already filled in.
- Editing files under `docs/` from PowerShell will corrupt them. `Get-Content -Raw` reads UTF-8-without-BOM as codepage 1252 and `Set-Content -Encoding utf8` writes a BOM, so a read-modify-write round-trip double-encodes every Vietnamese character. `docs-check` catches the BOM but **not** the mojibake. Use the Edit tool, or `[System.IO.File]::ReadAllText/WriteAllText` with an explicit `UTF8Encoding($false)`. Tell-tale sign: `git diff --stat` reports roughly as many changed lines as the file has.

# LIVA — Workspace & Runtime Map

- Cargo workspace (root `Cargo.toml`, 10 members): `liva-native-core` (Rust engine — LLM/STT/TTS/agents) + `liva-desktop/src-tauri` (Tauri v2 shell that embeds the core in-process) + `crates/{liva-core-types,liva-storage,liva-llm,liva-tools,liva-cua,liva-body-link,liva-body-sim,liva-cup-bridge}` (the last three implement Body Link v1: wire/TLS 1.3/SPAKE2 protocol crate, `liva-sim` simulator binary, and Raspberry Pi `liva-cup-bridge` daemon). The WebSocket gateway on port 8002 was **deleted** in `f041c08` (2026-09-21, "zero open ports"): the shell talks to the core in-process, the standalone binary speaks JSON lines over **stdin/stdout**, and the only listeners left are opt-in — the OpenAI-compatible HTTP API (`LIVA_OPENAI_PORT`) and the Body Link v1 TLS 1.3 server (`LIVA_CUP_ENABLE`, binding `127.0.0.1:9443` by default unless `LIVA_CUP_BIND` is set). All builds output to the **root** `target\` dir; `liva-native-core\target\` is a stale pre-workspace leftover.
- The frontend is `liva-ui` (Vue 3 + Vite, dev port 5173, multi-page entries `widget.html`, `dashboard.html`, `cup.html`) — Tauri serves the repo-root `liva-ui/dist`, declared as `"frontendDist": "../../liva-ui/dist"` (resolved from `src-tauri/`, so it needs **two** levels up). It read `../liva-ui/dist` until 2026-07-26 — a path that resolves to the non-existent `liva-desktop/liva-ui/dist`, so `tauri build` failed at "Unable to find your web assets" every time. Nobody noticed because no automated job ever ran it (see `release.yml`). `liva-desktop`'s own package.json scripts are vestigial.
- Raspberry Pi 5 cup packaging lives under `deploy/cup/` (`Pi OS Bookworm arm64`): `build-arm64.sh`, `install.sh`/`uninstall.sh`, `liva-cup-bridge.service` (+ optional `mute-button.conf.example`), `kiosk-autostart.sh`/`liva-cup-kiosk.desktop` (serving `http://127.0.0.1:9444/cup.html?profile=pi`), XVF3800 USB audio scripts (`check-pi-audio.sh`, `51-liva-xvf3800-default.lua`), `test-in-container.sh`, `soak.sh`, `README.md`, and `RUNBOOK.md`.
- Full dev run: `npm run dev` (root) → `scripts\start_all.ps1` (frees ports, starts liva-ui, then `tauri dev`). `STARTUP_GUIDE.md` is pre-migration and stale — don't follow it.

# LIVA Native Core — Build & Test Instructions

## Build Commands
- Build Rust core (output lands in root `target\`, not `liva-native-core\target\`):
  ```powershell
  cd liva-native-core
  cargo build            # add --release for release mode
  ```
- GPU builds: `cargo build --features cuda` (or `vulkan`); default is CPU.
- Prerequisites: CMake + LLVM with `LIBCLANG_PATH` set (llama.cpp is compiled from C++ source; CI does `choco install llvm`); Rust ≥ 1.91 (edition 2024). First build is very long — llama-cpp crates are pinned to `opt-level=3` even in dev.
- Runtime shells out to `espeak-ng` (TTS G2P) and `ffmpeg` (Telegram voice) — both must be on PATH.

## Test Commands
- Run standard Rust unit & integration tests:
  ```powershell
  cd liva-native-core
  cargo test
  ```
  `tests\sandbox_stress.rs` and `tests\self_correction_stress.rs` spawn nested `cargo test` subprocesses — slow, not hung.
- CI (`.github\workflows\test.yml`, since `7fdd97b` a **4-job DAG**, triggered only by push/PR to `main`): **lint-and-docs** (ubuntu: `docs-check --strict-stale=docs/01-kien-truc,docs/02-thanh-phan` → `docs-citations --max-unchecked=207` → `npm ci` → `npm run devkit:lint` → `npm audit --audit-level=high` → `cargo fmt --all -- --check` → ESLint) · **web-and-ui** (ubuntu: `vue-tsc --noEmit -p tsconfig.app.json` → `npm run test:coverage -w liva-ui` → build liva-ui/liva-desktop/mobile → vault typecheck + test) · **rust-check** (ubuntu: `cargo deny check -W unmaintained -W unsound advisories licenses sources` → `cargo check --workspace` → clippy `-D warnings` in `liva-native-core` → `--features experimental` check) · **native-core-and-tauri** (windows, needs the other three: `cargo test -p liva-native-core` → `cargo test -p liva-desktop` → `cargo check -p liva-desktop` → build the binary → **`node scripts/e2e-gateway-ci.mjs`**). The DAG had **never run** as of 2026-10-10 (branch `test/perf-threshold-baseline` was 47 commits ahead of `main` with no PR), so treat every job as unverified until a PR runs it — the ubuntu jobs in particular build a Tauri workspace with no `apt` step for webkit2gtk. `crates/liva-cua` tests are not in CI at all. A second workflow `.github\workflows\release.yml` (tag `v*` · manual · weekly) builds `cargo build --release` + `npx tauri build` and re-runs the e2e against the **release** binary — that is the only path where `vision:ask` actually works.
  - **`cargo fmt --all -- --check` IS a hard gate now** (added 2026-08-01). This file previously said "No fmt gate" — that was true until `98efc55` and is the kind of claim to re-read the workflow for rather than trust.
  - **`cargo audit` is a gate, but only vulnerabilities fail it.** Measured 2026-08-01: exit 0 with **22 `unmaintained`/`unsound` warnings** from the Tauri/GTK tree (atk, atk-sys, bincode…). That count drifts as RustSec publishes advisories, so a change in it is not by itself a regression in this repo — check whether the new entry is reachable from LIVA's own code before acting. Confirmed again on 2026-08-04, this time with teeth: `npm audit --audit-level=high` went from 0 to **5 findings (3 high)** in two days with `package-lock.json` untouched, which turned CI red at step 8 of 25 and left the other 17 steps unrun. Proof it was drift and not a regression: stash the whole tree and run it on clean HEAD — also red. Fixed by `npm audit fix` alone (5 semver-compatible bumps, lockfile only, `30349c5`).
  - **Always run `cargo audit` from the workspace root.** Until 2026-08-04 a stale pre-workspace `liva-native-core\Cargo.lock` was still tracked, and running `cargo audit` from inside `liva-native-core\` resolved *that* file instead: **319 crates and a confident "1 vulnerability"** (crossbeam-epoch RUSTSEC-2026-0204), versus **857 crates and 0 vulnerabilities** from the root, which is what CI measures. Same class of leftover as `liva-native-core\target\`. The file is now deleted and gitignored, so that command fails loudly instead (`error: not found: Couldn't load Cargo.lock`) — a legible error rather than a confidently wrong answer, but still a surprise if you are expecting a report.
  - **`docs-check.mjs` also validates `#anchor` links** (added 2026-08-01, §3a). It caught 4 broken anchors on its first run. The slugger has two traps documented in place — `trim()` must run *before* the character-strip, and each space maps to exactly one `-`, no collapsing.
  - **clippy is a HARD gate** (`-- -D warnings`, 0 warnings since 2026-07-22 — journey 80 → 35 via `--fix`, then 35 → 0 by hand with provably-equivalent rewrites; DSP loop rewrites were additionally verified by a seed-42 VieNeu WAV hash, byte-identical. Remaining `#[allow]`s are deliberate with in-place justifications).
  - **Two measurement traps, both of which produced a false all-clear before 2026-07-22 — treat any always-green check as suspect.** (1) Clippy: measure with `--message-format=short` and grep `": warning:"`; the short format prefixes paths with `liva-native-core\src\…`, so a naive `grep '^src/'` reports zero. (2) Typecheck: `liva-ui/tsconfig.json` is a solution-style config (`"files": []` + references), so plain `tsc --noEmit` checks **zero files** — and plain `tsc` can't read `.vue` SFCs either. Always use `vue-tsc --noEmit -p tsconfig.app.json`.
- Run specialized verification/correctness executables:
  ```powershell
  # Voice modules correctness (ASR, TTS, preemption, fade-out safety)
  .\target\debug\verify_round2.exe
  
  # LLM router performance and sliding window pruning
  .\target\debug\router_stress.exe
  
  # Voice engine load benchmark (G2P speed, ASR/TTS throughput, chunk boundaries)
  .\target\debug\voice_stress.exe
  
  # WebRTC streaming duplex pipeline (VAD, preemption latency, session IDs)
  .\target\debug\verify_duplex.exe

  # Vision change-detection benchmark (find_changes on 1920x1080)
  .\target\debug\screen_vision_bench.exe
  ```
  (`verify_integrations.exe` used to be listed here; its source was deleted in `94bc221a`. The full set of binaries is whatever `liva-native-core\src\bin\` holds — check there before running one from memory.)
- **End-to-end check of the real binary over stdin IPC** — the only test that boots the actual core and checks the *content* of its answers (everything else calls `handle_command` in-process with a mock state):
  ```powershell
  cargo build --bin liva-native-core
  node scripts/e2e-gateway-ci.mjs      # --release for the release binary
  ```
  It spawns the core itself with stdin held open (the core exits on EOF) and an in-memory DB. Without model weights (CI) it checks **8** things, including that `chat:completion` answers `No model loaded` instead of echoing the prompt; with the configured GGUF present it waits for the model + warm-up and checks **10**, including a real answer with real token counts. Why content and not just "got a reply": from `f041c08` until 2026-10-10 every chat reply was `"Simulated response to: <the whole prompt>"` with status `ok` — the LLM actor's engine was never loaded — and no test noticed for 19 days.
- **Scripts that still dial the deleted WebSocket gateway are dead** until ported to stdin: `e2e-gateway.mjs`, `e2e-memory.mjs`, `e2e-test-suite.mjs`, `e2e-vieneu-voice.mjs`, `e2e-vision-watch.mjs`, `e2e-wake-probe.mjs`, `examples/gateway-quickstart.mjs`. The memory e2e below is kept for reference — it needs a shared on-disk DB, since `scripts/e2e-memory.mjs` opens the SQLite file itself to assert what was persisted:
  ```powershell
  # Terminal 1
  $env:LIVA_SERVER_PORT="8099"; $env:LIVA_DB_PATH="$env:TEMP\liva-e2e.db"
  .\target\debug\liva-native-core.exe

  # Terminal 2 — same LIVA_DB_PATH
  $env:PORT="8099"; $env:LIVA_DB_PATH="$env:TEMP\liva-e2e.db"
  node scripts/e2e-memory.mjs
  ```
  Verified 2026-07-26: 8/8 on `e2e-gateway.mjs`, 6/6 on `e2e-memory.mjs` (real Qwen3-VL-2B, recall correct across turns *and* across the voice/`chat:completion` entry paths).

# Environment & Models

- The core reads `LIVA_*` env vars (source of truth: `liva-native-core\src\main.rs`): `LIVA_ENCRYPTION_KEY` (32-byte key, effectively required), `LIVA_STT_MODEL_DIR` (default `models/nemotron-asr`), `LIVA_STT_VI_ENGINE` (`parakeet` by default; `nemotron` opts out; + `LIVA_PARAKEET_MODEL_PATH`/`LIVA_PARAKEET_THREADS`), `LIVA_TTS_MODEL_PATH` (default `models/kokoro-v1.0.onnx`), `LIVA_LLM_MODEL_DIR`/`LIVA_LLM_N_CTX`/`LIVA_LLM_N_GPU_LAYERS`, `LIVA_LLM_THREADS` (default: half the logical CPUs, clamped to 4–8 — measured fastest on a 6P+8E CPU; 12–14 threads were slower than 4), `LIVA_LLM_WARMUP=0` (skips prefilling the persona into the KV cache after a model load — on CPU that warm-up takes ~50 s but turns the first reply from ~100 s into ~1 s), `LIVA_DB_PATH`, `LIVA_VAULT_PATH`, `TELEGRAM_BOT_TOKEN`. `.env.example` (v30.0 overhaul) is current: the core reads only `LIVA_*`, while `AI_*` are UI-managed (`ApiManagementView.vue`) and legacy `NATIVE_*` are gone — for `LIVA_*` still trust the code (`main.rs`) as source of truth.
- Model weights (`*.onnx`, `*.gguf`) are gitignored and fetched out-of-band. `models/kokoro-v1.0.onnx` is absent by default, so TTS init fails until the model is supplied.
- **Long-term memory is off until you supply an embedding model.** `llm/embedder.rs` wants `models/embedding/{model.onnx,tokenizer.json}` — a 384-dim model, recommended `intfloat/multilingual-e5-small`; override the path with `LIVA_EMBEDDING_MODEL_DIR`, tune retrieval with `LIVA_RAG_TOP_K` (default 3). Missing weights are **not** fatal: startup logs a `WARN` naming the exact directory and model, RAG silently no-ops, and everything else runs. Confirmed live on 2026-07-22 — the gateway boots and serves commands with the directory absent.
- `models/nemotron-asr` is a nested git repo with LFS (NOT a registered submodule) — it permanently shows as "modified content" in `git status`; leave it alone.

# Conventions

- NEVER run `git commit`, `git push`, or `git pull` autonomously — only when the user explicitly asks (per AGENTS.md).
- TS/Vue (enforced by ESLint + husky pre-commit): no `console.*`, no native `fetch` (use `safeFetch()`), no sync `fs*Sync`. Pre-commit runs `eslint --max-warnings 0` on staged `*.{ts,vue}` (via `.lintstagedrc.json`), then an AI audit script that requires `.env` (bypass: `SKIP_AI_HOOK=1`). It does **not** run `tsc` — that gate lives only in CI.
  - `.vue` files were **not linted at all** until 22/07/2026 — `eslint.config.js` had no SFC parser, so all 22 components silently fell outside the three rules above. Now wired via `vue-eslint-parser`, and the 74 `any` sites that had accumulated there were cleaned up the same day — 2 remain, each behind an `eslint-disable-next-line` with a stated reason. Safe to do en masse because TS types are **erased at compile time**: `vite build` before and after emits **19/19 byte-identical** files once chunk hashes and scoped-CSS ids are normalized. `eslint-plugin-vue`'s own style rules are still not enabled — only the parser.
- Docs, comments, and commit messages are often Vietnamese; console I/O assumes UTF-8 (`chcp 65001`).
