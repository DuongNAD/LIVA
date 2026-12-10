---
title: "Hướng dẫn người dùng Cốc Lyra"
updated: 2026-12-10
commit: 9310d97b
status: living
covers:
  - liva-ui/src/cup/CupApp.vue
  - liva-ui/src/cup/CupInfoOverlay.vue
  - liva-ui/src/cup/cupAmoledGuard.ts
  - liva-ui/src/cup/cupBorderless.ts
  - liva-ui/src/cup/cupConnectionState.ts
  - liva-ui/src/cup/cupInfoPanel.ts
  - liva-ui/src/cup/cupMcpDelegate.ts
  - liva-ui/src/cup/cupRenderProfile.ts
  - liva-ui/src/cup/cupScreenDimmer.ts
  - liva-ui/src/cup/cupTalkButton.ts
  - liva-ui/src/composables/useAvatarRimState.ts
  - liva-ui/src/components/dashboard/CupView.vue
  - liva-ui/src/components/dashboard/ObservationConsentPanel.vue
  - liva-native-core/src/consent.rs
  - liva-native-core/src/commands/consent.rs
  - liva-native-core/src/commands/cup.rs
  - liva-native-core/src/cup/server.rs
  - liva-native-core/src/visual_memory/policy.rs
  - liva-native-core/src/visual_memory/store.rs
  - crates/liva-body-link/src/pairing.rs
  - crates/liva-cup-bridge/src/health.rs
  - crates/liva-cup-bridge/src/mute.rs
  - crates/liva-cup-bridge/src/protocol.rs
  - crates/liva-cup-bridge/src/store.rs
  - crates/liva-cup-bridge/src/wled.rs
  - deploy/cup/README.md
  - deploy/cup/RUNBOOK.md
---

# Hướng dẫn người dùng Cốc Lyra

Tài liệu này hướng dẫn người dùng cuối vận hành **Cốc Lyra** ("Lyra trong cốc") trên máy để bàn Raspberry Pi 5 kết nối với LIVA trên máy tính cá nhân qua mạng LAN nội bộ: từ ghép đôi bằng mã PIN 6 chữ số, đọc ý nghĩa màn hình và vòng đèn LED, cho tới cách tắt và xoá dữ liệu quan sát thụ động U20.

> Mọi mô tả dưới đây bám đúng mã nguồn hiện có trên nhánh chính (`main`) và ghi rõ những điểm đang được nối dây tiếp ở các bản cập nhật sau. Phần cài đặt phần cứng, flash thẻ nhớ và dựng dịch vụ trên Raspberry Pi 5 xem tại [deploy/cup/RUNBOOK.md](../../deploy/cup/RUNBOOK.md), hướng dẫn dựng sớm [deploy/cup/EARLY-BRINGUP.md](../../deploy/cup/EARLY-BRINGUP.md) và bản in 1 trang [deploy/cup/BRINGUP-CHECKLIST.md](../../deploy/cup/BRINGUP-CHECKLIST.md).

---

## 1. Tổng quan & phạm vi hiện trạng

Cốc Lyra gồm hai phần chạy cục bộ trong mạng LAN nội bộ, không đi qua đám mây:

- **Trên Cốc (Raspberry Pi 5):** dịch vụ cầu nối `liva-cup-bridge` lắng nghe cục bộ trên loopback (`127.0.0.1:9444`, xem `crates/liva-cup-bridge/src/main.rs`) phục vụ trang web `cup.html` (`liva-ui/src/cup/CupApp.vue`) chạy toàn màn hình dọc `1080×2400` trên Chromium kiosk, đồng thời giữ kênh TLS 1.3 Body Link tới máy tính chạy LIVA.
- **Trên máy tính cá nhân (LIVA Desktop):** lõi `liva-native-core` xử lý giọng nói, LLM, bộ nhớ, công cụ MCP và điều phối quyền riêng tư (`liva-ui/src/components/dashboard/ObservationConsentPanel.vue`).

Trạng thái tích hợp hiện có trên nhánh `main` (đối chiếu tại `9310d97b`):

