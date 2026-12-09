# Hướng Dẫn Bật Pi 5 Sớm Với Màn HDMI Thường (`EARLY-BRINGUP.md`)

> **Tài liệu tự đứng được** cho ngày nhận bộ Raspberry Pi 5 đầu tiên (**08/12/2026**, sớm hơn kế hoạch 10/12) — làm tay từng bước mà không cần agent hỗ trợ.
> - **Hiện trạng kiểm chứng:** Toàn bộ kịch bản cài đặt, quy tắc WirePlumber 0.5/0.4, cầu nối `liva-cup-bridge`, `selftest.sh` và `soak.sh` đã kiểm trong container `debian:trixie` và `debian:bookworm` (`linux/arm64`), **chưa chạy trên Raspberry Pi 5 thật** (phần màn hình HDMI, `chrome://gpu`, FPS VRM, Wi-Fi và nhiệt độ đo lần đầu khi phần cứng về).
> - **Đã có trong tay:** Raspberry Pi 5 (8 GB), **Active Cooler**, nguồn chính hãng **27 W USB-C PD (`5 V / 5 A`)**, cáp **micro-HDMI 1,5 m**, thẻ nhớ **SanDisk Ultra 64 GB A1**, **1 màn hình HDMI thường** (ví dụ `1920×1080 @ 60 Hz`), và **máy Windows chạy LIVA** (cùng máy Mac/Linux có Docker để build gói `arm64` từ `main` mới nhất).
> - **Chưa có (về sau):** màn cốc DFR1262 AMOLED (`1080×2400 @ 50 Hz`), mic + mạch loa **ReSpeaker XVF3800 USB**, loa `4 Ω 3 W`, nút tắt mic **PBS-11B (GPIO17)**, mạch **ESP32 WLED + vòng LED**, vỏ cốc in 3D.
> - **Tài liệu nghiệm thu đầy đủ khi hàng về đủ:** [BRINGUP-CHECKLIST.md](./BRINGUP-CHECKLIST.md) · Sổ tay sự cố: [RUNBOOK.md](./RUNBOOK.md).

**Ngày thực hiện:** `____ / ____ / 2026` · **Tài khoản Pi (`<USER>`):** `____________` · **IP Pi (`lyra-cup`):** `________________` · **IP Windows LIVA:** `________________`

> **Nguyên tắc vàng:** Mỗi bước có 3 phần **Lệnh**, **Kết quả đúng** và **Ô ghi số**. Chỉ sang bước tiếp theo khi bước hiện tại khớp **Kết quả đúng**.

---

## Bước 1. Chuẩn bị thẻ nhớ trên máy tính (Pi Imager — không cần bàn phím cho Pi)

> **Lưu ý phần cứng:** Nếu máy tính (MacBook / PC) không có khe đọc thẻ SD tích hợp, bạn **cần một đầu đọc thẻ microSD gắn cổng USB-C / USB-A**. Nhờ bật SSH và Wi-Fi sẵn trong Pi Imager, bạn **không cần cắm bàn phím hay chuột vào Pi 5**.

### Thao tác trên máy tính
1. Cắm thẻ **SanDisk Ultra 64 GB A1** vào máy tính qua đầu đọc thẻ.
2. Mở **Raspberry Pi Imager** và chọn:
   - *Raspberry Pi Device:* **Raspberry Pi 5**
   - *Operating System:* **Raspberry Pi OS (64-bit)** *(bản Desktop, Debian **Trixie** — bản mặc định của Pi Imager, đã chốt ở `QD-PI-0812`, dùng Wayland `labwc`; cũng tương thích nếu bạn đang dùng sẵn **Bookworm** — không chọn 32-bit, không chọn bản Lite)*
   - *Storage:* thẻ nhớ **64 GB** vừa cắm
3. Bấm **Next** → chọn **Edit Settings** (*OS Customisation*):
   - **Set hostname:** `lyra-cup`
   - **Set username and password:** tạo tài khoản ngắn gọn (ví dụ `duong` hoặc `pi`) và đặt mật khẩu — ghi ngay lên đầu phiếu này.
   - **Configure wireless LAN:** nhập SSID và mật khẩu Wi-Fi băng tần **5 GHz** cùng mạng LAN với máy Windows chạy LIVA; **Wireless LAN country:** `VN`. *(Trên router, đảm bảo đã **tắt AP Isolation / Client Isolation** để Pi và máy Windows nhìn thấy nhau.)*
   - **Set locale settings:** Time zone **`Asia/Ho_Chi_Minh`**; Keyboard layout `us`.
   - Tab **Services:** tick **Enable SSH** (chọn *Use password authentication*, hoặc dán sẵn public key `~/.ssh/id_ed25519.pub` để không cần gõ mật khẩu mỗi lần SSH).
4. Bấm **Save** → **Yes** để ghi thẻ nhớ, chờ Imager xác minh xong rồi rút thẻ an toàn.

### Kết quả đúng
- Pi Imager báo **Write Successful** / xác minh thành công không lỗi.
- Đã nhớ chắc tên tài khoản `<USER>` và mật khẩu vừa đặt.

### Ô ghi số
- `[ ]` Đã ghi xong thẻ SanDisk 64 GB · Bản OS chọn: `Raspberry Pi OS 64-bit Trixie` *(hoặc Bookworm)* · Wi-Fi 5 GHz SSID: `__________________`

---

## Bước 2. Lắp Pi 5, kiểm tra nguồn, mạng & OS (Bước 0–1 của `BRINGUP-CHECKLIST.md`, phần không cần phần cứng cốc)

### Lệnh / thao tác
1. **Lắp phần cứng cơ bản (chưa cắm nguồn):**
   - Gắn **Active Cooler** lên Pi 5 (bóc nilon miếng dẫn nhiệt, bấm 2 chốt nhựa vào lỗ bo mạch, cắm giắc quạt 4 chân vào đầu **FAN** trên Pi 5 — **bắt buộc**, không để trần chip khi chạy WebGL).
   - Cắm thẻ nhớ microSD vào khe dưới đáy Pi 5.
   - Cắm **cáp micro-HDMI 1,5 m** vào cổng **HDMI0** (cổng nằm sát cạnh cổng nguồn USB-C — lưu ý đầu micro-HDMI hình thang có **cạnh rộng quay lên trên**), đầu còn lại nối vào **màn hình HDMI thường**.
   - Cắm **nguồn chính hãng 27 W USB-C PD (`5 V / 5 A`)**. Chờ ~60–90 giây cho Pi khởi động lần đầu.
