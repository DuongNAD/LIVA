---
title: "Giao thức IPC Tauri v2 và giao thức stdin/stdout"
updated: 2026-12-08
commit: 816d3c12
stale-ok: ba5da924
status: living
covers:
  - liva-desktop/src-tauri/src/lib.rs
  - liva-desktop/src-tauri/build.rs
  - liva-desktop/src-tauri/tauri.conf.json
  - liva-native-core/src/authorization/mod.rs
  - liva-native-core/src/main.rs
  - liva-native-core/src/webrtc/voice_coordinator.rs
  - liva-ui/src/composables/useGateway.ts
  - liva-ui/src/composables/useWidgetTransport.ts
  - liva-ui/src/composables/useSpeakerPlayback.ts
---

# Giao thức IPC Tauri v2 và giao thức stdin/stdout

Tài liệu này mô tả cách giao diện và các tiến trình khác gửi lệnh tới lõi `liva-native-core`: lệnh Tauri của vỏ desktop, phân quyền theo cửa sổ, luồng token, kênh sự kiện thoại, giao thức dòng JSON của binary độc lập và API HTTP tuỳ chọn. Dành cho người sửa `liva-desktop/src-tauri`, `liva-ui` hoặc viết công cụ gọi lõi. Từ `f041c08` (21/09/2026) không còn máy chủ WebSocket 8002; UI gọi lõi trong cùng tiến trình.

## 1. Cửa sổ của vỏ Tauri

| Nhãn | Nguồn | Vai trò |
|---|---|---|
| `widget` | Khai báo trong `liva-desktop/src-tauri/tauri.conf.json:16` | Avatar trong suốt, luôn ở trên; nói chuyện, thoại |
| `dashboard` | Khai báo trong `liva-desktop/src-tauri/tauri.conf.json:30`; tạo lại khi bị đóng (`liva-desktop/src-tauri/src/lib.rs#open_dashboard`) | Quản trị: bộ nhớ, cấu hình, kỹ năng, CUA |
| `setup` | Tạo lúc chạy khi thiếu model bắt buộc (`liva-desktop/src-tauri/src/lib.rs#mo_cua_so_setup`) | Chuẩn bị model lần đầu |

Chế độ "ghost" của widget không dùng hook chuột hệ thống: một luồng nền hỏi `cursor_position()` định kỳ, so với các vùng tương tác do UI gửi lên (`liva-desktop/src-tauri/src/lib.rs#check_cursor_in_zones`) rồi bật/tắt `set_ignore_cursor_events` cho cửa sổ `widget`.

## 2. Mười bảy lệnh Tauri

`invoke_handler` trong `liva-desktop/src-tauri/src/lib.rs#run` đăng ký đúng 17 lệnh (thêm `get_global_shortcut_status` chỉ-dashboard ở K49 và cặp `get_timer_notification_enabled` / `set_timer_notification_enabled` chỉ-dashboard ở K64), cũng là danh sách trong app manifest của `liva-desktop/src-tauri/build.rs#main`. Mỗi file capability chỉ cấp một phần cho từng cửa sổ (`liva-desktop/src-tauri/capabilities/*.json`).

