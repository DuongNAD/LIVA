# Sổ tay Bringup Raspberry Pi 5 — "Lyra trong cốc" (`RUNBOOK.md`)

Sổ tay từng bước dành cho chủ dự án khi phần cứng Raspberry Pi 5 về, dựa trên bộ cài đặt trong [deploy/cup/README.md](./README.md), thông số phần cứng đã kiểm chứng của bộ linh kiện cốc, hợp đồng Body Link (`LIVA_CUP_*`), và cấu hình WLED của `liva-cup-bridge`. Để in gọn **1 trang đánh dấu nghiệm thu** theo đúng thứ tự sổ tay này, xem [Giấy nghiệm thu ngày lắp cốc (`BRINGUP-CHECKLIST.md`)](./BRINGUP-CHECKLIST.md). Nếu bật Pi 5 sớm với màn HDMI thường trước khi màn cốc/mic/loa/LED về, xem [Hướng dẫn bật Pi sớm (`EARLY-BRINGUP.md`)](./EARLY-BRINGUP.md).

> **Nguyên tắc chung:** Mỗi bước đều có khối **Kiểm tra đúng / sai**. Không qua **Đúng** ở bước hiện tại thì **không** đi tiếp bước sau; tra nhanh Mục 8 (Bảng xử lý sự cố nhanh) nếu gặp **Sai**.

---

## 0. Tổng quan & kiểm tra phần cứng trước khi cấp nguồn

### 0.1 Danh sách phần cứng tối thiểu GĐ0 & lưu ý đấu nối

| Thành phần | Quy cách chuẩn đã chốt | Lưu ý an toàn bắt buộc |
|---|---|---|
| Máy tính nhúng | **Raspberry Pi 5 (8 GB)** + **Active Cooler** | Bắt buộc gắn Active Cooler; không gắn sẽ hạ xung `2,4 GHz → 1,5 GHz` khi chạy WebGL + âm thanh |
| Nguồn Pi 5 | **27 W USB-C PD (`5 V / 5 A`)** chính hãng | Không dùng sạc điện thoại yếu (< 5 A) khiến Pi báo sụt áp và cắt dòng USB |
| Thẻ nhớ | **microSD 64 GB** (`A1 / C10 / U1`) | Đọc/ghi tốt; gắn khớp khe dưới đáy Pi (`-1,45 mm` so với PCB) |
| Màn hình dọc | **DFR1262 AMOLED `1080×2400 @ 50 Hz`** | Cấp nguồn bằng cáp **micro-USB lõi to `22–24 AWG`** (`~600 mA`), cáp mỏng gây sụt áp nhấp nháy hình; kiểm chiều hình thang Micro-HDMI Pi 5 (**cạnh rộng `5,84 mm` quay lên**, cạnh vát `4,56 mm` quay xuống PCB) |
| Mic + Mạch loa | **ReSpeaker XVF3800 USB (`2886:001a`, không XIAO)** | Cắm cổng USB Pi 5 (`UAC 2.0`) |
| Loa cốc | **Loa `4 Ω 3 W` (`Ø50 mm`)** | Cắm **thẳng vào cổng JST PH 2,0 mm (`B2B-PH-SM4-TB`)** cắm đứng mặt đáy bo XVF3800 (`LM48511` chịu `5,4 W @ 4 Ω`). **Không** nối vào cổng HDMI hay jack 3,5 mm của Pi để giữ khử vọng phần cứng (`hardware_aec`). Nếu từng thử nghiệm `PAM8403`, tuyệt đối không nối `OUTL−`/`OUTR−` xuống `GND` |
| LED vòng *(Đợt 3, tuỳ chọn)* | **LOLIN32 Lite (ESP32 4 MB, không PSRAM)** + **`20 × WS2812B`** | LOLIN32 Lite **không có chân `5V/VBUS` trên header**: cấp nguồn qua **Micro-USB**; dữ liệu LED vào **`GPIO16`** (+ trở `330 Ω` nối tiếp nếu dây dài); nguồn `5 V` LED trích tách hợp dòng (`ABL 500 mA`) và nối chung `GND` |
| Nút tắt mic đế cốc *(M34)* | **Nút nhấn nhả PBS-11B** (JST XH 2 chân) | Nối trực tiếp giữa **chân 11 (`GPIO17`)** và **chân 9 (`GND`)** trên header 40 chân của Pi 5; dùng điện trở kéo lên nội (`Bias::PullUp`), bấm thì kéo về `GND`. **Không** nối vào chân `5V` hoặc `3V3` |

### 0.2 Kiểm tra lần bật nguồn đầu tiên

Nối màn hình DFR1262, XVF3800 (đã cắm sẵn loa JST PH 2,0 mm), bàn phím/chuột tạm (hoặc SSH), rồi cắm nguồn 27 W:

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
   - *Operating System:* **Raspberry Pi OS (64-bit)** *(bản Desktop, Debian **Trixie** — bản mặc định của Pi Imager, đã chốt ở `QD-PI-0812`, dùng Wayland `labwc`; bộ cài cũng giữ tương thích **Bookworm**)*
   - *Storage:* Thẻ microSD 64 GB
2. Bấm **Edit Settings** (*OS Customisation*):
   - **Hostname:** `lyra-cup`
   - **Username / Password:** tạo tài khoản (ví dụ `pi` hoặc `duong`), nhớ kỹ để SSH.
   - **Configure wireless LAN:** nhập SSID + mật khẩu Wi-Fi cùng LAN với máy Windows chạy LIVA (ưu tiên băng tần **5 GHz**, **tắt AP Isolation / Client Isolation** trên router nếu có); **Wireless LAN country:** `VN`.
   - **Services:** bật **Enable SSH** (*Use password authentication* hoặc public key).
   - **Time zone / Keyboard:** `Asia/Ho_Chi_Minh`.
3. Tìm địa chỉ `<IP_WINDOWS_LIVA>` trên máy Windows chạy LIVA (mở PowerShell/Command Prompt trên Windows chạy `ipconfig`, lấy dòng `IPv4 Address` của card **Wi-Fi** hoặc **Ethernet** thật đang nối LAN — bỏ qua các card ảo `vEthernet` của WSL/Docker).
4. Sau khi Pi boot vào Desktop lần đầu, bật **Desktop Auto-login** (cần cho `liva-cup-kiosk.desktop` tự mở khi khởi động lại):
   ```bash
   sudo raspi-config
   # Chọn: 1 System Options -> S5 Boot / Auto Login -> B4 Desktop Autologin -> Finish -> Reboot
   ```
