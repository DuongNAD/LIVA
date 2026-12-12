---
title: "Crate liva-cup-bridge: cầu nối cốc Lyra trên Raspberry Pi"
updated: 2026-12-12
commit: cb146e93
status: living
covers:
  - crates/liva-cup-bridge/Cargo.toml
  - crates/liva-cup-bridge/src/main.rs
  - crates/liva-cup-bridge/src/lib.rs
  - crates/liva-cup-bridge/src/local_ws.rs
  - crates/liva-cup-bridge/src/upstream.rs
  - crates/liva-cup-bridge/src/store.rs
  - crates/liva-cup-bridge/src/protocol.rs
  - crates/liva-cup-bridge/src/mcp.rs
  - crates/liva-cup-bridge/src/mute.rs
  - crates/liva-cup-bridge/src/offline_command.rs
  - crates/liva-cup-bridge/src/wled.rs
  - crates/liva-cup-bridge/src/health.rs
  - crates/liva-cup-bridge/src/static_files.rs
---

# Crate `liva-cup-bridge`: cầu nối cốc Lyra trên Raspberry Pi

`crates/liva-cup-bridge` (binary `liva-cup-bridge`, edition 2024, `#![forbid(unsafe_code)]`) là tiến trình nền chạy trên Raspberry Pi 5 bên trong "Lyra trong cốc". Cầu nối giữ kênh TLS 1.3 mTLS bền vững tới lõi LIVA trên máy tính, phục vụ giao diện `cup.html` + WebSocket cục bộ trên loopback `127.0.0.1:9444`, xử lý ghép đôi SPAKE2, chạy máy chủ MCP cục bộ điều khiển LED WLED/biểu cảm avatar, quản lý nút tắt mic phần cứng GPIO, và cung cấp chế độ kiểm tra sức khoẻ chỉ-đọc `--health`. Tài liệu này mô tả hiện trạng tại commit `95a09fe8`.

## 1. Vai trò và sơ đồ luồng

```
┌──────────────────────────────── Raspberry Pi 5 (Cốc Lyra) ────────────────────────────────┐
│                                                                                           │
│  Chromium kiosk (cup.html)                                                                │
│    │  1) HTTP GET /cup.html -> static_files.rs (tiêm <meta name="liva-cup-token">)        │
│    │  2) WS ws://127.0.0.1:9444/ws (Sec-WebSocket-Protocol: liva-cup-v1, liva-token.<T>)  │
│    ▼                                                                                      │
│  local_ws.rs (chỉ loopback 127.0.0.1 / ::1, giới hạn max_clients)                         │
│    ├── Lệnh điều khiển JSON (pair_submit, unpair, mcp_ui_response)                        │
│    ├── Khung nhị phân Body Link (validate_relay_frame + chặn MIC_IN khi mic_muted=true)   │
│    ▼                                                                                      │
│  liva-cup-bridge (lib.rs)                                                                 │
│    ├── store.rs     : cup_identity.json, paired_server.json, mic_mute_state.json (0600)   │
│    ├── mute.rs      : nút GPIO vật lý (chống rung 40 ms) -> cắt MIC_IN + LED đỏ tĩnh      │
│    ├── mcp.rs       : JSON-RPC 2.0 trên khung 0x30 (uỷ quyền UI qua UiMcpBroker)          │
│    ├── wled.rs      : HTTP LAN tới ESP32 WLED (chỉ /json/state, /json/info, sáng <= 128)  │
│    └── upstream.rs  : tự nối lại backoff + jitter, heartbeat PING/PONG, SPAKE2 pairing    │
│           │                                                                               │
└───────────┼───────────────────────────────────────────────────────────────────────────────┘
            │ TLS 1.3 mTLS (ALPN liva-body-link/1, ghim vân tay SHA-256 hai chiều)
            ▼
  liva-native-core (liva-native-core/src/cup/server.rs, mặc định :9443)
```

