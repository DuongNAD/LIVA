# LIVA Desktop (Tauri v2)

This is the Tauri v2 Rust host for LIVA. It embeds `liva-native-core` in the
same process; there is no WebSocket connection between the UI and the core.

It provides:

- A transparent `widget` window (Ghost Mode). Click-through works by polling the
  cursor position and calling `set_ignore_cursor_events`
  (`src-tauri/src/lib.rs`).
- A `dashboard` window and a first-run `setup` window that downloads models.
- A credential vault based on Stronghold (`tauri-plugin-stronghold`).
- The IPC commands `native_ipc_call`, `native_ipc_call_stream` (streams replies
  as `ipc-stream:<req_id>` window events) and `voice_interrupt`.

There is no system-tray icon.

## Development

The app is built as part of the Cargo workspace and the npm workspaces at the
repository root. Run from the repository root:

```powershell
npm run dev
```

This runs `scripts/start_all.ps1`, which starts `liva-ui` on port 5173 and then
`tauri dev --no-dev-server`. Running `npx tauri dev` inside this folder does not
start the UI server, because `src-tauri/tauri.conf.json` has no
`beforeDevCommand`. The shell serves `../../liva-ui/dist` (relative to
`src-tauri/`) in builds.

Tests:

```powershell
cargo test -p liva-desktop -j 2 -- --test-threads 2
```

## Packaging

From the repository root:

```powershell
npm run installer:windows        # CPU build
npm run installer:windows:cuda   # CUDA build; stages the CUDA runtime DLLs first
```

Cargo features of `src-tauri`: `cuda` and `vulkan`, both forwarded to
`liva-native-core`. The NSIS installer is per-user, bundles the WebView2
offline installer, does not include model files, and is not code-signed.
