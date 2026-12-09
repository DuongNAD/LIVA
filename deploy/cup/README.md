# Đóng gói LIVA Cup Bridge cho Raspberry Pi 5 (`Pi OS Trixie & Bookworm arm64`, M24 / K72)

Thư mục `deploy/cup/` đóng gói dịch vụ `liva-cup-bridge` (PR `#38`), script kiểm cấu hình âm thanh USB XVF3800 (`QD-CUP-SPEAKER`), và autostart Chromium kiosk xoay màn hình `180°` (`CR7`) cho Raspberry Pi 5.

> - **Người dùng cuối** (ghép đôi, ý nghĩa màn hình & đèn LED, cách tắt/xoá dữ liệu U20): xem [Hướng dẫn người dùng Cốc Lyra](../../docs/03-phat-trien-van-hanh/06-huong-dan-nguoi-dung-coc-lyra.md).
> - **Bật Pi 5 sớm với màn HDMI thường** (khi chưa có màn cốc/mic/loa/LED): xem [Hướng dẫn bật Pi sớm (`EARLY-BRINGUP.md`)](EARLY-BRINGUP.md).
> - **Cài đặt phần cứng từng bước trên Raspberry Pi 5**: xem [Sổ tay bringup Raspberry Pi 5](RUNBOOK.md) và [Giấy nghiệm thu 1 trang ngày lắp](BRINGUP-CHECKLIST.md).

## 1. Thành phần trong `deploy/cup/`