2. **Tìm IP LAN Private thật của máy Windows chạy LIVA** (mở PowerShell trên Windows — lệnh dưới đây tự lọc sạch các card ảo WSL/VMware/Docker/VPN mà `ipconfig` hay dễ làm nhìn nhầm):
   ```powershell
   Get-NetConnectionProfile | Where-Object NetworkCategory -eq Private | ForEach-Object {
     Get-NetIPAddress -InterfaceIndex $_.InterfaceIndex -AddressFamily IPv4 | Select-Object InterfaceAlias, IPAddress
   }
   ```
   *(Nếu lệnh không in dòng nào thì Wi-Fi/Ethernet hiện đang ở chế độ `Public` — xem Bước 6A để đổi sang `Private`, hoặc dùng dự phòng `ipconfig` và chọn đúng card Wi-Fi/Ethernet nối cùng router.)* Ghi địa chỉ `IPAddress` vào ô `<IP_WINDOWS_LIVA>` ở đầu trang.
3. **SSH từ máy tính vào Pi 5** (không cần bàn phím Pi; nếu `lyra-cup.local` chưa phân giải được, tra IP của `lyra-cup` trên trang quản trị router rồi thay vào):
   ```bash
   ssh <USER>@lyra-cup.local
   ```
4. **Trên phiên SSH của Pi 5**, bật **Desktop Auto-login (`B4`)**, cài các gói công cụ và chạy lệnh kiểm tra nền tảng:
   ```bash
   sudo raspi-config nonint do_boot_behaviour B4
   sudo apt-get update && sudo apt-get install -y curl alsa-utils wlr-randr kanshi netcat-openbsd
   uname -m
   grep '^VERSION_CODENAME=' /etc/os-release
   ip -4 addr show wlan0 | grep 'inet '
   nmcli -t -f ACTIVE,SSID,SIGNAL dev wifi list | grep '^yes:'
   ping -c 3 <IP_WINDOWS_LIVA>
   vcgencmd get_throttled
   ```
   *(Nếu Pi vừa bật `B4` lần đầu và màn hình đang dừng ở màn hình đăng nhập, chạy `sudo reboot`, chờ ~30 giây rồi SSH lại để Wayland `labwc` tự đăng nhập vào Desktop.)*

### Kết quả đúng
- `uname -m` → **`aarch64`** *(nếu ra `armv7l` là flash nhầm bản 32-bit, phải flash lại Bước 1)*.
- `grep '^VERSION_CODENAME=' /etc/os-release` → **`VERSION_CODENAME=trixie`** *(bản chọn chính thức theo `QD-PI-0812`; cũng chấp nhận `VERSION_CODENAME=bookworm`)*.
- `wlan0` có địa chỉ `inet <IP_PI>/...`; `nmcli` hiện `yes:<SSID>:<SIGNAL>` (nên `≥ 55`).
- `ping -c 3 <IP_WINDOWS_LIVA>` → **`0% packet loss`**. *(Nếu 100% loss: kiểm lại có lấy nhầm IP `vEthernet` trên Windows hoặc router bật AP Isolation không.)*
- `vcgencmd get_throttled` → chính xác **`throttled=0x0`**. *(Lưu ý: `0x2` là xung ARM đang bị giới hạn, KHÔNG phải đạt — kiểm lại nguồn 27 W PD và quạt Active Cooler.)*

### Ô ghi số
- `[ ]` Đạt · `uname -m`: `________` · `codename`: `________` · `Wi-Fi signal`: `____` · `ping`: `____ ms` · `throttled`: `________`

---

## Bước 3. Xoay dọc màn hình HDMI thường (`1080×1920`) và ghi nhận tần số quét

Màn cốc DFR1262 thật có độ phân giải dọc `1080×2400 @ 50 Hz`. Với màn hình HDMI thường `1920×1080`, ta xoay dọc `90°` (hoặc `270°`) để có khung hình **`1080×1920`** gần với tỷ lệ màn cốc nhất.

### Lệnh (chạy qua SSH trên Pi 5)
```bash
# 1. Xem tên cổng hiển thị (thường là HDMI-A-1), độ phân giải và tần số quét (Hz) thực tế:
WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-0}" wlr-randr

# 2. Xoay dọc 90° để có khung hình 1080×1920 (nếu bị ngược chiều đặt màn, đổi 90 thành 270):
WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-0}" wlr-randr --output HDMI-A-1 --transform 90

# 3. Kiểm tra lại trạng thái sau xoay:
WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-0}" wlr-randr | grep -E 'HDMI|Enabled|current|Transform'
```

*(Tuỳ chọn giữ xoay dọc qua lần reboot trong giai đoạn bật sớm: ghi tạm vào `~/.config/kanshi/config`:)*
```bash
mkdir -p ~/.config/kanshi
cat > ~/.config/kanshi/config <<'EOF'
profile {
  output HDMI-A-1 transform 90
}
EOF
```
> **Lưu ý quan trọng khi chuyển sang màn cốc thật sau này & khi mở kiosk:**
> 1. Khi màn **DFR1262** về, bắt buộc đổi `~/.config/kanshi/config` lại thành `output HDMI-A-1 transform 180` theo [RUNBOOK.md §2](./RUNBOOK.md).
> 2. Script `/usr/local/bin/liva-cup-kiosk` được đóng gói sẵn cho màn cốc nên tự chạy `wlr-randr --transform 180` khi khởi động. Trong giai đoạn bật sớm với màn HDMI thường, bạn có hai cách giữ đúng chiều dọc `1080×1920` mà **vẫn mở đúng `cup.html?profile=pi`**:
>    - **Cách khuyến nghị:** mở trực tiếp Chromium kiosk ở Bước 6–7 với đúng URL `http://127.0.0.1:9444/cup.html?profile=pi` (không bị ép xoay `180°`).
>    - **Hoặc** nếu Pi tự mở `liva-cup-kiosk` khi khởi động lại, chạy lại lệnh `WAYLAND_DISPLAY=wayland-0 wlr-randr --output HDMI-A-1 --transform 90` (hoặc `270`) qua SSH ngay sau khi kiosk lên.