| Lệnh | Cửa sổ được cấp (capability) | Kiểm nhãn trong code Rust | Việc làm |
|---|---|---|---|
| `native_ipc_call` | widget, dashboard, setup | Có, qua `authorize_tauri_principal` (riêng `voice:ack_playing` chỉ cho `widget`) | Gọi một lệnh lõi, trả kết quả; chặn `voice:ack_playing` chuyển thẳng tới `VoiceCoordinator::ack_playing`; sau `voice:get_settings` / `voice:set_settings` (K88) đồng bộ nóng ngưỡng đánh thức & ảnh chụp `WakeGate` với `VoiceCoordinator` qua `liva-desktop/src-tauri/src/lib.rs#sync_post_ipc_voice_settings`; `consent:grant` buộc xác nhận bằng hộp thoại gốc; mọi chuyển đổi trạng thái `{ granted, active, pausedReason, diskWarning }` đi theo kênh FIFO `liva-desktop/src-tauri/src/lib.rs#spawn_consent_state_forwarder_with`, còn `consent:revoke`/`consent:purge` phát thêm thống kê/cảnh báo qua `liva-desktop/src-tauri/src/lib.rs#post_ipc_consent_broadcast_payload` (`liva-desktop/src-tauri/src/lib.rs#CONSENT_CHANGED_EVENT`, `liva-desktop/src-tauri/src/lib.rs#should_broadcast_consent_changed`) |
| `native_ipc_call_stream` | widget, dashboard, setup | Có, qua `validate_stream_command` và `authorize_tauri_principal` | Như trên, kèm luồng mảnh trả lời (mục 4); chặn toàn bộ lệnh `consent:*` bằng `liva-desktop/src-tauri/src/lib.rs#validate_stream_command` |
| `voice_subscribe` | widget | Có, chỉ `widget` | Đăng ký `Channel<VoiceIpcEvent>` (mục 5) |
| `voice_mic_chunk` | widget | Có, chỉ `widget` | Đẩy khung micro `{ seq_id, samples }` vào bộ điều phối thoại |
| `voice_wake_probe` | widget | Có, chỉ `widget` | Kiểm từ đánh thức trên một đoạn âm thanh |
| `voice_interrupt` | widget | Có, chỉ `widget` | Ngắt lượt thoại đang phát; **không nhận tham số** |
| `toggle_ghost_mode`, `set_eco_mode`, `update_interactive_zones` | widget | Không | Điều khiển chế độ ghost, chế độ tiết kiệm, vùng tương tác |
| `open_dashboard` | widget, setup | Không | Hiện hoặc tạo lại cửa sổ `dashboard` |
| `open_setup` | dashboard | Không | Mở cửa sổ `setup` |
| `vault_secret_present`, `store_vault_secret`, `delete_vault_secret` | dashboard | Không | Đọc/ghi/xoá bí mật trong kho Stronghold (kiểm `window.label() == "dashboard"` cả phía Rust) |
| `get_global_shortcut_status` | dashboard | Có, qua `authorize_dashboard_only_command` | Trả trạng thái đăng ký phím tắt toàn cục `Ctrl+Shift+S` |
| `get_timer_notification_enabled`, `set_timer_notification_enabled` | dashboard | Có, qua `authorize_dashboard_only_command` | Đọc và bật/tắt (lưu bền trong `timer_notification.json`, mặc định bật) thông báo hệ thống khi hẹn giờ/báo thức đổ chuông lúc cửa sổ Lyra không ở trước mặt (`liva-desktop/src-tauri/src/lib.rs#spawn_timer_notification_forwarder_with`) |

## 3. Phân quyền theo principal

`liva-desktop/src-tauri/src/lib.rs#authorize_tauri_principal` đổi nhãn cửa sổ thành `CommandPrincipal`, nhãn lạ thì từ chối; sau đó `liva-native-core/src/lib.rs#handle_command_as` gọi lại `liva-native-core/src/authorization/mod.rs#authorize_command` trước khi định tuyến.

