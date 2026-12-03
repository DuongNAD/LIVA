# Sổ tay Bringup Raspberry Pi 5 — "Lyra trong cốc" (`RUNBOOK.md`, Thẻ M31)

Sổ tay từng bước dành cho chủ dự án khi phần cứng Raspberry Pi 5 về (~11/12/2026), dựa trên gói đóng gói M24 ([deploy/cup/README.md](./README.md)), các báo cáo phần cứng/phần mềm `CR1–CR14`, hợp đồng Body Link (`LIVA_CUP_*`), và lưu ý WLED của M28 (`--wled-url`, `--wled-max-brightness`, chặn mDNS `fe80::`).

> **Nguyên tắc chung:** Mỗi bước đều có khối **Kiểm tra đúng / sai**. Không qua **Đúng** ở bước hiện tại thì **không** đi tiếp bước sau; tra nhanh mục 9 (Xử lý sự cố) nếu gặp **Sai**.

---

## 0. Tổng quan & kiểm tra phần cứng trước khi cấp nguồn (`CR1–CR9`, `CR13`)

### 0.1 Danh sách phần cứng tối thiểu GĐ0 & lưu ý đấu nối

| Thành phần | Quy cách chuẩn đã chốt | Lưu ý an toàn bắt buộc |
|---|---|---|
| Máy tính nhúng | **Raspberry Pi 5 (8 GB)** + **Active Cooler** (`CR1`, `CR8`, `CR14`) | Bắt buộc gắn Active Cooler; không gắn sẽ hạ xung `2,4 GHz → 1,5 GHz` khi chạy WebGL + âm thanh |
| Nguồn Pi 5 | **27 W USB-C PD (`5 V / 5 A`)** chính hãng (`CR1`) | Không dùng sạc điện thoại yếu (< 5 A) khiến Pi báo sụt áp và cắt dòng USB |
| Thẻ nhớ | **microSD 64 GB** (`A1 / C10 / U1`, `CR1`) | Đọc/ghi tốt; gắn khớp khe dưới đáy Pi (`-1,45 mm` so với PCB) |
| Màn hình dọc | **DFR1262 AMOLED `1080×2400 @ 50 Hz`** (`CR7`) | Cấp nguồn bằng cáp **micro-USB lõi to `22–24 AWG`** (`~600 mA`), cáp mỏng gây sụt áp nhấp nháy hình; kiểm chiều hình thang Micro-HDMI Pi 5 (**cạnh rộng `5,84 mm` quay lên**, cạnh vát `4,56 mm` quay xuống PCB, `CR3`) |
| Mic + Mạch loa | **ReSpeaker XVF3800 USB (`2886:001a`, không XIAO)** (`CR2`) | Cắm cổng USB Pi 5 (`UAC 2.0`) |
| Loa cốc | **Loa `4 Ω 3 W` (`Ø50 mm`)** (`CR4`) | Cắm **thẳng vào cổng JST PH 2,0 mm (`B2B-PH-SM4-TB`)** cắm đứng mặt đáy bo XVF3800 (`LM48511` chịu `5,4 W @ 4 Ω`, `QD-CUP-SPEAKER`). **Không** nối vào cổng HDMI hay jack 3,5 mm của Pi để giữ `hardware_aec`. Nếu từng thử nghiệm `PAM8403`, tuyệt đối không nối `OUTL−`/`OUTR−` xuống `GND` (`CR5`) |
| LED vòng *(Đợt 3, tuỳ chọn)* | **LOLIN32 Lite (ESP32 4 MB, không PSRAM)** + **`20 × WS2812B`** (`CR9`, `CR13`) | LOLIN32 Lite **không có chân `5V/VBUS` trên header**: cấp nguồn qua **Micro-USB**; dữ liệu LED vào **`GPIO16`** (+ trở `330 Ω` nối tiếp nếu dây dài); nguồn `5 V` LED trích tách hợp dòng (`ABL 500 mA`) và nối chung `GND` |

### 0.2 Kiểm tra lần bật nguồn đầu tiên

Nối màn hình DFR1262, XVF3800 (đã cắm sẵn loa JST PH2.0), bàn phím/chuột tạm (hoặc SSH), rồi cắm nguồn 27 W:

```bash
vcgencmd get_throttled
```

- **Kiểm tra đúng / sai:**
  - **Đúng:** In chính xác `throttled=0x0` (đủ nguồn `5 V`, không quá nhiệt, không tụt xung).
  - **Sai:** In giá trị khác `0x0` (ví dụ `0x50000`, `0x50005` — sụt áp nguồn hoặc quá nhiệt). Thay nguồn `27 W` / cáp tốt hơn hoặc kiểm lại quạt Active Cooler trước khi tiếp tục.