### Kết quả đúng
- Lệnh `wlr-randr` hiển thị `HDMI-A-1`, `Enabled: yes`, mode `(current)` (ví dụ `1920x1080 px, 60.000000 Hz`) và **`Transform: 90`** (hoặc `270`).
- Desktop Raspberry Pi trên màn HDMI thường dựng dọc (`1080×1920`).

### Ô ghi số
- `[ ]` Đạt · Tên cổng: `________` · Độ phân giải gốc: `____________` · **Tần số quét màn hình (`Hz`):** `______ Hz` · Góc xoay chọn: `[ ] 90` / `[ ] 270`

---

## Bước 4. Đóng gói từ `main` mới nhất & cài đặt `install.sh` (Bước 2 của `BRINGUP-CHECKLIST.md`)

> **Không dùng gói nhị phân cũ lưu sẵn:** ngày nhận hàng luôn `git pull` / checkout **`origin/main` mới nhất** trên máy build (Mac Apple Silicon hoặc Linux có Docker đang chạy) để dựng gói `cup-stage`.
> **Lưu ý tệp mô hình 3D VRM:** bản git sạch không kèm tệp mô hình nặng `Liva.vrm`. Nếu muốn hiện nhân vật 3D và đo GPU/FPS ở Bước 7–8, hãy chép tệp `Liva.vrm` vào **`liva-ui/public/models/vrm/Liva.vrm`** trước khi chạy `npm run build -w liva-ui` *(hoặc chép thẳng lên Pi vào `/opt/liva-cup/web/models/vrm/Liva.vrm` quyền `0644` sau khi chạy `install.sh`; cầu nối giới hạn tệp tĩnh `≤ 64 MiB`)*.

### Lệnh trên máy build (Mac / Linux có Docker)
```bash
# 0. Cập nhật nhánh main sạch (khuyến nghị làm trong worktree sạch):
git fetch origin
git checkout main && git pull --ff-only origin main

# 1. Cross-build binary liva-cup-bridge (aarch64-unknown-linux-gnu) trong Docker arm64:
./deploy/cup/build-arm64.sh /tmp/cup-arm64-out
file /tmp/cup-arm64-out/liva-cup-bridge

# 2. Cài phụ thuộc (bắt buộc trên worktree sạch), build liva-ui/dist (cup.html + avatarWorker-*.js) và kiểm dist:
npm ci
npm run build -w liva-ui
node scripts/check-ui-dist.mjs

# 3. Dựng thư mục cup-stage đúng cấu trúc và chép lên Pi 5 (thay <USER>):
ssh <USER>@lyra-cup.local 'mkdir -p ~/cup-stage/dist ~/cup-stage/cup'
scp /tmp/cup-arm64-out/liva-cup-bridge <USER>@lyra-cup.local:~/cup-stage/
scp -r liva-ui/dist/. <USER>@lyra-cup.local:~/cup-stage/dist/
scp -r deploy/cup/. <USER>@lyra-cup.local:~/cup-stage/cup/
```

### Lệnh cài đặt trên Pi 5 (qua SSH)
```bash
sudo ~/cup-stage/cup/install.sh \
  --bin ~/cup-stage/liva-cup-bridge \
  --web-dir ~/cup-stage/dist

# Chờ 2 giây để dịch vụ vừa khởi động tạo cup_identity.json và session.token, rồi kiểm tra sau cài:
sleep 2
systemctl is-active liva-cup-bridge.service
systemd-analyze verify /etc/systemd/system/liva-cup-bridge.service
sudo stat -c '%a %U:%G %n' \
  /var/lib/liva-cup-bridge \
  /var/lib/liva-cup-bridge/cup_identity.json \
  /var/lib/liva-cup-bridge/session.token
sudo ss -tlnp | grep 9444
curl -fsS http://127.0.0.1:9444/cup.html | grep -q 'name="liva-cup-token"' && echo "HTML_TOKEN_OK"
/usr/local/bin/liva-cup-kiosk --dry-run
```
*(Ghi chú: chưa cần chạy `/usr/local/bin/liva-cup-check-audio` ở bước này vì chưa gắn ReSpeaker XVF3800 — lệnh đó chắc chắn báo thiếu mic/loa USB.)*

### Kết quả đúng
- Trên máy build: `file /tmp/cup-arm64-out/liva-cup-bridge` in **`ELF 64-bit LSB pie executable, ARM aarch64`**; `node scripts/check-ui-dist.mjs` báo **`0 lỗi`**.
- Trên Pi 5:
  - `systemctl is-active` → **`active`**.
  - `systemd-analyze verify` → exit **`0`**, không có cảnh báo trên `liva-cup-bridge.service`.
  - `/var/lib/liva-cup-bridge` quyền **`700 liva:liva`**; `cup_identity.json` và `session.token` quyền **`600 liva:liva`**.
  - `ss -tlnp | grep 9444` → **chỉ nghe `127.0.0.1:9444`** (tuyệt đối không có `0.0.0.0:9444`).
  - `curl` in **`HTML_TOKEN_OK`**; `liva-cup-kiosk --dry-run` thoát **`0`** (không mở cổng debug).

### Ô ghi số
- `[ ]` Đạt · Commit build: `________` · Kích thước `liva-cup-bridge`: `____ MiB` · `service`: `________` · `9444 bind`: `127.0.0.1:9444 [ ]` · Đã chép `Liva.vrm`: `[ ] Có / [ ] Chưa`

---

## Bước 5. Tự kiểm phần cứng `liva-cup-selftest` (Bước 3 của `BRINGUP-CHECKLIST.md`)

Bộ tự kiểm `liva-cup-selftest` gồm 7 bước thiết kế cho ngày lắp đủ phần cứng. Ở giai đoạn bật sớm (chưa có màn cốc `180°`, mic XVF3800, loa, nút GPIO17 và vòng LED WLED):

