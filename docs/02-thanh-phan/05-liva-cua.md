---
title: "Crate liva-cua: tự động hoá máy tính (CUA)"
updated: 2026-12-08
commit: 6d951fdb
stale-ok: 2824ed52
status: living
covers:
  - crates/liva-cua/Cargo.toml
  - crates/liva-cua/src/lib.rs
  - crates/liva-cua/src/kill_switch.rs
  - crates/liva-cua/src/security.rs
  - crates/liva-cua/src/audit.rs
  - crates/liva-cua/src/perception/engine.rs
  - crates/liva-cua/src/adb/mod.rs
  - liva-native-core/src/commands/cua.rs
---

# Crate liva-cua: tự động hoá máy tính (CUA)

`crates/liva-cua` là động cơ Computer-Use Agent của LIVA: liệt kê cửa sổ, đọc cây điều khiển, gửi thao tác chuột/bàn phím tổng hợp, chặn thao tác nguy hiểm, dừng khẩn cấp và ghi sổ kiểm toán. Crate nhắm Windows (gọi Win32 qua `windows-sys`); trên nền khác phần lớn đường gọi Win32 bị `#[cfg(windows)]` loại ra. Tài liệu này mô tả hiện trạng tại commit `2772cf35`, dành cho người sửa crate hoặc nối nó vào lõi.

## 1. Vị trí trong workspace

- Crate edition 2021, phụ thuộc `windows-sys` với các feature `Win32_UI_Input_KeyboardAndMouse`, `Win32_UI_HiDpi`, `Win32_Graphics_Dwm`, `Win32_Security`… và `liva-storage` để ghi sổ kiểm toán qua `DbActorHandle` (`crates/liva-cua/Cargo.toml:4`, `crates/liva-cua/Cargo.toml:10-28`).
- Lõi tạo đúng một `CuaEngine` lúc khởi động, với driver Win32 và handle ghi của DB, rồi giao nó cho MCP server (`liva-native-core/src/boot.rs#build_app_state`, `crates/liva-cua/src/lib.rs#CuaEngine::new`, `liva-native-core/src/mcp/server.rs#NativeMcpServer::set_cua`). **[OK]**
- Cấu hình lúc boot đọc từ biến môi trường: `LIVA_CUA_PERMISSION_MODE` (mặc định `bounded`), `LIVA_CUA_KILL_SWITCH` (mặc định bật), `LIVA_CUA_AUDIT_LOGGING` (mặc định bật), `LIVA_CUA_TIMEOUT_MS` (mặc định 5000) (`liva-native-core/src/boot.rs:382-408`).
- Lệnh IPC `cua:*` đi qua `liva-native-core/src/commands/cua.rs#handle`: `list_windows`, `execute_action`, `emergency_stop` (chỉ kích hoạt dừng, từ chối `reset: true`), `reset_emergency_stop` (chỉ cấp cho `TauriDashboard`), `set_mode`, `get_status`, `query_audit_logs`, `inspect_ui_tree`, `show_me` (chỉ-đọc tìm phần tử UIA + vẽ khung click-xuyên-qua tự tắt, cấp cho `TauriWidget` & `TauriDashboard`, từ chối `TauriSetup` & `Telegram`, không nối vào tool LLM hay `NATIVE_AUTOEXEC`), `read_window_text` (K91 / N78: chỉ-đọc văn bản cửa sổ đang mở qua UIA theo yêu cầu trực tiếp, đi qua đủ 4 lớp `liva-native-core/src/visual_memory/policy.rs`, chặn cửa sổ nhạy cảm/LIVA trước UIA, bỏ ô mật khẩu & phần ngoài màn hình, tẩy bí mật, không lưu DB, không vòng nền, độc lập cờ đồng ý U20, log chỉ ghi độ dài + số mục lọc, cấp cho `TauriWidget` & `TauriDashboard`, từ chối `TauriSetup`, `Telegram` & MCP ngoài, không đưa vào `NATIVE_AUTOEXEC`), `execute_som_action`, `run_profile`, `list_devices`.