---

## 1. Ghi Raspberry Pi OS 64-bit, cấu hình Wi-Fi, SSH và Auto-login

1. Dùng **Raspberry Pi Imager** trên máy tính:
   - *Raspberry Pi Device:* **Raspberry Pi 5**
   - *Operating System:* **Raspberry Pi OS (64-bit)** (bản Desktop, Debian **Bookworm**, dùng Wayland `labwc`)
   - *Storage:* Thẻ microSD 64 GB
2. Bấm **Edit Settings** (*OS Customisation*):
   - **Hostname:** `lyra-cup`
   - **Username / Password:** tạo tài khoản (ví dụ `pi` hoặc `duong`), nhớ kỹ để SSH.
   - **Configure wireless LAN:** nhập SSID + mật khẩu Wi-Fi cùng LAN với máy Windows chạy LIVA (ưu tiên băng tần **5 GHz**, **tắt AP Isolation / Client Isolation** trên router nếu có); **Wireless LAN country:** `VN`.
   - **Services:** bật **Enable SSH** (*Use password authentication* hoặc public key).
   - **Time zone / Keyboard:** `Asia/Ho_Chi_Minh`.
3. Sau khi Pi boot vào Desktop lần đầu, bật **Desktop Auto-login** (cần cho `liva-cup-kiosk.desktop` tự mở khi khởi động lại):
   ```bash
   sudo raspi-config
   # Chọn: 1 System Options -> S5 Boot / Auto Login -> B4 Desktop Autologin -> Finish -> Reboot
   ```
4. Cập nhật hệ thống tối thiểu và cài công cụ kiểm thử nếu thiếu (`curl`, `alsa-utils`, `wlr-randr`, `netcat-openbsd`):
   ```bash
   sudo apt-get update && sudo apt-get install -y curl alsa-utils wlr-randr kanshi netcat-openbsd
   ```

- **Kiểm tra đúng / sai:**
  ```bash
  uname -m
  grep '^VERSION_CODENAME=' /etc/os-release
  ip -4 addr show wlan0 | grep 'inet '
  nmcli -t -f ACTIVE,SSID,SIGNAL dev wifi list | grep '^yes:'
  ping -c 3 <IP_WINDOWS_LIVA>
  vcgencmd get_throttled
  ```
  - **Đúng:**
    - `uname -m` → `aarch64`
    - `VERSION_CODENAME=bookworm`
    - `wlan0` có địa chỉ `inet <IPv4_PI>/...`
    - `nmcli` hiện `yes:<TEN_WIFI>:<SIGNAL>` (nên ≥ 55)
    - `ping -c 3 <IP_WINDOWS_LIVA>` → `0% packet loss`
    - `vcgencmd get_throttled` → `throttled=0x0`
  - **Sai:** `uname -m` không phải `aarch64` (cài nhầm bản 32-bit); `wlan0` không có IPv4; `ping` 100% packet loss (sai VLAN/mạng hoặc router bật AP Isolation).

---

## 2. Xoay màn hình DFR1262 `180°` trên Wayland `labwc` (`CR7`, `CR14`)

- DFR1262 tự nhận EDID **`2400×1080 @ 50 Hz`** qua micro-HDMI → HDMI (**tần số `60 Hz` không được hỗ trợ chuẩn**). **Không** cần chỉnh `/boot/firmware/config.txt`, và **không** đặt `rotate=180` trong `cmdline.txt` vì dễ gây lệch/ngược con trỏ trên Wayland (`CR7`).
- Đuôi FPC trong vỏ cốc quay lên `+Z`, nên giao diện trên màn hình cần xoay **`180°`**:

1. Kiểm tra tên cổng hiển thị đang hoạt động (thường là `HDMI-A-1`):
   ```bash
   WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-0}" wlr-randr
   ```
2. Thử xoay `180°` ngay:
   ```bash
   WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-0}" wlr-randr --output HDMI-A-1 --transform 180
   ```
   *(Lưu ý: không dùng `wlr-randr --off` vì `labwc` có thể xáo trộn cửa sổ; nếu cần tắt màn tiết kiệm điện dùng `wlopm`. Nếu tên cổng không phải `HDMI-A-1`, thay đúng tên đó — khi cài gói M24 cần đặt biến `LIVA_CUP_DISPLAY_OUTPUT=<TÊN_CỔNG>` tương ứng cho `kiosk-autostart.sh`.)*
