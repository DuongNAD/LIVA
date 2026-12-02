---
title: "So sánh kỹ thuật N21: giữ liva-cua hay thay driver cấp thấp bằng Cua Driver (trycua/cua)"
updated: 2026-12-03
commit: 4df0cb01
status: living
covers:
  - crates/liva-cua/Cargo.toml
  - crates/liva-cua/src/lib.rs
  - crates/liva-cua/src/security.rs
  - crates/liva-cua/src/kill_switch.rs
  - crates/liva-cua/src/audit.rs
  - crates/liva-cua/src/perception/win32.rs
  - liva-native-core/src/mcp/client.rs
---

# So sánh kỹ thuật N21: giữ `liva-cua` hay thay driver cấp thấp bằng Cua Driver (`trycua/cua`)

- **Hạng mục lộ trình:** `N21` (Mốc 3 — Tính năng mở rộng, `docs/04-ke-hoach/01-lo-trinh.md`)
- **Mốc đối chiếu LIVA:** `main` `@ 4df0cb01` (`2026-12-02`)
- **Mốc đối chiếu `trycua/cua`:** `main` `@ 25d7374280170e69024139538de7fc2394218801` (`libs/cua-driver`, `v0.72.0`, `2026-12-02T10:28:13Z`)
- **Phạm vi tài liệu này:** Phân tích so sánh dựa trên mã nguồn thật của cả hai kho (chỉ đọc; **chưa** cài đặt hay chạy binary `cua-driver` vì việc tải script từ mạng và chạy phép thử giao diện thật cần chủ dự án duyệt theo hàng `N21`).

---

## 1. Bảng so sánh trực diện theo 5 tiêu chí