- **Đã có sẵn `[OK]`:** máy chủ Body Link TLS 1.3 trên `liva-native-core` (`liva-native-core/src/cup/server.rs#CupServer::start`, mặc định tắt cho tới khi đặt `LIVA_CUP_ENABLE=1`), chốt tường lửa Windows chỉ nhận mạng `Private` & giữ máy không ngủ (`#72`), miền lệnh IPC `cup:*` chỉ cấp cho Dashboard (`liva-native-core/src/commands/cup.rs#handle`), màn hình ghép đôi, trình hướng dẫn thiết lập 5 bước (`#97`) & đồng bộ hiển thị trạng thái nút tắt mic Cốc (`0x22 MicStatus`, `#148`/`#172`) trong Dashboard (`liva-ui/src/components/dashboard/CupView.vue`), định tuyến âm thanh tự tắt mic máy tính khi Cốc đang nối (`liva-native-core/src/cup/server.rs#CupHandle::voice_route_controller`), dịch vụ cầu nối `liva-cup-bridge` kèm kiểm tra sức khoẻ chỉ-đọc `--health` (`crates/liva-cup-bridge/src/health.rs#run_health_check`), nút tắt mic vật lý `GPIO17`, kịch bản cập nhật từ xa `update.sh` (`#153`), gom log chẩn đoán `collect-logs.sh` (`#155`), chế độ thử không cần Pi `npm run cup:demo` (`#164`), giao diện màn hình Cốc (`liva-ui/src/cup/CupApp.vue`) kèm hồ sơ nhẹ `?profile=pi` (`liva-ui/src/cup/cupRenderProfile.ts#PI_AVATAR_RENDER_PROFILE`), lớp phủ đo `?fps=1` opt-in (`#179`) và bộ chống lưu ảnh AMOLED (`liva-ui/src/cup/cupAmoledGuard.ts#CupAmoledGuardController`), hộp thoại thông tin (`liva-ui/src/cup/CupInfoOverlay.vue`), cùng toàn bộ chuỗi quan sát thụ động U20 (thu thập chỉ-chữ UIA, bộ lọc 4 lớp, thống kê dung lượng `consent:stats`, thu hồi fail-closed kèm xoá byte `liva-native-core/src/commands/consent.rs#revoke_and_purge_at_with_runtime`).
- **Đang hoàn thiện tiếp `[MỘT PHẦN]`:** kiểm chứng trực tiếp trên phần cứng Raspberry Pi 5 thật (dự kiến sau khi nhận bộ Pi; hướng dẫn dựng sớm ở `deploy/cup/EARLY-BRINGUP.md`, `#181`).

---

## 2. Ghép đôi Cốc Lyra từ Dashboard & quản lý trạng thái ghép đôi

### 2.1 Chuẩn bị trước khi ghép đôi

1. Đặt máy tính chạy LIVA và Cốc Lyra cùng chung mạng Wi-Fi / LAN nội bộ (trên Windows đặt hồ sơ mạng là `Private`, xem [deploy/cup/README.md](../../deploy/cup/README.md)).
2. Đảm bảo dịch vụ `liva-cup-bridge.service` đang chạy trên Raspberry Pi 5 dưới tài khoản hệ thống `liva`, lưu trữ thông tin danh tính và kết nối tại thư mục riêng `/var/lib/liva-cup-bridge` (`0700`, xem `deploy/cup/README.md` và `crates/liva-cup-bridge/src/store.rs#BridgeStore::load_paired_server`).
3. Trên Cốc, token truy cập WebSocket cục bộ (`session.token`) được ghi với quyền `0600` (`crates/liva-cup-bridge/src/store.rs#write_session_token_file`) để trang `cup.html` kết nối tới `127.0.0.1:9444/ws` (`crates/liva-cup-bridge/src/protocol.rs#WS_PATH`).

### 2.2 Cơ chế mã PIN 6 chữ số (SPAKE2) và quy trình ghép đôi

LIVA ghép đôi Cốc theo giao thức trao đổi khoá SPAKE2 hai vòng, ràng buộc dấu vân tay chứng chỉ TLS của cả hai phía (`crates/liva-body-link/src/pairing.rs`):

1. **Mở cửa sổ ghép đôi trên máy tính LIVA:** Bật máy chủ Body Link (`LIVA_CUP_ENABLE=1`, cấu hình `LIVA_CUP_BIND` và `LIVA_CUP_ADVERTISE_HOST` theo [deploy/cup/RUNBOOK.md](../../deploy/cup/RUNBOOK.md) mục 5.1), vào **Dashboard → Cốc Lyra** (`liva-ui/src/components/dashboard/CupView.vue`) và bấm mở ghép đôi (`cup:pair_start` gọi `liva-native-core/src/cup/server.rs#CupHandle::pair_start`). LIVA tạo ngẫu nhiên mã PIN 6 chữ số dạng `XXX-XXX` (kèm mã QR) có hiệu lực ngắn trong `120 giây` (`crates/liva-body-link/src/pairing.rs#PairingWindow::open`). Mỗi mã chỉ cho phép thử **đúng một lần**; dù nhập sai một lần mã cũng bị khoá ngay (`crates/liva-body-link/src/pairing.rs#PairingWindow::claim_attempt`) và bạn phải tạo mã mới trên LIVA để chống dò mã.
2. **Nhập mã từ phía Cốc:** Cốc nhận dạng cả chuỗi `XXX-XXX` lẫn `XXXXXX` (`crates/liva-body-link/src/pairing.rs#normalize_pairing_code`) và gửi thông điệp ghép đôi (`PairSubmit` trong `crates/liva-cup-bridge/src/protocol.rs:77-90`). Mã PIN không bao giờ được truyền thô qua mạng — hai bên chỉ trao đổi bản tin SPAKE2 (`crates/liva-body-link/src/pairing.rs#ClientPairingSession::start` và `crates/liva-body-link/src/pairing.rs#ServerPairingSession::respond`).
3. **Lưu chứng thư & khôi phục tự động:** Khi xác nhận khớp, LIVA Desktop lưu thông tin thiết bị tin cậy vào `<data_dir>/cup_trust.enc`, còn Cốc lưu địa chỉ máy chủ LIVA, dấu vân tay chứng chỉ TLS đã ghim (`server_fp`) và `device_token` vào `paired_server.json` trong `/var/lib/liva-cup-bridge` (`crates/liva-cup-bridge/src/store.rs#BridgeStore::save_paired_server`). Những lần bật máy sau, Cốc tự kết nối lại bằng thông tin đã ghim mà không cần nhập lại mã PIN; trong lúc Cốc đang nối, LIVA Desktop tự tắt micro cục bộ để chuyển sang nghe qua Cốc (`liva-native-core/src/cup/server.rs#CupHandle::voice_route_controller`).