5. Cập nhật hệ thống tối thiểu và cài công cụ kiểm thử nếu thiếu (`curl`, `alsa-utils`, `wlr-randr`, `kanshi`, `netcat-openbsd`, `chromium`; ảnh Trixie Desktop flash ngày 09/12/2026 không có sẵn Chromium):
   ```bash
   sudo apt-get update && sudo apt-get install -y curl alsa-utils wlr-randr kanshi netcat-openbsd chromium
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
    - `VERSION_CODENAME=trixie` *(bản chọn chính thức theo `QD-PI-0812`; cũng chấp nhận `VERSION_CODENAME=bookworm`)*
    - `wlan0` có địa chỉ `inet <IPv4_PI>/...`
    - `nmcli` hiện `yes:<TEN_WIFI>:<SIGNAL>` (nên ≥ 55)
    - `ping -c 3 <IP_WINDOWS_LIVA>` → `0% packet loss`
    - `vcgencmd get_throttled` → `throttled=0x0`
  - **Sai:** `uname -m` không phải `aarch64` (cài nhầm bản 32-bit); `wlan0` không có IPv4; `ping` 100% packet loss (lấy nhầm IP `vEthernet` trên Windows, sai VLAN/mạng, hoặc router bật AP Isolation).

---

## 2. Xoay màn hình DFR1262 `180°` trên Wayland `labwc`

- DFR1262 tự nhận EDID **`2400×1080 @ 50 Hz`** qua micro-HDMI → HDMI (**tần số `60 Hz` không được hỗ trợ chuẩn**). **Không** cần chỉnh `/boot/firmware/config.txt`, và **không** đặt `rotate=180` trong `cmdline.txt` vì dễ gây lệch/ngược con trỏ trên Wayland.
- Đuôi FPC trong vỏ cốc quay lên `+Z`, nên giao diện trên màn hình cần xoay **`180°`**:

1. Kiểm tra tên cổng hiển thị đang hoạt động (thường là `HDMI-A-1`):
   ```bash
   WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-0}" wlr-randr
   ```
2. Thử xoay `180°` ngay:
   ```bash
   WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-0}" wlr-randr --output HDMI-A-1 --transform 180
   ```
   *(Lưu ý: không dùng `wlr-randr --off` vì `labwc` có thể xáo trộn cửa sổ; nếu cần tắt màn tiết kiệm điện dùng `wlopm`. Nếu tên cổng không phải `HDMI-A-1`, thay đúng tên đó — và nhớ đặt biến `LIVA_CUP_DISPLAY_OUTPUT=<TÊN_CỔNG>` tương ứng cho `liva-cup-kiosk`.)*
3. Cấu hình **`kanshi`** để giữ xoay `180°` ổn định qua mọi lần cắm/rút hoặc khởi động lại:
   ```bash
   mkdir -p ~/.config/kanshi
   cat > ~/.config/kanshi/config <<'EOF'
   profile {
     output HDMI-A-1 transform 180
   }
   EOF
   # Lưu ý: giữ mặc định không ép cứng chuỗi `mode` để khớp mọi biến thể EDID (2400x1080 hoặc 1080x2400 @ 50 Hz);
   # chỉ thêm `mode <CHUỖI_TỪ_wlr-randr>` khi cần ghim độ phân giải cụ thể.
   ```
   Đảm bảo `kanshi` chạy khi `labwc` khởi động (`~/.config/labwc/autostart` thêm `kanshi &` nếu chưa có). Ngoài ra `kiosk-autostart.sh` cũng gọi `wlr-randr --output "${LIVA_CUP_DISPLAY_OUTPUT:-HDMI-A-1}" --transform 180` trước khi mở Chromium.

- **Kiểm tra đúng / sai:**
  ```bash
  WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-0}" wlr-randr | grep -E 'HDMI|Enabled|Modes|current|Transform'
  ```
  - **Đúng:** Có `HDMI-A-1`, `Enabled: yes`, mode hiện tại `2400x1080` hoặc `1080x2400` ở `50.000 Hz` (`current`), và `Transform: 180`; ảnh Desktop trên mặt kính cốc dựng đứng đúng chiều.
  - **Sai:** `Transform: normal` (chữ/ảnh bị lộn ngược); ép `60 Hz` gây tắt hình hoặc nhấp nháy; `wlr-randr` báo không có Wayland display (chưa đăng nhập Desktop Auto-login hoặc thiếu `WAYLAND_DISPLAY`).

---

## 3. Kiểm tra âm thanh song công qua ReSpeaker XVF3800 USB

Chip XMOS trên ReSpeaker XVF3800 gom cả **4 micro** lẫn **kênh phát loa LM48511** qua **cùng 1 thiết bị USB UAC 2.0 (`2886:001a`)**, đảm bảo đồng bộ đồng hồ tuyệt đối và chạy khử vọng phần cứng **`hardware_aec`** ngay trên bo mic. Nếu Pi lỡ chọn ngõ ra mặc định là HDMI (`vc4hdmi`) hoặc onboard, `hardware_aec` sẽ mất tín hiệu tham chiếu và LIVA bị vọng tiếng.

1. Cắm ReSpeaker XVF3800 (đã cắm loa `4 Ω 3 W` vào cổng JST PH 2,0 mm `B2B-PH-SM4-TB`) vào cổng USB của Pi 5.
2. Kiểm tra USB và danh sách thiết bị PipeWire/WirePlumber:
   ```bash
   lsusb | grep -i '2886:001a'
   wpctl status
   ```
3. **Tự động đặt ReSpeaker XVF3800 làm Sink & Source mặc định (WirePlumber `0.5.x` trên Trixie & `0.4.x` trên Bookworm):**
   - `install.sh` (Bước 4) tự đọc phiên bản `wireplumber --version` và cài đúng định dạng:
     - **Pi OS Trixie (`wireplumber 0.5.x`, đường chính):** cài quy tắc SPA-JSON `/etc/wireplumber/wireplumber.conf.d/51-liva-xvf3800-default.conf` (gỡ tệp `.lua` cũ nếu nâng cấp từ Bookworm).
     - **Pi OS Bookworm (`wireplumber 0.4.x`):** cài quy tắc Lua `/etc/wireplumber/main.lua.d/51-liva-xvf3800-default.lua`.
     - Cả hai bản cùng nâng `priority.session` / `priority.driver` cho ReSpeaker XVF3800 (`2500` cho Audio Sink, `3000` cho Audio Source — cao hơn mức mặc định `1009`/`2009` trong `alsa.lua`, thắng cổng HDMI `vc4hdmi`).
   - *Lưu ý hiện trạng:* cả hai tệp quy tắc đã kiểm nạp và đối khớp bằng `wpexec` trong container `debian:trixie` (`wireplumber 0.5.8`) và `debian:bookworm` (`wireplumber 0.4.13`) `arm64`, **chưa chạy trên Pi 5 thật**.
   - Sau khi cài (hoặc nếu trước đó từng chọn nhầm HDMI), tải lại WirePlumber và xoá lựa chọn mặc định cũ đã lưu:
     ```bash
     wpctl clear-default
     systemctl --user restart wireplumber
     ```
   - *(Dự phòng thủ công)*: tìm ID của `reSpeaker XVF3800` trong `wpctl status` và đặt trực tiếp:
     ```bash
     wpctl set-default <SINK_ID_XVF3800>
     wpctl set-default <SOURCE_ID_XVF3800>
     ```
4. *(Tham chiếu nâng cao)* Nếu cần kiểm tra nút Mute cứng (`X1D09` / LED đỏ `X0D30`) hoặc đọc thanh ghi mức khuếch đại/AEC, dùng công cụ `host_control/rpi_64bit/xvf_host` của Seeed. Firmware USB **`16 kHz` (`16k6ch`)** khớp trực tiếp đường thu âm 16 kHz của LIVA (không cần resample); với PipeWire chia sẻ giữa Chromium và cầu nối, giữ rate sạch (`16000` / `48000`).

- **Kiểm tra đúng / sai (tại bước này dùng công cụ sẵn có trên Pi OS; sau Bước 4.2 sẽ xác nhận thêm bằng `/usr/local/bin/liva-cup-check-audio`):**
  1. Kiểm tra thiết bị mặc định hiện tại của PipeWire/ALSA:
     ```bash
     lsusb | grep -i '2886:001a'
     wpctl inspect @DEFAULT_AUDIO_SINK@ | grep -E 'node\.(description|name)|alsa\.card_name'
     arecord -l | grep -i xvf3800
     aplay -l | grep -i xvf3800
     ```
     - **Đúng:** Thấy thiết bị USB `2886:001a`; `wpctl inspect @DEFAULT_AUDIO_SINK@` in tên chứa `reSpeaker XVF3800` (tuyệt đối **không** phải `vc4hdmi` / `hdmi` / `bcm2835`); cả `arecord -l` và `aplay -l` đều liệt kê `reSpeaker XVF3800`.
     - **Sai:** Sink mặc định đang là `vc4hdmi`/`hdmi` hoặc không thấy XVF3800 → kiểm tra lại dây USB và chạy `wpctl set-default <SINK_ID_XVF3800>`.
  2. Thử thu và phát trực tiếp 3 giây bằng tiếng nói thật *(ưu tiên `-D default` qua PipeWire; nếu chạy trực tiếp thiết bị `hw:` bị lỗi số kênh/tốc độ mẫu thì giữ nguyên `-D default`)*:
     ```bash
     arecord -D default -f S16_LE -r 16000 -c 1 -d 3 /tmp/xvf_test.wav && aplay -D default /tmp/xvf_test.wav && rm -f /tmp/xvf_test.wav
     ```
     - **Đúng:** Thu xong phát lại rõ tiếng qua loa cốc `4 Ω 3 W`, không rè/câm.
     - **Sai:** Không có âm thanh phát ra (kiểm tra nút Mute LED đỏ trên bo mic XVF3800 hoặc giắc JST `PHR-2` đã cắm sát chân chưa).

---

## 4. Build, chép và cài đặt gói `deploy/cup/` lên Pi 5

### 4.1 Chuẩn bị trên máy phát triển (Mac Apple Silicon hoặc Linux có Docker `arm64`)

Trong bản checkout sạch của repo LIVA (đảm bảo code từ nhánh đã có đầy đủ server Body Link ở LIVA Core; dùng một thư mục/worktree sạch khi build):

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

*(Ghi chú: `install.sh` tự tạo user hệ thống `liva`, đặt quyền `/var/lib/liva-cup-bridge` thành `0700`, chép web tĩnh vào `/opt/liva-cup/web`, cài `liva-cup-bridge.service`, `liva-cup-kiosk.desktop`, `/usr/local/bin/liva-cup-kiosk`, `/usr/local/bin/liva-cup-check-audio` và `/usr/local/bin/liva-cup-selftest`, rồi bật dịch vụ systemd. Có thể chạy lại lần 2 để kiểm tính idempotent mà không làm mất dữ liệu ghép đôi.)*

- **Kiểm tra đúng / sai (trên Pi 5):**
  ```bash
  systemctl is-active liva-cup-bridge.service
  systemd-analyze verify /etc/systemd/system/liva-cup-bridge.service
  sudo stat -c '%a %U:%G %n' /var/lib/liva-cup-bridge /var/lib/liva-cup-bridge/session.token
  sudo ss -tlnp | grep 9444
  curl -fsS http://127.0.0.1:9444/cup.html | grep -q 'name="liva-cup-token"' && echo "HTML_TOKEN_OK"
  /usr/local/bin/liva-cup-kiosk --dry-run
  /usr/local/bin/liva-cup-check-audio
  /usr/local/bin/liva-cup-selftest
  ```
  - **Đúng:**
    - `systemctl is-active` → `active`
    - `systemd-analyze verify` → exit `0`
    - `stat`: `/var/lib/liva-cup-bridge` quyền **`700 liva:liva`**; `session.token` quyền **`600 liva:liva`**
    - `sudo ss -tlnp | grep 9444` → chỉ nghe trên **`127.0.0.1:9444`** kèm tên tiến trình `liva-cup-bridge` (tuyệt đối không lộ `0.0.0.0:9444`)
    - `curl` → in `HTML_TOKEN_OK`
    - `liva-cup-kiosk --dry-run` → exit `0`, in lệnh `wlr-randr`, `curl`, `chromium --kiosk`
    - `/usr/local/bin/liva-cup-check-audio` → exit **`0`**, in đúng stdout của script:
      ```text
      [OK] Âm thanh Pi đạt chuẩn QD-CUP-SPEAKER:
        - Playback mặc định (USB): <...reSpeaker XVF3800...>
        - Capture XVF3800 USB    : đã phát hiện
      ```
  - **Sai:** Dịch vụ `failed`/`activating`; `0.0.0.0:9444`; thiếu `<meta name="liva-cup-token">`; hoặc `liva-cup-check-audio` exit `1` (`SAI chuẩn QD-CUP-SPEAKER`) → kiểm `sudo journalctl -u liva-cup-bridge -n 50 --no-pager` hoặc `wpctl set-default`.

### 4.3 Tự kiểm phần cứng 7 bước cho ngày lắp ráp (`liva-cup-selftest`, M39)

Sau khi đấu xong màn hình, XVF3800, nút tắt mic (và WLED nếu có), chạy một lệnh duy nhất để kiểm toàn bộ 7 hạng mục trước khi đóng vỏ cốc:

```bash
# Chạy tương tác (có phát bíp 1s, hỏi c/k, chờ bấm nút trong 15s):
/usr/local/bin/liva-cup-selftest

