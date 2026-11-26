#!/usr/bin/env bash
# Generate Phase 1 CLI reports from the real selene-vm binary.
#
# This script is executed by .github/workflows/reports.yml on a runner that has
# Rust. It deliberately uses only synthetic STUB fixtures and a temporary
# device directory; it never touches a physical phone or host toolchain.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
BIN="$ROOT/target/debug/selene-vm"
PROFILE="$ROOT/selene.toml"
FIXTURE="$ROOT/fixtures/selene-getvar-ref1.txt"
REPORTS="$ROOT/reports"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

mkdir -p "$REPORTS"
BUILD="$WORK/build-out"
BAD_BUILD="$WORK/build-bad"
DEVDIR="$WORK/device"
BAD_VB="$WORK/vbmeta-bad.img"

capture() {
    local label="$1"
    shift
    local path="$REPORTS/${label}.txt"
    local tmp="$WORK/${label}.out"
    local code
    if "$BIN" "$@" >"$tmp" 2>&1; then
        code=0
    else
        code=$?
    fi
    {
        echo "# Phase 1 CLI report: $label"
        echo "# command: selene-vm $*"
        echo "# exit_code: $code"
        echo "# generated_utc: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
        echo
        cat "$tmp"
    } >"$path"
    return "$code"
}

must_pass() {
    if ! capture "$@"; then
        echo "unexpected command failure: $*" >&2
        exit 1
    fi
}

must_fail() {
    if capture "$@"; then
        echo "expected command to fail but it succeeded: $*" >&2
        exit 1
    fi
}

# 1. Import the repaired REF-DUMP-1 golden into a fresh per-device profile.
must_pass import-getvar import-getvar "$FIXTURE" --out "$PROFILE"

# 2. Re-export and diff; volatile generated identifiers are ignored.
must_pass getvar-export getvar-export --profile "$PROFILE" --diff "$FIXTURE"

# 3. Structural validation with explicit TODO(verify) warnings.
must_pass profile-validate profile-validate --profile "$PROFILE"

# 4. Synthetic STUB build output (boot.img, dtbo.img, vbmeta*.img, etc.).
must_pass fixtures-make-build fixtures make-build --out "$BUILD" --profile "$PROFILE"

# 5. Virtual device, GPT, offline flash, doctor.
must_pass device-create device create phase1-reports --dir "$DEVDIR" --profile "$PROFILE"
must_pass gpt-create gpt create --device phase1-reports --dir "$DEVDIR" --profile "$PROFILE"
must_pass gpt-verify gpt verify --device phase1-reports --dir "$DEVDIR" --profile "$PROFILE"
must_pass flash-offline flash-offline "$BUILD" --device phase1-reports --dir "$DEVDIR" --profile "$PROFILE"
must_pass doctor doctor "$BUILD" --device phase1-reports --dir "$DEVDIR" --profile "$PROFILE"

# 6. Inspectors for the two binary formats whose public layouts were checked.
must_pass bootimg-inspect bootimg inspect "$BUILD/boot.img" --profile "$PROFILE"
must_pass avb-inspect avb inspect "$BUILD/vbmeta.img"

# 7. Snapshot -> wipe -> restore with byte-level verification.
must_pass image-read-before image read userdata --length 16 --out "$WORK/before.bin" --device phase1-reports --dir "$DEVDIR"
must_pass image-snapshot image snapshot before-wipe --device phase1-reports --dir "$DEVDIR"
must_pass device-wipe device wipe phase1-reports userdata --length 4096 --dir "$DEVDIR" --profile "$PROFILE"
must_pass image-read-wiped image read userdata --length 16 --out "$WORK/wiped.bin" --device phase1-reports --dir "$DEVDIR"
must_pass image-restore image restore before-wipe --device phase1-reports --dir "$DEVDIR"
must_pass image-read-restored image read userdata --length 16 --out "$WORK/restored.bin" --device phase1-reports --dir "$DEVDIR"

{
    echo "# Phase 1 CLI report: snapshot-byte-check"
    echo "# generated_utc: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo
    python3 - "$WORK/before.bin" "$WORK/wiped.bin" "$WORK/restored.bin" <<'PY'
import sys
before, wiped, restored = [open(p, "rb").read() for p in sys.argv[1:4]]
assert before == b"\x33" * 16, f"unexpected userdata marker: {before!r}"
assert wiped == b"\x00" * 16, f"wipe did not zero the marker: {wiped!r}"
assert restored == before, f"restore did not return the marker: {restored!r}"
print("snapshot/wipe/restore byte checks: PASS")
print(f"before   = {before.hex()}")
print(f"wiped    = {wiped.hex()}")
print(f"restored = {restored.hex()}")
PY
} >"$REPORTS/snapshot-byte-check.txt"

# 8. Negative cases: corrupt boot.img header and broken vbmeta hash.
rm -rf "$BAD_BUILD"
cp -a "$BUILD" "$BAD_BUILD"
dd if=/dev/zero of="$BAD_BUILD/boot.img" bs=1 count=1 conv=notrunc status=none
must_fail doctor-corrupt-boot doctor "$BAD_BUILD" --profile "$PROFILE"

cp "$BUILD/vbmeta.img" "$BAD_VB"
python3 - "$BAD_VB" <<'PY'
import sys
p = sys.argv[1]
b = bytearray(open(p, "rb").read())
b[256] ^= 0xFF  # first byte of the stored vbmeta hash (authentication block)
open(p, "wb").write(b)
PY
must_fail avb-verify-broken-hash avb verify "$BAD_VB" --partition-image "$BUILD/system.img" --profile "$PROFILE"

echo "Phase 1 CLI reports written to $REPORTS"
ls -1 "$REPORTS"