> **Tham chiếu giao thức:** Đặc tả đầy đủ khung Body Link v1 và ghép đôi SPAKE2 xem tại [10-body-link-spec.md](../04-ke-hoach/10-body-link-spec.md).

### 2.3 Kiểm tra trạng thái ghép đôi trên màn hình Cốc

Bạn có thể xem nhanh địa chỉ IP máy chủ LIVA, địa chỉ Cốc, dấu vân tay TLS rút gọn, phiên bản ứng dụng và trạng thái **`Đã ghép đôi` / `Chưa ghép đôi`** ngay trên trang thông tin nhỏ (`liva-ui/src/cup/CupInfoOverlay.vue` và `liva-ui/src/cup/cupInfoPanel.ts#buildCupInfoSnapshot`):

- **Trên màn cảm ứng:** vuốt từ mép trên cùng (`96 px` đầu màn hình) xuống tối thiểu `64 px`, hoặc **chạm 3 lần liên tiếp trong `900 ms`** vào thanh trạng thái trên cùng (`liva-ui/src/cup/cupInfoPanel.ts#CupInfoGestureDetector`). Vuốt ngược lên để đóng. Ở chế độ không viền (mục 3.7), thanh trạng thái bị ẩn khi đã nối và đã ghép đôi, nên lúc đó chỉ còn cách vuốt từ mép trên hoặc dùng bàn phím.
- **Khi gắn bàn phím:** nhấn phím `I` hoặc `F1` để bật/tắt; nhấn `Esc` để đóng (`liva-ui/src/cup/cupInfoPanel.ts#resolveInfoShortcutAction`).
- Trang thông tin tự động lọc bỏ mọi token phiên và tuyệt đối không hiển thị mã PIN ghép đôi (`liva-ui/src/cup/cupInfoPanel.ts#buildCupInfoSnapshot`).

### 2.4 Huỷ ghép đôi hoặc xoá cấu hình đã lưu trên Cốc

- **Từ Dashboard máy tính LIVA:** Vào **Dashboard → Cốc Lyra** (`liva-ui/src/components/dashboard/CupView.vue`) để gỡ từng thiết bị đã ghép hoặc gỡ toàn bộ (`cup:unpair` gọi `liva-native-core/src/cup/server.rs#CupHandle::unpair_async`), đồng thời ngắt ngay phiên Body Link đang hoạt động của thiết bị đó.
- **Từ phía Cốc:** Lệnh điều khiển cục bộ `unpair` (`crates/liva-cup-bridge/src/protocol.rs:77-90`) gọi `crates/liva-cup-bridge/src/store.rs#BridgeStore::delete_paired_server` để xoá `paired_server.json`.
- Khi cần xoá sạch toàn bộ trạng thái ghép đôi trực tiếp trên Raspberry Pi 5 (chuyển máy khác hoặc reset Cốc), chạy script gỡ có cờ `--purge-state` như hướng dẫn ở [deploy/cup/README.md](../../deploy/cup/README.md):
  ```bash
  sudo ./deploy/cup/uninstall.sh --purge-state
  ```

---

## 3. Ý nghĩa màn hình Cốc, thao tác chạm và đèn LED

### 3.1 Thanh trạng thái kết nối & chế độ ngủ của nhân vật

Hàm `liva-ui/src/cup/cupConnectionState.ts#deriveCupUiState` tổng hợp trạng thái WebSocket cầu nối cục bộ và kết nối Body Link thành 4 nhãn hiển thị trên thanh trạng thái của `liva-ui/src/cup/CupApp.vue`:

| Trạng thái (`connectionState`) | Nhãn kết nối trên màn hình | Nhãn ghép đôi | Hành vi trên màn hình Cốc |
|---|---|---|---|
| `connecting` | `Đang nối…` | Theo cấu hình đã lưu | Đang thiết lập phiên với cầu nối hoặc máy chủ LIVA, nhân vật ở trạng thái tỉnh. |
| `unpaired` | `Chưa ghép đôi` / `Đang ghép đôi…` | `Chưa ghép đôi` | Cốc chưa lưu máy chủ LIVA hoặc đang chờ hoàn tất SPAKE2. |
| `connected` | `Đã nối LIVA` | `Đã ghép đôi` | Hoạt động bình thường: truyền mic/loa, biểu cảm VRM, viền sáng và MCP. |
| `reconnecting` | `Đang nối lại…` (kèm `Lần thử #N`) hoặc `Mất kết nối LIVA` | `Đã ghép đôi` | **Bật chế độ ngủ (`isSleeping = true`):** hiện lớp phủ `Z z z — Lyra đang nghỉ — chờ nối lại với LIVA`, xả hàng đợi loa đang phát, đưa nhân vật về biểu cảm `relaxed`, và tự tỉnh (`neutral`) ngay khi nối lại (`liva-ui/src/cup/CupApp.vue`). |

### 3.2 Nút nói, phím Space & đèn báo "Đang nghe"

