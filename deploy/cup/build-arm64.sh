#!/usr/bin/env bash
set -euo pipefail

# Build liva-cup-bridge release cho Raspberry Pi 5 (aarch64-unknown-linux-gnu / Debian Bookworm)
# bằng Docker container arm64 sẵn có (không cài toolchain chéo lên máy host).

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"

OUT_DIR="${1:-$REPO_ROOT/dist/cup-arm64}"
IMAGE="${LIVA_PI_BUILD_IMAGE:-rust:1.100-bookworm}"
TARGET_VOL="${LIVA_PI_TARGET_VOL:-liva-cup-arm64-target}"
CARGO_VOL="${LIVA_PI_CARGO_VOL:-liva-cup-arm64-cargo}"

mkdir -p "$OUT_DIR"

echo "[build-arm64] Building liva-cup-bridge in $IMAGE (--platform linux/arm64)..."
docker run --rm --platform linux/arm64 \
  -v "$REPO_ROOT:/src:ro" \
  -v "$OUT_DIR:/out" \
  -v "$TARGET_VOL:/tmp/cup-target" \
  -v "$CARGO_VOL:/usr/local/cargo/registry" \
  -w /src \
  -e CARGO_TARGET_DIR=/tmp/cup-target \
  "$IMAGE" \
  bash -c 'export PATH="/usr/local/cargo/bin:$PATH"; cargo build --release --locked -p liva-cup-bridge --bin liva-cup-bridge -j 2 && cp -f /tmp/cup-target/release/liva-cup-bridge /out/liva-cup-bridge && chmod 0755 /out/liva-cup-bridge'

echo "[OK] Binary arm64 sẵn sàng tại: $OUT_DIR/liva-cup-bridge"
