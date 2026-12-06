#!/usr/bin/env bash
set -euo pipefail

# Cập nhật LIVA Cup Bridge (binary + gói web) lên Raspberry Pi 5 qua SSH/SCP có kiểm SHA-256
# và tự động quay lui (.prev) khi dịch vụ hoặc `liva-cup-bridge --health` không đạt.
# Chạy được trên macOS, Linux và Windows (Git Bash). Không lưu mật khẩu hay khoá SSH.

HOST=""
SSH_USER="liva-admin"
SSH_PORT="22"
SSH_IDENTITY=""
declare -a SSH_EXTRA_OPTS=()

BIN_LOCAL=""
WEB_LOCAL=""
ROLLBACK_ONLY=0
HEALTH_TIMEOUT=30

BIN_DEST="/usr/local/bin/liva-cup-bridge"
WEB_DEST="/opt/liva-cup/web"
STATE_DIR="/var/lib/liva-cup-bridge"
SERVICE_NAME="liva-cup-bridge.service"
SERVICE_USER="liva"

usage() {
  cat <<'EOF'
Sử dụng:
  Cập nhật từ máy tính lên Raspberry Pi 5:
    ./deploy/cup/update.sh --host <pi> [--user liva-admin] [--port 22] \
      [--identity <khoá_ssh>] [--ssh-opt <tuỳ_chọn>] \
      --bin <đường_dẫn_liva-cup-bridge> [--web-dir <liva-ui/dist>] \
      [--health-timeout 30]

  Quay lui thủ công về bản .prev trên Pi:
    ./deploy/cup/update.sh --host <pi> [--user liva-admin] [--port 22] \
      [--identity <khoá_ssh>] [--ssh-opt <tuỳ_chọn>] \
      --rollback [--health-timeout 30]

Tuỳ chọn chính:
  --host <host>             Địa chỉ IP hoặc tên miền của Pi (bắt buộc).
  --user <user>             Tài khoản SSH trên Pi (mặc định: liva-admin).
  --port <port>             Cổng SSH (mặc định: 22).
  --identity <file>         Tệp private key SSH tuỳ chọn (nếu không dùng SSH agent).
  --ssh-opt <K=V>           Thêm tuỳ chọn `-o K=V` cho ssh/scp (có thể lặp lại).
  --bin <file>              Binary `liva-cup-bridge` (arm64) cần cập nhật.
  --web-dir <dir>           Thư mục gói web (`liva-ui/dist`, phải chứa `cup.html`).
  --rollback                Quay lui thủ công về bản `.prev` đã lưu trên Pi.
  --health-timeout <giây>   Thời gian chờ `--health` tối đa (mặc định: 30 giây).
  --state-dir <dir>         Thư mục trạng thái trên Pi (mặc định: /var/lib/liva-cup-bridge).
  --bin-dest <path>         Đường dẫn binary đích trên Pi (mặc định: /usr/local/bin/liva-cup-bridge).
  --web-dest <dir>          Thư mục web đích trên Pi (mặc định: /opt/liva-cup/web).
  --service <name>          Tên unit systemd (mặc định: liva-cup-bridge.service).
  -h, --help                Hiện hướng dẫn này.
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

calc_sha256() {
  local file="$1"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$file" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$file" | awk '{print $1}'
  elif command -v openssl >/dev/null 2>&1; then
    openssl dgst -sha256 "$file" | awk '{print $NF}'
  else
    die "Không tìm thấy sha256sum, shasum hoặc openssl trên máy chạy script."
  fi
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --host)
      require_value "$1" "${2:-}"
      HOST="$2"
      shift 2
      ;;
    --user)
      require_value "$1" "${2:-}"
      SSH_USER="$2"
      shift 2
      ;;
    --port)
      require_value "$1" "${2:-}"
      SSH_PORT="$2"
      shift 2
      ;;
    --identity|-i)
      require_value "$1" "${2:-}"
      SSH_IDENTITY="$2"
      shift 2
      ;;
    --ssh-opt)
      require_value "$1" "${2:-}"
      SSH_EXTRA_OPTS+=("-o" "$2")
      shift 2
      ;;
    --bin)
      require_value "$1" "${2:-}"
      BIN_LOCAL="$2"
      shift 2
      ;;
    --web-dir)
      require_value "$1" "${2:-}"
      WEB_LOCAL="$2"
      shift 2
      ;;
    --rollback)
      ROLLBACK_ONLY=1
      shift
      ;;
    --health-timeout)
      require_value "$1" "${2:-}"
      HEALTH_TIMEOUT="$2"
      shift 2
      ;;
    --state-dir)
      require_value "$1" "${2:-}"
      STATE_DIR="$2"
      shift 2
      ;;
    --bin-dest)
      require_value "$1" "${2:-}"
      BIN_DEST="$2"
      shift 2
      ;;
    --web-dest)
      require_value "$1" "${2:-}"
      WEB_DEST="$2"
      shift 2
      ;;
    --service)
      require_value "$1" "${2:-}"
      SERVICE_NAME="$2"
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