| Tiêu chí | `crates/liva-cua` (hiện tại trên LIVA) | `trycua/cua` — `libs/cua-driver` (`v0.72.0`, `@ 25d73742`) | Nhận xét thực chứng |
|---|---|---|---|
| **1. Tính năng & nền tảng** | **Chỉ Windows** (`Win32CuaDriver` dùng `windows-sys`: `SendInput`, `PostMessageW`, `EnumChildWindows`, Per-Monitor V2 DPI, DWM extended bounds; ngoài Windows nhiều hàm là no-op trả `Ok(())` ở `crates/liva-cua/src/lib.rs`). Có **Android ADB** (`AdbCuaDriver`, `uiautomator dump`). **Chưa dùng `IUIAutomation`** (`crates/liva-cua/src/perception/win32.rs` chỉ dùng `EnumChildWindows` nên mù với điều khiển hiện đại Electron/Chromium/WinUI3/WPF/UWP). `SendInput` chiếm focus người dùng. | **Đa nền tảng (Windows + macOS + Linux):** 15 crate Rust trong `libs/cua-driver/rust/` gồm `platform-windows` (`uia/`, `msaa.rs`, `win32/`, `wgc.rs`, `dxgi_duplication.rs`, `virtualdesk.rs`, `launch_uwp.rs`, `cdp.rs`), `cua-driver-uia` (worker UIAccess), `platform-macos` (AXUIElement/AppKit/SwiftUI chạy nền không cướp focus), `platform-linux` (X11/Wayland/AT-SPI). Giao tiếp MCP qua stdio (`cua-driver mcp`) hoặc UniFFI SDK. **Không** có driver Android ADB. | `cua-driver` vượt trội rõ rệt về **đa nền tảng**, **Windows UIA/WinUI3/WPF/browser** và **không cướp focus**; ngược lại `liva-cua` có sẵn `AdbCuaDriver` và tích hợp đồng bộ trong tiến trình. |
| **2. An ninh & kiểm soát quyền** | Được thiết kế riêng cho mô hình an ninh LIVA: `SecurityGovernor` (`Standard`/`Bounded`/`Unrestricted`, `KERNEL_PROCESS_DENYLIST`, `SECURITY_ELEVATION_DENYLIST`, `ADMIN_TOOLS_DENYLIST`, `PASSWORD_VAULT_DENYLIST`, `PROTECTED_SHELL_CLASSES`, kiểm **UIPI `IntegrityLevel`** theo token, `ExactPidWindowTargetGuard`, `MinimizedWindowGuard`); **Kill-switch phần cứng 5 ms** (`KillSwitchController`: phím `Esc`, giằng chuột lệch >50 px, `cua:emergency_stop` → nhả toàn bộ phím/chuột tổng hợp); **Sổ kiểm toán append-only** (`CuaAuditRecorder` → SQLite `cua_audit_ledger` `INSERT OR IGNORE` + JSONL ngày). | Có `standard` / `bounded` (manifest phê duyệt) / `unrestricted` (cố định lúc khởi động daemon, đổi chế độ phải restart), `standard_user_launch.rs`, `launch_guard.rs`, `DriverAuthorizationHost`. **Không có** kill-switch phần cứng 5 ms kiểu `Esc` + giằng chuột >50 px, **không có** sổ SQLite append-only dùng chung `DbActorHandle` của LIVA, và ghi nhận bài toán UIPI privilege-inversion khi daemon chạy ở mức nâng quyền. Tính năng `Computer History` đang bị đánh dấu **deprecated** (sẽ gỡ sau 26/11/2026). | **Lớp an ninh của `liva-cua` phải giữ nguyên 100%** (đúng yêu cầu hàng `N21` trong `docs/04-ke-hoach/01-lo-trinh.md`): mọi thao tác dù đi qua driver nào đều phải qua `SecurityGovernor` → `KillSwitchController` → `CuaAuditRecorder` trước khi chạm OS. |
| **3. Độ phủ kiểm thử** | `43` file `src/` (`16,098` dòng) + `27` file `tests/` (`17,329` dòng); 5 target test (`cua_harness` gồm 25 module, `perception_tests`, `som_perception_challenge`, `execution_profile_tests`, `adb_driver_tests`). Đã chứng minh chạy xanh trên Windows CI (PR `#54`, run `46813749653`: **`357 passed / 0 failed / 2 ignored`**). Phần lớn test dùng `MockCuaDriver`; chỉ `live_win32` chạm Win32 thật. | **`44` file test tích hợp hermetic** trong `crates/cua-driver/tests/` (policy, permission prompt, named pipe recovery, protocol schema, standard user launch…) và **`41` file E2E GUI thật** trong `crates/cua-driver-e2e/tests/` (Notepad, WinUI3, WPF, AppKit, SwiftUI, Calculator, TextEdit, GTK3/4, LibreOffice, Hyprland, KWin, Wayland, X11, browser). | `liva-cua` có độ phủ unit/adversarial cho lớp chính sách an ninh rất dày (357 test); `cua-driver` có bộ E2E GUI đa nền tảng vượt xa quy mô LIVA có thể tự bảo trì. |
| **4. Giấy phép & rủi ro chuỗi cung ứng** | `MIT OR Apache-2.0` (`crates/liva-cua/Cargo.toml`), 100% mã nội bộ, chỉ phụ thuộc `windows-sys` và các crate workspace sẵn có (0 binary ngoài). | Lõi `libs/cua-driver` là **`MIT License`** (`LICENSE.md`, `Copyright (c) 2025 Cua AI, Inc.`). **BẪY GIẤY PHÉP NGHIÊM TRỌNG:** tiện ích tuỳ chọn `cua-perception` (OmniParser icon detector) mang giấy phép **`AGPL-3.0-only`** (`libs/cua-driver/README.md` cảnh báo đỏ — tuyệt đối không cài/đóng gói!). Tốc độ thay đổi rất nhanh (`v0.72.0`, 74 bản phát hành tới 11/2026). Script cài mặc định là `curl\|bash` / `irm\|iex` (không chấp nhận cho installer LIVA nếu không ghim bản phát hành + SHA-256). | Lõi driver MIT tương thích với LIVA; **bắt buộc cấm `cua-perception` (AGPL-3.0-only)** và ghim phiên bản + kiểm SHA-256 như `artifact_trust.rs` nếu phân phối. |
| **5. Chi phí chuyển đổi & kích thước** | `0` chi phí cho Windows Beta (đã chạy ổn định). Tự viết thêm `platform-macos` (AXUIElement), `platform-linux` (AT-SPI/Wayland), và nâng cấp `perception/win32.rs` từ `EnumChildWindows` sang `IUIAutomation` + background input ước tốn **6–10 tuần công** và nợ bảo trì dài hạn theo từng bản OS. | **Hai đường tích hợp:** (a) **Nhúng crate Cargo (`cua-driver-sdk`)** gặp **xung đột ghim phụ thuộc trực tiếp** (`ort = "=2.0.0-rc.10"` vs `2.0.0-rc.9` của LIVA; `sha2 0.10`/`hkdf 0.12` vs `0.11`/`0.13` của LIVA) và kéo theo 14 crate lớn; (b) **Bọc qua MCP stdio (`cua-driver mcp`)** bằng `liva-native-core/src/mcp/client.rs#McpStdioClient::connect` sau `CuaDriverTrait` tốn khoảng **1–2 tuần công**, 0 xung đột Cargo, nhưng thêm binary ngoài ~**25 MB** (bản release đã strip + fat LTO theo chú thích `libs/cua-driver/rust/Cargo.toml`) và vòng đời tiến trình con. | Tuyệt đối **không** nhúng trực tiếp workspace Cargo của `trycua/cua`; nếu tích hợp, chỉ đi qua biên tiến trình `cua-driver mcp` (stdio) ẩn sau `CuaDriverTrait`. |

---

## 2. Đánh giá 3 phương án cho chủ dự án