# Kèm kiểm vòng LED WLED (đỏ -> xanh lá -> xanh dương, mỗi màu 1s):
/usr/local/bin/liva-cup-selftest --wled-url http://<IPv4_TINH_ESP32>

# Chạy tự động không tương tác (CI / container: các câu hỏi c/k chuyển thành SKIP):
/usr/local/bin/liva-cup-selftest --non-interactive

# Chạy bật Pi sớm với màn HDMI thường xoay dọc 90° (chưa có mic XVF3800, nút GPIO17, LED WLED):
/usr/local/bin/liva-cup-selftest --display-transform 90 --skip-audio --skip-button --skip-led
```

Bảy bước kiểm (mỗi bước in `PASS`, `FAIL` hoặc `SKIP` kèm dòng `Cách sửa:`):
1. **Màn hình:** `wlr-randr` thấy cổng (`HDMI-A-1`) đang bật với `Transform: 180`.
2. **Âm thanh:** gọi lại `liva-cup-check-audio`, phát tiếng bíp 1 giây qua loa XVF3800 (hỏi `c/k`), thu micro 3 giây và in mức `dBFS` (`FAIL` nếu im hoàn toàn).
3. **Nút tắt mic trên đế:** hướng dẫn bấm nút trong 15 giây, đọc cạnh xuống bằng `gpiomon` (`--gpio-chip` / `--gpio-line`, mặc định `gpiochip0` line `17`; nếu `liva-cup-bridge` đang giữ chân GPIO thì tạm dừng dịch vụ trước khi chạy bước 3).
4. **LED vòng WLED:** chỉ chạy khi có `--wled-url` / `LIVA_CUP_WLED_URL` (ngược lại `SKIP`), chỉ chấp nhận IPv4 RFC1918 hoặc tên `*.local` đã phân giải toàn bộ sang RFC1918 kèm `--resolve` cho `curl` (từ chối `localhost`/`127.0.0.1` ở chế độ thường; chỉ mở bằng `--allow-loopback-for-test` khi kiểm thử), bật lần lượt đỏ, xanh lá, xanh dương mỗi màu 1 giây và hỏi `c/k`.
5. **Camera:** chạy `rpicam-hello --list-cameras` (**chỉ liệt kê, không bao giờ chụp ảnh**).
6. **Nhiệt độ và nguồn:** đọc `vcgencmd measure_temp` (`< 80°C`) và `vcgencmd get_throttled` (bắt buộc `throttled=0x0`; khác `0x0` là `FAIL` và thoát khác `0`).
7. **Cầu nối:** gọi `liva-cup-bridge --health` (chỉ đọc, không in bí mật; khi chạy `selftest` bằng `sudo`/root, script tự hạ quyền sang user `liva` qua `runuser` và fail-closed nếu thiếu user `liva`). *(Lưu ý: nếu chạy `liva-cup-selftest` bằng tài khoản desktop không có `sudo`, thư mục `/var/lib/liva-cup-bridge` quyền `0700 liva:liva` sẽ không đọc được nên bước 7 báo `paired: no`; để kiểm luôn trạng thái ghép đôi hãy chạy bằng `sudo /usr/local/bin/liva-cup-selftest` hoặc `sudo -u liva /usr/local/bin/liva-cup-bridge --health --state-dir /var/lib/liva-cup-bridge`.)*

- **Kiểm tra đúng / sai:**
  - **Đúng:** Đủ 7 bước in `PASS` hoặc `SKIP`, dòng cuối `[OK] Đủ 7/7 bước hoàn tất (không có FAIL).`, mã thoát `0`.
  - **Sai:** Bất kỳ bước nào in `[FAIL]` (ví dụ `throttled=0x50005`, mic im hoàn toàn, hay `Transform: normal`), mã thoát `1` → làm theo dòng `Cách sửa:` ngay bên dưới bước đó rồi chạy lại.

### 4.4 Cập nhật từ xa & quay lui an toàn (`deploy/cup/update.sh`, M40)

Từ lần cập nhật thứ hai trở đi (chạy trên macOS, Linux hoặc Windows **Git Bash**), không cần chép tay từng file lên Pi — dùng `deploy/cup/update.sh` (tự dùng SSH agent hoặc khoá SSH của bạn, tuyệt đối không lưu mật khẩu hay khoá trong script):

```bash
# Đẩy bản mới (binary arm64 + gói web) lên Pi 5, tự kiểm SHA-256 và --health trong 30 giây:
./deploy/cup/update.sh \
  --host lyra-cup.local \
  --user liva-admin \
  --bin /tmp/cup-arm64-out/liva-cup-bridge \
  --web-dir ./liva-ui/dist
