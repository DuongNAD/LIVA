#!/usr/bin/env bash
set -euo pipefail

# Kiểm thử "Pi giả lập" lặp lại được trong container Debian Trixie / Bookworm arm64 (Thẻ M35, M39, K72).
# Gồm 5 bước độc lập, đo thời gian từng bước, in bảng PASS/FAIL và thoát != 0 nếu có bước hỏng:
#   1. Build binary arm64 bằng deploy/cup/build-arm64.sh (giữ image rust:<ver>-bookworm để chạy được trên cả Bookworm & Trixie)
#   2. Chạy cargo test -p liva-cup-bridge trong image rust:<bản trong build-arm64.sh>-bookworm (linux/arm64)
#   3. Trong container Debian Trixie hoặc Bookworm arm64 có systemd + wireplumber:
#      install.sh x2, kiểm quy tắc WirePlumber (0.5 .conf + NC xoá .conf trên Trixie; 0.4 .lua trên Bookworm),
#      systemd-analyze verify, uninstall.sh x2 (+ --purge-state, gỡ cả 2 loại quy tắc)
#   4. Chạy liva-cup-bridge dưới user liva, xác nhận trả cup.html có <meta name="liva-cup-token"> và token/identity quyền 0600
#   5. Chạy liva-cup-selftest --non-interactive với phần cứng giả (gồm cú pháp gpiomon v1/v2) + NC throttle + shellcheck

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"

DEPLOY_DIR="$SCRIPT_DIR"
RUNTIME_IMAGE="${LIVA_PI_RUNTIME_IMAGE:-}"
TARGET_VOL="${LIVA_PI_TARGET_VOL:-liva-cup-arm64-target}"
CARGO_VOL="${LIVA_PI_CARGO_VOL:-liva-cup-arm64-cargo}"
KEEP_ARTIFACTS=0
OUT_DIR=""

usage() {
  cat <<'EOF'
Sử dụng: ./deploy/cup/test-in-container.sh [tuỳ chọn]

Chạy bộ kiểm thử 5 bước "Pi giả lập" cho liva-cup-bridge trong container linux/arm64:
  1. build-arm64.sh -> binary ELF aarch64
  2. cargo test -p liva-cup-bridge trong rust:<ver>-bookworm (--platform linux/arm64)
  3. Container Debian Trixie/Bookworm arm64 có systemd + wireplumber: install.sh x2, kiểm quy tắc WirePlumber (+ NC trên Trixie), systemd-analyze verify, uninstall.sh x2
  4. Bridge chạy dưới user liva trả http://127.0.0.1:9444/cup.html kèm token 0600
  5. Tự kiểm phần cứng 7 bước (selftest.sh, gpiomon v1/v2) + NC throttle + shellcheck

Tuỳ chọn:
  --deploy-dir <dir>      Thư mục deploy/cup dùng cho bước 3 & 4 (mặc định: deploy/cup của repo;
                          hữu ích khi chạy đối chứng âm với bản sao tạm của unit systemd)
  --runtime-image <img>   Image Debian Trixie hoặc Bookworm arm64 cho bước 3, 4 & 5
                          (ví dụ: debian:trixie, debian:bookworm, rust:1.100-trixie; mặc định:
                          dùng chung image rust:<ver>-bookworm lấy từ build-arm64.sh)
  --out-dir <dir>         Thư mục tạm chứa binary build ra (mặc định: mktemp)
  --keep-artifacts        Không xoá thư mục tạm khi kết thúc
  -h, --help              Hiển thị hướng dẫn này
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --deploy-dir)
      if [[ $# -lt 2 || -z "${2:-}" ]]; then
        echo "[error] --deploy-dir cần một đường dẫn thư mục." >&2
        exit 2
      fi
      DEPLOY_DIR="$2"
      shift 2
      ;;
    --runtime-image)
      if [[ $# -lt 2 || -z "${2:-}" ]]; then
        echo "[error] --runtime-image cần tên image Docker." >&2
        exit 2
      fi
      RUNTIME_IMAGE="$2"
      shift 2
      ;;
    --out-dir)
      if [[ $# -lt 2 || -z "${2:-}" ]]; then
        echo "[error] --out-dir cần một đường dẫn thư mục." >&2
        exit 2
      fi
      OUT_DIR="$2"
      KEEP_ARTIFACTS=1
      shift 2
      ;;
    --keep-artifacts)
      KEEP_ARTIFACTS=1
      shift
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

# Lấy đúng phiên bản rust:<ver>-bookworm khai báo mặc định trong build-arm64.sh.
extract_build_image() {
  local build_script="$SCRIPT_DIR/build-arm64.sh"
  local detected=""
  if [[ -f "$build_script" ]]; then
    detected="$(sed -nE 's/.*LIVA_PI_BUILD_IMAGE:-(rust:[^"}]+).*/\1/p' "$build_script" | head -n 1)"
  fi
  if [[ -z "$detected" ]]; then
    echo "[error] Không đọc được image Rust mặc định từ $build_script" >&2
    return 1
  fi
  printf '%s\n' "$detected"
}