## 2. Cấu trúc `CuaEngine`

`CuaEngine` giữ bốn thành phần: `SecurityGovernor`, `KillSwitchController`, `CuaAuditRecorder` và một driver cài `CuaDriverTrait` (`Win32CuaDriver`, `AdbCuaDriver` hoặc `MockCuaDriver`) (`crates/liva-cua/src/lib.rs#CuaEngine::new_with_deps`). Bộ định tuyến `System1ActionRouter` không nằm trong `CuaEngine` mà bọc một `Arc<CuaEngine>` từ bên ngoài (`crates/liva-cua/src/router.rs#System1ActionRouter::new`).

```
CuaEngine
├── SecurityGovernor      quyền, denylist/allowlist, UIPI, phím nóng nguy hiểm   (security.rs)
├── KillSwitchController  Esc / giằng chuột / IPC → dừng và nhả phím             (kill_switch.rs)
├── CuaAuditRecorder      ring buffer + SQLite cua_audit_ledger + JSONL           (audit.rs)
└── driver                Win32CuaDriver | AdbCuaDriver | MockCuaDriver
```

Một thao tác đi qua `crates/liva-cua/src/lib.rs#CuaEngine::execute_action` theo thứ tự: kiểm tra đã dừng khẩn cấp chưa → kiểm tra chế độ quyền (`Standard` chỉ đọc) → kiểm tra trạng thái cửa sổ đích → `SecurityGovernor` đánh giá denylist, UIPI, allowlist, phím nóng, toạ độ → bật bộ dò giằng chuột → gửi cho driver kèm token huỷ. Mỗi nhánh từ chối đều ghi một `CuaAuditEvent`.

## 3. Các phân hệ

### 3.1. Toạ độ và DPI

Crate bật Per-Monitor V2 DPI awareness (rơi về V1 hoặc System-aware nếu không có) và quy đổi toạ độ bằng phép nhân chia số nguyên quanh `STANDARD_DPI = 96` (`crates/liva-cua/src/geometry/dpi.rs:21-38`, `crates/liva-cua/src/geometry/dpi.rs#DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2`). Biên cửa sổ lấy từ `DwmGetWindowAttribute` (extended frame bounds) và `WindowFromPoint` được dùng để xác nhận điểm đích thuộc đúng cửa sổ (`crates/liva-cua/src/router.rs#TargetResolver::translate_coordinates`). **[OK]** trên Windows.

### 3.2. Công tắc ngắt khẩn cấp (`kill_switch.rs`)

Ba nguồn kích hoạt (`crates/liva-cua/src/kill_switch.rs#HaltReason`):

- phím Esc: một luồng OS riêng thăm dò `GetAsyncKeyState(VK_ESCAPE)` mỗi 5 ms (`crates/liva-cua/src/kill_switch.rs#KillSwitchController::start_poller`, `crates/liva-cua/src/kill_switch.rs#KillSwitchConfig::default`);
- người dùng giằng chuột thật lệch quá 50 px trong khi đang có thao tác tổng hợp (cùng luồng thăm dò, ngưỡng trong `KillSwitchConfig::default`);
- lệnh IPC `cua:emergency_stop` → `crates/liva-cua/src/lib.rs#CuaEngine::trigger_emergency_halt` → `crates/liva-cua/src/kill_switch.rs#KillSwitchController::trigger_halt`.

Khi dừng, token huỷ được bật để cắt vòng gõ phím/kéo thả đang chạy, rồi `crates/liva-cua/src/kill_switch.rs#release_all_synthetic_inputs` gửi `SendInput` nhả chuột trái/phải/giữa và các phím bổ trợ, kèm `PostMessageW` `WM_*BUTTONUP` vào cửa sổ đích. Luồng thăm dò khởi động ngay trong `KillSwitchController::new` khi `LIVA_CUA_KILL_SWITCH` bật. **[OK]** trên Windows. Chú thích trong mã ghi độ trễ dừng "< 15ms"; con số này chưa được đo lại trong tài liệu này.