```

*(Thay `--user liva-admin` bằng tài khoản SSH thực tế trên Pi như `pi` hoặc `duong` có quyền `sudo` không cần mật khẩu, và truyền thêm `--identity ~/.ssh/<key>` nếu không dùng SSH agent.)*

Trình tự tự động trên Pi:
1. Chép binary và gói web nén kèm bảng `SHA256SUMS` vào thư mục tạm `/tmp/liva-cup-update.*` qua `scp`.
2. Xác minh `sha256sum -c SHA256SUMS` và kiểm có `cup.html` trước khi đụng vào hệ thống.
3. Sao lưu bản đang chạy sang `/usr/local/bin/liva-cup-bridge.prev` và `/opt/liva-cup/web.prev`.
4. Thay bản mới, khởi động lại `liva-cup-bridge.service` (giữ nguyên `/var/lib/liva-cup-bridge`).
5. Chờ dịch vụ `active` và `liva-cup-bridge --health` (chạy dưới user `liva`, fail-closed nếu thiếu user `liva`, không bao giờ chạy `--health` bằng `root`) ổn định trong tối đa **30 giây**; nếu không đạt, **tự động khôi phục `.prev`**, khởi động lại bản cũ và thoát mã `1`.

Khi cần quay lui thủ công về bản `.prev` trước đó:

```bash
./deploy/cup/update.sh --host lyra-cup.local --user liva-admin --rollback
```

- **Kiểm tra đúng / sai:**
  - **Đúng:** Lệnh in `[OK] Cập nhật LIVA Cup Bridge thành công` (hoặc `[OK] Quay lui thủ công thành công`) kèm báo cáo `--health` bản mới/bản cũ và thoát mã `0`; quyền `/var/lib/liva-cup-bridge` không đổi (`700 liva:liva`).
  - **Sai:** Bản mới lỗi → script in `[warn] Đã tự động quay lui thành công` và thoát mã `1` (Pi vẫn chạy ổn định ở bản cũ). Nếu báo thiếu quyền `sudo NOPASSWD`, cấu hình sudoers cho tài khoản SSH hoặc chạy `--user` quản trị.

---

## 5. Ghép đôi SPAKE2 (TLS 1.3 mTLS) với LIVA trên máy Windows

> **Điều kiện tiên quyết:** Bản LIVA chạy trên máy Windows phải là bản đã bật/gộp máy chủ Body Link (`LIVA_CUP_ENABLE` / `cup:pair_start` / `cup:status`).

Kiến trúc cốc áp dụng mô hình outbound duy nhất (`10-body-link-spec.md`): **chỉ Pi 5 chủ động nối ra** cổng TCP `9443` trên máy Windows LIVA (mạng `Private`), xác thực lẫn nhau bằng chứng chỉ tự ký + ghim dấu vân tay SHA-256 qua SPAKE2 2 vòng.

### 5.1 Chuẩn bị phía máy Windows LIVA
1. Đảm bảo kết nối mạng trên máy Windows đang đặt là **Private** (kiểm bằng `Get-NetConnectionProfile`; không dùng profile *Public*).
2. Mở cổng inbound **TCP `9443`** trong Windows Defender Firewall chỉ cho profile `Private` (khi chạy trên Windows với `LIVA_CUP_BIND=lan:9443`, `WinFirewallGuard` tự hiện hộp thoại UAC 1 lần để tạo quy tắc `LIVA Body Link (Private LAN)` khoá theo đường dẫn `.exe` hiện tại và `remoteip=localsubnet`; kiểm chỉ-đọc bằng `netsh advfirewall firewall show rule name="LIVA Body Link (Private LAN)" verbose`).
3. Bật server Body Link bằng cấu hình / biến môi trường trước khi khởi động LIVA (lấy `<IP_WINDOWS_LIVA>` bằng `ipconfig` trên card Wi-Fi/Ethernet thật):
   ```powershell
   $env:LIVA_CUP_ENABLE = "1"
   # Dùng "lan:9443" để tự dò 1 card Private; nếu máy có >= 2 card Private thì đặt rõ "<IP_WINDOWS_LIVA>:9443":
   $env:LIVA_CUP_BIND = "lan:9443"
   # Tuỳ chọn khi bind lan:9443 / IP rõ để ấn định host trong mã QR ghép đôi:
   $env:LIVA_CUP_ADVERTISE_HOST = "<IP_WINDOWS_LIVA>"
   ```
   *(Cảnh báo kỹ thuật: server Body Link mặc định tắt khi không đặt `LIVA_CUP_ENABLE=1`, và mặc định chỉ bind loopback `127.0.0.1:9443` nếu bỏ trống `LIVA_CUP_BIND`. Trên Windows, chính sách an toàn Private-only **từ chối `0.0.0.0:9443` (fail-closed)** để tránh lộ cổng ra mạng Public — luôn dùng `lan:9443` hoặc `<IP_WINDOWS_LIVA>:9443`. Chỉ trên hệ điều hành ngoài Windows mới có thể bind `0.0.0.0:9443`, và khi đó bắt buộc đặt `LIVA_CUP_ADVERTISE_HOST`.)*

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
  - **Sai:** `nc` timeout/refused (lỗi Windows Firewall, sai IP LAN hoặc chưa đặt `LIVA_CUP_ENABLE=1` + `LIVA_CUP_BIND=0.0.0.0:9443`); báo `không thể quảng bá địa chỉ không xác định '0.0.0.0'` (chưa đặt `LIVA_CUP_ADVERTISE_HOST`); báo `ErrPairLocked` (nhập sai mã 6 số hoặc quá TTL — gọi lại `cup:pair_start` để lấy mã mới); thiếu `paired_server.json`.

---

## 6. (Tuỳ chọn Đợt 3) Cấu hình ESP32 WLED & vòng `20 × WS2812B`

> **Điều kiện tiên quyết:** Bản binary `liva-cup-bridge` cài trên Pi 5 phải hỗ trợ cờ WLED/MCP. **Bắt buộc chạy lệnh kiểm tra trước khi tạo drop-in `wled.conf`** để tránh làm dịch vụ crash-loop vì tham số không tồn tại:
> ```bash
> /usr/local/bin/liva-cup-bridge --help | grep -q -- '--wled-url' && echo "WLED_SUPPORTED" || echo "CHUA_CO_WLED_BO_QUA_BUOC_6"
> ```
> Nếu in `CHUA_CO_WLED_BO_QUA_BUOC_6`, dừng Mục 6 tại đây và đi tiếp Mục 7 cho tới khi cập nhật binary cầu nối mới hơn.

1. **Nạp firmware WLED lên LOLIN32 Lite:**
   - Tải bản **`WLED_16.0.1_ESP32.bin`** (`WLED_x.x.x_ESP32.bin` bản thường 4 MB; **không** dùng `_WROVER.bin`).
   - Nạp qua cổng Micro-USB (`CH340G`, `115200` / `460800 bps`). Bo không có nút `BOOT` cứng: nếu không tự vào bootloader, nối tạm chân `GPIO0` xuống `G` trong lúc nhấn `RST`.
2. **Đấu nối & cấu hình WLED UI:**
   - Nối chân dữ liệu LED vào **`GPIO16`** (+ trở `330 Ω` nối tiếp nếu dây dài). Nguồn `5 V` LED trích riêng từ đường 5 V Pi/USB, nối chung `GND`.
   - Vào trang web WLED (*Config → LED Preferences*):
     - *Length:* **`20`**
     - *Data GPIO:* **`16`**
     - **Automatic Brightness Limiter (ABL):** bật cứng **`500 mA`** để 20 bóng không quá dòng USB (`20` bóng trắng tối đa không ABL ăn `~1,2 A`).
3. **Ghim IPv4 tĩnh + drop-in systemd cho `liva-cup-bridge` (tránh bẫy mDNS `fe80::`):**
   - Đặt **DHCP Reservation (IPv4 tĩnh)** cho địa chỉ MAC của ESP32 trên router Wi-Fi (ví dụ `192.168.1.55`).
   - **Lý do kỹ thuật:** Lớp chống SSRF trong `liva-cup-bridge` từ chối an toàn các dải link-local (`169.254.0.0/16` và `fe80::/10`). Nếu cấu hình `--wled-url http://wled-lyra.local` mà mDNS trong mạng LAN phân giải tên `.local` ra IPv6 link-local `fe80::`, kết nối tới WLED sẽ bị từ chối và tool `cup_set_led` báo lỗi. Đặt IPv4 tĩnh tránh hoàn toàn bẫy này.
   - Sau khi lệnh kiểm `--help` ở đầu Mục 6 in `WLED_SUPPORTED`, tạo systemd drop-in để truyền `--wled-url` và `--wled-max-brightness 128` (cầu nối luôn kẹp trần độ sáng `≤ 128`):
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
  systemctl is-active liva-cup-bridge.service
  systemctl cat liva-cup-bridge.service | grep wled
  ```
  - **Đúng:** `/json/info` trả JSON hợp lệ (`"ver":"0.16..."` / `"leds":{"count":20,...}`); `liva-cup-bridge.service` vẫn `active`; `ExecStart` dùng `--wled-url http://<IPv4_TINH_ESP32>` (không dính `fe80::`) và `--wled-max-brightness 128`; gọi `cup_set_led` từ LIVA đổi màu vòng LED mượt không làm Pi sụt áp.
  - **Sai:** Dịch vụ `failed` sau khi thêm drop-in (do binary chưa hỗ trợ `--wled-url` → xoá `wled.conf` rồi `systemctl daemon-reload && systemctl restart liva-cup-bridge.service`); `getent ahosts` chỉ ra `fe80::...`; `/json/info` timeout; hoặc bật LED sáng trắng làm `vcgencmd get_throttled` nhảy khác `0x0` (kiểm lại ABL `500 mA` trong WLED).

