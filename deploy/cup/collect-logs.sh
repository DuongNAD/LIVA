#!/usr/bin/env bash
set -euo pipefail

# Gom gói log chẩn đoán Cốc Lyra (M41 CUP-LOG-BUNDLE) ra /var/tmp/liva-cup-logs-<giờ>.tar.gz.
# - Chỉ thu thập thông tin chẩn đoán (journalctl 24h, --health, check-audio, wpctl, wlr-randr, soak CSV mới nhất, uname/os-release).
# - TUYỆT ĐỐI KHÔNG bao giờ đọc hay gom tệp trong --state-dir (session.token, cup_trust.enc, paired_server.json, cup_identity.json),
#   khoá SSH hoặc mật khẩu Wi-Fi.
# - Bắt buộc che bí mật (hex/base64 >= 32 ký tự, Bearer ..., PIN 6 số sau chữ PIN, PEM, psk/password, đường dẫn state dir)
#   trước khi nén; fail-closed nếu thiếu bộ lọc redaction.

umask 077

STATE_DIR="/var/lib/liva-cup-bridge"
SOAK_DIR="/var/tmp"
SINCE="24 hours ago"
BRIDGE_BIN="/usr/local/bin/liva-cup-bridge"
AUDIO_CHECK_BIN="/usr/local/bin/liva-cup-check-audio"
SERVICE_USER="liva"
WLED_URL=""
OUT_FILE=""
# SEC-A2-09: trần kích thước tối đa cho tệp soak CSV trong /var/tmp (20 MiB = 20971520 byte).
MAX_SOAK_CSV_BYTES=$((20 * 1024 * 1024))

usage() {
  cat <<'EOF'
Sử dụng:
  liva-cup-collect-logs [--out /var/tmp/liva-cup-logs-<giờ>.tar.gz] \
    [--state-dir /var/lib/liva-cup-bridge] [--soak-dir /var/tmp] \
    [--since "24 hours ago"] [--wled-url http://<ip-lan>]

Tuỳ chọn:
  --out <file>          Đường dẫn tệp .tar.gz đầu ra (mặc định: /var/tmp/liva-cup-logs-<YYYYMMDD-HHMMSS>.tar.gz).
  --state-dir <dir>     Thư mục trạng thái của cầu nối (chỉ truyền cho --health và dùng để che đường dẫn, KHÔNG BAO GIỜ gom tệp).
  --soak-dir <dir>      Thư mục chứa CSV soak (mặc định: /var/tmp).
  --since <khoảng>      Cửa sổ thời gian journalctl (mặc định: "24 hours ago").
  --bridge-bin <path>   Đường dẫn binary liva-cup-bridge (mặc định: /usr/local/bin/liva-cup-bridge).
  --wled-url <url>      URL WLED tuỳ chọn truyền cho --health.
  -h, --help            Hiện hướng dẫn này.
EOF
}

die() {
  echo "[error] $*" >&2
  exit 1
}

require_value() {
  local flag="$1"
  local val="${2:-}"
  if [[ -z "$val" ]]; then
    die "Thiếu giá trị cho tham số $flag."
  fi
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --out)
      require_value "$1" "${2:-}"
      OUT_FILE="$2"
      shift 2
      ;;
    --state-dir)
      require_value "$1" "${2:-}"
      STATE_DIR="$2"
      shift 2
      ;;
    --soak-dir)
      require_value "$1" "${2:-}"
      SOAK_DIR="$2"
      shift 2
      ;;
    --since)
      require_value "$1" "${2:-}"
      SINCE="$2"
      shift 2
      ;;
    --bridge-bin)
      require_value "$1" "${2:-}"
      BRIDGE_BIN="$2"
      shift 2
      ;;
    --wled-url)
      require_value "$1" "${2:-}"
      WLED_URL="$2"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      die "Tham số không hỗ trợ: $1 (dùng --help để xem hướng dẫn)."
      ;;
  esac
done

TIMESTAMP="$(date '+%Y%m%d-%H%M%S')"
if [[ -z "$OUT_FILE" ]]; then
  OUT_FILE="/var/tmp/liva-cup-logs-${TIMESTAMP}.tar.gz"
fi

# Chuẩn hoá bỏ dấu '/' dư ở cuối STATE_DIR và từ chối '/' (tránh che toàn bộ ký tự '/' trong log).
if [[ "$STATE_DIR" == "/" ]]; then
  die "Giá trị --state-dir không được là '/'."