| Tệp | Đích cài đặt trên Pi | Vai trò |
|---|---|---|
| `build-arm64.sh` | Chạy trên Mac/Linux build | Build `liva-cup-bridge` (`aarch64-unknown-linux-gnu`) trong container `rust:1.100-bookworm` (`--platform linux/arm64`) — binary glibc 2.36 chạy được trên cả Trixie lẫn Bookworm |
| `liva-cup-bridge.service` | `/etc/systemd/system/liva-cup-bridge.service` | Unit systemd chạy dưới user `liva:liva`, `StateDirectoryMode=0700`, `NoNewPrivileges`, `ProtectSystem=strict`, `ProtectHome=true`, `MemoryDenyWriteExecute=true`, `SystemCallArchitectures=native` |
| `mute-button.conf.example` | `/etc/systemd/system/liva-cup-bridge.service.d/mute-button.conf` *(tuỳ chọn)* | Drop-in systemd mẫu kích hoạt nút tắt mic phần mềm trên đế (`--mute-button-gpio 17`, `SupplementaryGroups=gpio`, M34) |
| `kiosk-autostart.sh` | `/usr/local/bin/liva-cup-kiosk` | Xoay màn hình `wlr-randr --transform 180` (`CR7`), chờ `http://127.0.0.1:9444/cup.html?profile=pi`, mở Chromium Wayland `--kiosk` ở hồ sơ hiển thị nhẹ `pi` (trần scale `1.0`, bật MSAA, trần `30 FPS` → `25 FPS` thực tế trên màn `50 Hz`, tắt contact shadow/blur), tắt bong bóng dịch trang (`--disable-features=Translate`); hỗ trợ biến tuỳ chọn `LIVA_CUP_USE_ANGLE` (`gles`) và `LIVA_CUP_REMOTE_DEBUG_PORT` (chỉ nghe `127.0.0.1`, mặc định tắt) |
| `liva-cup-kiosk.desktop` | `/etc/xdg/autostart/liva-cup-kiosk.desktop` | Autostart giao diện cốc khi phiên desktop Wayland (`labwc`) đăng nhập |
| `check-pi-audio.sh` | `/usr/local/bin/liva-cup-check-audio` | Kiểm tra thiết bị phát mặc định **là ReSpeaker XVF3800 USB** (từ chối HDMI / `vc4hdmi` / onboard) theo `QD-CUP-SPEAKER` |
| `51-liva-xvf3800-default.conf` | `/etc/wireplumber/wireplumber.conf.d/51-liva-xvf3800-default.conf` | Quy tắc WirePlumber `0.5.x` SPA-JSON (**Pi OS Trixie**, đường chính `QD-PI-0812`) tự ưu tiên ReSpeaker XVF3800 USB làm Audio Sink (`2500`) & Source (`3000`) mặc định (đã kiểm `wpexec` trong container, chưa chạy trên Pi 5 thật) |
| `51-liva-xvf3800-default.lua` | `/etc/wireplumber/main.lua.d/51-liva-xvf3800-default.lua` | Quy tắc WirePlumber `0.4.x` Lua (Pi OS Bookworm) tương đương file `.conf` ở trên (`install.sh` tự chọn theo `wireplumber --version`; chưa chạy trên Pi 5 thật) |
| `selftest.sh` | `/usr/local/bin/liva-cup-selftest` | Bộ tự kiểm phần cứng 7 bước cho ngày lắp ráp trên Pi 5 (màn hình, âm thanh `umask 077`, nút tắt mic GPIO17, LED WLED chỉ cho RFC1918 hoặc `*.local` phân giải về RFC1918 + `--resolve`, liệt kê camera, nhiệt/nguồn `vcgencmd`, cầu nối `--health` tự hạ quyền sang user `liva` khi chạy `sudo`); hỗ trợ `--display-transform`, `--skip-audio`, `--skip-button`, `--skip-led` cho giai đoạn bật Pi sớm và `--allow-loopback-for-test` cho kiểm thử |
| `collect-logs.sh` | `/usr/local/bin/liva-cup-collect-logs` | Gom gói log chẩn đoán (`/var/tmp/liva-cup-logs-<giờ>.tar.gz`, quyền `0600`), giới hạn tệp soak CSV `<= 20 MiB`, tự che bí mật (cả dạng `key=val`, JSON lẫn cờ dòng lệnh cách khoảng trắng như `--password ...`) và không bao giờ đọc `/var/lib/liva-cup-bridge` |
| `soak.sh` | Chạy trực tiếp trên Pi 5 | Đo bền 30 phút (trong vỏ cốc đóng nắp) nhiệt độ SoC (`measure_temp`), nhiệt PMIC (`measure_temp pmic`), xung GPU V3D (`measure_clock v3d`), cờ throttle (`get_throttled`, đạt khi `0x0`), %CPU & RSS của Chromium và `liva-cup-bridge`, xuất CSV |
| `install.sh` | Chạy bằng `sudo` | Cài đặt idempotent: tạo user hệ thống `liva` (thêm vào nhóm `gpio` nếu có), cài binary/scripts/unit/web, giữ `/var/lib/liva-cup-bridge` quyền `0700` |
| `uninstall.sh` | Chạy bằng `sudo` | Gỡ idempotent (giữ nguyên dữ liệu ghép đôi trừ khi truyền `--purge-state`) |
| `update.sh` | Chạy trên Mac / Linux / Windows (Git Bash) | Cập nhật từ xa binary + gói web qua `ssh`/`scp`, kiểm `sha256`, sao lưu `.prev`, chặn `--service` bắt đầu bằng `-`, chờ `liva-cup-bridge --health` dưới user `liva` (fail-closed, không chạy bằng `root`) trong 30 giây và **tự động quay lui** về `.prev` nếu lỗi; hỗ trợ `--rollback` thủ công |
| `test-in-container.sh` | Chạy trên Mac/Linux có Docker | Bộ kiểm thử "Pi giả lập" 5 bước lặp lại được trên cả `debian:trixie` lẫn `debian:bookworm` (`arm64` qua `--runtime-image`): build, `cargo test`, `systemd-analyze verify` + kiểm quy tắc WirePlumber (`0.5` `.conf` + NC trên Trixie; `0.4` `.lua` trên Bookworm) + `install`/`uninstall` ×2, bridge phục vụ `cup.html` kèm token `0600`, `selftest` (cú pháp `gpiomon` v1/v2) + NC throttle + `test-sec-a2.sh` + `shellcheck` |
| `test-sec-a2.sh` | Chạy trên Mac / Linux / Windows (Git Bash) | Bộ kiểm thử hồi quy và đối chứng âm cho 4 mục an ninh `SEC-A2-05`, `-08`, `-09`, `-10` trong `deploy/cup/` |
| `EARLY-BRINGUP.md` | Hướng dẫn bật Pi sớm | Quy trình tự đứng được từng bước cho bộ Pi 5 + màn HDMI thường trước khi màn cốc, mic, loa, LED về |
| `RUNBOOK.md` | Tài liệu vận hành | Sổ tay bringup từng bước, bảng kiểm sau cài và xử lý sự cố cho Raspberry Pi 5 |
| `BRINGUP-CHECKLIST.md` | Bản in 1 trang | Giấy nghiệm thu 7 bước cho ngày lắp phần cứng Pi 5 thật |

