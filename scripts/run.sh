#!/usr/bin/env bash
# Download (if missing) and launch the patched QEMU for selene.
# Usage: scripts/run.sh [qemu args...]
#   e.g. scripts/run.sh -M selene -cpu cortex-a76 -accel tcg,thread=multi -smp 4 -m 1024 \
#        -kernel kernel -initrd ramdisk.cpio.gz -append "..." -display cocoa
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
QEMU_DIR="$ROOT/.qemu"
QEMU_BIN="$QEMU_DIR/qemu-system-aarch64"
PCBIOS="$QEMU_DIR/pc-bios"

# Detect OS/arch for the right release asset
OS="$(uname -s)"
ARCH="$(uname -m)"
case "$OS" in
  Darwin)  ASSET="qemu-system-aarch64-macos-intel-1cf68f2b8094.tar.gz" ;;
  Linux)   ASSET="qemu-system-aarch64-linux-x86_64-1cf68f2b8094" ;;
  *) echo "Unsupported OS: $OS"; exit 1 ;;
esac

if [ ! -x "$QEMU_BIN" ]; then
  echo "[INFO] QEMU not found; downloading latest release..."
  mkdir -p "$QEMU_DIR"
  TAG="$(gh release list -R jzadl/selene-vm --limit 1 --json tagName --jq '.[0].tagName')"
  cd "$QEMU_DIR"
  gh release download "$TAG" -R jzadl/selene-vm -p "$ASSET"
  if [ "$OS" = "Darwin" ]; then
    tar -xzf "$ASSET"
    # tarball extracts into current dir (qemu-system-aarch64, pc-bios/, libs/, run-qemu.sh)
    rm -f "$ASSET"
  else
    chmod +x "$ASSET"
    mv "$ASSET" qemu-system-aarch64
  fi
  # Clear macOS quarantine
  if [ "$OS" = "Darwin" ]; then
    xattr -dr com.apple.quarantine "$QEMU_DIR" 2>/dev/null || true
  fi
  echo "[INFO] Downloaded to $QEMU_BIN"
fi

# Verify
if [ ! -x "$QEMU_BIN" ]; then
  echo "[FAIL] QEMU binary not executable: $QEMU_BIN"; exit 1
fi
"$QEMU_BIN" --version | head -n 1

# Launch with -L pc-bios if available
EXTRA=()
if [ -d "$PCBIOS" ]; then
  EXTRA+=(-L "$PCBIOS")
fi

exec "$QEMU_BIN" "${EXTRA[@]}" "$@"
