---
title: "Crate liva-desktop (src-tauri): vỏ ứng dụng Tauri v2"
updated: 2026-12-08
commit: 992917d2
stale-ok: ba5da924
status: living
covers:
  - liva-desktop/src-tauri/Cargo.toml
  - liva-desktop/src-tauri/tauri.conf.json
  - liva-desktop/src-tauri/src/lib.rs
  - liva-desktop/src-tauri/capabilities/widget.json
  - liva-desktop/src-tauri/capabilities/dashboard.json
  - liva-desktop/src-tauri/capabilities/setup.json
---

# Crate liva-desktop (src-tauri): vỏ ứng dụng Tauri v2

`liva-desktop/src-tauri` là vỏ desktop của LIVA, dựng trên Tauri v2. Vỏ nhúng `liva-native-core` **trong cùng tiến trình**: không mở cổng mạng nào để nói chuyện với lõi, mọi lệnh đi qua IPC của Tauri rồi gọi thẳng `handle_command_as`. Tài liệu mô tả cửa sổ, quyền theo từng cửa sổ, các lệnh Tauri và cơ chế click xuyên qua của widget tại commit `0159a086`.

## 1. Khởi động

`liva-desktop/src-tauri/src/lib.rs#run` làm theo thứ tự:

1. Dựng `AppState` bằng đường dùng chung với binary độc lập (`liva-native-core/src/boot.rs#build_app_state`), gọi qua `liva-desktop/src-tauri/src/lib.rs#build_boot`. `build_boot` vào ngữ cảnh runtime của Tauri trước, vì `build_app_state` gọi `tokio::spawn` mà `run` chạy trên luồng chính của một `fn main()` thường. Gọi thẳng thì app panic lúc khởi động ("there is no reactor running"), như từ `f041c08` tới `0159a086`. Test hồi quy: `liva-desktop/src-tauri/tests/boot_ngoai_runtime.rs`.
2. Đăng ký state (`InteractiveZones`, `EcoModeState`, khoá vault, `GlobalShortcutStatusState`, `TimerNotificationState`, `VoiceCoordinatorState`) và các plugin `process`, `opener`, `dialog`, `notification` (K64, chỉ gửi thông báo hệ thống cho hẹn giờ/báo thức phía Rust khi cửa sổ Lyra không ở trước mặt), `autostart` (K49, mặc định tắt). Plugin Stronghold của Tauri đã gỡ; vault dùng trực tiếp thư viện `tauri_plugin_stronghold::stronghold::Stronghold` (`liva-desktop/src-tauri/src/lib.rs#run`).
3. Chọn bề mặt đầu tiên **trước** khi khởi động dịch vụ nền: thiếu model bắt buộc thì ẩn dashboard và mở cửa sổ `setup`, đủ thì mở dashboard (`liva-desktop/src-tauri/src/lib.rs#thieu_model_bat_buoc`, `liva-desktop/src-tauri/src/lib.rs#chon_be_mat_khoi_dong`).
4. Nạp tuỳ chọn thông báo hẹn giờ từ `timer_notification.json` trong thư mục dữ liệu ứng dụng cục bộ (mặc định bật, `liva-desktop/src-tauri/src/lib.rs#TIMER_NOTIFICATION_DEFAULT_ENABLED`), rồi đăng ký ba bộ chuyển tiếp FIFO **trước** `spawn_background_services`: `liva-desktop/src-tauri/src/lib.rs#spawn_consent_state_forwarder` (gọi `liva-desktop/src-tauri/src/lib.rs#spawn_consent_state_forwarder_with`, lắng nghe `liva_native_core::consent::subscribe_capture_state()` → sự kiện `consent:changed` mang `stateSeq`/`granted`/`active`/`pausedReason`/`diskWarning`, khi `RecvError::Lagged` đăng ký lại ở đuôi kênh rồi phát ảnh chụp mới nhất), `liva-desktop/src-tauri/src/lib.rs#spawn_cup_status_forwarder` (gọi `liva-desktop/src-tauri/src/lib.rs#spawn_cup_status_forwarder_with`, lắng nghe `liva-native-core/src/cup/mod.rs#subscribe_cup_status` → sự kiện `liva-desktop/src-tauri/src/lib.rs#CUP_STATUS_EVENT` `"cup:status"` mang `CupStatus` gồm `micMuted`/`micMuteSeq`/`statusSeq`, có khôi phục khi `Lagged`), và `liva-desktop/src-tauri/src/lib.rs#spawn_timer_notification_forwarder` (gọi `liva-desktop/src-tauri/src/lib.rs#spawn_timer_notification_forwarder_with`, lắng nghe `liva-native-core/src/commands/timer.rs#subscribe_timer_events` → chuyển tiếp `liva-desktop/src-tauri/src/lib.rs#TIMER_FIRED_EVENT` `"timer:fired"` tới UI, khử trùng lặp theo `id`, và chỉ gửi thông báo hệ thống qua `tauri-plugin-notification` khi bật và không có cửa sổ Lyra nào đang ở trước mặt), rồi mới chạy `spawn_background_services` trong ngữ cảnh runtime của Tauri (`liva-native-core/src/boot.rs#spawn_background_services`). Nếu đặt `LIVA_OPENAI_PORT`, bề mặt HTTP tương thích OpenAI cũng mở trong vỏ desktop vì danh sách dịch vụ là dùng chung.
5. Khởi động luồng hit-test con trỏ cho widget (mục 4).

