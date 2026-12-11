---
title: "Thành phần liva-ui: giao diện Vue 3"
updated: 2026-12-12
commit: 61e49430
stale-ok: b686f253
status: living
covers:
  - liva-ui/package.json
  - liva-ui/vite.config.ts
  - liva-ui/tsconfig.json
  - liva-ui/tsconfig.app.json
  - liva-ui/index.html
  - liva-ui/widget.html
  - liva-ui/dashboard.html
  - liva-ui/src/main.ts
  - liva-ui/src/widget-main.ts
  - liva-ui/src/dashboard-main.ts
  - liva-ui/src/DashboardApp.vue
  - liva-ui/src/platform/index.ts
  - liva-ui/src/platform/IPlatformAdapter.ts
  - liva-ui/src/platform/TauriAdapter.ts
  - liva-ui/src/platform/MockWebAdapter.ts
  - liva-ui/src/composables/consentStateSync.ts
  - liva-ui/src/composables/useGateway.ts
  - liva-ui/src/composables/useWidgetTransport.ts
---

# Thành phần liva-ui: giao diện Vue 3

`liva-ui` là giao diện của LIVA, viết bằng Vue 3 + TypeScript và build bằng Vite. Vỏ Tauri phục vụ thư mục `liva-ui/dist` cho hai cửa sổ `widget` và `dashboard` (`liva-desktop/src-tauri/tauri.conf.json:8`); giao diện gọi lõi bằng lệnh Tauri, không còn WebSocket nào kể từ `f041c08`. Tài liệu mô tả code tại `ee055d11`, commit sửa N8 cho đường chat và kết quả lệnh của widget trong `useWidgetTransport.ts` (mục 3.3); tên hiển thị **Lyra** (chuỗi i18n, tiêu đề HTML và tiêu đề cửa sổ) có từ `0f369d95`, và tài liệu mô tả hành vi, không mô tả chuỗi hiển thị. `covers` chỉ liệt kê các file cấu trúc mà tài liệu này là nguồn chính và ít đổi (HTML lối vào, file khởi động, lớp nền tảng, hai composable vận chuyển, cấu hình build, khung dashboard); các file lớn hay đổi như `WidgetApp.vue`, các view dashboard và `useI18n.ts` (từ điển nằm chung file với cơ chế dịch nên đổi mỗi lần thêm chuỗi) được trích theo ký hiệu nhưng không đưa vào `covers`. Phía Rust đã có tài liệu riêng nên không lặp lại: lệnh Tauri, phân quyền và kênh thoại ở [Giao thức IPC](../01-kien-truc/04-giao-thuc-ipc-tauri-v2.md); cửa sổ, capability và luồng hit-test Ghost Mode ở [liva-desktop](./07-liva-desktop-src-tauri.md).

## 1. Chạy và build

- **Dev.** `npm run dev` trong `liva-ui/` chạy Vite ở cổng 5173 với `strictPort` và `host: true`, tức nghe trên mọi địa chỉ mạng của máy (`liva-ui/vite.config.ts:42-46`). `tauri dev` trỏ `devUrl` vào `http://localhost:5173` và không có `beforeDevCommand`, nên Vite phải chạy trước (`liva-desktop/src-tauri/tauri.conf.json:6-10`). Quy trình đầy đủ ở [Hướng dẫn phát triển](../03-phat-trien-van-hanh/03-huong-dan-phat-trien-va-debug.md).
- **Build.** `npm run build` là `vue-tsc -b && vite build` (`liva-ui/package.json:8`). `tauri build` chạy `npm run build:ui --prefix ..` (`liva-desktop/src-tauri/tauri.conf.json:9`), tức script `build:ui` của `package.json` gốc, script này gọi `npm run build -w liva-ui`.
- **Trình duyệt thường.** Mở trang bằng trình duyệt không có Tauri thì giao diện không có backend: lõi không mở cổng nào cho giao diện (mục 3.2 và 3.3).

## 2. Các trang HTML và cấu hình Vite

Vite build ba lối vào, `widget`, `dashboard` và `cup` (`liva-ui/vite.config.ts:33-37`). Mọi file trong `liva-ui/public/` được chép nguyên vào `dist/` mà không qua Vue.

| Trang | Script khởi động → component gốc | Có trong bản build | Cửa sổ dùng nó |
|---|---|---|---|
| `liva-ui/widget.html` | `src/widget-main.ts` → `WidgetApp.vue`; nạp thêm `public/assets/live2d.min.js` (lõi Cubism 2 dạng biến toàn cục, cần cho engine Live2D) | Có | `widget` |
| `liva-ui/dashboard.html` | `src/dashboard-main.ts` → `DashboardApp.vue`; khai báo `manifest.json` và các thẻ meta cho web app | Có | `dashboard` |
| `liva-ui/cup.html` | `src/cup/cup-main.ts` → `CupApp.vue`; dùng lại `VRMEngine` qua import, nối `ws://127.0.0.1:9444/ws` bằng subprotocol `liva-cup-v1` và token từ `<meta name="liva-cup-token">`. Hồ sơ Pi (`?profile=pi`, `liva-ui/src/cup/cupRenderProfile.ts#CUP_PI_MAX_FPS` = `30`, `liva-ui/src/cup/cupRenderProfile.ts#computeMinFrameIntervalMs` = `33 ms`) cho ra **25 FPS** thực tế trên màn `50 Hz` (`20 ms`/nhịp, ngưỡng nghiệm thu `≥ 24 FPS` ổn định, `p95 ≤ ~42 ms`; không hạ trần xuống `25` vì sát nhịp màn gây rơi khung). Tham số tuỳ chọn `?fps=1` (`liva-ui/src/cup/cupFpsMonitor.ts#installCupFpsMonitorIfEnabled`, mặc định tắt) đọc thụ động `FPS_METRICS` từ `avatarWorker.ts` để hiện một dòng góc màn hình mà không cần DevTools | Có | Trang web hiển thị avatar dọc `1080×2400` trên Cốc (`liva-cup-bridge` phục vụ và chèn token phiên) |
| `liva-ui/index.html` | `src/main.ts` → `App.vue` | **Không** — không có trong `input` | Không cửa sổ nào; chỉ dev server phục vụ ở `/` |
| `liva-ui/public/setup.html` | `public/setup.js`, JavaScript thuần, gọi `window.__TAURI__` (có vì `withGlobalTauri: true`, `liva-desktop/src-tauri/tauri.conf.json:13`) | Chép nguyên | `setup` — xem [liva-desktop](./07-liva-desktop-src-tauri.md) |
| `liva-ui/public/wake-word-test.html` | `public/wake-word-test.js`, JavaScript thuần | Chép nguyên | Không cửa sổ nào; nội dung được kiểm bởi `scripts/wake-enrollment.test.mjs` và `scripts/wake-ux-copy.test.mjs` |

Ba file khởi động làm cùng một việc: gắn `app.config.errorHandler`, `warnHandler`, nghe `error` và `unhandledrejection` của `window` để ghi qua `logger`, rồi `app.provide('platform', detectPlatform())` trước khi mount (`liva-ui/src/widget-main.ts`, `liva-ui/src/dashboard-main.ts`, `liva-ui/src/main.ts`). Widget và trang cũ nạp `style.css`, dashboard nạp `dashboard.css`; cả ba nạp UnoCSS qua `src/uno.ts`.

Cấu hình khác trong `liva-ui/vite.config.ts`:

- `base: './'` để đường dẫn tài nguyên là tương đối, chạy được dưới giao thức của Tauri (`liva-ui/vite.config.ts:27`).
- Chia vendor thành năm chunk theo đường dẫn module: `vendor-three` (three, `@pixiv`), `vendor-pixi`, `vendor-ai` (`@mediapipe`), `vendor-vue`, `vendor` (`liva-ui/vite.config.ts#vendorChunkName`); ngưỡng cảnh báo kích thước chunk 1000 kB (`liva-ui/vite.config.ts:29`).
- `rollupOptions.external` liệt kê `fs`, `path`, `os`, `crypto`, `child_process` (`liva-ui/vite.config.ts:32`). Theo ngữ nghĩa `external` của Rollup, các module này được để nguyên thành `import` thay vì đóng gói, nên một import lỡ tay không làm build thất bại mà chỉ hỏng lúc trình duyệt nạp chunk đó (chưa thử bằng một import thật).