| Bước trong `liva-cup-selftest` | Kỳ vọng ngày 10/12 (bật sớm) | Giải thích |
|---|---|---|
| **1. Màn hình (`wlr-randr`)** | **BẮT BUỘC `PASS`** (với `--display-transform 90` hoặc `270`) | Nếu chạy không cờ sẽ báo `FAIL` do mặc định đòi `Transform: 180` của màn cốc |
| **2. Âm thanh (XVF3800 bíp + thu 3s)** | **ĐƯỢC PHÉP THIẾU / `SKIP`** (`--skip-audio`) | Chưa có ReSpeaker XVF3800 USB và loa `4 Ω 3 W` |
| **3. Nút tắt mic trên đế (GPIO17)** | **ĐƯỢC PHÉP THIẾU / `SKIP`** (`--skip-button`) | Chưa có nút nhấn nhả PBS-11B nối chân 11/9 |
| **4. LED vòng WLED** | **ĐƯỢC PHÉP THIẾU / `SKIP`** (`--skip-led`) | Chưa có ESP32 LOLIN32 Lite + vòng 20 LED WS2812B |
| **5. Camera (`rpicam-hello`)** | **`SKIP`** | Camera tắt cứng ở v1, không gắn camera |
| **6. Nhiệt độ & nguồn (`vcgencmd`)** | **BẮT BUỘC `PASS`** | Xác nhận Active Cooler `< 80°C` và nguồn 27 W **`throttled=0x0`** |
| **7. Cầu nối (`liva-cup-bridge --health`)** | **BẮT BUỘC `PASS`** | Xác nhận binary `arm64` và thư mục trạng thái không hỏng |

### Lệnh (chạy qua SSH trên Pi 5)
```bash
# Chạy tự kiểm dành cho giai đoạn bật sớm (đổi 90 thành 270 nếu Bước 3 chọn 270):
WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-0}" /usr/local/bin/liva-cup-selftest \
  --display-transform 90 \
  --skip-audio --skip-button --skip-led

# Kiểm tra thêm --health dưới user liva và thông số nhiệt/PMIC/V3D lúc nghỉ:
sudo -u liva /usr/local/bin/liva-cup-bridge --health --state-dir /var/lib/liva-cup-bridge
vcgencmd measure_temp && vcgencmd measure_temp pmic && vcgencmd measure_clock v3d && vcgencmd get_throttled
```
*(Nếu bạn chạy thử `/usr/local/bin/liva-cup-selftest` không truyền cờ nào, việc Bước 1, 2, 3 báo `[FAIL]` và mã thoát `1` là **bình thường và được phép** do thiếu phần cứng cốc; nhưng Bước 6 và Bước 7 vẫn bắt buộc phải `[PASS]`.)*

### Kết quả đúng
- Dòng tổng kết của `liva-cup-selftest`: **`PASS=3, SKIP=4, FAIL=0`** (Bước 1, 6, 7 là `PASS`; Bước 2, 3, 4, 5 là `SKIP`) và dòng cuối `[OK] Đủ 7/7 bước hoàn tất (không có FAIL).` (exit `0`).
- `liva-cup-bridge --health` dưới user `liva` thoát `0`, không báo `corrupt`/`fail-closed`.
- `vcgencmd`: nhiệt nghỉ `< 60°C`, **`throttled=0x0`**.

### Ô ghi số
- `[ ]` Đạt · `selftest`: `PASS=__ / SKIP=__ / FAIL=__` · `T_SoC nghỉ`: `____ °C` · `T_PMIC nghỉ`: `____ °C` · `V3D nghỉ`: `____ MHz` · `throttled`: `________`

---

## Bước 6. Ghép đôi PIN 6 số (SPAKE2 + TLS 1.3 mTLS) với máy Windows chạy LIVA (Bước 4 của `BRINGUP-CHECKLIST.md`)

Bước này chạy **đầy đủ 100% như bản chính thức** (vì chỉ cần Pi 5, Wi-Fi 5 GHz và máy Windows chạy LIVA).

### 6A. Phía máy Windows chạy LIVA (PowerShell)
1. **Kiểm tra mạng đang là `Private` và lấy IPv4 LAN thật** *(chính sách bảo mật C22 của LIVA từ chối mở cổng LAN trên mạng `Public` và tự lọc card ảo)*:
   ```powershell
   Get-NetConnectionProfile
   Get-NetConnectionProfile | Where-Object NetworkCategory -eq Private | ForEach-Object {
     Get-NetIPAddress -InterfaceIndex $_.InterfaceIndex -AddressFamily IPv4 | Select-Object InterfaceAlias, IPAddress
   }
   ```
   - Phải thấy **`NetworkCategory : Private`** ở card Wi-Fi/Ethernet nối cùng router với Pi 5.
   - Nếu đang là `Public`, cách gọn nhất là vào **Settings → Network & internet → Wi-Fi (hoặc Ethernet) → Network profile type → chọn `Private`** *(lệnh `Set-NetConnectionProfile -InterfaceAlias "<TEN_CARD>" -NetworkCategory Private` đòi mở PowerShell bằng **Run as Administrator**)*.
2. **Đặt biến môi trường và mở LIVA từ CÙNG cửa sổ PowerShell đó** *(thay `<IP_WINDOWS_LIVA>` bằng IPv4 Private vừa in ở trên)*:
   ```powershell
   $env:LIVA_CUP_ENABLE = "1"
   # Ưu tiên "lan:9443" (tự lọc sạch card ảo VMware/WSL/VPN và chọn đúng card Private duy nhất).
   # Chỉ ghi rõ "<IP_WINDOWS_LIVA>:9443" nếu máy có >= 2 card Private vật lý cùng lúc (VD Wi-Fi + Ethernet):
   $env:LIVA_CUP_BIND = "lan:9443"
   $env:LIVA_CUP_ADVERTISE_HOST = "<IP_WINDOWS_LIVA>"

   # BẮT BUỘC mở LIVA ngay trong cửa sổ PowerShell này (thay đường dẫn đúng vị trí cài thật trên máy):
   # - Cài per-user : & "$env:LOCALAPPDATA\Programs\LIVA\liva-desktop.exe"
   # - Cài per-machine: & "C:\Program Files\LIVA\liva-desktop.exe"
   ```
   > **Hai cảnh báo quan trọng trên Windows / PowerShell:**
   > 1. Biến `$env:LIVA_CUP_*` **chỉ sống trong đúng cửa sổ PowerShell vừa gán** — **KHÔNG** bấm biểu tượng LIVA ngoài Desktop hay Start Menu vì tiến trình mới sẽ không nhận các biến này!
   > 2. Trên Windows **KHÔNG** đặt `$env:LIVA_CUP_BIND = "0.0.0.0:9443"` — LIVA cố tình từ chối (fail-closed) để không làm lộ cổng ra mạng Public.
