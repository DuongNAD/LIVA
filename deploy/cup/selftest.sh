#!/usr/bin/env bash
set -euo pipefail
# SEC-A2-08: khoá umask 077 từ đầu để mọi tệp tạm (gồm bản thu mic_3s.wav) chỉ chủ sở hữu đọc được (0600).
umask 077

# Bộ tự kiểm phần cứng 7 bước cho ngày lắp ráp Cốc Lyra trên Raspberry Pi 5 (Thẻ M39).
# Cài đặt thành `/usr/local/bin/liva-cup-selftest` bởi `deploy/cup/install.sh`.
#
# Các bước kiểm tra (mỗi bước in PASS, FAIL hoặc SKIP kèm hướng dẫn khắc phục):
#   1. Màn hình         : wlr-randr thấy output và đúng phép xoay 180°
#   2. Âm thanh         : liva-cup-check-audio + phát bíp 1s (hỏi c/k) + thu 3s tính dBFS
#   3. Nút trên đế      : bấm nút tắt mic trong 15s (đọc qua gpiomon)
#   4. LED WLED         : nếu đã cấu hình --wled-url -> đỏ, xanh lá, xanh dương (1s/màu)
#   5. Camera           : rpicam-hello --list-cameras (CHỈ liệt kê, tuyệt đối không chụp ảnh)
#   6. Nhiệt độ & nguồn : vcgencmd measure_temp & get_throttled (throttled != 0x0 => FAIL)
#   7. Cầu nối          : liva-cup-bridge --health (K3, chỉ đọc, không in bí mật)

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

NON_INTERACTIVE=0
SKIP_AUDIO=0
SKIP_BUTTON=0
SKIP_LED=0
ALLOW_LOOPBACK_FOR_TEST=0
DISPLAY_OUTPUT="${LIVA_CUP_DISPLAY_OUTPUT:-HDMI-A-1}"
DISPLAY_TRANSFORM="${LIVA_CUP_DISPLAY_TRANSFORM:-180}"
GPIO_CHIP="${LIVA_CUP_MUTE_GPIO_CHIP:-gpiochip0}"
GPIO_LINE="${LIVA_CUP_MUTE_GPIO_LINE:-17}"
BUTTON_TIMEOUT_SECS="${LIVA_SELFTEST_BUTTON_TIMEOUT:-15}"
WLED_URL="${LIVA_CUP_WLED_URL:-}"
STATE_DIR="${LIVA_CUP_STATE_DIR:-/var/lib/liva-cup-bridge}"
BRIDGE_BIN="${LIVA_CUP_BRIDGE_BIN:-liva-cup-bridge}"
SERVICE_USER="${LIVA_CUP_SERVICE_USER:-liva}"
AUDIO_CHECK_BIN="${LIVA_CUP_AUDIO_CHECK_BIN:-}"
TEMP_MAX_C="${LIVA_SELFTEST_MAX_TEMP_C:-80}"
SILENCE_DBFS_FLOOR="${LIVA_SELFTEST_SILENCE_DBFS:--80}"
LED_HOLD_SECS="${LIVA_SELFTEST_LED_HOLD_SECS:-1}"

WLED_RESOLVED_HOST=""
WLED_RESOLVED_PORT=""
WLED_RESOLVED_IP=""
WLED_NORMALIZED_BASE=""
WLED_VALIDATED=0