### 3.3. Kiểm soát quyền và cửa sổ được bảo vệ

- **Chế độ quyền** `PermissionMode`: `Standard` (chỉ đọc, từ chối mọi thao tác thay đổi, nhưng vẫn kiểm denylist trước `BringToFront` / `RestoreWindow`), `Bounded` (mặc định: allowlist tiến trình, denylist, chặn phím nóng kể cả qua chuỗi phím nhấn giữ `PressKey`, giới hạn toạ độ), `Unrestricted` (`crates/liva-cua/src/types.rs#PermissionMode`, `crates/liva-cua/src/security.rs#SecurityGovernor::evaluate_permission_mode`).
- **Denylist cửa sổ và bảo vệ cửa sổ của chính LIVA** áp dụng ở mọi chế độ (bao gồm `Standard`, `Bounded` và `Unrestricted`): từ chối mọi mục tiêu thuộc PID hiện tại của tiến trình LIVA (`std::process::id()`), PID đăng ký bổ sung, `uwp_app_pid` trùng LIVA, chuỗi sở hữu/cửa sổ cha Win32 (`GA_ROOT`/`GA_ROOTOWNER`/`GW_OWNER`) và tên tiến trình LIVA (`liva-native-core`, `liva-desktop`, `liva-cup-bridge`, `lyra`) ở cả `SecurityGovernor`, `CuaEngine` (`execute_action`, `inspect_ui_tree`, `perceive_target`, `list_windows`), `Win32CuaDriver` lẫn tầng gửi đầu vào (`SendInput`, `PostMessageW`, con trỏ tổng hợp và kiểm tra điểm/cửa sổ nền trước) (`crates/liva-cua/src/security.rs#SELF_LIVA_PROCESS_DENYLIST`, `crates/liva-cua/src/security.rs#SecurityGovernor::evaluate_self_window_target`, `crates/liva-cua/src/security.rs#ensure_hwnd_not_self_owned`, `crates/liva-cua/src/security.rs#ensure_screen_point_not_self_owned`, `crates/liva-cua/src/security.rs#ensure_foreground_not_self_owned`); cùng denylist tiến trình lõi hệ điều hành (`csrss.exe`, `lsass.exe`, `dwm.exe`…), hộp thoại nâng quyền (`consent.exe`, `credentialdialoghost.exe`, `sechealthui.exe`), công cụ quản trị (`taskmgr.exe`, `regedit.exe`, `mmc.exe`), trình quản lý mật khẩu, và lớp cửa sổ taskbar/desktop (`crates/liva-cua/src/security.rs#KERNEL_PROCESS_DENYLIST`, `crates/liva-cua/src/security.rs#SECURITY_ELEVATION_DENYLIST`, `crates/liva-cua/src/security.rs#ADMIN_TOOLS_DENYLIST`, `crates/liva-cua/src/security.rs#PASSWORD_VAULT_DENYLIST`, `crates/liva-cua/src/security.rs#PROTECTED_SHELL_CLASSES`, `crates/liva-cua/src/security.rs#SecurityGovernor::evaluate_protected_denylist`).
- **UIPI**: đọc integrity level của tiến trình LIVA và của tiến trình đích từ token; thao tác vào cửa sổ có mức cao hơn bị từ chối vì Windows sẽ âm thầm bỏ `SendInput`/`PostMessage` (`crates/liva-cua/src/input/uipi.rs#check_uipi_restriction`, `crates/liva-cua/src/input/uipi.rs#IntegrityLevel::from_rid`).
- **Guard trạng thái** trong `guards.rs`: cửa sổ thu nhỏ (`IsIconic` hoặc toạ độ -32000), HWND không thuộc PID được uỷ quyền, phần tử nằm ngoài vùng nhìn cần cuộn (`crates/liva-cua/src/guards.rs#MinimizedWindowGuard::validate`, `crates/liva-cua/src/guards.rs#ExactPidWindowTargetGuard::validate`, `crates/liva-cua/src/guards.rs#OffscreenScrollRecovery::compute_scroll_delta`).