3. **Xác nhận quy tắc tường lửa Private (UAC 1 lần):** Khi LIVA mở cổng LAN lần đầu, Windows sẽ hiện hộp thoại **UAC 1 lần** để LIVA tự tạo quy tắc tường lửa chỉ cho mạng Private (`LIVA Body Link (Private LAN)`). Bấm **Yes**.
4. **Kiểm tra quy tắc Firewall (chỉ đọc, không cần UAC):**
   ```powershell
   netsh advfirewall firewall show rule name="LIVA Body Link (Private LAN)" verbose
   ```
   - *(Lưu ý: trước lần khởi động LIVA LAN đầu tiên, lệnh trên in `No rules match the specified criteria.` và thoát mã `1` — đây là bình thường. Sau khi bấm Yes ở UAC, lệnh phải in đúng 1 quy tắc `Enabled: Yes`, `Profiles: Private`, `LocalPort: 9443`, `RemoteIP: LocalSubnet`, `Edge traversal: No`.)*
   - *(Dự phòng nếu lỡ bấm Cancel ở UAC: mở **PowerShell (Run as Administrator)** — chạy ở cửa sổ thường sẽ báo `The requested operation requires elevation` — và truyền `program="..."` khớp đúng đường dẫn cài `.exe` thật (`%LOCALAPPDATA%\Programs\LIVA\liva-desktop.exe` hoặc `C:\Program Files\LIVA\liva-desktop.exe`), nếu lệch đường dẫn LIVA sẽ báo `Mismatched` và hiện lại UAC:)*
     ```powershell
     netsh advfirewall firewall add rule name="LIVA Body Link (Private LAN)" dir=in action=allow protocol=TCP localport=9443 profile=private remoteip=localsubnet edge=no program="<DUONG_DAN_LIVA_EXE>"
     ```
5. Trong **LIVA Dashboard** (mục **Cốc Lyra** / Trình hướng dẫn thiết lập), kiểm trạng thái máy chủ đang bật (`running: true`, đúng `<IP_WINDOWS_LIVA>:9443`), rồi bấm **Tạo mã ghép đôi** (`cup:pair_start`) để nhận **mã 6 chữ số** *(hiệu lực `120 giây`, nhập sai 1 lần sẽ tự khoá `ErrPairLocked` và cần tạo mã mới)*.

### 6B. Phía Raspberry Pi 5 (kiểm cổng & nhập mã PIN 6 số không cần bàn phím Pi)
1. Kiểm tra Pi 5 chạm tới cổng TCP `9443` trên Windows:
   ```bash
   nc -zv -w 3 <IP_WINDOWS_LIVA> 9443
   ```
2. **Mở giao diện `cup.html` để nhập mã PIN 6 số:**
   - **Nếu không cắm chuột/bàn phím vào Pi 5 (khuyến nghị):** mở **một cửa sổ terminal mới trên máy tính của bạn** và tạo đường hầm SSH tạm tới cổng loopback `9444` của Pi:
     ```bash
     ssh -N -L 9444:127.0.0.1:9444 <USER>@lyra-cup.local
     ```
     Sau đó mở trình duyệt ngay trên máy tính vào **`http://127.0.0.1:9444/cup.html?profile=pi`** → nhập `<IP_WINDOWS_LIVA>`, cổng `9443` và mã 6 số vừa tạo trên Dashboard Windows → bấm **Ghép đôi**. Ghép xong bấm `Ctrl+C` để đóng đường hầm tạm.
   - *(Hoặc nếu đã cắm chuột/bàn phím vào Pi 5, mở thẳng Chromium trên Pi ở Bước 7 và nhập trực tiếp trên màn hình.)*
3. **Kiểm tra tệp trạng thái & tình trạng kết nối trên Pi 5 (qua SSH):**
   ```bash
   sudo stat -c '%a %U:%G %n' \
     /var/lib/liva-cup-bridge/cup_identity.json \
     /var/lib/liva-cup-bridge/paired_server.json \
     /var/lib/liva-cup-bridge/session.token
   sudo -u liva /usr/local/bin/liva-cup-bridge --health --state-dir /var/lib/liva-cup-bridge
   sudo journalctl -u liva-cup-bridge -n 30 --no-pager
   ```

### Kết quả đúng
- Trên Windows: `netsh ... show rule` hiện quy tắc `LIVA Body Link (Private LAN)` với `Profiles: Private`, `LocalPort: 9443`, `RemoteIP: LocalSubnet`, `Action: Allow`.
- Trên Pi: `nc -zv -w 3 <IP_WINDOWS_LIVA> 9443` báo **`succeeded!`**.
- Cả 3 tệp `cup_identity.json`, `paired_server.json`, `session.token` đều tồn tại với quyền **`600 liva:liva`**.
- `liva-cup-bridge --health` báo **`paired : yes`** và **`liva_reachable : ok`**.
- `cup.html` báo **Đã nối LIVA** và LIVA Dashboard trên Windows báo `connected: true` kèm `device_id`.
- `journalctl` **tuyệt đối không** in mã PIN 6 số hay chuỗi `session.token`.

### Ô ghi số
- `[ ]` Đạt · `nc 9443`: `________` · Firewall Private: `[ ] OK` · 3 tệp `600 liva:liva`: `[ ] OK` · `device_id`: `________________` · `paired/reachable`: `______ / ______`

---

## Bước 7. Kiểm GPU (`chrome://gpu`) & đo FPS sơ bộ bằng `?fps=1` (cách đo M47)

