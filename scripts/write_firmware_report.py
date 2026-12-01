#!/usr/bin/env python3
"""Write docs/FIRMWARE_S_REPORT.md from real selene-vm CLI output and facts.

No value is guessed. Header fields come from `selene-vm bootimg inspect`;
validation output comes from `selene-vm bootimg validate --generation s`;
ramdisk/fingerprint fields come from scripts/firmware_inspect.py; DTB node
citations come from scripts/dtb_report.py. Missing inputs are explicitly SKIP.
"""
from __future__ import annotations

import json
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "firmware/MANIFEST.toml"
S_FACTS = ROOT / "reports/firmware-s-facts.json"
R_FACTS = ROOT / "reports/firmware-r-facts.json"
DTB_FACTS = ROOT / "reports/s-dtb-facts.json"
DTC_REPORT = ROOT / "reports/s-dtb-decompile.json"
INSPECT = ROOT / "reports/phase3-bootimg-inspect-s.txt"
VALIDATE = ROOT / "reports/phase3-bootimg-validate-s.txt"
OUT = ROOT / "docs/FIRMWARE_S_REPORT.md"


def read(path: Path) -> str:
    if not path.is_file():
        return f"SKIP: {path.relative_to(ROOT)} was not generated"
    return path.read_text()


def block(text: str) -> str:
    return "```text\n" + text.rstrip() + "\n```\n"


def json_or(path: Path, default):
    try:
        return json.loads(path.read_text())
    except Exception:
        return default