Điều khiển micro trên trang Cốc do `liva-ui/src/cup/cupTalkButton.ts#CupTalkButtonController` đảm nhiệm với ngưỡng giữ `650 ms` (`liva-ui/src/cup/cupTalkButton.ts#HOLD_TO_MUTE_MS`), dùng chung cho nút cảm ứng đáy màn hình lẫn phím `Space`:

| Thao tác của bạn | Trạng thái `micMode` | Nhãn trên nút | Gợi ý hiển thị |
|---|---|---|---|
| Trạng thái mặc định | `idle` | `Bấm để nói` | `Bấm nói · Giữ tắt mic (Space)` |
| **Bấm nhanh (`< 650 ms`)** từ `idle` hoặc `muted` | `talking` | `Đang nói…` | `Bấm dừng · Giữ tắt mic (Space)` |
| **Bấm nhanh (`< 650 ms`)** khi đang `talking` | `idle` | `Bấm để nói` | Trở về chế độ chờ wake word |
| **Nhấn giữ (`≥ 650 ms`)** | `muted` ↔ `idle` | `Mic đang tắt` | Khoá thu âm chủ động; giữ lại `≥ 650 ms` hoặc bấm nhanh để mở lại |

**Đèn báo "Đang nghe" trên màn hình (`liva-ui/src/cup/cupInfoPanel.ts#deriveCupListeningIndicator`):**

- Đèn chấm xanh + nhãn **`Đang nghe`** chỉ sáng khi **không ngủ** (`!isSleeping`) và **không tắt mic** (`micMode !== 'muted'`) trong hai trường hợp:
  1. Bạn vừa mở mic bằng nút nói (`micMode === 'talking'`): chú thích `Mic đang mở` (hoặc `Mic đang mở · chờ nối LIVA` nếu chưa kết nối xong).
  2. Máy chủ LIVA báo trạng thái `listening` khi đang kết nối (`Đã nối LIVA`): chú thích `Lyra đang lắng nghe`.

### 3.2b Nút tắt mic vật lý trên đế cốc (`GPIO17`)

Ngoài thao tác giữ nút trên màn hình, đế Cốc Lyra có **nút nhấn vật lý PBS-11B** nối vào chân `GPIO17` (pin 11) ↔ `GND` (pin 9) của Raspberry Pi 5 (`crates/liva-cup-bridge/src/mute.rs#DEFAULT_MUTE_DEBOUNCE_MS` = `40 ms`, bật bằng cờ `--mute-button-gpio 17`):

- **Ý nghĩa thao tác:** Bấm một lần để **tắt mic hoàn toàn ở tầng cầu nối** (`crates/liva-cup-bridge/src/mute.rs#should_block_relay_frame` chặn 100% khung `MIC_IN` trước khi ra kết nối TLS tới máy tính LIVA, không phụ thuộc trình duyệt); bấm lại một lần nữa để mở mic trở lại.
- **Giữ trạng thái qua lần khởi động lại:** Trạng thái tắt mic được lưu vào `/var/lib/liva-cup-bridge/mic_mute_state.json` với quyền `0600` (`crates/liva-cup-bridge/src/store.rs#BridgeStore::save_mic_muted`). Nếu đọc GPIO gặp lỗi phần cứng, cầu nối giữ nguyên trạng thái tắt mic hiện hành và không bao giờ tự bật mic.
- **Dấu hiệu nhận biết khi mic đang tắt:**
  - **Trên màn hình Cốc (`liva-ui/src/cup/CupApp.vue`):** Hiện biểu ngữ đỏ nổi bật **`Mic đang tắt`** (*"Đã khoá bằng nút trên đế"*), đồng thời tắt đèn báo xanh *"Đang nghe"*. Ở chế độ không viền (mục 3.7) biểu ngữ này bỏ hộp nền, chỉ còn chấm đỏ và chữ đỏ.
  - **Trên vòng đèn LED WLED (nếu đã cấu hình `--wled-url`):** Vòng LED tự chuyển sang trạng thái riêng **`muted` — màu đỏ đậm sáng tĩnh** (`RGB [220, 20, 40]`, hiệu ứng tĩnh `fx = 0`, độ sáng kẹp tối đa `96` theo trần ABL `500 mA`, xem `crates/liva-cup-bridge/src/wled.rs#build_mic_muted_wled_payload`). Khi bấm mở lại mic, vòng LED tự trở về trạng thái `idle` (xanh nhạt nhịp thở).
  - **Qua công cụ MCP `cup_get_status`:** Trả thêm trường `"mic_muted": true/false`.

### 3.3 Viền sáng trên nhân vật 3D & 6 biểu cảm khuôn mặt

- **Viền sáng 3D (Rim Glow, `liva-ui/src/composables/useAvatarRimState.ts#deriveAvatarRimState`):** ưu tiên theo thứ tự `speak > think > listen > idle`, ánh xạ vào các kênh biểu cảm tuỳ chỉnh `rimSpeak`, `rimThink`, `rimListen` (`liva-ui/src/composables/useAvatarRimState.ts#RIM_STATE_TO_EXPRESSION`) với thời gian chuyển mượt mặc định `200 ms` (`0.2 s`, `liva-ui/src/composables/useAvatarRimState.ts#DEFAULT_RIM_TRANSITION_S`).
- **6 biểu cảm khuôn mặt chuẩn (`liva-ui/src/cup/cupMcpDelegate.ts#CUP_MCP_EXPRESSION_ALLOWLIST`):** `neutral`, `happy`, `angry`, `sad`, `relaxed`, `surprised`. Khi kích hoạt qua MCP, cường độ trong khoảng `0.0–1.0` (mặc định `0.8`) và thời gian giữ `500–15 000 ms` (mặc định `4 000 ms`, `liva-ui/src/cup/cupMcpDelegate.ts#CUP_EXPRESSION_DEFAULT_HOLD_MS`, `liva-ui/src/cup/cupMcpDelegate.ts#CUP_EXPRESSION_MIN_HOLD_MS`, `liva-ui/src/cup/cupMcpDelegate.ts#CUP_EXPRESSION_MAX_HOLD_MS`).

