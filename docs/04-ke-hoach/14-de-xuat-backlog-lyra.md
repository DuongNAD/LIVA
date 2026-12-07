---
title: "Đề xuất backlog Lyra (06/12/2026): Mốc 4–6 và ánh xạ N37–N81"
updated: 2026-12-06
commit: 9310d97b
status: living
covers:
  - data/models-manifest.json
  - liva-desktop/src-tauri/Cargo.toml
---

# Đề xuất backlog Lyra (06/12/2026)

Tài liệu này lưu đầy đủ nguồn gốc, bằng chứng kiểm trên mã và bảng ánh xạ của đợt rà soát backlog ngày 06/12/2026 (`QD-BACKLOG-1206`, `QD-BACKLOG-OWNER`, và bổ sung `QD-EVAL-1206` lúc 22:55 ICT).

- **Trạng thái duyệt:** chủ dự án đã duyệt ngày 06/12/2026 (`QD-BACKLOG-OWNER`, `QD-EVAL-1206`):
  1. thêm Mốc 4–6 vào [lộ trình](./01-lo-trinh.md) (giữ nguyên danh sách việc Mốc 1–3);
  2. nới quy tắc hạn mức (§1 bước 5 lộ trình) cho đề xuất về an ninh, giấy phép hoặc sửa chỗ giao diện/tài liệu nói sai — lần đầu áp cho `R3-4` (`BL-21`), `R6-8` (`BL-38`), `R6-10` (`BL-39`), `R6-9` (`BL-41`), cùng `BL-61` (`N81`); và duyệt trực tiếp `BL-60` (`N80`, bộ đánh giá thật cho Lyra).