fi
STATE_DIR="${STATE_DIR%/}"
if [[ -z "$STATE_DIR" ]]; then
  die "Giá trị --state-dir không hợp lệ."
fi
if [[ -d "$OUT_FILE" ]]; then
  die "Đường dẫn --out là thư mục đã tồn tại, vui lòng truyền đường dẫn tệp .tar.gz: ${OUT_FILE}"
fi

STAGE_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/liva-cup-collect.XXXXXX")"
BUNDLE_NAME="liva-cup-logs-${TIMESTAMP}"
BUNDLE_DIR="${STAGE_ROOT}/${BUNDLE_NAME}"
mkdir -p "$BUNDLE_DIR"

TMP_OUT=""
cleanup() {
  rm -rf "$STAGE_ROOT"
  if [[ -n "${TMP_OUT:-}" && -e "$TMP_OUT" ]]; then
    rm -f "$TMP_OUT"
  fi
}
trap cleanup EXIT

run_capture() {
  local dest="$1"
  shift
  local rc=0
  "$@" >"$dest" 2>&1 || rc=$?
  printf '\n[exit_code=%d]\n' "$rc" >>"$dest"
}

# 1. Hệ thống: uname + /etc/os-release (chỉ thông tin HĐH, không đọc bí mật hệ thống).
{
  echo "=== timestamp_utc ==="
  date -u '+%Y-%m-%dT%H:%M:%SZ'
  echo "=== uname -a ==="
  uname -a
  echo "=== /etc/os-release ==="
  if [[ -r /etc/os-release ]]; then
    cat /etc/os-release
  else
    echo "(không đọc được /etc/os-release)"
  fi
  echo "=== uptime ==="
  uptime 2>&1 || true
  echo "=== df -h / /var/tmp ==="
  df -h / /var/tmp 2>&1 || true
} >"${BUNDLE_DIR}/01-system.txt"

# 2. journalctl 24 giờ gần nhất của liva-cup-bridge và kiosk.
if command -v journalctl >/dev/null 2>&1; then
  run_capture "${BUNDLE_DIR}/02-journal-bridge.txt" \
    journalctl -u liva-cup-bridge.service --since "$SINCE" --no-pager

  {
    echo "=== journalctl -t liva-cup-kiosk ==="
    journalctl -t liva-cup-kiosk --since "$SINCE" --no-pager 2>&1 || true
    echo ""
    echo "=== journalctl --user -u liva-cup-kiosk ==="
    journalctl --user -u liva-cup-kiosk --since "$SINCE" --no-pager 2>&1 || true
  } >"${BUNDLE_DIR}/03-journal-kiosk.txt"
else
  echo "(không tìm thấy journalctl trên hệ thống này)" >"${BUNDLE_DIR}/02-journal-bridge.txt"
  echo "(không tìm thấy journalctl trên hệ thống này)" >"${BUNDLE_DIR}/03-journal-kiosk.txt"
fi

# 3. liva-cup-bridge --health (chỉ-đọc; không bao giờ đọc/sao chép tệp từ state dir).
BRIDGE_CMD=""
if [[ -x "$BRIDGE_BIN" ]]; then
  BRIDGE_CMD="$BRIDGE_BIN"
elif command -v liva-cup-bridge >/dev/null 2>&1; then
  BRIDGE_CMD="$(command -v liva-cup-bridge)"
fi

if [[ -n "$BRIDGE_CMD" ]]; then
  declare -a HEALTH_ARGS=(--health --state-dir "$STATE_DIR")
  if [[ -n "$WLED_URL" ]]; then
    HEALTH_ARGS+=(--wled-url "$WLED_URL")
  fi
  if [[ "$(id -u)" -eq 0 ]] && id -u "$SERVICE_USER" >/dev/null 2>&1 && command -v runuser >/dev/null 2>&1; then
    run_capture "${BUNDLE_DIR}/04-bridge-health.txt" runuser -u "$SERVICE_USER" -- "$BRIDGE_CMD" "${HEALTH_ARGS[@]}"
  else
    run_capture "${BUNDLE_DIR}/04-bridge-health.txt" "$BRIDGE_CMD" "${HEALTH_ARGS[@]}"
  fi
else
  echo "(không tìm thấy binary liva-cup-bridge tại ${BRIDGE_BIN})" >"${BUNDLE_DIR}/04-bridge-health.txt"
fi

# 4. liva-cup-check-audio.
AUDIO_CMD=""
if [[ -x "$AUDIO_CHECK_BIN" ]]; then
  AUDIO_CMD="$AUDIO_CHECK_BIN"
