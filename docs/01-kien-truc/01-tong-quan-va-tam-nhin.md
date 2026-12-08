---
title: "Tổng quan kiến trúc LIVA"
updated: 2026-12-08
commit: 9310d97b
stale-ok: 443448c5
status: living
covers:
  - Cargo.toml
  - liva-native-core/Cargo.toml
  - liva-native-core/src/boot.rs
  - liva-native-core/src/main.rs
  - liva-native-core/src/openai_api.rs
  - liva-native-core/src/governor.rs
  - liva-native-core/src/commands/messaging.rs
  - crates/liva-cua/src/kill_switch.rs
---

# Tổng quan kiến trúc LIVA

Tài liệu này là cửa vào cho người mới: LIVA là gì, workspace gồm những crate nào, lõi chạy qua những bề mặt nào và các ranh giới an toàn đang thực sự có. Tên hiển thị của trợ lý là Lyra (từ 28/11/2026); tên mã, các crate và biến môi trường vẫn là `liva`/`LIVA_*`. Nội dung đối chiếu với code tại `2772cf35`; phần tên hiển thị theo `0f369d95`. Điểm cần biết ngay: lõi không mở cổng mạng theo mặc định, chỉ có một API HTTP tuỳ chọn (`LIVA_OPENAI_PORT`) tắt mặc định.

## 1. LIVA là gì

LIVA là trợ lý AI chạy cục bộ trên máy người dùng (mục tiêu chính là Windows 10/11 x64). Lõi Rust `liva-native-core` làm LLM (llama.cpp), STT, TTS, thị giác màn hình, bộ nhớ dài hạn và tự động hoá desktop; vỏ Tauri v2 `liva-desktop` nhúng lõi **trong cùng tiến trình**; giao diện là ứng dụng Vue 3 + Three.js (`liva-ui`, avatar VRM qua `@pixiv/three-vrm`).

Dữ liệu (SQLite, vector, đồ thị tri thức) nằm trên máy. Các đường đưa dữ liệu ra ngoài đều phải bật tay: bot Telegram chỉ chạy khi có `TELEGRAM_BOT_TOKEN` (`liva-native-core/src/boot.rs#spawn_background_services`), gửi tin nhắn đi phải qua bước xác nhận (mục 5). Từ N22a (`750d3e1d`) lõi có thêm sổ báo cáo riêng `lyra_reports` (`liva-native-core/src/reports.rs#record`): báo cáo nằm trong SQLite, nội dung mã hoá; chỉ tin mức `important`/`urgent` đẩy **một tiêu đề ngắn** (tối đa 80 ký tự) qua Telegram, tới các ID trong `TELEGRAM_ALLOWED_IDS`, và chỉ khi có cả `TELEGRAM_BOT_TOKEN` (cấu hình `LIVA_REPORT_*` ở [biến môi trường](../03-phat-trien-van-hanh/01-cau-hinh-va-bien-moi-truong.md)). Nguồn báo cáo duy nhất đã nối ở HEAD là lúc khởi động mà model ngôn ngữ không nạp được (`liva-native-core/src/boot.rs#spawn_background_services`).

## 2. Workspace: mười thành viên

Mục `[workspace] members` của `Cargo.toml` ở gốc repo khai báo đúng mười thành viên:

| Crate | Đường dẫn | Vai trò thực tế |
|---|---|---|
| `liva-native-core` | `liva-native-core/` | Lõi: `AppState`, định tuyến lệnh, LLM, STT/TTS, thị giác, bộ nhớ, MCP, Telegram; vừa là thư viện cho vỏ Tauri vừa là binary độc lập |
| `liva-desktop` | `liva-desktop/src-tauri/` | Vỏ Tauri v2: hai cửa sổ `widget` và `dashboard` khai báo sẵn, cửa sổ `setup` tạo lúc chạy khi thiếu model bắt buộc; kho bí mật Stronghold; ánh xạ lệnh IPC sang lõi (xem [IPC Tauri](./04-giao-thuc-ipc-tauri-v2.md)) |
| `liva-core-types` | `crates/liva-core-types/` | Kiểu dùng chung: `CommandPrincipal`, `AdaptiveTurnDecision`, kiểu công cụ; lược đồ công cụ dùng `schemars` (`crates/liva-core-types/Cargo.toml:11`) |
| `liva-storage` | `crates/liva-storage/` | PRAGMA SQLite dùng chung, đăng ký sqlite-vec biên dịch tĩnh, cây tiền tố ký tự `FactTrie` (xem [bộ nhớ](./03-kien-truc-bo-nho-da-tang.md)) |
| `liva-llm` | `crates/liva-llm/` | Actor hàng đợi ưu tiên ba cấp cho LLM — hiện không có lệnh runtime nào gửi qua nó (xem [mô hình actor](./02-nguyen-ly-cognitive-actor.md)) |
| `liva-tools` | `crates/liva-tools/` | CLI chẩn đoán: `probe` (db, onnx, stt, tts, router, vision…), `bench` (ttft, wer, rag, voice…), `doctor`, `eval` |
| `liva-cua` | `crates/liva-cua/` | Tự động hoá desktop (Win32, driver ADB cho Android), toạ độ theo DPI, công tắc ngắt bằng phím Esc |
| `liva-body-link` | `crates/liva-body-link/` | Codec thuần giao thức Body Link v1 (khung 12 byte, âm thanh/viseme/MCP/ghép đôi SPAKE2, ranh giới trait OS, không `unsafe`, không phụ thuộc OS); được nối vào `liva-native-core/src/cup/` (M19 B6a) |
| `liva-body-sim` | `crates/liva-body-sim/` | Binary `liva-sim` và bộ test E2E xây trực tiếp trên `liva-body-link` (phát WAV mẫu + viseme, đáp `PING`/`FLUSH`/`PRESENCE`/MCP trên loopback dev) |
| `liva-cup-bridge` | `crates/liva-cup-bridge/` | Binary cầu nối trên Raspberry Pi: giữ kết nối TLS 1.3 mTLS ghim vân tay + SPAKE2 tới `:9443`, tự nối lại backoff, phục vụ bundle web và WebSocket `/ws` tại `127.0.0.1:9444` (`<meta name="liva-cup-token">`, xác thực `Sec-WebSocket-Protocol` `liva-cup-v1`, lưu bí mật vào tệp `0600` vì Pi chưa có OS keystore phần cứng, kèm systemd unit mẫu) |

Giao diện `liva-ui/` (Vue 3 + Vite) không thuộc workspace Cargo; Tauri phục vụ bản build trong `liva-ui/dist`.

## 3. Ba bề mặt chạy của lõi

Cả ba dựng `AppState` qua cùng `liva-native-core/src/boot.rs#build_app_state` và cùng danh sách dịch vụ nền `liva-native-core/src/boot.rs#spawn_background_services`. Từ N28 (`158545ea`) danh sách này có thêm một tác vụ chạy nền một lần lúc khởi động: `liva-native-core/src/learning_hub.rs#run_on_boot` đọc Sirius (hạn chót) và Vega (thẻ cần ôn) qua MCP, chỉ bằng hai công cụ chỉ đọc (`sirius_deadlines`, `vega_due`), rồi ghi vào sổ báo cáo; không đặt `SIRIUS_HUB`/`VEGA_HUB` thì tắt. Chưa chạy với dữ liệu thật; `sirius_today` và tóm tắt buổi sáng chưa làm (N28 ở [lộ trình](../04-ke-hoach/01-lo-trinh.md)). Từ U29 (`604bf4e2`) danh sách còn có `liva-native-core/src/proactive.rs#spawn` (bước 3c của `spawn_background_services`): vòng lặp chủ động **tắt mặc định**, chỉ chạy khi đặt `LIVA_PROACTIVE=1` (mục 6, Governor). **[MỘT PHẦN]**: chỉ có một tình huống (có báo cáo `urgent` chưa đọc thì ghi một báo cáo `important` dạng nhắc, một lần cho mỗi sự kiện), không sinh LLM, không phát âm thanh (báo cáo `important` đi qua `liva-native-core/src/reports.rs#record_with`, nên vẫn theo chính sách đẩy tiêu đề qua Telegram của N22); chưa có log của một lần chạy thật khi bật (U29 ở lộ trình). Lúc `build_app_state`, các câu hỏi xác nhận quá hạn từ lần chạy trước được đóng thành `expired` trong `turn_events`.