## 2. Cửa sổ

`tauri.conf.json` khai báo **hai** cửa sổ; cửa sổ thứ ba (`setup`) được tạo lúc chạy (`liva-desktop/src-tauri/tauri.conf.json:14-44`).

| Label | Nguồn | Thuộc tính chính |
|---|---|---|
| `widget` | `tauri.conf.json`, `/widget.html` | Trong suốt, không viền, `alwaysOnTop`, `skipTaskbar`, `maximized`, không đổ bóng (`liva-desktop/src-tauri/tauri.conf.json:15-28`). Hiển thị avatar 3D (`three` + `@pixiv/three-vrm` trong `liva-ui/package.json`), mic và nút HITL (`liva-ui/src/WidgetApp.vue:2001`). |
| `dashboard` | `tauri.conf.json`, `/dashboard.html` | 1200×800, tối thiểu 900×600, **`decorations: false`** — thanh tiêu đề là component Vue riêng (`liva-ui/src/components/dashboard/TitleBar.vue`), ẩn lúc tạo (`liva-desktop/src-tauri/tauri.conf.json:29-43`). Đóng rồi thì `open_dashboard` dựng lại với cùng cấu hình (`liva-desktop/src-tauri/src/lib.rs#open_dashboard`). |
| `setup` | tạo động, `setup.html` | 680×620, tiêu đề "Lyra — Chuẩn bị lần đầu" (`liva-desktop/src-tauri/src/lib.rs#mo_cua_so_setup`). Chỉ làm một việc: tải model qua `setup:status`, `setup:paths`, `setup:fetch`. Không tạo mật khẩu. Không tự đóng: nút "Bỏ qua, dùng luôn" mở dashboard rồi đóng cửa sổ (`liva-ui/public/setup.js`, dòng 113–116). |

## 3. Quyền theo cửa sổ và CSP

Ba capability gắn đúng một cửa sổ mỗi cái (`liva-desktop/src-tauri/tauri.conf.json:46-50`):

| Capability | Lệnh/permission được phép |
|---|---|
| `widget` | `native_ipc_call(_stream)`, bốn lệnh `voice_*`, `toggle_ghost_mode`, `set_eco_mode`, `update_interactive_zones`, `open_dashboard`, nghe sự kiện (`liva-desktop/src-tauri/capabilities/widget.json:6-19`) |
| `dashboard` | `native_ipc_call(_stream)`, `open_setup`, ba lệnh vault, `get_global_shortcut_status`, `get_timer_notification_enabled`, `set_timer_notification_enabled`, `autostart:allow-is-enabled`/`allow-enable`/`allow-disable`, `notification:allow-is-permission-granted`/`allow-request-permission` (không cấp `notification:default`/`allow-notify`/`allow-show` trên cả ba cửa sổ), nghe sự kiện, thu nhỏ/phóng to/ẩn cửa sổ, `dialog:allow-open`, `process:allow-exit`/`allow-restart` (`liva-desktop/src-tauri/capabilities/dashboard.json:6-31`) |
| `setup` | `native_ipc_call(_stream)`, `open_dashboard`, nghe sự kiện, đóng cửa sổ (`liva-desktop/src-tauri/capabilities/setup.json:6-13`) |