3. Cấu hình **`kanshi`** để giữ xoay `180°` ổn định qua mọi lần cắm/rút hoặc khởi động lại:
   ```bash
   mkdir -p ~/.config/kanshi
   cat > ~/.config/kanshi/config <<'EOF'
   profile {
     output HDMI-A-1 mode 1080x2400@50Hz transform 180
   }
   EOF
   # Nếu EDID báo 2400x1080@50Hz thay vì 1080x2400@50Hz, giữ giản lược:
   # output HDMI-A-1 transform 180
   ```
   Đảm bảo `kanshi` chạy khi `labwc` khởi động (`~/.config/labwc/autostart` thêm `kanshi &` nếu chưa có). Ngoài ra `kiosk-autostart.sh` cũng gọi `wlr-randr --output "${LIVA_CUP_DISPLAY_OUTPUT:-HDMI-A-1}" --transform 180` trước khi mở Chromium.

- **Kiểm tra đúng / sai:**
  ```bash
  WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-0}" wlr-randr | grep -E 'HDMI|Enabled|Modes|current|Transform'
  ```
  - **Đúng:** Có `HDMI-A-1`, `Enabled: yes`, mode hiện tại `1080x2400` hoặc `2400x1080` ở `50.000 Hz` (`current`), và `Transform: 180`; ảnh Desktop trên mặt kính cốc dựng đứng đúng chiều.
  - **Sai:** `Transform: normal` (chữ/ảnh bị lộn ngược); ép `60 Hz` gây tắt hình hoặc nhấp nháy; `wlr-randr` báo không có Wayland display (chưa đăng nhập Desktop Auto-login hoặc thiếu `WAYLAND_DISPLAY`).

---

## 3. Kiểm tra âm thanh song công qua ReSpeaker XVF3800 USB (`CR2`, `CR14`, `QD-CUP-SPEAKER`)

Chip XMOS trên ReSpeaker XVF3800 gom cả **4 micro** lẫn **kênh phát loa LM48511** qua **cùng 1 thiết bị USB UAC 2.0 (`2886:001a`)**, đảm bảo đồng bộ đồng hồ tuyệt đối và chạy khử vọng phần cứng **`hardware_aec`** ngay trên bo mic. Nếu Pi lỡ chọn ngõ ra mặc định là HDMI (`vc4hdmi`) hoặc onboard, `hardware_aec` sẽ mất tín hiệu tham chiếu và LIVA bị vọng tiếng.

1. Cắm ReSpeaker XVF3800 (đã cắm loa `4 Ω 3 W` vào cổng JST PH2.0 `B2B-PH-SM4-TB`) vào cổng USB của Pi 5.
2. Kiểm tra USB và danh sách thiết bị PipeWire/WirePlumber:
   ```bash
   lsusb | grep -i '2886:001a'
   wpctl status
   ```
3. Tìm ID của Audio Sink và Audio Source mang tên `reSpeaker XVF3800` trong mục `Audio -> Sinks:` và `Audio -> Sources:` của `wpctl status`, đặt làm mặc định:
   ```bash
   wpctl set-default <SINK_ID_XVF3800>
   wpctl set-default <SOURCE_ID_XVF3800>
   ```
4. *(Tham chiếu nâng cao `CR2`)* Nếu cần kiểm tra nút Mute cứng (`X1D09` / LED đỏ `X0D30`) hoặc đọc thanh ghi mức khuếch đại/AEC, dùng bộ công cụ `host_control/rpi_64bit/xvf_host` của Seeed. Firmware USB **`16 kHz` (`16k6ch`)** khớp trực tiếp pipeline STT/VAD của `liva-native-core` (không cần resample); với PipeWire chia sẻ giữa Chromium và bridge, giữ rate sạch (`16000` / `48000`).