| Bề mặt | Cách giao tiếp | Trạng thái |
|---|---|---|
| Vỏ Tauri `liva-desktop` | Gọi hàm trong tiến trình qua `liva-native-core/src/lib.rs#handle_command_as`, có kiểm quyền theo cửa sổ | **[OK]** |
| Binary độc lập `liva-native-core` | Mỗi dòng stdin là một JSON `{id, command, payload}` (`liva-native-core/src/main.rs#IpcRequest`), đi qua `handle_command_as(CommandPrincipal::LocalCli, ...)` (`liva-native-core/src/main.rs#async_main`, cho phép mọi lệnh trừ nhóm `cup:*`), trả một dòng `{id, status, data?, error?}` trên stdout (`liva-native-core/src/main.rs#IpcResponse`); thoát khi stdin đóng (EOF) | **[OK]** |
| Máy chủ Body Link v1 (`cup`) | Kết nối phần cứng ngoài qua TLS 1.3 + mTLS và ghép đôi SPAKE2 (`liva-native-core/src/cup/server.rs#CupServer::start`); chỉ mở khi `LIVA_CUP_ENABLE` bật, mặc định bind `127.0.0.1:9443` (`liva-native-core/src/cup/mod.rs#configured_bind_addr`). Khi đặt `LIVA_CUP_BIND=lan` / `lan:<port>` trên Windows, lõi chọn IPv4 RFC1918 trên mạng `Private` (`liva-native-core/src/cup/win_net.rs#resolve_cup_bind_addr`), quản lý quy tắc Windows Firewall chỉ cho profile `Private` và `remoteip=localsubnet` (`liva-native-core/src/cup/win_net.rs#ManagedFirewallGuard::new`, đã hoàn tất Q8 ở PR #72 `d3ed19e5`), và giữ máy không ngủ khi có phiên Cốc (`liva-native-core/src/cup/win_net.rs#WinSleepInhibitor::new`) | **[MỘT PHẦN]** — tắt mặc định |
| API HTTP tương thích OpenAI | `GET /v1/models`, `POST /v1/chat/completions`, `POST /v1/audio/speech`; chỉ mở khi đặt `LIVA_OPENAI_PORT` kèm `LIVA_OPENAI_TOKEN` (tối thiểu 32 ký tự, xác thực Bearer so theo thời gian hằng), host lấy từ `LIVA_SERVER_HOST`, mặc định `127.0.0.1` (`liva-native-core/src/openai_api.rs#configured_addr`); từ chối request có `Origin`, kiểm `Host` loopback khi bind loopback, bắt buộc `Content-Type: application/json` và cắt thân request vượt 4 MiB theo từng chunk (`liva-native-core/src/openai_api.rs#read_body_with_limit`). Request có `max_completion_tokens` (ưu tiên) hoặc `max_tokens` thì giá trị đó là trần token sinh, và lượt dừng vì chạm trần trả `finish_reason: "length"` (`liva-native-core/src/openai_api.rs#doc_tran_token`, `liva-native-core/src/openai_api.rs#finish_reason`); ngân sách thời gian sinh tuỳ chọn (`LIVA_OPENAI_GEN_TIMEOUT_MS` / `LIVA_GEN_TIME_BUDGET_MS`, mặc định tắt) khi hết hạn đóng kênh stream riêng và trả phần đã có kèm `finish_reason: "time_budget"` (`liva-native-core/src/openai_api.rs#openai_gen_time_budget`) | **[MỘT PHẦN]** — tắt mặc định |

Cổng WebSocket 8002 cũ đã bị xoá ở `f041c08` (21/09/2026); không còn đường nào dùng nó.

## 4. Cargo feature

| Feature | Tác dụng |
|---|---|
| `experimental` | Đưa lại `evolution/`, `passive/` (hook bàn phím/chuột `WH_KEYBOARD_LL`/`WH_MOUSE_LL`) và `agent/dispatcher.rs` vào build; ba module này có 0 call-site trên đường chạy và bị loại khỏi build mặc định (`liva-native-core/Cargo.toml:108-121`) |
| `messenger` | Bật phần mã tích hợp Messenger trong `liva-native-core/src/integrations/messenger.rs` (`liva-native-core/Cargo.toml:122`) |
| `cuda`, `vulkan` | Chọn backend tăng tốc cho llama.cpp (chuyển tiếp sang `llama-cpp-2/cuda`, `llama-cpp-2/vulkan`); mặc định là CPU (`liva-native-core/Cargo.toml:123-124`) |

## 5. Ranh giới an toàn như đang có

| Cơ chế | Hiện trạng | Trạng thái |
|---|---|---|
| Kiểm quyền theo principal | Lệnh từ cửa sổ Tauri (`widget`, `dashboard`, `setup`) và stdin của binary độc lập (`LocalCli`, bị chặn nhóm `cup:*`) được đối chiếu danh sách cho phép của principal tương ứng trong `liva-native-core/src/authorization/mod.rs#authorize_command`. Bot Telegram không qua bước này: nó gọi thẳng `handle_chat_completion_scoped` với phạm vi bộ nhớ riêng, ranh giới thật là `TELEGRAM_ALLOWED_IDS` (xem [IPC](./04-giao-thuc-ipc-tauri-v2.md)) | **[OK]** |
| Xác nhận hai pha | Chỉ cho gửi tin nhắn: `message:draft` tạo bản nháp, `message:confirm` mới gửi (`liva-native-core/src/commands/messaging.rs#OWNED`). Từ N13e (`f5a00a85`) bản nháp có `turnId` ghi một dòng "hỏi" vào bảng `turn_events`, và gửi, huỷ hoặc hết hạn ghi dòng "quyết định" (`liva-native-core/src/db/turn_events.rs`; chỉ tên công cụ, không lưu nội dung tin) | **[OK]** cho nhắn tin |
| Chế độ quyền CUA | `standard` (chỉ đọc), `bounded` (mặc định: allowlist tiến trình, chặn cửa sổ được bảo vệ và phím tắt nguy hiểm), `unrestricted`; chọn bằng `LIVA_CUA_PERMISSION_MODE` (`crates/liva-cua/src/types.rs#PermissionMode`). Hành động CUA chạy ngay, không có bước chờ duyệt | **[OK]** |
| Công tắc ngắt CUA | Luồng riêng hỏi phím Esc mỗi 5 ms và dừng hành động đang chạy (`crates/liva-cua/src/kill_switch.rs#KillSwitchController::start_poller`); tắt bằng `LIVA_CUA_KILL_SWITCH=0` | **[OK]** |
| Nhật ký CUA | Ghi bảng `cua_audit_ledger` (`crates/liva-cua/src/audit.rs#CuaAuditStore::init_tables`) qua DbActor, nối ở `liva-native-core/src/boot.rs#build_app_state`; tắt bằng `LIVA_CUA_AUDIT_LOGGING=0` | **[OK]** |
| Sổ cái `action_audit_ledger` | Bảng có sẵn, nhưng hàm ghi duy nhất nằm trong `ScopedToolRegistry` và không có call-site nào ngoài test | **[THIẾU]** |
| Thoát chuỗi phân cách prompt | `liva-native-core/src/llm/prompt/persona.rs#sanitize_untrusted` đổi ký tự `<` đầu của 14 chuỗi phân cách (ChatML, Gemma, thẻ dữ liệu nội bộ) thành `&lt;` trước khi ghép vào prompt; giảm rủi ro chèn phân cách vai trò, không chặn được mọi dạng prompt injection | **[OK]** |
| Job Object cho tiến trình con | `WindowsProcessGuard` (KILL_ON_JOB_CLOSE, trần `liva-native-core/src/llm/sidecar.rs#DEFAULT_JOB_MEMORY_LIMIT_BYTES` = 512 MB) có code nhưng không được gọi ở đường chạy nào | **[THIẾU]** |

## 6. Tài nguyên phần cứng

Chưa có số đo RAM/VRAM nào được ghi nhận làm chuẩn trong code; tài liệu này không đặt trần tài nguyên. Những gì code thực sự làm:

- **Số lớp GPU lúc khởi động.** Không đặt `LIVA_LLM_N_GPU_LAYERS` thì lõi đọc VRAM trống qua NVML: đủ chỗ cho model + projector cộng dự phòng 2 GiB (`liva-native-core/src/boot.rs#DU_PHONG_VRAM`) thì đẩy toàn bộ lớp lên GPU (99), không thì chạy CPU (0) (`liva-native-core/src/boot.rs#gpu_layers_mac_dinh`). **[OK]**
- **Governor.** Mỗi 5 giây kiểm tra cửa sổ toàn màn hình hoặc tải CPU/GPU đạt ngưỡng (mặc định 80%, `liva-native-core/src/governor.rs#DEFAULT_BUSY_CPU_PERCENT`). Khi chưa tách được phần GPU của chính LIVA, nhánh GPU bỏ tín hiệu nếu LIVA có thể đang dùng GPU. "Đang dùng GPU" lấy từ số lớp THẬT của model đã nạp (`n_gpu_layers > 0`); chỉ khi chưa nạp model mới rơi về biến `LIVA_LLM_N_GPU_LAYERS` (`liva-native-core/src/governor.rs#liva_dang_dung_gpu`). Trong lúc nạp model lần đầu, metadata chưa cập nhật nên có một khoảng ngắn hàm có thể trả `false`. Khi bận thì hạ tiến trình xuống `BELOW_NORMAL_PRIORITY_CLASS` (`liva-native-core/src/governor.rs#Governor::game_mode_active`). **[OK]** trên Windows. Từ U29 còn một cách đọc tải không đổi priority tiến trình: `liva-native-core/src/governor.rs#load_reading_now` trả một `LoadReading` (`liva-native-core/src/governor.rs#LoadReading::exceeded`; gồm toàn màn hình, ép bật `LIVA_GAME_MODE=on`, GPU ngoài LIVA; CPU cố ý không đọc để khỏi rút ngắn cửa sổ đo của governor chính); chỉ vòng lặp chủ động dùng, và `LoadReading::exceeded` đúng thì tick bị bỏ mà không tốn ngân sách (`liva-native-core/src/proactive.rs#tick_once`).
- **Giảm lớp GPU khi chơi game.** Chỉ khi số lớp GPU đã giải quyết lúc khởi động > 0 (đặt tay bằng `LIVA_LLM_N_GPU_LAYERS`, hoặc tự dò theo VRAM trống khi không đặt biến) và `LIVA_GAME_N_GPU_LAYERS` (mặc định 0) khác giá trị đó: nạp lại model với ít lớp hơn khi có cửa sổ toàn màn hình. **[MỘT PHẦN]**
- **Giải phóng model thoại rảnh.** TTS/STT không dùng quá `LIVA_MODEL_IDLE_TIMEOUT_SECS` (mặc định 300 s) thì bị gỡ khỏi RAM, nạp lại khi cần (`liva-native-core/src/boot.rs#check_voice_idle_unload`). **[OK]**
- **`VisualGovernor` & giải phóng projector thị giác (`mmproj`).** Đếm phiên thị giác và báo `should_unload` sau cửa sổ cooldown (mặc định 15 s, cấu hình qua `LIVA_VLM_COOLDOWN_SECS`; `liva-native-core/src/governor.rs#VisualGovernor::should_unload_vlm`). Từ K87 (N74), khi `should_unload_vlm` trả `true`, vòng dọn nền định kỳ (`liva-native-core/src/boot.rs#check_vlm_idle_unload`, mặc định 5 s qua `LIVA_VLM_IDLE_CHECK_INTERVAL_SECS`) và lệnh `vision:governor_status` giải phóng thật `MtmdContext` khỏi RAM/VRAM qua `liva-native-core/src/llm/service.rs#LlmService::unload_vlm_projector_guarded` (`drop` chạy trên `spawn_blocking` ngoài mutex router, giữ nguyên `mmproj_path` và model ngôn ngữ); lượt `vision:ask` kế tiếp tự nạp lại sạch. **[OK]**

## 7. Hạn chế đã biết

- API HTTP tương thích OpenAI yêu cầu `Authorization: Bearer <LIVA_OPENAI_TOKEN>` (`>= 32` ký tự) và chỉ mặc định bind loopback (`127.0.0.1`); đặt `LIVA_SERVER_HOST` khác `127.0.0.1` sẽ mở cổng ra mạng ngoài mà bản thân server chưa bật TLS nội tại, nên cần đặt sau reverse proxy TLS.
- Thông báo lỗi DB vẫn khuyên chạy `npm ci` để lấy `vec0.dll` (`liva-native-core/src/lib.rs#db_error_hint`), trong khi sqlite-vec đã được biên dịch tĩnh vào binary.
- Các mục **[THIẾU]** ở mục 5 (`action_audit_ledger`, Job Object) là code có sẵn nhưng chưa nối dây.

## Liên quan

- [Mô hình actor và vòng một lượt hội thoại](./02-nguyen-ly-cognitive-actor.md) — hai đường xử lý văn bản và giọng nói
- [Bộ nhớ đa tầng](./03-kien-truc-bo-nho-da-tang.md) — SQLite, vector, đồ thị tri thức, mã hoá
- [IPC Tauri và giao thức stdin/stdout](./04-giao-thuc-ipc-tauri-v2.md) — lệnh, principal, sự kiện
- [Crate liva-native-core](../02-thanh-phan/01-liva-native-core.md) — chi tiết lõi
- [Crate liva-body-link và liva-body-sim](../02-thanh-phan/09-liva-body-link.md) — giao thức Body Link v1 và bộ giả lập
- [Crate liva-cup-bridge](../02-thanh-phan/10-liva-cup-bridge.md) — cầu nối Cốc Lyra trên Raspberry Pi
- [Biến môi trường](../03-phat-trien-van-hanh/01-cau-hinh-va-bien-moi-truong.md) — danh mục `LIVA_*`
- [Mục lục tài liệu](../README.md)