- Điểm khởi chạy thư viện: `crates/liva-cup-bridge/src/lib.rs#BridgeServer::start` (và `BridgeServer::start_with_mute_button` cho kiểm thử) trả về `BridgeHandle` (`local_addr`, `cup_fingerprint`, `session_token`, `is_mic_muted`, `shutdown`). **[OK]**
- Lọc log chống rò bí mật: `crates/liva-cup-bridge/src/lib.rs#SafeBridgeFilter::from_spec` và `crates/liva-cup-bridge/src/lib.rs#is_blocked_log_target` chặn log mức thấp từ các crate mạng/WS (`tokio_tungstenite`, `tungstenite`, `hyper`, `rustls`) để không bao giờ ghi header `Sec-WebSocket-Protocol` chứa token phiên ra log. **[OK]**

## 2. Chuyển tiếp khung và ranh giới bảo mật cục bộ (`local_ws.rs`, `protocol.rs`, `static_files.rs`)

- **Chỉ lắng nghe loopback:** `crates/liva-cup-bridge/src/upstream.rs#ensure_loopback_bind` từ chối khởi động nếu `--ws-bind` không phải loopback; `crates/liva-cup-bridge/src/local_ws.rs#is_allowed_peer_ip` kiểm lại IP kết nối đến. Giới hạn tải gồm `MAX_CONCURRENT_HTTP_CONNS = 32`, `HTTP_HEADER_READ_TIMEOUT = 5 s`, `MAX_CONCURRENT_STATIC_READS = 4`, `MAX_CUP_HTML_BYTES = 1 MiB`, `MAX_STATIC_FILE_BYTES = 64 MiB`, `MAX_CONTROL_TEXT_BYTES = 16 KiB` (`crates/liva-cup-bridge/src/local_ws.rs:43-51`, `crates/liva-cup-bridge/src/protocol.rs:25-34`). **[OK]**
- **Xác thực WebSocket cục bộ (Phương án A):**
  - Khi phục vụ `/cup.html`, `crates/liva-cup-bridge/src/static_files.rs#StaticWebDir::resolve_safe_path` chặn path traversal / symlink thoát gốc, `crates/liva-cup-bridge/src/static_files.rs#inject_cup_token_meta` tiêm `<meta name="liva-cup-token" content="...">` vào `<head>`, và `crates/liva-cup-bridge/src/local_ws.rs#build_cup_html_csp` gắn header `Content-Security-Policy` (`frame-ancestors 'none'; object-src 'none'; base-uri 'none'; connect-src` khoá loopback cổng cầu nối, `SEC-CUP-04`).
  - Kết nối `WS_PATH = "/ws"` kiểm đồng bộ `Host` và `Origin` (hỗ trợ `http://127.0.0.1:<port>`, `http://localhost:<port>`, và `http://[::1]:<port>` khi bind IPv6, `SEC-CUP-04`) và bắt buộc gửi subprotocol `WS_SUBPROTOCOL = "liva-cup-v1"` kèm `WS_TOKEN_PREFIX = "liva-token."` khớp `crates/liva-cup-bridge/src/store.rs#ct_eq_str` (so sánh hằng thời gian); không nhận token trên query string. **[OK]**
- **Danh sách cho phép khung nhị phân theo chiều (`crates/liva-cup-bridge/src/protocol.rs#validate_relay_frame`):**
  - Chiều web → LIVA (`is_allowed_web_to_liva`, `crates/liva-cup-bridge/src/protocol.rs:153`): **chỉ** cho phép `MIC_IN` (`0x01`), `ACK_PLAYING` (`0x04`), `PRESENCE` (`0x21`), `MCP_MESSAGE` (`0x30`); khi nút phần cứng đang khoá mic (`crates/liva-cup-bridge/src/mute.rs#should_block_relay_frame`), mọi khung `MIC_IN` bị thả cứng ngay tại cầu nối.
  - Chiều LIVA → web (`is_allowed_liva_to_web`, `crates/liva-cup-bridge/src/protocol.rs:163`): chỉ cho phép `SPEAKER_OUT` (`0x02`), `FLUSH` (`0x03`), `VISEME` (`0x06`), `STATE` (`0x20`), `ERROR` (`0x14`), `MCP_MESSAGE` (`0x30`).
  - Khung quản trị (`HELLO`, `HELLO_ACK`, `PING`, `PONG`, `PAIR_*`) do `upstream.rs` tự xử lý, không chuyển tiếp qua WebSocket trình duyệt. **[OK]**