- **Kiểm tra đúng / sai:**
  1. Kiểm tra bằng script chính thức của repo (chạy từ thư mục staging trước khi cài, hoặc `/usr/local/bin/liva-cup-check-audio` sau Bước 4):
     ```bash
     ./deploy/cup/check-pi-audio.sh
     ```
     - **Đúng:** Exit **`0`**, in:
       ```text
       [OK] Âm thanh Pi đạt chuẩn QD-CUP-SPEAKER:
         - Playback mặc định (USB): <...reSpeaker XVF3800...>
         - Capture XVF3800 USB    : đã phát hiện
       ```
     - **Sai:** Exit **`1`** kèm thông báo `SAI chuẩn QD-CUP-SPEAKER` (đang trỏ `hdmi`/`vc4hdmi`/`bcm2835`) hoặc `Không thấy thiết bị thu micro ReSpeaker XVF3800 USB` → xem lại dây USB và `wpctl set-default`.
  2. Thử thu và phát trực tiếp 3 giây bằng tiếng nói thật:
     ```bash
     arecord -l | grep -i xvf3800
     aplay -l | grep -i xvf3800
     arecord -f S16_LE -r 16000 -c 1 -d 3 /tmp/xvf_test.wav && aplay /tmp/xvf_test.wav && rm -f /tmp/xvf_test.wav
     ```
     - **Đúng:** Cả `arecord -l` và `aplay -l` đều liệt kê `reSpeaker XVF3800 4-Mic Array`; file ghi phát lại rõ tiếng qua loa cốc `4 Ω 3 W`, không rè/câm.
     - **Sai:** Không có âm thanh phát ra (kiểm tra nút Mute LED đỏ trên bo mic XVF3800 hoặc giắc JST `PHR-2` đã cắm sát chân chưa).

---

## 4. Build, chép và cài đặt gói M24 lên Pi 5 (`deploy/cup/`)

### 4.1 Chuẩn bị trên máy phát triển (Mac Apple Silicon hoặc Linux có Docker `arm64`)

Trong bản checkout sạch của repo LIVA (không sửa/build trong repo chính đang chạy tác vụ khác; dùng đúng nhánh/worktree phát hành):

```bash
# 1) Cross-build binary liva-cup-bridge (aarch64-unknown-linux-gnu)
./deploy/cup/build-arm64.sh /tmp/cup-arm64-out
file /tmp/cup-arm64-out/liva-cup-bridge

# 2) Build bundle giao diện web liva-ui/dist (chứa cup.html + avatarWorker-*.js)
npm run build -w liva-ui
node scripts/check-ui-dist.mjs

# 3) Chép lên Pi 5 (thay <USER> bằng tài khoản đã tạo ở Bước 1)
ssh <USER>@lyra-cup.local 'mkdir -p ~/cup-stage/dist ~/cup-stage/cup'
scp /tmp/cup-arm64-out/liva-cup-bridge <USER>@lyra-cup.local:~/cup-stage/
scp -r liva-ui/dist/. <USER>@lyra-cup.local:~/cup-stage/dist/
scp -r deploy/cup/. <USER>@lyra-cup.local:~/cup-stage/cup/
```

- **Kiểm tra đúng / sai (trên máy build):**
  - `file /tmp/cup-arm64-out/liva-cup-bridge` → `ELF 64-bit LSB pie executable, ARM aarch64` (**Đúng**). Nếu ra `Mach-O` hoặc `x86-64` (**Sai**).
  - `node scripts/check-ui-dist.mjs` → in `0 lỗi` và có `liva-ui/dist/cup.html` (**Đúng**).

### 4.2 Cài đặt trên Raspberry Pi 5 (idempotent)

SSH vào Pi 5 (`ssh <USER>@lyra-cup.local`) và chạy:

```bash
sudo ~/cup-stage/cup/install.sh \
  --bin ~/cup-stage/liva-cup-bridge \
  --web-dir ~/cup-stage/dist
```

*(Ghi chú: `install.sh` tự tạo user hệ thống `liva`, đặt quyền `/var/lib/liva-cup-bridge` thành `0700`, chép web tĩnh vào `/opt/liva-cup/web`, cài `liva-cup-bridge.service`, `liva-cup-kiosk.desktop`, `/usr/local/bin/liva-cup-kiosk` và `/usr/local/bin/liva-cup-check-audio`, rồi bật dịch vụ systemd. Có thể chạy lại lần 2 để kiểm tính idempotent mà không làm mất dữ liệu ghép đôi.)*

- **Kiểm tra đúng / sai (trên Pi 5):**
  ```bash
  systemctl is-active liva-cup-bridge.service
  systemd-analyze verify /etc/systemd/system/liva-cup-bridge.service
  sudo stat -c '%a %U:%G %n' /var/lib/liva-cup-bridge /var/lib/liva-cup-bridge/session.token
  ss -tlnp | grep 9444
  curl -fsS http://127.0.0.1:9444/cup.html | grep -q 'name="liva-cup-token"' && echo "HTML_TOKEN_OK"
  /usr/local/bin/liva-cup-kiosk --dry-run
  /usr/local/bin/liva-cup-check-audio
  ```
  - **Đúng:**
    - `systemctl is-active` → `active`
    - `systemd-analyze verify` → exit `0`
    - `stat`: `/var/lib/liva-cup-bridge` quyền **`700 liva:liva`**; `session.token` quyền **`600 liva:liva`**
    - `ss -tlnp | grep 9444` → chỉ nghe trên **`127.0.0.1:9444`** (tuyệt đối không lộ `0.0.0.0:9444`)
    - `curl` → in `HTML_TOKEN_OK`
    - `liva-cup-kiosk --dry-run` → exit `0`, in lệnh `wlr-randr`, `curl`, `chromium --kiosk`
    - `liva-cup-check-audio` → exit `0` (`[OK] Âm thanh Pi đạt chuẩn QD-CUP-SPEAKER`)
  - **Sai:** Dịch vụ `failed`/`activating`; `0.0.0.0:9444`; thiếu `<meta name="liva-cup-token">`; hoặc `liva-cup-check-audio` exit `1` → kiểm `journalctl -u liva-cup-bridge -n 50 --no-pager`.