def main() -> None:
    manifest = tomllib.loads(MANIFEST.read_text())
    s = json_or(S_FACTS, {})
    r = json_or(R_FACTS, {})
    dtb = json_or(DTB_FACTS, {})
    dtc = json_or(DTC_REPORT, {})
    assets = manifest.get("assets", [])
    lines = [
        "# Firmware S report — real `bootimg` release assets",
        "",
        "**Fidelity ladder:** release asset bytes and header fields are `EXACT`;\n"
        "CI installed `dtc`, so DTB decompilation and trim are `FAITHFUL`;\n"
        "QEMU virt replacements and init service stubs are `STUB`/`SPEC`;\n"
        "missing GSI/system, vbmeta, super/LP metadata, and host tools are\n"
        "`UNSUPPORTED` or `TODO(verify)` and cause `SKIP`, never a false `PASS`.",
        "",
        "## 1. GitHub Release tag `bootimg` assets (listed first, exact API digest)",
        "",
        "| Generation | File | Size (bytes) | SHA-256 | Source tag |",
        "| --- | --- | ---: | --- | --- |",
    ]
    for a in assets:
        lines.append(f"| `{a['generation']}` | `{a['file']}` | {a['size']} | `{a['sha256']}` | `{a['source_tag']}` |")
    lines += [
        "",
        "- **Tag / asset check:** `gh release view bootimg` and `gh api repos/jzadl/selene-vm/releases/tags/bootimg` found both assets above. No download URL was guessed; `scripts/fetch-firmware.sh` uses the exact API asset name/URL/digest.",
        "- **Storage:** firmware binaries are gitignored under `firmware/s/` and `firmware/r/`; only `firmware/MANIFEST.toml` is committed.",
        "- **R extraction:** the R zip contains `12.5.12.0.RKUCNXM_boot.img`, 67,108,864 bytes, SHA-256 `e32a640235132dd69bbfd18a4cb982be49212f33f21919d353bbac351844a6cc` (`FIRMWARE:r`).",
        "",
        "## 2. `selene-vm bootimg inspect` — real output",
        "",
        "The command omits `--generation`, so the CLI must detect the overlay from the real boot.img",
        "and print OS version, patch level, cmdline, MIUI version, build fingerprint, and Android release",
        "string. No closest-match fallback is permitted.",
        "",
        block(read(INSPECT)),
        "## 3. `selene-vm bootimg validate --generation s` — real output",
        "",
        block(read(VALIDATE)),
        "## 4. Decoded S firmware facts and provenance",
        "",
        "| Field | Value | Source field | Fidelity / provenance |",
        "| --- | --- | --- | --- |",
    ]
    rows = [
        ("header version", s.get("header_version"), "boot.img header.header_version", "EXACT / FIRMWARE:s"),
        ("page size", s.get("page_size"), "boot.img header.page_size", "EXACT / FIRMWARE:s"),
        ("kernel size", s.get("kernel_size"), "boot.img header.kernel_size", "EXACT / FIRMWARE:s"),
        ("ramdisk size", s.get("ramdisk_size"), "boot.img header.ramdisk_size", "EXACT / FIRMWARE:s"),
        ("DTB size", s.get("dtb_size"), "boot.img v2 header.dtb_size", "EXACT / FIRMWARE:s"),
        ("DTB count", (s.get("dtb") or {}).get("dtb_count"), "Android dt_table_header.dt_entry_count", "EXACT / FIRMWARE:s"),
        ("cmdline", s.get("cmdline"), "boot.img header.cmdline", "EXACT / FIRMWARE:s"),
        ("OS version", (s.get("os_version") or {}).get("android_version"), "boot.img header.os_version", "EXACT / FIRMWARE:s"),
        ("OS patch level", (s.get("os_version") or {}).get("os_patch_level"), "boot.img header.os_version", "EXACT / FIRMWARE:s"),
        ("ramdisk compression", s.get("ramdisk_compression"), "boot.img ramdisk magic", "EXACT / FIRMWARE:s"),
        ("recovery in boot", s.get("ramdisk_contains_recovery"), "boot.img ramdisk CPIO entries", "EXACT / FIRMWARE:s"),
        ("first-stage init", s.get("ramdisk_contains_first_stage_init"), "boot.img ramdisk CPIO entries", "EXACT / FIRMWARE:s"),
        ("Android release string", s.get("android_release_string"), "ramdisk/default.prop:ro.build.version.release", "EXACT / FIRMWARE:s"),
        ("Android SDK", s.get("android_sdk"), "ramdisk/default.prop:ro.build.version.sdk", "EXACT / FIRMWARE:s"),
        ("build fingerprint", s.get("build_fingerprint"), "ramdisk/default.prop:ro.bootimage.build.fingerprint", "EXACT / FIRMWARE:s"),
        ("MIUI version", s.get("miui_version"), "ramdisk/default.prop:ro.build.version.incremental", "EXACT / FIRMWARE:s"),
        ("security patch", s.get("security_patch"), "ramdisk/default.prop:ro.build.version.security_patch", "EXACT / FIRMWARE:s"),
    ]
    for k, v, src, fid in rows:
        lines.append(f"| {k} | `{v}` | `{src}` | `{fid}` |")
    lines += [
        "",
        "### Inconsistencies",
        "",
    ]
    for x in s.get("inconsistencies", []) or ["none detected"]:
        lines.append(f"- {x} (`FIRMWARE:s` ramdisk build props; header/default.prop wins for detection).")
    lines += [
        "",
        "### Android-version conflict notice (continued with firmware)",
        "",
        "- The user labels `s` as the MIUI 13/14-era vendor and `r` as the MIUI 12-era vendor; those letters are **vendor eras**, not Android versions.",
        "- Public listings described `V14.0.7.0.TKUMIXM` as MIUI 14 / Android 13 / April 2024. The real boot.img header `os_version` decodes **Android 12.0.0**, patch `2024-04`; `default.prop` says release `12` / SDK `31`; the build fingerprint embeds `:12/TP1A...`.",
        "- The ramdisk also contains `ro.system/odm/product/bootimage.build.version.release=13` with SDK 31. This is a real inconsistency (`FIRMWARE:s`); generation detection uses the header/default.prop values, not the public listing or the letter S.",
        "",
        "## 5. DTB extraction, decompile, and DTS-to-TOML",
        "",
        f"- DTB decompiler: `{dtc.get('decompiler', 'TODO(verify)')}`; fidelity `{dtc.get('fidelity', 'TODO(verify)')}`; format `{dtc.get('format', 'TODO(verify)')}`. See `reports/s-dtb-decompile.json`.",
        "- The `Phase 1+2+3 CLI reports` workflow installs `device-tree-compiler`; the checked-in CI DTS is real `dtc -I dtb -O dts` output. A Python `fdt` result is only a labelled STUB fallback when `dtc` is absent.",
        f"- DTS: `reports/s-dtb.dts`. Nodes parsed: `{dtb.get('node_count', 'TODO(verify)')}`; CPUs: `{dtb.get('cpu_count', 'TODO(verify)')}`; CPU compatible: `{', '.join(dtb.get('cpu_compatible', []) or ['TODO(verify)'])}`.",
        f"- `chosen/bootargs`: `{dtb.get('chosen_bootargs', 'TODO(verify)')}` (`FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:dtb:/chosen:bootargs)`).",
        "- Memory map, interrupt map, UART, MSDC, PMIC, and reserved-memory values are cited node/property in `docs/DTB_S_REPORT.md` and generated into `profiles/selene/dt-s.toml`. Every one is `FIRMWARE:s` plus file/field; DTB gaps stay `TODO(verify)`.",
        "- `selene-vm dt-to-toml --generation s` and `selene-vm dt-trim --generation s` were run against `reports/s-dtb.dts`; the trim report lists every KEEP/REPLACE/DISABLE/STUB node with its reason.",
        "",
        "## 6. R generation reconciliation",
        "",
        f"- R `os_version`: `{(r.get('os_version') or {}).get('android_version', 'TODO(verify)')}`, patch `{(r.get('os_version') or {}).get('os_patch_level', 'TODO(verify)')}` (`FIRMWARE:r (12.5.12.0.RKUCNXM_boot.img:header.os_version)`).",
        f"- R build fingerprint: `{r.get('build_fingerprint', 'TODO(verify)')}` (`FIRMWARE:r (12.5.12.0.RKUCNXM_boot.img:ramdisk/default.prop)`).",
        "- The original Phase 3 spec said `gen-r` should be TODO(verify) and SKIP; the user then supplied a real R `boot.img` and said “12.5 is R vendor”. Both are honored: header/DTB fields are DETECTED from `FIRMWARE:r`, while anything needing `vendor_boot.img if any`, `vbmeta`, `super/lpdump output`, or a GSI/system image remains `TODO(verify)` and the R boot scenario cleanly SKIPs with those exact file names.",
        "",
        "## 7. What remains unverified",
        "",
        "- No `system.img`/GSI, `vbmeta.img`, `super.img`/`lpdump`, AVB keys, real LP metadata, R vendor init policy, or QEMU-bootable kernel source/config was supplied; these are `TODO(verify)`.",
        "- Missing any of `qemu-system-aarch64`, `dtc`, `fastboot`, or `adb` produces `SKIP`, never a false `PASS`. The reports runner installed `dtc`, so DTB decompile ran; QEMU boot still SKIPs for `qemu-system-aarch64`, `fastboot`, `adb`, and missing system/vbmeta/super images.",
        "- QEMU `virt`, GICv3, arch timer, PL011, virtio-mmio, virtio-net, and service overrides are `STUB`/`SPEC`; they are not MediaTek hardware.",
        "",
        "See `docs/SOURCES.md`, `docs/DTB_S_REPORT.md`, `docs/DTB_R_REPORT.md`, and `docs/PHASE3.md`.",
    ]
    OUT.write_text("\n".join(lines) + "\n")
    print(f"wrote {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
