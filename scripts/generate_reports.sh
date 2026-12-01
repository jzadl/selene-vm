#!/usr/bin/env bash
# Generate Phase 1 + 2 + 3 CLI reports from the real workspace binaries.
#
# This script is executed by .github/workflows/reports.yml on a runner that has
# Rust and dtc. It uses synthetic STUB fixtures, gitignored firmware supplied by
# the `bootimg` Release tag, and temporary device directories; it never touches
# a physical phone or host toolchain.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
BIN="$ROOT/target/debug/selene-vm"
DTTRIM="$ROOT/target/debug/selene-dt-trim"
DTTOML="$ROOT/target/debug/selene-dt-to-toml"
PROFILE="$ROOT/selene.toml"
FIXTURE="$ROOT/fixtures/selene-getvar-ref1.txt"
SCATTER="$ROOT/fixtures/selene-scatter-stub.txt"
PHASE2_SCENARIO="$ROOT/crates/selene-testkit/scenarios/phase2.toml"
REPORTS="$ROOT/reports"
WORK="$(mktemp -d)"
SERVER_PID=""
trap 'if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; fi; rm -rf "$WORK"' EXIT

mkdir -p "$REPORTS"
BUILD="$WORK/build-out"
BAD_BUILD="$WORK/build-bad"
DEVDIR="$WORK/device"
P2DEVDIR="$WORK/phase2-device"
BAD_VB="$WORK/vbmeta-bad.img"
PORTFILE="$WORK/fastboot-port.txt"
SERVER_LOG="$WORK/fastboot-serve.log"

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
        echo "# selene-vm CLI report: $label"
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

# Like capture(), but for the standalone workspace helper binaries rather
# than the main `selene-vm` CLI.
capture_exec() {
    local label="$1"
    shift
    local path="$REPORTS/${label}.txt"
    local tmp="$WORK/${label}.out"
    local code
    if "$@" >"$tmp" 2>&1; then
        code=0
    else
        code=$?
    fi
    {
        echo "# selene-vm workspace binary report: $label"
        echo "# command: $*"
        echo "# exit_code: $code"
        echo "# generated_utc: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
        echo
        cat "$tmp"
    } >"$path"
    return "$code"
}