> **ĐỌC KỸ — khác biệt tần số màn hình `60 Hz` vs `50 Hz`:**
> - Hồ sơ `?profile=pi` đặt trần **`CUP_PI_MAX_FPS = 60`** (`16 ms`/khung). Từ 09/12/2026; trước đó là `30` (`33 ms`).
> - Trên **màn hình HDMI thường `60 Hz`** (`16,67 ms`/nhịp): khung tối thiểu `16 ms` ngắn hơn một nhịp nên trình duyệt vẽ mọi nhịp, tối đa **`60 FPS`** *(tính theo lý thuyết, chưa đo với trần `60`)*.
> - Trên **màn `50 Hz`** (`20 ms`/nhịp, như màn cốc DFR1262): vẽ mọi nhịp, tối đa **`50 FPS`**. Đo ngày 09/12/2026 trên màn HDMI đặt `50 Hz`, Lyra nói liên tục 3 phút: p50 `46`, p10 `43`, thấp nhất `40 FPS`; nhiệt `38,4–41,1 °C`, quạt `0 rpm`, `throttled=0x0`. Trần cũ `30` chỉ vẽ cách nhịp (`40 ms`) nên ra **`25 FPS`**.
> - Ngưỡng đạt tối thiểu vẫn là **`≥ 24 FPS` ổn định, `p95 ≤ ~42 ms`**.
> - Đồng thời màn HDMI thường xoay dọc là `1080×1920` (ít hơn `1080×2400` khoảng 20% số điểm ảnh). Do đó **kết quả FPS ở bước này là số sơ bộ**; bắt buộc ghi rõ tần số (`Hz`) của màn hình đang đo và đo chốt lại khi màn DFR1262 về! *(Giữ `CUP_PI_MAX_FPS = 60`; không đặt `25` hay `50`, vì khung tối thiểu `40 ms`/`20 ms` trùng đúng bội số nhịp `20 ms`, dao động nhỏ là rơi khung.)*

### 7A. Kiểm tra tăng tốc phần cứng VideoCore VII (`chrome://gpu`)
Chạy qua SSH trên Pi 5 (mở cửa sổ kiểm tra trên màn hình HDMI):
```bash
WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-0}" chromium --ozone-platform=wayland chrome://gpu &
```
- Nhìn vào mục **Graphics Feature Status** trên màn hình HDMI:
  - **WebGL** và **WebGL2** phải ghi **`Hardware accelerated`**.
  - Mục **GL_RENDERER / ANGLE** dùng backend **`ANGLE`** (VideoCore VII / V3D).
- **Tuyệt đối KHÔNG thêm** `--ignore-gpu-blocklist` hay `--use-gl=egl`.
- Chỉ khi `WebGL2` bị rơi về `Software only` / `SwiftShader`, mới thử đóng cửa sổ cũ (`pkill -f chromium || true`) rồi mở lại với cờ **`--use-angle=gles`** (tương ứng `LIVA_CUP_USE_ANGLE=gles` trong `kiosk-autostart.sh`) để kiểm lại.
- Xong bước 7A thì đóng Chromium (`pkill -f chromium || true`).

### 7B. Mở kiosk `cup.html?profile=pi&fps=1` trên màn hình dọc `1080×1920` và đọc FPS thật
*(Đảm bảo đã có `Liva.vrm` tại `/opt/liva-cup/web/models/vrm/Liva.vrm` để VRM thật sự tải và render.)*

```bash
# Đảm bảo màn hình đang xoay dọc 90° (hoặc 270°) trước khi mở kiosk:
WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-0}" wlr-randr --output HDMI-A-1 --transform 90

# Mở Chromium kiosk ở hồ sơ pi + bật HUD đọc FPS_METRICS thật từ avatarWorker.ts (?fps=1):
WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-0}" chromium \
  --kiosk \
  --ozone-platform=wayland \
  --noerrdialogs \
  --disable-infobars \
  --disable-session-crashed-bubble \
  --autoplay-policy=no-user-gesture-required \
  --check-for-update-interval=31536000 \
  --password-store=basic \
  "http://127.0.0.1:9444/cup.html?profile=pi&fps=1" &
```
*(Nếu cần thử `--use-angle=gles` do 7A yêu cầu, thêm `--use-angle=gles` vào danh sách cờ trên. **Không** dùng script đếm `requestAnimationFrame` vì sẽ luôn in tần số màn hình `60 Hz`/`50 Hz` thay vì tốc độ vẽ thật của `avatarWorker.ts`.)*

### 7C. (Tuỳ chọn, chỉ khi cần soi DevTools từ máy Windows)
Tắt kiosk đang chạy, mở lại kèm hai cờ chỉ nghe loopback `--remote-debugging-address=127.0.0.1 --remote-debugging-port=9222` (mặc định tắt), rồi trên máy Windows chạy:
```powershell
ssh -L 9222:localhost:9222 <USER>@lyra-cup.local
```
Sau đó mở Chrome/Edge trên Windows vào `chrome://inspect` → bấm **inspect** trang `cup.html`.

### Kết quả đúng
- `chrome://gpu`: `WebGL` = **`Hardware accelerated`**, `WebGL2` = **`Hardware accelerated`**, backend **`ANGLE`**.
- Góc màn hình `cup.html?profile=pi&fps=1` hiện dòng HUD: `currentFps`, `p95` ms/khung, `vẽ` ms, `dc` (draw calls):
  - Trên **màn `60 Hz`**: tối đa **`60 FPS`** *(sơ bộ, chưa đo với trần `60`)*.
  - Trên **màn `50 Hz`**: tối đa **`50 FPS`**; đo 09/12/2026 lúc nói: p50 `46`, p10 `43`, thấp nhất `40 FPS`. Tối thiểu phải đạt `≥ 24 FPS` ổn định, `p95 ≤ ~42 ms`.
  - Nếu ngay trên màn `1080×1920` đã tụt dưới `24 FPS`, đối chiếu lần lượt bảng thử A/B **(a)–(e)** trong [BRINGUP-CHECKLIST.md](./BRINGUP-CHECKLIST.md) (mỗi lượt chỉ đổi 1 biến).

### Ô ghi số
- `[ ]` Đạt (sơ bộ) · **Tần số màn lúc đo:** `______ Hz` · Độ phân giải: `__________` · `WebGL/WebGL2`: `________________` · `ANGLE`: `________` · `thử --use-angle=gles`: `[ ] Không cần / [ ] Đã dùng` · `FPS ổn định`: `____ FPS` · `p95`: `____ ms` · `vẽ`: `____ ms` · `dc`: `____`

---

## Bước 8. Chạy `soak.sh` 30 phút khi để hở (sơ bộ — tương ứng Bước 6 của `BRINGUP-CHECKLIST.md`)