**Thị sai lệch trục của Cốc (N43, chưa nối).** `liva-ui/src/cup/cupOffAxisParallax.ts` (đưa vào từ gói vỏ Rev 6.2.1 tại `61e49430`) là module TypeScript thuần, không phụ thuộc runtime:

- Đầu vào chuẩn là quan sát thô trong hệ camera do `liva-ui/src/cup/cupOffAxisParallax.ts#faceObservationFromNormalized` tạo từ hộp mặt chuẩn hoá (mô hình pinhole, ảnh đã khử méo). Không đưa đầu ra của bộ lọc ánh nhìn `cupGazeFilter.ts` vào đây, vì góc của bộ lọc đó đã tính từ mắt avatar.
- `liva-ui/src/cup/cupOffAxisParallax.ts#CupOffAxisParallaxController` được gọi mỗi khung vẽ. Nó chọn người xem (DoA chỉ khi người dùng nói và Lyra im, có trễ chuyển mục tiêu, ghép lại theo vị trí khi bộ dò đổi id), lọc One-Euro 3D theo dấu thời gian khung camera, rồi ngoại suy tới lúc vẽ.
- Đầu ra là ma trận chiếu lệch trục 4×4 column-major theo đơn vị cảnh (`liva-ui/src/cup/cupOffAxisParallax.ts#buildOffAxisProjectionMatrix`), vị trí camera, và góc xoay đầu cùng độ dịch UV mắt cho Lyra.
- Không có đồng ý dùng camera hoặc nắp che đang đóng thì module xoá trạng thái theo dõi (fail-closed). Từ hai người xem gần trở lên thì tắt dần thị sai.
- Module **chưa được nối** vào `CupApp.vue` hay đường vẽ; việc nối cần camera trên Pi. Test: `liva-ui/tests/cup/cupOffAxisParallax.test.ts`.

## 3. Lớp nền tảng và vận chuyển lệnh

### 3.1 Phát hiện Tauri và adapter

`liva-ui/src/platform/index.ts#detectPlatform` trả `TauriAdapter` khi có `window.__TAURI_INTERNALS__`, ngược lại trả `MockWebAdapter`. `WidgetApp.vue` và `App.vue` lấy adapter bằng `inject('platform')`; dashboard không inject mà `ApiManagementView.vue` tự gọi `detectPlatform()` (`liva-ui/src/components/dashboard/ApiManagementView.vue#platform`, còn `AISettings.vue` đã tắt mục Cloud API nên không gọi Stronghold kể từ K34). Không phải mọi đường đều đi qua adapter: `liva-ui/src/composables/useGateway.ts#isTauri` tự kiểm biến toàn cục đó, và `useVoicePipeline.ts` cũng kiểm trực tiếp qua `isTauriRuntime()` trước khi gọi `voice_mic_chunk` (`liva-ui/src/composables/useVoicePipeline.ts:759-767`).

Giao diện chung là `liva-ui/src/platform/IPlatformAdapter.ts#IPlatformAdapter`:

| Phương thức | `TauriAdapter` | `MockWebAdapter` | Nơi gọi ngoài `platform/` |
|---|---|---|---|
| `invokeBackend` | `invoke(command, args)` của `@tauri-apps/api/core` | Trả `{ success: true }` cho `voice_subscribe` và `native_ipc_call` (riêng `cup:status`, `cup:pair_start`, `cup:pair_cancel`, `cup:unpair` mô phỏng trạng thái Cốc cho xem trước web mà không ghi log mã/QR), `null` cho lệnh khác | `WidgetApp.vue`, `useWidgetTransport.ts`, `useWidgetWindow.ts`, `App.vue`, `useReports.ts`, `useCup.ts` |
| `hasVaultSecret`, `storeVaultSecret` | `vault_secret_present`, `store_vault_secret` | Nhớ tên khoá trong một `Set`, không lưu giá trị | `ApiManagementView.vue` (chỉ gọi `hasVaultSecret` sau K34) |
| `deleteVaultSecret` | `delete_vault_secret` | Xoá khỏi `Set` | Không có |
| `toggleGhostMode` | `toggle_ghost_mode` | Ghi log | Chỉ `App.vue` (trang không được build) |
| `onGatewayReady` | Nghe sự kiện `gateway-ready` | Gọi lại `(0, null)` sau 1000 ms | Chỉ `App.vue` |
| `minimizeToTray`, `quitApp`, `getWindowSize` | Ẩn cửa sổ, `exit(0)` của `plugin-process`, kích thước `window` | Ghi log, `window.close()`, kích thước `window` | Không có |

Nguồn: `liva-ui/src/platform/TauriAdapter.ts#TauriAdapter`, `liva-ui/src/platform/MockWebAdapter.ts#MockWebAdapter`; nơi gọi đếm bằng cách tìm tên phương thức trong `liva-ui/src` ngoài thư mục `platform/`. Sự kiện `gateway-ready` do vỏ phát với `port: 0` (`liva-desktop/src-tauri/src/lib.rs:835-845`, `liva-native-core/src/boot.rs:529-531`).

### 3.2 `useGateway` — dashboard và đồng hồ tài nguyên của widget

`liva-ui/src/composables/useGateway.ts#useGateway` giữ trạng thái trong các `ref` ở cấp module, nên mọi component trong **cùng một cửa sổ** dùng chung một bản. Widget và dashboard là hai webview riêng nên không chia sẻ trạng thái; muốn đồng bộ thì phải đi qua lõi (ví dụ cấu hình).