## 2. Build & kiểm thử "Pi giả lập" trên máy Mac Apple Silicon (không cần cài cross-toolchain lên host)

```bash
./deploy/cup/build-arm64.sh /tmp/cup-arm64-out
file /tmp/cup-arm64-out/liva-cup-bridge
# -> ELF 64-bit LSB pie executable, ARM aarch64
```

Kiểm thử trọn gói 5 bước trong container Debian Trixie và Bookworm `arm64` (mỗi khi sửa `liva-cup-bridge` hoặc tệp trong `deploy/cup/`):

```bash
./deploy/cup/test-in-container.sh --runtime-image debian:trixie
./deploy/cup/test-in-container.sh --runtime-image debian:bookworm
```

Script tự đọc phiên bản image `rust:<ver>-bookworm` từ `deploy/cup/build-arm64.sh`, chạy tuần tự:
1. Build release `liva-cup-bridge` (`aarch64`) qua `build-arm64.sh`.
2. Chạy `cargo test --locked -p liva-cup-bridge` trong `rust:<ver>-bookworm --platform linux/arm64`.
3. Trong container Debian Bookworm `arm64` có `systemd`: chạy `install.sh` hai lần, `systemd-analyze verify /etc/systemd/system/liva-cup-bridge.service`, `uninstall.sh` hai lần và `--purge-state`.
4. Khởi chạy `liva-cup-bridge` dưới user `liva`, xác nhận HTTP 200 tại `http://127.0.0.1:9444/cup.html` kèm `<meta name="liva-cup-token">` khớp `/var/lib/liva-cup-bridge/session.token` (`600 liva:liva`).

Kết thúc luôn in bảng `PASS`/`FAIL` kèm thời gian từng bước và thoát khác `0` nếu có bất kỳ bước nào hỏng. Hỗ trợ `--deploy-dir <dir>` để thử đối chứng âm trên bản sao tạm của unit systemd mà không sửa file repo.

## 3. Cài đặt trên Raspberry Pi 5

Sau khi copy binary `liva-cup-bridge`, bundle web (`liva-ui/dist`, gồm `cup.html`), và thư mục `deploy/cup/` sang Pi:

```bash
sudo ./deploy/cup/install.sh \
  --bin ./liva-cup-bridge \
  --web-dir ./liva-ui-dist
```

Gỡ cài đặt khi cần:

```bash
sudo ./deploy/cup/uninstall.sh              # Giữ lại pairing tại /var/lib/liva-cup-bridge
sudo ./deploy/cup/uninstall.sh --purge-state # Xoá sạch cả dữ liệu ghép đôi
```

### 3.1 Cập nhật từ xa từ máy tính & quay lui (`.prev`, M40)

Sau lần cài đầu, có thể đẩy bản mới `liva-cup-bridge` và `liva-ui/dist` trực tiếp từ macOS, Linux hoặc Windows (Git Bash) mà không lưu mật khẩu hay khoá SSH (dùng SSH agent hoặc `--identity`):

```bash
./deploy/cup/update.sh \
  --host lyra-cup.local \
  --user liva-admin \
  --bin /tmp/cup-arm64-out/liva-cup-bridge \
  --web-dir ./liva-ui/dist
```