---

## 5. Ghép đôi SPAKE2 (TLS 1.3 mTLS) với LIVA trên máy Windows

Kiến trúc cốc tuân thủ Luật 4 (`10-body-link-spec.md`): **chỉ Pi 5 chủ động nối ra** cổng TCP `9443` trên máy Windows LIVA (mạng `Private`), xác thực lẫn nhau bằng chứng chỉ tự ký + ghim dấu vân tay SHA-256 qua SPAKE2 2 vòng.

### 5.1 Chuẩn bị phía máy Windows LIVA
1. Đảm bảo kết nối mạng trên máy Windows đang đặt là **Private** (không dùng profile *Public*).
2. Mở cổng inbound **TCP `9443`** trong Windows Defender Firewall chỉ cho profile `Private` (giới hạn vào tiến trình `liva-desktop.exe` / `liva-native-core.exe`).
3. Bật server Body Link bằng cấu hình / biến môi trường trước khi khởi động LIVA:
   ```powershell
   $env:LIVA_CUP_ENABLE = "1"
   $env:LIVA_CUP_BIND = "0.0.0.0:9443"
   # Tuỳ chọn nếu máy có nhiều card mạng (VPN/WSL/Docker):
   # $env:LIVA_CUP_ADVERTISE_HOST = "<IP_LAN_WINDOWS>"
   ```
   *(Cảnh báo an toàn: server Body Link mặc định tắt khi không đặt `LIVA_CUP_ENABLE=1`, và mặc định chỉ bind loopback `127.0.0.1:9443` nếu bỏ trống `LIVA_CUP_BIND`.)*

### 5.2 Thực hiện ghép đôi & kiểm tra hội thoại đầu tiên
1. Từ Pi 5, kiểm tra trước khả năng mở TCP tới Windows:
   ```bash
   nc -zv -w 3 <IP_WINDOWS_LIVA> 9443
   ```
2. Trên **LIVA Dashboard (Windows)**, mở phiên ghép đôi (`cup:pair_start`) để lấy **mã ghép 6 chữ số** (có thời hạn TTL ngắn; nhập sai sẽ tự huỷ mã `ErrPairLocked` và buộc phải mở mã mới).
3. Trên **màn hình `cup.html` (hoặc kiosk Pi 5)**: nhập `<IP_WINDOWS_LIVA>`, cổng `9443` và mã 6 số, rồi bấm ghép đôi.
4. Khi màn hình chuyển trạng thái **Đã nối**, thử bấm nút nói (hoặc nói một câu tiếng Việt qua mic XVF3800), chờ Lyra trả lời có tiếng qua loa cốc + khẩu hình viseme đồng bộ; sau đó thử **nói chen giữa câu** để xác nhận `FLUSH (barge_in)` cắt loa ngay lập tức.

- **Kiểm tra đúng / sai:**
  ```bash
  # Trên Pi 5:
  nc -zv -w 3 <IP_WINDOWS_LIVA> 9443
  sudo stat -c '%a %U:%G %n' /var/lib/liva-cup-bridge/cup_identity.json /var/lib/liva-cup-bridge/paired_server.json /var/lib/liva-cup-bridge/session.token
  sudo journalctl -u liva-cup-bridge -n 40 --no-pager
  ```
  - **Đúng:**
    - `nc` báo `succeeded!` (exit `0`).
    - Cả 3 tệp trạng thái đều tồn tại với quyền **`600 liva:liva`**.
    - Log `journalctl` cho thấy bắt tay TLS 1.3 + ghim vân tay thành công và **tuyệt đối không in mã ghép đôi 6 số hay `session.token`**.
    - Trên Windows LIVA, `cup:status` trả `connected: true`, `pairedDevices` có 1 thiết bị hợp lệ (`cup-trust` đã lưu `<data_dir>/cup_trust.enc`).
  - **Sai:** `nc` timeout/refused (lỗi Windows Firewall, sai IP LAN hoặc chưa đặt `LIVA_CUP_ENABLE=1` + `LIVA_CUP_BIND=0.0.0.0:9443`); báo `ErrPairLocked` (nhập sai mã 6 số hoặc quá TTL — gọi lại `cup:pair_start` để lấy mã mới); thiếu `paired_server.json`.