### 3.4. Nhận thức giao diện (`perception/`) và chỉ dẫn Show-Me-How (`uia_finder.rs`, `overlay.rs`)

Ba đường đọc giao diện:

- Windows (`perception/`): duyệt control con bằng `EnumChildWindows` (`crates/liva-cua/src/perception/win32.rs:1-10`) để đánh số Set-of-Mark.
- Windows UI Automation chỉ-đọc (`crates/liva-cua/src/uia_finder.rs#find_uia_elements_in_window`, K39): duyệt cây ControlView có giới hạn chiều sâu/node/thời gian, bỏ qua trường mật khẩu fail-closed để tìm toạ độ `CuaRect` của nút trong cửa sổ đang mở.
- Lớp phủ Show-Me-How (`crates/liva-cua/src/overlay.rs#ShowMeOverlayController::show`, K63): tạo cửa sổ Win32 trong suốt luôn-ở-trên, **click xuyên qua** (`WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`, `LWA_COLORKEY`, `WM_NCHITTEST -> HTTRANSPARENT`, `WM_MOUSEACTIVATE -> MA_NOACTIVATE`, `SW_SHOWNOACTIVATE`) khoanh đúng biên ngoài phần tử, tự tắt sau `duration_ms` (mặc định `5000` ms, kẹp `[200, 30000]`) hoặc tắt ngay khi gọi `cua:show_me` với `{"dismiss": true}` hay khi `CuaEngine::trigger_emergency_halt` / `CuaEngine::shutdown` chạy. Đường `cua:show_me` kiểm `CuaEngine::validate_show_me_target` (chặn cửa sổ LIVA, denylist bảo vệ, cửa sổ thu nhỏ/ẩn), tuyệt đối không gửi đầu vào chuột/phím và không đổi focus.
- Đọc văn bản cửa sổ theo yêu cầu (`liva-native-core/src/commands/cua.rs#read_window_text_with_provider`, `liva-native-core/src/visual_memory/uia_win.rs#walk_window_uia_text`, K91): chỉ chạy khi có lời gọi IPC `cua:read_window_text` trực tiếp; kiểm kill-switch và hàng rào lớp 1 (`liva-native-core/src/visual_memory/policy.rs#PrivacyPolicy::check_window_allowed`) **trước** khi chạm COM/UIA, bỏ ô mật khẩu/ngoài màn hình/nhãn nhạy cảm trước khi đọc `TextPattern`/`ValuePattern`, kiểm TOCTOU đổi PID/tiêu đề sau duyệt, và đi qua đủ 4 lớp `liva-native-core/src/visual_memory/policy.rs#PrivacyPolicy::evaluate_and_sanitize_with_stats` (trả `persisted: false`, `0` dòng DB, log chỉ ghi `text_chars`/`filtered_items`/`redacted_items`/`truncated`).
- Android: phân tích XML của `uiautomator dump` (`crates/liva-cua/src/adb/parser.rs#parse_uiautomator_xml`).

Cây được đánh số Set-of-Mark để mô hình chọn phần tử theo chỉ số (`crates/liva-cua/src/perception/indexer.rs#SoMIndexer::index_tree`). Khi cây không có phần tử tương tác nào, `crates/liva-cua/src/perception/engine.rs#PerceptionEngine::perceive` chụp vùng cửa sổ qua `ScreenCapturerTrait` làm phương án dự phòng. Crate không có OCR và không gọi mô hình thị giác.

### 3.5. Hồ sơ thực thi Flash/Pro

