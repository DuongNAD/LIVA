#!/usr/bin/env bash
set -euo pipefail

# Kiểm tra nguồn duy nhất & bộ chỉ thị hardening systemd cho liva-cup-bridge (M43 SEC-CUP-02).
# Dùng:
#   ./deploy/cup/verify-systemd-unit.sh [repo_root]

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${1:-$SCRIPT_DIR/../..}" && pwd)"
CANONICAL_UNIT="$REPO_ROOT/deploy/cup/liva-cup-bridge.service"
STALE_DUPLICATE="$REPO_ROOT/crates/liva-cup-bridge/deploy/liva-cup-bridge.service"

if [[ ! -f "$CANONICAL_UNIT" ]]; then
  echo "[FAIL] Thiếu unit systemd chuẩn: $CANONICAL_UNIT" >&2
  exit 1
fi

if [[ -e "$STALE_DUPLICATE" ]]; then
  echo "[FAIL] Còn tồn tại bản sao unit systemd trùng lặp cũ: $STALE_DUPLICATE (SEC-CUP-02)" >&2
  exit 1
fi

FOUND_UNITS=()
while IFS= read -r unit_path; do
  [[ -n "$unit_path" ]] && FOUND_UNITS+=("$unit_path")
done < <(find "$REPO_ROOT" \
  -path "$REPO_ROOT/.git" -prune -o \
  -path "$REPO_ROOT/node_modules" -prune -o \
  -path "$REPO_ROOT/target" -prune -o \
  -type f -name 'liva-cup-bridge.service' -print | sort)

if [[ "${#FOUND_UNITS[@]}" -ne 1 || "${FOUND_UNITS[0]}" != "$CANONICAL_UNIT" ]]; then
  echo "[FAIL] Phải chỉ tồn tại đúng 1 tệp liva-cup-bridge.service tại $CANONICAL_UNIT; tìm thấy: ${FOUND_UNITS[*]}" >&2
  exit 1
fi

REQUIRED_DIRECTIVES=(
  "UMask=0077"
  "StateDirectoryMode=0700"
  "NoNewPrivileges=true"
  "CapabilityBoundingSet="
  "AmbientCapabilities="
  "PrivateTmp=true"
  "ProtectSystem=strict"
  "ProtectHome=true"
  "ProtectKernelTunables=true"
  "ProtectKernelModules=true"
  "ProtectControlGroups=true"
  "RestrictRealtime=true"
  "RestrictNamespaces=true"
  "LockPersonality=true"
  "MemoryDenyWriteExecute=true"
  "SystemCallArchitectures=native"
)

UNIT_CONTENT="$(tr -d '\r' < "$CANONICAL_UNIT")"

MISSING=0
for directive in "${REQUIRED_DIRECTIVES[@]}"; do
  if ! printf '%s\n' "$UNIT_CONTENT" | grep -Fxq "$directive"; then
    echo "[FAIL] Thiếu chỉ thị hardening trong $CANONICAL_UNIT: $directive" >&2
    MISSING=1
  fi
done

if printf '%s\n' "$UNIT_CONTENT" | grep -Fxq "PrivateDevices=true"; then
  echo "[FAIL] Không bật PrivateDevices=true vì sẽ chặn truy cập /dev/gpiochip* của nút tắt mic (M34)" >&2
  exit 1
fi

if [[ "$MISSING" -ne 0 ]]; then
  exit 1
fi

echo "[PASS] SEC-CUP-02: chỉ có 1 nguồn duy nhất ($CANONICAL_UNIT) với đủ ${#REQUIRED_DIRECTIVES[@]} chỉ thị hardening systemd."
