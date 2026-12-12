<div align="center">

  <h1>
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="docs/assets/brand/lyra-logo-dark.svg">
      <img src="docs/assets/brand/lyra-logo-light.svg" width="300" alt="Lyra">
    </picture>
  </h1>

  *A local-first desktop assistant for Windows*

  [![License](https://img.shields.io/badge/License-MIT%20%2F%20Apache--2.0-blue.svg)](#licensing--usage-terms)

</div>

---

## Overview

Lyra (formerly called LIVA) is a desktop assistant for Windows 10/11 x64. The project was renamed; code, crates, environment variables and the repository still use the name `liva`. It has three parts:

- **`liva-native-core`** — a Rust engine for chat (llama.cpp), speech-to-text, text-to-speech, memory, screen capture and desktop automation.
- **`liva-desktop/src-tauri`** — a Tauri v2 shell that embeds the core **in the same process**.
- **`liva-ui`** — a Vue 3 interface: a transparent widget window with a VRM (three.js) or Live2D avatar, and a dashboard.

Status: under development. No release has been published; the only git tag is `demo-2026-07`. See [CHANGELOG.md](CHANGELOG.md).

LLM, speech and embedding models run on the local machine by default. The network is used for the cases listed in [Privacy and network access](#privacy-and-network-access).

---

## What works today

"Default" means the feature is active after `npm run setup:models` without setting anything. Model profiles are defined in `data/models-manifest.json`: `minimal` (about 5.6 GB) and `full` (about 11.6 GB, everything in the manifest). Code paths are relative to `liva-native-core/src/` unless they start with a top-level directory.

| Feature | Status | Switch | Model files (profile) | Code |
|---|---|---|---|---|
| Chat with a local GGUF model (llama.cpp, in-process) | Default, needs model download | `ai.localModelsDir` + `ai.routerModel` in `data/liva-config.json` | `gemma-4-E4B-it-qat-UD-Q4_K_XL.gguf` (minimal) | `paths.rs#configured_router_model_path`, `lib.rs#handle_chat_completion_scoped` |
| Prioritized LLM queue (High / Normal / Low, cancellable generation) | Started at boot but not on the chat path: chat and voice lock the shared engine directly, so requests run in lock order, not by priority | — | — | `crates/liva-llm/src/actor.rs#LlmActor`, `boot.rs#build_app_state`, `llm/service.rs#LlmService::require_router` |
| Streaming speech-to-text (Nemotron) | Default, needs model download | `LIVA_STT_MODEL_DIR` (default `models/nemotron-asr`) | minimal | `boot.rs`, `stt/mod.rs` |
| Vietnamese whole-utterance STT (Parakeet CTC) | Default when the model is present | `LIVA_STT_VI_ENGINE=nemotron` opts out | full | `stt/mod.rs#prefers_parakeet_vi` |
| Text-to-speech, Piper (Vietnamese; English) | Default, needs model download | `LIVA_TTS_PIPER_DIR` | Vietnamese: minimal; English: full | `tts/piper.rs` |
| Text-to-speech, VieNeu | Opt-in | `LIVA_TTS_VIENEU=1` (or `vieneuEnabled` in the config) | full | `tts/mod.rs#vieneu_settings` |
| Voice activity detection (Silero) | Default | `LIVA_VAD_ENABLED=0` disables | minimal | `webrtc/session.rs#VoiceRuntimeConfig::from_env` |
| Denoising before VAD (GTCRN) | Default; runs without denoising if the file is missing | `LIVA_DENOISE_ENABLED=0` disables | minimal | `webrtc/session.rs#VoiceRuntimeConfig::from_env` |
| Echo cancellation (Sonora AEC3) | Default on Windows, off on other platforms | `LIVA_AEC_ENABLED` | — | `webrtc/session.rs#VoiceRuntimeConfig::from_env` |
| End-of-turn gate (Smart Turn v3.2) | Default when the model is present | `LIVA_TURN_GATE_ENABLED=0` disables | full | `webrtc/session.rs#VoiceRuntimeConfig::from_env`, `webrtc/turn_shadow.rs` |
| Wake word ("Hey Liva") | Off by default | `LIVA_WAKE_MODE` | `trained_model` / `hybrid` need the wake classifier, which has no download URL in the manifest | `wake.rs#WakeGate::from_env` |
| Long-term memory (sqlite-vec + FTS5 + graph retrieval) | Default when the embedding model is present; otherwise off, with a `WARN` at startup | `LIVA_EMBEDDING_MODEL_DIR`, `LIVA_RAG_TOP_K` | minimal | `llm/embedder.rs#resolve_model_dir`, `agent/graph/memory_scope.rs#recall_context_scoped` |
| Active recall (quiz on stored facts before calling the LLM) | Opt-in | `LIVA_ENABLE_ACTIVE_RECALL=1` | — | `active_recall.rs#ActiveRecallConfig::from_env` |
| Screen capture and changed-region detection | Default | — | — | `commands/vision.rs#handle` |
| Visual questions (`vision:ask`) | Needs model download; works only in a release build | — | vision projector (full) | `commands/vision.rs#ask` |
| LLM tool calling (built-in MCP tools + external MCP servers) | Opt-in | `LIVA_TOOL_CALLING=1`, `LIVA_TOOL_CALLING_SERVERS` | — | `llm/tool_calling.rs#enabled`, `mcp/server.rs` |
| Desktop automation (computer use) | Default, in `Bounded` mode with the Escape kill switch on | `LIVA_CUA_PERMISSION_MODE`, `LIVA_CUA_KILL_SWITCH` | — | `boot.rs` (`cua_config`), `crates/liva-cua` |
| Process priority drop while a game or GPU-heavy app runs | Default (`auto`) | `LIVA_GAME_MODE`, `LIVA_BUSY_CPU_PERCENT`, `LIVA_BUSY_GPU_PERCENT` | — | `governor.rs#Governor::from_env` |
| OpenAI-compatible HTTP API | Opt-in | `LIVA_OPENAI_PORT` plus `LIVA_OPENAI_TOKEN` (at least 32 characters, sent as `Authorization: Bearer`); host `LIVA_SERVER_HOST`, default `127.0.0.1` | — | `openai_api.rs#configured_addr` |
| Telegram bot | Opt-in | `TELEGRAM_BOT_TOKEN` | — | `telegram.rs`, `boot.rs` |
| Coarse location from the public IP (`ipwho.is`), for tools that need a place | Opt-in | `LIVA_GEOLOCATION_ENABLED=1` or `system.geolocationEnabled` | — | `integrations/geolocation.rs` |
| Messenger integration | Opt-in at build time | Cargo feature `messenger` | — | `integrations/messenger.rs` |
| Self-correction sandbox, passive keyboard/mouse hooks, swarm dispatcher | Experimental, excluded from the default build | Cargo feature `experimental` | — | `lib.rs`, `agent/mod.rs`, `liva-native-core/Cargo.toml` |

Without the chat model, `chat:completion` returns the error `No model loaded`; the rest of the core still runs.

---

## Architecture

### Workspace

The root `Cargo.toml` declares ten members. All build output goes to the root `target/` directory.

| Member | Edition | Responsibility |
|---|:---:|---|
| `liva-desktop/src-tauri` | 2021 | Tauri v2 shell. Creates the transparent `widget` window, the `dashboard` window and a first-run `setup` window. Click-through for the widget is done by polling the cursor position and calling `set_ignore_cursor_events`. Holds the Stronghold secret store and the IPC commands `native_ipc_call`, `native_ipc_call_stream` and `voice_interrupt`. |
| `liva-native-core` | 2024 | The engine: command routing (`handle_command_as`), chat pipeline, voice pipeline (`webrtc/`, `stt/`, `tts/`, `wake.rs`), memory and SQLite (`db.rs`, `db_actor.rs`, `db/csr_graph.rs`), encryption (`crypto.rs`, `keystore.rs`), vision (`vision/`, `commands/vision.rs`), MCP tools (`mcp/`), governors (`governor.rs`). Builds the standalone binary `liva-native-core`. |
| `crates/liva-core-types` | 2021 | Shared types: `CommandPrincipal`, security and session errors, tool descriptors with `schemars` JSON schemas. |
| `crates/liva-storage` | 2024 | SQLite connection PRAGMAs (`pragmas.rs`), static `sqlite-vec` registration (`sqlite_vec.rs`), and the in-memory `FactTrie` used by active recall. |
| `crates/liva-llm` | 2021 | `LlmActor`: a bounded Tokio channel with three priority levels and cancellation through an atomic flag. |
| `crates/liva-tools` | 2021 | Diagnostic CLI `liva-tools` with the subcommands `probe`, `bench`, `doctor` and `eval`. |
| `crates/liva-cua` | 2021 | Desktop automation: Win32 input injection, DPI-aware coordinates, UIPI and policy checks, a polling thread for the Escape kill switch, and an audit table in SQLite. |
| `crates/liva-body-link` | 2024 | Body Link v1 protocol for the cup: frame codec, messages, TLS 1.3 and SPAKE2 pairing. No `unsafe`. |
| `crates/liva-body-sim` | 2024 | Cup simulator binary `liva-sim`, built on `liva-body-link`. |
| `crates/liva-cup-bridge` | 2024 | Bridge daemon on the Raspberry Pi cup: pinned mTLS link to the core, SPAKE2 pairing, and the loopback web bundle and WebSocket on port 9444. |

Audio and speech code lives in `liva-native-core`; there is no separate voice crate or Python voice service.

### How the parts talk to each other

- **Desktop app:** the UI calls Tauri commands; the shell calls the core in-process through `handle_command_as`. Streamed replies come back as window events named `ipc-stream:<req_id>`; voice events use a `tauri::ipc::Channel`.
- **Standalone binary:** `liva-native-core` reads one JSON request per line on stdin (`{"id", "command", "payload"}`) and writes one JSON response per line on stdout (`{"id", "status", "data", "error"}`). It exits when stdin closes (`liva-native-core/src/main.rs`).
- **No WebSocket gateway:** the gateway on port 8002 was removed in commit `f041c08` (2026-09-21). The only listener left is the opt-in OpenAI-compatible API (`LIVA_OPENAI_PORT`).

### A chat turn in the desktop app

```mermaid
sequenceDiagram
    participant UI as liva-ui (webview)
    participant Shell as liva-desktop (Tauri)
    participant Core as liva-native-core
    participant DB as SQLite (DbActor thread)
    participant LLM as LlamaRouterManager (shared Mutex)

    UI->>Shell: invoke("native_ipc_call_stream", command, payload, req_id)
    Shell->>Core: handle_command_as(principal, "chat:completion", payload)
    Core->>DB: recall_context_scoped (only when the embedding model is loaded)
    opt LIVA_ENABLE_ACTIVE_RECALL=1
        Core->>DB: try_intercept_turn (may answer without the LLM)
    end
    Core->>LLM: blocking_lock, then generate_budgeted_completion_from_slices_dual_channel
    loop each token
        LLM-->>Core: token
        Core-->>Shell: JSON chunk
        Shell-->>UI: emit("ipc-stream:<req_id>")
    end
```

Database writes go through one writer thread (`liva-native-core/src/db_actor.rs`), which groups up to 50 queued writes into one `BEGIN IMMEDIATE` transaction and commits at once when the queue is empty.

---

## Privacy and network access

Data stays in the local SQLite database; personal fields are encrypted with AES-256-GCM. On Windows the per-device key is generated on first start and sealed with DPAPI (`liva-native-core/src/keystore.rs`).

The program reaches the network in these cases:

- **Model downloads:** `npm run setup:models` and the in-app setup window download the files listed in `data/models-manifest.json`.
- **Weather tool:** `get_weather` calls `open-meteo.com` when it is invoked (`liva-native-core/src/integrations/weather.rs#get_weather`).
- **Opt-in integrations:** Telegram (`TELEGRAM_BOT_TOKEN`), IP-based location through `ipwho.is` (`LIVA_GEOLOCATION_ENABLED`) and external MCP servers (`LIVA_TOOL_CALLING_SERVERS`). The dashboard also has fields for cloud API endpoints; at this commit they are only saved to `data/liva-config.json`, and neither the core nor the UI sends requests to them.

---

## Prerequisites

- **Operating system:** Windows 10/11 x64. The installer and `scripts/start_all.ps1` are Windows-only.
- **Rust:** 1.91 or newer (edition 2024), target `x86_64-pc-windows-msvc`.
- **Node.js:** 20 or newer (`engines` in `package.json`), with npm workspaces.
- **C++ build tools:** Visual Studio 2022 C++ x64 build tools and CMake. llama.cpp is compiled from source; the first build takes a long time.
- **LLVM/Clang:** needed for `libclang`. Set `LIBCLANG_PATH` to the LLVM `bin` directory (CI uses `C:\Program Files\LLVM\bin`).
- **On `PATH` at runtime:** `espeak-ng` (phonemization for TTS) and `ffmpeg` (Telegram voice messages).
- **GPU (optional):** CUDA builds need the CUDA toolkit; Blackwell GPUs need CUDA 12.8 or newer (`liva-desktop/src-tauri/Cargo.toml`). CPU-only builds are the default.
- **Disk:** about 5.6 GB for the `minimal` model profile, about 11.6 GB for `full`. The default chat model alone is about 4.2 GB.

---

## Setup and running

```powershell
# 1. Clone and install the npm workspaces
git clone https://github.com/DuongNAD/LIVA.git
cd LIVA
npm ci

# 2. See which model files are missing and which features they disable
npm run doctor

# 3. Download models (minimal profile; add "-- --profile full" for everything)
npm run setup:models

# 4. Start the UI dev server and the Tauri shell
npm run dev
```

`data/liva-config.json` ships with `ai.localModelsDir` set to `E:\AI_Models`. If you downloaded the chat model elsewhere (`npm run setup:models -- --llm-dir <path>`), set `ai.localModelsDir` to the same directory; the core reads the chat model location from that file. Details: [models/README.md](models/README.md).

`npm run dev` runs `scripts/start_all.ps1`: it frees the dev ports, starts `liva-ui` on port 5173, then runs `tauri dev --no-dev-server`. Running `npx tauri dev` inside `liva-desktop` does **not** start the UI server, because `tauri.conf.json` has no `beforeDevCommand`.

### Standalone core

```powershell
cargo build --bin liva-native-core
npm run e2e:gateway          # starts the binary over stdin and checks its answers
```

---

## Configuration

The core reads `LIVA_*` environment variables. It does not read `.env` files; set variables in the PowerShell session or in Windows. `.env.example` lists them with comments.

```powershell
# GPU offload. Leave unset: the number of layers is chosen from free VRAM.
# Set to 0 to force CPU inference.
# $env:LIVA_LLM_N_GPU_LAYERS = "0"

# Context window in tokens (default: 4096)
$env:LIVA_LLM_N_CTX = "4096"

# Voice wake mode: "off" (default), "asr_prefix", "trained_model" or "hybrid"
$env:LIVA_WAKE_MODE = "asr_prefix"

# Optional: number of SQLite read connections in the pool (default: 4)
$env:LIVA_DB_READERS = "4"
```

Other frequently used variables:

| Variable | Effect |
|---|---|
| `LIVA_LLM_THREADS` | CPU threads for llama.cpp. Default: half the logical CPUs, clamped to 4–8. |
| `LIVA_LLM_WARMUP=0` | Skip prefilling the persona prompt after a model load. |
| `LIVA_DB_PATH` | Location of the SQLite database. |
| `LIVA_ENCRYPTION_KEY` | Recovery or override key. Required on platforms without the DPAPI keystore. |
| `LIVA_OPENAI_PORT` | Enables the OpenAI-compatible HTTP API on this port. The API starts only if `LIVA_OPENAI_TOKEN` is also set to at least 32 characters. |

The full list is in [docs/03-phat-trien-van-hanh/01-cau-hinh-va-bien-moi-truong.md](docs/03-phat-trien-van-hanh/01-cau-hinh-va-bien-moi-truong.md). When a document and the code disagree, the code is correct.

---

## Build, test and CI

Use `-j 2` and `--test-threads 2` on developer machines to keep memory use bounded (see `AGENTS.md`).

```powershell
cargo check --workspace -j 2
cargo fmt --all -- --check
cargo clippy --workspace -j 2 -- -D warnings

cargo test --workspace -j 2 -- --test-threads 2
cargo test -p liva-storage -j 2 -- --test-threads 2
cargo test -p liva-llm -j 2 -- --test-threads 2
cargo test -p liva-cua -j 2 -- --test-threads 2
cargo test -p liva-native-core -j 2 -- --test-threads 2
cargo test -p liva-desktop -j 2 -- --test-threads 2

cargo run -p liva-tools -- probe db    # SQLite pool and schema
cargo run -p liva-tools -- doctor      # RAM, database, encryption round trip, chat model file
```

Frontend:

```powershell
cd liva-ui
npx vue-tsc --noEmit -p tsconfig.app.json   # plain "tsc --noEmit" checks zero files here
cd ..
npm run test:coverage -w liva-ui
```

`.github/workflows/test.yml` runs four jobs: lint and docs checks, web and UI, Rust check and clippy (Ubuntu), then native-core and Tauri tests plus `scripts/e2e-gateway-ci.mjs` (Windows). It runs on push and pull request to `main`/`master` only. The Windows job tests `liva-native-core` and `liva-desktop`; the other crates' tests are not run in CI.

---

## Packaging

```powershell
npm run installer:windows        # CPU build, NSIS installer
npm run installer:windows:cuda   # CUDA build; also stages the CUDA runtime DLLs
```

Both scripts run `npm run check:installer` and build `liva-ui` first. The installer is per-user, bundles the WebView2 offline installer, and does not include model files. It is not code-signed, so Windows may show a publisher warning.

---

## Known limitations

- No release has been published.
- `vision:ask` works only in a release build; debug builds fail at load time.
- The wake-word classifiers have no public download URL, and the Vietnamese classifier is not accurate enough on its own; use `LIVA_WAKE_MODE=asr_prefix` for Vietnamese.
- CI runs only on `main`/`master`, and not every crate's tests are part of it.
- The installer is not code-signed.

---

## Documentation

| Area | Location |
|---|---|
| Documentation index | [`docs/README.md`](docs/README.md) |
| Architecture | [`docs/01-kien-truc/`](docs/01-kien-truc/) |
| Components (crates, `liva-ui`) | [`docs/02-thanh-phan/`](docs/02-thanh-phan/) |
| Configuration and environment variables | [`docs/03-phat-trien-van-hanh/01-cau-hinh-va-bien-moi-truong.md`](docs/03-phat-trien-van-hanh/01-cau-hinh-va-bien-moi-truong.md) |
| Models and resources | [`docs/03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md`](docs/03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md) |
| Development and debugging | [`docs/03-phat-trien-van-hanh/03-huong-dan-phat-trien-va-debug.md`](docs/03-phat-trien-van-hanh/03-huong-dan-phat-trien-va-debug.md) |
| Testing and CI | [`docs/03-phat-trien-van-hanh/04-kiem-thu-va-ci.md`](docs/03-phat-trien-van-hanh/04-kiem-thu-va-ci.md) |
| Backup and recovery | [`docs/03-phat-trien-van-hanh/05-sao-luu-va-xu-ly-su-co.md`](docs/03-phat-trien-van-hanh/05-sao-luu-va-xu-ly-su-co.md) |
| Roadmap and open work | [`docs/04-ke-hoach/01-lo-trinh.md`](docs/04-ke-hoach/01-lo-trinh.md) |
| Historical archive (frozen, not maintained) | [`docs/99-luu-tru/README.md`](docs/99-luu-tru/README.md) |
| Obsidian vault (working notes; check against the code) | [`teamwork_projects/obsidian_llm_wiki/vault/`](teamwork_projects/obsidian_llm_wiki/vault/) |
| Security policy | [`SECURITY.md`](SECURITY.md) |
| Contributing | [`CONTRIBUTING.md`](CONTRIBUTING.md) |

---

## Related components

- [`tools/wakeword/`](tools/wakeword/README.md) — wake-word training configuration and research probes.
- [`models/`](models/README.md) — where model files go and where each one comes from.

---

## Screenshots

<p align="center">
  <img src="docs/assets/ghost_mode_widget.png" width="68%" alt="Widget window">
  <img src="docs/assets/liva_avatar.png" width="30%" alt="3D avatar">
</p>
<p align="center">
  <img src="docs/assets/memory_space.png" width="48%" alt="Memory view in the dashboard">
  <img src="docs/assets/avatar_gallery.png" width="48%" alt="Avatar gallery">
</p>
<p align="center">
  <img src="docs/assets/skills_management.png" width="48%" alt="Skills view">
  <img src="docs/assets/task_manager.png" width="48%" alt="Task view">
</p>

A screen recording is attached to the `demo-2026-07` tag: <https://github.com/DuongNAD/LIVA/releases/tag/demo-2026-07>.

---

## Author & Project Governance

**Nguyen Anh Duong**  
Software Engineering Student, **FPT University Hanoi**  
Lead Architect & Developer of Lyra

### Licensing & Usage Terms

- **Source code and documentation**: All original source code and documentation in this repository are dual-licensed under the [MIT License](LICENSE-MIT) or the [Apache License, Version 2.0](LICENSE-APACHE), at your option (see summary in [`LICENSE`](LICENSE)). You may use, modify, and redistribute the source code and documentation under either license.
- **Exceptions / Third-party models and assets (Ngoại lệ)**:
  - **Third-party models and assets**: Model weights, voices, avatars, runtimes, and datasets (GGUF, ONNX, VRM, Piper, VieNeu-TTS, etc.) are **not** covered by LIVA's MIT or Apache-2.0 licenses and remain under the license terms of their respective publishers. Weights are downloaded separately (see [`models/README.md`](models/README.md)). Third-party assets stored in this repository — such as the Live2D runtime (`liva-ui/public/assets/live2d.min.js`), the `pio` Live2D model (`liva-ui/public/assets/models/pio/`), and MediaPipe face landmarker assets — keep the terms of their publishers.
  - **Models trained on Non-Commercial (NC) data**: Wake-word models trained using Non-Commercial datasets — specifically ACAV100M features (`CC-BY-NC-SA`), including `wake_liva_en_v3` and C28 wake-word models — are **excluded** from the MIT and Apache-2.0 licenses and **must not be redistributed publicly** (personal, non-commercial local use only; `url: null` — see the `manual` notes of the wake-word entries in `data/models-manifest.json`).
- **Contributions**: Forks and Pull Requests are welcome. See [`CONTRIBUTING.md`](CONTRIBUTING.md).

---

## Acknowledgments

Lyra is built on these open-source projects and models:

- [llama.cpp](https://github.com/ggerganov/llama.cpp) and [llama-cpp-2](https://github.com/utilityai/llama-cpp-rs) — local LLM inference.
- [Tauri](https://github.com/tauri-apps/tauri), [Vue.js](https://github.com/vuejs/core), [three.js](https://github.com/mrdoob/three.js) and [three-vrm](https://github.com/pixiv/three-vrm) — desktop shell, UI and avatar.
- [SQLite](https://www.sqlite.org/) and [sqlite-vec](https://github.com/asg017/sqlite-vec) — storage and vector search.
- [ONNX Runtime](https://github.com/microsoft/onnxruntime) through [`ort`](https://github.com/pykeio/ort) — speech, embedding and audio models.
- [Silero VAD](https://github.com/snakers4/silero-vad), [Piper](https://github.com/rhasspy/piper), NVIDIA Nemotron and Parakeet, [Smart Turn](https://github.com/pipecat-ai/smart-turn), GTCRN via [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx), [VieNeu-TTS](https://github.com/pnnbao97/VieNeu-TTS) — speech models.
- Google Gemma and [Qwen](https://github.com/QwenLM) — chat and vision models.
- [multilingual-e5-small](https://huggingface.co/intfloat/multilingual-e5-small) — the embedding model for long-term memory.