`ExecutionProfile` có hai mức: `Flash` (quan sát rồi hành động theo chỉ số SoM) và `Pro` (kiểm chứng trước/sau thao tác bằng so sánh cây UI và vùng ảnh, dò bất thường như hộp thoại bất ngờ, và tự hồi phục; mọi bước hồi phục của bộ tự hồi phục đều qua `SecurityGovernor`, kiểm tra công tắc ngắt khẩn cấp và ghi đúng `PermissionMode` hiện hành) (`crates/liva-cua/src/execution/profile.rs#ExecutionProfile`, `crates/liva-cua/src/execution/orchestrator.rs#CuaExecutionOrchestrator::execute_plan`). Gọi qua `cua:run_profile` và công cụ MCP `cua_run_profile`; lõi luôn truyền `visual_verifier = None` (`liva-native-core/src/commands/cua.rs:455-460`). **[MỘT PHẦN]**: chưa có bộ kiểm chứng hình ảnh nào được nối vào lõi.

### 3.6. Sổ kiểm toán (`audit.rs`)

Mỗi thao tác (kể cả bị chặn) thành một `CuaAuditEvent` (`crates/liva-cua/src/audit.rs#CuaAuditEvent`). `CuaAuditRecorder` đẩy sự kiện vào ring buffer 256 ô trong RAM, rồi một worker gom lô ghi xuống bảng SQLite `cua_audit_ledger` qua `DbActorHandle` và ghi thêm file JSONL xoay theo ngày (`crates/liva-cua/src/audit.rs#CuaAuditRecorder::new`, `crates/liva-cua/src/audit.rs#CuaAuditStore::init_tables`, `crates/liva-cua/src/audit.rs#run_audit_persistence_worker`, `crates/liva-cua/src/audit.rs#StreamingJsonlLogger::write_batch`). Bảng chỉ có `INSERT OR IGNORE`, không có lệnh `UPDATE`/`DELETE` (`crates/liva-cua/src/audit.rs#CuaAuditStore::insert_batch`). Truy vấn qua `cua:query_audit_logs` (`liva-native-core/src/commands/cua.rs#query_audit_logs`). **[OK]** phía lõi; **[THIẾU]** phía giao diện (xem mục 5).

### 3.7. Driver Android qua ADB

`AdbCuaDriver` cài `CuaDriverTrait` trên `adb shell` (chạm, vuốt, nhập chữ, phím — tách xuống dòng/tab thành `keyevent` 66/61, từ chối ký tự điều khiển không hợp lệ, escape ký tự đặc biệt shell và kiểm định dạng tên package Android trước khi gọi `monkey -p`) và có bộ test riêng (`crates/liva-cua/src/adb/driver.rs#AdbCuaDriver::new`, `crates/liva-cua/src/lib.rs#CuaEngine::new_with_adb`). **[MỘT PHẦN]**: lõi chỉ dùng phần liệt kê thiết bị (`adb devices -l` trong `liva-native-core/src/commands/cua.rs#list_devices`, phân tích bằng `crates/liva-cua/src/adb/mod.rs#parse_adb_devices`); không có call-site nào trong `liva-native-core/src` tạo `CuaEngine` với driver ADB.

## 4. Kiểm thử

- Cargo.toml tắt `autotests` và khai báo 5 target test: `cua_harness`, `perception_tests`, `som_perception_challenge`, `execution_profile_tests`, `adb_driver_tests` (`crates/liva-cua/Cargo.toml:38-56`).
- `tests/harness.rs` gom 25 module test (toạ độ/DPI, guard trạng thái, dừng khẩn cấp, chính sách bảo mật, UIPI, sổ kiểm toán, router, perception, profile, ADB…); file ghi cách chạy `cargo test -j 2 -p liva-cua -- --test-threads 2`.
- Module `live_win32` gọi API hệ thống thật (số đo màn hình ảo, DPI, integrity level), nên chỉ có ý nghĩa khi chạy trên Windows; phần lớn các module còn lại dùng `MockCuaDriver`.

## 5. Hạn chế đã biết