### 3.4 Tự động làm tối màn hình khi vắng mặt

Bộ điều khiển độ sáng (`liva-ui/src/cup/cupScreenDimmer.ts#CupScreenDimmerController`) dựa theo tín hiệu hiện diện `PRESENCE` (`liva-ui/src/cup/cupPresence.ts`):

| Thời gian vắng mặt liên tục (`away`) | Mức sáng (`DIM_LEVEL_BRIGHTNESS`) | Hiển thị trên màn hình |
|---|---|---|
| Có người (`present`) hoặc chưa bật theo dõi (`unknown`) | `bright` (`100%`) | Sáng đầy đủ |
| Sau **`30 giây`** (`DEFAULT_AWAY_DIM_START_MS`) | `dimming` (`48%`) | Bắt đầu tối nhẹ để dịu mắt |
| Sau **`60 giây`** (`DEFAULT_AWAY_DEEP_DIM_MS`) | `dimmed` (`18%`) | Tối sâu kèm dòng nhắc *"Vắng người · chạm màn hình hoặc tiến lại gần để sáng lại"* |

Chỉ cần chạm màn hình, bấm phím, bật nghe hoặc Lyra đang trả lời (`speaking`), màn hình lập tức trở về mức sáng `bright` (`100%`) (`liva-ui/src/cup/cupScreenDimmer.ts#DEFAULT_AWAY_DIM_START_MS`, `liva-ui/src/cup/cupScreenDimmer.ts#DEFAULT_AWAY_DEEP_DIM_MS`, `liva-ui/src/cup/cupScreenDimmer.ts#DIM_LEVEL_BRIGHTNESS`).

- **Chống lưu ảnh AMOLED (`liva-ui/src/cup/cupAmoledGuard.ts#CupAmoledGuardController`):** Để chống lưu ảnh (burn-in) trên màn hình AMOLED DFR1262, trang Cốc tự dịch toàn khung theo vòng tròn nhỏ bán kính `3 px` (kẹp trần `4 px`) mỗi `3 phút`, làm mờ thanh trạng thái/nút tĩnh sau `5 phút` không tương tác (sáng lại ngay khi chạm hoặc đổi trạng thái), và giữ nền đen thật `#000000` ở hồ sơ `?profile=pi`.
- **Hồ sơ hiển thị nhẹ cho Raspberry Pi 5 (`liva-ui/src/cup/cupRenderProfile.ts#PI_AVATAR_RENDER_PROFILE`):** Script `kiosk-autostart.sh` mặc định mở `cup.html?profile=pi` với trần tỉ lệ điểm ảnh `0,75`, trần `30 FPS`, tắt WebGL MSAA, bóng tiếp xúc dưới chân, quét hộp bao click-through và `backdrop-filter: blur` nhằm giữ nhiệt độ/FPS ổn định trên Pi 5 mà không làm đổi cấu hình desktop (`liva-ui/src/cup/cupRenderProfile.ts#DEFAULT_AVATAR_RENDER_PROFILE`).

### 3.5 Vòng đèn LED phần cứng (WLED trên ESP32)

Vòng LED chân đế giao tiếp qua hợp đồng `cup_set_led` của MCP server `"cup"` (`liva-ui/src/cup/cupMcpDelegate.ts#buildCupMcpToolManifest` và `crates/liva-cup-bridge/src/wled.rs#build_wled_state_payload`):

- **8 preset trạng thái chuẩn (`crates/liva-cup-bridge/src/wled.rs#WLED_ALLOWED_PRESETS`, `crates/liva-cup-bridge/src/wled.rs#apply_preset`):** hỗ trợ thêm ghi đè bật/tắt `on`, màu `color` `[R, G, B]` (`0..=255`), độ sáng `brightness` (`0..=255`, tự kẹp trần `DEFAULT_WLED_MAX_BRIGHTNESS = 128`) và hiệu ứng `effect` (`0..=186`). Payload thực tế gửi tới `POST /json/state` ở trần độ sáng mặc định `128`:

| Preset (`preset`) | Bật (`on`) | Độ sáng gửi đi (`bri`, trần `128`) | Màu `[R, G, B]` | Hiệu ứng WLED (`fx`) |
|---|---|---|---|---|
| `idle` | `true` | `64` | `[110, 180, 255]` | `2` (Breathe) |
| `listening` | `true` | `120` | `[40, 220, 180]` | `0` (Solid) |
| `thinking` | `true` | `100` | `[160, 110, 255]` | `11` (Scan) |
| `speaking` | `true` | `128` | `[60, 200, 255]` | `2` (Breathe) |
| `sleep` | `true` | `20` | `[60, 75, 130]` | `0` (Solid) |
| `alert` | `true` | `128` *(gốc `160`, kẹp trần `128`)* | `[255, 70, 20]` | `0` (Solid) |
| `muted` | `true` | `96` | `[220, 20, 40]` | `0` (Solid — đỏ đậm tĩnh khi mic đang tắt) |
| `off` | `false` | `0` | — *(không gửi `seg`)* | — *(không gửi `seg`)* |