- **Gửi trong Tauri** (`liva-ui/src/composables/useGateway.ts#sendMsg`). Payload có `stream: true` thì chuyển sang `liva-ui/src/composables/useGateway.ts#handleTauriStream` (giao thức ở [IPC mục 4](../01-kien-truc/04-giao-thuc-ipc-tauri-v2.md#4-gọi-lệnh-và-luồng-mảnh-trả-lời)); còn lại gọi `invoke('native_ipc_call', { command, payload })` và đưa kết quả vào `liva-ui/src/composables/useGateway.ts#mapTauriResponse`, một `switch` theo tên lệnh ghi vào các `ref` hoặc gọi callback. Lệnh không có nhánh trong `switch` đó thì kết quả bị bỏ. Lỗi chỉ được ghi log, trừ `vision:ask` được đưa vào `visionError` (`liva-ui/src/composables/useGateway.ts:567-572`).
- **Khởi động trong Tauri** (`liva-ui/src/composables/useGateway.ts#connect`). Đặt `isConnected = true` ngay, không hỏi lõi, rồi gửi một lượt lệnh nạp dữ liệu theo loại cửa sổ: `liva-ui/src/composables/useGateway.ts#gatewayPrincipalForPath` đổi `widget.html` (hoặc đường dẫn rỗng) thành `widget`, `dashboard.html` thành `dashboard`, còn lại là `remote` (không nạp gì). Widget nạp 8 lệnh trong `liva-ui/src/composables/useGateway.ts#WIDGET_BOOTSTRAP_COMMANDS` (thêm `consent:get` từ U20 PR 3); dashboard nạp thêm `get_skills_list`, `get_tasks`, `get_memory_data`, `consent:stats` (`liva-ui/src/composables/useGateway.ts#DASHBOARD_BOOTSTRAP_COMMANDS`). Cả `useGateway.ts` lẫn `WidgetApp.vue` đều đăng ký xong sự kiện Tauri `consent:changed` **trước** khi gửi `consent:get`/`consent:stats` (huỷ nghe khi unmount/`destroy()`) và đi qua bộ điều phối đơn điệu dùng chung `liva-ui/src/composables/consentStateSync.ts#createConsentStateSync` (`liva-ui/src/composables/consentStateSync.ts#ObservationConsentState`, gồm cả `diskWarning` hiển thị cảnh báo trong `ObservationConsentPanel.vue`) để loại bỏ phản hồi IPC hoặc sự kiện cũ hơn theo số thứ tự lõi (`stateSeq`/`consentEpoch`) và thứ tự nhân quả cục bộ. Chỉ gửi một lần, không thử lại.
- **Luồng mảnh.** **[MỘT PHẦN]** `handleTauriStream` chỉ đổi mảnh thành callback `onTaskPlanReply` và tự huỷ nghe sau 300 000 ms (`liva-ui/src/composables/useGateway.ts#TAURI_STREAM_SAFETY_TIMEOUT_MS`). Không lời gọi nào trong `liva-ui/src` truyền `stream: true` vào `sendMsg` của `useGateway`, nên trong mã Vue nhánh này chỉ chạy trong test. Chat của widget không đi qua nhánh này: `useWidgetTransport` tự gọi `native_ipc_call_stream` (mục 3.3); ngoài nó, lệnh đó chỉ được `public/setup.js` dùng.
- **Ngoài Tauri.** Từ N4 (`d86015b2`, theo `QD-N4`), nhánh mở `ws://<host>:8002/ws` và vòng thử lại 3000 ms đã bị gỡ hoàn toàn khỏi `liva-ui/src/composables/useGateway.ts#connect`: ngoài Tauri `connect` đặt `isConnected = false`, nhả `isProfileLoading = false`, `sendMsg` trả `false`, và `getRawWs()` luôn trả `null`.

### 3.3 `useWidgetTransport` — kênh của widget

`liva-ui/src/composables/useWidgetTransport.ts#useWidgetTransport` là đường vận chuyển riêng của `WidgetApp.vue`.

- **Kết nối.** Trong Tauri, `connectWebSocket` (tên giữ từ thời WebSocket) tạo một `Channel<VoiceIpcEvent>` và gọi `voice_subscribe` với kênh đó, rồi bọc kênh trong một đối tượng giả WebSocket (`readyState: 1`, `send` nhận chuỗi JSON và chuyển cho `sendMsg`) để mã cũ dùng tiếp được (`liva-ui/src/composables/useWidgetTransport.ts:351-392`).
- **Gửi lệnh** (`sendMsg` trong `liva-ui/src/composables/useWidgetTransport.ts#useWidgetTransport`). `interrupt` thành `voice_interrupt { epoch_id }`. Lệnh khác gửi qua `native_ipc_call`, và kết quả được đổi thành sự kiện cho `handleGatewayMessage` theo đúng tên mà gateway WebSocket cũ từng đẩy: `get_config` thành `config_data`, `get_user_profile` thành `user_profile`, lệnh khác thành `<lệnh>_response` với payload là kết quả (`liva-ui/src/composables/useWidgetTransport.ts#responseEventFor`); lỗi thành `<lệnh>_error` với `{ command, error }` (`liva-ui/src/composables/useWidgetTransport.ts#errorEventFor`). Tên không có nhánh trong `handleGatewayMessage`, như `get_avatar_models_response` hay `vision:capture_response`, bị bỏ qua.
- **Chat gõ chữ** (`streamChatTurn` trong `liva-ui/src/composables/useWidgetTransport.ts#useWidgetTransport`). `user_voice_command { text }` (từ ô chat, từ `sendLIVAMessage` của nút trong bong bóng, hoặc từ nhận dạng Web Speech dự phòng) thành `chat:completion` qua `native_ipc_call_stream`, payload `{ messages: [{ role: "user", content: text }], stream: true }` (`liva-ui/src/composables/useWidgetTransport.ts#buildChatCompletionPayload`). Transport nghe `ipc-stream:<reqId>` trước khi gọi, rồi phát cho `handleGatewayMessage` đúng chuỗi sự kiện của gateway cũ: `ai_thinking_start` → `ai_stream_start` ở mảnh có chữ đầu tiên → mỗi mảnh `{ textChunk, isThought }` thành `ai_stream_chunk` → `{ text }` trả về từ `invoke` thành `ai_spoken_response` → `ai_thinking_end`. Giá trị trả về của `invoke` là nguồn sự thật cho câu trả lời cuối: vỏ chuyển mảnh lên cửa sổ bằng một task riêng (`liva-desktop/src-tauri/src/lib.rs#native_ipc_call_stream`), nên mảnh có thể tới sau khi `invoke` đã trả về, và mảnh tới muộn bị bỏ. Khi lõi lỗi (ví dụ `No model loaded`), `liva-native-core/src/lib.rs#handle_chat_completion_scoped` không gửi mảnh `done` và `invoke` bị từ chối; bong bóng hiện `⚠️ <lỗi>`. Transport huỷ nghe khi `invoke` xong, khi đóng, hoặc sau `liva-ui/src/composables/useWidgetTransport.ts#WIDGET_STREAM_SAFETY_TIMEOUT_MS` = 300 000 ms. Lõi không gọi TTS cho `chat:completion`, nên câu trả lời gõ chữ chỉ hiện chữ, không có tiếng; gateway cũ thì đọc cả câu trả lời gõ chữ (`speak_text` trong `websocket/dialogue.rs`, xem `git show f041c087^:liva-native-core/src/websocket/dialogue.rs`).
- **Nhận** (`handleVoiceIpcEvent`). `Speaker` được dựng lại thành bộ đệm `[turn_epoch u32][sample_rate u32][f32…]` (thiếu `sample_rate` thì lấy 24 000 Hz, `liva-ui/src/composables/useWidgetTransport.ts:331`) và truyền kèm `seq_id` tuỳ chọn (Tauri đọc `data.seq_id`; đường WS mock trong test đọc header `view.getUint32(1, true)`) sang `onSpeakerBinary`; khi chunk phát hết tự nhiên (`onended`), `WidgetApp.vue` gửi `native_ipc_call` `voice:ack_playing { turn_epoch, seq_id }` (bỏ qua nếu chunk bị dừng/flush hoặc vắng `seq_id`, lỗi IPC chỉ ghi log; `liva-ui/src/composables/useSpeakerPlayback.ts#useSpeakerPlayback`). `Viseme` thành JSON `{ turnEpoch, baseSeqId, cues }` cho `onVisemeBinary`; `Flush` thành `onFlushBinary(seq_id)`; `TextEvent` thành `{ event, payload }` cho `liva-ui/src/WidgetApp.vue#handleGatewayMessage`. Kiểu `liva-ui/src/composables/useWidgetTransport.ts#VoiceIpcEvent` viết tay, xem [IPC mục 7](../01-kien-truc/04-giao-thuc-ipc-tauri-v2.md#7-an-toàn-kiểu-dữ-liệu-giữa-rust-và-typescript).
- **Ngoài Tauri.** Trong Tauri, nếu `voice_subscribe` lỗi thì dừng fail-closed (`engineStatus = 'error'`, không bao giờ rơi xuống WebSocket, `liva-ui/src/composables/useWidgetTransport.ts:408-414`). Nhánh `ws://127.0.0.1:0/ws` chỉ mở khi `!isTauri && import.meta.env?.MODE === 'test'` cho unit test `MockWebSocket` (`liva-ui/src/composables/useWidgetTransport.ts:419-422`, `liva-ui/src/composables/useWidgetTransport.ts:510-518`), và bị Vite loại khỏi bản build production.

### 3.4 Sự kiện widget chờ và sự kiện lõi thực sự phát

Trong Tauri, widget nhận từ lõi hai nguồn: sự kiện của kênh thoại, và kết quả lệnh mà `useWidgetTransport` đổi thành sự kiện cùng tên với gateway cũ (mục 3.3). `liva-ui/src/WidgetApp.vue#handleGatewayMessage` xử lý **29** tên sự kiện (đếm các so sánh `data.event === '…'` trong hàm). Tìm từng tên dạng chuỗi `"<tên>"` trong `liva-native-core/src`, `liva-desktop/src-tauri/src` và `crates/*/src` thì chỉ **2** tên có nơi phát ở lõi: `tool_start` và `tool_result` (`liva-native-core/src/llm/tool_calling.rs#tool_start_event`, `liva-native-core/src/llm/tool_calling.rs#tool_result_event`). Kênh thoại còn phát `voice:turn_arbitration` (`liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::ingest_mic_chunk`), `wake_word_triggered` và `wake_probe_rejected` (`liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::evaluate_wake_probe`), nhưng `handleGatewayMessage` không xử lý ba tên này; kết quả đánh thức widget lấy từ giá trị trả về của `voice_wake_probe` (mục 4.3).

**13** tên do chính `useWidgetTransport` phát: `config_data`, `user_profile` (kết quả lệnh nạp lúc kết nối); `ai_thinking_start`, `ai_stream_start`, `ai_stream_chunk`, `ai_spoken_response`, `ai_thinking_end` (chat gõ chữ); `message:pending_response`, `message:confirm_response`, `message:cancel_response` và ba tên `message:*_error` tương ứng (thẻ xác nhận gửi tin).

**14** tên còn lại là hợp đồng của gateway WebSocket cũ và không còn nơi phát: `config_updated`, `profile_updated_success`, `eco_mode_changed`, `avatar_demote`, `avatar_restore`, `debug_log`, `stt_fallback_activated`, `stt_fallback_deactivated`, `ai_stream_reset`, `ai_expert_suggestion`, `audio_ducking`, `vision_inspect`, `vision_inspect_clear`, `ai_audio_chunk`. Ví dụ `ai_spoken_response` biến mất khỏi `liva-native-core/src` ở `f041c087` (`git log -S'ai_spoken_response' -- liva-native-core/src`; ngay trước commit đó chuỗi còn trong `websocket.rs` và `websocket/dialogue.rs`). Trạng thái theo tính năng:

| Tính năng của widget | Sự kiện nó chờ | Trạng thái trong Tauri |
|---|---|---|
| Hiện chữ câu trả lời trong bong bóng chat | `ai_stream_start`, `ai_stream_chunk`, `ai_spoken_response`, `ai_thinking_*` | Gõ chữ: **[OK]**, chữ hiện dần theo mảnh (mục 3.3). Lượt thoại: **[THIẾU]** — có tiếng (`Speaker`) và khẩu hình (`Viseme`) nhưng lõi không đẩy chữ của lượt thoại lên widget |
| Cảm xúc/động tác avatar theo thẻ `[happy]`, `[wave]`, `[anim:ID]` | Chữ trong `ai_stream_chunk`, được tách thẻ trong `StreamBatcher` của widget (`liva-ui/src/WidgetApp.vue#streamBatcher`) | Gõ chữ: **[OK]** khi lời đáp có thẻ — mảnh của `chat:completion` giữ nguyên thẻ, vì chỉ đường TTS mới lọc thẻ (`liva-native-core/src/tts/avatar_control.rs#AVATAR_CONTROL_TAGS`). Lượt thoại: **[THIẾU]** — lõi lọc thẻ khỏi lời nói nhưng không gửi riêng cho giao diện |
| Thẻ xác nhận gửi tin nhắn | `message:pending_response`, `message:confirm_response`, `message:cancel_response`, `message:*_error` | **[OK]**: thẻ hiện khi `message:pending` có bản nháp (hỏi lúc kết nối và sau mỗi `ai_spoken_response`); bấm gửi hay huỷ đều nhận phản hồi nên nút không kẹt |
| Đổi engine/mô hình avatar theo cấu hình | `config_data`, `config_updated` (`liva-ui/src/WidgetApp.vue#applyWidgetConfig`) | **[MỘT PHẦN]** — `config_data` tới một lần lúc kết nối, nên lựa chọn ở dashboard có hiệu lực khi widget nạp lại; lõi không phát `config_updated`, nên đổi lúc đang chạy không tới widget |
| Giảm âm lượng khi người dùng chen lời, chỉ điểm trên màn hình, Eco Mode | `audio_ducking`, `vision_inspect`, `eco_mode_changed`, `avatar_demote` | **[THIẾU]** — không có nơi phát |

`liva-ui/tests/components/WidgetAppTauri.test.ts` kiểm đường Tauri: mount `WidgetApp.vue` với `TauriAdapter`, chỉ mock `invoke`, `listen` và `Channel` của `@tauri-apps/api`, phát mảnh trên `ipc-stream:<reqId>` đúng hình lõi tuần tự hoá, rồi đọc chữ trong bong bóng (cả khi lõi trả lỗi), `config_data` và thẻ xác nhận. Bốn test này đỏ trên bản `useWidgetTransport.ts` trước bản sửa N8 (chạy thử 30/11/2026). `liva-ui/tests/components/WidgetApp.test.ts` vẫn bơm sự kiện qua `MockWebSocket`, tức đường trình duyệt.

## 4. Widget

### 4.1 Engine avatar

`WidgetApp.vue` nạp lười hai engine bằng `defineAsyncComponent`: `liva-ui/src/WidgetApp.vue#VRMEngine` (three.js + `@pixiv/three-vrm`; FBX qua `FBXLoader` trong `liva-ui/src/composables/use3DModel.ts:11`) và `liva-ui/src/WidgetApp.vue#Live2DEngine` (pixi.js 6 + `pixi-live2d-display/cubism2`, nạp động ở `liva-ui/src/components/Live2DEngine.vue:37-39`).

- Lúc mount, kết quả `liva-ui/src/utils/HardwareDetector.ts#profileHardware` chỉ được ghi log; engine bị ép về 3D với `liva-ui/src/WidgetApp.vue#DEFAULT_WIDGET_MODEL` = `models/vrm/Liva.vrm` (`liva-ui/src/WidgetApp.vue:1066-1076`). File đó không có trong repo: `.gitignore` loại `*.vrm`. Nạp hỏng thì `VRMEngine` chỉ đặt `loadError`, không có mô hình dự phòng (`liva-ui/src/components/VRMEngine.vue#loadSelectedModel`).
- Tài nguyên có sẵn trong repo: hai mô hình `.fbx` trong `liva-ui/public/models/vrm/`, mô hình Live2D `pio` trong `liva-ui/public/assets/models/pio/`, sáu hoạt ảnh Mixamo `.fbx` trong `liva-ui/public/animations/mixamo/`, và 28 hoạt ảnh VRMA trong `liva-ui/public/animations/vrma/` (`liva-ui/src/composables/vrmaClipLoader.ts#loadVrmaClip` qua `@pixiv/three-vrm-animation`; `liva-ui/src/composables/mixamoClipLoader.ts#loadMixamoAnimationSet` chọn loader theo đuôi `.vrma`/`.fbx` và giữ nguyên `DEFAULT_MIXAMO_CLIP_PATHS`).
- Chỉ `config_data`/`config_updated` mới đổi được engine và mô hình. Trong Tauri, `config_data` là kết quả `get_config` lúc widget kết nối, nên cấu hình đã lưu được áp dụng ngay sau mặc định trên; không có `config_updated` (mục 3.4). `liva-ui/src/utils/HardwareDetector.ts#detectOptimalEngine` chỉ được `AvatarGallery.vue` dùng cho chế độ `auto`.

### 4.2 Vẽ avatar trong worker

- `liva-ui/src/composables/useAvatarWorkerBridge.ts#useAvatarWorkerBridge` kiểm `Worker`, `transferControlToOffscreen` và `OffscreenCanvas` (`liva-ui/src/composables/useAvatarWorkerBridge.ts#checkOffscreenCanvasSupport`). Đủ thì chuyển canvas sang `liva-ui/src/workers/avatarWorker.ts` (module worker); thiếu hoặc tạo worker lỗi thì vẽ trên luồng chính bằng `liva-ui/src/composables/use3DModel.ts#use3DModel` (`liva-ui/src/composables/useAvatarWorkerBridge.ts:706-721`).
- Để Vite đóng gói `avatarWorker` thành JS thay vì chép file `.ts` thô, `initBridge` trong `liva-ui/src/composables/useAvatarWorkerBridge.ts:643-654` giữ nguyên mẫu gọi nội tuyến `new Worker(new URL('../workers/avatarWorker.ts', import.meta.url), { type: 'module' })` ở nhánh mặc định (tách nhánh `options.workerUrl` ra ngoài). Nếu worker lỗi bất đồng bộ, `handleWorkerError` (`liva-ui/src/composables/useAvatarWorkerBridge.ts:555-571`) từ chối promise nạp model đang chờ và gọi `onError` để `VRMEngine.vue` gán `loadError`. Đầu ra `liva-ui/dist` được kiểm ngay sau bước build bằng `scripts/check-ui-dist.mjs#kiemTraDist`.
- Worker chỉ có đường nạp VRM (`liva-ui/src/workers/avatarWorker.ts#loadVRMModel`, `GLTFLoader` + `VRMLoaderPlugin`) và không import `FBXLoader`; nạp FBX chỉ có trong `use3DModel.ts`.
- Theo dõi khuôn mặt bật bằng nút camera trong `liva-ui/src/components/VRMEngine.vue#toggleCamera`, chạy `liva-ui/src/composables/useFaceTracking.ts#useFaceTracking` với worker `liva-ui/src/workers/faceTrackingWorker.ts#initLandmarker` (MediaPipe, model `public/assets/models/face_landmarker.task`). Mặc định tắt.

### 4.3 Đường thoại

`liva-ui/src/composables/useVoicePipeline.ts#useVoicePipeline` có bốn trạng thái `OFF`, `PASSIVE`, `ACTIVE`, `PROCESSING` (`liva-ui/src/composables/useVoicePipeline.ts#UseVoicePipelineReturn`).

- Micro: `getUserMedia` xin 16 kHz (`liva-ui/src/composables/useVoicePipeline.ts:671`), `AudioContext` 16 000 Hz (`liva-ui/src/composables/useVoicePipeline.ts:689`), AudioWorklet `liva-ui/src/worklets/mic-capture.worklet.js` cắt khung 256 mẫu (hằng `DEFAULT_FRAME_SIZE`). Lỗi micro được phân loại để giao diện báo khác nhau (`liva-ui/src/composables/useVoicePipeline.ts#VoicePipelineErrorKind`).
- `PASSIVE`: khung mic vào `liva-ui/src/workers/LivaWakeWorker.ts#processAudioFrame`, bộ cắt câu theo năng lượng RMS với bộ đệm vòng `RING_SAMPLES` = 64 000 mẫu. Mỗi câu ứng viên gửi `voice_wake_probe { seqId, samples }`; kết quả `matched` gọi callback đánh thức, callback chuyển `PASSIVE` sang `ACTIVE` (`liva-ui/src/composables/useVoicePipeline.ts:443-492`, `liva-ui/src/composables/useVoicePipeline.ts:592-598`). Lõi chấm bằng classifier hoặc STT (`liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::evaluate_wake_probe`).
- `ACTIVE`/`PROCESSING`: mỗi khung gửi `voice_mic_chunk { seqId, samples }`, mẫu chuyển thành mảng JSON bằng `Array.from` (`liva-ui/src/composables/useVoicePipeline.ts:763-771`). Không có tiếng trong 15 000 ms thì về `PASSIVE` (`liva-ui/src/composables/useVoicePipeline.ts:602-610`). Ngắt lời gọi `voice_interrupt` (`liva-ui/src/composables/useVoicePipeline.ts:1047-1054`).
- Loa: `liva-ui/src/composables/useSpeakerPlayback.ts#useSpeakerPlayback` xếp lịch các đoạn PCM nối tiếp nhau trên một con trỏ thời gian; widget dùng pre-roll 0,08 s, gain tổng và analyser (`liva-ui/src/WidgetApp.vue#speaker`). `liva-ui/src/utils/speakerFrame.ts#SpeakerEpochGate` bỏ âm thanh của lượt cũ. Mốc viseme neo vào đồng hồ `AudioContext` lúc đoạn PCM được xếp lịch (`liva-ui/src/utils/phonemeLipSync.ts#noteChunkScheduled`). Khi loa bắt đầu phát, widget tạm ngưng nạp mic cho bộ đánh thức để không tự nghe tiếng mình.

### 4.4 Vùng tương tác cho click xuyên qua

`liva-ui/src/composables/useWidgetWindow.ts#useWidgetWindow` gom các hình chữ nhật: khung chat, danh sách tin nhắn (khi mở rộng), cụm biểu tượng nhỏ, bảng công cụ, các vùng bổ sung trong `extraZoneRefs` (dùng cho đèn báo ghi U20 ở góc trên-trái để luôn bấm dừng được cả khi đang ở Ghost Mode) và khung avatar nới thêm 12 px; trong lúc kéo avatar thì lấy cả cửa sổ. Danh sách chỉ được gửi qua `update_interactive_zones` khi khác lần trước (so chuỗi JSON). Chu kỳ quét 150 ms, chậm lại 500 ms sau 3 lần liên tiếp không đổi, và trở về 150 ms khi danh sách đổi hoặc khi trạng thái thu gọn, kéo, số tin nhắn hay bảng công cụ đổi (`liva-ui/src/composables/useWidgetWindow.ts:109-235`). Phía Rust ở [liva-desktop mục 4](./07-liva-desktop-src-tauri.md#4-click-xuyên-qua-widget-ghost-mode).

### 4.5 Thành phần khác của widget

| Thành phần | Hành vi | Trạng thái |
|---|---|---|
| Bảng công cụ (`ToolPanel.vue`) | `tool_start` mở bảng ở trạng thái đang chạy và đưa avatar tới cạnh bảng; `tool_result` chuyển sang xong hoặc lỗi; quá `TOOL_PRESENTATION_TIMEOUT_MS` = 30 000 ms không có kết quả thì báo lỗi (`liva-ui/src/WidgetApp.vue#TOOL_PRESENTATION_TIMEOUT_MS`) | **[OK]** cho lượt thoại |
| Đồng hồ tài nguyên (`ResourceMeter.vue`) | Gọi `get_system_status` qua `useGateway` mỗi `NHIP_MS` = 2000 ms (`liva-ui/src/components/ResourceMeter.vue#NHIP_MS`); kết quả được đọc vì đi qua `mapTauriResponse` | **[OK]** |
| Nút mở dashboard | `invokeBackend('open_dashboard')` | **[OK]** |
| Ô chat gõ chữ | `liva-ui/src/WidgetApp.vue#sendMessage` gửi `user_voice_command`; transport đổi thành `chat:completion` có luồng mảnh, chữ hiện dần trong bong bóng, lỗi của lõi hiện thành `⚠️ <lỗi>` (mục 3.3) | **[OK]** — kiểm bằng `liva-ui/tests/components/WidgetAppTauri.test.ts`; chưa chạy thử trong bản build Tauri |
| Đèn báo ghi màn hình U20 (`data-testid="u20-recording-badge"`) | Viên thuốc góc trên-trái `"● Đang ghi"` không cho ẩn trong `WidgetApp.vue`, mặc định fail-closed `false`; đồng bộ qua `consent:get` lúc mount và sự kiện Tauri `consent:changed` (ẩn ngay khi tạm dừng `game_mode` hoặc khi thu hồi); đăng ký vào `extraZoneRefs` để bấm được trong Ghost Mode; 1 click gọi `consent:revoke` (lệnh một chiều của `TauriWidget`) | **[OK]** — kiểm bằng `liva-ui/tests/components/WidgetAppTauri.test.ts` |
| Ctrl+Shift+S | Gửi `vision:capture`; kết quả tới thành `vision:capture_response` nhưng `handleGatewayMessage` không có nhánh cho nó, cờ `isSensing` tự tắt sau 30 000 ms (`liva-ui/src/WidgetApp.vue#handleKeydown`) | **[THIẾU]** |

## 5. Dashboard

`liva-ui/src/DashboardApp.vue` là khung một trang: thanh tiêu đề tự vẽ (`TitleBar.vue`: thu nhỏ, phóng to/thu về, nút đóng chỉ **ẩn** cửa sổ — `liva-ui/src/components/dashboard/TitleBar.vue#close`), thanh bên 14 mục + mục Cài đặt (thêm `reports` ở N22b và `cup` ở D14) (`liva-ui/src/components/dashboard/Sidebar.vue#settingsItem`), vùng nội dung bọc `<KeepAlive>` và thanh trạng thái. `onMounted` gọi `gateway.init()`. Các lớp phủ:

- Đang nạp hồ sơ: hiện khi `isProfileLoading`; trong Tauri cờ này tắt ngay ở `connect`.
- Form làm quen (`OnboardingForm.vue`): hiện khi hồ sơ rỗng, kiểm sau 3500 ms (`liva-ui/src/DashboardApp.vue#needsOnboarding`, `liva-ui/src/DashboardApp.vue:105-111`); gửi `update_user_profile`.
- "Smart GPU Wizard": chỉ hiện khi `gpuSetupStatus` khác rỗng, mà giá trị này không còn nơi đặt sau khi N4 gỡ nhánh WebSocket `gpu_setup_progress`. **[THIẾU]**
- Lỗi render bắt bằng `onErrorCaptured` được in nguyên văn kèm stack vào vùng nội dung.

`liva-ui/src/DashboardApp.vue#pageMap` ánh xạ 15 trang (đếm `markRaw(` trong file; N22b thêm `reports`, D14 thêm `cup`). Danh sách lệnh lấy bằng cách tìm `sendMsg('…')` và các hàm bọc (`updateConfig`, `saveUserProfile`, `askVision`, `startScreenWatch`) trong từng file; tất cả lệnh dưới đây nằm trong `liva-native-core/src/authorization/mod.rs#DASHBOARD_COMMANDS`, trừ chỗ ghi rõ.

| Trang | Component | Việc làm | Lệnh gửi lõi | Trạng thái |
|---|---|---|---|---|
| `avatar` | `AvatarGallery.vue` | Liệt kê mô hình 3D/2D, nhập thư mục bằng hộp thoại của `plugin-dialog`, xoá, chọn mô hình và engine; mở VRoid Hub, Mixamo | `get_avatar_models`, `get_config`, `import_avatar_folder`, `delete_avatar_model`, `update_config` (`liva-ui/src/components/dashboard/AvatarGallery.vue#triggerFolderPick`) | **[OK]** phía dashboard; widget áp dụng lựa chọn khi nạp lại, không áp dụng ngay (mục 3.4) |
| `ai` | `AISettings.vue` | Chọn local/cloud (cloud tạm khoá), chọn file router/expert/mmproj (để trống mmproj = tự động theo manifest cho model mặc định) bằng hộp thoại, hiển thị tham số sinh | `get_config`, `update_config` | **[OK]** cho phần GGUF cục bộ (`provider`, `localModelsDir`, `routerModel`, `expertModel`, `mmprojModel`); Cloud và tham số sinh ở trạng thái chưa hoạt động (K34) |
| `api` | `ApiManagementView.vue` | Cấu hình tích hợp công khai và các ô nhập bí mật chỉ-ghi (`liva-ui/src/components/dashboard/ApiManagementView.vue#SECRET_KEYS`) | `update_config`; `store_vault_secret`, `vault_secret_present` | **[MỘT PHẦN]** — giá trị trong vault chỉ được đọc lại để kiểm có/không: `liva-desktop/src-tauri/src/lib.rs#read_vault_key` có một nơi gọi là `liva-desktop/src-tauri/src/lib.rs#vault_secret_present`, và tìm `ai/cloud_api_key` trong `liva-native-core/src` không ra kết quả; chưa có đường đưa bí mật tới lõi |
| `voice` | `VoiceManagementView.vue` | Trạng thái và hồ sơ giọng, chọn giọng VieNeu, nghe thử (phát qua bộ phát của lõi), lưu cấu hình giọng | `get_voice_status`, `get_voice_profiles`, `select_voice_profile`, `update_config`, `voice:list_vieneu_voices`, `voice:set_vieneu_voice`, `voice:tts_speak` | **[OK]**. Huấn luyện giọng: từ N9 (`4eadc780`) hai nút Start/Stop training đã bị gỡ vì lõi không có lệnh `start_voice_training`/`stop_voice_training` (không nằm trong `DASHBOARD_COMMANDS`, không có nhánh trong `liva-native-core/src/lib.rs#handle_command`); màn hình hiện dòng "đang phát triển" (`data-testid="training-unavailable"`) và không gửi lệnh huấn luyện (test `liva-ui/src/components/dashboard/__tests__/N9Wiring.test.ts`) |
| `tasks` | `TaskManager.vue` | Thêm/sửa/xoá tác vụ, chat lập kế hoạch với LLM | `get_tasks`, `add_task`, `update_task`, `delete_task`, `task_plan_chat` | **[MỘT PHẦN]** — `mapTauriResponse` không có nhánh cho `add_task`/`update_task`/`delete_task` và view không gửi lại `get_tasks` sau ba lệnh đó (chỉ khi mount, khi trang được kích hoạt lại và sau khi kế hoạch xong), nên danh sách không cập nhật ngay; `liva-ui/src/components/dashboard/TaskManager.vue#addTask` mở chat kế hoạch cho phần tử đầu của danh sách cũ |
| `bi` | `UnderDevelopmentView.vue` (giữ chỗ) | Từ N9 chỉ hiện tên màn và dòng "Đang phát triển", không có số liệu | Không có | **[THIẾU]** — lõi chưa có lệnh truy vấn BI. `liva-ui/src/components/dashboard/BiAnalyticsView.vue` (số liệu cứng) vẫn nằm trong repo nhưng `liva-ui/src/DashboardApp.vue#pageMap` không còn nhập nó |
| `obsidian` | `UnderDevelopmentView.vue` (giữ chỗ) | Như trên | Không có | **[THIẾU]** — lõi chưa có lệnh đồng bộ Obsidian. `liva-ui/src/components/dashboard/ObsidianVaultView.vue` (ghi chú cứng) vẫn nằm trong repo nhưng `liva-ui/src/DashboardApp.vue#pageMap` không còn nhập nó |
| `memory` | `MemoryViewer.vue` (+ 3 component con trong `memory/`) | Xem các tầng ký ức, gộp ký ức, xoá fact, khởi động lại app bằng `relaunch()` của `plugin-process` (`liva-ui/src/components/dashboard/MemoryViewer.vue#khoiDongLai`) | `get_memory_data`, `consolidate_memory`, `delete_memory_fact` | **[OK]** |
| `skills` | `SkillsView.vue` | Danh sách skill/công cụ, chính sách Auto/Ask/Block, preset hồ sơ agent | `get_skills_list`, `toggle_skill`, `toggle_all_skills` | **[OK]**; nút kiểm tra skill đã gỡ ở N9 (`4eadc780`) vì lõi không có lệnh kiểm skill (bản cũ chỉ chờ `setTimeout` rồi tự báo khả dụng); nút chính sách vẫn gửi `toggle_skill` (test `liva-ui/src/components/dashboard/__tests__/N9Wiring.test.ts`) |
| `system` | `SystemView.vue` | Tình trạng các dịch vụ, bộ nhớ, preflight; hỏi lại mỗi 3000 ms khi trang đang mở (`liva-ui/src/components/dashboard/SystemView.vue#startPoll`) | `get_system_status`, `get_preflight_status` | **[OK]** |
| `vision` | `VisionView.vue` | Hỏi về màn hình; canh chừng thay đổi màn hình | `vision:ask`; canh chừng: `vision:capture` → `vision:remove_region` | Hỏi: **[MỘT PHẦN]** — tự chọn mmproj mặc định của nhóm `vision` khi đã tải profile `full` với router mặc định (hoặc đặt tay trong `AISettings.vue`), và trên Windows cần bản build release (`liva-native-core/src/llm/engine.rs:1419-1435`). Canh chừng: **[THIẾU]** trong Tauri — `mapTauriResponse` chưa có nhánh `vision:capture` nên nút kẹt ở trạng thái "đang bật" (vòng poll WebSocket cũ đã gỡ ở N4) |
| `reports` | `ReportsView.vue` + `liva-ui/src/components/dashboard/reports/useReports.ts#useReports` | Sổ báo cáo của Lyra (N22b, `c2ae49e1`): danh sách mới nhất trước kèm mức `info`/`important`/`urgent`, nguồn, thời gian tương đối; lọc chưa đọc; mở một mục để xem nội dung (mở là đánh dấu đã đọc); đánh dấu tất cả đã đọc; báo cáo bị khoá hiện thông báo thay vì nội dung | `reports:list` (`limit` 200, `unread_only`), `reports:mark_read` (`id` hoặc `all: true`), gọi qua `native_ipc_call` bằng `invokeBackend` chứ không qua `sendMsg` vì cần kết quả và lỗi quyền (`liva-ui/src/components/dashboard/reports/useReports.ts#useReports`); cả hai nằm trong `DASHBOARD_COMMANDS` | **[OK]** theo test vitest `liva-ui/src/components/dashboard/reports/__tests__/ReportsView.test.ts` (11 ca, đếm `it(`); chưa chạy trên vỏ Tauri thật. Nguồn báo cáo ở lõi: model không nạp được lúc khởi động (N22a) và, từ N28 (`158545ea`), hạn chót Sirius và thẻ cần ôn Vega khi đặt `SIRIUS_HUB`/`VEGA_HUB` (chưa chạy với dữ liệu thật; xem [lộ trình](../04-ke-hoach/01-lo-trinh.md), hàng N22 và N28). `liva-ui/src` không gọi `reports:refresh_learning` (grep 30/11/2026: 0 kết quả) |
| `cup` | `CupView.vue` + `liva-ui/src/components/dashboard/cup/useCup.ts#useCup` + `liva-ui/src/utils/qrSvg.ts#renderQrSvg` | Màn ghép đôi và quản lý Cốc Body Link v1 (D14, D48): trạng thái bật/tắt/lỗi khởi động (`startupError`), thiết bị đang nối và hiện diện; hiển thị 3 trạng thái micro của Cốc (`listening` / `muted` kèm banner nổi bật / `unknown`, không suy `null` thành đang nghe) đồng bộ theo sự kiện Tauri `cup:status` và bảo vệ thứ tự `statusSeq`/`micMuteSeq` (`liva-ui/src/components/dashboard/cup/useCup.ts#shouldAcceptCupStatusUpdate`), tuyệt đối không có nút bật/tắt mic từ xa; nút ghép đôi hiển thị mã 6 số + mã QR SVG ngoại tuyến không phụ thuộc + đếm ngược TTL 120 s (không ghi mã/`qrUri` ra log, `console` hay storage); danh sách thiết bị đã ghép, gỡ từng thiết bị và gỡ tất cả có hộp xác nhận | `cup:status`, `cup:pair_start`, `cup:pair_cancel`, `cup:unpair` (`deviceId` hoặc `all: true`) gọi qua `native_ipc_call` bằng `invokeBackend` (chỉ cửa sổ Dashboard được cấp quyền trong `DASHBOARD_COMMANDS`) + sự kiện đẩy `cup:status` | **[OK]** theo test vitest `liva-ui/src/components/dashboard/cup/__tests__/CupView.test.ts` và `liva-ui/tests/utils/qrSvg.test.ts`, kèm xem trước `vite dev` với `MockWebAdapter` |
| `profile` | `UserProfile.vue` | Hồ sơ người dùng, trong đó có ngôn ngữ giao diện | `get_user_profile`, `update_user_profile` | **[OK]** |
| `settings` | `SettingsView.vue` (+ `ObservationConsentPanel.vue`) | Cấu hình chung, xoá trí nhớ, công tắc đồng ý quan sát thụ động U20 kèm trạng thái 3 mức (`Đang ghi` / `Đang tạm dừng (game_mode)` / `Không có gì đang được ghi`), thanh hạn mức lưu trữ (7 ngày / 20.000 dòng / 50 MB) và nút xoá ngay 1 chạm | `get_config`, `update_config`, `memory:delete_subject` (`liva-ui/src/components/dashboard/SettingsView.vue#confirmReset`), `consent:get`, `consent:grant`, `consent:revoke`, `consent:stats`, `consent:purge` | **[OK]** |

## 6. i18n, trạng thái, kiểu và tiện ích

- **i18n.** `liva-ui/src/composables/useI18n.ts#useI18n` chọn từ điển theo `userProfile.language` của `useGateway`, mặc định `vi-VN`; thiếu khoá thì hiện nguyên tên khoá. Có hai từ điển `en-US` và `vi-VN` (`liva-ui/src/composables/useI18n.ts#dictionaries`), mỗi bên 267 khoá và cùng một tập khoá (đếm bằng regex khoá ở đầu dòng trong hai object `enUS`, `viVN` của bản tại `445e30ca`). Từ N22b (`c2ae49e1`) mỗi bên thêm khoá `nav_reports` và các khoá `rep_*` của màn sổ báo cáo: 50 dòng khoá được thêm vào cả hai object (đếm bằng regex trên diff), tức 25 mỗi bên nếu hai bên đều nhau; tổng mới chưa đếm lại. Tham số `{tên}` được thay bằng `String.replace` với mẫu chuỗi, nên chỉ lần xuất hiện đầu tiên được thay. Chuỗi hiển thị dùng tên Lyra từ `0f369d95`.
- **Trạng thái.** Không có Pinia, Vuex hay vue-router (`liva-ui/package.json`). Trạng thái dùng chung nằm trong `ref` cấp module của `useGateway.ts` (mục 3.2); danh sách thông báo giữ theo cùng cách (`liva-ui/src/composables/useToast.ts#toasts`).
- **Kiểu.** Kiểu cấu hình và sự kiện dùng chung (`LivaConfig`, `IpcClientCommand`, alias `@deprecated` `WSClientEvent`, `TaskPlanReplyPayload`…) lấy từ gói workspace `liva-common` (`packages/liva-common`). Kiểu cục bộ: gói tin widget trong `liva-ui/src/types/gateway.ts#GatewayMessage`, trạng thái bảng công cụ trong `liva-ui/src/types/ui.ts`, khai báo bổ sung cho three.js trong `liva-ui/src/types/three-shims.d.ts`.
- **Tiện ích chính** trong `liva-ui/src/utils/`:
  - `liva-ui/src/utils/logger.ts#logger` bọc `console` với tiền tố `[LIVA][MỨC][kênh]`; đây là file duy nhất tắt quy tắc `no-console`.
  - `liva-ui/src/utils/fetch.ts#safeFetch` bọc `fetch` với `AbortController`, hết giờ mặc định 5000 ms, không ném lỗi khi HTTP 4xx/5xx.
  - `liva-ui/src/utils/voiceFrame.ts#serializeVoiceFrame` và `liva-ui/src/utils/speakerFrame.ts#parseSpeakerPayload` mã hoá/giải mã khung nhị phân 9 byte đầu; trong Tauri chỉ còn dùng cho bộ đệm loa dựng lại ở mục 3.3.
  - `liva-ui/src/utils/streamBatcher.ts#StreamBatcher` gom mảnh chữ; `liva-ui/src/utils/richText.ts#renderSafeRichText` dựng HTML an toàn cho bong bóng chat.
  - `liva-ui/src/utils/avatarControlTags.ts#AVATAR_EMOTIONS` và `liva-ui/src/utils/avatarControlTags.ts#AVATAR_ACTIONS` (6 + 5 thẻ) phải khớp danh sách 11 thẻ ở `liva-native-core/src/tts/avatar_control.rs#AVATAR_CONTROL_TAGS`; không có kiểm tra tự động nào giữa hai bên.

## 7. Quy tắc mã và kiểm thử

**ESLint.** Cấu hình nằm ở `eslint.config.js` gốc repo. Với file TS/Vue: `no-console` là lỗi; `no-restricted-syntax` cấm gọi `fetch` thuần (phải dùng `safeFetch()`) và cấm `fs.*Sync`. File `.vue` được phân tích bằng `vue-eslint-parser` và cấm `any` tường minh; bộ quy tắc style của `eslint-plugin-vue` không bật. Bị loại khỏi lint: `liva-ui/tests/**`, mọi file `*.js` (gồm worklet và `public/*.js`), các file `*.config.*`. CI chạy `npx eslint . --max-warnings 0 --no-warn-ignored` trong `liva-ui/` (`.github/workflows/test.yml:63-65`); pre-commit chạy `eslint --max-warnings 0 --no-warn-ignored` trên các file `*.{ts,vue}` đã stage (`.lintstagedrc.json:2-4`). Chạy lại lúc viết (30/11/2026): exit 0.

**Kiểm kiểu.** Phải dùng `vue-tsc --noEmit -p tsconfig.app.json` như CI (`.github/workflows/test.yml:83-85`). `liva-ui/tsconfig.json` là cấu hình kiểu solution, `"files": []` chỉ kèm `references` (`liva-ui/tsconfig.json:1-7`), nên `tsc --noEmit` thường kiểm 0 file; `tsc` thường cũng không đọc được SFC `.vue`. `tsconfig.app.json` gom `src/**/*.ts`, `*.tsx`, `*.vue` (`liva-ui/tsconfig.app.json:13`). Script `build` dùng `vue-tsc -b`, chế độ build đi theo `references`. Chạy lại lúc viết: exit 0.

**Test.** Vitest với `jsdom`, `globals: true`, file setup `liva-ui/tests/setup.ts` thay `WebSocket` toàn cục bằng một lớp giả (`liva-ui/vitest.config.ts:7-14`). Có **58** file test: 57 `*.test.ts` + 1 `*.spec.ts` (đếm bằng `find liva-ui/tests`), gồm `components/` 18, `composables/` 20, `utils/` 13, `workers/` 3, `worklets/` 2, `platform/` 1 và `vite.config.test.ts` ở gốc `tests/`. Chạy `npx vitest run` trong `liva-ui/` ngày 30/11/2026 trên macOS, trên cây làm việc mà sau đó được commit ở `ee055d11`: 58 file, 629 test đạt, 12,70 s. Lệnh:

```bash
cd liva-ui
npx vitest run                # = npm run test
npm run test:coverage         # thêm độ phủ istanbul, áp ngưỡng
npx vue-tsc --noEmit -p tsconfig.app.json
```

`test:coverage` áp ngưỡng độ phủ toàn cục và ngưỡng riêng cho một số file (`liva-ui/vitest.config.ts:40`); `src/main.ts` và `src/App.vue` bị loại khỏi phép đo. Số đo độ phủ hiện tại ở [Kiểm thử và CI](../03-phat-trien-van-hanh/04-kiem-thu-va-ci.md).

## 8. Hạn chế đã biết

- **Lượt thoại không đẩy chữ lên widget.** Kết quả lệnh và lượt gõ chữ tới được widget (mục 3.3), nhưng lượt nói chỉ có tiếng (`Speaker`) và khẩu hình (`Viseme`): bong bóng không hiện chữ của lượt thoại và avatar không đổi biểu cảm theo thẻ trong lượt đó. 14 trong 29 sự kiện widget xử lý không có nơi phát, nên Eco Mode, giảm âm lượng khi chen lời và chỉ điểm trên màn hình không chạy, và đổi avatar ở dashboard chỉ tới widget khi widget nạp lại (mục 3.4).
- **Chat gõ chữ không gửi lịch sử hội thoại.** Mỗi lượt chỉ có một tin `user` (`liva-ui/src/composables/useWidgetTransport.ts#buildChatCompletionPayload`), trong khi `liva-native-core/src/lib.rs#handle_chat_completion_scoped` coi mọi tin đứng trước tin `user` cuối là lịch sử (cắt được khi thiếu context). Ngữ cảnh của lượt trước chỉ có thể tới qua truy hồi bộ nhớ dài hạn, mà truy hồi cần model embedding; câu tiếp nối kiểu "giải thích thêm" không thấy câu trả lời ngay trước nó.
- **Nút ngắt không huỷ lượt gõ chữ.** Khi widget đang nghĩ, nút mic gọi `liva-ui/src/WidgetApp.vue#interruptLIVA`, tức `voice_interrupt`; lượt `chat:completion` vẫn sinh tới hết và câu trả lời vẫn hiện. `liva-native-core/src/llm/engine.rs#request_cancel` chỉ được gọi từ lệnh `llm:cancel` (`liva-native-core/src/commands/llm.rs`), mà lệnh này không có trong `liva-native-core/src/authorization/mod.rs#WIDGET_COMMANDS`.
- **Lỗi lệnh trong Tauri phần lớn chỉ được ghi log.** `useGateway` chỉ ghi log khi `invoke` thất bại (trừ `vision:ask`); ví dụ trước N9 hai nút huấn luyện giọng bị lõi từ chối nhưng giao diện báo đã gửi (hai nút đã bị gỡ, mục 5). Ở widget, lỗi thành sự kiện `<lệnh>_error` và lỗi chat hiện trong bong bóng, nhưng ngoài chat chỉ ba nhánh `message:*_error` đọc sự kiện lỗi.
- **`isConnected` luôn `true` trong Tauri** (`liva-ui/src/composables/useGateway.ts#connect`), nên thanh trạng thái dashboard không phản ánh được tình trạng lõi.
- **Canh chừng màn hình kẹt** và **danh sách tác vụ không tự làm mới** trong Tauri (bảng mục 5).
- **Hai trang chưa có lõi — đã thay bằng màn giữ chỗ ở N9.** `bi` và `obsidian` từng hiển thị dữ liệu viết cứng như dữ liệu thật; nay hiện "Đang phát triển" (mục 5). Hai file component cũ chưa bị xoá khỏi repo.
- **Bí mật trong vault chưa được dùng** ngoài việc kiểm có/không; `deleteVaultSecret` không có nơi gọi.
- **Khung nhị phân bị gửi thêm vào lớp vỏ giả WebSocket — đã sửa ở N4 (`d86015b2`).** Trong Tauri, `useVoicePipeline.ts` kiểm `isTauriRuntime()` trước nhánh `wsRef`, nên khung `OP_WAKE_PROBE` và `OP_MIC_IN` chỉ đi qua lệnh Tauri (`voice_wake_probe`, `voice_mic_chunk`) và không còn gọi `wsRef.send` (`liva-ui/src/composables/useVoicePipeline.ts:454-501`, `liva-ui/src/composables/useVoicePipeline.ts:759-777`). Kiểm bằng `liva-ui/tests/composables/useVoicePipeline.test.ts`.
- **Mô hình mặc định không có trong repo** (`models/vrm/Liva.vrm` bị `.gitignore` loại) và không có mô hình dự phòng (mục 4.1). Mô hình FBX khi worker đang chạy sẽ đi vào đường nạp chỉ hỗ trợ VRM của worker (mục 4.2); chưa chạy thử trong webview.
- **Trang cũ `index.html` / `App.vue`.** Không có trong bản build; từ N4 (`d86015b2`) đã gỡ WebSocket cũ và chuyển `sendMessage` sang `platform.invokeBackend('native_ipc_call', ...)` (`liva-ui/src/App.vue#sendMessage`, `liva-ui/src/App.vue:118-120`). Đây vẫn là nơi duy nhất gọi `toggleGhostMode` và `onGatewayReady`.
- **Mã mồ côi** (0 nơi nhập trong `liva-ui/src`, chỉ có test): `liva-ui/src/components/HelloWorld.vue` cùng ba ảnh mẫu của Vite trong `src/assets/`, `liva-ui/src/workers/audio-worker.ts`. Phương thức adapter `minimizeToTray`, `quitApp`, `getWindowSize` không có nơi gọi.
- **Ngoài Tauri không có backend** (mục 3.2, 3.3), trong khi dev server nghe trên mọi địa chỉ mạng (`host: true`).
- `rollupOptions.external` không chặn import module Node lúc build (mục 2).

## Liên quan

- [../01-kien-truc/04-giao-thuc-ipc-tauri-v2.md](../01-kien-truc/04-giao-thuc-ipc-tauri-v2.md) — lệnh Tauri, phân quyền theo cửa sổ, luồng mảnh, kênh sự kiện thoại
- [./07-liva-desktop-src-tauri.md](./07-liva-desktop-src-tauri.md) — cửa sổ, capability, Ghost Mode phía Rust, cửa sổ `setup`
- [./01-liva-native-core.md](./01-liva-native-core.md) — định tuyến lệnh và đường ống thoại phía lõi
- [../01-kien-truc/05-harness-va-system-prompt.md](../01-kien-truc/05-harness-va-system-prompt.md) — thẻ điều khiển avatar trong lời đáp của LLM
- [../03-phat-trien-van-hanh/03-huong-dan-phat-trien-va-debug.md](../03-phat-trien-van-hanh/03-huong-dan-phat-trien-va-debug.md) — chạy dev, log và DevTools
- [../03-phat-trien-van-hanh/04-kiem-thu-va-ci.md](../03-phat-trien-van-hanh/04-kiem-thu-va-ci.md) — các job CI và số đo độ phủ