> **CẢNH BÁO BẮT BUỘC:** Chạy `soak.sh` khi Pi 5 **để hở ngoài không khí** chỉ kiểm tra được nguồn 27 W, quạt Active Cooler và độ ổn định RAM/CPU (nhiệt độ để hở thường chỉ ~60–65 °C). Khi lắp kín vào **vỏ cốc in 3D đóng nắp**, nhiệt độ SoC tăng lên khoảng ~74 °C — vì vậy **BẮT BUỘC phải chạy lại `soak.sh` 30 phút trong vỏ cốc đóng nắp** theo Bước 6 của [BRINGUP-CHECKLIST.md](./BRINGUP-CHECKLIST.md) sau khi có vỏ!

### Lệnh (chạy trên phiên SSH của Pi 5 trong lúc Chromium kiosk đang chạy VRM ở Bước 7)
```bash
# Giữ kiosk chạy VRM (có thể tắt ?fps=1 nếu muốn, giữ nguyên cũng rất nhẹ):
~/cup-stage/cup/soak.sh --minutes 30 --interval 10 --fail-on-throttle

# Sau khi soak 30 phút kết thúc, kiểm log nhân Linux:
dmesg -T | grep -iE 'oom|killed process|under-voltage|thermal' | tail -n 20 || true
```

### Kết quả đúng
- `soak.sh` chạy đủ 180 mẫu (30 phút) và thoát mã **`0`** (`--fail-on-throttle` tự thoát mã `3` ngay lập tức nếu bất kỳ bit nào của `get_throttled` khác `0x0`, kể cả `0x2`).
- Để hở: `T_SoC max < 70–75 °C` (thường ~60–65 °C), `T_PMIC max` ổn định, `V3D` không tụt xung bất thường, **`throttled=0x0` suốt 30 phút**, `mem_avail ≥ 3000 MiB`, `liva-cup-bridge` RSS `< 100 MiB` và không tăng tuyến tính theo thời gian.
- `dmesg` không có `oom`, `killed process`, `under-voltage` hay `thermal`.
- Lưu lại tên tệp CSV (`/var/tmp/liva-cup-soak-<giờ>.csv`) — bước 9 sẽ tự gom tệp CSV mới nhất này vào gói log.

### Ô ghi số
- `[ ]` Đạt (để hở — **nhớ đo lại khi đóng nắp vỏ cốc**) · `T_SoC max`: `____ °C` · `T_PMIC max`: `____ °C` · `V3D`: `____ MHz` · `thr`: `______` · `mem_avail min`: `____ MiB` · `bridge RSS max`: `____ MiB` · `chromium p95 CPU`: `____ %` · `dmesg sạch`: `[ ]`

---

## Bước 9. Kiểm tra gom log chẩn đoán (`collect-logs`) & cập nhật từ xa (`update.sh`) (Bước 7 của `BRINGUP-CHECKLIST.md`)

Kiểm tra nốt hai công cụ vận hành để chắc chắn về sau không phải tháo vỏ cốc khi cần gỡ lỗi hoặc nâng cấp phần mềm.

### 9A. Gom log chẩn đoán trên Pi 5 (tự che bí mật)
Chạy qua SSH trên Pi 5:
```bash
sudo /usr/local/bin/liva-cup-collect-logs
sudo ls -lh /var/tmp/liva-cup-logs-*.tar.gz
sudo stat -c '%a %n' /var/tmp/liva-cup-logs-*.tar.gz | tail -n 1
```

### 9B. Thử đường cập nhật từ xa `update.sh` (từ máy build Mac / Linux / Windows Git Bash)
> **Điều kiện trước khi chạy `update.sh`:** script bật `BatchMode=yes` (không hỏi mật khẩu hay xác nhận `yes/no` host key), dùng SSH agent hoặc `--identity ~/.ssh/<key>` và yêu cầu tài khoản `<USER>` trên Pi chạy được `sudo` không hỏi mật khẩu (`NOPASSWD` — mặc định tài khoản đầu tiên của Raspberry Pi OS đã có). Nếu chưa chép khoá SSH công khai lên Pi, chạy trước 1 lần: `ssh-copy-id <USER>@lyra-cup.local`. Nếu chạy từ máy build **khác** máy từng SSH ở Bước 2, chạy thêm `ssh <USER>@lyra-cup.local true` một lần để lưu host key vào `~/.ssh/known_hosts`.

Chạy trên máy build (đẩy lại đúng binary + `liva-ui/dist` vừa build ở Bước 4 để kiểm luồng `scp` → `sha256sum` → sao lưu `.prev` → khởi động lại dịch vụ → kiểm `--health` trong 30 giây):
```bash
./deploy/cup/update.sh \
  --host lyra-cup.local \
  --user <USER> \
  --bin /tmp/cup-arm64-out/liva-cup-bridge \
  --web-dir ./liva-ui/dist
```
*(Tuỳ chọn kiểm luôn đường quay lui thủ công về `.prev`: `./deploy/cup/update.sh --host lyra-cup.local --user <USER> --rollback`.)*

Sau đó xác nhận trên Pi trạng thái ghép đôi vẫn còn nguyên:
```bash
ssh <USER>@lyra-cup.local 'sudo -u liva /usr/local/bin/liva-cup-bridge --health --state-dir /var/lib/liva-cup-bridge'
```

### Kết quả đúng
- `liva-cup-collect-logs`: tạo tệp `/var/tmp/liva-cup-logs-<giờ>.tar.gz` quyền **`600`** gồm `journalctl` 24 giờ, `--health`, âm thanh, `wlr-randr` và CSV soak Bước 8; **không bao giờ** gom tệp trong `/var/lib/liva-cup-bridge`, khoá SSH hay mật khẩu Wi-Fi.
- `update.sh`: thoát **`0`**, in `[OK] Cập nhật LIVA Cup Bridge thành công`; sau cập nhật `liva-cup-bridge --health` vẫn giữ **`paired : yes`** và **`liva_reachable : ok`**.

### Ô ghi số
- `[ ]` Đạt · Gói log tạo ra (`0600`): `________________________________` · `update.sh`: `[ ] OK` · `rollback` (tuỳ chọn): `[ ] Đã thử / [ ] Bỏ qua` · Giữ nguyên `paired: yes`: `[ ] OK`

---

## Bước 10. Bảng phân việc: Làm xong ngay ngày 10/12 vs Chờ phần cứng về sau