---

## 6b. Đấu nút tắt mic phần mềm trên đế cốc (`GPIO17`, M34)

Vì không có đường phần mềm nào bấm hộ nút Mute cứng trên bo mạch XVF3800, nút nhấn nhả **PBS-11B** trên đế cốc dùng để tắt/mở mic ngay tại cầu nối `liva-cup-bridge`: khi tắt, cầu nối chặn 100% khung `MIC_IN` trước khi ra TLS, lưu bền trạng thái vào `/var/lib/liva-cup-bridge/mic_mute_state.json` (`0600`), báo lên `cup.html` (*"Mic đang tắt"*) và chuyển vòng LED WLED (nếu cấu hình) sang màu đỏ tĩnh (`muted`).

1. **Đấu dây (khi đã rút nguồn Pi 5):**
   - Nối một chân của nút **PBS-11B** vào **chân vật lý 11 (`GPIO17`)** trên header 40 chân của Raspberry Pi 5.
   - Nối chân còn lại vào **chân vật lý 9 (`GND`)**.
   - Không cần điện trở ngoài (`liva-cup-bridge` bật pull-up nội `Bias::PullUp`; bấm nút sẽ kéo chân về `GND`).
2. **Thử phần cứng trước khi bật dịch vụ bằng `gpiod` (`gpiodetect`, `gpioget`, `gpiomon`):**
   > *Lưu ý hiện trạng:* cú pháp `libgpiod` v2 (`gpiod 2.2.1` trên Trixie) và v1.6 (`gpiod 1.6.3` trên Bookworm) đã kiểm tra đối chiếu trong container `arm64`, **chưa chạy trực tiếp với nút PBS-11B trên Raspberry Pi 5 thật** (kiểm phiên bản bằng `gpiomon --version`; `selftest.sh` tự chọn đúng cú pháp theo phiên bản `gpiomon`).
   - **Trên Pi OS Trixie (`libgpiod` v2 — đường chính, không còn lệnh `gpiofind`):**
     ```bash
     sudo apt-get install -y gpiod
     gpiodetect
     # Tìm chip chứa line GPIO17 (trên Pi 5 thường là pinctrl-rp1 ở gpiochip0 hoặc gpiochip4):
     gpioinfo | grep -B 2 -E 'GPIO17|gpiochip'
     CHIP=gpiochip0   # thay bằng gpiochip4 nếu gpioinfo chỉ ra chip đó

     # Đọc trạng thái lúc nhả (1 = active nhờ pull-up) và lúc giữ nút (0 = inactive):
     gpioget -c "$CHIP" --bias=pull-up --numeric 17
     # (hoặc trực tiếp theo tên line nếu kernel gắn tên GPIO17: gpioget --bias=pull-up --numeric GPIO17)

     # Theo dõi cạnh nhấn nút trực tiếp (nhấn Ctrl+C để dừng):
     gpiomon -c "$CHIP" --bias=pull-up --edges=falling 17
     ```
   - **Trên Pi OS Bookworm (`libgpiod` v1.6):**
     ```bash
     sudo apt-get install -y gpiod
     gpiodetect
     CHIP=$(gpiofind GPIO17 | awk '{print $1}')
     echo "Chip chứa GPIO17: ${CHIP:-gpiochip0}"

     # Đọc trạng thái lúc nhả (phải ra 1) và lúc giữ nút (phải ra 0):
     gpioget --bias=pull-up "${CHIP:-gpiochip0}" 17

     # Theo dõi cạnh trực tiếp khi bấm/nhả nút (nhấn Ctrl+C để dừng):
     gpiomon --bias=pull-up --falling-edge "${CHIP:-gpiochip0}" 17
     ```