# Kiểm tra tham số đầu vào (chống option/command injection qua biên ssh/scp và đường dẫn sai).
if [[ -z "$HOST" ]]; then
  die "Bắt buộc truyền --host <pi>."
fi
if [[ "$HOST" == -* ]] || { [[ ! "$HOST" =~ ^[A-Za-z0-9._-]+$ ]] && [[ ! "$HOST" =~ ^\[[0-9A-Fa-f:]+\]$ ]]; }; then
  die "Giá trị --host không hợp lệ (chỉ chấp nhận hostname, IPv4 hoặc [IPv6]): $HOST"
fi
if [[ "$SSH_USER" == -* || ! "$SSH_USER" =~ ^[A-Za-z0-9._-]+$ ]]; then
  die "Giá trị --user không hợp lệ: $SSH_USER"
fi
if [[ ! "$SSH_PORT" =~ ^[0-9]+$ ]] || (( SSH_PORT < 1 || SSH_PORT > 65535 )); then
  die "Giá trị --port không hợp lệ: $SSH_PORT"
fi
if [[ ! "$HEALTH_TIMEOUT" =~ ^[0-9]+$ ]] || (( HEALTH_TIMEOUT < 1 || HEALTH_TIMEOUT > 600 )); then
  die "Giá trị --health-timeout phải là số nguyên từ 1 đến 600 giây: $HEALTH_TIMEOUT"
fi
if [[ "$SERVICE_NAME" == -* || ! "$SERVICE_NAME" =~ ^[A-Za-z0-9_.@-]+$ ]]; then
  die "Tên dịch vụ không hợp lệ (không được bắt đầu bằng '-'): $SERVICE_NAME"
fi