- **Giới hạn bảo vệ nguồn & mạng:**
  - Trên ESP32 / WLED cần bật bộ giới hạn dòng tự động (ABL) **`500 mA`** khi cấp nguồn qua USB Raspberry Pi 5; dịch vụ cầu nối kẹp trần độ sáng `≤ 128` (`crates/liva-cup-bridge/src/wled.rs#DEFAULT_WLED_MAX_BRIGHTNESS`, `deploy/cup/RUNBOOK.md` mục 6).
  - Lớp chống SSRF (`crates/liva-cup-bridge/src/wled.rs#ValidatedWledEndpoint::parse_and_validate`, `crates/liva-cup-bridge/src/wled.rs#is_allowed_wled_ip`) chỉ cho phép gọi hai đường dẫn `/json/state` và `/json/info` (`crates/liva-cup-bridge/src/wled.rs#WLED_ALLOWED_PATHS`, `liva-ui/src/cup/cupMcpDelegate.ts#CUP_MCP_WLED_ALLOWED_PATHS`) qua `http://` tới IPv4 nội bộ RFC1918, IPv6 ULA (`fc00::/7`) hoặc tên mDNS `*.local` (mặc định `http://wled-lyra.local` ở `crates/liva-cup-bridge/src/wled.rs:78-84`); trong bản chạy thật (`SEC-CUP-01`, PR `#169`), mọi địa chỉ sau phân giải DNS đều được kiểm lại để **tuyệt đối chặn loopback (`127.0.0.0/8`, `::1`, `localhost`)**, link-local (`169.254.0.0/16`, `fe80::/10`), `0.0.0.0`, IP công cộng, IPv4-mapped IPv6 và chặn mọi HTTP redirect `3xx` (loopback chỉ mở trong kiểm thử qua `WledConfig::for_loopback_test`, và `*.local` không bao giờ được phân giải về loopback).
- **Trạng thái trên `main`:** `liva-cup-bridge` đã tích hợp sẵn máy chủ MCP JSON-RPC 2.0 và client WLED (`crates/liva-cup-bridge/src/wled.rs`, `crates/liva-cup-bridge/src/mcp.rs`) với các cờ `--wled-url`, `--wled-max-brightness`, `--wled-timeout-ms` (`crates/liva-cup-bridge/src/main.rs#Cli`); xem cấu hình drop-in systemd trong [deploy/cup/RUNBOOK.md](../../deploy/cup/RUNBOOK.md) mục 6. Bảng trên được khoá tự động với mã qua test `crates/liva-cup-bridge/tests/led_state_consistency.rs`.

### 3.6 Biểu ngữ riêng tư camera

- Trên bản v1 hiện hành, công cụ chụp ảnh `cup_take_photo` **bị tắt cứng mặc định** (`liva-ui/src/cup/cupMcpDelegate.ts#DEFAULT_CAMERA_TOOL_ENABLED` = `false`), không xuất hiện trong danh sách tool và trả mã từ chối `TOOL_DISABLED_IN_V1` (`liva-ui/src/cup/cupMcpDelegate.ts#buildCupMcpToolManifest`).
- Khi mở ở giai đoạn sau, mọi lượt chụp đều kiểm tra nắp che vật lý (`shutterClosed`), bắt buộc hiện biểu ngữ cảnh báo riêng tư trước tối thiểu **`500 ms`** (`liva-ui/src/cup/cupMcpDelegate.ts#CUP_CAMERA_PRE_CAPTURE_NOTICE_MS`), giữ thời gian nghỉ tối thiểu **`10 giây`** giữa hai lần chụp (`liva-ui/src/cup/cupMcpDelegate.ts#CUP_CAMERA_COOLDOWN_MS`), và giới hạn ảnh JPEG tối đa **`180 KiB`** (`liva-ui/src/cup/cupMcpDelegate.ts#CUP_PHOTO_MAX_RAW_BYTES`).


### 3.7 Chế độ không viền trên cốc thật

Trong cốc, màn AMOLED nằm sau ống acrylic dán phim khói. Điểm ảnh đen tắt hẳn nên người xem chỉ thấy Lyra đứng trong cốc. Thứ gì sáng chạy dọc mép màn hay đóng thành hộp chữ nhật đều làm lộ hình tấm màn. Vì vậy ở hồ sơ `?profile=pi`, trang Cốc mặc định chạy chế độ **không viền** (`liva-ui/src/cup/cupBorderless.ts#resolveCupUiMode`):

