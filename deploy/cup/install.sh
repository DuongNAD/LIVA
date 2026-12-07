#!/usr/bin/env bash
set -euo pipefail

# Trình cài đặt idempotent cho LIVA Cup Bridge trên Raspberry Pi OS Trixie (đường chính) và Bookworm (arm64).
# Chạy với quyền root (sudo ./install.sh --bin ... [--web-dir ...]).

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

BIN_PATH=""
WEB_SRC_DIR=""
ALLOW_PLACEHOLDER_WEB=0
NO_SYSTEMCTL=0

SERVICE_NAME="liva-cup-bridge.service"
SERVICE_DEST="/etc/systemd/system/${SERVICE_NAME}"
AUTOSTART_DEST="/etc/xdg/autostart/liva-cup-kiosk.desktop"
BIN_DEST="/usr/local/bin/liva-cup-bridge"
KIOSK_DEST="/usr/local/bin/liva-cup-kiosk"
AUDIO_CHECK_DEST="/usr/local/bin/liva-cup-check-audio"
SELFTEST_DEST="/usr/local/bin/liva-cup-selftest"
LOG_COLLECT_DEST="/usr/local/bin/liva-cup-collect-logs"
WIREPLUMBER_LUA_DEST="/etc/wireplumber/main.lua.d/51-liva-xvf3800-default.lua"
WIREPLUMBER_CONF_DEST="/etc/wireplumber/wireplumber.conf.d/51-liva-xvf3800-default.conf"
STATE_DIR="/var/lib/liva-cup-bridge"
WEB_DEST="/opt/liva-cup/web"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --bin)
      BIN_PATH="${2:-}"
      shift 2
      ;;
    --web-dir)
      WEB_SRC_DIR="${2:-}"
      shift 2
      ;;
    --allow-placeholder-web)
      ALLOW_PLACEHOLDER_WEB=1
      shift
      ;;
    --no-systemctl)
      NO_SYSTEMCTL=1
      shift
      ;;
    -h|--help)
      cat <<'EOF'
Sử dụng: sudo ./install.sh [--bin <đường_dẫn_liva-cup-bridge>] [--web-dir <liva-ui/dist>] [--allow-placeholder-web] [--no-systemctl]
EOF
      exit 0
      ;;
    *)
      echo "[error] Tham số không hỗ trợ: $1" >&2
      exit 2
      ;;
  esac
done

if [[ "$(id -u)" -ne 0 ]]; then
  echo "[error] Cần chạy với quyền root (sudo)." >&2
  exit 1
fi

if [[ -n "$BIN_PATH" ]]; then
  if [[ ! -f "$BIN_PATH" ]]; then
    echo "[error] Không thấy binary nguồn tại: $BIN_PATH" >&2
    exit 1
  fi
  install -D -m 0755 "$BIN_PATH" "$BIN_DEST"
elif [[ ! -x "$BIN_DEST" ]]; then
  echo "[error] Cần truyền --bin <path> cho lần cài đầu (chưa có $BIN_DEST)." >&2
  exit 1
fi

if ! id -u liva >/dev/null 2>&1; then
  NOLOGIN_BIN="/usr/sbin/nologin"
  if [[ ! -x "$NOLOGIN_BIN" ]]; then
    NOLOGIN_BIN="/sbin/nologin"
  fi
  useradd --system --no-create-home --shell "$NOLOGIN_BIN" --home-dir "$STATE_DIR" liva
fi

# Cho user `liva` vào nhóm `gpio` (idempotent) để đọc nút tắt mic phần mềm /dev/gpiochip* (M34).
if getent group gpio >/dev/null 2>&1; then
  if ! id -nG liva | tr ' ' '\n' | grep -qx gpio; then
    usermod -aG gpio liva
  fi
else
  echo "[info] Chưa thấy nhóm 'gpio' trên hệ thống; bỏ qua usermod -aG gpio liva."
fi

install -d -m 0700 "$STATE_DIR"
chown liva:liva "$STATE_DIR"
chmod 0700 "$STATE_DIR"