---

## 6. (Tuỳ chọn Đợt 3) Cấu hình ESP32 WLED & vòng `20 × WS2812B` (`CR9`, `CR13`, `CR14`, M28)

1. **Nạp firmware WLED lên LOLIN32 Lite (`CR9`):**
   - Tải bản **`WLED_16.0.1_ESP32.bin`** (`WLED_x.x.x_ESP32.bin` bản thường 4 MB; **không** dùng `_WROVER.bin`).
   - Nạp qua cổng Micro-USB (`CH340G`, `115200` / `460800 bps`). Bo không có nút `BOOT` cứng: nếu không tự vào bootloader, nối tạm chân `GPIO0` xuống `G` trong lúc nhấn `RST`.
2. **Đấu nối & cấu hình WLED UI (`CR13`, `CR14`):**
   - Nối chân dữ liệu LED vào **`GPIO16`** (+ trở `330 Ω` nối tiếp nếu dây dài). Nguồn `5 V` LED trích riêng từ đường 5 V Pi/USB, nối chung `GND`.
   - Vào trang web WLED (*Config → LED Preferences*):
     - *Length:* **`20`**
     - *Data GPIO:* **`16`**
     - **Automatic Brightness Limiter (ABL):** bật cứng **`500 mA`** để 20 bóng không quá dòng USB (`20` bóng trắng tối đa không ABL ăn `~1,2 A`).
3. **Ghim IPv4 tĩnh + drop-in systemd cho `liva-cup-bridge` (cảnh báo mDNS `fe80::` của M28):**
   - Đặt **DHCP Reservation (IPv4 tĩnh)** cho địa chỉ MAC của ESP32 trên router Wi-Fi (ví dụ `192.168.1.55`).
   - **Lý do bắt buộc (`verdicts/CUP-BRIDGE-MCP-SERVER_5f41c6a9_lead.md` §5):** Nếu cấu hình `--wled-url http://wled-lyra.local` mà mDNS trong LAN trả về địa chỉ IPv6 link-local `fe80::`, bộ lọc chống SSRF trong `liva-cup-bridge` sẽ từ chối an toàn các dải link-local (`fe80::/10`), khiến tool `cup_set_led` thất bại. Dùng IPv4 LAN cố định tránh hoàn toàn bẫy này.
   - Tạo systemd drop-in để thêm `--wled-url` và `--wled-max-brightness 128` (cầu nối luôn kẹp trần độ sáng `≤ 128`):
     ```bash
     sudo mkdir -p /etc/systemd/system/liva-cup-bridge.service.d
     sudo tee /etc/systemd/system/liva-cup-bridge.service.d/wled.conf <<'EOF'
     [Service]
     ExecStart=
     ExecStart=/usr/local/bin/liva-cup-bridge \
       --ws-bind 127.0.0.1:9444 \
       --state-dir /var/lib/liva-cup-bridge \
       --web-dir /opt/liva-cup/web \
       --session-token-file /var/lib/liva-cup-bridge/session.token \
       --wled-url http://<IPv4_TINH_ESP32> \
       --wled-max-brightness 128
     EOF
     sudo systemctl daemon-reload
     sudo systemctl restart liva-cup-bridge.service
     ```

- **Kiểm tra đúng / sai:**
  ```bash
  curl -fsS http://<IPv4_TINH_ESP32>/json/info | head -c 400; echo
  getent ahosts wled-lyra.local || true
  systemctl cat liva-cup-bridge.service | grep wled
  ```
  - **Đúng:** `/json/info` trả JSON hợp lệ (`"ver":"0.16..."` / `"leds":{"count":20,...}`); `ExecStart` dùng `--wled-url http://<IPv4_TINH_ESP32>` (không dính `fe80::`) và `--wled-max-brightness 128`; gọi `cup_set_led` từ LIVA đổi màu vòng LED mượt không làm Pi sụt áp.
  - **Sai:** `getent ahosts` chỉ ra `fe80::...`; `/json/info` timeout; hoặc đổi LED lên sáng trắng làm `vcgencmd get_throttled` nhảy khác `0x0` (kiểm lại ABL `500 mA` trong WLED).