usage() {
  cat <<'EOF'
Sử dụng: liva-cup-selftest [tuỳ chọn]

Tự kiểm 7 bước phần cứng Cốc Lyra trên Raspberry Pi 5 (M39).
Thoát 0 khi mọi bước đều PASS hoặc SKIP; thoát 1 nếu có bất kỳ bước nào FAIL.

Tuỳ chọn:
  --non-interactive           Chế độ CI/container: các câu hỏi (c/k) thành SKIP
  --display-output <tên>      Tên cổng màn hình cần kiểm (mặc định: HDMI-A-1)
  --display-transform <góc>   Phép xoay màn hình kỳ vọng: normal, 90, 180, 270 (mặc định: 180)
  --skip-audio                Bỏ qua bước 2 (khi chưa gắn mic XVF3800 / loa; đánh dấu SKIP)
  --skip-button               Bỏ qua bước 3 (khi chưa gắn nút tắt mic GPIO17; đánh dấu SKIP)
  --skip-led                  Bỏ qua bước 4 và không kiểm WLED ở bước 7 (đánh dấu SKIP)
  --gpio-chip <chip>          Chip GPIO nút tắt mic (mặc định: gpiochip0)
  --gpio-line <line>          Số chân BCM GPIO nút tắt mic (mặc định: 17)
  --button-timeout <giây>     Thời gian chờ bấm nút ở bước 3 (mặc định: 15)
  --wled-url <http://...>     URL WLED cục bộ để kiểm 3 màu LED (tuỳ chọn; chỉ RFC1918 hoặc *.local phân giải về RFC1918)
  --allow-loopback-for-test   Chỉ dùng cho kiểm thử tự động: cho phép --wled-url trỏ tới 127.0.0.1 hoặc localhost (*.local vẫn bị cấm phân giải về loopback)
  --state-dir <dir>           Thư mục trạng thái cho --health (mặc định: /var/lib/liva-cup-bridge)
  --bridge-bin <lệnh/path>    Binary liva-cup-bridge (mặc định: liva-cup-bridge)
  --audio-check-bin <path>    Script liva-cup-check-audio (mặc định: tự dò trong PATH)
  --temp-max-c <độ_C>         Ngưỡng cảnh báo quá nhiệt CPU (mặc định: 80)
  -h, --help                  Hiển thị hướng dẫn này
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --non-interactive)
      NON_INTERACTIVE=1
      shift
      ;;
    --display-output)
      [[ $# -ge 2 && -n "${2:-}" ]] || { echo "[error] --display-output cần giá trị." >&2; exit 2; }
      DISPLAY_OUTPUT="$2"
      shift 2
      ;;
    --display-transform)
      [[ $# -ge 2 && -n "${2:-}" ]] || { echo "[error] --display-transform cần giá trị (normal|90|180|270)." >&2; exit 2; }
      DISPLAY_TRANSFORM="$2"
      shift 2
      ;;
    --skip-audio)
      SKIP_AUDIO=1
      shift
      ;;
    --skip-button)
      SKIP_BUTTON=1
      shift
      ;;
    --skip-led)
      SKIP_LED=1
      shift
      ;;
    --gpio-chip)
      [[ $# -ge 2 && -n "${2:-}" ]] || { echo "[error] --gpio-chip cần giá trị." >&2; exit 2; }
      GPIO_CHIP="$2"
      shift 2
      ;;
    --gpio-line)
      [[ $# -ge 2 && -n "${2:-}" ]] || { echo "[error] --gpio-line cần giá trị." >&2; exit 2; }
      GPIO_LINE="$2"
      shift 2
      ;;
    --button-timeout)
      [[ $# -ge 2 && -n "${2:-}" ]] || { echo "[error] --button-timeout cần số giây." >&2; exit 2; }
      BUTTON_TIMEOUT_SECS="$2"
      shift 2
      ;;
    --wled-url)
      [[ $# -ge 2 && -n "${2:-}" ]] || { echo "[error] --wled-url cần URL." >&2; exit 2; }
      WLED_URL="$2"
      shift 2
      ;;
    --allow-loopback-for-test)
      ALLOW_LOOPBACK_FOR_TEST=1
      shift
      ;;
    --state-dir)
      [[ $# -ge 2 && -n "${2:-}" ]] || { echo "[error] --state-dir cần đường dẫn." >&2; exit 2; }
      STATE_DIR="$2"
      shift 2
      ;;
    --bridge-bin)
      [[ $# -ge 2 && -n "${2:-}" ]] || { echo "[error] --bridge-bin cần đường dẫn." >&2; exit 2; }
      BRIDGE_BIN="$2"
      shift 2
      ;;
    --audio-check-bin)
      [[ $# -ge 2 && -n "${2:-}" ]] || { echo "[error] --audio-check-bin cần đường dẫn." >&2; exit 2; }
      AUDIO_CHECK_BIN="$2"
      shift 2
      ;;
    --temp-max-c)
      [[ $# -ge 2 && -n "${2:-}" ]] || { echo "[error] --temp-max-c cần số." >&2; exit 2; }
      TEMP_MAX_C="$2"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "[error] Tham số không hỗ trợ: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

case "$DISPLAY_TRANSFORM" in
  normal|90|180|270) ;;
  *)
    echo "[error] --display-transform không hợp lệ: '${DISPLAY_TRANSFORM}' (chỉ chấp nhận: normal, 90, 180, 270)." >&2
    exit 2
    ;;
esac

DISPLAY_TRANSFORM_LABEL="${DISPLAY_TRANSFORM}°"
if [[ "$DISPLAY_TRANSFORM" == "normal" ]]; then
  DISPLAY_TRANSFORM_LABEL="normal"
fi

TMP_WORK="$(mktemp -d "${TMPDIR:-/tmp}/liva-cup-selftest.XXXXXX")"
# shellcheck disable=SC2317
cleanup() {
  rm -rf "$TMP_WORK"
}
trap cleanup EXIT

STEP_TITLES=(
  "1. Màn hình (wlr-randr ${DISPLAY_TRANSFORM_LABEL})"
  "2. Âm thanh (XVF3800 bíp + thu 3s dBFS)"
  "3. Nút tắt mic trên đế (GPIO)"
  "4. LED vòng WLED"
  "5. Camera (chỉ liệt kê, không chụp)"
  "6. Nhiệt độ và nguồn (vcgencmd)"
  "7. Cầu nối (liva-cup-bridge --health)"
)
STEP_RESULTS=("SKIP" "SKIP" "SKIP" "SKIP" "SKIP" "SKIP" "SKIP")
STEP_DETAILS=("" "" "" "" "" "" "")
FAIL_COUNT=0
PASS_COUNT=0
SKIP_COUNT=0

record_step() {
  local idx="$1"
  local status="$2"
  local detail="$3"
  local fix="${4:-}"
  STEP_RESULTS[idx]="$status"
  STEP_DETAILS[idx]="$detail"
  case "$status" in
    PASS) PASS_COUNT=$((PASS_COUNT + 1)) ;;
    SKIP) SKIP_COUNT=$((SKIP_COUNT + 1)) ;;
    FAIL) FAIL_COUNT=$((FAIL_COUNT + 1)) ;;
  esac
  printf '[%s] %s — %s\n' "$status" "${STEP_TITLES[$idx]}" "$detail"
  if [[ "$status" == "FAIL" && -n "$fix" ]]; then
    printf '       Cách sửa: %s\n' "$fix"
  fi
}

# Hỏi câu hỏi có/không (c/k). Trả 0 = có, 1 = không, 2 = SKIP (non-interactive).
ask_yes_no() {
  local prompt="$1"
  if [[ "$NON_INTERACTIVE" -eq 1 ]]; then
    printf '[SKIP] Câu hỏi tương tác (%s) bỏ qua do --non-interactive.\n' "$prompt"
    return 2
  fi
  local ans=""
  while true; do
    printf '%s (c/k): ' "$prompt"
    if ! IFS= read -r ans; then
      return 2
    fi
    case "$(printf '%s' "$ans" | tr '[:upper:]' '[:lower:]' | tr -d '[:space:]')" in
      c|co|y|yes) return 0 ;;
      k|khong|n|no) return 1 ;;
      *) echo "Vui lòng nhập 'c' (có) hoặc 'k' (không)." ;;
    esac
  done
}

# Tạo tệp WAV 1 giây tần số 440 Hz PCM 16-bit LE 16 kHz mono không cần sox.
generate_beep_wav() {
  local out_wav="$1"
  if command -v python3 >/dev/null 2>&1; then
    python3 - "$out_wav" <<'PY'
import math, struct, sys, wave
out = sys.argv[1]
rate = 16000
frames = bytearray()
for i in range(rate):
    sample = int(12000 * math.sin(2.0 * math.pi * 440.0 * i / rate))
    frames += struct.pack("<h", sample)
with wave.open(out, "wb") as wf:
    wf.setnchannels(1)
    wf.setsampwidth(2)
    wf.setframerate(rate)
    wf.writeframes(frames)
PY
    return 0
  fi
  if command -v perl >/dev/null 2>&1; then
    perl -e '
      my $out = $ARGV[0];
      my $rate = 16000;
      my $n = $rate;
      my $data = "";
      for (my $i = 0; $i < $n; $i++) {
        my $s = int(12000 * sin(2 * 3.14159265358979 * 440 * $i / $rate));
        $data .= pack("s<", $s);
      }
      my $data_len = length($data);
      my $hdr = pack("A4 V A4 A4 V v v V V v v A4 V",
        "RIFF", 36 + $data_len, "WAVE", "fmt ", 16, 1, 1, $rate, $rate * 2, 2, 16, "data", $data_len);
      open(my $fh, ">:raw", $out) or die $!;
      print $fh $hdr, $data;
      close($fh);
    ' "$out_wav"
    return 0
  fi
  return 1
}