- **Kênh điều khiển JSON văn bản (`BridgeControlEvent`, `ClientControlCommand`):** báo trạng thái `ConnectionState` (`unpaired`, `connecting`, `connected`, `reconnecting`) kèm cờ `mic_muted`, nhận `pair_submit` / `unpair` / `mcp_ui_response` từ trang web. **[OK]**

## 3. Kết nối ngược dòng và ghép đôi (`upstream.rs`)

- `crates/liva-cup-bridge/src/upstream.rs#run_upstream_manager` đọc hồ sơ đã ghép từ `BridgeStore::load_paired_server`:
  - Khi chưa ghép (`ConnectionState::Unpaired`): chờ lệnh `UpstreamCommand::PairSubmit` từ giao diện, mở kết nối TLS 1.3 ghim vân tay máy chủ (`ServerCertPolicy::Pinned`), thực hiện SPAKE2 qua `liva_body_link::ClientPairingSession`, lưu `PairedServerRecord` xuống đĩa quyền `0600` rồi chuyển sang phiên chính.
  - Khi đã ghép: tự động nối lại theo cấp số nhân có jitter (`crates/liva-cup-bridge/src/upstream.rs#compute_backoff_with_jitter`, sàn `MIN_BACKOFF_FLOOR = 250 ms`), gửi `HELLO` với capability `CUP_MCP_CAPABILITY = "mcp_2024_11_05"`, giữ sống bằng `PING`/`PONG` mỗi `10 s` (ngắt sau 3 nhịp lỡ = `30 s`, `crates/liva-cup-bridge/src/upstream.rs:34-37`).
  - Khi máy chủ trả lỗi thu hồi ghép đôi hoặc nhận lệnh `unpair`: xoá `paired_server.json` (`BridgeStore::delete_paired_server`), chuyển về `Unpaired` và không tự nối lại. **[OK]**

## 4. Các cờ dòng lệnh (`main.rs`)

Tất cả 16 cờ CLI khai báo tại `crates/liva-cup-bridge/src/main.rs:20-87`:

| Cờ dòng lệnh | Mặc định | Ý nghĩa |
|---|---|---|
| `--ws-bind <ADDR>` | `127.0.0.1:9444` | Địa chỉ lắng nghe HTTP/WS cục bộ (chỉ cho loopback) |
| `--state-dir <DIR>` | `/var/lib/liva-cup-bridge` | Thư mục lưu chứng chỉ, hồ sơ ghép đôi và trạng thái tắt mic |
| `--web-dir <DIR>` | *(tắt)* | Thư mục bundle web tĩnh (ví dụ `liva-ui/dist`) phục vụ tại `/` |
| `--session-token-file <PATH>` | *(tắt)* | Ghi token phiên cục bộ ra tệp quyền `0600` (không in ra log/stdout) |
| `--max-clients <N>` | `2` (`DEFAULT_MAX_LOCAL_CLIENTS`) | Số kết nối WS cục bộ đồng thời tối đa |
| `--device-name <STR>` | `liva-cup` | Tên thiết bị gửi trong `HELLO` và `PAIR_START` |
| `--initial-backoff-ms <MS>` | `1000` (kẹp ≥ 250) | Thời gian chờ nối lại khởi đầu |
| `--max-backoff-ms <MS>` | `30000` | Trần chờ nối lại tối đa |
| `--wled-url <URL>` | *(tắt)* | URL cố định của ESP32 WLED trong LAN (ví dụ `http://wled-lyra.local`) |
| `--wled-max-brightness <0..=128>` | `128` (`DEFAULT_WLED_MAX_BRIGHTNESS`) | Trần độ sáng WLED (tôn trọng giới hạn dòng ABL 500 mA) |
| `--wled-timeout-ms <MS>` | `2500` (kẹp ≥ 250) | Timeout mỗi yêu cầu HTTP tới WLED |
| `--mute-button-gpio <LINE>` | *(tắt)* | Số dòng GPIO Linux đọc nút tắt mic phần cứng (ví dụ `17` trên Pi 5) |
| `--mute-button-chip <PATH>` | *(tự dò)* | Đường dẫn device GPIO (`pinctrl-rp1` / `/dev/gpiochip0`) |
| `--health` (bí danh `--status`) | `false` | Chế độ chỉ-đọc in báo cáo tình trạng cốc rồi thoát (`health.rs`) |
| `--health-timeout-ms <MS>` | `2000` (kẹp ≥ 200) | Timeout thăm dò TCP tới LIVA trong `--health` |
| `--allow-loopback-wled-for-test` *(ẩn, chỉ dev/test)* | `false` | Mở ngoại lệ loopback cho `--wled-url` khi test cục bộ (`SEC-CUP-01`; cấm dùng trên Pi production; `*.local` về loopback vẫn luôn bị chặn) |