### Phương án 1 (Khuyến nghị) — Kiến trúc lai: **giữ `liva-cua` làm vỏ an ninh & driver Windows mặc định cho Beta; dùng `cua-driver mcp` làm backend `CuaDriverTrait` tuỳ chọn ở Mốc 3**
- **Giữ nguyên 100%** `CuaEngine`, `SecurityGovernor`, `KillSwitchController`, `CuaAuditRecorder`, `AdbCuaDriver`, và `Win32CuaDriver` cho Windows Beta (Mốc 2): không thêm rủi ro bản cài, không thêm 25 MB binary, không phải gánh tốc độ biến động `v0.72.x` của upstream trước ngày ra Beta.
- **Ở Mốc 3 (khi mở rộng macOS hoặc cần điều khiển app WinUI3/Electron/background không cướp focus):** cài đặt một adapter `CuaMcpDriver` thực thi đúng `CuaDriverTrait`, nói chuyện với `cua-driver mcp` (chỉ lõi MIT, **cấm tuyệt đối `cua-perception` AGPL-3.0-only**, khởi chạy ở `CUA_DRIVER_PERMISSION_MODE=bounded`, xác thực SHA-256 qua `artifact_trust`) thông qua `liva-native-core/src/mcp/client.rs#McpStdioClient::connect`.
- **Bất biến an ninh:** `CuaEngine::execute_action` vẫn chạy toàn bộ `SecurityGovernor` + `KillSwitchController` + `CuaAuditRecorder` **trước** khi gọi `driver.*`, nên dù dùng `Win32CuaDriver` hay `CuaMcpDriver`, lớp bảo vệ của LIVA không bao giờ bị đi vòng.

### Phương án 2 — Thay hẳn `Win32CuaDriver` bằng `cua-driver` ngay
- **Không khuyến nghị** cho giai đoạn hiện tại: làm phình bộ cài (~25 MB binary ngoài), phụ thuộc chặt vòng phát hành thay đổi nhanh của `trycua/cua` (`v0.72.0`), vẫn phải viết lớp bọc bảo toàn `KillSwitchController` / `SecurityGovernor` / `cua_audit_ledger`, và không giải quyết nút cổ chai nào của Mốc 2 Beta Windows.

### Phương án 3 — Tự viết lại hoàn toàn UIA Windows + macOS AXUIElement + Linux AT-SPI trong `liva-cua`
- **Không khuyến nghị** cho macOS/Linux: chi phí 6–10 tuần công và bộ test GUI đa nền tảng rất đắt để tự duy trì so với 85 bộ test có sẵn của `cua-driver` (MIT). Riêng trên Windows nếu chỉ cần đọc cây UIA chỉ-đọc cho bộ nhớ thị giác `U20`, có thể dùng `windows 0.62` (`Win32_UI_Accessibility`) gọn nhẹ riêng mà không cần kéo cả `cua-driver`.

---

## 3. Bước nghiệm thu thực nghiệm kế tiếp (chờ chủ dự án quyết `OWNER-GATE`)

Theo điều kiện đóng hàng `N21` tại `docs/04-ke-hoach/01-lo-trinh.md`, trước khi quyết định cuối cùng và viết bất kỳ dòng mã adapter nào cho Mốc 3:
1. Chủ dự án xác nhận chọn **Phương án 1 (khuyến nghị)** hay Phương án 2/3.
2. Nếu duyệt thử nghiệm thực tế (để đóng trọn `N21`): cho phép tải một bản phát hành ghim phiên bản + SHA-256 của binary `cua-driver` (MIT, **không** cài `cua-perception` AGPL) trên Windows và macOS có giao diện thật, chạy phép thử A/B 3 thao tác (*liệt kê cửa sổ*, *click một nút*, *gõ chữ vào ô nhập* trên Notepad / TextEdit) qua `liva-native-core/src/mcp/client.rs#McpStdioClient::connect`, đo tỉ lệ thành công, có cướp focus hay không, và độ trễ từng thao tác so với `Win32CuaDriver`.

---

## 4. Quyết định (`QD-N21`)

- **Người quyết định:** Chủ dự án (`QD-N21`).
- **Ngày quyết định:** 03/12/2026.
- **Kết luận:** Chọn **Phương án 1 — giữ `liva-cua`**, không thay phần driver cấp thấp bằng Cua Driver (`trycua/cua`); đóng hàng `N21` trong `docs/04-ke-hoach/01-lo-trinh.md` và không mở việc chuyển driver.
- **Lý do:**
  1. `crates/liva-cua` đã tích hợp đầy đủ lớp an ninh nội bộ (`SecurityGovernor`, `KillSwitchController`, `CuaAuditRecorder`) cùng bộ kiểm thử an ninh riêng (`SEC-CUA-AUTHZ`, `SEC-CUA-DRIVER`, 357 test xanh trên Windows CI).
  2. Tiện ích đi kèm `cua-perception` mang giấy phép **`AGPL-3.0-only`**, xung đột với giấy phép **`MIT OR Apache-2.0`** của LIVA.
- **Ràng buộc bắt buộc:** Tuyệt đối **không cài đặt hay đóng gói `cua-perception` (AGPL-3.0-only)**. Mọi đề xuất xét lại việc chuyển driver trong tương lai đều phải có quyết định mới của chủ dự án.
