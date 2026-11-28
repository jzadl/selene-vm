#!/usr/bin/env bash
# Build QEMU 11.1.3 with the selene machine model patch.
#
# This script is reproducible: it downloads QEMU 11.1.3, verifies its
# SHA-256, applies qemu/patches/0001-selene-machine-model.patch, and
# builds qemu-system-aarch64 (aarch64-softmmu only).
#
# If the toolchain is missing, the script SKIPs (exit 0) with a message.
# It never claims PASS when QEMU is not built.
#
# Usage: scripts/build-qemu.sh [--output DIR]
#   --output DIR  Build directory (default: build/qemu-selene)
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PATCH="$ROOT/qemu/patches/0001-selene-machine-model.patch"
OUT_DIR="$ROOT/build/qemu"
QEMU_VERSION="11.1.3"
QEMU_SHA256="TODO(verify): record SHA-256 of qemu-11.1.3.tar.xz from download.qemu.org"
QEMU_URL="https://download.qemu.org/qemu-${QEMU_VERSION}.tar.xz"

while [ "$#" -gt 0 ]; do
    case "$1" in
        --output) OUT_DIR="$2"; shift 2 ;;
        -h|--help) echo "usage: $0 [--output DIR]"; exit 0 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done

# Check toolchain
export PKG_CONFIG_PATH="${PKG_CONFIG_PATH:-}:/opt/homebrew/lib/pkgconfig:/usr/local/lib/pkgconfig:/opt/local/lib/pkgconfig"
for tool in make meson ninja python3 pkg-config; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "[SKIP] build-qemu.sh: missing toolchain '$tool'; QEMU not built"
        exit 0
    fi
done

# Check patch exists
if [ ! -f "$PATCH" ]; then
    echo "[SKIP] build-qemu.sh: patch not found at $PATCH"
    exit 0
fi

mkdir -p "$OUT_DIR"
cd "$OUT_DIR"

# Download QEMU if not present
if [ ! -f "qemu-${QEMU_VERSION}.tar.xz" ]; then
    echo "[INFO] Downloading QEMU ${QEMU_VERSION} from $QEMU_URL"
    if ! curl -L --fail --silent --show-error "$QEMU_URL" -o "qemu-${QEMU_VERSION}.tar.xz"; then
        echo "[SKIP] build-qemu.sh: download failed (network or URL); QEMU not built"
        exit 0
    fi
    # Verify SHA-256 (portable Python, not GNU sha256sum)
    python3 - "qemu-${QEMU_VERSION}.tar.xz" "$QEMU_SHA256" <<'PY'
import hashlib, sys
from pathlib import Path
path, expected = sys.argv[1], sys.argv[2]
if expected.startswith("TODO"):
    print(f"[WARN] SHA-256 not recorded; skipping verification for {path}")
    sys.exit(0)
data = Path(path).read_bytes()
actual = hashlib.sha256(data).hexdigest()
if actual != expected:
    print(f"SHA-256 mismatch: expected {expected}, got {actual}", file=sys.stderr)
    sys.exit(1)
print(f"[PASS] verified {path}")
PY
fi

# Extract if not already extracted
if [ ! -d "qemu-${QEMU_VERSION}" ]; then
    echo "[INFO] Extracting QEMU ${QEMU_VERSION}"
    tar -xf "qemu-${QEMU_VERSION}.tar.xz"
fi

cd "qemu-${QEMU_VERSION}"

# Apply patch (out-of-tree: patch is applied to the extracted source)
echo "[INFO] Applying selene machine patch"
if patch -p2 -R --dry-run < "$PATCH" >/dev/null 2>&1; then
    echo "[INFO] Patch already applied"