3. **Kích hoạt cờ `--mute-button-gpio 17` qua drop-in systemd:**
   - `install.sh` đã tự thêm tài khoản `liva` vào nhóm `gpio` (`id -nG liva` có `gpio`).
   - Kiểm tra binary hỗ trợ cờ mới, rồi cài drop-in mẫu `deploy/cup/mute-button.conf.example`:
     ```bash
     /usr/local/bin/liva-cup-bridge --help | grep -q -- '--mute-button-gpio' && echo "MUTE_GPIO_SUPPORTED"
     sudo mkdir -p /etc/systemd/system/liva-cup-bridge.service.d
     sudo cp ~/cup-stage/cup/mute-button.conf.example /etc/systemd/system/liva-cup-bridge.service.d/mute-button.conf
     sudo systemctl daemon-reload
     sudo systemctl restart liva-cup-bridge.service
     ```
   - *(Lưu ý: nếu bạn đang dùng đồng thời `wled.conf` ở Mục 6, hãy gộp cả `--wled-url ... --wled-max-brightness 128` và `--mute-button-gpio 17` vào chung một tệp drop-in để hai dòng `ExecStart=` không ghi đè nhau.)*

- **Kiểm tra đúng / sai:**
  ```bash
  id -nG liva | tr ' ' '\n' | grep -qx gpio && echo "GPIO_GROUP_OK"
  systemctl is-active liva-cup-bridge.service
  sudo stat -c '%a %U:%G %n' /var/lib/liva-cup-bridge/mic_mute_state.json
  ```
  - **Đúng:** `gpioget --bias=pull-up` trả `1` khi nhả và `0` khi giữ nút; `gpiomon` in sự kiện `FALLING EDGE` mỗi lần bấm; `id -nG liva` có `gpio`; bấm nút trên đế làm màn hình `cup.html` hiện biểu ngữ đỏ **"Mic đang tắt"**, vòng LED WLED (nếu có) chuyển đỏ tĩnh, tệp `mic_mute_state.json` có quyền `600 liva:liva`, và trạng thái tắt mic vẫn giữ sau `sudo systemctl restart liva-cup-bridge.service`.
  - **Sai:** `gpioget` luôn trả `0` (đấu nhầm sang nút thường đóng NC hoặc chập GND); `journalctl -u liva-cup-bridge` báo `Permission denied` trên `/dev/gpiochip*` (thiếu nhóm `gpio` → chạy lại `install.sh` hoặc `sudo usermod -aG gpio liva && sudo systemctl restart liva-cup-bridge.service`); không tìm thấy `GPIO17` trên chip mặc định (truyền thêm `--mute-button-chip /dev/gpiochip4`).