elif command -v liva-cup-check-audio >/dev/null 2>&1; then
  AUDIO_CMD="$(command -v liva-cup-check-audio)"
fi

if [[ -n "$AUDIO_CMD" ]]; then
  run_capture "${BUNDLE_DIR}/05-check-audio.txt" "$AUDIO_CMD"
else
  echo "(không tìm thấy liva-cup-check-audio)" >"${BUNDLE_DIR}/05-check-audio.txt"
fi

# 5. wpctl status.
if command -v wpctl >/dev/null 2>&1; then
  run_capture "${BUNDLE_DIR}/06-wpctl-status.txt" wpctl status
else
  echo "(không tìm thấy wpctl)" >"${BUNDLE_DIR}/06-wpctl-status.txt"
fi

# 6. wlr-randr.
if command -v wlr-randr >/dev/null 2>&1; then
  run_capture "${BUNDLE_DIR}/07-wlr-randr.txt" env WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-0}" wlr-randr
else
  echo "(không tìm thấy wlr-randr)" >"${BUNDLE_DIR}/07-wlr-randr.txt"
fi

# 7. CSV soak gần nhất nếu có (chỉ lấy tệp thường <= 20 MiB, từ chối symlink để tránh lộ tệp hệ thống/state dir hoặc cạn RAM, SEC-A2-09).
file_size_bytes() {
  local f="$1"
  if stat -c '%s' "$f" >/dev/null 2>&1; then
    stat -c '%s' "$f"
  elif stat -f '%z' "$f" >/dev/null 2>&1; then
    stat -f '%z' "$f"
  else
    wc -c < "$f" | tr -d '[:space:]'
  fi
}

list_soak_candidates_by_mtime() {
  local dir="$1"
  local max_bytes="$2"
  local limit_c=$((max_bytes + 1))
  local out=""
  if out="$(find "$dir" -maxdepth 1 -type f ! -type l -name 'liva-cup-soak-*.csv' -size "-${limit_c}c" -printf '%T@ %p\n' 2>/dev/null)"; then
    if [[ -n "$out" ]]; then
      printf '%s\n' "$out" | sort -rn | cut -d' ' -f2-
    fi
    return 0
  fi
  # Dự phòng cho BSD find (macOS không có -printf).
  local f=""
  while IFS= read -r f; do
    [[ -n "$f" ]] || continue
    local mtime="0"
    mtime="$(stat -f '%m' "$f" 2>/dev/null || echo 0)"
    printf '%s %s\n' "$mtime" "$f"
  done < <(find "$dir" -maxdepth 1 -type f ! -type l -name 'liva-cup-soak-*.csv' -size "-${limit_c}c" 2>/dev/null) | sort -rn | cut -d' ' -f2-
}

LATEST_SOAK=""
SKIPPED_OVERSIZE_SOAK=0
if [[ -d "$SOAK_DIR" ]]; then
  if [[ -n "$(find "$SOAK_DIR" -maxdepth 1 -type f ! -type l -name 'liva-cup-soak-*.csv' -size "+${MAX_SOAK_CSV_BYTES}c" 2>/dev/null | head -n 1)" ]]; then
    SKIPPED_OVERSIZE_SOAK=1
  fi
  while IFS= read -r candidate; do
    if [[ -n "$candidate" && -f "$candidate" && ! -L "$candidate" ]]; then
      local_sz="$(file_size_bytes "$candidate" 2>/dev/null || echo "$((MAX_SOAK_CSV_BYTES + 1))")"
      if [[ "$local_sz" =~ ^[0-9]+$ ]] && (( local_sz <= MAX_SOAK_CSV_BYTES )); then
        LATEST_SOAK="$candidate"
        break
      else
        SKIPPED_OVERSIZE_SOAK=1
      fi
    fi
  done < <(list_soak_candidates_by_mtime "$SOAK_DIR" "$MAX_SOAK_CSV_BYTES")
fi

if [[ -n "$LATEST_SOAK" ]]; then
  cp -P -- "$LATEST_SOAK" "${BUNDLE_DIR}/08-soak-latest.csv"
  copied_sz="$(file_size_bytes "${BUNDLE_DIR}/08-soak-latest.csv" 2>/dev/null || echo "$((MAX_SOAK_CSV_BYTES + 1))")"
  if [[ -L "${BUNDLE_DIR}/08-soak-latest.csv" || ! "$copied_sz" =~ ^[0-9]+$ ]] || (( copied_sz > MAX_SOAK_CSV_BYTES )); then
    rm -f "${BUNDLE_DIR}/08-soak-latest.csv"
    echo "(đã bỏ qua tệp liva-cup-soak-*.csv vượt quá giới hạn 20 MiB hoặc thay đổi lúc sao chép trong ${SOAK_DIR})" >"${BUNDLE_DIR}/08-soak-latest.txt"
  else
    chmod 0600 "${BUNDLE_DIR}/08-soak-latest.csv"
  fi
