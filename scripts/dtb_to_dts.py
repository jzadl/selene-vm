#!/usr/bin/env python3
"""Decompile the Android DT table embedded in a v2 boot.img's DTB section.

Public source, named at the point of use: Android `libufdt` `dt_table.h`
(magic `0xd7b7ab1e`, `dt_table_header` / `dt_table_entry`) and the Device Tree
Compiler `dtc` (`-I dtb -O dts`). A Python `fdt` fallback is used only when
`dtc` is absent; the fallback is labelled STUB in the generated report.
"""
from __future__ import annotations

import argparse
import json
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

DT_TABLE_MAGIC = 0xD7B7AB1E
FDT_MAGIC = 0xD00DFEED


def split_dtbs(blob: bytes) -> tuple[str, list[bytes]]:
    if len(blob) < 32 or struct.unpack_from(">I", blob, 0)[0] != DT_TABLE_MAGIC:
        # Raw FDT or unknown container: return as-is when it has FDT magic.
        if len(blob) >= 8 and struct.unpack_from(">I", blob, 0)[0] == FDT_MAGIC:
            return "raw_fdt", [blob]
        return "unknown", []
    (magic, total_size, header_size, entry_size, count, entries_offset,
     page_size, version) = struct.unpack_from(">8I", blob, 0)
    dtbs = []
    for i in range(count):
        eoff = entries_offset + i * entry_size
        if eoff + 32 > len(blob):
            break
        dt_size, dt_offset = struct.unpack_from(">2I", blob, eoff)
        dtbs.append(blob[dt_offset:dt_offset + dt_size])
    return "android_dt_table", dtbs


def decompile_with_dtc(dtb: bytes, idx: int) -> str:
    with tempfile.TemporaryDirectory() as td:
        p = Path(td) / f"{idx}.dtb"
        p.write_bytes(dtb)
        out = subprocess.run(
            ["dtc", "-I", "dtb", "-O", "dts", "-o", "-", str(p)],
            check=True, capture_output=True, text=True,
        )
        return out.stdout


def decompile_with_fdt(dtb: bytes, idx: int) -> str:
    try:
        import fdt  # type: ignore
    except ImportError:
        # Create a throwaway venv rather than mutating the system Python.
        with tempfile.TemporaryDirectory() as td:
            venv = Path(td) / "venv"
            subprocess.run([sys.executable, "-m", "venv", str(venv)], check=True,
                           capture_output=True, text=True)
            subprocess.run([str(venv / "bin" / "pip"), "install", "--quiet", "fdt==0.3.3"],
                           check=True, capture_output=True, text=True)
            script = (
                "import fdt,sys,pathlib;"
                "d=pathlib.Path(sys.argv[1]).read_bytes();"
                "print(fdt.parse_dtb(d).to_dts())"
            )
            with tempfile.NamedTemporaryFile(suffix=".dtb", delete=False) as tmp:
                tmp.write(dtb)
                tmp_path = tmp.name
            out = subprocess.run([str(venv / "bin" / "python"), "-c", script, tmp_path],
                                 check=True, capture_output=True, text=True)
            Path(tmp_path).unlink(missing_ok=True)
            return out.stdout
    return fdt.parse_dtb(dtb).to_dts()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--dtb", required=True, type=Path)
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--report", required=True, type=Path)
    args = ap.parse_args()
    blob = args.dtb.read_bytes()
    fmt, dtbs = split_dtbs(blob)
    if not dtbs:
        raise SystemExit(f"no FDT blobs found in {args.dtb}")
    use_dtc = shutil.which("dtc") is not None
    chunks = []
    for i, dtb in enumerate(dtbs):
        text = decompile_with_dtc(dtb, i) if use_dtc else decompile_with_fdt(dtb, i)
        chunks.append(f"/* FIRMWARE DTB {i}: {fmt}, {len(dtb)} bytes, decompiler={'dtc' if use_dtc else 'python-fdt STUB'} */\n{text}")
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text("\n".join(chunks) + "\n")
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(json.dumps({
        "format": fmt,
        "dtb_count": len(dtbs),
        "decompiler": "dtc" if use_dtc else "python-fdt==0.3.3 STUB",
        "dtb_sizes": [len(x) for x in dtbs],
        "public_source": "Android libufdt dt_table.h; dtc -I dtb -O dts; Python fdt 0.3.3 fallback",
        "fidelity": "FAITHFUL" if use_dtc else "STUB",
    }, indent=2, sort_keys=True) + "\n")
    print(json.dumps({
        "format": fmt, "dtb_count": len(dtbs),
        "decompiler": "dtc" if use_dtc else "python-fdt STUB",
        "out": str(args.out),
    }, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