| Phần tử | Chế độ đầy đủ (`full`) | Chế độ không viền (`borderless`) |
|---|---|---|
| Khung viền xanh quanh bốn mép màn khi đang nghe | Có | Bỏ hẳn |
| Đèn báo `Đang nghe` (mục 3.2) | Hộp xanh có viền và quầng sáng | Vẫn hiện chấm xanh và chữ, bỏ hộp |
| Biểu ngữ `Mic đang tắt` | Hộp đỏ | Vẫn hiện chấm đỏ và chữ đỏ, bỏ hộp |
| Thanh trạng thái trên cùng (mục 3.1) | Luôn hiện | Chỉ hiện khi chưa nối, đang nối lại hoặc chưa ghép đôi (`liva-ui/src/cup/cupBorderless.ts#isCupStatusBarVisible`) |
| Nút `Hiện diện` và nút nói ở đáy màn, dòng trạng thái cầu nối | Hiện | Ẩn. Màn DFR1262 không có cảm ứng: gọi Lyra bằng wake word (hoặc phím `Space` khi gắn bàn phím), tắt mic bằng nút cứng trên đế (mục 3.2b) |
| Biểu ngữ `Đang nói` | Hiện | Ẩn, vì Lyra đã nhép miệng và có tiếng |

Biểu ngữ riêng tư camera (mục 3.6), đếm ngược hẹn giờ, lớp ngủ, lớp tối dần và trang thông tin vẫn hoạt động như ở chế độ đầy đủ.

- **Hiện đủ giao diện để gỡ lỗi trên cốc:** mở `cup.html?profile=pi&ui=full`.
- **Thử chế độ không viền trên máy tính:** mở `cup.html?ui=borderless`.

---

## 4. Cách tắt và xoá dữ liệu quan sát thụ động (U20)

Tính năng quan sát thụ động (bộ nhớ thị giác chỉ-chữ U20) ghi nhận ngữ cảnh văn bản của cửa sổ làm việc trên máy tính cá nhân — **không chụp ảnh màn hình** — và được kiểm soát bởi hàng rào đồng ý fail-closed cùng 4 tầng lọc quyền riêng tư.

### 4.1 Cơ chế bảo vệ & mặc định tắt (fail-closed)

- **Mặc định tắt hoàn toàn:** Trạng thái đồng ý (`liva-native-core/src/consent.rs#ObservationConsent::is_capture_allowed`) lưu tại `data/consent.json` (`liva-native-core/src/consent.rs#consent_file_path`). Hàm đọc `liva-native-core/src/consent.rs#load_from` luôn trả `granted = false` nếu tệp chưa tồn tại, bị hỏng hoặc không đọc được.
- **4 tầng lọc trước khi lưu (`liva-native-core/src/visual_memory/policy.rs`):** chặn theo tiến trình nhạy cảm như trình quản lý mật khẩu / cửa sổ ẩn danh (`liva-native-core/src/visual_memory/policy.rs#DEFAULT_BLOCKED_PROCESSES`), chặn theo từ khoá tiêu đề như `password`, `otp`, `bank`, `incognito` (`liva-native-core/src/visual_memory/policy.rs#DEFAULT_BLOCKED_TITLE_KEYWORDS`), lọc trường nhập liệu nhạy cảm / mật khẩu (`liva-native-core/src/visual_memory/policy.rs#SENSITIVE_NODE_KEYWORDS` và `liva-native-core/src/visual_memory/policy.rs#is_sensitive_node`), và chỉ giữ dữ liệu trong hạn mức cục bộ (`liva-native-core/src/visual_memory/store.rs#prune_expired_and_enforce_quota`).

### 4.2 Cách tắt, xem dung lượng và xoá lịch sử ngay từ Dashboard LIVA

1. Mở ứng dụng LIVA trên máy tính, vào bảng điều khiển **Dashboard**, tìm thẻ **"Quan sát thụ động (chỉ chữ UIA)"** (`🔒`, `liva-ui/src/components/dashboard/ObservationConsentPanel.vue`).
2. Kiểm tra trạng thái hoạt động và dung lượng ngay trên thẻ (tự đọc qua `consent:stats`):
   - Huy hiệu trạng thái: **`ĐÃ CHO PHÉP`** (xanh) hoặc **`ĐANG TẮT`**.
   - Chỉ báo hoạt động thực tế gồm 3 trạng thái: **`Đang ghi`** (`active = true`), **tạm dừng khi chơi game/máy bận** (`granted = true`, `pausedReason = "game_mode"`), hoặc **`Không có gì đang được ghi`** (`active = false`).
   - Thanh hạn mức lưu trữ: số bản ghi đã mã hoá AES-256-GCM trên trần `20 000` bản ghi và dung lượng trên trần `50 MB` (giữ tối đa 7 ngày).
3. Nếu chỉ muốn dọn lịch sử mà giữ nguyên lựa chọn hiện tại, nhấn nút **"Xoá lịch sử"** (`consent:purge`).
4. Nếu muốn tắt hẳn, nhấn nút đỏ **"Thu hồi cho phép"** (`⛔`). Giao diện gửi lệnh `consent:revoke` xuống `liva-native-core/src/commands/consent.rs#handle` → gọi `liva-native-core/src/commands/consent.rs#revoke_and_purge_at_with_runtime` dừng thu thập ngay lập tức và xoá sạch toàn bộ dữ liệu đã lưu ở mức byte.

### 4.3 Cơ chế thu hồi fail-closed & xoá sạch ở mức byte