install -d -m 0755 "$WEB_DEST"
if [[ -n "$WEB_SRC_DIR" ]]; then
  if [[ ! -d "$WEB_SRC_DIR" || ! -f "$WEB_SRC_DIR/cup.html" ]]; then
    echo "[error] --web-dir phải chứa file cup.html: $WEB_SRC_DIR" >&2
    exit 1
  fi
  rm -rf "${WEB_DEST:?}"/*
  cp -a "$WEB_SRC_DIR"/. "$WEB_DEST"/
  chown -R root:root "$WEB_DEST"
  find "$WEB_DEST" -type d -exec chmod 0755 {} +
  find "$WEB_DEST" -type f -exec chmod 0644 {} +
elif [[ "$ALLOW_PLACEHOLDER_WEB" -eq 1 && ! -f "$WEB_DEST/cup.html" ]]; then
  cat >"$WEB_DEST/cup.html" <<'HTML'
<!doctype html>
<html lang="vi">
<head><meta charset="utf-8"><title>LIVA Cup Placeholder</title></head>
<body><h1>LIVA Cup Bridge Active</h1></body>
</html>
HTML
  chmod 0644 "$WEB_DEST/cup.html"
fi

detect_wireplumber_format() {
  # Ưu tiên đọc phiên bản thật từ `wireplumber --version`:
  #   - 0.5+ (Trixie, wireplumber 0.5.8): SPA-JSON (.conf) tại /etc/wireplumber/wireplumber.conf.d/
  #   - 0.4.x (Bookworm, wireplumber 0.4.13): Lua (.lua) tại /etc/wireplumber/main.lua.d/
  if command -v wireplumber >/dev/null 2>&1; then
    local wp_ver="" major="" minor=""
    wp_ver="$(wireplumber --version 2>&1 | sed -nE 's/.*libwireplumber[[:space:]]+([0-9]+)\.([0-9]+).*/\1.\2/p' | head -n 1)"
    if [[ -z "$wp_ver" ]]; then
      wp_ver="$(wireplumber --version 2>&1 | sed -nE 's/.*([0-9]+)\.([0-9]+)\.[0-9]+.*/\1.\2/p' | head -n 1)"
    fi
    if [[ "$wp_ver" =~ ^([0-9]+)\.([0-9]+)$ ]]; then
      major="${BASH_REMATCH[1]}"
      minor="${BASH_REMATCH[2]}"
      if (( major > 0 || (major == 0 && minor >= 5) )); then
        printf 'conf\n'
        return 0
      fi
      printf 'lua\n'
      return 0
    fi
  fi

  # Dự phòng khi chưa cài gói wireplumber (ví dụ container tối giản): đọc /etc/os-release.
  local codename=""
  if [[ -r /etc/os-release ]]; then
    codename="$(sed -nE 's/^VERSION_CODENAME="?([^"]+)"?$/\1/p' /etc/os-release | head -n 1)"
  fi
  case "$codename" in
    bookworm|bullseye)
      printf 'lua\n'
      ;;
    *)
      printf 'conf\n'
      ;;
  esac
}

install -D -m 0755 "$SCRIPT_DIR/kiosk-autostart.sh" "$KIOSK_DEST"
install -D -m 0755 "$SCRIPT_DIR/check-pi-audio.sh" "$AUDIO_CHECK_DEST"
install -D -m 0755 "$SCRIPT_DIR/selftest.sh" "$SELFTEST_DEST"
install -D -m 0755 "$SCRIPT_DIR/collect-logs.sh" "$LOG_COLLECT_DEST"
WP_FORMAT="$(detect_wireplumber_format)"
if [[ "$WP_FORMAT" == "conf" ]]; then
  install -D -m 0644 "$SCRIPT_DIR/51-liva-xvf3800-default.conf" "$WIREPLUMBER_CONF_DEST"
  rm -f "$WIREPLUMBER_LUA_DEST"
  echo "[info] Đã cài quy tắc WirePlumber 0.5+ (SPA-JSON): $WIREPLUMBER_CONF_DEST"
else
  install -D -m 0644 "$SCRIPT_DIR/51-liva-xvf3800-default.lua" "$WIREPLUMBER_LUA_DEST"
  rm -f "$WIREPLUMBER_CONF_DEST"
  echo "[info] Đã cài quy tắc WirePlumber 0.4 (Lua): $WIREPLUMBER_LUA_DEST"
fi
install -D -m 0644 "$SCRIPT_DIR/liva-cup-bridge.service" "$SERVICE_DEST"
install -D -m 0644 "$SCRIPT_DIR/liva-cup-kiosk.desktop" "$AUTOSTART_DEST"

if [[ "$NO_SYSTEMCTL" -eq 0 && -d /run/systemd/system ]] && command -v systemctl >/dev/null 2>&1; then
  systemctl daemon-reload
  systemctl enable --now "$SERVICE_NAME"
else
  echo "[info] Bỏ qua systemctl enable/start (container không chạy systemd PID 1 hoặc --no-systemctl)."
fi

echo "[OK] Đã cài đặt LIVA Cup Bridge (idempotent)."
