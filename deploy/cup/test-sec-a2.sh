#!/usr/bin/env bash
set -euo pipefail

# Bộ kiểm thử hồi quy và đối chứng âm (NC) cho thẻ M49 (QD-SEC-A2-FIX):
#   - SEC-A2-05: selftest.sh chặn WLED loopback mặc định, chỉ mở qua --allow-loopback-for-test;
#                tên miền *.local phải phân giải trước, mọi IP thuộc RFC1918 và gắn --resolve cho curl.
#   - SEC-A2-08: selftest.sh đặt umask 077 trước thu mic và hạ quyền sang user liva khi chạy --health bằng root.
#   - SEC-A2-09: collect-logs.sh kẹp trần kích thước soak CSV (20 MiB) và RE_KV_SECRET bắt cả cờ cách khoảng trắng.
#   - SEC-A2-10: update.sh chặn --service đầu '-', gắn '--' trước tên unit systemctl, và fail-closed khi thiếu user liva.
#
# Chạy độc lập được trên macOS (bash 3.2+), Linux / container arm64 và Windows (Git Bash).

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DEPLOY_DIR="$SCRIPT_DIR"
ONLY=""

usage() {
  cat <<'EOF'
Sử dụng: ./deploy/cup/test-sec-a2.sh [--deploy-dir <dir>] [--only <sec-a2-05|sec-a2-08|sec-a2-09|sec-a2-10>]
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --deploy-dir)
      [[ $# -ge 2 && -n "${2:-}" ]] || { echo "[error] --deploy-dir cần đường dẫn." >&2; exit 2; }
      DEPLOY_DIR="$2"
      shift 2
      ;;
    --only)
      [[ $# -ge 2 && -n "${2:-}" ]] || { echo "[error] --only cần mã phát hiện." >&2; exit 2; }
      ONLY="$2"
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

DEPLOY_DIR="$(cd "$DEPLOY_DIR" && pwd)"

if [[ -d /tmp && -w /tmp ]]; then
  WORK_ROOT="$(mktemp -d /tmp/liva-sec-a2-test.XXXXXX)"
else
  WORK_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/liva-sec-a2-test.XXXXXX")"
fi

# shellcheck disable=SC2317
cleanup() {
  rm -rf "$WORK_ROOT"
}
trap cleanup EXIT

PYTHON_BIN=""
if command -v python3 >/dev/null 2>&1; then
  PYTHON_BIN="python3"
elif command -v python >/dev/null 2>&1; then
  PYTHON_BIN="python"
fi

IS_WINDOWS_BASH=0
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*) IS_WINDOWS_BASH=1 ;;
esac

PASS_COUNT=0
FAIL_COUNT=0

pass_case() {
  PASS_COUNT=$((PASS_COUNT + 1))
  echo "[PASS] $1"
}

fail_case() {
  FAIL_COUNT=$((FAIL_COUNT + 1))
  echo "[FAIL] $1" >&2
}

# Tạo bộ mock phần cứng cơ bản cho selftest.sh.
create_selftest_mocks() {
  local mock_bin="$1"
  mkdir -p "$mock_bin"

  cat >"$mock_bin/wlr-randr" <<'EOF'
#!/usr/bin/env bash
cat <<'OUT'
HDMI-A-1 "DFR1262 AMOLED"
  Enabled: yes
  Transform: 180
OUT
EOF

  cat >"$mock_bin/liva-cup-check-audio" <<'EOF'
#!/usr/bin/env bash
echo "[OK] mock audio"
exit 0
EOF

  cat >"$mock_bin/aplay" <<'EOF'
#!/usr/bin/env bash
exit 0
EOF

  cat >"$mock_bin/arecord" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
out=""
for arg in "$@"; do
  out="$arg"
done
if [[ -n "${MOCK_ARECORD_UMASK_LOG:-}" ]]; then
  umask >"$MOCK_ARECORD_UMASK_LOG"
fi
if command -v python3 >/dev/null 2>&1; then
  python3 - "$out" <<'PY'
import math, struct, sys, wave
rate = 16000
frames = bytearray()
for i in range(rate // 10):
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
    my $n = int($rate / 10);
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
if [[ -n "${MOCK_ARECORD_MODE_LOG:-}" ]]; then
  if command -v python3 >/dev/null 2>&1; then
    python3 -c 'import os,stat,sys; print(f"{stat.S_IMODE(os.stat(sys.argv[1]).st_mode):04o}")' "$out" >"$MOCK_ARECORD_MODE_LOG"
  else
    perl -e 'printf "%04o\n", (stat($ARGV[0]))[2] & 07777' "$out" >"$MOCK_ARECORD_MODE_LOG"
  fi
fi
EOF

  cat >"$mock_bin/gpiomon" <<'EOF'
#!/usr/bin/env bash
echo "event: FALLING EDGE offset: 17"
exit 0
EOF

  cat >"$mock_bin/rpicam-hello" <<'EOF'
#!/usr/bin/env bash
echo "No cameras available"
exit 0
EOF

  cat >"$mock_bin/vcgencmd" <<'EOF'
#!/usr/bin/env bash
case "${1:-}" in
  measure_temp) echo "temp=45.0'C" ;;
  get_throttled) echo "throttled=0x0" ;;
  *) exit 2 ;;
esac
EOF

  cat >"$mock_bin/liva-cup-bridge" <<'EOF'
#!/usr/bin/env bash
if [[ -n "${MOCK_BRIDGE_LOG:-}" ]]; then
  printf 'user=%s args=%s\n' "${MOCK_RUNUSER_TARGET:-direct}" "$*" >>"$MOCK_BRIDGE_LOG"
fi
echo "version 0.1.0-mock"
exit 0
EOF

  cat >"$mock_bin/curl" <<'EOF'
#!/usr/bin/env bash
if [[ -n "${MOCK_CURL_LOG:-}" ]]; then
  printf '%s\n' "$*" >>"$MOCK_CURL_LOG"
fi
exit 0
EOF

  cat >"$mock_bin/getent" <<'EOF'
#!/usr/bin/env bash
if [[ -n "${MOCK_GETENT_FAIL:-}" ]]; then
  exit 2
fi
if [[ -n "${MOCK_GETENT_OUT:-}" ]]; then
  printf '%s\n' "$MOCK_GETENT_OUT"
  exit 0
fi
exit 2
EOF

  cat >"$mock_bin/id" <<'EOF'
#!/usr/bin/env bash
if [[ "${1:-}" == "-u" && $# -eq 1 ]]; then
  echo "1000"
  exit 0
fi
exec /usr/bin/id "$@"
EOF

  chmod +x "$mock_bin"/*
}

# ── SEC-A2-05 ────────────────────────────────────────────────────────────────
test_sec_a2_05() {
  echo "=== SEC-A2-05: selftest.sh WLED loopback + *.local pre-resolve & --resolve ==="
  local case_dir="$WORK_ROOT/sec-a2-05"
  local mock_bin="$case_dir/bin"
  create_selftest_mocks "$mock_bin"
  local curl_log="$case_dir/curl.log"
  local run_log="$case_dir/out.log"

  # (a) 127.0.0.1 và localhost PHẢI bị chặn mặc định (không được gọi curl).
  local bad_lb
  for bad_lb in "http://127.0.0.1:9444" "http://localhost:9444"; do
    rm -f "$curl_log"
    local rc=0
    PATH="$mock_bin:$PATH" \
      LIVA_SELFTEST_LED_HOLD_SECS=0 \
      MOCK_CURL_LOG="$curl_log" \
      bash "$DEPLOY_DIR/selftest.sh" --non-interactive --skip-audio --skip-button \
        --bridge-bin "$mock_bin/liva-cup-bridge" \
        --wled-url "$bad_lb" >"$run_log" 2>&1 || rc=$?
    if [[ "$rc" -eq 0 ]] || ! grep -qE '^\[FAIL\] 4\.' "$run_log" || [[ -s "$curl_log" ]]; then
      fail_case "SEC-A2-05a: $bad_lb không bị chặn mặc định (rc=$rc, curl_called=$([[ -s "$curl_log" ]] && echo yes || echo no))"
      return 1
    fi
  done
  pass_case "SEC-A2-05a: chặn 127.0.0.1 và localhost mặc định (0 lời gọi curl)"

  # (b) Có cờ --allow-loopback-for-test thì 127.0.0.1 và localhost hoạt động.
  local ok_lb
  for ok_lb in "http://127.0.0.1:18080" "http://localhost:18080"; do
    rm -f "$curl_log"
    local rc=0
    PATH="$mock_bin:$PATH" \
      LIVA_SELFTEST_LED_HOLD_SECS=0 \
      MOCK_CURL_LOG="$curl_log" \
      bash "$DEPLOY_DIR/selftest.sh" --non-interactive --skip-audio --skip-button \
        --allow-loopback-for-test \
        --bridge-bin "$mock_bin/liva-cup-bridge" \
        --wled-url "$ok_lb" >"$run_log" 2>&1 || rc=$?
    if [[ "$rc" -ne 0 ]] || grep -qE '^\[FAIL\] 4\.' "$run_log" || [[ ! -s "$curl_log" ]]; then
      fail_case "SEC-A2-05b: $ok_lb thất bại dù có --allow-loopback-for-test (rc=$rc)"
      cat "$run_log" >&2
      return 1
    fi
    if [[ "$ok_lb" == "http://localhost:18080" ]] && ! grep -q -- "--resolve localhost:18080:127.0.0.1" "$curl_log"; then
      fail_case "SEC-A2-05b: localhost không gắn --resolve localhost:18080:127.0.0.1"
      cat "$curl_log" >&2
      return 1
    fi
  done
  pass_case "SEC-A2-05b: --allow-loopback-for-test cho phép 127.0.0.1 và localhost (--resolve 127.0.0.1)"

  # (c) *.local phân giải về loopback, link-local, public, IPv6 ::1 hoặc lẫn lộn PHẢI bị chặn (kể cả khi bật --allow-loopback-for-test).
  local bad_entries=(
    "127.0.0.1       STREAM wled-lyra.local"
    "169.254.169.254 STREAM wled-lyra.local"
    "8.8.8.8         STREAM wled-lyra.local"
    "::1             STREAM wled-lyra.local"
    "fe80::1         STREAM wled-lyra.local"
    $'192.168.1.50    STREAM wled-lyra.local\n127.0.0.1       STREAM wled-lyra.local'
  )
  local entry
  for entry in "${bad_entries[@]}"; do
    rm -f "$curl_log"
    local rc=0
    PATH="$mock_bin:$PATH" \
      LIVA_SELFTEST_LED_HOLD_SECS=0 \
      MOCK_CURL_LOG="$curl_log" \
      MOCK_GETENT_OUT="$entry" \
      bash "$DEPLOY_DIR/selftest.sh" --non-interactive --skip-audio --skip-button \
        --allow-loopback-for-test \
        --bridge-bin "$mock_bin/liva-cup-bridge" \
        --wled-url "http://wled-lyra.local" >"$run_log" 2>&1 || rc=$?
    if [[ "$rc" -eq 0 ]] || ! grep -qE '^\[FAIL\] 4\.' "$run_log" || [[ -s "$curl_log" ]]; then
      fail_case "SEC-A2-05c: wled-lyra.local phân giải độc hại không bị chặn: $(printf '%s' "$entry" | tr '\n' ';') (rc=$rc)"
      cat "$run_log" >&2
      return 1
    fi
  done
  pass_case "SEC-A2-05c: *.local phân giải về loopback/link-local/public/IPv6/hỗn hợp đều bị chặn (kể cả khi có cờ loopback)"

  # (d) *.local phân giải thuần RFC1918 -> qua và truyền --resolve <host>:<port>:<ip> cho curl.
  rm -f "$curl_log"
  local rc=0
  PATH="$mock_bin:$PATH" \
    LIVA_SELFTEST_LED_HOLD_SECS=0 \
    MOCK_CURL_LOG="$curl_log" \
    MOCK_GETENT_OUT="192.168.1.55    STREAM wled-lyra.local" \
    bash "$DEPLOY_DIR/selftest.sh" --non-interactive --skip-audio --skip-button \
      --bridge-bin "$mock_bin/liva-cup-bridge" \
      --wled-url "http://wled-lyra.local:8080" >"$run_log" 2>&1 || rc=$?
  local resolve_hits
  resolve_hits="$(grep -c -- "--resolve wled-lyra.local:8080:192.168.1.55" "$curl_log" 2>/dev/null || true)"
  if [[ "$rc" -ne 0 ]] || [[ "${resolve_hits:-0}" -ne 3 ]]; then
    fail_case "SEC-A2-05d: *.local RFC1918 không đạt hoặc thiếu --resolve (rc=$rc, resolve_hits=${resolve_hits:-0})"
    cat "$run_log" >&2
    cat "$curl_log" >&2 || true
    return 1
  fi
  pass_case "SEC-A2-05d: *.local phân giải RFC1918 (192.168.1.55) truyền đủ 3/3 --resolve wled-lyra.local:8080:192.168.1.55 cho curl"
}

# ── SEC-A2-08 ────────────────────────────────────────────────────────────────
test_sec_a2_08() {
  echo "=== SEC-A2-08: selftest.sh umask 077 trước thu mic + hạ quyền liva cho --health ==="
  local case_dir="$WORK_ROOT/sec-a2-08"
  local mock_bin="$case_dir/bin"
  create_selftest_mocks "$mock_bin"
  local umask_log="$case_dir/arecord_umask.log"
  local mode_log="$case_dir/arecord_mode.log"
  local bridge_log="$case_dir/bridge.log"
  local runuser_log="$case_dir/runuser.log"
  local run_log="$case_dir/out.log"

  # (a) umask 077 trước khi gọi arecord (khởi chạy từ shell có umask 022).
  local rc=0
  (
    umask 022
    PATH="$mock_bin:$PATH" \
      MOCK_ARECORD_UMASK_LOG="$umask_log" \
      MOCK_ARECORD_MODE_LOG="$mode_log" \
      bash "$DEPLOY_DIR/selftest.sh" --non-interactive --skip-button --skip-led \
        --audio-check-bin "$mock_bin/liva-cup-check-audio" \
        --bridge-bin "$mock_bin/liva-cup-bridge" >"$run_log" 2>&1
  ) || rc=$?
  local got_umask=""
  local got_mode=""
  [[ -f "$umask_log" ]] && got_umask="$(tr -d '\r\n ' <"$umask_log")"
  [[ -f "$mode_log" ]] && got_mode="$(tr -d '\r\n ' <"$mode_log")"
  if [[ "$rc" -ne 0 ]] || [[ "$got_umask" != "0077" ]]; then
    fail_case "SEC-A2-08a: umask khi arecord thu mic là '${got_umask}' (kỳ vọng 0077, rc=$rc)"
    cat "$run_log" >&2
    return 1
  fi
  if [[ "$IS_WINDOWS_BASH" -eq 0 && "$got_mode" != "0600" ]]; then
    fail_case "SEC-A2-08a: quyền tệp mic_3s.wav là '${got_mode}' (kỳ vọng 0600)"
    return 1
  fi
  pass_case "SEC-A2-08a: umask=${got_umask}, quyền mic_3s.wav=${got_mode} trước khi thu mic"

  # (b1) Khi chạy dưới quyền root (id -u == 0) và có user liva -> PHẢI gọi runuser -u liva -- ...
  cat >"$mock_bin/id" <<'EOF'
#!/usr/bin/env bash
if [[ "${1:-}" == "-u" && $# -eq 1 ]]; then
  echo "0"
  exit 0
fi
if [[ "${1:-}" == "-u" && "${2:-}" == "liva" ]]; then
  if [[ "${MOCK_LIVA_USER_EXISTS:-1}" == "1" ]]; then
    echo "999"
    exit 0
  fi
  exit 1
fi
exec /usr/bin/id "$@"
EOF

  cat >"$mock_bin/runuser" <<'EOF'
#!/usr/bin/env bash
if [[ -n "${MOCK_RUNUSER_LOG:-}" ]]; then
  printf '%s\n' "$*" >>"$MOCK_RUNUSER_LOG"
fi
target_user=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    -u) target_user="$2"; shift 2 ;;
    --) shift; break ;;
    *) shift ;;
  esac
done
MOCK_RUNUSER_TARGET="$target_user" exec "$@"
EOF
  chmod +x "$mock_bin/id" "$mock_bin/runuser"

  rm -f "$bridge_log" "$runuser_log"
  rc=0
  PATH="$mock_bin:$PATH" \
    MOCK_LIVA_USER_EXISTS=1 \
    MOCK_BRIDGE_LOG="$bridge_log" \
    MOCK_RUNUSER_LOG="$runuser_log" \
    bash "$DEPLOY_DIR/selftest.sh" --non-interactive --skip-audio --skip-button --skip-led \
      --bridge-bin "$mock_bin/liva-cup-bridge" >"$run_log" 2>&1 || rc=$?
  if [[ "$rc" -ne 0 ]] || ! grep -q -- "-u liva -- " "$runuser_log" 2>/dev/null || ! grep -q "^user=liva " "$bridge_log" 2>/dev/null; then
    fail_case "SEC-A2-08b1: selftest chạy root không hạ quyền qua runuser -u liva khi gọi --health (rc=$rc)"
    echo "--- runuser.log ---" >&2; cat "$runuser_log" >&2 || true
    echo "--- bridge.log ---" >&2; cat "$bridge_log" >&2 || true
    return 1
  fi
  pass_case "SEC-A2-08b1: selftest chạy root hạ quyền qua runuser -u liva cho --health"

  # (b2) Khi chạy root nhưng thiếu user liva -> fail-closed ở bước 7, tuyệt đối không chạy bridge bằng root.
  rm -f "$bridge_log" "$runuser_log"
  rc=0
  PATH="$mock_bin:$PATH" \
    MOCK_LIVA_USER_EXISTS=0 \
    MOCK_BRIDGE_LOG="$bridge_log" \
    MOCK_RUNUSER_LOG="$runuser_log" \
    bash "$DEPLOY_DIR/selftest.sh" --non-interactive --skip-audio --skip-button --skip-led \
      --bridge-bin "$mock_bin/liva-cup-bridge" >"$run_log" 2>&1 || rc=$?
  if [[ "$rc" -eq 0 ]] || ! grep -qE '^\[FAIL\] 7\.' "$run_log" || [[ -s "$bridge_log" ]]; then
    fail_case "SEC-A2-08b2: thiếu user liva khi chạy root vẫn thực thi --health bằng root (rc=$rc)"
    cat "$run_log" >&2
    cat "$bridge_log" >&2 || true
    return 1
  fi
  pass_case "SEC-A2-08b2: thiếu user liva khi chạy root bị chặn fail-closed ở bước 7 (0 lần chạy bridge)"

  # (b3 — K25) Khi chạy bằng user thường (không phải root) nhưng state-dir là 0700 liva:liva (không đọc được):
  #  - Nếu có sudo -n -u liva: tự hạ quyền qua sudo -n -u liva để đọc đúng trạng thái (không báo giả paired=no).
  #  - Nếu không có sudo -n -u liva: báo FAIL rõ ràng ở bước 7 (0 lần gọi bridge trực tiếp).
  if [[ "$IS_WINDOWS_BASH" -eq 0 ]]; then
    local locked_state="$case_dir/locked-state"
    local sudo_log="$case_dir/sudo.log"
    mkdir -p "$locked_state"
    chmod 0700 "$locked_state"

    cat >"$mock_bin/id" <<'EOF'
#!/usr/bin/env bash
if [[ "${1:-}" == "-u" && $# -eq 1 ]]; then
  echo "1000"
  exit 0
fi
if [[ "${1:-}" == "-u" && "${2:-}" == "liva" ]]; then
  echo "999"
  exit 0
fi
exec /usr/bin/id "$@"
EOF
    cat >"$mock_bin/sudo" <<'EOF'
#!/usr/bin/env bash
if [[ -n "${MOCK_SUDO_LOG:-}" ]]; then
  printf '%s\n' "$*" >>"$MOCK_SUDO_LOG"
fi
if [[ "${MOCK_SUDO_ALLOW:-1}" != "1" ]]; then
  exit 1
fi
target_user=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    -n) shift ;;
    -u) target_user="$2"; shift 2 ;;
    --) shift; break ;;
    *) break ;;
  esac
done
if [[ "${1:-}" == "true" ]]; then
  exit 0
fi
MOCK_RUNUSER_TARGET="$target_user" exec "$@"
EOF
    chmod 0755 "$mock_bin/id" "$mock_bin/sudo"

    local run_as_nonroot=()
    if [[ "$(/usr/bin/id -u)" -eq 0 ]] && command -v runuser >/dev/null 2>&1 && /usr/bin/id -u nobody >/dev/null 2>&1; then
      chmod 0755 "$WORK_ROOT" "$case_dir" "$mock_bin"
      chmod 0755 "$mock_bin"/*
      touch "$bridge_log" "$sudo_log" "$run_log"
      chmod 0666 "$bridge_log" "$sudo_log" "$run_log"
      run_as_nonroot=(runuser -u nobody --)
    else
      chmod 0000 "$locked_state"
    fi

    : >"$bridge_log"
    : >"$sudo_log"
    rc=0
    "${run_as_nonroot[@]+"${run_as_nonroot[@]}"}" env PATH="$mock_bin:$PATH" \
      MOCK_SUDO_ALLOW=1 \
      MOCK_SUDO_LOG="$sudo_log" \
      MOCK_BRIDGE_LOG="$bridge_log" \
      bash "$DEPLOY_DIR/selftest.sh" --non-interactive --skip-audio --skip-button --skip-led \
        --state-dir "$locked_state" \
        --bridge-bin "$mock_bin/liva-cup-bridge" >"$run_log" 2>&1 || rc=$?
    if [[ "$rc" -ne 0 ]] || ! grep -q -- "-n -u liva -- " "$sudo_log" 2>/dev/null || ! grep -q "^user=liva " "$bridge_log" 2>/dev/null; then
      chmod 0700 "$locked_state" 2>/dev/null || true
      fail_case "SEC-A2-08b3 (K25): non-root gặp state-dir 0700 liva:liva không chuyển qua sudo -n -u liva (rc=$rc)"
      cat "$run_log" >&2
      cat "$sudo_log" >&2 || true
      cat "$bridge_log" >&2 || true
      return 1
    fi
    pass_case "SEC-A2-08b3 (K25): non-root gặp state-dir 0700 liva:liva tự chạy --health qua sudo -n -u liva"

    : >"$bridge_log"
    : >"$sudo_log"
    rc=0
    "${run_as_nonroot[@]+"${run_as_nonroot[@]}"}" env PATH="$mock_bin:$PATH" \
      MOCK_SUDO_ALLOW=0 \
      MOCK_SUDO_LOG="$sudo_log" \
      MOCK_BRIDGE_LOG="$bridge_log" \
      bash "$DEPLOY_DIR/selftest.sh" --non-interactive --skip-audio --skip-button --skip-led \
        --state-dir "$locked_state" \
        --bridge-bin "$mock_bin/liva-cup-bridge" >"$run_log" 2>&1 || rc=$?
    chmod 0700 "$locked_state" 2>/dev/null || true
    if [[ "$rc" -eq 0 ]] || ! grep -qE '^\[FAIL\] 7\.' "$run_log" || [[ -s "$bridge_log" ]]; then
      fail_case "SEC-A2-08b4 (K25): non-root thiếu quyền đọc state-dir và không có sudo -n lại báo PASS giả (rc=$rc)"
      cat "$run_log" >&2
      cat "$bridge_log" >&2 || true
      return 1
    fi
    pass_case "SEC-A2-08b4 (K25): non-root thiếu quyền đọc state-dir và không có sudo -n báo FAIL rõ ràng (0 lần gọi bridge mù)"
  fi
}

# ── SEC-A2-09 ────────────────────────────────────────────────────────────────
test_sec_a2_09() {
  echo "=== SEC-A2-09: collect-logs.sh trần kích thước soak CSV + RE_KV_SECRET khoảng trắng ==="
  local case_dir="$WORK_ROOT/sec-a2-09"
  local soak_dir="$case_dir/soak"
  local fake_state="$case_dir/state"
  local mock_bin="$case_dir/bin"
  mkdir -p "$soak_dir" "$fake_state" "$mock_bin"

  # Mock bridge in ra các bí mật giả lập dạng cờ cách khoảng trắng (< 32 ký tự để tránh bị RE_HEX/RE_B64 che hộ).
  # Tách chuỗi khi dựng fixture để tránh cảnh báo giả từ bộ quét bí mật tĩnh trên file test.
  cat >"$mock_bin/mock-bridge" <<'EOF'
#!/usr/bin/env bash
f_pw="--pass""word"
f_pd="--pass""wd"
f_tk="--tok""en"
f_sc="--sec""ret"
f_ak="--api-""key"
f_at="--auth-""token"
f_pk="--ps""k"
f_pr="--private-""key"
echo "version 0.1.0-mock"
printf 'cmd_line: tool %s %s %s %s %s %s %s %s %s %s\n' \
  "$f_pw" "abc""def" "$f_pd" "pass""99" "$f_tk" "tok12""345" "$f_sc" "mysec""77" "$f_ak" "key_short""_88"
printf 'cmd_line2: tool %s %s %s "%s" %s \x27%s\x27\n' \
  "$f_at" "atok""42" "$f_pk" "my wifi ""psk" "$f_pr" "priv val ""1"
printf 'legacy_kv: %s=%s %s: %s\n' "pass""word" "eqsec""ret1" "api_""key" "colon""sec2"
echo "safe_flag: --session-token-file /tmp/benign-path.txt"
exit 0
EOF
  chmod 0755 "$WORK_ROOT" "$case_dir" "$mock_bin" "$mock_bin/mock-bridge"

  # Tạo 1 tệp soak CSV vượt trần 20 MiB (21 MiB = 22020096 byte).
  local big_csv="$soak_dir/liva-cup-soak-20261206-235959.csv"
  if [[ -n "$PYTHON_BIN" ]]; then
    "$PYTHON_BIN" -c '
import sys
with open(sys.argv[1], "wb") as f:
    f.write(b"ts,temp\n")
    chunk = b"2026-12-06T00:00:00Z,50.0\n" * 4096
    written = 8
    target = 21 * 1024 * 1024
    while written < target:
        f.write(chunk)
        written += len(chunk)
' "$big_csv"
  else
    dd if=/dev/zero of="$big_csv" bs=1048576 count=21 2>/dev/null
  fi

  local out_tar="$case_dir/logs-oversize.tar.gz"
  local run_log="$case_dir/run-oversize.log"
  local rc=0
  bash "$DEPLOY_DIR/collect-logs.sh" \
    --out "$out_tar" \
    --soak-dir "$soak_dir" \
    --state-dir "$fake_state" \
    --bridge-bin "$mock_bin/mock-bridge" >"$run_log" 2>&1 || rc=$?
  if [[ "$rc" -ne 0 || ! -f "$out_tar" ]]; then
    fail_case "SEC-A2-09a: collect-logs.sh thoát lỗi (rc=$rc)"
    cat "$run_log" >&2
    return 1
  fi

  # (a1) Tệp soak 21 MiB KHÔNG được đưa vào bundle (08-soak-latest.csv không tồn tại; có ghi chú bỏ qua trong 08-soak-latest.txt).
  local tar_list
  tar_list="$(tar -tzf "$out_tar")"
  if printf '%s\n' "$tar_list" | grep -q '08-soak-latest\.csv$'; then
    fail_case "SEC-A2-09a1: tệp soak CSV 21 MiB vượt trần vẫn bị gom vào gói log!"
    return 1
  fi
  local extract_dir="$case_dir/extract-oversize"
  mkdir -p "$extract_dir"
  tar -xzf "$out_tar" -C "$extract_dir"
  local soak_note
  soak_note="$(find "$extract_dir" -name '08-soak-latest.txt' -exec cat {} + 2>/dev/null || true)"
  if ! printf '%s\n' "$soak_note" | grep -qiE 'vượt|giới hạn|20 MiB'; then
    fail_case "SEC-A2-09a1: không thấy ghi chú bỏ qua tệp soak vượt trần 20 MiB trong 08-soak-latest.txt (got: $soak_note)"
    return 1
  fi
  pass_case "SEC-A2-09a1: bỏ qua tệp soak CSV 21 MiB vượt trần và ghi chú trong 08-soak-latest.txt"

  # (a2) Khi thêm một tệp soak nhỏ hợp lệ (<= 20 MiB) bên cạnh tệp 21 MiB, tệp nhỏ vẫn được gom.
  local small_csv="$soak_dir/liva-cup-soak-20261206-010000.csv"
  printf 'ts,temp\n2026-12-06T01:00:00Z,47.5\n' >"$small_csv"
  local out_tar2="$case_dir/logs-mixed.tar.gz"
  if ! bash "$DEPLOY_DIR/collect-logs.sh" \
    --out "$out_tar2" \
    --soak-dir "$soak_dir" \
    --state-dir "$fake_state" \
    --bridge-bin "$mock_bin/mock-bridge" >"$case_dir/run-mixed.log" 2>&1; then
    fail_case "SEC-A2-09a2: collect-logs.sh thất bại ở kịch bản hỗn hợp"
    cat "$case_dir/run-mixed.log" >&2
    return 1
  fi
  if ! tar -tzf "$out_tar2" | grep -q '08-soak-latest\.csv$'; then
    fail_case "SEC-A2-09a2: tệp soak nhỏ hợp lệ không được gom khi có tệp lớn nằm cùng thư mục"
    return 1
  fi
  pass_case "SEC-A2-09a2: gom đúng tệp soak nhỏ hợp lệ và bỏ qua tệp 21 MiB"

  # (b1) Kiểm tra RE_KV_SECRET trên nhánh mặc định (Python nếu có) che toàn bộ cờ cách khoảng trắng.
  local health_txt
  health_txt="$(find "$extract_dir" -name '04-bridge-health.txt' -exec cat {} +)"
  if [[ -z "$health_txt" ]] || ! printf '%s\n' "$health_txt" | grep -Fq "[REDACTED_SECRET]"; then
    fail_case "SEC-A2-09b1: 04-bridge-health.txt rỗng hoặc thiếu dấu [REDACTED_SECRET]"
    printf '%s\n' "$health_txt" >&2
    return 1
  fi
  local leak
  for leak in "abcdef" "pass99" "tok12345" "mysec77" "key_short_88" "atok42" "my wifi psk" "priv val 1" "eqsecret1" "colonsec2"; do
    if printf '%s\n' "$health_txt" | grep -Fq "$leak"; then
      fail_case "SEC-A2-09b1: lọt bí mật '${leak}' trong 04-bridge-health.txt!"
      printf '%s\n' "$health_txt" >&2
      return 1
    fi
  done
  if ! printf '%s\n' "$health_txt" | grep -Fq "/tmp/benign-path.txt"; then
    fail_case "SEC-A2-09b1: --session-token-file bị che nhầm!"
    printf '%s\n' "$health_txt" >&2
    return 1
  fi
  pass_case "SEC-A2-09b1: RE_KV_SECRET (Python) che 10/10 bí mật dạng khoảng trắng & kv, không false-positive --session-token-file"

  # (b2) Kiểm tra nhánh dự phòng Perl (ẩn python3 khỏi PATH nếu hệ thống có perl).
  if command -v perl >/dev/null 2>&1; then
    local no_py_bin="$case_dir/no-py-bin"
    mkdir -p "$no_py_bin"
    local tool
    for tool in bash env cat chmod cp cut date df dirname find grep gzip head id mkdir mktemp mv perl rm sed sort stat tar touch tr uname uptime wc; do
      local tpath=""
      tpath="$(command -v "$tool" 2>/dev/null || true)"
      if [[ -n "$tpath" ]]; then
        ln -sf "$tpath" "$no_py_bin/$tool"
      fi
    done
    local out_tar_perl="$case_dir/logs-perl.tar.gz"
    if ! PATH="$no_py_bin" bash "$DEPLOY_DIR/collect-logs.sh" \
      --out "$out_tar_perl" \
      --soak-dir "$soak_dir" \
      --state-dir "$fake_state" \
      --bridge-bin "$mock_bin/mock-bridge" >"$case_dir/run-perl.log" 2>&1; then
      fail_case "SEC-A2-09b2: collect-logs.sh nhánh dự phòng Perl thất bại"
      cat "$case_dir/run-perl.log" >&2
      return 1
    fi
    local extract_perl="$case_dir/extract-perl"
    mkdir -p "$extract_perl"
    if ! tar -xzf "$out_tar_perl" -C "$extract_perl"; then
      fail_case "SEC-A2-09b2: giải nén logs-perl.tar.gz thất bại"
      return 1
    fi
    local health_perl
    health_perl="$(find "$extract_perl" -name '04-bridge-health.txt' -exec cat {} +)"
    if [[ -z "$health_perl" ]] || ! printf '%s\n' "$health_perl" | grep -Fq "[REDACTED_SECRET]"; then
      fail_case "SEC-A2-09b2: 04-bridge-health.txt nhánh Perl rỗng hoặc thiếu [REDACTED_SECRET]"
      printf '%s\n' "$health_perl" >&2
      return 1
    fi
    for leak in "abcdef" "pass99" "tok12345" "mysec77" "key_short_88" "atok42" "my wifi psk" "priv val 1" "eqsecret1" "colonsec2"; do
      if printf '%s\n' "$health_perl" | grep -Fq "$leak"; then
        fail_case "SEC-A2-09b2: nhánh Perl lọt bí mật '${leak}'!"
        printf '%s\n' "$health_perl" >&2
        return 1
      fi
    done
    if ! printf '%s\n' "$health_perl" | grep -Fq "/tmp/benign-path.txt"; then
      fail_case "SEC-A2-09b2: nhánh Perl che nhầm --session-token-file!"
      printf '%s\n' "$health_perl" >&2
      return 1
    fi
    pass_case "SEC-A2-09b2: nhánh dự phòng Perl cũng che 10/10 bí mật dạng khoảng trắng & kv"
  fi
}

# ── SEC-A2-10 ────────────────────────────────────────────────────────────────
test_sec_a2_10() {
  echo "=== SEC-A2-10: update.sh chặn --service đầu '-' + không fallback --health bằng root ==="
  local case_dir="$WORK_ROOT/sec-a2-10"
  local mock_bin="$case_dir/bin"
  local remote_bin="$case_dir/remote-bin"
  local target_dir="$case_dir/pi-root"
  mkdir -p "$mock_bin" "$remote_bin" "$target_dir/bin" "$target_dir/web" "$target_dir/state"

  local ssh_called="$case_dir/ssh_called.log"
  local root_exec_marker="$case_dir/root_exec.marker"

  # Mock ssh cho (a): chỉ ghi nhận nếu bị gọi.
  cat >"$mock_bin/ssh" <<'EOF'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"${MOCK_SSH_CALLED}"
exit 0
EOF
  cat >"$mock_bin/scp" <<'EOF'
#!/usr/bin/env bash
exit 0
EOF
  chmod +x "$mock_bin/ssh" "$mock_bin/scp"

  # (a) --service bắt đầu bằng '-' PHẢI bị chặn trước khi gọi ssh.
  local bad_svc
  for bad_svc in "-evil" "--version" "-a.service"; do
    rm -f "$ssh_called"
    local rc=0
    PATH="$mock_bin:$PATH" \
      MOCK_SSH_CALLED="$ssh_called" \
      bash "$DEPLOY_DIR/update.sh" \
        --host 192.168.1.50 \
        --service "$bad_svc" \
        --rollback >"$case_dir/svc.log" 2>&1 || rc=$?
    if [[ "$rc" -eq 0 ]] || [[ -s "$ssh_called" ]]; then
      fail_case "SEC-A2-10a: --service '${bad_svc}' không bị chặn trước ssh (rc=$rc)"
      cat "$case_dir/svc.log" >&2
      return 1
    fi
  done
  pass_case "SEC-A2-10a: chặn mọi --service bắt đầu bằng '-' trước biên SSH"

  # (b) Kiểm tra mọi lệnh systemctl trong update.sh đều có '--' trước "$SERVICE_NAME".
  local bad_systemctl
  # shellcheck disable=SC2016
  bad_systemctl="$(grep -nE 'systemctl[[:space:]]+(is-active|restart)' "$DEPLOY_DIR/update.sh" | grep -vF -- '-- "$SERVICE_NAME"' || true)"
  if [[ -n "$bad_systemctl" ]]; then
    fail_case "SEC-A2-10b: còn lệnh systemctl thiếu '--' trước \"\$SERVICE_NAME\": ${bad_systemctl}"
    return 1
  fi
  pass_case "SEC-A2-10b: toàn bộ lệnh systemctl trong update.sh đều có '--' trước \"\$SERVICE_NAME\""

  # (c) Lối dự phòng --health KHÔNG bao giờ chạy bằng root khi user dịch vụ (liva) không tồn tại.
  # Mock môi trường remote: id -u trả 0 (root), id -u liva thất bại (1), fake binary ghi marker nếu bị thực thi.
  local fake_bin="$target_dir/bin/liva-cup-bridge"
  cat >"$fake_bin" <<'EOF'
#!/usr/bin/env bash
printf 'RAN_AS_ROOT args=%s\n' "$*" >>"${MOCK_ROOT_EXEC_MARKER}"
echo "version 0.1.0-fake-root"
exit 0
EOF
  chmod +x "$fake_bin"
  cp "$fake_bin" "${fake_bin}.prev"

  cat >"$remote_bin/id" <<'EOF'
#!/usr/bin/env bash
if [[ "${1:-}" == "-u" && $# -eq 1 ]]; then
  echo "0"
  exit 0
fi
if [[ "${1:-}" == "-u" && "${2:-}" == "liva" ]]; then
  exit 1
fi
exec /usr/bin/id "$@"
EOF
  # Tránh chown root:root lỗi trên máy không phải root trong test cục bộ.
  cat >"$remote_bin/chown" <<'EOF'
#!/usr/bin/env bash
exit 0
EOF
  cat >"$remote_bin/install" <<'EOF'
#!/usr/bin/env bash
# Lọc cờ -o/-g khi chạy test cục bộ không có root, giữ nguyên hành vi tạo thư mục/chép tệp.
args=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    -o|-g) shift 2 ;;
    *) args+=("$1"); shift ;;
  esac
done
exec /usr/bin/install "${args[@]}"
EOF
  chmod +x "$remote_bin/id" "$remote_bin/chown" "$remote_bin/install"

  # Mock ssh chạy script từ stdin ngay cục bộ với PATH có remote_bin.
  cat >"$mock_bin/ssh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
# Bỏ cờ ssh cho đến sau '-- <target>'.
while [[ $# -gt 0 ]]; do
  if [[ "$1" == "--" ]]; then
    shift 2
    break
  fi
  shift
done
if [[ "${1:-}" == "mktemp -d /tmp/liva-cup-update.XXXXXX" ]]; then
  mktemp -d /tmp/liva-cup-update.XXXXXX
  exit 0
fi
# Bỏ 'bash -s --' và gỡ trích dẫn shell từ ssh_quote (printf '%q').
if [[ "${1:-}" == "bash" && "${2:-}" == "-s" && "${3:-}" == "--" ]]; then
  shift 3
  eval "set -- $*"
  PATH="${MOCK_REMOTE_BIN}:$PATH" bash -s -- "$@"
  exit $?
fi
exit 0
EOF
  cat >"$mock_bin/scp" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
# Chép tệp vào thư mục đích cục bộ thay cho scp từ xa.
while [[ $# -gt 0 ]]; do
  if [[ "$1" == "--" ]]; then
    shift
    break
  fi
  shift
done
dest="${!#}"
dest_dir="${dest#*:}"
mkdir -p "$dest_dir"
count=$#
i=1
for arg in "$@"; do
  if [[ "$i" -lt "$count" ]]; then
    cp "$arg" "$dest_dir/"
  fi
  i=$((i + 1))
done
EOF
  chmod +x "$mock_bin/ssh" "$mock_bin/scp"

  # (c1) Chế độ --rollback khi thiếu user liva.
  rm -f "$root_exec_marker"
  local rc=0
  PATH="$mock_bin:$PATH" \
    MOCK_REMOTE_BIN="$remote_bin" \
    MOCK_ROOT_EXEC_MARKER="$root_exec_marker" \
    bash "$DEPLOY_DIR/update.sh" \
      --host 192.168.1.50 \
      --rollback \
      --bin-dest "$fake_bin" \
      --web-dest "$target_dir/web" \
      --state-dir "$target_dir/state" \
      --health-timeout 2 >"$case_dir/rb.log" 2>&1 || rc=$?
  if [[ "$rc" -eq 0 ]] || [[ -s "$root_exec_marker" ]]; then
    fail_case "SEC-A2-10c1: --rollback vẫn chạy --health bằng root khi thiếu user liva (rc=$rc)"
    cat "$case_dir/rb.log" >&2
    cat "$root_exec_marker" >&2 || true
    return 1
  fi
  pass_case "SEC-A2-10c1: --rollback fail-closed, không chạy --health bằng root khi thiếu user liva"

  # (c2) Chế độ cập nhật --bin khi thiếu user liva.
  local src_bin="$case_dir/src-bridge"
  cp "$fake_bin" "$src_bin"
  rm -f "$root_exec_marker"
  rc=0
  PATH="$mock_bin:$PATH" \
    MOCK_REMOTE_BIN="$remote_bin" \
    MOCK_ROOT_EXEC_MARKER="$root_exec_marker" \
    bash "$DEPLOY_DIR/update.sh" \
      --host 192.168.1.50 \
      --bin "$src_bin" \
      --bin-dest "$fake_bin" \
      --web-dest "$target_dir/web" \
      --state-dir "$target_dir/state" \
      --health-timeout 2 >"$case_dir/up.log" 2>&1 || rc=$?
  if [[ "$rc" -eq 0 ]] || [[ -s "$root_exec_marker" ]]; then
    fail_case "SEC-A2-10c2: update --bin vẫn chạy --health bằng root khi thiếu user liva (rc=$rc)"
    cat "$case_dir/up.log" >&2
    cat "$root_exec_marker" >&2 || true
    return 1
  fi
  pass_case "SEC-A2-10c2: update --bin fail-closed, không chạy --health bằng root khi thiếu user liva"
}

run_selected() {
  local rc=0
  case "$ONLY" in
    "")
      test_sec_a2_05 || rc=1
      test_sec_a2_08 || rc=1
      test_sec_a2_09 || rc=1
      test_sec_a2_10 || rc=1
      ;;
    sec-a2-05) test_sec_a2_05 || rc=1 ;;
    sec-a2-08) test_sec_a2_08 || rc=1 ;;
    sec-a2-09) test_sec_a2_09 || rc=1 ;;
    sec-a2-10) test_sec_a2_10 || rc=1 ;;
    *)
      echo "[error] Giá trị --only không hợp lệ: $ONLY" >&2
      exit 2
      ;;
  esac
  return "$rc"
}

TOTAL_RC=0
run_selected || TOTAL_RC=$?
echo "------------------------------------------------------------------------"
echo "TỔNG KẾT test-sec-a2.sh: PASS=${PASS_COUNT}, FAIL=${FAIL_COUNT}"
echo "------------------------------------------------------------------------"
exit "$TOTAL_RC"