---

## 7. Đo chuẩn GĐ0 trên phần cứng thật: FPS WebGL, RAM, CPU và nhiệt độ

Trước khi nghiệm thu vỏ & phần mềm GĐ0, đo thực nghiệm khi Chromium kiosk chạy thật `cup.html` (VRM 3D toàn màn `1080×2400 @ 50 Hz`) trong **30 phút** liên tục kèm vài lượt hỏi đáp qua XVF3800:

1. **Kiểm tra tăng tốc phần cứng VideoCore VII trong Chromium:**
   - Ở chế độ `--kiosk`, thanh địa chỉ bị ẩn nên không gõ trực tiếp được `chrome://gpu`. Trên máy Desktop Pi 5 (tạm đóng kiosk bằng `Alt+F4` hoặc mở thêm cửa sổ thường trong Terminal Desktop):
     ```bash
     WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-0}" chromium --ozone-platform=wayland chrome://gpu
     ```
   - Xác nhận mục **WebGL** và **WebGL2** ghi **`Hardware accelerated`** (không rơi về *Software only* / *SwiftShader*), sau đó đóng cửa sổ này và khởi động lại kiosk (`/usr/local/bin/liva-cup-kiosk &` hoặc reboot).
   - Khi cần đo FPS khung hình thực tế, kiểm qua DevTools (*Rendering → Frame Rendering Stats*) khi mở cửa sổ thường hoặc log perf của trang.
2. **Chạy đo bền nhiệt độ, throttle, CPU và RAM 30 phút bằng `deploy/cup/soak.sh` (trên một phiên SSH riêng):**
   > *Lưu ý hiện trạng:* `deploy/cup/soak.sh` đã được kiểm thử trong container Debian Trixie & Bookworm `arm64` với `vcgencmd` giả và `shellcheck`; **chưa chạy trên Pi 5 thật** (chủ dự án chạy lần đầu khi phần cứng về).
   ```bash
   # Mặc định: --minutes 30 --interval 10 (180 mẫu) -> /var/tmp/liva-cup-soak-<YYYYMMDD-HHMMSS>.csv
   ./deploy/cup/soak.sh --minutes 30 --interval 10
   ```
   Script ghi từng dòng CSV gồm `vcgencmd measure_temp`, các bit tách rời của `vcgencmd get_throttled` (`under_voltage`, `arm_freq_capped`, `throttled`, `soft_temp_limit` hiện tại & lịch sử), `%CPU` + `RSS` của `chromium` và `liva-cup-bridge`, cùng RAM trống (`MemAvailable`/`MemFree`), rồi in tóm tắt nhiệt cao nhất, cờ throttle/under-voltage và `p95 %CPU` của từng tiến trình. Có thể thêm `--fail-on-throttle` nếu muốn thoát mã `3` ngay khi có bất kỳ bit throttle/under-voltage nào bật.
3. Kiểm tra thêm lỗi nhân Linux sau 30 phút:
   ```bash
   dmesg -T | grep -iE 'oom|killed process|under-voltage|thermal' | tail -n 20 || true
   ```

- **Kiểm tra đúng / sai (Ghi lại kết quả thực đo vào bảng GĐ0):**

| Hạng mục đo | Tiêu chí **Đúng** | Dấu hiệu **Sai** & cách xử lý |
|---|---|---|
| `chrome://gpu` WebGL/WebGL2 | `Hardware accelerated` | `Software only` / `SwiftShader` → kiểm flag `--ozone-platform=wayland`, thử `LIVA_CUP_USE_ANGLE=gles` hoặc cập nhật hệ điều hành Pi OS Trixie mới nhất |
| FPS VRM `1080×2400 @ 50 Hz` | Ổn định mượt (≥ `24–30 FPS`, không khựng lúc nói/viseme) | `< 20 FPS` → kiểm DPR của canvas (đặt `renderer.setPixelRatio(1)`) |
| Nhiệt SoC (`measure_temp`) | `< 75,0°C` suốt 30 phút | `≥ 80°C` → kiểm tra miếng tản nhiệt & quạt Active Cooler, khe thoát gió đế cốc |
| Xung ARM (`measure_clock arm`) | Giữ ổn định `~2400000000` khi tải, `thr=0x0` | Tụt xuống `1500000000` hoặc `thr != 0x0` → quá nhiệt hoặc sụt áp nguồn 27 W |
| RAM trống (`mem_avail`) & RSS bridge | `mem_avail ≥ 3000 MiB`; `liva-cup-bridge` RSS `< 100 MiB`, không tăng dần (no leak) | `dmesg` có `Out of memory` / RSS bridge tăng tuyến tính → thu log `journalctl` & `free -m` để điều tra |

---

## 8. Bảng xử lý sự cố nhanh (Troubleshooting)