Lớp thứ hai nằm ở lõi: `native_ipc_call` đổi label cửa sổ thành `CommandPrincipal` (`TauriWidget`, `TauriDashboard`, `TauriSetup`) rồi đối chiếu danh sách lệnh cho phép (`liva-desktop/src-tauri/src/lib.rs#authorize_tauri_principal`, `liva-native-core/src/authorization/mod.rs#authorize_command`). Cửa sổ `setup` chỉ gọi được `setup:status`, `setup:paths`, `setup:fetch` (`liva-native-core/src/authorization/mod.rs#SETUP_COMMANDS`). Các lệnh `voice_*` còn tự từ chối mọi cửa sổ khác `widget` (`liva-desktop/src-tauri/src/lib.rs#voice_subscribe`), và ba lệnh `vault_secret_*` tự từ chối mọi cửa sổ khác `dashboard` phía Rust.

CSP (`liva-desktop/src-tauri/tauri.conf.json:51`): `default-src 'self'`; `connect-src` chỉ gồm `'self'`, `ipc:` và Vite dev server `http://localhost:5173` / `ws://localhost:5173` (HMR khi chạy `tauri dev`, không phải lõi); `script-src`/`style-src` `'self'`; `img-src 'self' asset: data:`; `object-src 'none'`; `frame-ancestors 'none'`.

## 4. Click xuyên qua widget (Ghost Mode)

Widget phủ toàn màn hình nên phải để click đi xuyên xuống ứng dụng bên dưới, trừ chỗ có avatar và nút. **[OK]**

- Giao diện gửi danh sách hình chữ nhật tương tác qua `update_interactive_zones` (`liva-ui/src/composables/useWidgetWindow.ts`, `liva-desktop/src-tauri/src/lib.rs#update_interactive_zones`).
- Một luồng nền thăm dò `cursor_position()` của cửa sổ widget, quy đổi theo `scale_factor`, hit-test bằng `liva-desktop/src-tauri/src/lib.rs#check_cursor_in_zones`, rồi gọi `set_ignore_cursor_events(!is_inside)` khi trạng thái đổi (`liva-desktop/src-tauri/src/lib.rs#run`). Không dùng hook `WH_MOUSE_LL`.
- Chu kỳ thăm dò thích nghi theo khoảng cách tới vùng gần nhất: 30 ms (trong vùng hoặc cách dưới 50 px), 100 ms (dưới 200 px), 500 ms (xa hơn); ở Eco Mode lần lượt 100/300/1000 ms. Danh sách vùng rỗng thì cả cửa sổ cho click xuyên qua, và khi đó (hoặc khi cửa sổ widget ẩn) luồng ngủ 1000 ms (Eco Mode 2000 ms).
- `toggle_ghost_mode` bật/tắt thủ công cùng cờ đó (`liva-desktop/src-tauri/src/lib.rs#toggle_ghost_mode`). Phía giao diện, `liva-ui/src/platform/TauriAdapter.ts#TauriAdapter` có hàm gọi lệnh này, nhưng nơi duy nhất gọi hàm đó là `liva-ui/src/App.vue`, mà `App.vue` (trang `index.html`) không nằm trong các đầu vào build của `liva-ui/vite.config.ts` (chỉ `widget.html`, `dashboard.html`); xem [liva-ui](./08-liva-ui.md).

## 5. Lệnh Tauri

17 lệnh đăng ký trong `invoke_handler` (`liva-desktop/src-tauri/src/lib.rs#run`):