elif [[ "$SKIPPED_OVERSIZE_SOAK" -eq 1 ]]; then
  echo "(đã bỏ qua tệp liva-cup-soak-*.csv vượt quá giới hạn 20 MiB trong ${SOAK_DIR})" >"${BUNDLE_DIR}/08-soak-latest.txt"
else
  echo "(chưa có tệp liva-cup-soak-*.csv trong ${SOAK_DIR})" >"${BUNDLE_DIR}/08-soak-latest.txt"
fi

# 8. Bắt buộc che bí mật trên TOÀN BỘ tệp đã gom trước khi đóng gói (fail-closed nếu thiếu công cụ).
redact_bundle_dir() {
  local target_dir="$1"
  local state_dir="$2"

  if command -v python3 >/dev/null 2>&1; then
    python3 - "$target_dir" "$state_dir" <<'PY'
import os, re, sys

target_dir, state_dir = sys.argv[1], sys.argv[2]

SAFE_PATH_PREFIXES = (
    "/usr/", "/etc/", "/opt/", "/lib/", "/bin/", "/sbin/",
    "/sys/", "/dev/", "/proc/", "/run/", "/boot/", "/mnt/", "/media/",
)

# 1. Khối PEM private key / certificate
RE_PEM = re.compile(
    r"-----BEGIN [A-Z0-9 ]+-----[\s\S]*?-----END [A-Z0-9 ]+-----",
    re.MULTILINE,
)
# 2. URI ghép đôi QR của LIVA (liva-pair://v1?host=...&fp=...&code=XXX-XXX)
RE_PAIR_URI = re.compile(r"""(?i)\bliva-pair://[^\s"'<>`,;)}\]]+""")
# 3. Thẻ meta chứa token cục bộ của Cốc (<meta name="liva-cup-token" content="...">)
RE_META_TOKEN_A = re.compile(
    r"""(?i)(<meta\b[^>]*\bname\s*=\s*["']liva-cup-token["'][^>]*\bcontent\s*=\s*["'])([^"']*)(["'])"""
)
RE_META_TOKEN_B = re.compile(
    r"""(?i)(<meta\b[^>]*\bcontent\s*=\s*["'])([^"']*)(["'][^>]*\bname\s*=\s*["']liva-cup-token["'])"""
)
# 4. Bearer token
RE_BEARER = re.compile(r"(?i)\b(Bearer)[ \t]+([^\s\"'<>`,;]+)")
# 5. Subprotocol token của cầu nối cục bộ
RE_LIVA_TOKEN = re.compile(r"(?i)\bliva-token\.([^\s\"'<>`,;]+)")
# 6. Mã PIN 6 chữ số (123456, 123-456, 123 456) sau PIN / pair_code / code (cả JSON lẫn ngoặc kép/đơn)
RE_PIN = re.compile(
    r"""(?i)\b(PIN(?:[ _-]?code)?|pair(?:ing)?[_-]?code|code)\b(["']?[ \t:=#-]*["']?)([0-9]{3}[- ]?[0-9]{3})(?![0-9])"""
)
# 7. Cặp khoá-giá trị bí mật thường gặp (Wi-Fi psk, password, token, secret, api_key;
#    cả JSON, query ?token=, ngoặc kép/đơn, lẫn cờ dòng lệnh cách khoảng trắng như --password abcdef, SEC-A2-09).
_SECRET_KEY_NAMES = (
    r"psk|password|passwd|wifi[_-]?pass(?:word)?|"
    r"auth[_-]?token|session[_-]?token|device[_-]?token|"
    r"api[_-]?key|client[_-]?secret|private[_-]?key|secret|token"
)
RE_KV_SECRET = re.compile(
    r"""(?i)((?:--(?:"""
    + _SECRET_KEY_NAMES
    + r""")[ \t]+|\b(?:"""
    + _SECRET_KEY_NAMES
    + r""")\b["']?[ \t]*[:=][ \t]*))(?:"[^"\r\n]*"|'[^'\r\n]*'|[^\s"',;&)}\]]+)"""
)
# 8. Đường dẫn state dir (cả mặc định /var/lib/liva-cup-bridge lẫn --state-dir tuỳ chỉnh)
state_patterns = [re.escape("/var/lib/liva-cup-bridge")]
if state_dir and state_dir != "/var/lib/liva-cup-bridge":
    state_patterns.append(re.escape(state_dir))
RE_STATE_PATH = re.compile(
    r"(?:" + "|".join(state_patterns) + r")(?:/[^\s\"'<>`,;)}\]]*)?"
)
# 9. Tên tệp bí mật tuyệt đối không để lọt (kể cả đứng riêng lẻ trong log)
RE_SECRET_FILE = re.compile(
    r"(?i)\b(?:session\.token|cup_trust\.enc|paired_server\.json|cup_identity\.json|wpa_supplicant\.conf|id_ed25519|id_rsa)\b"
)
# 10. Chuỗi hex >= 32 ký tự
RE_HEX = re.compile(r"(?<![0-9A-Fa-f])[0-9A-Fa-f]{32,}(?![0-9A-Fa-f])")
# 11. Chuỗi base64 / base64url >= 32 ký tự (bỏ qua đường dẫn hệ thống an toàn như /usr/local/bin/...)
RE_B64 = re.compile(r"(?<![A-Za-z0-9+/=_-])([A-Za-z0-9+/_-]{32,}={0,2})(?![A-Za-z0-9+/=_-])")
# 12. Từng phân đoạn không chứa '/' dài >= 32 ký tự mang hình thái base64/token
RE_SEG_TOKEN = re.compile(r"(?<![A-Za-z0-9+_-])([A-Za-z0-9+_-]{32,}={0,2})(?![A-Za-z0-9+_-])")

def replace_b64(m: re.Match) -> str:
    val = m.group(1)
    if val.startswith(SAFE_PATH_PREFIXES):
        return val
    return "[REDACTED_TOKEN]"

def replace_seg(m: re.Match) -> str:
    val = m.group(1)
    # Không che chuỗi toàn chữ thường có gạch ngang kiểu tên gói dài vô hại trừ khi có số/chữ hoa/base64 padding
    if re.fullmatch(r"[a-z]+(?:-[a-z]+)+", val):
        return val
    return "[REDACTED_TOKEN]"

def redact_text(text: str) -> str:
    text = RE_PEM.sub("[REDACTED_PEM]", text)
    text = RE_PAIR_URI.sub("liva-pair://[REDACTED_PAIR_URI]", text)
    text = RE_META_TOKEN_A.sub(r"\1[REDACTED_TOKEN]\3", text)
    text = RE_META_TOKEN_B.sub(r"\1[REDACTED_TOKEN]\3", text)
    text = RE_BEARER.sub(r"\1 [REDACTED_TOKEN]", text)
    text = RE_LIVA_TOKEN.sub("liva-token.[REDACTED_TOKEN]", text)
    text = RE_PIN.sub(r"\1\2[REDACTED_PIN]", text)
    text = RE_KV_SECRET.sub(r"\1[REDACTED_SECRET]", text)
    text = RE_STATE_PATH.sub("[REDACTED_STATE_DIR]", text)
    text = RE_SECRET_FILE.sub("[REDACTED_SECRET_FILE]", text)
    text = RE_HEX.sub("[REDACTED_TOKEN]", text)
    text = RE_B64.sub(replace_b64, text)
    text = RE_SEG_TOKEN.sub(replace_seg, text)
    return text

for root, _dirs, files in os.walk(target_dir):
    for name in sorted(files):
        path = os.path.join(root, name)
        if os.path.islink(path):
            os.unlink(path)
            continue
        raw = open(path, "rb").read().decode("utf-8", errors="replace")
        cleaned = redact_text(raw)
        with open(path, "w", encoding="utf-8") as fh:
            fh.write(cleaned)
        os.chmod(path, 0o600)
PY
  elif command -v perl >/dev/null 2>&1; then
    export LIVA_REDACT_STATE_DIR="$state_dir"
    find "$target_dir" -type f -print0 | while IFS= read -r -d '' f; do
      perl -0777 -i -pe '
        my $sd = $ENV{LIVA_REDACT_STATE_DIR} // "/var/lib/liva-cup-bridge";
        s/-----BEGIN [A-Z0-9 ]+-----.*?-----END [A-Z0-9 ]+-----/[REDACTED_PEM]/gs;
        s/\bliva-pair:\/\/[^\s"\x27<>`,;)}\]]+/liva-pair:\/\/[REDACTED_PAIR_URI]/gi;
        s/(<meta\b[^>]*\bname\s*=\s*["\x27]liva-cup-token["\x27][^>]*\bcontent\s*=\s*["\x27])([^"\x27]*)(["\x27])/$1[REDACTED_TOKEN]$3/gi;
        s/(<meta\b[^>]*\bcontent\s*=\s*["\x27])([^"\x27]*)(["\x27][^>]*\bname\s*=\s*["\x27]liva-cup-token["\x27])/$1[REDACTED_TOKEN]$3/gi;
        s/\b(Bearer)[ \t]+[^\s"\x27<>`,;]+/$1 [REDACTED_TOKEN]/gi;
        s/\bliva-token\.[^\s"\x27<>`,;]+/liva-token.[REDACTED_TOKEN]/gi;
        s/\b(PIN(?:[ _-]?code)?|pair(?:ing)?[_-]?code|code)\b(["\x27]?[ \t:=#-]*["\x27]?)[0-9]{3}[- ]?[0-9]{3}(?![0-9])/$1$2[REDACTED_PIN]/gi;
        s/((?:--(?:psk|password|passwd|wifi[_-]?pass(?:word)?|auth[_-]?token|session[_-]?token|device[_-]?token|api[_-]?key|client[_-]?secret|private[_-]?key|secret|token)[ \t]+|\b(?:psk|password|passwd|wifi[_-]?pass(?:word)?|auth[_-]?token|session[_-]?token|device[_-]?token|api[_-]?key|client[_-]?secret|private[_-]?key|secret|token)\b["\x27]?[ \t]*[:=][ \t]*))(?:"[^"\r\n]*"|\x27[^\x27\r\n]*\x27|[^\s"\x27,;&)}\]]+)/${1}[REDACTED_SECRET]/gi;
        s!\Q/var/lib/liva-cup-bridge\E(?:/[^\s"\x27<>`,;)}\]]*)?![REDACTED_STATE_DIR]!g;
        if (length($sd) && $sd ne "/var/lib/liva-cup-bridge") {
          s!\Q$sd\E(?:/[^\s"\x27<>`,;)}\]]*)?![REDACTED_STATE_DIR]!g;
        }
        s/\b(?:session\.token|cup_trust\.enc|paired_server\.json|cup_identity\.json|wpa_supplicant\.conf|id_ed25519|id_rsa)\b/[REDACTED_SECRET_FILE]/gi;
        s/(?<![0-9A-Fa-f])[0-9A-Fa-f]{32,}(?![0-9A-Fa-f])/[REDACTED_TOKEN]/g;
        s/(?<![A-Za-z0-9+\/=_-])(?!(?:\/(?:usr|etc|opt|lib|bin|sbin|sys|dev|proc|run|boot|mnt|media)\/))[A-Za-z0-9+\/_-]{32,}={0,2}(?![A-Za-z0-9+\/=_-])/[REDACTED_TOKEN]/g;
        s/(?<![A-Za-z0-9+_-])([A-Za-z0-9+_-]{32,}={0,2})(?![A-Za-z0-9+_-])/$1 =~ m{\A[a-z]+(?:-[a-z]+)+\z} ? $1 : "[REDACTED_TOKEN]"/ge;
      ' "$f"
      chmod 0600 "$f"
    done
  else
    die "Thiếu cả python3 và perl nên không thể chạy bước che bí mật (dừng an toàn, không tạo gói log)."
  fi
}

redact_bundle_dir "$BUNDLE_DIR" "$STATE_DIR"

# 9. Đóng gói tar.gz an toàn với quyền 0600 (từ chối OUT_FILE là symlink, tạo tạm qua mktemp O_EXCL).
if [[ -L "$OUT_FILE" ]]; then
  die "Từ chối ghi ra đường dẫn symlink: ${OUT_FILE}"
fi
OUT_PARENT="$(dirname "$OUT_FILE")"
mkdir -p "$OUT_PARENT"
TMP_OUT="$(mktemp "${OUT_PARENT}/.liva-cup-logs.XXXXXX")"
tar -czf "$TMP_OUT" -C "$STAGE_ROOT" "$BUNDLE_NAME"
chmod 0600 "$TMP_OUT"
mv -f -- "$TMP_OUT" "$OUT_FILE"
TMP_OUT=""

echo "[OK] Đã tạo gói log chẩn đoán (đã che bí mật, quyền 0600): ${OUT_FILE}"