---

## 7. Đo chuẩn GĐ0 trên phần cứng thật: FPS WebGL, RAM, CPU và nhiệt độ (`CR14`)

Trước khi nghiệm thu vỏ & phần mềm GĐ0, đo thực nghiệm khi Chromium kiosk chạy thật `cup.html` (VRM 3D toàn màn `1080×2400 @ 50 Hz`) trong **30 phút** liên tục kèm vài lượt hỏi đáp qua XVF3800:

1. **Kiểm tra tăng tốc phần cứng VideoCore VII trong Chromium:**
   - Mở tab/kiểm tra `chrome://gpu`: mục **WebGL** và **WebGL2** phải ghi **`Hardware accelerated`** (không rơi về *Software only* / *SwiftShader*).
   - Xem FPS trong DevTools (*Rendering → Frame Rendering Stats*) hoặc `cup.html` perf overlay/console.
2. **Chạy đo log tài nguyên 30 phút (trên một phiên SSH riêng):**
   ```bash
   # Lấy mẫu mỗi 10 giây trong 30 phút (180 mẫu) ra /tmp/pi_gd0_bench.log
   for i in $(seq 1 180); do
     printf '%s temp=%s arm_hz=%s thr=%s ' \
       "$(date -Is)" \
       "$(vcgencmd measure_temp | cut -d= -f2)" \
       "$(vcgencmd measure_clock arm | cut -d= -f2)" \
       "$(vcgencmd get_throttled | cut -d= -f2)"
     free -m | awk '/^Mem:/ {printf "mem_used=%sMiB mem_avail=%sMiB ", $3, $7}'
     ps -eo rss,pcpu,comm | awk '/liva-cup-bridge|chromium/ {printf "%s(%sKB,%s%%) ", $3, $1, $2}'
     echo
     sleep 10
   done | tee /tmp/pi_gd0_bench.log
   ```
3. Kiểm tra thêm lỗi nhân Linux sau 30 phút:
   ```bash
   dmesg -T | grep -iE 'oom|killed process|under-voltage|thermal' | tail -n 20 || true
   ```

- **Kiểm tra đúng / sai (Ghi lại kết quả thực đo vào bảng GĐ0):**

| Hạng mục đo | Tiêu chí **Đúng** | Dấu hiệu **Sai** & cách xử lý |
|---|---|---|
| `chrome://gpu` WebGL/WebGL2 | `Hardware accelerated` | `Software only` / `SwiftShader` → kiểm flag `--ozone-platform=wayland`, thử driver DRM/GBM Pi OS Bookworm mới nhất |
| FPS VRM `1080×2400 @ 50 Hz` | Ổn định mượt (≥ `24–30 FPS`, không khựng lúc nói/viseme) | `< 20 FPS` → theo `CR14`, kiểm DPR của canvas (đặt `renderer.setPixelRatio(1)`) |
| Nhiệt SoC (`measure_temp`) | `< 75,0°C` suốt 30 phút | `≥ 80°C` → kiểm tra miếng tản nhiệt & quạt Active Cooler, khe thoát gió đế cốc |
| Xung ARM (`measure_clock arm`) | Giữ ổn định `~2400000000` khi tải, `thr=0x0` | Tụt xuống `1500000000` hoặc `thr != 0x0` → quá nhiệt hoặc sụt áp nguồn 27 W |
| RAM trống (`mem_avail`) & RSS bridge | `mem_avail ≥ 3000 MiB`; `liva-cup-bridge` RSS `< 100 MiB`, không tăng dần (no leak) | `dmesg` có `Out of memory` / RSS bridge tăng tuyến tính → thu log `journalctl` & `free -m` để điều tra |

---

## 8. Bảng xử lý sự cố nhanh (Troubleshooting)