| Nhóm | Lệnh | Hành vi | Trạng thái |
|---|---|---|---|
| Cửa sổ | `toggle_ghost_mode` | Bật/tắt click xuyên qua | **[THIẾU]** — chỉ `liva-ui/src/App.vue` gọi, và trang đó không được build (mục 4) |
| | `update_interactive_zones` | Cập nhật vùng nhận click | **[OK]** |
| | `set_eco_mode` | Chỉ lưu một cờ làm chậm luồng hit-test (`liva-desktop/src-tauri/src/lib.rs#set_eco_mode`) | **[THIẾU]** — 0 call-site trong `liva-ui/src` |
| | `open_dashboard` | Hiện hoặc dựng lại dashboard | **[OK]** |
| | `open_setup` | Mở cửa sổ setup (`liva-desktop/src-tauri/src/lib.rs#open_setup`) | **[THIẾU]** — 0 call-site trong `liva-ui/src`; setup chỉ mở tự động lúc khởi động |
| | `get_global_shortcut_status` | Chỉ cửa sổ `dashboard` (`liva-desktop/src-tauri/src/lib.rs#authorize_dashboard_only_command`): trả trạng thái đăng ký phím tắt toàn cục duy nhất `Ctrl+Shift+S` (`liva-desktop/src-tauri/src/lib.rs#GLOBAL_SENSORY_SHORTCUT`, đăng ký phía Rust với `tauri-plugin-global-shortcut` và phát `liva:global-sensory-capture` tới `widget`; xung đột phím chỉ ghi cảnh báo và báo lên Cài đặt, không làm chết app). Song song, `tauri-plugin-autostart` khởi tạo với mặc định tắt (`liva-desktop/src-tauri/src/lib.rs#AUTOSTART_DEFAULT_ENABLED`) | **[OK]** |
| | `get_timer_notification_enabled`, `set_timer_notification_enabled` | Chỉ cửa sổ `dashboard` (`liva-desktop/src-tauri/src/lib.rs#authorize_dashboard_only_command`): đọc/lưu bền tuỳ chọn thông báo hệ thống cho hẹn giờ và báo thức (`liva-desktop/src-tauri/src/lib.rs#TimerNotificationState::set_enabled`, mặc định bật). Bộ chuyển tiếp `liva-desktop/src-tauri/src/lib.rs#spawn_timer_notification_forwarder_with` chỉ gửi thông báo hệ thống khi đang bật và không có cửa sổ Lyra nào ở trước mặt (`liva-desktop/src-tauri/src/lib.rs#should_send_timer_notification`), mỗi hẹn giờ tối đa một lần, không gửi loại thông báo nào khác | **[OK]** |
| Vault | `vault_secret_present`, `store_vault_secret`, `delete_vault_secret` | Kiểm/lưu/xoá bí mật trong `liva_vault.app` (`liva-desktop/src-tauri/src/lib.rs#store_vault_secret`) | **[OK]** |
| IPC lõi | `native_ipc_call` | Chặn `voice:ack_playing` (chỉ cửa sổ `widget`, payload `{"turn_epoch": u32, "seq_id": u32}` kiểm bằng `liva-desktop/src-tauri/src/lib.rs#parse_voice_ack_playing_request`) chuyển thẳng tới `VoiceCoordinator::ack_playing` qua `liva-desktop/src-tauri/src/lib.rs#dispatch_voice_ack_playing`; với `consent:grant` (`liva-desktop/src-tauri/src/lib.rs#requires_native_grant_confirmation`) buộc đi qua hộp thoại xác nhận gốc của hệ điều hành (`tauri_plugin_dialog`) trước khi gọi lõi; các lệnh khác gọi `handle_command_as` (`liva-desktop/src-tauri/src/lib.rs#native_ipc_call`). Mọi chuyển đổi `{ stateSeq, granted, active, pausedReason, diskWarning }` đi qua kênh FIFO duy nhất (`liva-desktop/src-tauri/src/lib.rs#spawn_consent_state_forwarder_with`, chuẩn hoá bằng `liva-desktop/src-tauri/src/lib.rs#capture_state_event_to_json`); sau IPC, vỏ chỉ phát bổ sung thống kê xoá/cảnh báo đĩa kèm `stateSeq` cho `consent:revoke` và `consent:purge` (`liva-desktop/src-tauri/src/lib.rs#post_ipc_consent_broadcast_payload`, `liva-desktop/src-tauri/src/lib.rs#should_broadcast_consent_changed`) qua `liva-desktop/src-tauri/src/lib.rs#CONSENT_CHANGED_EVENT` (`"consent:changed"`) tới mọi cửa sổ. Trạng thái Cốc Body Link (`CupStatus`, gồm `micMuted: bool \| null`, `micMuteSeq`, `statusSeq`, chỉ đọc) được chuyển tiếp FIFO qua `liva-desktop/src-tauri/src/lib.rs#spawn_cup_status_forwarder_with` thành sự kiện `liva-desktop/src-tauri/src/lib.rs#CUP_STATUS_EVENT` (`"cup:status"`) | **[OK]** |
| | `native_ipc_call_stream` | Chặn mọi lệnh `consent:*` bằng `liva-desktop/src-tauri/src/lib.rs#validate_stream_command` trước khi định tuyến; các lệnh stream khác chuyển từng thông điệp thành sự kiện `ipc-stream:{req_id}` trên cửa sổ gọi (`liva-desktop/src-tauri/src/lib.rs#native_ipc_call_stream`) | **[OK]** |
| Thoại | `voice_subscribe` | Tạo `VoiceCoordinator` (nếu chưa có), đẩy sự kiện qua `tauri::ipc::Channel`, và theo dõi `liva_native_core::cup::subscribe_voice_route` (`liva-desktop/src-tauri/src/lib.rs#voice_subscribe`) — khi chuyển sang Cốc thì gọi `coordinator.interrupt()` dừng loa desktop và phát sự kiện `voice:route_changed` | **[OK]** |
| | `voice_mic_chunk` | Đẩy khung âm thanh mic vào coordinator (`liva-desktop/src-tauri/src/lib.rs#voice_mic_chunk`); bỏ qua chunk khi tuyến Cốc đang hoạt động | **[OK]** |
| | `voice_wake_probe` | Chấm điểm wake-word trên một đoạn âm thanh (`liva-desktop/src-tauri/src/lib.rs#voice_wake_probe`); trả `matched = false` (`tier = "cup_route_active"`) khi Cốc đang nắm tuyến thoại | **[OK]** |
| | `voice_interrupt` | Ngắt câu trả lời đang phát (`liva-desktop/src-tauri/src/lib.rs#voice_interrupt`) | **[OK]** |