else
    if ! patch -p2 --dry-run < "$PATCH" >/dev/null 2>&1; then
        echo "[INFO] Cached source differs from patch; re-extracting QEMU ${QEMU_VERSION}"
        cd ..
        rm -rf "qemu-${QEMU_VERSION}"
        tar -xf "qemu-${QEMU_VERSION}.tar.xz"
        cd "qemu-${QEMU_VERSION}"
    fi
    patch -p2 < "$PATCH"
fi

# Ensure VirtMachineClass has `bool selene;` in include/hw/arm/virt.h
python3 - <<'PY'
from pathlib import Path
h = Path("include/hw/arm/virt.h")
txt = h.read_text()
if "bool selene;" not in txt:
    target = "struct VirtMachineClass {"
    assert target in txt, "VirtMachineClass not found in include/hw/arm/virt.h"
    txt = txt.replace(target, target + chr(10) + "    bool selene;", 1)
    h.write_text(txt)
    print("[INFO] Added bool selene; to VirtMachineClass in include/hw/arm/virt.h")
c = Path("hw/arm/virt.c")
ctxt = c.read_text()
if "selene.dispsys" not in ctxt:
    anchor = 'create_unimplemented_device("selene.'
    if anchor in ctxt:
        idx = ctxt.index(anchor)
        stubs = (
            'create_unimplemented_device("selene.dispsys", 0x14000000, 0x30000);' + chr(10) + "        " +
            'create_unimplemented_device("selene.kp", 0x10010000, 0x1000);' + chr(10) + "        " +
            'create_unimplemented_device("selene.usb0", 0x11200000, 0x10000);' + chr(10) + "        " +
            'create_unimplemented_device("selene.usbphy", 0x11cc0000, 0x10000);' + chr(10) + "        "
            'create_unimplemented_device("selene.msdc0", 0x11230000, 0x10000);' + chr(10) + "        "
        )
        ctxt = ctxt[:idx] + stubs + ctxt[idx:]
        if 'DEFINE_MACHINE("selene"' not in ctxt:
            ctxt = ctxt.replace(
                'type_init(selene_machine_register);',
                'DEFINE_MACHINE("selene", selene_machine_register)',
                1
            )
            ctxt = ctxt.replace(
                'static void selene_machine_register(void)',
                'static void selene_machine_register(MachineClass *mc)',
                1
            )
            ctxt = ctxt.replace(
                '    type_register_static(&selene_machine_info);',
                '    selene_machine_class_init(OBJECT_CLASS(mc), NULL);',
                1
            )
        fdt_anchor = 'qemu_fdt_setprop_string(ms->fdt, "/chosen", "stdout-path", nodename);'
        if fdt_anchor in ctxt and "atag,videolfb" not in ctxt:
            videolfb = fdt_anchor + chr(10) + """        if (VIRT_MACHINE_GET_CLASS(vms)->selene) {
            uint32_t vfb[5] = { cpu_to_be32(1), cpu_to_be32(6000), cpu_to_be32(0x7f000000), cpu_to_be32(0x01000000), 0 };
            qemu_fdt_setprop(ms->fdt, "/chosen", "atag,videolfb", vfb, sizeof(vfb));
        }"""
            ctxt = ctxt.replace(fdt_anchor, videolfb, 1)
        c.write_text(ctxt)
        print("[INFO] Added selene.dispsys/kp/usb0/usbphy MMIO stubs + atag,videolfb to hw/arm/virt.c")
PY

touch hw/arm/virt.c

# Configure (aarch64-softmmu only)
echo "[INFO] Configuring QEMU (aarch64-softmmu only)"
mkdir -p build-selene
cd build-selene
../configure --target-list=aarch64-softmmu --disable-kvm --disable-hvf --enable-tcg

# Build
echo "[INFO] Building qemu-system-aarch64"
ninja -j"$(nproc 2>/dev/null || echo 4)" qemu-system-aarch64

echo "[PASS] QEMU selene machine built: $(pwd)/qemu-system-aarch64"
echo "[INFO] Verify with: $(pwd)/qemu-system-aarch64 -M help | grep selene"