- **Trạng thái ghi thực tế trên `main`:** Hàm `liva-native-core/src/consent.rs#is_capture_active` phản ánh trạng thái thật của vòng thu thập Windows UIAutomation (tắt fail-closed mặc định, tự tạm dừng khi vào chế độ game, và dừng tức thì ngay khi gọi thu hồi).
- **Thu hồi fail-closed 3 lớp & tự động xoá sạch (`liva-native-core/src/commands/consent.rs#revoke_and_purge_at_with_runtime`):** Khi người dùng bấm thu hồi, lõi lập tức đặt chốt thu hồi trong RAM (`active = false`), ghi bền vững theo chuỗi 3 lớp (`consent.json` tại đường dẫn đã ghim lúc boot → tệp đánh dấu `.revoked.pending` → bảng SQLite `visual_consent_guard`, hiện cảnh báo `diskWarning` trên UI nếu ghi đĩa lỗi), và **luôn** gọi `liva-native-core/src/visual_memory/store.rs#purge_all_observations` xoá toàn bộ bảng `visual_observations` ở mức byte (`PRAGMA secure_delete = ON` + `PRAGMA wal_checkpoint(TRUNCATE)`) để thu hồi ngay dung lượng `-wal` trên đĩa.
- **Dọn thủ công trên đĩa (tuỳ chọn khi muốn sao lưu/xoá toàn bộ cơ sở dữ liệu bộ nhớ):** đóng hẳn ứng dụng LIVA, kiểm tra tệp `data/consent.json` có `"granted": false`, và xoá hoặc sao lưu trước `structured_memory.sqlite` (cùng `-wal`/`-shm` nếu có) theo vị trí thư mục dữ liệu nêu tại [05-sao-luu-va-xu-ly-su-co.md](05-sao-luu-va-xu-ly-su-co.md).

---

## 5. Xử lý nhanh một số tình huống thường gặp

| Hiện tượng | Cách kiểm tra & xử lý nhanh |
|---|---|
| Cốc kẹt ở **`Chưa ghép đôi`** hoặc **`Đang nối lại…`** | Kiểm tra máy tính LIVA và Pi 5 có chung mạng LAN không (trên Windows bật `LIVA_CUP_ENABLE=1`); mở trang thông tin nhỏ (`CupInfoOverlay.vue`, chạm 3 lần thanh trên hoặc bấm `I`) xem IP máy chủ và nhãn ghép đôi; trên Pi 5 chạy `liva-cup-bridge --health` (`crates/liva-cup-bridge/src/health.rs#run_health_check`, chỉ đọc, không lộ bí mật), `liva-cup-selftest` hoặc `systemctl is-active liva-cup-bridge.service` (`deploy/cup/RUNBOOK.md`). |
| Màn hình Cốc tự tối dần khi không thao tác | Do bộ làm tối vắng mặt (`30 giây` tối nhẹ `48%`, `60 giây` tối sâu `18%`). Chạm nhẹ vào màn hình hoặc bấm phím bất kỳ để sáng lại `100%` ngay (`liva-ui/src/cup/cupScreenDimmer.ts#CupScreenDimmerController`). |
| Bấm nói nhưng không nghe thấy thu âm, nút ghi **`Mic đang tắt`** | Bạn đã bật khoá mic bằng **nút trên đế cốc** (biểu ngữ đỏ *"Mic đang tắt — Đã khoá bằng nút trên đế"*, LED vòng đỏ tĩnh) hoặc lỡ giữ nút màn hình/`Space` quá **`650 ms`**. Bấm lại nút trên đế (nếu khoá phần cứng) hoặc nhấn giữ lại **`≥ 650 ms`** trên màn hình; nếu vẫn mất tiếng trên Pi 5, chạy `liva-cup-check-audio` kiểm tra thiết bị USB XVF3800 (`deploy/cup/README.md`). |
| Muốn chắc chắn máy tính không ghi ngầm màn hình | Mở Dashboard → thẻ **"Quan sát thụ động"**: kiểm tra nhãn là **`ĐANG TẮT`** và dòng dưới cùng ghi **`Không có gì đang được ghi`** (`liva-ui/src/components/dashboard/ObservationConsentPanel.vue`). |

---

## Liên quan

- [deploy/cup/README.md](../../deploy/cup/README.md) — đóng gói, cài đặt và gỡ bỏ `liva-cup-bridge` trên Raspberry Pi 5
- [deploy/cup/RUNBOOK.md](../../deploy/cup/RUNBOOK.md) — sổ tay chuẩn bị phần cứng Raspberry Pi 5, XVF3800, màn hình AMOLED và vòng LED WLED
- [deploy/cup/BRINGUP-CHECKLIST.md](../../deploy/cup/BRINGUP-CHECKLIST.md) — giấy nghiệm thu 1 trang in ra được cho ngày lắp đặt Cốc Lyra trên Raspberry Pi 5
- [05-sao-luu-va-xu-ly-su-co.md](05-sao-luu-va-xu-ly-su-co.md) — vị trí database SQLite, sao lưu/khôi phục và xử lý sự cố
- [04-ke-hoach/10-body-link-spec.md](../04-ke-hoach/10-body-link-spec.md) — đặc tả giao thức Body Link v1 và ghép đôi SPAKE2
- [02-thanh-phan/08-liva-ui.md](../02-thanh-phan/08-liva-ui.md) — kiến trúc giao diện Vue 3 và các màn hình Dashboard / Cốc