| Nguồn | Principal | Lệnh được phép |
|---|---|---|
| Cửa sổ `widget` | `TauriWidget` | `liva-native-core/src/authorization/mod.rs#WIDGET_COMMANDS`: chat (kèm `llm:cancel` để nút dừng huỷ lượt sinh đang chạy, test `liva-native-core/src/authorization/mod.rs#llm_cancel_cho_widget_va_dashboard_cam_telegram_va_setup`), thị giác, sáu lệnh `voice:` (`stt_start`, `stt_chunk`, `stt_stop`, `get_settings` chỉ đọc từ K88, `tts_speak` nhận tuỳ chọn `speed`/`volume`, `tts_stop` — **từ chối `voice:set_settings`**), `message:draft`/`message:confirm`/`message:cancel`/`message:pending`, quyền đồng ý quan sát một chiều (`consent:get` chỉ đọc và `consent:revoke` dừng khẩn cấp kèm xoá sạch bảng `visual_observations` ở mức byte từ đèn báo góc màn hình — không có `consent:grant`, `consent:stats` hay lệnh xoá độc lập `consent:purge`), và chỉ nhóm CUA đọc (`cua:list_windows`, `cua:get_status`, `cua:inspect_ui_tree`, `cua:list_devices`) kèm `cua:emergency_stop` một chiều (chỉ kích hoạt dừng); không có `cua:set_mode`, `cua:execute_*`, `cua:run_profile`, `cua:reset_emergency_stop`, `update_config` hay lệnh xoá bộ nhớ |
| Cửa sổ `dashboard` | `TauriDashboard` | `liva-native-core/src/authorization/mod.rs#DASHBOARD_COMMANDS`: thêm cấu hình, cài đặt thoại `voice:get_settings` & `voice:set_settings` (K88 — lưu tốc độ/âm lượng TTS, sàn RMS, ngưỡng mô hình đánh thức, `inputDeviceId` vào `liva-config.json` không đụng `get_config()`; `voice:set_settings` chỉ cấp cho `TauriDashboard` & `LocalCli`, từ chối `TauriWidget`, `TauriSetup`, `Telegram`, test `liva-native-core/src/authorization/mod.rs#k88_phan_quyen_voice_get_va_set_settings_an_ninh`), bộ nhớ (gồm hai lệnh quản trị hồ sơ `memory:update_fact` và `memory:preview_profile_block` từ K57 PR 4; không cấp cho widget, setup, Telegram; test `liva-native-core/src/authorization/mod.rs#profile_memory_commands_chi_mo_cho_dashboard`), danh bạ, tác vụ, kỹ năng, MCP, đồng ý (`consent:get`, `consent:grant`, `consent:revoke` kèm xoá sạch bảng `visual_observations` ở mức byte, cùng `consent:stats` và `consent:purge` từ U20 PR 2), toàn bộ nhóm CUA gồm `cua:set_mode`, `cua:execute_action`, `cua:execute_som_action`, `cua:run_profile`, `cua:reset_emergency_stop`, `cua:query_audit_logs`, từ N22a (`750d3e1d`) hai lệnh sổ báo cáo `reports:list`, `reports:mark_read`, từ N28 (`158545ea`) `reports:refresh_learning` (đọc lại Sirius/Vega qua MCP, chỉ công cụ đọc), và từ M42 (`4267d67f`) `reports:export_daily_summary` (xuất tóm tắt ngày chỉ-metadata sau cờ tắt `LIVA_REPORT_OBSIDIAN_DAILY`; không cấp cho widget, setup, Telegram; test `liva-native-core/src/authorization/mod.rs#reports_chi_mo_cho_dashboard`), từ R6-5 (`64caa8c0`), `diagnostics:log_info` (chỉ trả đường dẫn và dung lượng file log cục bộ, không đọc nội dung; test `liva-native-core/src/authorization/mod.rs#xuat_log_chi_mo_cho_dashboard`), và từ M19 B6a (`65aa7b80`), nhóm điều khiển ghép đôi Body Link `cup:pair_start`, `cup:pair_cancel`, `cup:status`, `cup:unpair` (chỉ cửa sổ dashboard; test `liva-native-core/src/authorization/mod.rs#cup_chi_mo_cho_dashboard_tu_choi_widget_setup_telegram_va_local_cli`)… |
| Cửa sổ `setup` | `TauriSetup` | Chỉ `setup:status`, `setup:paths`, `setup:fetch` (`liva-native-core/src/authorization/mod.rs#SETUP_COMMANDS`) |
| Bot Telegram | `Telegram` | Danh sách `liva-native-core/src/authorization/mod.rs#TELEGRAM_COMMANDS` (`ping`, `status`, `chat:completion`) có trong `authorize_command`, nhưng bot không đi qua nó: `liva-native-core/src/telegram.rs` gọi thẳng `handle_chat_completion_scoped` với phạm vi bộ nhớ `telegram:<id>`/`telegram_chat:<chat>`. Ranh giới thật là `TELEGRAM_ALLOWED_IDS` (rỗng thì từ chối tất cả) |
| CLI cục bộ | `LocalCli` | Mọi lệnh **trừ** nhóm `cup:*` (`liva-native-core/src/authorization/mod.rs#authorize_command`) |
| Test | `Test` | Mọi lệnh |

Lệnh ngoài danh sách bị từ chối bằng một chuỗi lỗi dạng `principal TauriWidget is not authorized for command '…'`; không có mã lỗi riêng. Thứ bậc `privilege_level` trong `crates/liva-core-types/src/lib.rs#CommandPrincipal::privilege_level` tồn tại nhưng `authorize_command` dùng danh sách cho phép, không dùng thứ bậc.