BUILD_IMAGE="${LIVA_PI_BUILD_IMAGE:-$(extract_build_image)}"
if [[ -z "$RUNTIME_IMAGE" ]]; then
  RUNTIME_IMAGE="$BUILD_IMAGE"
fi

if [[ ! -d "$DEPLOY_DIR" ]]; then
  echo "[error] Không thấy thư mục deploy: $DEPLOY_DIR" >&2
  exit 2
fi
DEPLOY_DIR="$(cd "$DEPLOY_DIR" && pwd)"

if ! command -v docker >/dev/null 2>&1; then
  echo "[error] Không tìm thấy lệnh 'docker' trong PATH." >&2
  exit 1
fi
if ! docker info >/dev/null 2>&1; then
  echo "[error] Docker daemon không chạy. Hãy mở Docker Desktop rồi thử lại." >&2
  exit 1
fi

TEMP_CREATED=0
if [[ -z "$OUT_DIR" ]]; then
  OUT_DIR="$(mktemp -d "${TMPDIR:-/tmp}/liva-cup-container-test.XXXXXX")"
  TEMP_CREATED=1
else
  mkdir -p "$OUT_DIR"
  OUT_DIR="$(cd "$OUT_DIR" && pwd)"
fi

# shellcheck disable=SC2317
cleanup() {
  if [[ "$TEMP_CREATED" -eq 1 && "$KEEP_ARTIFACTS" -eq 0 && -n "$OUT_DIR" && -d "$OUT_DIR" ]]; then
    rm -rf "$OUT_DIR"
  fi
}
trap cleanup EXIT

STEP_NAMES=(
  "1. build-arm64.sh"
  "2. cargo test -p liva-cup-bridge (arm64)"
  "3. systemd-analyze + install/uninstall x2"
  "4. bridge serves cup.html + token 0600"
  "5. selftest 7 bước + NC throttle + shellcheck"
)
STEP_STATUS=("PENDING" "PENDING" "PENDING" "PENDING" "PENDING")
STEP_DURATION=(0 0 0 0 0)
STEP_NOTES=("" "" "" "" "")
OVERALL_FAIL=0

run_step() {
  local idx="$1"
  local start_ts end_ts rc=0
  echo ""
  echo "========================================================================"
  echo "[STEP $((idx + 1))/5] ${STEP_NAMES[$idx]}"
  echo "========================================================================"
  start_ts="$(date +%s)"
  case "$idx" in
    0) step_1_build_arm64 || rc=$? ;;
    1) step_2_cargo_test_arm64 || rc=$? ;;
    2) step_3_systemd_install_uninstall || rc=$? ;;
    3) step_4_bridge_serves_cup_html || rc=$? ;;
    4) step_5_selftest_and_shellcheck || rc=$? ;;
    *) rc=2 ;;
  esac
  end_ts="$(date +%s)"
  STEP_DURATION[idx]=$((end_ts - start_ts))
  if [[ "$rc" -eq 0 ]]; then
    STEP_STATUS[idx]="PASS"
  else
    STEP_STATUS[idx]="FAIL"
    OVERALL_FAIL=1
  fi
}

step_1_build_arm64() {
  if ! LIVA_PI_BUILD_IMAGE="$BUILD_IMAGE" \
    LIVA_PI_TARGET_VOL="$TARGET_VOL" \
    LIVA_PI_CARGO_VOL="$CARGO_VOL" \
    "$SCRIPT_DIR/build-arm64.sh" "$OUT_DIR"; then
    STEP_NOTES[0]="build-arm64.sh thất bại"
    return 1
  fi

  local bin="$OUT_DIR/liva-cup-bridge"
  if [[ ! -x "$bin" ]]; then
    STEP_NOTES[0]="thiếu binary tại $bin"
    echo "[FAIL] Không thấy binary executable tại $bin" >&2
    return 1
  fi

  local file_desc=""
  if command -v file >/dev/null 2>&1; then
    file_desc="$(file "$bin")"
    echo "[info] $file_desc"
    if [[ "$file_desc" != *"aarch64"* && "$file_desc" != *"ARM aarch64"* ]]; then
      STEP_NOTES[0]="binary không phải ELF aarch64"
      echo "[FAIL] Binary không phải ELF aarch64: $file_desc" >&2
      return 1
    fi
  fi
  STEP_NOTES[0]="ELF aarch64 ($BUILD_IMAGE)"
}

step_2_cargo_test_arm64() {
  if ! docker run --rm --platform linux/arm64 \
    -v "$REPO_ROOT:/src:ro" \
    -v "$TARGET_VOL:/tmp/cup-target" \
    -v "$CARGO_VOL:/usr/local/cargo/registry" \
    -w /src \
    -e CARGO_TARGET_DIR=/tmp/cup-target \
    "$BUILD_IMAGE" \
    bash -c '
      set -euo pipefail
      export PATH="/usr/local/cargo/bin:$PATH"
      cargo test --locked -p liva-cup-bridge -j 2 -- --test-threads 2
    '; then
    STEP_NOTES[1]="cargo test thất bại ($BUILD_IMAGE)"
    return 1
  fi
  STEP_NOTES[1]="$BUILD_IMAGE (--locked)"
}