Script tự chép vào thư mục tạm qua `scp`, đối chiếu `sha256`, lưu bản cũ sang `.prev`, thay bản mới, khởi động lại `liva-cup-bridge.service`, rồi kiểm tra `liva-cup-bridge --health` trong tối đa 30 giây. Nếu dịch vụ hoặc `--health` thất bại, script **tự động quay lui** về `.prev` và thoát mã khác `0`. Khi cần quay lui thủ công:

```bash
./deploy/cup/update.sh --host lyra-cup.local --user liva-admin --rollback
```

## 4. Checklist các bước còn lại trên Raspberry Pi 5 thật (khi phần cứng về ~11/12)

> Phần mềm trong `deploy/cup/` đã được kiểm chứng trên container Debian Trixie và Bookworm `arm64` (`systemd-analyze verify`, quy tắc WirePlumber 0.5/0.4 qua `wpexec` kèm NC, cài/gỡ hai lần, bridge trả `cup.html` kèm token `0600`, `selftest` + `shellcheck`). Các bước phần cứng dưới đây **chưa chạy trên Pi 5 thật** và được thực hiện trực tiếp khi nhận Pi 5 + DFR1262 + XVF3800:

1. **Flash OS & cập nhật hệ thống:**
   - Flash Raspberry Pi OS Desktop (64-bit, Debian **Trixie** — bản chọn chính thức theo `QD-PI-0812`, dùng Wayland `labwc`; cũng tương thích Bookworm).
   - Nối màn hình AMOLED DFR1262 (`1080×2400`) và cấp nguồn 5 V / 5 A cho Pi 5 + Active Cooler.
2. **Cấu hình hiển thị & xoay `180°` cố định (`CR7`):**
   - Kiểm tra tên cổng thật bằng `wlr-randr` (thường là `HDMI-A-1`). Nếu khác `HDMI-A-1`, đặt `LIVA_CUP_DISPLAY_OUTPUT` hoặc lưu cấu hình vào `~/.config/kanshi/config`:
     ```text
     profile {
       output HDMI-A-1 transform 180
     }
     ```
   - Xác nhận Chromium kiosk mở toàn màn hình đúng chiều theo chân đế in 3D (tail FPC hướng lên `+Z`).
3. **Cắm loa vào ReSpeaker XVF3800 USB & kiểm chứng âm thanh (`QD-CUP-SPEAKER`):**
   - Cắm dây loa trực tiếp vào cổng loa trên mạch ReSpeaker XVF3800 (LM48511), **không** dùng jack 3.5/HDMI của Pi để bảo đảm `hardware_aec`.
   - Cắm XVF3800 vào cổng USB của Pi 5 (`install.sh` tự cài quy tắc WirePlumber `51-liva-xvf3800-default.conf` trên Trixie hoặc `.lua` trên Bookworm để ưu tiên XVF3800; nếu cần đặt tay thì dùng `wpctl status` → `wpctl set-default <ID>`).
   - Chạy `liva-cup-check-audio` và bảo đảm thoát mã `0` (`Playback mặc định (USB): reSpeaker XVF3800...`).
4. **Kiểm chứng nối ghép E2E qua Wi-Fi LAN:**
   - Trên LIVA Windows desktop (mạng `Private`): bật `LIVA_CUP_ENABLE=1` và `LIVA_CUP_BIND=lan:9443`.
   - Mở giao diện ghép đôi trên Cốc hoặc gọi lệnh IPC `cup:pair_start` từ dashboard LIVA, nhập mã PIN 6 số để cất danh tính và thông tin máy chủ vào `/var/lib/liva-cup-bridge/cup_identity.json` và `paired_server.json` (`0600`).
   - Thử nói một câu tiếng Việt qua mic XVF3800 và xác nhận nhận phản hồi âm thanh + viseme khớp trên màn hình AMOLED, và barge-in dừng loa ngay khi ngắt lời.