must_pass_exec() {
    if ! capture_exec "$@"; then
        echo "unexpected binary failure: $*" >&2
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
    echo "# selene-vm CLI report: snapshot-byte-check"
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

# 9. Phase 2 transport/status reports.
must_pass fastboot-status fastboot status
must_pass brom-status brom status
must_pass phase2-device-create device create phase2-reports --dir "$P2DEVDIR" --profile "$PROFILE"
must_pass phase2-gpt-create gpt create --device phase2-reports --dir "$P2DEVDIR" --profile "$PROFILE"
must_pass fastboot-selftest fastboot selftest --device phase2-reports --dir "$P2DEVDIR" --profile "$PROFILE" --out "$WORK/phase2-selftest.txt"
must_pass brom-parse-scatter brom parse-scatter "$SCATTER" --out "$REPORTS/scatter.json"
must_pass fastboot-conformance fastboot conformance
must_pass brom-conformance brom conformance

# 10. Exercise the separate client/server snapshot path with a live TCP server.
"$BIN" fastboot serve --dir "$P2DEVDIR" --profile "$PROFILE" --listen 127.0.0.1:0 --max-connections 1 --port-file "$PORTFILE" >"$SERVER_LOG" 2>&1 &
SERVER_PID=$!
for _ in $(seq 1 50); do
    [ -s "$PORTFILE" ] && break
    sleep 0.1
done
if [ ! -s "$PORTFILE" ]; then
    echo "fastboot server did not write its port file" >&2
    cat "$SERVER_LOG" >&2
    exit 1
fi
ADDR="$(cat "$PORTFILE")"
must_pass fastboot-snapshot fastboot snapshot --server "$ADDR" --out "$REPORTS/fastboot-vars.json"
if kill -0 "$SERVER_PID" 2>/dev/null; then
    kill "$SERVER_PID" 2>/dev/null || true
fi
wait "$SERVER_PID" 2>/dev/null || true
SERVER_PID=""
cp "$SERVER_LOG" "$REPORTS/fastboot-serve.txt"

# 11. Phase 2 testkit scenario against the real binary.
must_pass testkit-phase2 testkit run --scenario "$PHASE2_SCENARIO" --selene-vm "$BIN" --workdir "$ROOT"

# 12. Phase 3 generation-aware profiles and deterministic firmware facts.
python3 scripts/apply_generation_profiles.py
SBOOT="$ROOT/firmware/s/14.0.7.0.TKUMIXM_boot.img"
RBOOT="$ROOT/firmware/r/12.5.12.0.RKUCNXM_boot.img"
PHASE3_SCENARIO="$ROOT/crates/selene-testkit/scenarios/phase3.toml"
FIRMWARE_PRESENT=0
if [ -f "$SBOOT" ] && [ -f "$RBOOT" ]; then
    FIRMWARE_PRESENT=1
    python3 scripts/firmware_inspect.py --boot "$SBOOT" --generation s \
        --out-dir "$ROOT/firmware/s/extracted" --json "$REPORTS/firmware-s-facts.json" >/dev/null
    python3 scripts/firmware_inspect.py --boot "$RBOOT" --generation r \
        --out-dir "$ROOT/firmware/r/extracted" --json "$REPORTS/firmware-r-facts.json" >/dev/null
    python3 scripts/dtb_to_dts.py --dtb "$ROOT/firmware/s/extracted/dtb.img" \
        --out "$REPORTS/s-dtb.dts" --report "$REPORTS/s-dtb-decompile.json" >/dev/null
    python3 scripts/dtb_to_dts.py --dtb "$ROOT/firmware/r/extracted/dtb.img" \
        --out "$REPORTS/r-dtb.dts" --report "$REPORTS/r-dtb-decompile.json" >/dev/null
    python3 scripts/dtb_report.py --dts "$REPORTS/s-dtb.dts" --generation s \
        --firmware 14.0.7.0.TKUMIXM_boot.img --out-doc "$ROOT/docs/DTB_S_REPORT.md" \
        --out-toml "$ROOT/profiles/selene/dt-s.toml" --out-json "$REPORTS/s-dtb-facts.json" >/dev/null
    python3 scripts/dtb_report.py --dts "$REPORTS/r-dtb.dts" --generation r \
        --firmware 12.5.12.0.RKUCNXM_boot.img --out-doc "$ROOT/docs/DTB_R_REPORT.md" \
        --out-toml "$ROOT/profiles/selene/dt-r.toml" --out-json "$REPORTS/r-dtb-facts.json" >/dev/null
    python3 scripts/generate_kconfig_fragment.py --kernel "$ROOT/firmware/s/extracted/kernel.gz" \
        --out "$ROOT/selene-kconfig-vm.fragment" --report "$REPORTS/kconfig-fragment-s.json" >/dev/null
    python3 scripts/apply_generation_profiles.py
fi

# 13. Phase 3 commands that work without firmware (axis, shims, reports, SKIP).
must_pass phase3-generations phase3 generations
must_pass phase3-initramfs-s phase3 initramfs --generation s --out "$WORK/phase3-shim-s.cpio"
must_pass phase3-initramfs-r phase3 initramfs --generation r --out "$WORK/phase3-shim-r.cpio"
must_pass phase3-boot-report phase3 boot-report --generation s \
    --serial-log "$ROOT/fixtures/phase3-serial-panic.txt" --out "$REPORTS/phase3-boot-report-s.md"
must_pass phase3-snapshot-s phase3 snapshot --generation s --action load --tag before-fail
must_pass phase3-snapshot-r phase3 snapshot --generation r --action load --tag before-fail
must_pass phase3-boot-s boot --generation s --headless --kernel-only --mode android
must_pass phase3-boot-r boot --generation r --headless --kernel-only --mode android

if [ "$FIRMWARE_PRESENT" = "1" ]; then
    # 14. Real selene-vm bootimg inspect/validate output for the S report.
    must_pass phase3-bootimg-inspect-s bootimg inspect "$SBOOT"
    must_pass phase3-bootimg-validate-s bootimg validate "$SBOOT" --generation s
    must_pass phase3-bootimg-inspect-r bootimg inspect "$RBOOT"
    must_pass phase3-bootimg-validate-r bootimg validate "$RBOOT" --generation r

    # 15. DTS-to-TOML generator and selene-dt-trim on real DTS.
    must_pass phase3-dt-to-toml-s dt-to-toml --dts "$REPORTS/s-dtb.dts" --generation s \
        --profile "$PROFILE" --out "$REPORTS/phase3-dt-s.toml"
    must_pass phase3-dt-trim-s dt-trim --dts "$REPORTS/s-dtb.dts" --generation s \
        --out "$REPORTS/s-qemu.dts" --report "$REPORTS/s-dt-trim-report.txt"
    must_pass phase3-dt-to-toml-r dt-to-toml --dts "$REPORTS/r-dtb.dts" --generation r \
        --profile "$PROFILE" --out "$REPORTS/phase3-dt-r.toml"
    must_pass phase3-dt-trim-r dt-trim --dts "$REPORTS/r-dtb.dts" --generation r \
        --out "$REPORTS/r-qemu.dts" --report "$REPORTS/r-dt-trim-report.txt"

    # 15b. Standalone selene-dt-trim and selene-dt-to-toml binaries on real DTS.
    must_pass_exec phase3-selene-dt-trim-s "$DTTRIM" --dts "$REPORTS/s-dtb.dts" \
        --out "$REPORTS/s-selene-dt-trim.dts" --report "$REPORTS/s-selene-dt-trim-report.txt"
    must_pass_exec phase3-selene-dt-trim-r "$DTTRIM" --dts "$REPORTS/r-dtb.dts" \
        --out "$REPORTS/r-selene-dt-trim.dts" --report "$REPORTS/r-selene-dt-trim-report.txt"
    must_pass_exec phase3-selene-dt-to-toml-s "$DTTOML" --dts "$REPORTS/s-dtb.dts" \
        --profile "$PROFILE" --out "$REPORTS/phase3-selene-dt-to-toml-s.toml"
    must_pass_exec phase3-selene-dt-to-toml-r "$DTTOML" --dts "$REPORTS/r-dtb.dts" \
        --profile "$PROFILE" --out "$REPORTS/phase3-selene-dt-to-toml-r.toml"

    # 16. Phase 3 testkit scenario (S real facts, R clean SKIP).
    must_pass testkit-phase3 testkit run --scenario "$PHASE3_SCENARIO" --selene-vm "$BIN" --workdir "$ROOT"
else
    {
        echo "# selene-vm CLI report: phase3-firmware-skip"
        echo "# command: scripts/fetch-firmware.sh --generation all"
        echo "# status: SKIP (firmware binaries are gitignored and were not present on this runner)"
        echo "SKIP: bootimg inspect/validate, DTS decompile, and Phase 3 testkit scenario need firmware/s and firmware/r boot.img files"
    } >"$REPORTS/phase3-scenario.txt"
fi

python3 scripts/write_firmware_report.py

echo "Phase 1 + Phase 2 + Phase 3 CLI reports written to $REPORTS"
ls -1 "$REPORTS"