## 5. File trạng thái và quyền truy cập (`store.rs`)

Trên Raspberry Pi không có OS keystore phần cứng mặc định, nên `crates/liva-cup-bridge/src/store.rs#BridgeStore::new` lưu trạng thái vào `--state-dir` bằng hàm nguyên tử `crates/liva-cup-bridge/src/store.rs#write_secret_file_atomic` (tạo tệp tạm chế độ `0600` → ghi → `sync_all` → `rename` → xác nhận lại `0600`; thư mục `state_dir` được tạo và luôn siết lại quyền `0700` qua `ensure_parent_dir` trên Unix kể cả khi đã tồn tại sẵn với quyền rộng hơn, `SEC-CUP-05`, còn struct trung gian `StoredIdentityJson` / `StoredPairedJson` và buffer dây dẫn `HELLO` đều triển khai `Zeroize`/`ZeroizeOnDrop`, `SEC-CUP-03`):

| Tệp trong `--state-dir` | Nội dung | Bảo vệ |
|---|---|---|
| `cup_identity.json` | Chứng chỉ X.509 tự ký + khoá riêng Ed25519 của cốc (`load_or_generate_identity`) | Quyền `0600`, bộ đệm bọc `Zeroizing` |
| `paired_server.json` | `PairedServerRecord`: host, port, vân tay máy chủ, `device_id`, `auth_token` | Quyền `0600`, `auth_token` bọc `Zeroizing`, xoá khi `unpair` |
| `mic_mute_state.json` | Trạng thái `mic_muted: bool` của nút tắt mic phần cứng (`load_mic_muted` / `save_mic_muted`) | Quyền `0600` (giữ trạng thái tắt mic qua khởi động lại) |
| `--session-token-file` *(tuỳ chọn)* | Token phiên WS cục bộ sinh ngẫu nhiên mỗi lần chạy (`generate_session_token`) | Quyền `0600`, ghi nguyên tử, tuyệt đối không in ra log |

## 6. Máy chủ MCP của cốc và điều khiển WLED (`mcp.rs`, `wled.rs`)

`crates/liva-cup-bridge/src/mcp.rs#CupMcpServer::new` xử lý khung `MCP_MESSAGE` (`0x30`, JSON-RPC 2.0, phiên bản giao thức `CUP_MCP_PROTOCOL_VERSION = "2024-11-05"`, tên `CUP_MCP_SERVER_NAME = "liva-cup"`, tối đa `MAX_CUP_MCP_IN_FLIGHT = 16` yêu cầu đồng thời). Hỗ trợ 3 phương thức `initialize`, `tools/list`, `tools/call` với 4 công cụ:

| Công cụ MCP | Trạng thái | Cách thực thi & chốt an toàn (`mcp.rs`, `wled.rs`) |
|---|---|---|
| `cup_set_expression` | **[OK]** | Uỷ quyền sang `cup.html` qua `crates/liva-cup-bridge/src/mcp.rs#UiMcpBroker::request_ui` (timeout `3 s`), kiểm tra `emotion` nằm trong `EXPRESSION_ALLOWLIST` |
| `cup_set_led` | **[OK]** | Gửi `POST /json/state` tới ESP32 WLED qua `crates/liva-cup-bridge/src/wled.rs#WledClient::post_state` (`WLED_ALLOWED_PRESETS`, kẹp sáng `<= 128`); khi `mic_muted = true`, giữ ưu tiên LED đỏ tĩnh (`WLED_MIC_MUTED_PRESET = "muted"`, `build_mic_muted_wled_payload`) |
| `cup_get_status` | **[OK]** | Gom trạng thái kết nối, `mic_muted`, thông tin WLED (`GET /json/info`), và trạng thái UI (`1 s` timeout); không nhận tham số ngoài `{}` |
| `cup_take_photo` | **[MỘT PHẦN]** — tắt cứng ở v1 | `crates/liva-cup-bridge/src/main.rs:128` đặt cứng `camera_tool_enabled: false` (`QD-BODYLINK` Q7); gọi tới trả mã lỗi `-32601 TOOL_DISABLED_IN_V1`. Trong code đã có khung thông báo riêng tư trước chụp `DEFAULT_PHOTO_PRE_NOTICE_DELAY = 500 ms`, `DEFAULT_PHOTO_COOLDOWN = 10 s`, trần `MAX_PHOTO_RAW_BYTES = 184_320` B (chỉ bật trong test riêng tư) |

