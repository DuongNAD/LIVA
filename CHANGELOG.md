# Changelog

All notable changes to LIVA are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and releases use
[Semantic Versioning](https://semver.org/).

## [Unreleased]

Changes made after 1.0.0. Short hashes refer to commits in this repository.

### Removed

- The WebSocket gateway on port 8002 (`liva-native-core/src/websocket.rs` and
  `websocket/dialogue.rs`, `f041c08`, 2026-09-21). The Tauri shell calls the
  core in-process through `handle_command_as`, and the standalone
  `liva-native-core` binary talks only JSON lines over stdin/stdout.

### Added

- Opt-in OpenAI-compatible HTTP API (`/v1/models`, `/v1/chat/completions`,
  `/v1/audio/speech`), enabled with `LIVA_OPENAI_PORT` and bound to `127.0.0.1`
  by default (`95d641a`, 2026-08-07).
- Workspace crates `liva-core-types`, `liva-storage`, `liva-llm` and
  `liva-tools` (`f041c08`), and `liva-cua` for desktop automation (`40e2e00`,
  2026-09-25). `liva-cua` gained an ADB driver, a perception module and
  execution profiles in `eadb605` (2026-10-29).
- Avatar rendering in an OffscreenCanvas worker and an in-process voice
  coordinator (`f041c08`).
- Statically linked `sqlite-vec` bindings (`f5ef4b2`, 2026-09-27).
- Voice-turn latency tracing with a p50/p95 aggregator and
  `npm run test:voice-turn` (`2772cf3`, 2026-11-28).

### Changed

- The GitHub repository is renamed from `DuongNAD/LIVA` to `DuongNAD/Lyra`
  (2026-12-11). GitHub redirects the old URLs; internal code names (`liva-*`
  crates and packages, `LIVA_*` variables) are unchanged.
- CI uses `cargo-deny` instead of `cargo-audit` for advisories and licenses
  (`f35961c`, 2026-08-08), and `.github/workflows/test.yml` is split into four
  jobs (`7fdd97b`, 2026-09-20).
- The default wake-word classifier is `wake_liva_en_v3.onnx` (`329e865`,
  2026-09-17). Wake mode is still off by default.
- Active documentation moved to `docs/01-kien-truc/`, `docs/02-crates/` and
  `docs/03-phat-trien-van-hanh/`; older documents moved to the frozen archive
  `docs/99-luu-tru/` (`d3f9598`, 2026-09-29).
- Documentation layout (2026-11-30): `docs/02-crates/` is now
  `docs/02-thanh-phan/` and also covers the non-crate components `liva-ui` and
  `liva-voice`; the CI flag is `--strict-stale=docs/01-kien-truc,docs/02-thanh-phan`.
  Open work lives in the new `docs/04-ke-hoach/` instead of the archived
  backlog. The root `PROJECT.md` and `ORIGINAL_REQUEST.md` moved to
  `docs/99-luu-tru/nhiem-vu-agent-cu/`, and `LIVA_extracted/` to
  `docs/99-luu-tru/trinh-dien-innostart-2026-09/`.

### Fixed

- The core aborted while processing an ordinary Vietnamese voice turn;
  `n_batch` is now set explicitly (`6138f57`, 2026-08-16).

## 1.0.0 - 2026-08-03

No `v1.0.0` tag or GitHub release has been published. The only tag in the
repository is `demo-2026-07`.

### Added

- Windows NSIS installer for the per-user LIVA desktop application.
- First-run model setup experience with an integrity-checked model manifest.
- Unified native Rust runtime for local STT, TTS, memory, tools, and desktop IPC.
- Per-device encryption key protected by Windows DPAPI, with recovery-key escrow.

### Security

- Fail-closed authorization for privileged WebSocket and Tauri commands.
- AES-256-GCM personal-data encryption with automatic migration away from the
  former public development key.
- Pinned model and runtime-artifact hashes checked before native loading.

### Known limitations

- Model downloads are separate from the installer and require substantial disk
  space; the complete optional model set is not bundled in the NSIS executable.
- The Windows installer is not yet code-signed, so Windows may display a
  publisher/reputation warning.

[Unreleased]: https://github.com/DuongNAD/Lyra/commits/main