# Tính mức âm RMS (dBFS) của tệp WAV PCM 16-bit LE (bỏ qua 44 byte header).
# In ra mức dBFS dạng số thực (hoặc "-inf" nếu im hoàn toàn).
measure_wav_dbfs() {
  local wav_path="$1"
  if [[ ! -s "$wav_path" ]]; then
    echo "EMPTY"
    return 1
  fi
  if command -v python3 >/dev/null 2>&1; then
    python3 - "$wav_path" <<'PY'
import math, struct, sys, wave
path = sys.argv[1]
try:
    with wave.open(path, "rb") as wf:
        raw = wf.readframes(wf.getnframes())
        sw = wf.getsampwidth()
except Exception:
    with open(path, "rb") as f:
        data = f.read()
    raw = data[44:] if len(data) > 44 else b""
    sw = 2
if sw != 2 or len(raw) < 2:
    print("EMPTY")
    sys.exit(1)
count = len(raw) // 2
samples = struct.unpack(f"<{count}h", raw[:count * 2])
sum_sq = sum(s * s for s in samples)
rms = math.sqrt(sum_sq / count)
if rms <= 0.0:
    print("-inf")
else:
    dbfs = 20.0 * math.log10(rms / 32768.0)
    print(f"{dbfs:.1f}")
PY
    return $?
  fi
  if command -v perl >/dev/null 2>&1; then
    perl -e '
      my $path = $ARGV[0];
      open(my $fh, "<:raw", $path) or do { print "EMPTY\n"; exit 1; };
      local $/;
      my $buf = <$fh>;
      close($fh);
      if (!defined($buf) || length($buf) <= 46) { print "EMPTY\n"; exit 1; }
      my $pcm = substr($buf, 44);
      my $count = int(length($pcm) / 2);
      my @s = unpack("s<" x $count, $pcm);
      my $sum_sq = 0;
      $sum_sq += $_ * $_ for @s;
      my $rms = sqrt($sum_sq / $count);
      if ($rms <= 0) { print "-inf\n"; }
      else { printf "%.1f\n", 20 * (log($rms / 32768.0) / log(10)); }
    ' "$wav_path"
    return $?
  fi
  echo "NO_CALC"
  return 1
}