validate_remote_path() {
  local flag="$1"
  local val="$2"
  if [[ "$val" != /* || "$val" == "/" || "$val" == */ || "$val" == *//* ]]; then
    die "Đường dẫn trên Pi ($flag) phải là đường dẫn tuyệt đối hợp lệ (không phải '/' và không kết thúc bằng '/'): $val"
  fi
  if [[ ! "$val" =~ ^/[A-Za-z0-9._/-]+$ ]] || [[ "$val" =~ (^|/)\.\.(/|$) ]]; then
    die "Đường dẫn trên Pi ($flag) chứa ký tự cấm hoặc thành phần '..': $val"
  fi
}

validate_remote_path "--bin-dest" "$BIN_DEST"
validate_remote_path "--web-dest" "$WEB_DEST"
validate_remote_path "--state-dir" "$STATE_DIR"

ssh_quote() {
  printf '%q' "$1"
}
if [[ -n "$SSH_IDENTITY" && ! -r "$SSH_IDENTITY" ]]; then
  die "Không đọc được tệp khoá SSH: $SSH_IDENTITY"
fi

if [[ "$ROLLBACK_ONLY" -eq 1 ]]; then
  if [[ -n "$BIN_LOCAL" || -n "$WEB_LOCAL" ]]; then
    die "Không kết hợp --rollback với --bin hoặc --web-dir."
  fi
else
  if [[ -z "$BIN_LOCAL" && -z "$WEB_LOCAL" ]]; then
    die "Cần truyền ít nhất --bin <path> hoặc --web-dir <dist> (hoặc dùng --rollback)."
  fi
  if [[ -n "$BIN_LOCAL" && ! -f "$BIN_LOCAL" ]]; then
    die "Không thấy tệp binary nguồn: $BIN_LOCAL"
  fi
  if [[ -n "$WEB_LOCAL" ]]; then
    if [[ ! -d "$WEB_LOCAL" ]]; then
      die "Không thấy thư mục web nguồn: $WEB_LOCAL"
    fi
    if [[ ! -f "$WEB_LOCAL/cup.html" ]]; then
      die "Thư mục --web-dir phải chứa tệp cup.html: $WEB_LOCAL"
    fi
  fi
fi

for cmd in ssh scp tar; do
  command -v "$cmd" >/dev/null 2>&1 || die "Thiếu công cụ bắt buộc trên máy chạy script: $cmd"
done

TARGET="${SSH_USER}@${HOST}"

declare -a SSH_ARGS=(-p "$SSH_PORT" -o BatchMode=yes -o ConnectTimeout=15)
declare -a SCP_ARGS=(-P "$SSH_PORT" -o BatchMode=yes -o ConnectTimeout=15)
if [[ -n "$SSH_IDENTITY" ]]; then
  SSH_ARGS+=(-i "$SSH_IDENTITY")
  SCP_ARGS+=(-i "$SSH_IDENTITY")
fi
if [[ ${#SSH_EXTRA_OPTS[@]} -gt 0 ]]; then
  SSH_ARGS+=("${SSH_EXTRA_OPTS[@]}")
  SCP_ARGS+=("${SSH_EXTRA_OPTS[@]}")
fi

if [[ "$ROLLBACK_ONLY" -eq 1 ]]; then
  echo "[info] Thực hiện quay lui thủ công (.prev) trên ${TARGET}..."
  ssh "${SSH_ARGS[@]}" -- "$TARGET" bash -s -- \
    "$(ssh_quote "$BIN_DEST")" "$(ssh_quote "$WEB_DEST")" "$(ssh_quote "$STATE_DIR")" \
    "$(ssh_quote "$SERVICE_NAME")" "$(ssh_quote "$SERVICE_USER")" "$(ssh_quote "$HEALTH_TIMEOUT")" <<'REMOTE_ROLLBACK_EOF'
set -euo pipefail

BIN_DEST="$1"
WEB_DEST="$2"
STATE_DIR="$3"
SERVICE_NAME="$4"
SERVICE_USER="$5"
HEALTH_TIMEOUT="$6"

if [[ "$(id -u)" -eq 0 ]]; then
  SUDO=()
else
  if ! sudo -n true 2>/dev/null; then
    echo "[error] Tài khoản SSH không có quyền sudo không mật khẩu (NOPASSWD). Hãy cấp sudo NOPASSWD hoặc dùng tài khoản có quyền quản trị." >&2
    exit 1
  fi
  SUDO=(sudo -n)
fi

run_root() {
  if [[ ${#SUDO[@]} -gt 0 ]]; then
    "${SUDO[@]}" "$@"
  else
    "$@"
  fi
}

run_health_once() {
  if [[ -d /run/systemd/system ]] && command -v systemctl >/dev/null 2>&1; then
    if ! run_root systemctl is-active --quiet -- "$SERVICE_NAME"; then
      return 1
    fi
  fi
  # SEC-A2-10: fail-closed, tuyệt đối không fallback chạy --health bằng quyền root.
  if ! id -u "$SERVICE_USER" >/dev/null 2>&1; then
    echo "[error] Không tồn tại user dịch vụ '${SERVICE_USER}' trên Pi; từ chối chạy --health bằng root (fail-closed)." >&2
    return 1
  fi
  if command -v runuser >/dev/null 2>&1; then
    run_root runuser -u "$SERVICE_USER" -- "$BIN_DEST" --health --state-dir "$STATE_DIR"
  elif command -v sudo >/dev/null 2>&1; then
    run_root sudo -n -u "$SERVICE_USER" -- "$BIN_DEST" --health --state-dir "$STATE_DIR"
  else
    echo "[error] Thiếu runuser/sudo để hạ quyền sang '${SERVICE_USER}'; từ chối chạy --health bằng root (fail-closed)." >&2
    return 1
  fi
}

if ! id -u "$SERVICE_USER" >/dev/null 2>&1; then
  echo "[error] Không tồn tại user dịch vụ '${SERVICE_USER}' trên Pi; dừng quay lui an toàn (không chạy --health bằng root)." >&2
  exit 1
fi

wait_healthy() {
  local timeout="$1"
  local deadline=$((SECONDS + timeout))
  local out=""
  while (( SECONDS < deadline )); do
    if out="$(run_health_once 2>&1)" && [[ -n "$out" ]]; then
      sleep 1
      if out="$(run_health_once 2>&1)" && [[ -n "$out" ]]; then
        printf '%s\n' "$out"
        return 0
      fi
    fi
    sleep 1
  done
  echo "[error] Quá thời gian ${timeout}s mà dịch vụ hoặc --health chưa đạt." >&2
  if [[ -n "$out" ]]; then
    echo "[error] Đầu ra kiểm tra cuối:" >&2
    printf '%s\n' "$out" >&2
  fi
  return 1
}

BIN_PREV="${BIN_DEST}.prev"
WEB_PREV="${WEB_DEST}.prev"
HAS_BIN_PREV=0
HAS_WEB_PREV=0

run_root test -f "$BIN_PREV" && HAS_BIN_PREV=1
run_root test -d "$WEB_PREV" && HAS_WEB_PREV=1

if [[ "$HAS_BIN_PREV" -eq 0 && "$HAS_WEB_PREV" -eq 0 ]]; then
  echo "[error] Không tìm thấy bản sao lưu ${BIN_PREV} hoặc ${WEB_PREV} để quay lui." >&2
  exit 1
fi

if [[ "$HAS_BIN_PREV" -eq 1 ]]; then
  echo "[info] Khôi phục binary: ${BIN_PREV} -> ${BIN_DEST}"
  run_root cp -a "$BIN_PREV" "${BIN_DEST}.rollback.tmp"
  run_root chmod 0755 "${BIN_DEST}.rollback.tmp"
  run_root chown root:root "${BIN_DEST}.rollback.tmp"
  run_root mv -f "${BIN_DEST}.rollback.tmp" "$BIN_DEST"
fi

if [[ "$HAS_WEB_PREV" -eq 1 ]]; then
  echo "[info] Khôi phục gói web: ${WEB_PREV} -> ${WEB_DEST}"
  WEB_OLD_TMP="${WEB_DEST}.rollback-old.$$"
  run_root rm -rf "$WEB_OLD_TMP"
  if run_root test -d "$WEB_DEST"; then
    run_root mv "$WEB_DEST" "$WEB_OLD_TMP"
  fi
  run_root cp -a "$WEB_PREV" "$WEB_DEST"
  run_root chown -R root:root "$WEB_DEST"
  run_root rm -rf "$WEB_OLD_TMP"
fi

if [[ -d /run/systemd/system ]] && command -v systemctl >/dev/null 2>&1; then
  echo "[info] Khởi động lại ${SERVICE_NAME}..."
  run_root systemctl restart -- "$SERVICE_NAME"
fi

echo "[info] Kiểm tra --health sau quay lui (tối đa ${HEALTH_TIMEOUT}s)..."
if wait_healthy "$HEALTH_TIMEOUT"; then
  echo "[OK] Quay lui thủ công thành công; dịch vụ đang chạy ổn định."
  exit 0
else
  echo "[error] Dịch vụ không đạt --health sau khi quay lui thủ công." >&2
  exit 1
fi
REMOTE_ROLLBACK_EOF
  exit $?
fi

# Chế độ cập nhật: chuẩn bị gói cục bộ + tính SHA-256 trước khi chuyển sang Pi.
LOCAL_STAGE="$(mktemp -d "${TMPDIR:-/tmp}/liva-cup-update.XXXXXX")"
REMOTE_STAGE=""

cleanup() {
  rm -rf "$LOCAL_STAGE"
  if [[ -n "$REMOTE_STAGE" && "$REMOTE_STAGE" =~ ^/tmp/liva-cup-update\.[A-Za-z0-9]{6,}$ ]]; then
    ssh "${SSH_ARGS[@]}" -- "$TARGET" bash -s -- "$(ssh_quote "$REMOTE_STAGE")" <<'REMOTE_CLEAN_EOF' >/dev/null 2>&1 || true
rm -rf -- "$1"
REMOTE_CLEAN_EOF
  fi
}
trap cleanup EXIT

MANIFEST="${LOCAL_STAGE}/SHA256SUMS"
: > "$MANIFEST"
declare -a FILES_TO_COPY=()
HAS_BIN=0
HAS_WEB=0

if [[ -n "$BIN_LOCAL" ]]; then
  HAS_BIN=1
  cp "$BIN_LOCAL" "${LOCAL_STAGE}/liva-cup-bridge"
  BIN_SHA="$(calc_sha256 "${LOCAL_STAGE}/liva-cup-bridge")"
  printf '%s  %s\n' "$BIN_SHA" "liva-cup-bridge" >> "$MANIFEST"
  FILES_TO_COPY+=("${LOCAL_STAGE}/liva-cup-bridge")
  echo "[info] SHA-256 binary : ${BIN_SHA}"
fi

if [[ -n "$WEB_LOCAL" ]]; then
  HAS_WEB=1
  COPYFILE_DISABLE=1 tar -czf "${LOCAL_STAGE}/web.tar.gz" -C "$WEB_LOCAL" .
  WEB_SHA="$(calc_sha256 "${LOCAL_STAGE}/web.tar.gz")"
  printf '%s  %s\n' "$WEB_SHA" "web.tar.gz" >> "$MANIFEST"
  FILES_TO_COPY+=("${LOCAL_STAGE}/web.tar.gz")
  echo "[info] SHA-256 web    : ${WEB_SHA}"
fi

FILES_TO_COPY+=("$MANIFEST")

echo "[1/5] Tạo thư mục tạm trên ${TARGET}..."
REMOTE_STAGE="$(ssh "${SSH_ARGS[@]}" -- "$TARGET" 'mktemp -d /tmp/liva-cup-update.XXXXXX')"
if [[ ! "$REMOTE_STAGE" =~ ^/tmp/liva-cup-update\.[A-Za-z0-9]{6,}$ ]]; then
  REMOTE_STAGE=""
  die "Không tạo được thư mục tạm hợp lệ trên Pi."
fi

echo "[2/5] Chép gói cập nhật lên ${TARGET}:${REMOTE_STAGE} qua scp..."
scp "${SCP_ARGS[@]}" -- "${FILES_TO_COPY[@]}" "${TARGET}:${REMOTE_STAGE}/"

echo "[3/5..5/5] Kiểm SHA-256, sao lưu .prev, thay bản mới và kiểm --health (${HEALTH_TIMEOUT}s)..."
ssh "${SSH_ARGS[@]}" -- "$TARGET" bash -s -- \
  "$(ssh_quote "$REMOTE_STAGE")" "$(ssh_quote "$HAS_BIN")" "$(ssh_quote "$HAS_WEB")" \
  "$(ssh_quote "$BIN_DEST")" "$(ssh_quote "$WEB_DEST")" "$(ssh_quote "$STATE_DIR")" \
  "$(ssh_quote "$SERVICE_NAME")" "$(ssh_quote "$SERVICE_USER")" "$(ssh_quote "$HEALTH_TIMEOUT")" <<'REMOTE_UPDATE_EOF'
set -euo pipefail

REMOTE_STAGE="$1"
HAS_BIN="$2"
HAS_WEB="$3"
BIN_DEST="$4"
WEB_DEST="$5"
STATE_DIR="$6"
SERVICE_NAME="$7"
SERVICE_USER="$8"
HEALTH_TIMEOUT="$9"

if [[ "$(id -u)" -eq 0 ]]; then
  SUDO=()
else
  if ! sudo -n true 2>/dev/null; then
    echo "[error] Tài khoản SSH không có quyền sudo không mật khẩu (NOPASSWD). Hãy cấp sudo NOPASSWD hoặc dùng tài khoản có quyền quản trị." >&2
    exit 1
  fi
  SUDO=(sudo -n)
fi

run_root() {
  if [[ ${#SUDO[@]} -gt 0 ]]; then
    "${SUDO[@]}" "$@"
  else
    "$@"
  fi
}

run_health_once() {
  if [[ -d /run/systemd/system ]] && command -v systemctl >/dev/null 2>&1; then
    if ! run_root systemctl is-active --quiet -- "$SERVICE_NAME"; then
      return 1
    fi
  fi
  # SEC-A2-10: fail-closed, tuyệt đối không fallback chạy --health bằng quyền root.
  if ! id -u "$SERVICE_USER" >/dev/null 2>&1; then
    echo "[error] Không tồn tại user dịch vụ '${SERVICE_USER}' trên Pi; từ chối chạy --health bằng root (fail-closed)." >&2
    return 1
  fi
  if command -v runuser >/dev/null 2>&1; then
    run_root runuser -u "$SERVICE_USER" -- "$BIN_DEST" --health --state-dir "$STATE_DIR"
  elif command -v sudo >/dev/null 2>&1; then
    run_root sudo -n -u "$SERVICE_USER" -- "$BIN_DEST" --health --state-dir "$STATE_DIR"
  else
    echo "[error] Thiếu runuser/sudo để hạ quyền sang '${SERVICE_USER}'; từ chối chạy --health bằng root (fail-closed)." >&2
    return 1
  fi
}

if ! id -u "$SERVICE_USER" >/dev/null 2>&1; then
  echo "[error] Không tồn tại user dịch vụ '${SERVICE_USER}' trên Pi; dừng cập nhật an toàn (không chạy --health bằng root; chạy deploy/cup/install.sh để tạo user trước)." >&2
  exit 1
fi

wait_healthy() {
  local timeout="$1"
  local deadline=$((SECONDS + timeout))
  local out=""
  while (( SECONDS < deadline )); do
    if out="$(run_health_once 2>&1)" && [[ -n "$out" ]]; then
      sleep 1
      if out="$(run_health_once 2>&1)" && [[ -n "$out" ]]; then
        printf '%s\n' "$out"
        return 0
      fi
    fi
    sleep 1
  done
  echo "[error] Quá thời gian ${timeout}s mà dịch vụ hoặc --health chưa đạt." >&2
  if [[ -n "$out" ]]; then
    echo "[error] Đầu ra kiểm tra cuối:" >&2
    printf '%s\n' "$out" >&2
  fi
  return 1
}

# Bước 2 (phía Pi): kiểm toàn vẹn SHA-256 trước khi động vào hệ thống.
echo "[3/5] Xác minh SHA-256 trên Pi..."
(cd "$REMOTE_STAGE" && sha256sum -c SHA256SUMS)

# Giải nén trước web bundle vào vùng tạm và kiểm cup.html trước khi chạm vào WEB_DEST.
WEB_STAGE_DIR="${REMOTE_STAGE}/web-extracted"
if [[ "$HAS_WEB" -eq 1 ]]; then
  mkdir -p "$WEB_STAGE_DIR"
  tar -xzf "${REMOTE_STAGE}/web.tar.gz" -C "$WEB_STAGE_DIR"
  if [[ ! -f "${WEB_STAGE_DIR}/cup.html" ]]; then
    echo "[error] Gói web sau khi giải nén không có cup.html." >&2
    exit 1
  fi
fi

BIN_PREV="${BIN_DEST}.prev"
WEB_PREV="${WEB_DEST}.prev"
BIN_HAD_OLD=0
WEB_HAD_OLD=0
BIN_SWAPPED=0
WEB_SWAPPED=0

rollback_auto() {
  echo "[warn] Bản mới không đạt kiểm tra sức khoẻ — bắt đầu tự động quay lui về .prev..." >&2
  if [[ "$BIN_SWAPPED" -eq 1 ]]; then
    if [[ "$BIN_HAD_OLD" -eq 1 ]] && run_root test -f "$BIN_PREV"; then
      run_root cp -a "$BIN_PREV" "${BIN_DEST}.rb.tmp"
      run_root chmod 0755 "${BIN_DEST}.rb.tmp"
      run_root chown root:root "${BIN_DEST}.rb.tmp"
      run_root mv -f "${BIN_DEST}.rb.tmp" "$BIN_DEST"
    else
      run_root rm -f "$BIN_DEST"
    fi
  fi

  if [[ "$WEB_SWAPPED" -eq 1 ]]; then
    local web_bad_tmp="${WEB_DEST}.bad.$$"
    run_root rm -rf "$web_bad_tmp"
    if run_root test -d "$WEB_DEST"; then
      run_root mv "$WEB_DEST" "$web_bad_tmp"
    fi
    if [[ "$WEB_HAD_OLD" -eq 1 ]] && run_root test -d "$WEB_PREV"; then
      run_root cp -a "$WEB_PREV" "$WEB_DEST"
      run_root chown -R root:root "$WEB_DEST"
    fi
    run_root rm -rf "$web_bad_tmp"
  fi

  if [[ -d /run/systemd/system ]] && command -v systemctl >/dev/null 2>&1; then
    run_root systemctl restart -- "$SERVICE_NAME" || true
  fi

  echo "[warn] Kiểm tra lại --health của bản cũ sau quay lui..." >&2
  if wait_healthy "$HEALTH_TIMEOUT" >&2; then
    echo "[warn] Đã tự động quay lui thành công: dịch vụ đang chạy lại bản cũ ổn định." >&2
  else
    echo "[error] CẢNH BÁO: Đã khôi phục tệp .prev nhưng --health của bản cũ vẫn lỗi!" >&2
  fi
}

swap_payload() {
  if [[ "$HAS_BIN" -eq 1 ]]; then
    run_root install -d -m 0755 "$(dirname "$BIN_DEST")"
    if run_root test -f "$BIN_DEST"; then
      BIN_HAD_OLD=1
      run_root cp -a "$BIN_DEST" "${BIN_PREV}.tmp"
      run_root mv -f "${BIN_PREV}.tmp" "$BIN_PREV"
    fi
    run_root install -m 0755 -o root -g root "${REMOTE_STAGE}/liva-cup-bridge" "${BIN_DEST}.new"
    run_root mv -f "${BIN_DEST}.new" "$BIN_DEST"
    BIN_SWAPPED=1
  fi

  if [[ "$HAS_WEB" -eq 1 ]]; then
    run_root install -d -m 0755 "$(dirname "$WEB_DEST")"
    WEB_NEW_DIR="${WEB_DEST}.new.$$"
    run_root rm -rf "$WEB_NEW_DIR"
    run_root mkdir -p "$WEB_NEW_DIR"
    run_root cp -a "${WEB_STAGE_DIR}/." "$WEB_NEW_DIR/"
    run_root chown -R root:root "$WEB_NEW_DIR"
    run_root find "$WEB_NEW_DIR" -type d -exec chmod 0755 {} +
    run_root find "$WEB_NEW_DIR" -type f -exec chmod 0644 {} +

    if run_root test -d "$WEB_DEST"; then
      WEB_HAD_OLD=1
      run_root rm -rf "$WEB_PREV"
      run_root mv "$WEB_DEST" "$WEB_PREV"
    fi
    run_root mv "$WEB_NEW_DIR" "$WEB_DEST"
    WEB_SWAPPED=1
  fi
}

echo "[4/5] Sao lưu bản cũ (.prev) và thay bản mới..."
if ! swap_payload; then
  echo "[error] Lỗi giữa bước thay thế gói cập nhật — kích hoạt tự động quay lui." >&2
  rollback_auto
  exit 1
fi

if [[ -d /run/systemd/system ]] && command -v systemctl >/dev/null 2>&1; then
  echo "[5/5] Khởi động lại ${SERVICE_NAME} và chờ --health (${HEALTH_TIMEOUT}s)..."
  run_root systemctl restart -- "$SERVICE_NAME" || true
else
  echo "[5/5] Không có systemd PID 1; kiểm tra trực tiếp --health (${HEALTH_TIMEOUT}s)..."
fi

if wait_healthy "$HEALTH_TIMEOUT"; then
  echo "[OK] Cập nhật LIVA Cup Bridge thành công (đã giữ bản cũ tại .prev để --rollback khi cần)."
  exit 0
else
  rollback_auto
  exit 1
fi
REMOTE_UPDATE_EOF
