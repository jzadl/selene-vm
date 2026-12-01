#!/usr/bin/env python3
"""Extract deterministic facts from an Android v2 boot.img.

Public source, named at the point of use: AOSP `system/tools/mkbootimg`
`include/bootimg/bootimg.h` (LineageOS mirror
`LineageOS/android_system_tools_mkbootimg`, ref `lineage-21.0`, commit
`90054adc0017398ae868e990e85fd8dc58020c75`, blob
`8ad95a8eeaaf1397160cdb26f3a8bfddabd27fc0`) and Android `libufdt`
`dt_table.h` format (magic `0xd7b7ab1e`). This script uses only the Python
standard library. It never guesses a value: fields absent from the firmware are
reported as `TODO(verify)`.
"""
from __future__ import annotations

import argparse
import gzip
import json
import os
import re
import struct
import sys
from pathlib import Path

BOOT_MAGIC = b"ANDROID!"
DT_TABLE_MAGIC = 0xD7B7AB1E
FDT_MAGIC = 0xD00DFEED
V2_HEADER_SIZE_OFF = 1644
V2_DTB_SIZE_OFF = 1648
RECOVERY_DTBO_SIZE_OFF = 1632


def align_up(v: int, a: int) -> int:
    return ((v + a - 1) // a) * a if a else v


def cstr(data: bytes) -> str:
    end = data.find(b"\0")
    return data[:end if end >= 0 else len(data)].decode("utf-8", "replace").strip()


def os_version(raw: int) -> dict:
    if raw == 0:
        return {
            "raw": f"0x{raw:08x}",
            "android_version": "TODO(verify)",
            "os_patch_level": "TODO(verify)",
            "major": None,
            "minor": None,
            "patch": None,
            "fidelity": "TODO(verify)",
        }
    major = (raw >> 25) & 0x7F
    minor = (raw >> 18) & 0x7F
    patch = (raw >> 11) & 0x7F
    year = 2000 + ((raw >> 4) & 0x7F)
    month = raw & 0xF
    return {
        "raw": f"0x{raw:08x}",
        "android_version": f"{major}.{minor}.{patch}",
        "os_patch_level": f"{year:04d}-{month:02d}",
        "major": major,
        "minor": minor,
        "patch": patch,
        "fidelity": "EXACT",
    }


def dt_table(data: bytes, off: int, size: int) -> dict:
    blob = data[off:off + size]
    if len(blob) < 32 or struct.unpack_from(">I", blob, 0)[0] != DT_TABLE_MAGIC:
        fdt_count = sum(1 for i in range(0, max(0, len(blob) - 3))
                        if struct.unpack_from(">I", blob, i)[0] == FDT_MAGIC)
        return {"format": "raw_fdt_or_unknown", "dtb_count": fdt_count, "entries": []}
    (magic, total_size, header_size, entry_size, count, entries_offset,
     page_size, version) = struct.unpack_from(">8I", blob, 0)
    entries = []
    for i in range(count):
        eoff = entries_offset + i * entry_size
        if eoff + 32 > len(blob):
            break
        dt_size, dt_offset, ident, rev, c0, c1, c2, c3 = struct.unpack_from(">8I", blob, eoff)
        fdt = blob[dt_offset:dt_offset + dt_size]
        entries.append({
            "index": i,
            "dt_size": dt_size,
            "dt_offset": dt_offset,
            "id": f"0x{ident:08x}",
            "rev": f"0x{rev:08x}",
            "custom": [f"0x{x:08x}" for x in (c0, c1, c2, c3)],
            "fdt_magic": fdt[:4].hex(),
            "fdt_total_size": struct.unpack_from(">I", fdt, 4)[0] if len(fdt) >= 8 else None,
        })
    return {
        "format": "android_dt_table",
        "magic": f"0x{magic:08x}",
        "total_size": total_size,
        "header_size": header_size,
        "entry_size": entry_size,
        "dtb_count": count,
        "entries_offset": entries_offset,
        "page_size": page_size,
        "version": version,
        "entries": entries,
        "fidelity": "FAITHFUL",
        "source_field": "boot.img v2 dtb section / Android dt_table_header",
    }


def cpio_entries(raw: bytes) -> list[dict]:
    """Parse concatenated newc CPIO archives; return names and text content."""
    out: list[dict] = []
    pos = 0
    n = len(raw)
    while pos + 110 <= n:
        magic = raw[pos:pos + 6]
        if magic not in (b"070701", b"070702"):
            # Some Android ramdisks have leading padding or multiple archives.
            nxt = raw.find(b"070701", pos + 1)
            if nxt < 0:
                nxt = raw.find(b"070702", pos + 1)
            if nxt < 0:
                break
            pos = nxt
            continue
        try:
            fields = [int(raw[pos + 6 + i * 8:pos + 14 + i * 8], 16) for i in range(13)]
        except ValueError:
            break
        filesize, namesize = fields[6], fields[11]
        name_start = pos + 110
        name_end = name_start + namesize
        if name_end > n:
            break
        name = raw[name_start:name_end].split(b"\0", 1)[0].decode("utf-8", "replace")
        data_start = align_up(name_end - pos, 4) + pos
        data_end = data_start + filesize
        if data_end > n:
            break
        if name == "TRAILER!!!":
            pos = align_up(data_end - pos, 4) + pos
            continue
        content = raw[data_start:data_end]
        text = content.decode("utf-8", "replace") if b"\0" not in content[:4096] else ""
        out.append({"name": name, "size": filesize, "text": text})
        pos = align_up(data_end - pos, 4) + pos
    return out


def props_from_text(text: str) -> dict:
    props: dict[str, str] = {}
    for line in text.splitlines():
        line = line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        k, v = line.split("=", 1)
        if k.startswith("ro.") or k.startswith("persist."):
            props[k.strip()] = v.strip()
    return props


def inspect(path: Path, generation: str, out_dir: Path) -> dict:
    data = path.read_bytes()
    if data[:8] != BOOT_MAGIC:
        raise SystemExit(f"bad ANDROID! magic in {path}")
    header_version = struct.unpack_from("<I", data, 40)[0]
    if header_version != 2:
        raise SystemExit(f"expected header version 2 for supplied firmware, got {header_version}")
    page_size = struct.unpack_from("<I", data, 36)[0]
    header_size = struct.unpack_from("<I", data, V2_HEADER_SIZE_OFF)[0]
    kernel_size = struct.unpack_from("<I", data, 8)[0]
    ramdisk_size = struct.unpack_from("<I", data, 16)[0]
    second_size = struct.unpack_from("<I", data, 24)[0]
    recovery_dtbo_size = struct.unpack_from("<I", data, RECOVERY_DTBO_SIZE_OFF)[0]
    recovery_dtbo_offset = struct.unpack_from("<Q", data, 1636)[0]
    dtb_size = struct.unpack_from("<I", data, V2_DTB_SIZE_OFF)[0]
    dtb_addr = struct.unpack_from("<Q", data, 1652)[0]
    osv = os_version(struct.unpack_from("<I", data, 44)[0])
    kernel_off = align_up(header_size, page_size)
    ramdisk_off = align_up(kernel_off + kernel_size, page_size)
    second_off = align_up(ramdisk_off + ramdisk_size, page_size)
    recovery_off = align_up(second_off + second_size, page_size)
    dtb_off = align_up(recovery_off + recovery_dtbo_size, page_size)

    out_dir.mkdir(parents=True, exist_ok=True)
    kernel = data[kernel_off:kernel_off + kernel_size]
    ramdisk = data[ramdisk_off:ramdisk_off + ramdisk_size]
    dtb = data[dtb_off:dtb_off + dtb_size]
    (out_dir / "kernel.gz").write_bytes(kernel)
    (out_dir / "ramdisk.cpio.gz").write_bytes(ramdisk)
    (out_dir / "dtb.img").write_bytes(dtb)

    if ramdisk[:2] == b"\x1f\x8b":
        compression = "gzip"
        ramdisk_raw = gzip.decompress(ramdisk)
    else:
        compression = "uncompressed_or_unknown"
        ramdisk_raw = ramdisk
    (out_dir / "ramdisk.cpio").write_bytes(ramdisk_raw)
    entries = cpio_entries(ramdisk_raw)
    all_text = "\n".join(e["text"] for e in entries if e["text"])
    props = props_from_text(all_text)
    # Some props live in binary files; append printable NUL-delimited strings too.
    for m in re.finditer(rb"(ro\.[A-Za-z0-9_.\-]+=[^\x00\n]{1,200})", ramdisk_raw):
        k, v = m.group(1).decode("utf-8", "replace").split("=", 1)
        props.setdefault(k, v)

    names = [e["name"] for e in entries]
    recovery = any("recovery" in x.lower() for x in names) or b"recovery" in ramdisk_raw.lower()
    first_stage = any("first_stage_init" in x.lower() for x in names) or b"first_stage_init" in ramdisk_raw
    fstab = [x for x in names if "fstab" in x.lower()]
    prop_files = [x for x in names if Path(x).name in ("default.prop", "prop.default", "build.prop")]
    fingerprint = props.get("ro.bootimage.build.fingerprint") or props.get("ro.system.build.fingerprint") or props.get("ro.build.fingerprint") or "TODO(verify)"
    miui = props.get("ro.build.version.incremental") or "TODO(verify)"
    release = props.get("ro.build.version.release") or "TODO(verify)"
    sdk = props.get("ro.build.version.sdk") or "TODO(verify)"
    security_patch = props.get("ro.build.version.security_patch") or osv["os_patch_level"]

    release_values = sorted({v for k, v in props.items() if k.endswith("build.version.release") and v not in ("TODO(verify)", "")})
    inconsistencies = []
    if osv["major"] is not None and release != "TODO(verify)" and release != str(osv["major"]):
        inconsistencies.append(f"header.os_version major {osv['major']} != ramdisk ro.build.version.release {release}")
    if len(release_values) > 1:
        inconsistencies.append("ramdisk contains conflicting build.version.release values: " + ", ".join(release_values))
    if fingerprint != "TODO(verify)" and f":{release}/" not in fingerprint and f":{osv['major']}/" not in fingerprint:
        inconsistencies.append("build fingerprint Android release does not match the header/ramdisk release")
    if not inconsistencies:
        inconsistencies.append("none detected")

    table = dt_table(data, dtb_off, dtb_size)
    facts = {
        "generation": generation,
        "file": path.name,
        "file_size": len(data),
        "sha256_expected": "MANIFEST",
        "header_version": header_version,
        "page_size": page_size,
        "header_size": header_size,
        "kernel_size": kernel_size,
        "ramdisk_size": ramdisk_size,
        "second_size": second_size,
        "recovery_dtbo_size": recovery_dtbo_size,
        "recovery_dtbo_offset": recovery_dtbo_offset,
        "dtb_size": dtb_size,
        "dtb_addr": f"0x{dtb_addr:x}",
        "offsets": {
            "kernel": kernel_off,
            "ramdisk": ramdisk_off,
            "second": second_off,
            "recovery_dtbo": recovery_off,
            "dtb": dtb_off,
        },
        "cmdline": cstr(data[64:576]),
        "extra_cmdline": cstr(data[608:1632]),
        "name": cstr(data[48:64]),
        "os_version": osv,
        "ramdisk_compression": compression,
        "ramdisk_decompressed_size": len(ramdisk_raw),
        "ramdisk_entry_count": len(entries),
        "ramdisk_contains_recovery": recovery,
        "ramdisk_contains_first_stage_init": first_stage,
        "ramdisk_fstab_files": fstab[:20],
        "ramdisk_prop_files": prop_files[:20],
        "android_release_string": release,
        "android_sdk": sdk,
        "security_patch": security_patch,
        "build_fingerprint": fingerprint,
        "miui_version": miui,
        "build_version_release_values": release_values,
        "dtb": table,
        "inconsistencies": inconsistencies,
        "provenance": f"FIRMWARE:{generation} ({path.name})",
        "fidelity": "EXACT",
        "public_source": "AOSP system/tools/mkbootimg include/bootimg/bootimg.h (LineageOS mirror lineage-21.0 commit 90054adc0017398ae868e990e85fd8dc58020c75 blob 8ad95a8eeaaf1397160cdb26f3a8bfddabd27fc0); Android libufdt dt_table.h",
    }
    return facts


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--boot", required=True, type=Path)
    ap.add_argument("--generation", required=True)
    ap.add_argument("--out-dir", required=True, type=Path)
    ap.add_argument("--json", required=True, type=Path)
    args = ap.parse_args()
    facts = inspect(args.boot, args.generation, args.out_dir)
    args.json.parent.mkdir(parents=True, exist_ok=True)
    args.json.write_text(json.dumps(facts, indent=2, sort_keys=True) + "\n")
    print(json.dumps({
        "generation": facts["generation"],
        "android_version": facts["os_version"]["android_version"],
        "os_patch_level": facts["os_version"]["os_patch_level"],
        "miui_version": facts["miui_version"],
        "build_fingerprint": facts["build_fingerprint"],
        "dtb_count": facts["dtb"]["dtb_count"],
        "ramdisk_compression": facts["ramdisk_compression"],
        "recovery_in_boot": facts["ramdisk_contains_recovery"],
        "first_stage_init": facts["ramdisk_contains_first_stage_init"],
        "inconsistencies": facts["inconsistencies"],
    }, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
