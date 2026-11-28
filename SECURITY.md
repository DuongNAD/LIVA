# Security Policy

## Supported versions

No LIVA release has been published yet: the repository has no `v1.0.0` tag or
GitHub release (the only tag is `demo-2026-07`). Reports are handled against the
current `main` branch. Archived Node.js/Python backends are unsupported.

## Reporting a vulnerability

Do not open a public issue for a suspected vulnerability. Use GitHub's
**Security** tab and choose **Report a vulnerability** to submit a private
security advisory to the maintainers of
[DuongNAD/LIVA](https://github.com/DuongNAD/LIVA/security/advisories/new).

Include the commit you tested, operating system, reproduction steps, expected
impact, and any proof-of-concept material needed to confirm the issue. Do not
include real user secrets, memory-database contents, conversation transcripts,
or model credentials.

## Response targets

- Acknowledgement: within 3 business days.
- Initial assessment and severity: within 7 business days.
- Status update: at least every 14 days until resolution.

Resolution time depends on severity and release risk. The maintainers will
coordinate disclosure and credit with the reporter after a fix is available.

## Scope

In scope:

- The Rust native core (`liva-native-core` and the crates under `crates/`) and
  the Tauri desktop application (`liva-desktop/src-tauri`).
- Command authorization and IPC boundaries: Tauri commands
  (`native_ipc_call`, `native_ipc_call_stream`, `voice_interrupt`), the
  JSON-lines protocol of the standalone core over stdin/stdout, and the opt-in
  OpenAI-compatible HTTP API (`LIVA_OPENAI_PORT`, bound to `127.0.0.1` unless
  `LIVA_SERVER_HOST` is changed). The WebSocket gateway on port 8002 was removed
  in commit `f041c08` and is no longer in scope.
- Local data encryption, the DPAPI device-key store and recovery key,
  credential storage (Stronghold), model/artifact hash checks, and installer
  packaging.
- Desktop automation (`crates/liva-cua`): permission modes, the kill switch and
  the audit log.
- Opt-in network integrations: the Telegram bot (`TELEGRAM_BOT_TOKEN`) and
  external MCP servers (`LIVA_TOOL_CALLING_SERVERS`).

Out of scope:

- Archived or retired Node.js/Python backend code.
- Code behind the `experimental` Cargo feature of `liva-native-core`
  (`evolution/`, `passive/`, `agent/dispatcher.rs`). It is excluded from the
  default build. `passive/` installs system-wide keyboard and mouse hooks and
  must not be enabled in a build given to users until a consent gate exists.
- Social engineering, denial of service requiring physical access, and reports
  that only identify an outdated dependency without a working impact path.
- Secrets or model files that a user intentionally exposes outside LIVA's data
  directory or supported credential storage.

### `liva-voice` (separate Python service)

`liva-voice/liva_api.py` is a separate FastAPI service that is started by hand.
By default it listens on **`0.0.0.0:8765`**, that is on every network
interface, and its endpoints (including `DELETE /voices/{voice_name}` and the
`/ws` WebSocket) have no authentication. Its `/tts` endpoint uses `edge-tts`,
which sends the text to Microsoft's online speech service. Run it with
`--host 127.0.0.1` unless you need access from another machine. It is not part
of the desktop application or its installer.

## Safe harbor

Good-faith research that avoids privacy violations, data destruction, service
disruption, and access beyond what is necessary to demonstrate the issue is
welcome. Allow reasonable time for remediation before public disclosure.