- **Chống SSRF của `WledClient` (`crates/liva-cup-bridge/src/wled.rs`):** chỉ cho phép HTTP thuần không redirect, chỉ 2 đường dẫn `WLED_ALLOWED_PATHS = ["/json/state", "/json/info"]`, chỉ cổng hợp lệ và IP LAN RFC1918 / IPv6 ULA (`fc00::/7`) hoặc mDNS `*.local` qua `ValidatedWledEndpoint::parse_and_validate` + `is_allowed_wled_ip` + `validate_resolved_wled_addrs` (chặn tuyệt đối `127.0.0.0/8`, `::1`, `localhost` ở bản production và cấm `*.local` phân giải về loopback trong mọi cấu hình, `SEC-CUP-01`; loopback chỉ mở qua cờ kiểm thử tường minh `WledConfig::allow_loopback_for_test` / `--allow-loopback-wled-for-test`), giới hạn thân phản hồi `MAX_WLED_RESPONSE_BYTES = 64 KiB`.

## 7. Nút tắt mic phần cứng GPIO và lệnh `--health` (`mute.rs`, `health.rs`)

- **Nút tắt mic vật lý (`crates/liva-cup-bridge/src/mute.rs`):** **[MỘT PHẦN]** (tắt mặc định khi không truyền `--mute-button-gpio`). Trên Linux dùng `gpiocdev 0.8` (`LinuxGpioButtonReader::open`, `open_platform_mute_button`), chống rung `DEFAULT_MUTE_DEBOUNCE_MS = 40 ms` (`MuteDebouncer`), lưu trạng thái vào `mic_mute_state.json`, cập nhật `MicMuteState` để chặn cứng mọi khung `MIC_IN` ở cầu nối, đẩy `BridgeControlEvent::Status { mic_muted }` ra `cup.html`, và đặt WLED sang preset đỏ tĩnh `muted`. Nền tảng ngoài Linux dùng `NoopPlatformButtonReader`.
- **Chế độ kiểm tra sức khoẻ (`crates/liva-cup-bridge/src/health.rs`):** **[OK]** — chạy `liva-cup-bridge --health` (`run_health_check`, `format_health_report`) kiểm chỉ-đọc: trạng thái ghép đôi (`PairingHealth`), khả năng nối TCP tới LIVA (`LivaReachability`), WLED (`WledHealth`), trạng thái tắt mic (`MicMuteHealth`), thiết bị âm thanh hệ thống (`SystemAudioProbe`), và không bao giờ in bí mật hay token.
- **Bộ phân tích câu lệnh tiếng Việt ngoại tuyến (`crates/liva-cup-bridge/src/offline_command.rs`):** **[MỘT PHẦN]** *(N44 bước 1 / K89)* — module thuần Rust, tất định (`crates/liva-cup-bridge/src/offline_command.rs#parse_offline_command`, `crates/liva-cup-bridge/src/offline_command.rs#OfflineCommand`) chuẩn hoá chuỗi tiếng Việt (hoa/thường, có dấu/không dấu/NFD/lỗi dấu nhẹ, bỏ từ đệm lịch sự, đọc chữ số và số bằng chữ gồm `"mốt"`, `"tư"`, `"lăm"`, `"linh"`, `"lẻ"`, `"rưỡi"`, `"nửa tiếng"`) và phân tích 3 nhóm lệnh: hỏi giờ (`GetTime`), chỉnh âm lượng loa (`VolumeCommand`, biên `0..=100`), hẹn giờ cục bộ (`TimerCommand`, biên `5 s..=24 h`), trả `None` với câu mơ hồ/ngoài phạm vi. Riêng từ `"sáu"` viết có dấu được giữ thành token riêng trước khi bỏ dấu (`crates/liva-cup-bridge/src/offline_command.rs#normalize_to_tokens`), để không bị cắt như từ nối `"sau"` (`"hẹn giờ sáu mươi giây"` = 60 s); câu không dấu `"hen gio sau muoi giay"` vẫn mơ hồ và đọc như cũ. **Hiện mới có module và unit test, chưa nối vào `main.rs` hay bất kỳ đường chạy nào** (việc nối ASR cục bộ, `wpctl`, đồng hồ hẹn giờ và hiển thị lên `cup.html` thực hiện sau K77 và đo thực địa trên Pi 5).