- **Quy tắc một nguồn sự thật:** bảng §3 của [lộ trình](./01-lo-trinh.md) vẫn là nơi duy nhất giữ các việc đang mở (§5.1 "Đừng mở backlog thứ hai"). Tài liệu này là **đề xuất nguồn** và giữ nguyên mã `BL-01..BL-61` để đối chiếu. `covers` được đặt hẹp có chủ ý (chỉ hai file cấu hình manifest/đóng gói ít đổi) vì trạng thái sống của từng hạng mục được theo dõi trong lộ trình.
- **Đối chiếu trên mã:** mọi bằng chứng dưới đây đã được kiểm lại trực tiếp trên `origin/main` tại `9310d97b` và chuẩn hoá sang neo `đường/dẫn#ký_hiệu` (hoặc đường dẫn đầy đủ cho tệp không có chỉ mục ký hiệu). Danh sách các điểm đã đính chính đường dẫn/dòng so với bản thảo gốc ghi ở [mục 1.1](#11-đính-chính-bằng-chứng-khi-kiểm-trên-main-9310d97b).

---

## 1. Nguồn rà soát

Ba lần rà ngày 06/12/2026 trên `origin/main` `9310d97b`. Đường dẫn trong tài liệu này tính từ gốc repo.

- **A. Tài liệu:** đọc các tài liệu nghiên cứu `02`–`13` và [tổng quan kiến trúc](../01-kien-truc/01-tong-quan-va-tam-nhin.md), đối chiếu với [lộ trình](./01-lo-trinh.md), để tìm đề xuất chưa thành hàng.
- **B. Mã và trải nghiệm:** tìm tính năng dở dang, lệnh IPC mà giao diện không gọi, mock, lỗi lần chạy đầu, và những thiếu hụt người dùng gặp ngay khi sử dụng.
- **C. Dự án ngoài:** AIRI, Open-LLM-VTuber, Amica, OVOS, Home Assistant Voice, Pipecat/LiveKit, Kyutai, Copilot/ChatGPT/Replika/Character.AI. Cỡ `S/M/L` là ước lượng, chưa đo.

**Đã bỏ sau khi kiểm trực tiếp trên mã (`9310d97b`):**
- **"Bong bóng ý nghĩ" (lần rà C):** giao diện đã hiện phần `<think>` qua `<CoTAccordion v-if="msg.thinking">` (`liva-ui/src/App.vue:209`, `liva-ui/src/WidgetApp.vue:1473`) và nhận sự kiện `ai_thinking_start` (`liva-ui/src/composables/useWidgetTransport.ts#useWidgetTransport`, `liva-ui/src/WidgetApp.vue:558`).
- **"Gọi `WindowsProcessGuard`" (tách riêng):** `liva-native-core/src/llm/sidecar.rs#WindowsProcessGuard::assign_process` chưa có call-site nào và hiện chưa có tiến trình phụ nào được spawn; việc này gộp vào `BL-46`.

### 1.1 Đính chính bằng chứng khi kiểm trên `main` (`9310d97b`)

1. **Đường dẫn đầy đủ cho các view dashboard:** `OnboardingForm.vue` (`BL-14`), `TitleBar.vue` (`BL-23`), `MemoryViewer.vue` (`BL-13`), `UserProfile.vue` (`BL-15`), `SettingsView.vue` (`BL-15`, `BL-18`), `AISettings.vue` (`BL-15`, `BL-34`), `ApiManagementView.vue` (`BL-16`), `VisionView.vue` (`BL-20`), `VoiceManagementView.vue` (`BL-20`, `BL-21`), `TaskManager.vue` (`BL-30`) đều nằm dưới `liva-ui/src/components/dashboard/`; `CupOnboardingWizard.vue` (`BL-20`) nằm dưới `liva-ui/src/components/dashboard/cup/`.
2. **`BL-24` (`WidgetApp.vue`):** biểu thức `messages.slice(-15)` nằm ở `liva-ui/src/WidgetApp.vue:1463` (trên dòng thẻ `<div>` ở `:1464`); đã neo trực tiếp vào `liva-ui/src/WidgetApp.vue#messages` và `:1463`.
3. **`BL-22` (`01-tong-quan-va-tam-nhin.md`):** đã xác nhận dòng 55 bị lỗi thời so với `liva-native-core/src/cup/win_net.rs#resolve_cup_bind_addr`, `liva-native-core/src/cup/win_net.rs#ManagedFirewallGuard::new` và `liva-native-core/src/cup/win_net.rs#WinSleepInhibitor::new` (PR #72 `d3ed19e5`) và đã sửa ngay trong cùng PR tài liệu này.
4. **`BL-29` (đếm lại trên `9310d97b`):** xác nhận đúng `18/38` tệp `.vue` trong `liva-ui/src/` chưa gọi `useI18n`, và `46` thuộc tính `aria-*` trên `155` thẻ `<button>`.

---

## 2. Ba mốc mới

Mốc 1–3 giữ nguyên danh sách việc, nên tỉ lệ hoàn thành đã báo ở các lần đếm trước vẫn so được trực tiếp.

| Mốc | Mục tiêu | Hạn |
|---|---|---|
| 4. Cốc bản đầu | Cốc dùng được cả ngày trong nhà, không chỉ là cái mic nối dây về PC | 28/02/2027 (hạn bản đầu của dự án cốc) |
| 5. Beta công khai | Người lạ cài được, dùng được, tin được: không có nút chết, không báo thành công giả, có lối thoát | chưa đặt |
| 6. Bạn đồng hành khác biệt | Những năng lực mà các dự án companion mã nguồn mở đã đọc không có | chưa đặt |

"Mốc" ở đây khác "Giai đoạn" của kế hoạch cốc (Giai đoạn 6 = macOS).

---

## 3. Mốc 4. Cốc bản đầu

Cột "Cần": **PI** = cần bộ Pi (về ngày 10/12); **#41** = phải sửa `liva-native-core/src/lib.rs`, `liva-native-core/src/agent/graph/pipeline.rs` hoặc `liva-native-core/src/webrtc/pipeline.rs`, nên chờ PR #41 gộp; **QĐ** = chủ dự án quyết.

| ID | Việc | Bằng chứng hiện trạng (`9310d97b`) | Cỡ | Cần | Thẻ |
|---|---|---|---|---|---|
| BL-01 | Lõi gọi được tool của cốc qua MCP trên Body Link (`cup_set_led`, `cup_set_expression`, `cup_get_status`) | Nhánh `BodyLinkMessage::McpMessage(_)` trong `liva-native-core/src/cup/server.rs#run_authenticated_session` đang bỏ qua khung MCP. Mã đã viết ở PR #96 (`037f30dc` + `34726e15`), PR đang `CONFLICTING` | M | — | **M54** |
| BL-02 | Hẹn giờ, báo thức; đếm ngược trên màn tròn | Grep lõi chưa có tool hẹn giờ | S | #41 cho phần nói "hẹn giờ 5 phút" | K27 |
| BL-03 | Đọc thông báo ra loa cốc (sổ báo cáo N22, tóm tắt buổi sáng N28) | `liva-native-core/src/cup/audio.rs#VoiceRouteController::new` và đường phát chỉ đẩy `SpeakerOut` trong lượt hội thoại | S–M | — | K28 |
| BL-04 | Từ đánh thức "Lyra ơi" chạy ngay trên Pi, để cốc không phải truyền âm thanh liên tục về PC | `liva-native-core/src/wake.rs#DEFAULT_PROBE_MODEL` (`wake_liva_en_v3.onnx`) và `liva-native-core/src/wake_model.rs` chạy trên PC; trong `data/models-manifest.json` model có `url: null` nên bản cài lùi về dò qua STT (`liva-native-core/src/wake.rs#WakeGate::from_config`) | M | PI để đo | K29 (lập kế hoạch) |
| BL-05 | Công tắc cắt mic và LED "đang nghe" | Chân mute của bo XVF3800: chưa xác minh | S | PI, phần cứng | K30 (đọc tài liệu bo) |
| BL-06 | Chỉnh trễ AEC khoảng 150 ms cho cốc không có `hardware_aec` | `docs/04-ke-hoach/10-body-link-spec.md:22`; chú thích đầu file `liva-native-core/src/cup/audio.rs:17` | S | PI | sau 10/12 |
| BL-07 | Khung `PRESENCE` kích lời chào chủ động | `docs/04-ke-hoach/10-body-link-spec.md:568` ghi để U29 làm sau; hàng U29 hiện chưa nhắc | S | U29 | ghi vào hàng U29 |
| BL-08 | Mặt trên màn cốc nhìn về phía người xem (camera) | Chưa có trên `main` | M | PI | sau 10/12 |
| BL-09 | Lệnh cơ bản chạy ngay trên cốc khi PC tắt (giờ, âm lượng, hẹn giờ) | Speech-to-Phrase không có tiếng Việt; ASR nhỏ trên Pi chưa xác minh | L | PI, BL-04 | sau BL-04 |

---

## 4. Mốc 5. Beta công khai

Thứ tự trong mốc theo §1 bước 2 của [lộ trình](./01-lo-trinh.md): thứ hỏng khi người dùng chạy thật, rồi thứ nói sai, rồi năng lực mới.

### 4a. Lỗi, và chỗ giao diện nói sai (cỡ S, làm ngay)

| ID | Việc | Bằng chứng (`9310d97b`) | Thẻ |
|---|---|---|---|
| BL-10 | Nút dừng không dừng được câu trả lời gõ chữ | `liva-ui/src/WidgetApp.vue#interruptLIVA` chỉ gọi `voice.interrupt()`/`transportInterrupt`; không file nào trong `liva-ui/src` gọi `llm:cancel` | K31 |
| BL-11 | Không có nút dừng khẩn cho điều khiển máy tính | `cua:emergency_stop` không có giao diện nào gọi, trong khi agent có `cua_inspect_ui` và `cua_emergency_halt` trong `liva-native-core/src/llm/tool_calling.rs#NATIVE_AUTOEXEC` | K31 |
| BL-12 | Nút chết "Memory Knot", "Shadow Digest" trên widget | `liva-ui/src/WidgetApp.vue:1417` và `liva-ui/src/WidgetApp.vue:1436` không có `@click` | K31 |
| BL-13 | Tab Memory L0 vẽ thẻ trống, ghi "SYSTEM" | Lõi trả `userMsg`/`aiReply` (`liva-native-core/src/commands/memory.rs#handle`); giao diện đọc `msg.role`/`msg.content` trên `liva-ui/src/components/dashboard/MemoryViewer.vue#filteredL0` (`:349-363`) | K32 |
| BL-14 | Máy Windows tiếng Anh bỏ qua onboarding, hồ sơ trống | Đổi ngôn ngữ, kể cả lúc tự dò locale (`liva-ui/src/components/dashboard/OnboardingForm.vue#normalizeLocale`, `watch` `:44-50`), gọi `saveUserProfile` với tên rỗng khiến `liva-ui/src/DashboardApp.vue#needsOnboarding` thành `false` | K32 |
| BL-15 | Lưu cài đặt hỏng vẫn báo "Đã lưu" | `liva-ui/src/components/dashboard/UserProfile.vue#saveProfile`, `liva-ui/src/components/dashboard/SettingsView.vue#saveSettings` ("Simulate network delay") và `liva-ui/src/components/dashboard/AISettings.vue#saveConfig` báo thành công trước khi lõi trả lời; lỗi IPC chỉ ghi log trong `liva-ui/src/composables/useGateway.ts#sendMsg` | K32 |
| BL-16 | Trang "Tích hợp & Bảo mật" lưu token mà lõi không bao giờ đọc | `liva-desktop/src-tauri/src/lib.rs#read_vault_key` chỉ được gọi trong `vault_secret_present`; lõi đọc Telegram từ env (`liva-native-core/src/boot.rs#spawn_background_services`); chưa có chỗ đọc SMTP/IMAP/Tavily/Zalo; `liva-ui/src/components/dashboard/ApiManagementView.vue#SECRET_KEYS` (trước K34 ở dòng 419 còn nhắc `liva-gateway` đã gỡ) | K34 (ghi rõ ô nào chưa chạy); nối thật: QĐ |
| BL-17 | Chọn provider "Cloud API" thì mất chat | `liva-native-core/src/paths.rs#configured_router_model_path` trả `None` khi provider khác `local`; lõi không có client chat cloud | K34 (tắt lựa chọn, ghi "chưa hỗ trợ"); làm thật: QĐ |
| BL-18 | Cài đặt bản tin Focus/Interests lưu được nhưng không bao giờ gửi | `liva-ui/src/components/dashboard/SettingsView.vue#saveSettings` lưu cấu hình `digest*`, lõi không đọc | K34 |
| BL-19 | Lỗi thô "⚠️ No model loaded", không chỉ đường đi tải model | `liva-ui/src/composables/useWidgetTransport.ts#errorText` và `liva-ui/src/composables/useWidgetTransport.ts#useWidgetTransport`. Giữ nguyên chuỗi lõi `liva-native-core/src/llm/engine.rs#ERR_NO_MODEL` vì `scripts/e2e-gateway-ci.mjs:234` kiểm đúng chuỗi đó | K35 |
| BL-20 | Hướng dẫn kiểu lập trình viên trong bản cài | `liva-ui/src/components/dashboard/VisionView.vue#errorText` (`cargo build --release`), `liva-ui/src/components/dashboard/VoiceManagementView.vue:452` (`npm run doctor`), `liva-ui/src/components/dashboard/cup/CupOnboardingWizard.vue:240` (đặt env), `liva-native-core/src/preflight.rs#muc_vision` và `liva-native-core/src/preflight.rs#thu_thap` | K35 |
| BL-21 | Giao diện còn hiện số RTF lỗi thời "~1,75" (`R3-4`, miễn hạn mức theo `QD-BACKLOG-OWNER`) | `liva-ui/src/components/dashboard/VoiceManagementView.vue:432`, `data/models-manifest.json:91` | K35 |
| BL-22 | Tài liệu nói sai: `docs/01-kien-truc/01-tong-quan-va-tam-nhin.md:55` ghi tường lửa Q8 chưa làm, nhưng `liva-native-core/src/cup/win_net.rs#ManagedFirewallGuard::new` đã có | Đã sửa ngay trong PR 1 của D63 | D63 (đã sửa) |
| BL-61 | Mã nói sai (thêm 22:55 ICT, `QD-EVAL-1206`): module `eval/` trông như bộ đánh giá Lyra nhưng không đo lõi thật. Bộ "470 ca + 35 canary" chấm `DeterministicToolRouter`, mà runtime không dùng bộ định tuyến này; các ca sinh theo khuôn. `liva_eval` ghi "Local GGUF models" nhưng chỉ có provider giả và provider cloud; ví dụ `--suite benchmarks/core.json` trỏ vào thư mục không tồn tại | `liva-native-core/src/eval/vietnamese_suite.rs#DeterministicToolRouter::new` (`:918`, `:1440`), `liva-native-core/src/eval/runner.rs#EvaluationProvider` (chỉ có `MockProvider` `:153` và `CloudApiProvider` `:200`), `liva-native-core/src/bin/liva_eval.rs:1-20`. Ngoài `src/eval/` chỉ `liva-native-core/tests/liva_eval_tests.rs` gọi tới | K45 |

### 4b. Ứng dụng chạy nền

| ID | Việc | Bằng chứng (`9310d97b`) | Cỡ | Cần | Thẻ |
|---|---|---|---|---|---|
| BL-23 | **Tray và nút Thoát.** Cách thoát duy nhất hiện nay là Task Manager | Tauri không bật `tray-icon` (`liva-desktop/src-tauri/Cargo.toml:42`); `liva-ui/src/platform/TauriAdapter.ts#TauriAdapter` có `quitApp` nhưng không có lời gọi sản phẩm; đóng Dashboard thực ra là ẩn (`liva-ui/src/components/dashboard/TitleBar.vue#close`); widget đặt `skipTaskbar` (`liva-desktop/src-tauri/tauri.conf.json:25`) | S | — | K33 |
| BL-24 | Lịch sử hội thoại bền: hiện widget giữ trong RAM, chỉ hiện 15 tin, khởi động lại là mất | `liva-ui/src/WidgetApp.vue#messages` và `liva-ui/src/WidgetApp.vue:1463` (`messages.slice(-15)`) | M | — | — |
| BL-25 | Xoá một cuộc hội thoại (`memory:delete_conversation` có ở lõi, chưa có giao diện); xuất dữ liệu cá nhân (chưa có) | `liva-native-core/src/commands/memory.rs#handle` và `liva-native-core/src/db/deletion.rs#delete_conversation` (0 chỗ gọi trong `liva-ui/src/`) | S/M | — | — |
| BL-26 | Khởi động cùng Windows (tuỳ chọn, mặc định tắt); phím tắt toàn cục; thông báo hệ thống | Không có plugin autostart, global-shortcut, notification trong `liva-desktop/src-tauri/Cargo.toml:42`; `Ctrl+Shift+S` chỉ chạy khi widget có focus (`liva-ui/src/WidgetApp.vue#handleKeydown`) | S mỗi việc | — | — |
| BL-27 | Tự cập nhật (Tauri updater) | Không có updater trong `liva-desktop/src-tauri/Cargo.toml:42` hay `liva-desktop/src-tauri/tauri.conf.json:25` | M | QĐ (khoá ký bản cập nhật) | — |
| BL-28 | Cài đặt còn thiếu: chọn mic, độ nhạy wake, tốc độ và âm lượng TTS. Đổi ngôn ngữ giao diện không đổi STT/TTS | `liva-native-core/src/commands/voice.rs#set_language` (`voice:set_language`) chưa có giao diện nào gọi | M | — | — |
| BL-29 | i18n cho 18 tệp `.vue` chưa dùng; trợ năng (chưa chỉnh được cỡ chữ; 46 thuộc tính `aria-*` cho 155 nút `<button>`) | Kiểm trên `liva-ui/src/` tại `9310d97b`: `18/38` tệp `.vue` chưa gọi `useI18n`, `46` `aria-*` / `155` `<button>` | M | — | — |
| BL-30 | Nhắc việc theo hạn cho Task | `liva-ui/src/components/dashboard/TaskManager.vue#TaskRow` và `liva-native-core/src/commands/task.rs#handle` chưa có trường hạn hay cơ chế nhắc | M | BL-02 | — |

### 4c. Lần chạy đầu

| ID | Việc | Bằng chứng (`9310d97b`) | Cỡ | Cần | Thẻ |
|---|---|---|---|---|---|
| BL-31 | **Bản cài không có avatar.** Bản cài từ CI hiện "⚠ Model load failed" | `liva-ui/src/WidgetApp.vue#DEFAULT_WIDGET_MODEL` trỏ tới `models/vrm/Liva.vrm`; `.gitignore` dòng 210 loại `*.vrm`; `data/models-manifest.json` không có VRM | S | QĐ: đóng một nhân vật vào bộ cài, hay thêm vào manifest để tải | — |
| BL-32 | **Màn tải model chỉ tải profile `minimal` và không mở lại được.** Bản cài thiếu Parakeet tiếng Việt (engine STT mặc định của mã), vision, wake, VieNeu, giọng tiếng Anh | `liva-ui/public/setup.js#veTrangThai` và `liva-ui/public/setup.js#tai` không gửi `profile`; `liva-native-core/src/commands/setup.rs#doc_profile` mặc định `minimal`; `liva-desktop/src-tauri/src/lib.rs#open_setup` không có giao diện nào gọi; STT mặc định trong `liva-native-core/src/stt/mod.rs#SttManager::new` | M | — | K36 |
| BL-33 | Màn tải: kiểm chỗ trống trên ổ, nút huỷ, tốc độ và thời gian còn lại | `liva-ui/public/setup.js#tai` và `liva-native-core/src/setup/mod.rs#fetch_missing` chưa có kiểm chỗ trống, huỷ tải hay ETA | S | — | K36 (nếu còn sức) |
| BL-34 | Vision không dùng được với cấu hình mặc định | `liva-native-core/src/commands/config.rs#mac_dinh_ai` không có `mmprojModel`; `liva-ui/src/components/dashboard/AISettings.vue#saveConfig` không có ô đặt | S–M | — | sau K36 |
| BL-35 | Hộp thoại khoá mã hoá bảo người dùng đặt biến môi trường `LIVA_ENCRYPTION_KEY`; người dùng thường dễ làm mất khoá | `liva-native-core/src/lib.rs#escrow_message`; xem `liva-native-core/src/keystore.rs#load_or_create_device_key` trước khi thiết kế | M | #41, QĐ thiết kế | — |
| BL-36 | Bản phát hành chỉ chạy CPU (preflight ghi vision khoảng 80 giây mỗi lượt) | `.github/workflows/release.yml:80` chạy `npx tauri build` không có `--features` | M | — | đang ở C58 (kế hoạch job CUDA, chờ chủ dự án) |

### 4d. An ninh, giấy phép, phát hành

| ID | Việc | Bằng chứng (`9310d97b`) | Cần | Thẻ |
|---|---|---|---|---|
| BL-38 | Đường tải model trong ứng dụng đối chiếu hash với manifest **nhúng**, không chỉ manifest trên đĩa (`R6-8`, miễn hạn mức theo `QD-BACKLOG-OWNER`) | `liva-native-core/src/setup/mod.rs#fetch_missing` đọc manifest trên đĩa; `liva-native-core/src/artifact_trust.rs#EMBEDDED_MANIFEST` chỉ kiểm LLM và model wake | PR an ninh (2 verdict) | K41 |
| BL-39 | Dọn vết `vec0.dll`; thêm thông báo bên thứ ba (`R6-10`, miễn hạn mức theo `QD-BACKLOG-OWNER`) | `scripts/stage-cuda-redist.mjs:20`, `scripts/check-installer-config.mjs#kiemTra` (`:242`) | — | K42 |
| BL-40 | Giọng `en_US-lessac-medium` chỉ được dùng cho nghiên cứu mà manifest vẫn tải | `data/models-manifest.json:261` | QĐ (giấy phép) | — |
| BL-41 | Trang thông báo quyền riêng tư theo Luật 91/2025 (`R6-9`, miễn hạn mức theo `QD-BACKLOG-OWNER`) | `docs/04-ke-hoach/09-nghien-cuu-phat-hanh-beta-windows.md:240` | chủ dự án duyệt câu chữ trước khi merge | K43 |
| BL-42 | Mở rộng checklist U2: VC++ cũ hơn bản đóng kèm, thư mục làm việc khác, tài khoản Windows có dấu, preflight (`R7-3`; tài liệu `11` tự đề cử) | Hàng U2 trong [lộ trình](./01-lo-trinh.md) chưa nhắc | — | ghi vào hàng U2 |
| BL-43 | Ký mã bộ cài (`R6-4`); GitHub Release kèm `SHA256SUMS` (`R6-6`); quy trình báo nhầm diệt virus (`R6-7`) | Chứng thư 150–300 USD/năm | QĐ (tiền, phát hành công khai) | — |
| BL-44 | Bảng `action_audit_ledger` có chỗ ghi thật khi tool chạy | `liva-native-core/src/cognitive/redaction.rs#RedactedAuditLedger::record_action` chưa có call-site ngoài test | #41 | — |
| BL-45 | `db_error_hint` thôi khuyên chạy `npm ci` (G0.6 đã đóng) | `liva-native-core/src/lib.rs#db_error_hint` | #41 | — |
| BL-46 | Mã chết làm người đọc tưởng có năng lực: feature `experimental` (`evolution/`, `passive/`, `agent/dispatcher.rs`; liên quan U15), feature `messenger`, `liva-native-core/src/llm/sidecar.rs#WindowsProcessGuard::assign_process` (`757` dòng, 0 call-site), `liva-native-core/src/agent/session_actor.rs#SessionActor::execute_turn_logic` (`796` dòng, trả chuỗi giả `"Xin chào, tôi là LIVA."` ở `:569`) | `liva-desktop/src-tauri/Cargo.toml:42` không bật `experimental` hay `messenger` | K38 lập bản đồ; xoá: QĐ | K38 |
| BL-47 | Ngân sách thời gian cho mỗi lần sinh (Telegram, OpenAI); trần token cho đường thị giác (`TK E`) | `docs/04-ke-hoach/02-de-xuat-harness-va-prompt.md:241`, `docs/04-ke-hoach/02-de-xuat-harness-va-prompt.md:248` | — | — |
| BL-48 | `VisualGovernor` báo nên gỡ nhưng không gỡ gì. Giá trị thấp: thị giác dùng chung model LLM, chỉ có projector để gỡ | `liva-native-core/src/governor.rs#VisualGovernor::should_unload_vlm` chỉ được đọc ở `liva-native-core/src/commands/vision.rs#handle` (`:23`) | — | — |

### 4e. Đo chất lượng câu trả lời (thêm 22:55 ICT, `QD-EVAL-1206`)

Lyra chỉ "tin được" khi đo được: đổi model, đổi prompt hay bật định tuyến lát prompt có làm câu trả lời tốt lên hay tệ đi. Hiện chưa có bộ nào làm việc đó.

| ID | Việc | Bằng chứng (`1dd8240f`) | Cỡ | Cần | Thẻ |
|---|---|---|---|---|---|
| BL-60 | **Bộ đánh giá thật cho Lyra.** 30–50 việc kiểu nói tiếng Việt, chạy qua binary thật bằng stdin. Chấm bằng code: độ dài, đáp án, từ chối khi không biết, không nhại lại prompt. Mỗi việc chạy k lần, báo `pass@1`, `pass^k`, token và thời gian. Lần chạy đầu chỉ lấy mốc gốc, chưa đặt ngưỡng | Không công cụ nào hiện có chấm câu trả lời của model thật: `liva-native-core/src/bin/model_compare.rs:20` ghi "Bộ này **không chấm điểm**"; `scripts/llm-turn-bench.mjs` chỉ đo token và KV; `scripts/e2e-gateway-ci.mjs` chỉ kiểm có câu trả lời thật hay không; `liva-native-core/src/eval/` không chạy model cục bộ (`BL-61`). Bộ việc này dùng lại được cho `R4-6` và cho bộ câu có nhãn ở [đề xuất harness](./02-de-xuat-harness-va-prompt.md) §2.4 | M | máy có model | K44 |

---

## 5. Mốc 6. Bạn đồng hành khác biệt

Ba việc đầu là ba khác biệt lớn nhất theo lần rà C.

| ID | Việc | Ai đã có | Cỡ | Cần | Thẻ |
|---|---|---|---|---|---|
| BL-50 | **"Chỉ cho tôi cách làm":** khoanh nút trên màn hình bằng toạ độ UIAutomation, avatar chỉ tay, không bấm hộ | Copilot Vision Highlights (chạy cloud; bài công bố chỉ nói tới Mỹ) | M | — | K39 (spike UIA) |
| BL-51 | **Lọc tiếng đệm ("dạ", "ừ", "vâng") khi Lyra đang nói; nói tiếp sau một lần ngắt lời giả.** Bản offline, mở rộng N24 | LiveKit (gắn với cloud; bộ dò lượt của họ không có tiếng Việt) | M | #41 cho phần mã | K40 (bộ mẫu + thiết kế) |
| BL-52 | **Cốc tự đứng được:** gộp `BL-02`, `BL-04`, `BL-05`, `BL-09` | HA Voice PE có phần cứng nhưng không có nhân vật hay bộ nhớ | L | PI | xem mục 3 |
| BL-53 | Ký ức có nhãn nguồn gốc ("bạn bảo nhớ" khác "Lyra tự rút ra"); xoá thì xoá cả bộ ba L3 lẫn embedding | ChatGPT, Replika | S–M | — | — |
| BL-54 | Đọc chữ của app đang mở qua UIA khi được hỏi (khác U20, vốn thu thập thụ động) | ChatGPT Work with Apps | M | — | sau BL-50 |
| BL-55 | Điều khiển nhà thật qua MCP Server của Home Assistant, thay vỏ `smart_home_control` (hiện chỉ có enum `liva-native-core/src/integrations/smart_home.rs#SmartHomeDevice` và `liva-native-core/src/integrations/smart_home.rs#SmartHomeAction`) | Home Assistant | S | QĐ (cần máy chạy HA trong nhà, token) | — |
| BL-56 | Tệp idle prompt người dùng sửa được; trạng thái "ngủ" hiện trên avatar và LED cốc | Open-LLM-VTuber, Amica | M | U29 | ghi vào hàng U29 |
| BL-57 | Chạm hoặc kéo avatar thì avatar phản ứng | Open-LLM-VTuber | S–M | QĐ: phải sửa `VRMEngine.vue`, file chủ dự án đang giữ | — |
| BL-58 | Nhận ra ai đang nói: ký ức tách theo người, chỉ chủ mới gọi được tool | Picovoice (SDK thương mại) | M–L | nghiên cứu | — |
| BL-59 | Mẫu câu tiếng Việt cho lệnh quen, chạy trước LLM ("mấy giờ rồi", "to tiếng lên") | Home Assistant | M | QĐ: trùng hướng "tầng 0" của U12, mà U12 đóng là giữ tắt tool-calling | — |

---

## 6. Đã có mã nhưng chưa ghi sổ

Đã tự kiểm từng commit là tổ tiên trực tiếp của `origin/main` (`9310d97b`) và ghi vào §4.4 của [lộ trình](./01-lo-trinh.md) trong cùng PR 1 của D63:

- **`R2-3`** (`d9bd48ad`): `liva-native-core/src/llm/engine.rs#llm_thread_batch_count`, `#llm_thread_batch_count_from`, `.env.example` (`LIVA_LLM_THREADS_BATCH`, mặc định giữ bằng số luồng sinh).
- **`R4-4`** (`3eaa616e`): `liva-native-core/src/llm/engine.rs#reuse_prefix_with` — `reuse_kv_prefix` an toàn với bộ nhớ model lai không cắt giữa chừng được (kiểu Qwen3.5).
- **`R5-3`** (`cf9c5299`): `liva-native-core/src/webrtc/turn_taking.rs#turn_extend_enabled`, `#TURN_EXTEND_MAX_MS`, `liva-native-core/src/webrtc/session.rs#TurnAudioBuffer::set_turn_extension`, `#TurnAudioBuffer::note_turn_incomplete` và bộ test `liva-native-core/tests/turn_extension_tests.rs` (tắt mặc định `LIVA_TURN_EXTEND_ENABLED`; nghiệm thu trên giọng thật chờ `R5-4`).
- **`R5-5`** (`11da2489`): dọn `ActiveTurnGate` mồ côi và ghi chú lệch về lượt nói ở `liva-native-core/src/webrtc/turn_taking.rs`, `session.rs`, `turn_shadow.rs`, `vad.rs`, `voice_coordinator.rs`, `pipeline.rs`.
- **`R6-5`** (`64caa8c0` + `d39257ec`): log cục bộ xoay vòng `liva-native-core/src/logging.rs#RotatingLog::new`, `#log_info_json`, lệnh `diagnostics:log_info` (`liva-native-core/src/commands/diagnostics.rs#handle`), và kiểm tra không ghi lời người dùng / câu trả lời ở mức `info` (`liva-native-core/tests/log_privacy_tests.rs#log_info_khong_chua_loi_nguoi_dung_trong_luot_chat_va_bao_cao`).

`R6-3` (phát hành tách CPU / CUDA) đã được chốt bằng `QD-C36`.

---

## 7. Ánh xạ `BL` → hàng lộ trình (`N37`–`N81`)

Theo `QD-BACKLOG-OWNER` và `QD-EVAL-1206`, `45` dòng `BL` được ánh xạ vào `N37`–`N81` (Mốc 4: `8`, Mốc 5: `32`, Mốc 6: `5`; hai hàng `N80`, `N81` thuộc Mốc 5 thêm lúc 22:55 ICT và đánh số nối tiếp sau `N79`), đưa lên [lộ trình](./01-lo-trinh.md) ở PR 2 của D63.

| Hàng | BL | Việc | Mốc | Thẻ |
|---|---|---|---|---|
| N37 | BL-01 | Lõi gọi tool của cốc qua MCP trên Body Link | Mốc 4 | M54 |
| N38 | BL-02 | Hẹn giờ, báo thức, đếm ngược trên màn tròn | Mốc 4 | K27 |
| N39 | BL-03 | Đọc thông báo ra loa cốc | Mốc 4 | K28 |
| N40 | BL-04 | Từ đánh thức chạy trên Pi | Mốc 4 | K29 (đo) |
| N41 | BL-05 | Công tắc cắt mic và LED đang nghe | Mốc 4 | K30 (đọc) |
| N42 | BL-06 | Chỉnh trễ AEC cho cốc | Mốc 4 | sau 10/12 |
| N43 | BL-08 | Mặt trên màn cốc nhìn người xem | Mốc 4 | sau 10/12 |
| N44 | BL-09 | Lệnh cơ bản trên cốc khi PC tắt | Mốc 4 | sau N40 |
| N45 | BL-10 | Nút dừng dừng được câu trả lời gõ chữ | Mốc 5 | K31 |
| N46 | BL-11 | Nút dừng khẩn cho điều khiển máy tính | Mốc 5 | K31 |
| N47 | BL-12 | Bỏ hai nút chết trên widget | Mốc 5 | K31 |
| N48 | BL-13 | Tab Memory L0 hiển thị đúng | Mốc 5 | K32 |
| N49 | BL-14 | Onboarding không bị bỏ qua trên locale EN | Mốc 5 | K32 |
| N50 | BL-15 | Lưu cài đặt không báo thành công giả | Mốc 5 | K32 |
| N51 | BL-16 | Trang Tích hợp ghi rõ ô chưa hoạt động | Mốc 5 | K34 |
| N52 | BL-17 | Provider Cloud không làm mất chat | Mốc 5 | K34 |
| N53 | BL-18 | Cài đặt bản tin không hứa điều chưa có | Mốc 5 | K34 |
| N54 | BL-19 | Lỗi chưa có model chỉ đường đi tải | Mốc 5 | K35 |
| N55 | BL-20 | Bỏ hướng dẫn kiểu lập trình viên | Mốc 5 | K35 |
| N56 | BL-21 | Bỏ số RTF lỗi thời (`R3-4`) | Mốc 5 | K35 |
| N57 | BL-23 | Tray và nút Thoát | Mốc 5 | K33 |
| N58 | BL-24 | Lịch sử hội thoại bền | Mốc 5 | — |
| N59 | BL-25 | Xoá một hội thoại; xuất dữ liệu cá nhân | Mốc 5 | — |
| N60 | BL-26 | Khởi động cùng Windows, phím tắt toàn cục, thông báo hệ thống | Mốc 5 | — |
| N61 | BL-28 | Cài đặt mic, độ nhạy wake, tốc độ/âm lượng TTS; ngôn ngữ STT/TTS theo giao diện | Mốc 5 | — |
| N62 | BL-29 | i18n đủ các màn; trợ năng | Mốc 5 | — |
| N63 | BL-30 | Nhắc việc theo hạn cho Task | Mốc 5 | sau N38 |
| N64 | BL-32 | Màn tải chọn được profile, mở lại được | Mốc 5 | K36 |
| N65 | BL-33 | Màn tải: chỗ trống ổ, nút huỷ, tốc độ | Mốc 5 | K36 |
| N66 | BL-34 | Vision dùng được với cấu hình mặc định | Mốc 5 | sau N64 |
| N67 | BL-36 | Bản phát hành có GPU | Mốc 5 | C58 (chờ chủ dự án) |
| N68 | BL-38 | Tải model đối chiếu hash với manifest nhúng (`R6-8`) | Mốc 5 | K41 |
| N69 | BL-39 | Dọn vết `vec0.dll`; thông báo bên thứ ba (`R6-10`) | Mốc 5 | K42 |
| N70 | BL-41 | Trang thông báo quyền riêng tư (`R6-9`) | Mốc 5 | K43 |
| N71 | BL-44 | `action_audit_ledger` có chỗ ghi | Mốc 5 | sau #41 |
| N72 | BL-45 | `db_error_hint` thôi khuyên `npm ci` | Mốc 5 | sau #41 |
| N73 | BL-47 | Ngân sách thời gian mỗi lần sinh (`TK E`) | Mốc 5 | — |
| N74 | BL-48 | `VisualGovernor` gỡ projector khi rảnh | Mốc 5 | — |
| N75 | BL-50 | Chỉ cho tôi cách làm | Mốc 6 | K39 (spike) |
| N76 | BL-51 | Lọc tiếng đệm, nói tiếp sau ngắt lời giả | Mốc 6 | K40 (đo) |
| N77 | BL-53 | Ký ức có nhãn nguồn gốc, xoá tận gốc | Mốc 6 | — |
| N78 | BL-54 | Đọc chữ app đang mở khi được hỏi | Mốc 6 | sau N75 |
| N79 | BL-58 | Nhận ra người nói (nghiên cứu) | Mốc 6 | — |
| N80 | BL-60 | Bộ đánh giá thật cho Lyra | Mốc 5 | K44 |
| N81 | BL-61 | Module `eval/` ghi đúng thứ nó đo | Mốc 5 | K45 |

**Không thành hàng mới:**
- **Ghi vào hàng có sẵn (PR 2 của D63):** `BL-07` và `BL-56` vào `U29`; `BL-42` (`R7-3`) vào `U2`.
- **Sửa ngay trong PR 1 của D63:** `BL-22` ([tổng quan kiến trúc](../01-kien-truc/01-tong-quan-va-tam-nhin.md)).
- **Là nhóm, không phải việc riêng:** `BL-52`.
- **Chờ chủ dự án quyết từng việc (nhãn `QĐ`, không mở hàng):**
  - `BL-16` và `BL-17` (phần nối thật);
  - `BL-27`: khoá ký bản cập nhật;
  - `BL-31`: avatar mặc định trong bộ cài / manifest;
  - `BL-35`: thiết kế lưu khoá mã hoá;
  - `BL-40`: giấy phép giọng `en_US-lessac-medium`;
  - `BL-43`: ký mã bộ cài, phát hành công khai;
  - `BL-46`: xoá mã chết (K38 chỉ lập bản đồ);
  - `BL-55`: Home Assistant;
  - `BL-57`: chạm vào avatar (`VRMEngine.vue`);
  - `BL-59`: mẫu câu tầng 0.

---

## 8. Nghiên cứu hiệu năng: giữ ở tài liệu nghiên cứu

Không đưa lên lộ trình trong đợt này (phần lớn cần máy cụ thể hoặc bộ dữ liệu chưa có):

- **Prefill CPU (`05`, `11`):** `R2-4`/`R7-7` ghim luồng lên lõi P (vướng `context` là `pub(crate)`), `R2-5` đo AVX-512 trên Zen 4/5, `R2-6` quét `n_ubatch`, `R2-7`/`R7-2` so KV F16 với Q8_0, `R7-4` xác nhận AVX-VNNI trong bản Windows.
- **Giọng nói (`06`, `11`):** `R3-3` VieNeu INT8 trên CPU có VNNI, `R3-6` nghe mù Piper với VieNeu (cần ít nhất 5 người nghe), `R3-7`/`R7-8` PhoWhisper và `viet-asr` (đọc LICENSE trước), `R7-5` Nemotron với đoạn nói dưới 1 s, `R7-6.2` thêm `"email"`, `"deadline"` vào bảng từ ngoại.
- **LLM (`07`):** `R4-3` router E2B cho máy ít RAM, `R4-5` expert gemma-4-12B, `R4-6` bộ câu tiếng Việt cho `model_compare`.
- **Lượt nói (`08`):** `R5-4` bộ đánh giá lượt nói (cần ghi âm người thật có đồng ý — `QĐ`; xong `R5-4` mới mở khoá `N35(4)`, `R5-3`, `R5-6`).
- **Harness (`02`):** định tuyến lát prompt theo lượt (Laya thêm 647 MB, `QĐ`), `KT8` phạt lặp/DRY, `V4(d)` nâng `n_ctx` sau khi đo, `TK C.3–4` (chỉ có ích nếu bật tool-calling, mà U12 đang giữ tắt).

---

## 9. Đã bị loại: đừng đề xuất lại

- **§5 của [lộ trình](./01-lo-trinh.md):** bỏ `liva-native-core/src/crypto.rs#DEFAULT_ENCRYPTION_KEY`, bật lại `passive/hook.rs`, thêm tool không đảo ngược được vào `liva-native-core/src/llm/tool_calling.rs#NATIVE_AUTOEXEC`, `/DELAYLOAD` cho cuBLAS, ghim `CUDAARCHS=120a-real`, nhịp "va chạm" của NEO, Motion Matching/PFNN, hạ frame rate avatar, DuckDB-WASM/pglite, Electron, TTS cloud, nhánh Live2D.
- **Hàng đã đóng theo hướng "không làm":** `U12` (giữ tắt tool-calling), `7.1 (đuôi)`, `N21` (Cua Driver, `cua-perception`), `N5` (gỡ `liva-voice`).
- **Nhân vật 3D mới:** 21 nhân vật là đủ (chốt 02/12/2026).
- **Đã xem và loại ở lần rà C:** Moshi (cần GPU 24 GB), Kyutai STT (chỉ có tiếng Anh và Pháp), Unmute (cần GPU 16 GB và Linux), bộ dò lượt của LiveKit (không có tiếng Việt), AIRI chơi game.
- **Vòng tay Lyra (`QD-VONG-TAY-TACH`):** tách thành dự án/repo private riêng, không vào lộ trình hay backlog BL của LIVA.