# Kiểm tra chuỗi có phải IPv4 hợp lệ (không nhận số 0 dẫn đầu tránh nhầm bát phân) và thuộc dải RFC1918.
is_rfc1918_ipv4() {
  local ip="$1"
  if [[ "$ip" =~ ^([0-9]{1,3})\.([0-9]{1,3})\.([0-9]{1,3})\.([0-9]{1,3})$ ]]; then
    local r1="${BASH_REMATCH[1]}"
    local r2="${BASH_REMATCH[2]}"
    local r3="${BASH_REMATCH[3]}"
    local r4="${BASH_REMATCH[4]}"
    if [[ "$r1" =~ ^0[0-9]+$ || "$r2" =~ ^0[0-9]+$ || "$r3" =~ ^0[0-9]+$ || "$r4" =~ ^0[0-9]+$ ]]; then
      return 1
    fi
    local o1=$((10#$r1))
    local o2=$((10#$r2))
    local o3=$((10#$r3))
    local o4=$((10#$r4))
    if (( o1 > 255 || o2 > 255 || o3 > 255 || o4 > 255 )); then
      return 1
    fi
    if (( o1 == 10 )) \
      || (( o1 == 172 && o2 >= 16 && o2 <= 31 )) \
      || (( o1 == 192 && o2 == 168 )); then
      return 0
    fi
  fi
  return 1
}

is_loopback_127_0_0_1() {
  local ip="$1"
  [[ "$ip" == "127.0.0.1" ]]
}

# Phân giải trước tên miền *.local thành danh sách IP duy nhất (chống DNS/mDNS rebinding, SEC-A2-05).
resolve_mdns_local_ips() {
  local host_lc="$1"
  local port="$2"
  local raw=""
  if command -v getent >/dev/null 2>&1; then
    raw="$(getent ahosts "$host_lc" 2>/dev/null | awk 'NF { if (!seen[$1]++) print $1 }' || true)"
    if [[ -z "$raw" ]]; then
      raw="$(getent ahostsv4 "$host_lc" 2>/dev/null | awk 'NF { if (!seen[$1]++) print $1 }' || true)"
    fi
  elif command -v python3 >/dev/null 2>&1; then
    raw="$(python3 - "$host_lc" "$port" <<'PY' 2>/dev/null || true
import socket, sys
host, port = sys.argv[1], int(sys.argv[2])
seen = []
for info in socket.getaddrinfo(host, port, socket.AF_UNSPEC, socket.SOCK_STREAM):
    ip = info[4][0].split("%", 1)[0]
    if ip not in seen:
        seen.append(ip)
for ip in seen:
    print(ip)
PY
)"
  else
    return 1
  fi
  if [[ -z "$raw" ]]; then
    return 1
  fi
  printf '%s\n' "$raw"
  return 0
}

# Kiểm tra URL WLED hợp lệ khớp ràng buộc chống SSRF của wled.rs (SEC-CUP-01 / SEC-A2-05):
# chỉ chấp nhận http://<host>[:<port>][/], KHÔNG userinfo (@), KHÔNG path/query/fragment,
# host chỉ được là IPv4 RFC1918 (10/8, 172.16/12, 192.168/16) hoặc *.local phân giải toàn bộ sang RFC1918.
# 127.0.0.1 và localhost bị từ chối mặc định; chỉ mở khi truyền tường minh --allow-loopback-for-test.
validate_wled_url() {
  local url="$1"
  WLED_RESOLVED_HOST=""
  WLED_RESOLVED_PORT=""
  WLED_RESOLVED_IP=""
  WLED_NORMALIZED_BASE=""
  WLED_VALIDATED=0

  if [[ "$url" != http://* ]]; then
    return 1
  fi
  local rest="${url#http://}"
  # Chấp nhận tối đa một dấu '/' ở cuối; cấm mọi path, query (?), fragment (#), userinfo (@), khoảng trắng.
  rest="${rest%/}"
  if [[ -z "$rest" || "$rest" == *"/"* || "$rest" == *"?"* || "$rest" == *"#"* || "$rest" == *"@"* || "$rest" =~ [[:space:]] ]]; then
    return 1
  fi
  # Cấm IPv6 literal (ví dụ [fe80::1]) để không lọt link-local hoặc địa chỉ không nằm trong allowlist.
  if [[ "$rest" == *"["* || "$rest" == *"]"* ]]; then
    return 1
  fi

  local host="$rest"
  local port=""
  if [[ "$rest" == *:* ]]; then
    host="${rest%%:*}"
    port="${rest#*:}"
    if [[ ! "$port" =~ ^[0-9]+$ ]] || (( port < 1 || port > 65535 )); then
      return 1
    fi
  fi
  local effective_port="${port:-80}"

  local host_lc
  host_lc="$(printf '%s' "$host" | tr '[:upper:]' '[:lower:]')"
  local normalized_base="http://${host_lc}"
  if [[ -n "$port" ]]; then
    normalized_base="${normalized_base}:${port}"
  fi

  if [[ "$host_lc" == "localhost" ]]; then
    if [[ "$ALLOW_LOOPBACK_FOR_TEST" -eq 1 ]]; then
      WLED_RESOLVED_HOST="localhost"
      WLED_RESOLVED_PORT="$effective_port"
      WLED_RESOLVED_IP="127.0.0.1"
      WLED_NORMALIZED_BASE="$normalized_base"
      WLED_VALIDATED=1
      return 0
    fi
    return 1
  fi

  if [[ "$host_lc" =~ ^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?\.local$ ]]; then
    local resolved_ips=""
    if ! resolved_ips="$(resolve_mdns_local_ips "$host_lc" "$effective_port")"; then
      return 1
    fi
    local first_ip=""
    local ip=""
    while IFS= read -r ip; do
      [[ -n "$ip" ]] || continue
      # Mọi IP phân giải của *.local đều phải thuộc RFC1918 (từ chối loopback, link-local, public, IPv6).
      if ! is_rfc1918_ipv4 "$ip"; then
        return 1
      fi
      if [[ -z "$first_ip" ]]; then
        first_ip="$ip"
      fi
    done <<< "$resolved_ips"
    if [[ -z "$first_ip" ]]; then
      return 1
    fi
    WLED_RESOLVED_HOST="$host_lc"
    WLED_RESOLVED_PORT="$effective_port"
    WLED_RESOLVED_IP="$first_ip"
    WLED_NORMALIZED_BASE="$normalized_base"
    WLED_VALIDATED=1
    return 0
  fi

  if is_rfc1918_ipv4 "$host_lc"; then
    WLED_NORMALIZED_BASE="$normalized_base"
    WLED_VALIDATED=1
    return 0
  fi
  if [[ "$ALLOW_LOOPBACK_FOR_TEST" -eq 1 ]] && is_loopback_127_0_0_1 "$host_lc"; then
    WLED_NORMALIZED_BASE="$normalized_base"
    WLED_VALIDATED=1
    return 0
  fi
  return 1
}

# ── Bước 1: Màn hình (wlr-randr, đúng phép xoay 180°) ─────────────────────────
step_1_display() {
  echo ""
  echo "=== ${STEP_TITLES[0]} ==="
  if ! command -v wlr-randr >/dev/null 2>&1; then
    record_step 0 "FAIL" \
      "Không tìm thấy lệnh wlr-randr." \
      "Cài wlr-randr (sudo apt-get install -y wlr-randr) và đảm bảo chạy trong phiên Wayland labwc."
    return 0
  fi

  local out=""
  if ! out="$(WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-0}" wlr-randr 2>&1)"; then
    record_step 0 "FAIL" \
      "wlr-randr lỗi: $(printf '%s' "$out" | head -n 1)" \
      "Bật Desktop Auto-login (labwc) và đặt WAYLAND_DISPLAY=wayland-0 rồi thử lại."
    return 0
  fi

  if [[ -z "$out" ]]; then
    record_step 0 "FAIL" \
      "wlr-randr không trả về output nào." \
      "Kiểm tra cáp micro-HDMI (cạnh rộng quay lên) và nguồn micro-USB 22-24 AWG của màn DFR1262."
    return 0
  fi

  # Trích khối của DISPLAY_OUTPUT (nếu thấy) hoặc toàn bộ đầu ra nếu chỉ có 1 output.
  local block=""
  block="$(printf '%s\n' "$out" | awk -v target="$DISPLAY_OUTPUT" '
    /^[^[:space:]]/ { in_target = ($1 == target) }
    in_target { print }
  ')"
  if [[ -z "$block" ]]; then
    record_step 0 "FAIL" \
      "Không thấy cổng hiển thị '${DISPLAY_OUTPUT}' trong wlr-randr." \
      "Chạy 'wlr-randr' xem tên cổng thật rồi truyền --display-output <tên_cổng> (mặc định HDMI-A-1)."
    return 0
  fi

  if printf '%s\n' "$block" | grep -qiE 'Enabled:[[:space:]]*no'; then
    record_step 0 "FAIL" \
      "Cổng '${DISPLAY_OUTPUT}' đang tắt (Enabled: no)." \
      "Kiểm tra cáp màn hình DFR1262 và cấu hình ~/.config/kanshi/config."
    return 0
  fi

  if ! printf '%s\n' "$block" | grep -qiE "Transform:[[:space:]]*${DISPLAY_TRANSFORM}([[:space:]]|$)"; then
    local cur_tf=""
    cur_tf="$(printf '%s\n' "$block" | grep -i 'Transform:' | head -n 1 | xargs || true)"
    record_step 0 "FAIL" \
      "Cổng '${DISPLAY_OUTPUT}' chưa đúng phép xoay ${DISPLAY_TRANSFORM_LABEL} (${cur_tf:-không rõ Transform})." \
      "Chạy: WAYLAND_DISPLAY=wayland-0 wlr-randr --output ${DISPLAY_OUTPUT} --transform ${DISPLAY_TRANSFORM} và kiểm ~/.config/kanshi/config."
    return 0
  fi

  record_step 0 "PASS" "Phát hiện ${DISPLAY_OUTPUT} đang bật với Transform: ${DISPLAY_TRANSFORM}."
}

# ── Bước 2: Âm thanh (liva-cup-check-audio + bíp 1s + thu 3s dBFS) ────────────
step_2_audio() {
  echo ""
  echo "=== ${STEP_TITLES[1]} ==="
  if [[ "$SKIP_AUDIO" -eq 1 ]]; then
    record_step 1 "SKIP" "Đã bỏ qua kiểm tra âm thanh theo cờ --skip-audio (chưa gắn ReSpeaker XVF3800 / loa)."
    return 0
  fi
  local check_bin="$AUDIO_CHECK_BIN"
  if [[ -z "$check_bin" ]]; then
    if command -v liva-cup-check-audio >/dev/null 2>&1; then
      check_bin="liva-cup-check-audio"
    elif [[ -x "$SCRIPT_DIR/check-pi-audio.sh" ]]; then
      check_bin="$SCRIPT_DIR/check-pi-audio.sh"
    fi
  fi

  if [[ -z "$check_bin" ]]; then
    record_step 1 "FAIL" \
      "Không tìm thấy liva-cup-check-audio." \
      "Chạy lại sudo deploy/cup/install.sh để cài /usr/local/bin/liva-cup-check-audio."
    return 0
  fi

  local check_out=""
  if ! check_out="$("$check_bin" 2>&1)"; then
    record_step 1 "FAIL" \
      "liva-cup-check-audio báo lỗi: $(printf '%s' "$check_out" | head -n 1)" \
      "Cắm ReSpeaker XVF3800 USB và đặt sink mặc định bằng: wpctl set-default <SINK_ID_XVF3800>."
    return 0
  fi

  if ! command -v aplay >/dev/null 2>&1 || ! command -v arecord >/dev/null 2>&1; then
    record_step 1 "FAIL" \
      "Thiếu công cụ alsa-utils (aplay hoặc arecord)." \
      "Cài alsa-utils: sudo apt-get install -y alsa-utils."
    return 0
  fi

  local beep_wav="$TMP_WORK/beep_1s.wav"
  local rec_wav="$TMP_WORK/mic_3s.wav"
  if ! generate_beep_wav "$beep_wav"; then
    record_step 1 "FAIL" \
      "Không tạo được mẫu tiếng bíp 1 giây (thiếu python3 và perl)." \
      "Cài python3 (sudo apt-get install -y python3)."
    return 0
  fi

  echo "Đang phát tiếng bíp 1 giây qua loa XVF3800..."
  if ! aplay -q -D default "$beep_wav"; then
    record_step 1 "FAIL" \
      "Lệnh aplay thất bại khi phát tiếng bíp 1 giây." \
      "Kiểm tra PipeWire/WirePlumber và dây loa 4Ω 3W cắm vào cổng JST PH 2.0mm trên XVF3800."
    return 0
  fi

  local heard_note="nghe: OK"
  local ask_rc=0
  ask_yes_no "Bạn có nghe thấy tiếng bíp 1 giây từ loa cốc không?" || ask_rc=$?
  if [[ "$ask_rc" -eq 1 ]]; then
    record_step 1 "FAIL" \
      "Người dùng xác nhận không nghe thấy tiếng bíp 1 giây." \
      "Kiểm tra giắc loa JST PH 2.0mm dưới mặt đáy XVF3800 và âm lượng bằng 'wpctl get-volume @DEFAULT_AUDIO_SINK@'."
    return 0
  elif [[ "$ask_rc" -eq 2 ]]; then
    heard_note="hỏi nghe: SKIP"
  fi

  echo "Đang thu âm micro 3 giây để đo mức tín hiệu (dBFS)..."
  if ! arecord -q -D default -f S16_LE -r 16000 -c 1 -d 3 "$rec_wav"; then
    record_step 1 "FAIL" \
      "Lệnh arecord thất bại khi thu micro 3 giây." \
      "Kiểm tra cáp USB XVF3800 và chạy 'arecord -l'."
    return 0
  fi

  local dbfs=""
  if ! dbfs="$(measure_wav_dbfs "$rec_wav")"; then
    record_step 1 "FAIL" \
      "Không đo được dBFS từ bản thu 3 giây ($dbfs)." \
      "Kiểm tra tệp thu và cài python3 nếu thiếu."
    return 0
  fi

  echo "Mức âm thu được (3s RMS): ${dbfs} dBFS"
  if [[ "$dbfs" == "-inf" ]]; then
    record_step 1 "FAIL" \
      "Bản thu 3 giây im hoàn toàn (-inf dBFS)." \
      "Kiểm tra nút Mute LED đỏ trên bo ReSpeaker XVF3800 hoặc nguồn thu mặc định trong wpctl."
    return 0
  fi

  local is_silent=0
  if awk -v val="$dbfs" -v floor="$SILENCE_DBFS_FLOOR" 'BEGIN { exit !(val <= floor) }'; then
    is_silent=1
  fi
  if [[ "$is_silent" -eq 1 ]]; then
    record_step 1 "FAIL" \
      "Bản thu 3 giây quá nhỏ / im lặng (${dbfs} dBFS <= ${SILENCE_DBFS_FLOOR} dBFS)." \
      "Bỏ tắt mic trên bo XVF3800 (LED đỏ tắt), nói gần mic khi thu và kiểm 'wpctl status'."
    return 0
  fi

  record_step 1 "PASS" "XVF3800 đạt chuẩn (${heard_note}, thu 3s: ${dbfs} dBFS)."
}

# ── Bước 3: Nút tắt mic trên đế (GPIO17 / gpiomon) ────────────────────────────
step_3_button() {
  echo ""
  echo "=== ${STEP_TITLES[2]} ==="
  if [[ "$SKIP_BUTTON" -eq 1 ]]; then
    record_step 2 "SKIP" "Đã bỏ qua kiểm tra nút tắt mic GPIO theo cờ --skip-button (chưa gắn nút PBS-11B)."
    return 0
  fi
  if ! command -v gpiomon >/dev/null 2>&1; then
    if [[ "$NON_INTERACTIVE" -eq 1 ]]; then
      record_step 2 "SKIP" "Không có gpiomon trong --non-interactive."
    else
      record_step 2 "FAIL" \
        "Không tìm thấy lệnh gpiomon." \
        "Cài gói gpiod: sudo apt-get install -y gpiod (và đảm bảo user thuộc nhóm gpio)."
    fi
    return 0
  fi

  local wait_secs="$BUTTON_TIMEOUT_SECS"
  if [[ "$NON_INTERACTIVE" -eq 1 && "$wait_secs" -gt 2 ]]; then
    wait_secs=2
  fi

  echo "Hãy bấm nút tắt mic trên đế (chân 11 / GPIO${GPIO_LINE}) trong ${wait_secs} giây..."
  local mon_rc=0
  local -a gpiomon_cmd
  # libgpiod v2 (Trixie: gpiomon v2.x) đổi cú pháp: dùng -c <chip>, --edges=falling, --num-events=1.
  # libgpiod v1.6 (Bookworm: gpiomon v1.x) dùng -n 1 -f <chip> <line>.
  if gpiomon --version 2>&1 | grep -qE '(^|[[:space:]])v?2\.[0-9]'; then
    gpiomon_cmd=(gpiomon -c "$GPIO_CHIP" --bias=pull-up --edges=falling --num-events=1 "$GPIO_LINE")
  else
    gpiomon_cmd=(gpiomon --bias=pull-up -n 1 -f "$GPIO_CHIP" "$GPIO_LINE")
  fi
  if command -v timeout >/dev/null 2>&1; then
    timeout "${wait_secs}s" "${gpiomon_cmd[@]}" >/dev/null 2>&1 || mon_rc=$?
  else
    "${gpiomon_cmd[@]}" >/dev/null 2>&1 || mon_rc=$?
  fi

  if [[ "$mon_rc" -eq 0 ]]; then
    record_step 2 "PASS" "Đã bắt được cạnh nhấn nút trên ${GPIO_CHIP} line ${GPIO_LINE}."
  elif [[ "$mon_rc" -eq 124 && "$NON_INTERACTIVE" -eq 1 ]]; then
    record_step 2 "SKIP" "Hết ${wait_secs}s chờ bấm nút trong --non-interactive."
  elif [[ "$mon_rc" -eq 124 ]]; then
    record_step 2 "FAIL" \
      "Không nhận được tín hiệu bấm nút sau ${wait_secs} giây." \
      "Kiểm dây nút PBS-11B nối chân 11 (GPIO17) và chân 9 (GND), hoặc dừng tạm liva-cup-bridge nếu đang giữ line."
  else
    record_step 2 "FAIL" \
      "gpiomon báo lỗi (exit ${mon_rc}) trên ${GPIO_CHIP} line ${GPIO_LINE}." \
      "Kiểm quyền nhóm gpio ('groups'), chip đúng trên Pi 5 (gpiochip4/gpiochip0) hoặc tạm dừng liva-cup-bridge."
  fi
}

# ── Bước 4: LED vòng WLED (tuỳ chọn) ──────────────────────────────────────────
step_4_led() {
  echo ""
  echo "=== ${STEP_TITLES[3]} ==="
  if [[ "$SKIP_LED" -eq 1 ]]; then
    record_step 3 "SKIP" "Đã bỏ qua kiểm tra vòng LED WLED theo cờ --skip-led (chưa gắn ESP32 WLED)."
    return 0
  fi
  if [[ -z "$WLED_URL" ]]; then
    record_step 3 "SKIP" "Chưa cấu hình WLED (truyền --wled-url http://<ip-lan> hoặc đặt LIVA_CUP_WLED_URL để kiểm LED)."
    return 0
  fi

  if ! validate_wled_url "$WLED_URL"; then
    record_step 3 "FAIL" \
      "URL WLED không hợp lệ, không phân giải được về RFC1918, hoặc thuộc dải cấm SSRF: ${WLED_URL}" \
      "Chỉ dùng địa chỉ http://<IP_LAN_RFC1918_hoặc_tên.local_về_RFC1918> của ESP32 WLED (cấm loopback 127.0.0.1/localhost và link-local 169.254.x.x ở chế độ thường)."
    return 0
  fi

  if ! command -v curl >/dev/null 2>&1; then
    record_step 3 "FAIL" \
      "Thiếu lệnh curl để gọi API WLED." \
      "Cài curl: sudo apt-get install -y curl."
    return 0
  fi

  local base="${WLED_NORMALIZED_BASE:-${WLED_URL%/}}"
  local color_names=("đỏ" "xanh lá" "xanh dương")
  local color_rgb=("[255,0,0]" "[0,255,0]" "[0,0,255]")
  local idx
  for idx in 0 1 2; do
    echo "Bật LED màu ${color_names[$idx]} (${LED_HOLD_SECS}s)..."
    local body="{\"on\":true,\"bri\":64,\"seg\":[{\"id\":0,\"fx\":0,\"col\":[${color_rgb[$idx]}]}]}"
    local curl_args=(-fsS --max-redirs 0 --max-time 3 -H 'Content-Type: application/json' -d "$body")
    if [[ -n "$WLED_RESOLVED_HOST" && -n "$WLED_RESOLVED_PORT" && -n "$WLED_RESOLVED_IP" ]]; then
      curl_args+=(--resolve "${WLED_RESOLVED_HOST}:${WLED_RESOLVED_PORT}:${WLED_RESOLVED_IP}")
    fi
    if ! curl "${curl_args[@]}" "${base}/json/state" >/dev/null; then
      record_step 3 "FAIL" \
        "Không gửi được lệnh LED màu ${color_names[$idx]} tới ${base}/json/state." \
        "Kiểm nguồn 5V vòng LED, kết nối Wi-Fi ESP32 WLED và thử 'curl ${base}/json/info'."
      return 0
    fi
    sleep "$LED_HOLD_SECS"
  done

  local ask_rc=0
  ask_yes_no "Bạn có thấy vòng LED sáng lần lượt đỏ -> xanh lá -> xanh dương không?" || ask_rc=$?
  if [[ "$ask_rc" -eq 1 ]]; then
    record_step 3 "FAIL" \
      "Người dùng xác nhận LED không hiển thị đủ 3 màu." \
      "Kiểm chân dữ liệu GPIO16 (+ trở 330Ω), dây GND chung và số lượng LED (20 WS2812B) trong WLED."
  elif [[ "$ask_rc" -eq 2 ]]; then
    record_step 3 "SKIP" "Đã gửi đủ 3 lệnh màu tới ${base}; bước xác nhận mắt người SKIP (--non-interactive)."
  else
    record_step 3 "PASS" "LED WLED tại ${base} hiển thị đủ đỏ, xanh lá, xanh dương."
  fi
}

# ── Bước 5: Camera (rpicam-hello --list-cameras, CHỈ liệt kê, KHÔNG chụp) ─────
step_5_camera() {
  echo ""
  echo "=== ${STEP_TITLES[4]} ==="
  if ! command -v rpicam-hello >/dev/null 2>&1; then
    record_step 4 "SKIP" "Không có lệnh rpicam-hello (camera là tuỳ chọn ở v1; cài rpicam-apps nếu cần kiểm)."
    return 0
  fi

  local cam_out=""
  local cam_rc=0
  cam_out="$(rpicam-hello --list-cameras 2>&1)" || cam_rc=$?
  if [[ "$cam_rc" -ne 0 ]]; then
    record_step 4 "FAIL" \
      "rpicam-hello --list-cameras thoát lỗi (exit ${cam_rc})." \
      "Kiểm cáp FPC camera CSI trên Pi 5 và cập nhật firmware/rpicam-apps."
    return 0
  fi

  if printf '%s\n' "$cam_out" | grep -qiE 'No cameras available'; then
    record_step 4 "SKIP" "Không phát hiện camera gắn vào Pi 5 (tính năng camera tắt cứng ở v1)."
    return 0
  fi

  local cam_line=""
  cam_line="$(printf '%s\n' "$cam_out" | grep -E '^[[:space:]]*[0-9]+[[:space:]]*:' | head -n 1 | xargs || true)"
  if [[ -n "$cam_line" ]]; then
    record_step 4 "PASS" "Phát hiện camera (chỉ liệt kê, không chụp): ${cam_line}."
  else
    record_step 4 "PASS" "rpicam-hello --list-cameras hoàn tất (chỉ liệt kê, không chụp)."
  fi
}

# ── Bước 6: Nhiệt độ và nguồn (vcgencmd measure_temp & get_throttled) ─────────
step_6_thermal_power() {
  echo ""
  echo "=== ${STEP_TITLES[5]} ==="
  if ! command -v vcgencmd >/dev/null 2>&1; then
    record_step 5 "FAIL" \
      "Không tìm thấy lệnh vcgencmd." \
      "Kiểm cài đặt raspi-utils trên Raspberry Pi OS Trixie / Bookworm (sudo apt-get install -y raspi-utils)."
    return 0
  fi

  local temp_out=""
  if ! temp_out="$(vcgencmd measure_temp 2>&1)"; then
    record_step 5 "FAIL" \
      "vcgencmd measure_temp thất bại: $(printf '%s' "$temp_out" | head -n 1)" \
      "Kiểm quyền truy cập /dev/vcio hoặc chạy trên Raspberry Pi OS chuẩn."
    return 0
  fi

  local throttled_out=""
  if ! throttled_out="$(vcgencmd get_throttled 2>&1)"; then
    record_step 5 "FAIL" \
      "vcgencmd get_throttled thất bại: $(printf '%s' "$throttled_out" | head -n 1)" \
      "Kiểm quyền truy cập /dev/vcio hoặc firmware Pi 5."
    return 0
  fi

  local temp_num=""
  temp_num="$(printf '%s\n' "$temp_out" | sed -nE "s/.*temp=([0-9]+(\.[0-9]+)?).*/\1/p" | head -n 1)"
  local hex_raw=""
  hex_raw="$(printf '%s\n' "$throttled_out" | sed -nE 's/.*throttled=0[xX]([0-9a-fA-F]+).*/\1/p' | head -n 1)"

  if [[ -z "$temp_num" || -z "$hex_raw" ]]; then
    record_step 5 "FAIL" \
      "Không phân tích được đầu ra vcgencmd (temp='${temp_out}', throttled='${throttled_out}')." \
      "Chạy trực tiếp 'vcgencmd measure_temp && vcgencmd get_throttled' để kiểm tra."
    return 0
  fi

  local throttled_val=$((16#${hex_raw}))
  if [[ "$throttled_val" -ne 0 ]]; then
    local reasons=()
    (( throttled_val & 0x1 )) && reasons+=("đang sụt áp")
    (( throttled_val & 0x2 )) && reasons+=("đang giới hạn xung ARM")
    (( throttled_val & 0x4 )) && reasons+=("đang bị throttle")
    (( throttled_val & 0x8 )) && reasons+=("đang chạm ngưỡng nhiệt mềm")
    (( throttled_val & 0x10000 )) && reasons+=("đã từng sụt áp")
    (( throttled_val & 0x20000 )) && reasons+=("đã từng giới hạn xung ARM")
    (( throttled_val & 0x40000 )) && reasons+=("đã từng bị throttle")
    (( throttled_val & 0x80000 )) && reasons+=("đã từng chạm ngưỡng nhiệt mềm")
    local reason_str="cờ 0x${hex_raw}"
    if [[ "${#reasons[@]}" -gt 0 ]]; then
      reason_str="$(IFS=', '; printf '%s' "${reasons[*]}")"
    fi
    record_step 5 "FAIL" \
      "Nhiệt độ ${temp_num}°C, phát hiện throttle: throttled=0x${hex_raw} (${reason_str})." \
      "Dùng nguồn 27W USB-C PD (5V/5A) chính hãng cho Pi 5 và kiểm tra quạt Active Cooler."
    return 0
  fi

  if awk -v t="$temp_num" -v max_t="$TEMP_MAX_C" 'BEGIN { exit !(t >= max_t) }'; then
    record_step 5 "FAIL" \
      "Nhiệt độ CPU quá cao: ${temp_num}°C (>= ${TEMP_MAX_C}°C), throttled=0x0." \
      "Kiểm tra tản nhiệt Active Cooler, keo/miếng dẫn nhiệt và luồng gió trong vỏ cốc."
    return 0
  fi

  record_step 5 "PASS" "Nhiệt độ ${temp_num}°C (< ${TEMP_MAX_C}°C), nguồn ổn định (throttled=0x${hex_raw})."
}

# ── Bước 7: Cầu nối (liva-cup-bridge --health) ───────────────────────────────
step_7_bridge_health() {
  echo ""
  echo "=== ${STEP_TITLES[6]} ==="
  if ! command -v "$BRIDGE_BIN" >/dev/null 2>&1 && [[ ! -x "$BRIDGE_BIN" ]]; then
    record_step 6 "FAIL" \
      "Không tìm thấy binary '${BRIDGE_BIN}'." \
      "Chạy sudo deploy/cup/install.sh --bin <đường_dẫn_liva-cup-bridge> để cài /usr/local/bin/liva-cup-bridge."
    return 0
  fi

  local args=(--health --state-dir "$STATE_DIR")
  if [[ -n "$WLED_URL" && "$SKIP_LED" -eq 0 && "$WLED_VALIDATED" -eq 1 ]]; then
    args+=(--wled-url "$WLED_URL")
    if [[ "$ALLOW_LOOPBACK_FOR_TEST" -eq 1 ]]; then
      args+=(--allow-loopback-wled-for-test)
    fi
  fi

  local health_out=""
  local health_rc=0
  # SEC-A2-08: khi chạy bằng root/sudo, luôn hạ quyền sang user dịch vụ (liva) và fail-closed nếu không hạ quyền được.
  if [[ "$(id -u)" -eq 0 ]]; then
    if ! id -u "$SERVICE_USER" >/dev/null 2>&1; then
      record_step 6 "FAIL" \
        "Đang chạy bằng root nhưng không tồn tại user dịch vụ '${SERVICE_USER}'; từ chối gọi --health bằng root (fail-closed)." \
        "Chạy sudo deploy/cup/install.sh để tạo user hệ thống '${SERVICE_USER}' rồi thử lại."
      return 0
    fi
    if command -v runuser >/dev/null 2>&1; then
      health_out="$(runuser -u "$SERVICE_USER" -- "$BRIDGE_BIN" "${args[@]}" 2>&1)" || health_rc=$?
    elif command -v sudo >/dev/null 2>&1; then
      health_out="$(sudo -n -u "$SERVICE_USER" -- "$BRIDGE_BIN" "${args[@]}" 2>&1)" || health_rc=$?
    else
      record_step 6 "FAIL" \
        "Đang chạy bằng root nhưng thiếu runuser/sudo để hạ quyền sang '${SERVICE_USER}' khi gọi --health." \
        "Cài util-linux (runuser) hoặc chạy liva-cup-selftest dưới tài khoản thường."
      return 0
    fi
  else
    # K25: /var/lib/liva-cup-bridge có quyền 0700 liva:liva nên user thường (vd: pi) không đọc được trực tiếp;
    # nếu chạy thẳng --health thì bridge im lặng báo cup_identity_present=no / paired=no.
    # Khi không đọc được $STATE_DIR, thử chuyển sang user dịch vụ qua sudo -n -u; không được thì báo FAIL rõ ràng.
    if [[ -e "$STATE_DIR" && ! -r "$STATE_DIR" ]]; then
      if command -v sudo >/dev/null 2>&1 && id -u "$SERVICE_USER" >/dev/null 2>&1 \
        && sudo -n -u "$SERVICE_USER" true 2>/dev/null; then
        health_out="$(sudo -n -u "$SERVICE_USER" -- "$BRIDGE_BIN" "${args[@]}" 2>&1)" || health_rc=$?
      else
        record_step 6 "FAIL" \
          "Không đủ quyền đọc thư mục trạng thái '${STATE_DIR}' (quyền 0700 ${SERVICE_USER}:${SERVICE_USER}) — dừng để tránh báo sai 'paired: no'." \
          "Chạy 'sudo -u ${SERVICE_USER} ${BRIDGE_BIN} --health --state-dir ${STATE_DIR}' hoặc cấp sudo NOPASSWD cho user hiện tại rồi thử lại."
        return 0
      fi
    else
      health_out="$("$BRIDGE_BIN" "${args[@]}" 2>&1)" || health_rc=$?
    fi
  fi
  printf '%s\n' "$health_out"

  if [[ "$health_rc" -ne 0 ]]; then
    record_step 6 "FAIL" \
      "liva-cup-bridge --health thoát lỗi (exit ${health_rc})." \
      "Kiểm tra 'sudo journalctl -u liva-cup-bridge -n 50 --no-pager' và quyền thư mục ${STATE_DIR}."
    return 0
  fi

  if printf '%s\n' "$health_out" | grep -qiE 'corrupt|hỏng định dạng|fail-closed'; then
    record_step 6 "FAIL" \
      "liva-cup-bridge --health phát hiện tệp trạng thái hỏng trong ${STATE_DIR}." \
      "Kiểm tra tệp trong ${STATE_DIR} (paired_server.json / mic_mute_state.json) và ghép đôi lại nếu cần."
    return 0
  fi

  local ver_line=""
  ver_line="$(printf '%s\n' "$health_out" | grep -E '^version' | head -n 1 | xargs || true)"
  record_step 6 "PASS" "liva-cup-bridge --health đạt (${ver_line:-OK})."
}

echo "========================================================================"
echo "LIVA CUP — TỰ KIỂM PHẦN CỨNG 7 BƯỚC (M39)"
echo "========================================================================"
if [[ "$NON_INTERACTIVE" -eq 1 ]]; then
  echo "Chế độ: --non-interactive (các câu hỏi tương tác sẽ là SKIP)"
else
  echo "Chế độ: tương tác (trả lời c/k theo hướng dẫn trên màn hình)"
fi

step_1_display
step_2_audio
step_3_button
step_4_led
step_5_camera
step_6_thermal_power
step_7_bridge_health

echo ""
echo "========================================================================"
echo "TỔNG KẾT TỰ KIỂM PHẦN CỨNG (PASS=${PASS_COUNT}, SKIP=${SKIP_COUNT}, FAIL=${FAIL_COUNT})"
echo "========================================================================"
for i in 0 1 2 3 4 5 6; do
  printf '| %-42s | %-4s | %s\n' "${STEP_TITLES[$i]}" "${STEP_RESULTS[$i]}" "${STEP_DETAILS[$i]}"
done
echo "========================================================================"

if [[ "$FAIL_COUNT" -ne 0 ]]; then
  echo "[FAIL] Có ${FAIL_COUNT} bước không đạt. Xem dòng 'Cách sửa' ở trên trước khi lắp vỏ." >&2
  exit 1
fi

echo "[OK] Đủ 7/7 bước hoàn tất (không có FAIL)."
exit 0