## 8. Kiểm thử có sẵn

`crates/liva-cup-bridge/tests/` gồm 7 bộ test tích hợp (cùng các unit test nội bộ trong từng module):

- `e2e_bridge.rs`: luồng đầy đủ `cup.html` (WS giả lập) ↔ `liva-cup-bridge` ↔ `SimServer` (TLS 1.3 + SPAKE2 + âm thanh/viseme/flush/unpair). **[OK]**
- `e2e_reconnect.rs`: ngắt/nối lại backoff khi máy chủ LIVA tắt mở giữa chừng. **[OK]**
- `mcp_server.rs`: 4 công cụ MCP, uỷ quyền `UiMcpBroker`, kẹp sáng WLED, khoá cứng `cup_take_photo` ở v1, giới hạn đồng thời. **[OK]**
- `led_state_consistency.rs`: nhất quán trạng thái LED giữa `STATE`, `cup_set_led`, và ưu tiên `mic_muted`. **[OK]**
- `mute_button.rs`: chống rung `MuteDebouncer`, chặn khung `MIC_IN`, lưu/đọc `mic_mute_state.json`, WLED đỏ tĩnh. **[OK]**
- `health_cli.rs`: đầu ra `--health` / `--status` ở các trạng thái chưa ghép, đã ghép, LIVA tắt/bật, khẳng định 0 rò bí mật. **[OK]**
- `trace_redaction.rs`: xác minh `SafeBridgeFilter` không rò `liva-token.*` kể cả khi `RUST_LOG=trace`. **[OK]**

## 9. Giới hạn còn lại

- **WLED loopback (`SEC-CUP-01`):** đã đóng ở `M43` — production chặn tuyệt đối `127.0.0.0/8`, `::1`, `localhost` và cấm `*.local` phân giải về loopback.
- **Phần cứng Pi 5 & GPIO thật:** `LinuxGpioButtonReader` và unit systemd duy nhất (`deploy/cup/liva-cup-bridge.service`, đã gỡ bản sao cũ trùng lặp trong `crates/liva-cup-bridge/deploy/` ở `SEC-CUP-02`) mới được kiểm bằng mock/container; chờ nghiệm thu trên phần cứng Pi 5 + màn DFR1262 + vòng LED ESP32 thật (xem `deploy/cup/RUNBOOK.md`).
- **Không có nút bật lại mic từ xa:** theo nguyên tắc riêng tư, trạng thái `mic_muted` chỉ đổi bằng nút vật lý trên đế cốc; đồng bộ chỉ-đọc trạng thái `mic_muted` ngược lên LIVA Dashboard nằm ở đợt mở rộng tiếp theo.
- **`cup_take_photo`:** tắt cứng ở v1 (`camera_tool_enabled = false`).

## Liên quan

- [Crate liva-body-link và liva-body-sim](./09-liva-body-link.md) — định dạng khung, TLS 1.3 mTLS, SPAKE2 và bộ giả lập
- [Giao diện liva-ui](./08-liva-ui.md) — trang `cup.html` và bộ thu/phát phía trình duyệt
- [Hướng dẫn người dùng Cốc Lyra](../03-phat-trien-van-hanh/06-huong-dan-nguoi-dung-coc-lyra.md)
- [Tổng quan kiến trúc](../01-kien-truc/01-tong-quan-va-tam-nhin.md)