| # | Triệu chứng | Nguyên nhân thường gặp | Lệnh kiểm tra nhanh | Cách xử lý |
|---|---|---|---|---|
| 1 | Màn hình DFR1262 nhấp nháy hoặc tắt khi bật nền sáng | Cáp nguồn micro-USB tiết diện nhỏ gây sụt áp (`~600 mA`), hoặc nguồn Pi yếu | `vcgencmd get_throttled` | Đổi cáp micro-USB lõi **`22–24 AWG`**, cắm nguồn Pi 5 **27 W (5 V / 5 A)** chính hãng (`CR7`) |
| 2 | Màn hình không xoay `180°` hoặc tự quay lại `normal` sau khi rút/cắm HDMI | Chưa cấu hình `kanshi`, hoặc sai tên output (khác `HDMI-A-1`) | `WAYLAND_DISPLAY=wayland-0 wlr-randr` | Kiểm tên output thật; cập nhật `~/.config/kanshi/config` và đặt `LIVA_CUP_DISPLAY_OUTPUT=<OUTPUT>` cho `kiosk-autostart.sh` |
| 3 | Không có tiếng, tiếng phát ra HDMI/màn hình, hoặc LIVA nghe vọng lại tiếng chính mình | Sink mặc định PipeWire trỏ vào `vc4hdmi` / `bcm2835` thay vì XVF3800 USB, hoặc ấn nhầm nút Mute trên bo mic (LED đỏ) | `/usr/local/bin/liva-cup-check-audio` ; `wpctl status` | Cắm loa vào cổng JST trên **XVF3800**, chạy `wpctl set-default <SINK_ID_XVF3800>`, tắt mute nút trên bo XVF3800 (`CR2`, `QD-CUP-SPEAKER`) |
| 4 | `cup.html` báo lỗi kết nối cầu nối hoặc HTTP `127.0.0.1:9444` không mở | `liva-cup-bridge.service` chưa chạy, sai quyền `/var/lib/liva-cup-bridge`, hoặc mở sai URL | `systemctl status liva-cup-bridge` ; `ss -tlnp \| grep 9444` ; `journalctl -u liva-cup-bridge -n 50` | Sửa quyền `sudo chown -R liva:liva /var/lib/liva-cup-bridge && sudo chmod 0700 /var/lib/liva-cup-bridge`; kiểm `/opt/liva-cup/web/cup.html`; khởi động lại dịch vụ |
| 5 | Ghép đôi SPAKE2 thất bại (`ErrPairLocked` / timeout) | LIVA chưa bật `LIVA_CUP_ENABLE=1` hoặc vẫn bind `127.0.0.1:9443`; tường lửa Windows chặn TCP `9443`; nhập sai mã 6 số hoặc hết TTL; AP Isolation trên Wi-Fi | Trên Pi: `nc -zv -w 3 <IP_WIN> 9443` | Đặt `LIVA_CUP_BIND=0.0.0.0:9443`, mở TCP `9443` profile **Private** trên Windows Firewall, tắt AP Isolation, bấm lại `cup:pair_start` để xin mã mới |
| 6 | Hôm sau bật lại cốc không nối được dù đã ghép đôi | Router đổi IP DHCP của máy Windows LIVA, hoặc chưa giữ cố định `paired_server.json` | `sudo ls -la /var/lib/liva-cup-bridge/` ; `ping <IP_WIN>` | Đặt DHCP reservation cho máy Windows LIVA; nếu IP thay đổi lớn, thực hiện ghép đôi lại (máy Windows giữ vân tay chứng chỉ TLS trừ khi reset `cup_trust.enc`) |
| 7 | Tool `cup_set_led` báo lỗi hoặc không điều khiển được WLED | `--wled-url` dùng `.local` phân giải ra **`fe80::`** (bị cầu nối chặn an toàn chống SSRF), sai chân `GPIO16`, hoặc ESP32 sập do thiếu nguồn / quên ABL | `getent ahosts wled-lyra.local` ; `curl -fsS http://<IP_ESP32>/json/info` | Đặt IPv4 tĩnh cho ESP32, cấu hình `--wled-url http://<IPv4_TINH_ESP32> --wled-max-brightness 128` trong drop-in systemd (Mục 6), bật ABL `500 mA` trong WLED |
| 8 | Chromium giật/tụt FPS hoặc Pi báo quá nhiệt sau vài phút | Quên gắn Active Cooler, tản gió bị bít, hoặc render DPR quá cao trên `1080×2400` | `vcgencmd measure_temp` ; `vcgencmd measure_clock arm` ; `vcgencmd get_throttled` | Gắn chặt Active Cooler (`2,4 GHz` ổn định); kiểm `chrome://gpu` bật GPU VideoCore VII; cân nhắc `pixelRatio=1` nếu nghẽn fill-rate (`CR14`) |
| 9 | Muốn gỡ gói hoặc xoá sạch cặp khoá ghép đôi để ghép lại với máy LIVA khác | Cần gỡ cài đặt hoặc xoá trạng thái `cup_identity.json` / `paired_server.json` | `sudo ls -la /var/lib/liva-cup-bridge` | Gỡ giữ pairing: `sudo ./deploy/cup/uninstall.sh`. Xoá sạch để ghép lại từ đầu: `sudo ./deploy/cup/uninstall.sh --purge-state` (cùng `cup:unpair` bên LIVA Windows) |