## 6. Kho bí mật (vault)

Khoá vault 32 byte dẫn xuất bằng Argon2id (`liva-desktop/src-tauri/src/lib.rs#derive_vault_key`). Nguồn mật khẩu theo thứ tự (`liva-desktop/src-tauri/src/lib.rs#get_vault_key`):

1. `LIVA_STRONGHOLD_PASSWORD` nếu khác rỗng; salt là `LIVA_STRONGHOLD_SALT` hoặc nhãn cố định `VAULT_SALT_LABEL`.
2. Không có thì dùng bí mật riêng của máy, niêm phong bằng DPAPI (`liva-native-core/src/keystore.rs#load_or_create_vault_secret`). DPAPI không mở được thì đổi tên vault cũ sang `.bak-*` và tạo mới (`liva-desktop/src-tauri/src/lib.rs#fail_soft_reset_vault`).
3. Vault tạo bởi bản cũ (khoá cố định) được chuyển sang khoá mới, có bản sao `.legacybak` (`liva-desktop/src-tauri/src/lib.rs#migrate_legacy_vault`).

## 7. Eco Mode

**[THIẾU]** nối dây đầu-cuối. Phía Rust, `set_eco_mode` chỉ đổi chu kỳ luồng hit-test và không có giao diện nào gọi nó. Phía giao diện, widget giảm tốc độ vẽ avatar khi nhận sự kiện `eco_mode_changed` hoặc `avatar_demote` (`liva-ui/src/WidgetApp.vue#handleGatewayMessage`), nhưng không có mã Rust nào trong `liva-native-core/src` hay `liva-desktop/src-tauri/src` phát hai sự kiện này.