## 4. Gọi lệnh và luồng mảnh trả lời

Gọi một lần:

```typescript
const res = await invoke('native_ipc_call', { command: 'get_config', payload: {} });
```

Gọi có luồng. Phía UI có hai nơi làm việc này: chat gõ chữ của widget (`streamChatTurn` trong `liva-ui/src/composables/useWidgetTransport.ts#useWidgetTransport`) và nhánh `stream: true` của dashboard (`liva-ui/src/composables/useGateway.ts#handleTauriStream`, hiện không có lời gọi nào, mục 8).

1. UI nghe sự kiện `ipc-stream:<reqId>` trước khi gọi.
2. UI gọi `invoke('native_ipc_call_stream', { command, payload, reqId })` — Tauri v2 đổi tham số Rust `req_id` thành `reqId` phía JS.
3. Rust mở `mpsc::channel::<String>(100)` và một task chuyển tiếp: mỗi chuỗi nhận được được phân tích thành JSON rồi `emit` lên **chính cửa sổ gọi** dưới tên `ipc-stream:<req_id>`; chuỗi không phải JSON bị bỏ và ghi log; `emit` lỗi (cửa sổ đã đóng) thì dừng vòng chuyển tiếp (`liva-desktop/src-tauri/src/lib.rs#native_ipc_call_stream`).
4. Đầu kia của kênh là tham số `tx` của `handle_command_as`; với `chat:completion`, mỗi mảnh có dạng `{ id, status: "ok", data: { token, textChunk, done, isThought } }`. Mảnh cuối có `done: true` và chữ rỗng, và chỉ được gửi khi lượt thành công; lượt lỗi không có mảnh `done` (`liva-native-core/src/lib.rs#handle_chat_completion_scoped`).
5. Kết quả cuối vẫn trả về qua giá trị của `invoke`: với `chat:completion` là `{ text, done, usage }`, trong đó `text` chỉ gồm phần chữ hiện cho người dùng, không gồm mảnh `isThought`; lỗi thì `invoke` bị từ chối bằng chuỗi lỗi. Task chuyển tiếp ở bước 3 chạy riêng, nên mảnh cuối có thể tới cửa sổ sau khi `invoke` đã trả về. Widget vì vậy lấy giá trị trả về làm câu trả lời cuối và bỏ mảnh tới muộn. Cả hai nơi gọi tự huỷ nghe sau 300 000 ms nếu lượt không kết thúc.

Payload thật của `chat:completion` là danh sách tin nhắn kiểu OpenAI:

```json
{ "messages": [ { "role": "user", "content": "Xin chào" } ], "stream": true, "temperature": 0.7 }
```

Thiếu mảng `messages` thì lõi trả lỗi `Missing or invalid 'messages' array` (`liva-native-core/src/lib.rs#handle_chat_completion_scoped`). Phạm vi bộ nhớ của lệnh IPC này cố định là `local`/`default` (Telegram và API OpenAI dùng phạm vi riêng); không có trường `session_id` nào được đọc. Widget gửi đúng dạng trên, không kèm `temperature` và chỉ một tin `user` mỗi lượt (`liva-ui/src/composables/useWidgetTransport.ts#buildChatCompletionPayload`).

## 5. Kênh sự kiện thoại

`voice_subscribe` nhận một `tauri::ipc::Channel<VoiceIpcEvent>`, tạo `VoiceCoordinator` cho widget nếu chưa có, rồi gửi mọi sự kiện thoại qua kênh đó. `liva-native-core/src/webrtc/voice_coordinator.rs#VoiceIpcEvent` được tuần tự hoá bằng serde với `tag = "type"`, `content = "data"`:

| `type` | `data` |
|---|---|
| `Speaker` | `turn_epoch`, `seq_id` (`#[serde(default)]`, từ `frame.seq_id`), `sample_rate`, `samples` (mảng số thực — âm thanh TTS) |
| `Viseme` | `turn_epoch`, `base_seq_id`, `visemes` |
| `Flush` | `seq_id` |
| `TextEvent` | `event` (ví dụ `voice:turn_arbitration`), `payload` |

Mọi sự kiện, kể cả mẫu âm thanh, đi qua kênh dưới dạng JSON. Phía UI khai báo lại kiểu này bằng tay trong `liva-ui/src/composables/useWidgetTransport.ts#VoiceIpcEvent`.