| # | Triệu chứng | Nguyên nhân thường gặp | Lệnh kiểm tra nhanh | Cách xử lý |
|---|---|---|---|---|
| 1 | Màn hình DFR1262 nhấp nháy hoặc tắt khi bật nền sáng | Cáp nguồn micro-USB tiết diện nhỏ gây sụt áp (`~600 mA`), hoặc nguồn Pi yếu | `vcgencmd get_throttled` | Đổi cáp micro-USB lõi **`22–24 AWG`**, cắm nguồn Pi 5 **27 W (5 V / 5 A)** chính hãng |
| 2 | Màn hình không xoay `180°` hoặc tự quay lại `normal` sau khi rút/cắm HDMI | Chưa cấu hình `kanshi`, ép `mode` không khớp EDID thật, hoặc sai tên output (khác `HDMI-A-1`) | `WAYLAND_DISPLAY=wayland-0 wlr-randr` | Kiểm tên output thật; dùng `~/.config/kanshi/config` dạng `output HDMI-A-1 transform 180` và đặt `LIVA_CUP_DISPLAY_OUTPUT=<OUTPUT>` cho `liva-cup-kiosk` |
| 3 | Không có tiếng, tiếng phát ra HDMI/màn hình, hoặc LIVA nghe vọng lại tiếng chính mình | Sink mặc định PipeWire trỏ vào `vc4hdmi` / `bcm2835` thay vì XVF3800 USB, hoặc ấn nhầm nút Mute trên bo mic (LED đỏ) | `/usr/local/bin/liva-cup-check-audio` ; `wpctl status` | Cắm loa vào cổng JST trên **XVF3800**, chạy `wpctl set-default <SINK_ID_XVF3800>`, tắt mute nút trên bo XVF3800 |
| 4 | `cup.html` báo lỗi kết nối cầu nối hoặc HTTP `127.0.0.1:9444` không mở | `liva-cup-bridge.service` chưa chạy, sai quyền `/var/lib/liva-cup-bridge`, hoặc mở sai URL | `systemctl status liva-cup-bridge` ; `sudo ss -tlnp \| grep 9444` ; `sudo journalctl -u liva-cup-bridge -n 50` | Sửa quyền `sudo chown -R liva:liva /var/lib/liva-cup-bridge && sudo chmod 0700 /var/lib/liva-cup-bridge`; kiểm `/opt/liva-cup/web/cup.html`; khởi động lại dịch vụ |
| 5 | Ghép đôi SPAKE2 thất bại (`ErrPairLocked`, từ chối `0.0.0.0`, hoặc timeout) | LIVA chưa bật `LIVA_CUP_ENABLE=1`; đặt nhầm `0.0.0.0:9443` trên Windows hoặc mạng đang `Public`; tường lửa Windows chặn TCP `9443`; nhập sai mã 6 số/hết TTL; AP Isolation | Trên Pi: `nc -zv -w 3 <IP_WIN> 9443` ; Trên Windows: `Get-NetConnectionProfile` | Đặt `LIVA_CUP_BIND=lan:9443` (hoặc `<IP_WIN>:9443`) + `LIVA_CUP_ADVERTISE_HOST=<IP_WIN>`, đổi mạng sang **Private**, mở quy tắc `LIVA Body Link (Private LAN)` trên Windows Firewall, tắt AP Isolation, bấm lại `cup:pair_start` để xin mã mới |
| 6 | Hôm sau bật lại cốc không nối được dù đã ghép đôi | Router đổi IP DHCP của máy Windows LIVA, hoặc chưa giữ cố định `paired_server.json` | `sudo ls -la /var/lib/liva-cup-bridge/` ; `ping <IP_WIN>` | Đặt DHCP reservation cho máy Windows LIVA; nếu IP thay đổi lớn, thực hiện ghép đôi lại (máy Windows giữ vân tay chứng chỉ TLS trừ khi reset `cup_trust.enc`) |
| 7 | Tool `cup_set_led` lỗi hoặc dịch vụ crash-loop sau khi cấu hình WLED | Binary chưa có cờ `--wled-url`; dùng `.local` phân giải ra **`fe80::`** (bị cầu nối chặn an toàn chống SSRF); sai chân `GPIO16`; hoặc ESP32 sập nguồn quá `500 mA` | `/usr/local/bin/liva-cup-bridge --help \| grep -- --wled-url` ; `getent ahosts wled-lyra.local` ; `curl -fsS http://<IP_ESP32>/json/info` | Kiểm binary hỗ trợ `--wled-url` trước (thiếu thì xoá `wled.conf`); đặt IPv4 tĩnh cho ESP32 + `--wled-url http://<IPv4_TINH_ESP32> --wled-max-brightness 128` trong drop-in systemd (Mục 6); bật ABL `500 mA` trong WLED |
| 8 | Chromium giật/tụt FPS hoặc Pi báo quá nhiệt sau vài phút | Quên gắn Active Cooler, tản gió bị bít, hoặc render DPR quá cao trên `1080×2400` | `vcgencmd measure_temp` ; `vcgencmd measure_clock arm` ; `vcgencmd get_throttled` | Gắn chặt Active Cooler (`2,4 GHz` ổn định); kiểm `chrome://gpu` bật GPU VideoCore VII; cân nhắc `pixelRatio=1` nếu nghẽn fill-rate |
| 9 | Muốn gỡ gói hoặc xoá sạch cặp khoá ghép đôi để ghép lại với máy LIVA khác | Cần gỡ cài đặt hoặc xoá trạng thái `cup_identity.json` / `paired_server.json` | `sudo ls -la /var/lib/liva-cup-bridge` | Gỡ giữ pairing: `sudo ~/cup-stage/cup/uninstall.sh`. Xoá sạch để ghép lại từ đầu: `sudo ~/cup-stage/cup/uninstall.sh --purge-state` (cùng `cup:unpair` bên LIVA Windows) |
| 10 | Cần kiểm nhanh toàn bộ tình trạng cốc sau khi lắp ráp hoặc nghi mất kết nối | Ghép đôi, TCP tới LIVA, WLED, mic tắt mềm hoặc sink âm thanh mặc định bị lệch | `sudo -u liva /usr/local/bin/liva-cup-bridge --health --state-dir /var/lib/liva-cup-bridge [--wled-url http://<IP_ESP32>]` | Lệnh chỉ-đọc in phiên bản, ghép đôi, nối LIVA, WLED, `mic_muted`, âm thanh mặc định (không bao giờ in token/chứng chỉ/khoá); đối chiếu mục hỏng với hàng 3–7 ở trên |
| 11 | Cần gom log gửi gỡ lỗi mà không làm lộ token, mã PIN, khoá ghép đôi hay mật khẩu Wi-Fi | Sự cố khó tái hiện trên Pi 5 (âm thanh, màn hình, kết nối, soak nhiệt) | `sudo /usr/local/bin/liva-cup-collect-logs` | Tạo `/var/tmp/liva-cup-logs-<giờ>.tar.gz` (quyền `0600`) gồm `journalctl` 24 giờ, `--health`, `liva-cup-check-audio`, `wpctl status`, `wlr-randr`, CSV soak mới nhất (`<= 20 MiB`), `uname`/OS release; **không bao giờ gom** tệp trong `/var/lib/liva-cup-bridge`, khoá SSH hay cấu hình Wi-Fi, và tự động che mọi token hex/base64 ≥ 32 ký tự, `Bearer …`, mã PIN 6 số, cờ dòng lệnh bí mật cách khoảng trắng (`--password …`, `--token …`, `--api-key …`) và đường dẫn state dir |
| 12 | Cập nhật bản mới bị lỗi, hoặc muốn quay lại bản cầu nối/web trước đó | Binary/web mới lỗi `--health`, hoặc muốn hoàn tác bản cập nhật vừa đẩy | `./deploy/cup/update.sh --host <IP_PI> --user <USER> --rollback` | Nếu bản mới hỏng `--health` trong 30 giây, `update.sh` đã tự quay lui về `.prev`; dùng `--rollback` để quay lui thủ công bất cứ lúc nào |