## 8. Đóng gói

Bộ cài NSIS, cài theo người dùng hiện tại, tiếng Việt và tiếng Anh; WebView2 đi kèm dạng offline installer; `data/models-manifest.json`, thư mục `cuda-redist` và thư mục `vc-runtime` (4 DLL runtime VC++ retail x64 chép bởi `scripts/stage-vc-runtime.mjs#danDung` trước khi build, đặt ngay cạnh `liva-desktop.exe`) được gói làm resource (`liva-desktop/src-tauri/tauri.conf.json:54-91`). Model không nằm trong bộ cài; cửa sổ `setup` tải chúng ở lần chạy đầu. Feature Cargo `cuda` và `vulkan` chuyển tiếp sang `liva-native-core` (`liva-desktop/src-tauri/Cargo.toml:38-39`). Giao diện được phục vụ từ `../../liva-ui/dist` (`liva-desktop/src-tauri/tauri.conf.json:8`). Trên Windows MSVC, `liva-desktop/src-tauri/build.rs#main` còn phát `cargo:rustc-link-lib=synchronization` kèm ba cờ `/INCLUDE:__imp_WaitOnAddress`, `/INCLUDE:__imp_WakeByAddressSingle`, `/INCLUDE:__imp_WakeByAddressAll` (QD-WAITONADDRESS, chặn `rust-lang/rust#165915` trên Rust 1.100+ khi `tauri-plugin-stronghold` → `stronghold-runtime` 2.0.1 kéo `windows_x86_64_msvc` 0.36.1 có `windows.lib` ánh xạ nhầm `WaitOnAddress`/`WakeByAddress*` sang `vertdll.dll`). Từ `tauri-build` 2.7.6 / `tauri-utils` 2.10.4, mặc định `staticVCRuntime` đổi sang `true`, nên `liva-desktop/src-tauri/build.rs#main` đặt tường minh `WindowsAttributes::new().static_vc_runtime(false)` (`QD-VCRT-STATIC`, vì `@tauri-apps/cli` 2.11.2 chưa hỗ trợ khoá `build.windows.staticVCRuntime` trong `tauri.conf.json`) để giữ CRT động đồng nhất với 4 DLL trong `vc-runtime`; mọi lần nâng `tauri-build` hay `tauri-utils` đều phải chạy `scripts/check-dll-deps.mjs` trên cả bản debug lẫn bản release.

## 9. Hạn chế đã biết

- Không có system tray: không có mã tray trong `src/` và Cargo.toml không bật feature `tray-icon` (`liva-desktop/src-tauri/Cargo.toml:42`).
- `set_eco_mode`, `open_setup`, `toggle_ghost_mode` và hai sự kiện Eco Mode là mã mồ côi trên bản build (mục 4, 5 và 7).
- Dashboard có quyền gọi `cua:query_audit_logs` nhưng chưa có màn hình nào hiển thị sổ kiểm toán CUA (xem [liva-cua](05-liva-cua.md)).
- Ghost Mode dựa trên thăm dò định kỳ, nên trạng thái click xuyên qua có thể trễ tới một chu kỳ (30–500 ms khi có vùng tương tác; 1000 ms khi widget ẩn hoặc danh sách vùng rỗng; dài hơn ở Eco Mode) sau khi con trỏ đổi vùng.

## Liên quan

- [../01-kien-truc/04-giao-thuc-ipc-tauri-v2.md](../01-kien-truc/04-giao-thuc-ipc-tauri-v2.md) — giao thức IPC giữa giao diện và lõi
- [01-liva-native-core.md](01-liva-native-core.md) — `build_app_state`, `handle_command_as`, phân quyền lệnh
- [05-liva-cua.md](05-liva-cua.md) — lệnh `cua:*` mà widget và dashboard được gọi
- [../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md](../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md) — model mà cửa sổ setup tải
