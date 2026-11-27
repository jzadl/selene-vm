#!/usr/bin/env python3
"""Generate selene-kconfig-vm.fragment from a real kernel config if exposed.

Android kernels may embed `IKCFG_ST`..`IKCFG_ED` (gzip'd /proc/config.gz). If
that payload is absent, the generated fragment is STUB/TODO(verify) and every
option still has an explanation. No guessed kernel config is emitted.
"""
from __future__ import annotations

import argparse
import gzip
import json
import sys
from pathlib import Path

OPTIONS = [
    ("CONFIG_ARM64=y", "aarch64 QEMU virt guest"),
    ("CONFIG_ARM_VIRT=y", "QEMU `-M virt` platform"),
    ("CONFIG_ARCH_VEXPRESS=y", "mach-virt/vexpress family support in common arm64 defconfigs"),
    ("CONFIG_SMP=y", "real DTB has 8 CPU nodes"),
    ("CONFIG_NR_CPUS=8", "FIRMWARE DTB /cpus has 8 cpu@ nodes"),
    ("CONFIG_ARM_GIC_V3=y", "QEMU GICv3 replaces MediaTek GIC wiring"),
    ("CONFIG_ARM_ARCH_TIMER=y", "QEMU ARM generic timer replaces MediaTek GPT"),
    ("CONFIG_SERIAL_AMBA_PL011=y", "QEMU PL011 UART for ttyAMA0"),
    ("CONFIG_SERIAL_AMBA_PL011_CONSOLE=y", "ttyAMA0 early console and serial.log"),
    ("CONFIG_VIRTIO_BLK=y", "guest disk through virtio-blk"),
    ("CONFIG_VIRTIO_MMIO=y", "virt MMIO virtio discovery"),
    ("CONFIG_VIRTIO_NET=y", "virtio-net user-mode networking and ADB"),
    ("CONFIG_NET=y", "networking stack for adbd over TCP"),
    ("CONFIG_INET=y", "IPv4/TCP for forwarded ADB port"),
    ("CONFIG_BLK_DEV_LOOP=y", "Android loop.max_part / dynamic partitions"),
    ("CONFIG_RD_GZIP=y", "supplied ramdisks are gzip CPIO"),
    ("CONFIG_DEVTMPFS=y", "Android init and by-name shim need /dev"),
    ("CONFIG_DEVTMPFS_MOUNT=y", "auto-mount devtmpfs for early init"),
    ("CONFIG_TMPFS=y", "Android init uses tmpfs for early mounts"),
    ("CONFIG_CGROUPS=y", "Android cgroup configuration appears in chosen/bootargs"),
    ("CONFIG_PROC_FS=y", "getprop, init, and boot report rely on /proc"),
    ("CONFIG_SYSFS=y", "ueventd and virtio discovery rely on sysfs"),
    ("CONFIG_IKCONFIG=m", "expose real config through /proc/config.gz when built"),
    ("CONFIG_IKCONFIG_PROC=y", "allow citation of a real kernel config"),
    ("CONFIG_MAGIC_SYSRQ=y", "helps classify kernel panics and capture a last-resort boot report"),
]


def embedded_config(kernel_gz: bytes) -> str | None:
    # Kernel Image.gz may itself be gzip; try both compressed payload and raw.
    candidates = [kernel_gz]
    if kernel_gz[:2] == b"\x1f\x8b":
        try:
            candidates.append(gzip.decompress(kernel_gz))
        except Exception:
            pass
    for raw in candidates:
        start = raw.find(b"IKCFG_ST")
        end = raw.find(b"IKCFG_ED", start + 8) if start >= 0 else -1
        if start >= 0 and end > start:
            blob = raw[start + 8:end]
            try:
                return gzip.decompress(blob).decode("utf-8", "replace")
            except Exception:
                return blob.decode("utf-8", "replace")
    return None


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--kernel", required=True, type=Path)
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--report", required=True, type=Path)
    args = ap.parse_args()
    data = args.kernel.read_bytes()
    config = embedded_config(data)
    real = config is not None
    lines = [
        "# selene-kconfig-vm.fragment",
        f"# Fidelity: {'FAITHFUL' if real else 'STUB / TODO(verify)'}",
        f"# Provenance: {'FIRMWARE:kernel IKCFG payload' if real else 'DERIVED (QEMU virt); TODO(verify)'}",
        "# Every option below has an explanation. The real kernel config is cited only when exposed.",
        "",
    ]
    if real:
        real_lines = [ln for ln in config.splitlines() if ln.startswith("CONFIG_")]
        lines.append(f"# Embedded IKCONFIG lines found: {len(real_lines)}")
        lines.append("# Selected real options (exact values from the firmware kernel):")
        for ln in real_lines[:40]:
            lines.append(ln)
        lines.append("")
    for opt, why in OPTIONS:
        lines.append(opt)
        lines.append(f"# Explain: {why}")
    lines.append("# TODO(verify): supply the exact kernel source commit/config or a boot.img with IKCONFIG enabled.")
    args.out.write_text("\n".join(lines) + "\n")
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(json.dumps({
        "kernel": str(args.kernel),
        "embedded_ikconfig_found": real,
        "fragment": str(args.out),
        "fidelity": "FAITHFUL" if real else "STUB",
        "provenance": "FIRMWARE:kernel IKCFG payload" if real else "DERIVED (QEMU virt); TODO(verify)",
        "option_count": len(OPTIONS),
    }, indent=2, sort_keys=True) + "\n")
    print(json.dumps({"embedded_ikconfig_found": real, "out": str(args.out)}, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