5. **Đo nhiệt độ & FPS thực tế (trong vỏ cốc đóng nắp):**
   - Mặc định `kiosk-autostart.sh` mở `http://127.0.0.1:9444/cup.html?profile=pi` (hồ sơ nhẹ cho Pi 5: trần render scale `1.0`, trần `30 FPS` / `33 ms` → trên màn `50 Hz` chỉ vẽ cách nhịp nên thực tế đạt **`25 FPS`**, ngưỡng đạt **`≥ 24 FPS` ổn định, `p95 ≤ ~42 ms`**; bật WebGL MSAA; tắt bóng tiếp xúc, quét hộp bao click-through và `backdrop-filter: blur`). Có thể bật dòng đo FPS thật góc màn hình (đọc `FPS_METRICS` của `avatarWorker.ts`, mặc định tắt) bằng `LIVA_CUP_URL="http://127.0.0.1:9444/cup.html?profile=pi&fps=1"`, bật `--use-angle=gles` qua `LIVA_CUP_USE_ANGLE=gles` (tuyệt đối không thêm `--ignore-gpu-blocklist`), và mở DevTools từ xa chỉ trên loopback cho đường hầm `ssh -L 9222:localhost:9222 <user>@lyra-cup` qua `LIVA_CUP_REMOTE_DEBUG_PORT=9222` (mặc định tắt).
   - Chạy `./deploy/cup/soak.sh --minutes 30 --interval 10 --fail-on-throttle` **khi đã đóng nắp vỏ cốc** (ghi CSV `measure_temp`, `measure_temp pmic`, `measure_clock v3d`, `get_throttled=0x0` và RSS/CPU) và đối chiếu các bước thử A/B trong `BRINGUP-CHECKLIST.md` nếu FPS `< 24`.

## 5. Thử "Cốc Lyra ảo" trên máy tính không cần Raspberry Pi (`npm run cup:demo`, K14)

Nếu chưa có phần cứng Pi 5 (hoặc muốn kiểm thử nhanh giao diện `cup.html` + đường truyền Body Link v1 trên macOS / Windows / Linux), chạy đúng **một lệnh** từ gốc repository (sau `npm install`):

```bash
npm run cup:demo
```

Lệnh `scripts/cup-demo.mjs` tự động thực hiện trọn gói:
1. Build `liva-ui/dist/cup.html` (`npm run build:ui`) và hai binary Rust `liva-sim` + `liva-cup-bridge` (`cargo build -j 2 -p liva-body-sim -p liva-cup-bridge`) nếu chưa có sẵn (tôn trọng `CARGO_TARGET_DIR`).
2. Khởi chạy `liva-sim --tls --pair` trên một cổng loopback trống (TLS 1.3 mTLS + SPAKE2 thật, không dùng `--insecure-loopback-dev`) và `liva-cup-bridge` tại `http://127.0.0.1:9444` với thư mục state tạm quyền `0700`.
3. Tự ghép đôi SPAKE2 cục bộ qua WebSocket `/ws` (không in mã PIN hay token phiên ra terminal), rồi mở trình duyệt tới `http://127.0.0.1:9444/cup.html` ở trạng thái **Đã nối LIVA · Đã ghép đôi**.
4. Nhấn nút nói (hoặc phím `Space`) để gửi âm thanh mẫu tới `liva-sim` và xem Lyra phản hồi + nhép môi; bấm phím `I`/`F1` (hoặc chạm 3 lần thanh trạng thái) để mở bảng thông tin; nhấn `Ctrl+C` để dừng sạch cả hai tiến trình và xoá thư mục state tạm. *(Lưu ý: checkout sạch không kèm tệp mô hình nặng `liva-ui/public/models/vrm/Liva.vrm`; kết nối, âm thanh và giao diện điều khiển vẫn hoạt động đầy đủ, đặt thêm tệp VRM trước khi build nếu muốn hiện hình đại diện 3D.)*

Một số cờ hữu ích:

```bash
npm run cup:demo -- --profile pi     # Mở giao diện với hồ sơ tối ưu nhẹ cho Pi (?profile=pi)
npm run cup:demo -- --no-open        # Chỉ dựng dịch vụ và in URL, không tự mở trình duyệt
npm run cup:demo -- --manual-pair    # Giữ trạng thái "Chưa ghép đôi" để kiểm thử màn hình chờ
npm run cup:demo -- --smoke          # Tự ghép đôi, xác nhận connected rồi tắt sạch và thoát 0
```