- **Test của crate: bước CI đã thêm, chưa chạy lần nào.** Job `native-core-and-tauri` (Windows) có bước "Run CUA Tests" chạy `cargo test -p liva-cua -j 2 -- --test-threads 2`, đặt sau test của lõi (`.github/workflows/test.yml:220-221`). Bước này chưa từng chạy trên CI; nghiệm thu N20 (a) là một lần chạy xanh trên PR thật.
- **Clippy `-D warnings` ngoài Windows — đã sửa trong code, chưa xác minh bằng lần chạy CI.** Ngày 28/11/2026 `cargo clippy --all-targets -- -D warnings` trong `liva-native-core/` trên macOS báo 20 lỗi, đều đến từ import/biến trong `crates/liva-cua` chỉ được dùng ở nhánh `#[cfg(windows)]`. Commit `976ee526` đặt `#[cfg(windows)]` lên các import và mục đó (kể cả `AGENT_INTEGRITY` trong `crates/liva-cua/src/input/uipi.rs`) và đã vào `liva-body` qua merge nhánh fix-ci-red (`ac84ac27`). Thân các commit N13c, N18, N19 và N22a ghi cổng `rust/clippy=ok` (kết quả của người điều phối, không phải phép đo của đợt cập nhật tài liệu này); job `rust-check` trên CI vẫn chưa có lần chạy xanh trên một PR thật (xem N1 trong [lộ trình](../04-ke-hoach/01-lo-trinh.md)). Trên Windows chưa đo lại.
- **Giao diện chưa hiển thị sổ kiểm toán CUA.** **[THIẾU]** Cửa sổ dashboard được cấp quyền `cua:query_audit_logs` (`liva-native-core/src/authorization/mod.rs#DASHBOARD_COMMANDS`) nhưng `liva-ui/src` không có chỗ nào gọi lệnh `cua:*`.
- **Allowlist mặc định lẫn tên tiến trình dùng cho test — đã khắc phục ở N20b (`74b4c6e5`).** `crates/liva-cua/src/types.rs#CuaConfig::default` nay chỉ còn 5 tên: `notepad.exe`, `calc.exe`, `calculatorapp.exe`, `msedge.exe`, `chrome.exe`; mười tên giả (`test.exe`, `test2.exe`, `app.exe`, `app2.exe`, `bank.exe`, `low.exe`, `med.exe`, `high.exe`, `sys.exe`, `storm.exe`) đã bỏ, và test `crates/liva-cua/src/types.rs#default_allowlist_khong_co_ten_tien_trinh_test` khoá cả danh sách lẫn việc vắng mười tên đó. Các test cần tên giả tự dựng cấu hình qua `crates/liva-cua/tests/harness.rs#test_config` (cộng mười tên giả vào bản sao của mặc định; commit sửa 11 file). Lõi vẫn dùng nguyên mặc định qua `..Default::default()`. Phần (a) của N20, chạy `cargo test -p liva-cua` trong CI, đã có bước nhưng chưa được nghiệm thu (mục đầu của danh sách này).
- **Ngoài Windows** nhiều phương thức của `Win32CuaDriver` là no-op trả `Ok(())` (`crates/liva-cua/src/lib.rs#Win32CuaDriver::restore_window`), nên kết quả "thành công" trên macOS/Linux không chứng minh thao tác đã xảy ra.
- `System1ActionRouter` (định tuyến kèm `PreCheckPipeline` và leo thang lỗi) chỉ được dùng trong crate và test của nó; lõi gọi thẳng `CuaEngine`.

## Liên quan

- [01-liva-native-core.md](01-liva-native-core.md) — lõi tạo và định tuyến lệnh `cua:*`
- [07-liva-desktop-src-tauri.md](07-liva-desktop-src-tauri.md) — quyền IPC theo từng cửa sổ Tauri
- [02-liva-storage.md](02-liva-storage.md) — `DbActorHandle` dùng để ghi sổ kiểm toán
- [../03-phat-trien-van-hanh/01-cau-hinh-va-bien-moi-truong.md](../03-phat-trien-van-hanh/01-cau-hinh-va-bien-moi-truong.md) — biến `LIVA_CUA_*`
- [../03-phat-trien-van-hanh/04-kiem-thu-va-ci.md](../03-phat-trien-van-hanh/04-kiem-thu-va-ci.md) — các job CI
