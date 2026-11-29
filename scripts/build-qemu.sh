#!/usr/bin/env bash
# Build QEMU 11.1.3 with the selene machine model patch (clean diagnostic build).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PATCH="$ROOT/qemu/patches/0001-selene-machine-model.patch"
OUT_DIR="$ROOT/build/qemu"
QEMU_VERSION="11.1.3"
QEMU_URL="https://download.qemu.org/qemu-${QEMU_VERSION}.tar.xz"

while [ "$#" -gt 0 ]; do
    case "$1" in
        --output) OUT_DIR="$2"; shift 2 ;;
        -h|--help) echo "usage: $0 [--output DIR]"; exit 0 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done

export PKG_CONFIG_PATH="${PKG_CONFIG_PATH:-}:/opt/homebrew/lib/pkgconfig:/usr/local/lib/pkgconfig:/opt/local/lib/pkgconfig"
for tool in make meson ninja python3 pkg-config; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "[SKIP] build-qemu.sh: missing toolchain '$tool'; QEMU not built"
        exit 0
    fi
done

if [ ! -f "$PATCH" ]; then
    echo "[FAIL] patch not found at $PATCH"
    exit 1
fi

mkdir -p "$OUT_DIR"
cd "$OUT_DIR"

if [ ! -f "qemu-${QEMU_VERSION}.tar.xz" ]; then
    echo "[INFO] Downloading QEMU ${QEMU_VERSION} from $QEMU_URL"
    curl -L --fail --silent --show-error "$QEMU_URL" -o "qemu-${QEMU_VERSION}.tar.xz"
fi

echo "[INFO] Clean extraction of QEMU ${QEMU_VERSION}"
rm -rf "qemu-${QEMU_VERSION}"
tar -xf "qemu-${QEMU_VERSION}.tar.xz"
cd "qemu-${QEMU_VERSION}"

echo "[INFO] Applying patch $PATCH with -p2"
patch -p2 < "$PATCH"
PATCH2="$ROOT/qemu/patches/0002-selene-display-stubs.patch"
if [ -f "$PATCH2" ]; then
  echo "[INFO] Applying patch $PATCH2 with -p2"
  patch -p2 < "$PATCH2"
fi
PATCH3="$ROOT/qemu/patches/0003-selene-fb-device.patch"
if [ -f "$PATCH3" ]; then
  echo "[INFO] Applying patch $PATCH3 with -p2"
  patch -p2 < "$PATCH3"
fi

echo "=== STAGE A: grep -n selene hw/arm/virt.c ==="
if ! grep -n "selene" hw/arm/virt.c | head -n 30; then
    echo "[FAIL STAGE A] selene not found in hw/arm/virt.c after patch"
    exit 1
fi

echo "=== STAGE B: DEFINE_VIRT_MACHINE in hw/arm/virt.c ==="
grep -n -A 15 "DEFINE_VIRT_MACHINE" hw/arm/virt.c | head -n 40 || true

echo "[INFO] Adding bool selene; to VirtMachineClass in include/hw/arm/virt.h"
python3 - <<'PY'
from pathlib import Path
h = Path("include/hw/arm/virt.h")
txt = h.read_text()
target = "MachineClass parent;"
if target not in txt:
    raise SystemExit("[FAIL] MachineClass parent; not found in include/hw/arm/virt.h")
if "bool selene;" not in txt:
    txt = txt.replace(target, target + "\n    bool selene;", 1)
    h.write_text(txt)
PY

echo "[INFO] Configuring QEMU (aarch64-softmmu only)"
mkdir -p build-selene
cd build-selene
../configure --target-list=aarch64-softmmu --disable-kvm --disable-hvf --enable-tcg

echo "[INFO] Building qemu-system-aarch64"
ninja -j"$(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4)" qemu-system-aarch64

echo "=== STAGE C: check virt.c.o ==="
VIRT_OBJ=$(ninja -t targets all | grep "virt\.c\.o" | head -n 1 | cut -d: -f1)
echo "VIRT_OBJ=$VIRT_OBJ"
ls -la "$VIRT_OBJ"
if ! strings "$VIRT_OBJ" | grep -i selene | grep -v "selene-vm" | head -n 20; then
    echo "[FAIL STAGE C] selene not found in $VIRT_OBJ strings"
    exit 1
fi

echo "=== STAGE D: check packaged binary ==="
QEMU_BIN="$(pwd)/qemu-system-aarch64"
ls -lh "$QEMU_BIN"
file "$QEMU_BIN"
sha256sum "$QEMU_BIN" 2>/dev/null || shasum -a 256 "$QEMU_BIN"
"$QEMU_BIN" --version
if ! strings "$QEMU_BIN" | grep -i selene | grep -v "selene-vm" | head -n 20; then
    echo "[FAIL STAGE D] selene not found in $QEMU_BIN strings"
    exit 1
fi

echo "[PASS] QEMU selene machine built: $QEMU_BIN"