step_3_systemd_install_uninstall() {
  local bin="$OUT_DIR/liva-cup-bridge"
  if [[ ! -x "$bin" ]]; then
    STEP_NOTES[2]="bỏ qua vì bước 1 thất bại"
    echo "[FAIL] Không có binary từ bước 1 để cài thử." >&2
    return 1
  fi

  if ! docker run --rm -i --platform linux/arm64 \
    -v "$bin:/tmp/in/liva-cup-bridge:ro" \
    -v "$DEPLOY_DIR:/tmp/in/cup:ro" \
    "$RUNTIME_IMAGE" \
    bash -s <<'INNER'; then
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive

if ! command -v systemd-analyze >/dev/null 2>&1 || ! command -v wireplumber >/dev/null 2>&1; then
  apt-get update -qq
  apt-get install -y -qq --no-install-recommends systemd wireplumber >/dev/null
fi

CODENAME="$(sed -nE 's/^VERSION_CODENAME="?([^"]+)"?$/\1/p' /etc/os-release | head -n 1)"
WP_VER="$(wireplumber --version 2>&1 | sed -nE 's/.*libwireplumber[[:space:]]+([0-9]+\.[0-9]+\.[0-9]+).*/\1/p' | head -n 1)"
echo "[step3] Runtime OS=${CODENAME:-unknown}, WirePlumber=${WP_VER:-unknown}"

cp -a /tmp/in/cup /tmp/cup-stage

echo "[step3] install.sh lần 1..."
bash /tmp/cup-stage/install.sh \
  --bin /tmp/in/liva-cup-bridge \
  --allow-placeholder-web \
  --no-systemctl

echo "[step3] install.sh lần 2 (idempotent)..."
bash /tmp/cup-stage/install.sh \
  --bin /tmp/in/liva-cup-bridge \
  --allow-placeholder-web \
  --no-systemctl

state_meta="$(stat -c '%a %U:%G' /var/lib/liva-cup-bridge)"
echo "[step3] /var/lib/liva-cup-bridge => $state_meta"
if [[ "$state_meta" != "700 liva:liva" ]]; then
  echo "[FAIL] Quyền/chủ /var/lib/liva-cup-bridge sai: $state_meta (kỳ vọng: 700 liva:liva)" >&2
  exit 1
fi

test -x /usr/local/bin/liva-cup-bridge
test -x /usr/local/bin/liva-cup-selftest
test -f /opt/liva-cup/web/cup.html
test -f /etc/systemd/system/liva-cup-bridge.service

WP_LUA="/etc/wireplumber/main.lua.d/51-liva-xvf3800-default.lua"
WP_CONF="/etc/wireplumber/wireplumber.conf.d/51-liva-xvf3800-default.conf"
WP_MAJOR="${WP_VER%%.*}"
WP_REST="${WP_VER#*.}"
WP_MINOR="${WP_REST%%.*}"

if [[ -n "$WP_MAJOR" && -n "$WP_MINOR" ]] && (( WP_MAJOR > 0 || (WP_MAJOR == 0 && WP_MINOR >= 5) )); then
  echo "[step3] Kiểm quy tắc WirePlumber 0.5+ (SPA-JSON .conf) bằng wpexec thật..."
  test -f "$WP_CONF"
  test ! -e "$WP_LUA"
  cat > /tmp/check_wp05.lua <<'LUA'
local c = Conf("wireplumber.conf")
c:open()
local rules = c:get_section_as_json("monitor.alsa.rules", Json.Array {})
local sink = JsonUtils.match_rules_update_properties(rules, {
  ["media.class"] = "Audio/Sink",
  ["node.name"] = "alsa_output.usb-Seeed_Studio_reSpeaker_XVF3800_USB_Audio-00.analog-stereo",
  ["api.alsa.card.name"] = "reSpeaker XVF3800",
  ["node.description"] = "reSpeaker XVF3800 USB Audio",
})
local sink_desc = JsonUtils.match_rules_update_properties(rules, {
  ["media.class"] = "Audio/Sink",
  ["node.name"] = "alsa_output.usb-generic-00.analog-stereo",
  ["node.description"] = "ReSpeaker 4 Mic Array",
})
local src = JsonUtils.match_rules_update_properties(rules, {
  ["media.class"] = "Audio/Source",
  ["node.name"] = "alsa_input.usb-Seeed_Studio_reSpeaker_XVF3800_USB_Audio-00.mono-fallback",
  ["api.alsa.card.name"] = "reSpeaker XVF3800",
  ["node.description"] = "reSpeaker XVF3800 USB Audio",
})
local hdmi = JsonUtils.match_rules_update_properties(rules, {
  ["media.class"] = "Audio/Sink",
  ["node.name"] = "alsa_output.platform-107c701400.hdmi.hdmi-stereo",
  ["api.alsa.card.name"] = "vc4-hdmi-0",
  ["node.description"] = "Built-in Audio Digital Stereo (HDMI)",
})
assert(tonumber(sink["priority.session"]) == 2500 and tonumber(sink["priority.driver"]) == 2500, "XVF3800 sink priority != 2500")
assert(tonumber(sink_desc["priority.session"]) == 2500 and tonumber(sink_desc["priority.driver"]) == 2500, "ReSpeaker desc sink priority != 2500")
assert(tonumber(src["priority.session"]) == 3000 and tonumber(src["priority.driver"]) == 3000, "XVF3800 source priority != 3000")
assert(hdmi["priority.session"] == nil and hdmi["priority.driver"] == nil, "HDMI sink must not be boosted")
print("[step3] wpexec WirePlumber 0.5 PASS: XVF3800 sink=2500/2500, source=3000/3000, HDMI=nil")
Core.quit()
LUA
  mkdir -p /tmp/wp-xdg
  chmod 700 /tmp/wp-xdg
  XDG_RUNTIME_DIR=/tmp/wp-xdg pipewire >/tmp/wp-pw.log 2>&1 &
  PW_PID=$!
  stop_pw() {
    if kill -0 "$PW_PID" 2>/dev/null; then
      kill "$PW_PID" 2>/dev/null || true
      wait "$PW_PID" 2>/dev/null || true
    fi
  }
  trap stop_pw EXIT
  for _ in $(seq 1 30); do
    [[ -S /tmp/wp-xdg/pipewire-0 ]] && break
    sleep 0.1
  done
  XDG_RUNTIME_DIR=/tmp/wp-xdg wpexec /tmp/check_wp05.lua

  echo "[step3] Đối chứng âm (NC K72): tạm bỏ $WP_CONF -> bước kiểm quy tắc WirePlumber 0.5 PHẢI FAIL..."
  mv "$WP_CONF" /tmp/51-liva-xvf3800-default.conf.bak
  wp_nc_rc=0
  XDG_RUNTIME_DIR=/tmp/wp-xdg wpexec /tmp/check_wp05.lua >/tmp/wp_nc.log 2>&1 || wp_nc_rc=$?
  mv /tmp/51-liva-xvf3800-default.conf.bak "$WP_CONF"
  if [[ "$wp_nc_rc" -eq 0 ]]; then
    echo "[FAIL] NC K72 thất bại: bỏ .conf nhưng wpexec vẫn thoát 0!" >&2
    exit 1
  fi
  echo "[step3] NC K72 PASS: bỏ .conf làm wpexec thoát exit=${wp_nc_rc} (!= 0)."
  stop_pw
  trap - EXIT
else
  echo "[step3] Kiểm quy tắc WirePlumber 0.4.x (Lua) bằng wpexec thật..."
  test -f "$WP_LUA"
  test ! -e "$WP_CONF"
  {
    printf '%s\n' 'alsa_monitor = { rules = {} }'
    cat "$WP_LUA"
    cat <<'LUA'
assert(#alsa_monitor.rules == 2, "expected 2 alsa_monitor rules")
assert(alsa_monitor.rules[1].apply_properties["priority.session"] == 2500, "sink priority != 2500")
assert(alsa_monitor.rules[1].apply_properties["priority.driver"] == 2500, "sink driver != 2500")
assert(alsa_monitor.rules[2].apply_properties["priority.session"] == 3000, "source priority != 3000")
assert(alsa_monitor.rules[2].apply_properties["priority.driver"] == 3000, "source driver != 3000")
print("[step3] wpexec WirePlumber 0.4 PASS: 2 rules (sink=2500/2500, source=3000/3000)")
Core.quit()
LUA
  } > /tmp/check_wp04.lua
  mkdir -p /tmp/wp-xdg
  chmod 700 /tmp/wp-xdg
  XDG_RUNTIME_DIR=/tmp/wp-xdg pipewire >/tmp/wp-pw.log 2>&1 &
  PW_PID=$!
  stop_pw() {
    if kill -0 "$PW_PID" 2>/dev/null; then
      kill "$PW_PID" 2>/dev/null || true
      wait "$PW_PID" 2>/dev/null || true
    fi
  }
  trap stop_pw EXIT
  for _ in $(seq 1 30); do
    [[ -S /tmp/wp-xdg/pipewire-0 ]] && break
    sleep 0.1
  done
  XDG_RUNTIME_DIR=/tmp/wp-xdg wpexec /tmp/check_wp04.lua
  stop_pw
  trap - EXIT
fi

echo "[step3] systemd-analyze verify /etc/systemd/system/liva-cup-bridge.service..."
verify_out="$(systemd-analyze verify /etc/systemd/system/liva-cup-bridge.service 2>&1)" || {
  echo "$verify_out" >&2
  echo "[FAIL] systemd-analyze verify thoát khác 0" >&2
  exit 1
}
if [[ -n "$verify_out" ]]; then
  echo "$verify_out" >&2
  # Bắt mọi cảnh báo/lỗi trên unit của chính liva-cup-bridge (ví dụ khoá sai chính tả hoặc dòng hỏng).
  if printf '%s\n' "$verify_out" | grep -qiE 'liva-cup-bridge\.service'; then
    echo "[FAIL] systemd-analyze verify báo cảnh báo/lỗi trên liva-cup-bridge.service" >&2
    exit 1
  fi
fi
echo "[step3] systemd-analyze verify OK (0 lỗi, 0 cảnh báo trên unit)."

# Tạo thêm tệp quy tắc dạng còn lại để xác nhận uninstall.sh gỡ sạch CẢ HAI loại (.lua và .conf).
install -D -m 0644 /tmp/cup-stage/51-liva-xvf3800-default.lua "$WP_LUA"
install -D -m 0644 /tmp/cup-stage/51-liva-xvf3800-default.conf "$WP_CONF"

echo "[step3] uninstall.sh lần 1 (mặc định giữ state dir, gỡ cả .lua và .conf)..."
bash /tmp/cup-stage/uninstall.sh --no-systemctl
test -d /var/lib/liva-cup-bridge
test ! -e /usr/local/bin/liva-cup-bridge
test ! -e /etc/systemd/system/liva-cup-bridge.service
test ! -e "$WP_LUA"
test ! -e "$WP_CONF"

echo "[step3] uninstall.sh lần 2 (idempotent)..."
bash /tmp/cup-stage/uninstall.sh --no-systemctl
test -d /var/lib/liva-cup-bridge

echo "[step3] uninstall.sh --purge-state (xoá sạch state dir)..."
bash /tmp/cup-stage/uninstall.sh --purge-state --no-systemctl
test ! -e /var/lib/liva-cup-bridge
echo "[step3] Hoàn tất install x2 + verify + uninstall x2 + purge."
INNER
    STEP_NOTES[2]="install/systemd-analyze/uninstall thất bại"
    return 1
  fi
  STEP_NOTES[2]="install x2, verify 0 lỗi, uninstall x2 + purge"
}

step_4_bridge_serves_cup_html() {
  local bin="$OUT_DIR/liva-cup-bridge"
  if [[ ! -x "$bin" ]]; then
    STEP_NOTES[3]="bỏ qua vì bước 1 thất bại"
    echo "[FAIL] Không có binary từ bước 1 để chạy thử bridge." >&2
    return 1
  fi

  if ! docker run --rm -i --platform linux/arm64 \
    -v "$bin:/tmp/in/liva-cup-bridge:ro" \
    -v "$DEPLOY_DIR:/tmp/in/cup:ro" \
    "$RUNTIME_IMAGE" \
    bash -s <<'INNER'; then
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive

if ! command -v curl >/dev/null 2>&1; then
  apt-get update -qq
  apt-get install -y -qq --no-install-recommends curl >/dev/null
fi

cp -a /tmp/in/cup /tmp/cup-stage
bash /tmp/cup-stage/install.sh \
  --bin /tmp/in/liva-cup-bridge \
  --allow-placeholder-web \
  --no-systemctl

BRIDGE_LOG="/tmp/liva-cup-bridge.log"
BRIDGE_PID=""
stop_bridge() {
  if [[ -n "$BRIDGE_PID" ]] && kill -0 "$BRIDGE_PID" 2>/dev/null; then
    kill "$BRIDGE_PID" 2>/dev/null || true
    wait "$BRIDGE_PID" 2>/dev/null || true
  fi
}
trap stop_bridge EXIT

su -s /bin/sh liva -c '/usr/local/bin/liva-cup-bridge --state-dir /var/lib/liva-cup-bridge --web-dir /opt/liva-cup/web --ws-bind 127.0.0.1:9444 --session-token-file /var/lib/liva-cup-bridge/session.token' >"$BRIDGE_LOG" 2>&1 &
BRIDGE_PID=$!

HTML_OUT="/tmp/cup.html"
READY=0
for _ in $(seq 1 40); do
  if curl -fsS -o "$HTML_OUT" http://127.0.0.1:9444/cup.html 2>/dev/null; then
    READY=1
    break
  fi
  if ! kill -0 "$BRIDGE_PID" 2>/dev/null; then
    echo "[FAIL] liva-cup-bridge thoát sớm:" >&2
    cat "$BRIDGE_LOG" >&2 || true
    exit 1
  fi
  sleep 0.25
done

if [[ "$READY" -ne 1 ]]; then
  echo "[FAIL] Quá thời gian chờ http://127.0.0.1:9444/cup.html" >&2
  cat "$BRIDGE_LOG" >&2 || true
  exit 1
fi

for f in /var/lib/liva-cup-bridge/session.token /var/lib/liva-cup-bridge/cup_identity.json; do
  if [[ ! -f "$f" ]]; then
    echo "[FAIL] Thiếu tệp trạng thái: $f" >&2
    exit 1
  fi
  meta="$(stat -c '%a %U:%G' "$f")"
  echo "[step4] $f => $meta"
  if [[ "$meta" != "600 liva:liva" ]]; then
    echo "[FAIL] Quyền tệp $f sai: $meta (kỳ vọng: 600 liva:liva)" >&2
    exit 1
  fi
done

# Kiểm tra meta tag liva-cup-token tồn tại và khớp session.token (KHÔNG in giá trị bí mật ra stdout).
token_file_val="$(tr -d '\r\n' </var/lib/liva-cup-bridge/session.token)"
html_token_val="$(sed -nE 's/.*<meta name="liva-cup-token" content="([0-9a-fA-F]+)".*/\1/p' "$HTML_OUT" | head -n 1)"

if [[ -z "$token_file_val" || "${#token_file_val}" -lt 32 ]]; then
  echo "[FAIL] session.token rỗng hoặc quá ngắn (độ dài=${#token_file_val})" >&2
  exit 1
fi
if [[ -z "$html_token_val" ]]; then
  echo "[FAIL] cup.html không có thẻ <meta name=\"liva-cup-token\" content=\"...\">" >&2
  exit 1
fi
if [[ "$html_token_val" != "$token_file_val" ]]; then
  echo "[FAIL] Token chèn trong cup.html không khớp session.token" >&2
  exit 1
fi

echo "[step4] HTTP 200 cup.html OK; meta liva-cup-token khớp session.token (len=${#token_file_val}, 600 liva:liva)."
INNER
    STEP_NOTES[3]="bridge cup.html / token 0600 thất bại"
    return 1
  fi
  STEP_NOTES[3]="HTTP 200, meta token khớp session.token (600 liva:liva)"
}

step_5_selftest_and_shellcheck() {
  local bin="$OUT_DIR/liva-cup-bridge"
  if [[ ! -x "$bin" ]]; then
    STEP_NOTES[4]="bỏ qua vì bước 1 thất bại"
    echo "[FAIL] Không có binary từ bước 1 để chạy selftest." >&2
    return 1
  fi

  if ! docker run --rm -i --platform linux/arm64 \
    -v "$bin:/tmp/in/liva-cup-bridge:ro" \
    -v "$DEPLOY_DIR:/tmp/in/cup:ro" \
    "$RUNTIME_IMAGE" \
    bash -s <<'INNER'; then
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive

if ! command -v shellcheck >/dev/null 2>&1 || ! command -v curl >/dev/null 2>&1; then
  apt-get update -qq
  apt-get install -y -qq --no-install-recommends shellcheck curl >/dev/null
fi

cp -a /tmp/in/cup /tmp/cup-stage
echo "[step5] Chạy shellcheck trên selftest.sh, collect-logs.sh, update.sh, install.sh, uninstall.sh, test-in-container.sh và test-sec-a2.sh..."
shellcheck \
  /tmp/cup-stage/selftest.sh \
  /tmp/cup-stage/collect-logs.sh \
  /tmp/cup-stage/update.sh \
  /tmp/cup-stage/install.sh \
  /tmp/cup-stage/uninstall.sh \
  /tmp/cup-stage/test-in-container.sh \
  /tmp/cup-stage/test-sec-a2.sh
echo "[step5] shellcheck OK (0 cảnh báo)."

bash /tmp/cup-stage/install.sh \
  --bin /tmp/in/liva-cup-bridge \
  --allow-placeholder-web \
  --no-systemctl
test -x /usr/local/bin/liva-cup-selftest

MOCK_BIN="/tmp/mock-pi-bin"
mkdir -p "$MOCK_BIN"

cat >"$MOCK_BIN/wlr-randr" <<'EOF'
#!/usr/bin/env bash
cat <<'OUT'
HDMI-A-1 "DFR1262 AMOLED"
  Enabled: yes
  Modes:
    2400x1080 px, 50.000000 Hz (preferred, current)
  Transform: 180
OUT
EOF

cat >"$MOCK_BIN/aplay" <<'EOF'
#!/usr/bin/env bash
exit 0
EOF

cat >"$MOCK_BIN/arecord" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
out=""
for arg in "$@"; do
  out="$arg"
done
if command -v python3 >/dev/null 2>&1; then
  python3 - "$out" <<'PY'
import math, struct, sys, wave
rate = 16000
frames = bytearray()
for i in range(rate // 4):
    s = int(8000 * math.sin(2.0 * math.pi * 440.0 * i / rate))
    frames += struct.pack("<h", s)
with wave.open(sys.argv[1], "wb") as wf:
    wf.setnchannels(1)
    wf.setsampwidth(2)
    wf.setframerate(rate)
    wf.writeframes(frames)
PY
else
  perl -e '
    my $out = $ARGV[0];
    my $rate = 16000;
    my $n = int($rate / 4);
    my $data = "";
    for (my $i = 0; $i < $n; $i++) {
      my $s = int(8000 * sin(2 * 3.14159265358979 * 440 * $i / $rate));
      $data .= pack("s<", $s);
    }
    my $dl = length($data);
    my $hdr = pack("A4 V A4 A4 V v v V V v v A4 V",
      "RIFF", 36 + $dl, "WAVE", "fmt ", 16, 1, 1, $rate, $rate * 2, 2, 16, "data", $dl);
    open(my $fh, ">:raw", $out) or die $!;
    print $fh $hdr, $data;
    close($fh);
  ' "$out"
fi
EOF

CODENAME_STEP5="$(sed -nE 's/^VERSION_CODENAME="?([^"]+)"?$/\1/p' /etc/os-release | head -n 1)"
if [[ "$CODENAME_STEP5" == "bookworm" || "$CODENAME_STEP5" == "bullseye" ]]; then
  cat >"$MOCK_BIN/gpiomon" <<'EOF'
#!/usr/bin/env bash
if [[ "${1:-}" == "--version" ]]; then
  echo "gpiomon (libgpiod) v1.6.3"
  exit 0
fi
has_pull_up=0
has_falling=0
for arg in "$@"; do
  if [[ "$arg" == "--bias=pull-up" || "$arg" == "-Bpull-up" ]]; then
    has_pull_up=1
  elif [[ "$arg" == "-f" || "$arg" == "--falling-edge" ]]; then
    has_falling=1
  fi
done
if [[ "$has_pull_up" -ne 1 || "$has_falling" -ne 1 ]]; then
  echo "gpiomon v1 thiếu --bias=pull-up hoặc -f cho nút PBS-11B" >&2
  exit 2
fi
echo "event: FALLING EDGE offset: 17 timestamp: [1.000000000]"
exit 0
EOF
else
  cat >"$MOCK_BIN/gpiomon" <<'EOF'
#!/usr/bin/env bash
if [[ "${1:-}" == "--version" ]]; then
  echo "gpiomon (libgpiod) v2.2.1"
  exit 0
fi
has_pull_up=0
has_chip=0
has_edges=0
has_num=0
for arg in "$@"; do
  case "$arg" in
    --bias=pull-up) has_pull_up=1 ;;
    -c|--chip) has_chip=1 ;;
    --edges=falling) has_edges=1 ;;
    --num-events=1) has_num=1 ;;
  esac
done
if [[ "$has_pull_up" -ne 1 || "$has_chip" -ne 1 || "$has_edges" -ne 1 || "$has_num" -ne 1 ]]; then
  echo "gpiomon v2 thiếu cờ libgpiod 2 (-c, --bias=pull-up, --edges=falling, --num-events=1): $*" >&2
  exit 2
fi
echo "1.000000000 falling gpiochip4 17"
exit 0
EOF
fi

cat >"$MOCK_BIN/rpicam-hello" <<'EOF'
#!/usr/bin/env bash
if [[ "${1:-}" != "--list-cameras" ]]; then
  echo "chỉ được phép gọi --list-cameras" >&2
  exit 2
fi
cat <<'OUT'
Available cameras
-----------------
0 : imx708 [4608x2592 10-bit RGGB] (/base/axi/pcie@120000/rp1/i2c@88000/imx708@1a)
OUT
EOF

cat >"$MOCK_BIN/vcgencmd" <<'EOF'
#!/usr/bin/env bash
case "${1:-}" in
  measure_temp)
    echo "temp=48.2'C"
    ;;
  get_throttled)
    echo "throttled=${MOCK_THROTTLED:-0x0}"
    ;;
  *)
    exit 2
    ;;