Mỗi dòng dưới đây ánh xạ trực tiếp về số bước trong **[BRINGUP-CHECKLIST.md](./BRINGUP-CHECKLIST.md)** để khi linh kiện về đủ bạn chỉ làm nốt các mục còn thiếu (không phải làm lại từ đầu):

| # | Hạng mục kiểm chứng | Làm được ngay ngày 10/12? | Chờ phần cứng nào về sau? | Bước tương ứng trong `BRINGUP-CHECKLIST.md` | Xong |
|:-:|---|---|---|---|:-:|
| 1 | Lắp Active Cooler, cấp nguồn 27 W PD (`5 V / 5 A`), xác nhận `throttled=0x0` | **Làm xong ngay** | — *(đấu cáp micro-USB `22–24 AWG` & loa JST khi hàng về)* | **Bước 0** (Nguồn & đấu dây) | `[ ]` |
| 2 | Flash Pi OS 64-bit Trixie *(hoặc Bookworm)*, hostname `lyra-cup`, Wi-Fi 5 GHz, SSH, B4 Autologin, `ping` Windows | **Làm xong ngay** | — | **Bước 1** (Flash OS & mạng) | `[ ]` |
| 3 | Xoay màn hình dọc trên Wayland `labwc` (`wlr-randr`) | **Làm sơ bộ** (`1080×1920 @ 60 Hz`, `Transform: 90/270`) | **Màn cốc DFR1262** (`1080×2400 @ 50 Hz`, đổi `kanshi` về `Transform: 180`) | **Bước 1** (phần màn hình) & `RUNBOOK.md` §2 | `[ ]` |
| 4 | Build `arm64` từ `main` mới nhất, cài `install.sh`, xác minh `liva-cup-bridge.service`, `127.0.0.1:9444`, quyền `700/600` | **Làm xong ngay** | — *(chạy lại `liva-cup-check-audio` khi XVF3800 về)* | **Bước 2** (Cài đặt `install.sh`) | `[ ]` |
| 5 | `liva-cup-selftest` cho màn hình dọc, nhiệt/nguồn (`0x0`) và `--health` | **Làm xong ngay** (với `--display-transform 90 --skip-audio --skip-button --skip-led`) | **Màn DFR1262** (`180°`), **Mic XVF3800 + Loa `4 Ω 3 W`**, **Nút GPIO17**, **ESP32 WLED** (chạy lại không cờ `--skip-*`) | **Bước 3** (Tự kiểm phần cứng 7 bước) | `[ ]` |
| 6 | Ghép đôi SPAKE2 (PIN 6 số) với Windows (`LIVA_CUP_ENABLE`, `LIVA_CUP_BIND=lan:9443`, Firewall Private) | **Làm xong ngay** (giữ bền `paired_server.json` cho về sau) | — | **Bước 4** (Ghép đôi SPAKE2) | `[ ]` |
| 7 | Kiểm GPU (`chrome://gpu` = `Hardware accelerated` + `ANGLE`) & đo FPS thật qua `?fps=1` | **Làm sơ bộ** *(màn `60 Hz` → tối đa `60 FPS`, ghi rõ `Hz`)* | **Màn cốc DFR1262** (`50 Hz` → tối đa `50 FPS`, chốt tối thiểu `≥ 24 FPS` & `p95 ≤ 42 ms`; thử A/B nếu cần) | **Bước 5b, 5c, 5d** (GPU, `?fps=1`, DevTools SSH) | `[ ]` |
| 8 | Nói thử tiếng Việt, khớp khẩu hình viseme, loa `4 Ω 3 W` & nói chen (`barge-in`) + `liva-cup-check-audio` | **Chờ phần cứng** | **Mic ReSpeaker XVF3800 USB** + **Loa `4 Ω 3 W`** (cắm cổng JST PH 2,0 mm trên XVF3800) | **Bước 2** (`check-audio`), **Bước 3** (bước 2 selftest), **Bước 5a** (Thoại & barge-in) | `[ ]` |
| 9 | Đấu nút tắt mic vật lý trên đế cốc (`GPIO17`, `mute-button.conf`) | **Chờ phần cứng** | **Nút nhấn nhả PBS-11B** + vỏ/đế cốc | **Bước 3** (bước 3 selftest) & `RUNBOOK.md` §6b | `[ ]` |
| 10 | Nạp WLED, ghim IPv4 tĩnh ESP32, `wled.conf` + kiểm 3 màu vòng LED (`ABL 500 mA`) | **Chờ phần cứng** | **ESP32 LOLIN32 Lite** + **vòng `20 × WS2812B`** | **Bước 3** (bước 4 selftest) & `RUNBOOK.md` §6 | `[ ]` |
| 11 | Đo bền 30 phút `soak.sh --fail-on-throttle` | **Làm sơ bộ khi để hở** *(xác nhận nguồn/tản/RAM/CPU)* | **Vỏ cốc in 3D đóng nắp** + **Màn DFR1262** (**bắt buộc chạy lại** khi đóng nắp, chốt `T_SoC max < 75 °C`) | **Bước 6** (Đo bền 30 phút trong vỏ đóng nắp) | `[ ]` |
| 12 | Gom log `liva-cup-collect-logs` & cập nhật từ xa `update.sh` (kèm `--rollback`) | **Làm xong ngay** | — | **Bước 7** (Gom log & cập nhật từ xa) | `[ ]` |

---

## Khi linh kiện còn lại về — làm tiếp thế nào?
1. Giữ nguyên thẻ nhớ đã cài ở trên (không cần flash lại OS hay ghép đôi lại với Windows, trừ khi đổi IP router).
2. Cập nhật bản mới nhất từ `main` bằng một lệnh `./deploy/cup/update.sh` (như Bước 9B).
3. Đổi `~/.config/kanshi/config` sang `output HDMI-A-1 transform 180` cho màn DFR1262.
4. Gắn DFR1262 + ReSpeaker XVF3800 + loa `4 Ω 3 W` (+ nút GPIO17 / ESP32 WLED nếu có), rồi đi theo đúng các mục còn trống của **[BRINGUP-CHECKLIST.md](./BRINGUP-CHECKLIST.md)** (Bước 0 cáp/loa, Bước 2 `check-audio`, Bước 3 `liva-cup-selftest` không cờ `--skip-*`, Bước 5a–5c, và Bước 6 `soak.sh` 30 phút **trong vỏ cốc đóng nắp**).
