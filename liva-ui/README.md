# LIVA UI (Vue 3)

This is the Vue 3 + TypeScript + Vite frontend for LIVA. It is the webview
content of the Tauri desktop application in `liva-desktop/`.

## Key Features

- **Two windows:** the transparent widget (Ghost Mode, with a VRM 3D or Live2D
  avatar) and the dashboard. The VRM avatar is rendered with three.js and
  three-vrm in an OffscreenCanvas worker (`src/workers/avatarWorker.ts`).
- **Core connection:** inside Tauri the UI calls the Tauri commands
  `native_ipc_call` / `native_ipc_call_stream` and listens for
  `ipc-stream:<req_id>` events (`src/composables/useGateway.ts`). Outside Tauri,
  the same file still tries `ws://<host>:8002/ws`; that WebSocket gateway was
  removed from the core, so a plain browser session has no backend.
- **Wake candidate capture:** a browser worker (`src/workers/LivaWakeWorker.ts`)
  cuts utterances; Rust verifies them with the ONNX classifier and/or local STT.
  Wake mode is off by default (`LIVA_WAKE_MODE`).
- **Echo handling:** echo cancellation runs in the Rust core (Sonora AEC3, on by
  default on Windows, `LIVA_AEC_ENABLED`). The browser's `echoCancellation`
  does not cover the webview's own audio output, so the UI also mutes
  wake-word detection while LIVA is speaking (`src/composables/useVoicePipeline.ts`).

## Development

Run `npm run dev` at the repository root. It starts this Vite server on port
5173 and then the Tauri shell.

`npm run dev -w liva-ui` (or `npm run dev` inside this folder) only serves the
UI on port 5173, without a backend.

## Checks

```powershell
npx vue-tsc --noEmit -p tsconfig.app.json   # from this folder
npm run test -w liva-ui
npm run test:coverage -w liva-ui
```

`tsconfig.json` is a solution-style config with no files of its own, so a plain
`tsc --noEmit` checks nothing; use the `-p tsconfig.app.json` form above, as CI
does.