```typescript
const channel = new Channel<VoiceIpcEvent>();
channel.onmessage = (e) => {
  if (e.type === 'Viseme') applyVisemes(e.data.visemes);
  if (e.type === 'TextEvent') handleEvent(e.data.event, e.data.payload);
};
await invoke('voice_subscribe', { channel });
```

`voice_interrupt` gọi `liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::interrupt`; độ trễ ngắt chưa đo. Ngắt do giọng nói (VAD) lúc trợ lý đang nói chỉ có hiệu lực sau ngưỡng thời lượng tiếng nói, mặc định 300 ms, đổi bằng `LIVA_VAD_BARGE_IN_MIN_MS` (N24, `ca15e598`; `0` tắt ngưỡng).

Từ N23b (`4b3a10ed`) lõi có điểm vào cho xác nhận đã phát từ client (`liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::ack_playing` → `liva-native-core/src/webrtc/pipeline.rs#WebRTCPipelineHandle::on_ack_playing` và nhánh khung nhị phân `liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::on_client_frame`). Từ N23c phía desktop (`4faa0a5c`, PR #44), vỏ desktop chặn lệnh `command = "voice:ack_playing"` (`liva-desktop/src-tauri/src/lib.rs#VOICE_ACK_PLAYING_COMMAND`) với payload `{"turn_epoch": u32, "seq_id": u32}` ngay trong `liva-desktop/src-tauri/src/lib.rs#native_ipc_call` (không thêm lệnh Tauri mới), kiểm tra nhãn cửa sổ `widget` và payload qua hàm thuần `liva-desktop/src-tauri/src/lib.rs#parse_voice_ack_playing_request`, rồi chuyển thẳng tới `VoiceCoordinator::ack_playing` qua `liva-desktop/src-tauri/src/lib.rs#dispatch_voice_ack_playing` mà không đi qua `handle_command_as`. Từ N23c phía UI (`0fd80d5d`, PR #45), `liva-ui/src/composables/useWidgetTransport.ts#useWidgetTransport` truyền `seq_id` của sự kiện `Speaker` sang `liva-ui/src/composables/useSpeakerPlayback.ts#useSpeakerPlayback`; khi chunk loa kết thúc tự nhiên (không phải stop/flush và có `seq_id` hợp lệ), callback `onChunkEnded` trong `liva-ui/src/WidgetApp.vue#speaker` gửi `native_ipc_call` `voice:ack_playing` (lỗi IPC chỉ ghi log). **[OK]** cho nối dây IPC desktop + widget (nhánh khung nhị phân `OP_ACK_PLAYING` qua `VoiceCoordinator::on_client_frame` chưa có client production và đầu-cuối trên giọng thật chưa đo).

## 6. Ngoài Tauri: stdin/stdout và HTTP

**Binary độc lập** **[OK]**. Mỗi dòng stdin là một JSON `{ "id", "command", "payload" }` (`liva-native-core/src/main.rs#IpcRequest`, giới hạn tối đa `16 MiB` một dòng trong `liva-native-core/src/main.rs#run_stdin_loop`, tối đa `32` lệnh xử lý đồng thời); lõi trả một dòng `{ "id", "status": "ok" | "error", "data"?, "error"? }` (`liva-native-core/src/main.rs#IpcResponse`). Các mảnh luồng cũng được ghi ra stdout thành từng dòng riêng, mang cùng `id`. Dòng không phải JSON hoặc vượt trần độ dài nhận về `id: "unknown"`. Lõi thoát khi stdin đóng. Binary gọi qua `liva-native-core/src/lib.rs#handle_command_as` (`liva-native-core/src/main.rs#async_main`) với `CommandPrincipal::LocalCli`, giữ nguyên quyền cục bộ cho mọi lệnh trừ nhóm `cup:*` (bị từ chối để tránh lộ mã ghép đôi/quản trị Body Link qua pipe stdin). Ví dụ:

```text
{"id":"1","command":"ping","payload":{}}
```

**API HTTP tương thích OpenAI** **[MỘT PHẦN]**. Chỉ mở khi đặt `LIVA_OPENAI_PORT`; bind `LIVA_SERVER_HOST`, mặc định `127.0.0.1` (`liva-native-core/src/openai_api.rs#configured_addr`). Không có xác thực. Chi tiết ở [tổng quan](./01-tong-quan-va-tam-nhin.md).

## 7. An toàn kiểu dữ liệu giữa Rust và TypeScript

**[THIẾU]** Không có công cụ sinh kiểu tự động (không có Specta, ts-rs hay bước codegen trong CI). Kiểu TypeScript như `VoiceIpcEvent` được viết tay và có thể lệch khỏi Rust mà không có kiểm tra nào phát hiện; `liva-core-types` chỉ dùng `schemars` cho lược đồ tham số công cụ.

## 8. Hạn chế đã biết

- **Kênh thoại không mang chữ của lượt nói.** Chat gõ chữ của widget nhận chữ qua luồng mảnh (mục 4), nhưng lượt nói chỉ đẩy `Speaker`, `Viseme`, `Flush` và vài `TextEvent` về điều phối lượt, đánh thức và công cụ (mục 5): không sự kiện nào mang chữ câu trả lời hay thẻ điều khiển avatar của lượt thoại, nên widget không hiện được chữ của lượt đó. Chi tiết ở [liva-ui](../02-thanh-phan/08-liva-ui.md) mục 3.4 và 8.
- **Nhánh luồng của `useGateway` không có lời gọi.** `liva-ui/src/composables/useGateway.ts#sendMsg` chỉ đi nhánh luồng khi payload có `stream: true`, và không nơi nào trong `liva-ui/src` gửi payload như vậy qua nó; chat của widget gọi `native_ipc_call_stream` thẳng từ `useWidgetTransport`. **[MỘT PHẦN]**
- **Widget huỷ lượt chat đang sinh qua `llm:cancel` (đã mở từ K31).** Trước K31, `llm:cancel` không nằm trong `liva-native-core/src/authorization/mod.rs#WIDGET_COMMANDS` nên widget không gọi được `liva-native-core/src/llm/engine.rs#request_cancel`. Nay `llm:cancel` nằm trong cả `WIDGET_COMMANDS` và `DASHBOARD_COMMANDS` (từ chối `TauriSetup` và `Telegram`, test `liva-native-core/src/authorization/mod.rs#llm_cancel_cho_widget_va_dashboard_cam_telegram_va_setup`). Riêng `voice_interrupt` vẫn chỉ ngắt kênh thoại, không gọi `request_cancel`.
- **`voice_interrupt` bỏ qua `epoch_id`.** UI gửi `{ epoch_id }` nhưng hàm Rust không có tham số nào; mọi lời gọi ngắt lượt hiện tại bất kể epoch.
- **Lệnh `vault_*` không kiểm nhãn cửa sổ trong code Rust.** Lớp chặn duy nhất là capability `dashboard.json`; sửa nhầm file capability là mở kho bí mật cho cửa sổ khác. Các lệnh `toggle_ghost_mode`, `set_eco_mode`, `update_interactive_zones`, `open_*` cũng chỉ dựa vào capability.
- **Widget được phép chạy CUA.** `cua:execute_action` và `cua:set_mode` nằm trong danh sách của widget, nên giao diện nổi có thể đổi chế độ quyền CUA.
- `LocalCli` (binary độc lập qua stdin, mục 6) có quyền rộng với các lệnh cục bộ (chỉ chặn `cup:*`), nên tiến trình nào điều khiển được stdin vẫn cần được tin cậy; API HTTP OpenAI kiểm Bearer token (`LIVA_OPENAI_TOKEN`, tối thiểu 32 ký tự).

## Liên quan

- [Tổng quan kiến trúc](./01-tong-quan-va-tam-nhin.md) — ba bề mặt chạy của lõi
- [Mô hình actor và vòng một lượt hội thoại](./02-nguyen-ly-cognitive-actor.md) — điều gì xảy ra sau khi lệnh tới lõi
- [Crate liva-desktop (src-tauri)](../02-thanh-phan/07-liva-desktop-src-tauri.md)
- [Crate liva-core-types](../02-thanh-phan/04-liva-core-types.md) — `CommandPrincipal`
- [Kiểm thử và CI](../03-phat-trien-van-hanh/04-kiem-thu-va-ci.md) — e2e qua stdin