esac
EOF

chmod +x "$MOCK_BIN"/*

echo "[step5] Chạy liva-cup-selftest --non-interactive (phần cứng giả hợp lệ)..."
PATH="$MOCK_BIN:$PATH" \
  LIVA_AUDIO_MOCK_DEFAULT_SINK="reSpeaker XVF3800 USB Audio" \
  LIVA_AUDIO_MOCK_CAPTURE="card 2: XVF3800 [reSpeaker XVF3800], device 0" \
  MOCK_THROTTLED="0x0" \
  /usr/local/bin/liva-cup-selftest --non-interactive --state-dir /var/lib/liva-cup-bridge \
  | tee /tmp/selftest_ok.log

# Xác nhận đủ 7 bước có kết quả PASS hoặc SKIP và không có FAIL
for n in 1 2 3 4 5 6 7; do
  if ! grep -qE "^\[(PASS|SKIP)\] ${n}\." /tmp/selftest_ok.log; then
    echo "[FAIL] Thiếu kết quả PASS/SKIP cho bước ${n} trong selftest" >&2
    exit 1
  fi
done

echo "[step5] Đối chứng âm (NC): vcgencmd giả báo throttle=0x50005 -> bước 6 PHẢI FAIL và thoát != 0..."
nc_rc=0
PATH="$MOCK_BIN:$PATH" \
  LIVA_AUDIO_MOCK_DEFAULT_SINK="reSpeaker XVF3800 USB Audio" \
  LIVA_AUDIO_MOCK_CAPTURE="card 2: XVF3800 [reSpeaker XVF3800], device 0" \
  MOCK_THROTTLED="0x50005" \
  /usr/local/bin/liva-cup-selftest --non-interactive --state-dir /var/lib/liva-cup-bridge \
  >/tmp/selftest_nc.log 2>&1 || nc_rc=$?

if [[ "$nc_rc" -eq 0 ]]; then
  echo "[FAIL] NC thất bại: vcgencmd báo throttle=0x50005 nhưng selftest vẫn thoát 0!" >&2
  cat /tmp/selftest_nc.log >&2
  exit 1
fi
if ! grep -qE '^\[FAIL\] 6\.' /tmp/selftest_nc.log; then
  echo "[FAIL] NC thất bại: bước 6 không báo [FAIL] khi throttle=0x50005!" >&2
  cat /tmp/selftest_nc.log >&2
  exit 1
fi
echo "[step5] NC PASS: vcgencmd throttle=0x50005 làm bước 6 [FAIL] và selftest thoát exit=${nc_rc}."

echo "[step5] Kiểm tra chặn SSRF URL WLED ở bước 4 (IP công cộng, fe80::, path/query, 169.254, loopback mặc định)..."
for bad_url in \
  "http://example.com" \
  "http://[fe80::1]" \
  "http://192.168.1.50/foo?x=1#y" \
  "http://169.254.169.254" \
  "http://user@192.168.1.50" \
  "http://127.0.0.1:9444" \
  "http://localhost:9444"; do
  ssrf_rc=0
  PATH="$MOCK_BIN:$PATH" \
    LIVA_AUDIO_MOCK_DEFAULT_SINK="reSpeaker XVF3800 USB Audio" \
    LIVA_AUDIO_MOCK_CAPTURE="card 2: XVF3800 [reSpeaker XVF3800], device 0" \
    MOCK_THROTTLED="0x0" \
    /usr/local/bin/liva-cup-selftest --non-interactive --state-dir /var/lib/liva-cup-bridge --wled-url "$bad_url" \
    >/tmp/selftest_ssrf.log 2>&1 || ssrf_rc=$?
  if [[ "$ssrf_rc" -eq 0 ]] || ! grep -qE '^\[FAIL\] 4\.' /tmp/selftest_ssrf.log; then
    echo "[FAIL] SSRF URL không bị chặn ở bước 4: $bad_url (exit=$ssrf_rc)" >&2
    cat /tmp/selftest_ssrf.log >&2
    exit 1
  fi
done
echo "[step5] SSRF WLED allowlist PASS (7/7 URL cấm bị từ chối ở bước 4)."

echo "[step5] Xác nhận hạ quyền thật sang user liva khi selftest chạy bằng root (SEC-A2-08)..."
cat >"/tmp/check-health-uid.sh" <<'EOF'
#!/usr/bin/env bash
echo "version 0.1.0-uid=$(id -un)"
EOF
chmod 0755 "/tmp/check-health-uid.sh"
PATH="$MOCK_BIN:$PATH" \
  /usr/local/bin/liva-cup-selftest --non-interactive --skip-audio --skip-button --skip-led \
    --state-dir /var/lib/liva-cup-bridge \
    --bridge-bin /tmp/check-health-uid.sh >/tmp/selftest_uid.log 2>&1
if ! grep -q "version 0.1.0-uid=liva" /tmp/selftest_uid.log; then
  echo "[FAIL] selftest chạy bằng root không hạ quyền thật sang user liva!" >&2
  cat /tmp/selftest_uid.log >&2
  exit 1
fi
echo "[step5] SEC-A2-08 real-root privilege drop PASS (uid=liva)."

echo "[step5] Chạy trọn bộ kiểm thử an ninh SEC-A2 (test-sec-a2.sh) trong container arm64..."
bash /tmp/cup-stage/test-sec-a2.sh --deploy-dir /tmp/cup-stage
echo "[step5] test-sec-a2.sh PASS."
INNER
    STEP_NOTES[4]="selftest / NC throttle / shellcheck thất bại"
    return 1
  fi
  STEP_NOTES[4]="7/7 bước OK, NC throttle FAIL exit!=0, shellcheck 0 lỗi"
}

TOTAL_START="$(date +%s)"
run_step 0
run_step 1
run_step 2
run_step 3
run_step 4
TOTAL_END="$(date +%s)"
TOTAL_SEC=$((TOTAL_END - TOTAL_START))

echo ""
echo "========================================================================"
echo "TỔNG KẾT KIỂM THỬ CONTAINER ARM64 (Tổng: ${TOTAL_SEC}s)"
echo "========================================================================"
printf "| %-42s | %-6s | %6s | %s\n" "Bước" "Kết quả" "Giây" "Ghi chú"
printf "|%-44s|%-8s|%8s|%s\n" "--------------------------------------------" "--------" "--------" "----------------------------------------"
for i in 0 1 2 3 4; do
  printf "| %-42s | %-6s | %5ss | %s\n" \
    "${STEP_NAMES[$i]}" \
    "${STEP_STATUS[$i]}" \
    "${STEP_DURATION[$i]}" \
    "${STEP_NOTES[$i]}"
done
echo "========================================================================"

if [[ "$OVERALL_FAIL" -ne 0 ]]; then
  echo "[FAIL] Có ít nhất một bước kiểm thử thất bại." >&2
  exit 1
fi

echo "[OK] Toàn bộ 5/5 bước kiểm thử container arm64 ĐẠT."
exit 0
