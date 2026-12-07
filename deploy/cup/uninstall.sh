#!/usr/bin/env bash
set -euo pipefail

# Trình gỡ cài đặt idempotent cho LIVA Cup Bridge trên Raspberry Pi.
# Mặc định GIỮ NGUYÊN /var/lib/liva-cup-bridge (chứng chỉ/pairing); truyền --purge-state để xoá sạch.

PURGE_STATE=0
NO_SYSTEMCTL=0

SERVICE_NAME="liva-cup-bridge.service"
SERVICE_DEST="/etc/systemd/system/${SERVICE_NAME}"
AUTOSTART_DEST="/etc/xdg/autostart/liva-cup-kiosk.desktop"
BIN_DEST="/usr/local/bin/liva-cup-bridge"
KIOSK_DEST="/usr/local/bin/liva-cup-kiosk"
AUDIO_CHECK_DEST="/usr/local/bin/liva-cup-check-audio"
WIREPLUMBER_LUA_DEST="/etc/wireplumber/main.lua.d/51-liva-xvf3800-default.lua"
WIREPLUMBER_CONF_DEST="/etc/wireplumber/wireplumber.conf.d/51-liva-xvf3800-default.conf"
STATE_DIR="/var/lib/liva-cup-bridge"
WEB_ROOT="/opt/liva-cup"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --purge-state)
      PURGE_STATE=1
      shift
      ;;
    --no-systemctl)
      NO_SYSTEMCTL=1
      shift
      ;;
    -h|--help)
      echo "Sử dụng: sudo ./uninstall.sh [--purge-state] [--no-systemctl]"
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

if [[ "$NO_SYSTEMCTL" -eq 0 && -d /run/systemd/system ]] && command -v systemctl >/dev/null 2>&1; then
  systemctl disable --now "$SERVICE_NAME" 2>/dev/null || true
  systemctl daemon-reload || true
fi

rm -f "$SERVICE_DEST" "$AUTOSTART_DEST" "$BIN_DEST" "$KIOSK_DEST" "$AUDIO_CHECK_DEST" "$WIREPLUMBER_LUA_DEST" "$WIREPLUMBER_CONF_DEST"
rm -rf "$WEB_ROOT"

if [[ "$PURGE_STATE" -eq 1 ]]; then
  rm -rf "$STATE_DIR"
  echo "[OK] Đã gỡ toàn bộ LIVA Cup Bridge và xoá trạng thái tại $STATE_DIR."
else
  echo "[OK] Đã gỡ LIVA Cup Bridge (giữ nguyên dữ liệu ghép đôi tại $STATE_DIR)."
fi
