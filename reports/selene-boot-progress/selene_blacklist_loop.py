#!/usr/bin/env python3
import os
import re
import subprocess
import sys
from pathlib import Path

S = Path("/private/var/folders/5p/1rlynysx37n32_x4f7_m4vnw0000gn/T/opencode")
W = S / "lineage24/flash-test/gui"
Q = S / "qemu-src/qemu-11.1.3/build-selene/qemu-system-aarch64"
LOG = S / "selene-blacklist-loop-serial.log"
SUMMARY = S / "selene-blacklist-loop-summary.txt"

blacklist = [
    "BTIF_init",
    "scp_init",
    "mtk_sleep_init",
    "mt65xx_leds_init",
]
FORBIDDEN = {
    "param_sysfs_init",
    "do_one_initcall",
    "do_initcall_level",
    "do_basic_setup",
    "kernel_init_freeable",
    "kernel_init",
    "ret_from_fork",
}
MAX_ITERS = int(sys.argv[1]) if len(sys.argv) > 1 else 12
TIMEOUT = 75

summary_lines = []


def parse_fail(lines):
    panics = [i for i, l in enumerate(lines) if "Kernel panic" in l]
    if not panics:
        return None, "no Kernel panic"
    p = panics[-1]
    traces = [i for i in range(p) if "Call trace:" in lines[i]]
    if not traces:
        return None, f"panic at line {p + 1}, no Call trace"
    j = traces[-1]
    prev = None
    for raw in lines[j + 1:p]:
        s = re.sub(r"^\[[^\]]*\]\s*", "", raw).strip()
        if not s:
            continue
        name = s.split()[0].split("+", 1)[0]
        if name.startswith("do_one_initcall"):
            if prev is None:
                return None, "do_one_initcall has no predecessor"
            return prev, panics[-1]
        prev = name
    return None, "do_one_initcall not found in last trace"


def panic_excerpt(lines):
    panics = [i for i, l in enumerate(lines) if "Kernel panic" in l]
    if not panics:
        return ""
    p = panics[-1]
    return "\n".join(lines[p:p + 6])


for iteration in range(1, MAX_ITERS + 1):
    bl = ",".join(blacklist)
    append = (
        "nokaslr initcall_debug ignore_loglevel loglevel=8 "
        f"initcall_blacklist={bl} cgroup_disable=pressure "
        "earlycon=uart8250,mmio32,0x11002000 console=ttyS0,921600n1 "
        "root=/dev/ram init=/system/bin/init androidboot.selinux=permissive "
        "bootopt=64S3,32N2,64N2 buildvariant=user"
    )
    cmd = [
        str(Q), "-M", "selene", "-cpu", "cortex-a76", "-accel", "tcg",
        "-smp", "4", "-m", "1024", "-no-reboot",
        "-kernel", str(W / "payloads/kernel.img"),
        "-initrd", str(W / "payloads/ramdisk.cpio.gz"),
        "-append", append,
        "-serial", f"file:{LOG}",
        "-display", "none", "-nographic", "-nodefaults", "-monitor", "none",
    ]
    try:
        LOG.unlink()
    except FileNotFoundError:
        pass
    print(f"[iter {iteration}] blacklist={bl}", flush=True)
    proc = subprocess.run(cmd, timeout=TIMEOUT, stdout=subprocess.DEVNULL,
                          stderr=subprocess.PIPE, text=True, errors="replace")
    lines = LOG.read_text(errors="replace").splitlines() if LOG.exists() else []
    text = "\n".join(lines)
    stderr = (proc.stderr or "").strip()
    rc = proc.returncode

    summary_lines.append(f"=== iteration {iteration} ===")
    summary_lines.append(f"blacklist: {bl}")
    summary_lines.append(f"qemu rc: {rc} (timeout marker=-9 if killed)")
    if stderr:
        summary_lines.append("qemu stderr: " + stderr[:1000])

    success_markers = [
        "Freeing unused kernel memory",
        "Run /init as init process",
        "init: starting service",
        "Android init",
    ]
    found_markers = [m for m in success_markers if m in text]
    if found_markers:
        msg = "SUCCESS MARKERS: " + ", ".join(found_markers)
        print(msg, flush=True)
        summary_lines.append(msg)
        break

    func, where = parse_fail(lines)
    summary_lines.append("parse_fail: " + repr((func, where)))
    if func is None:
        msg = f"STOP: cannot identify next initcall: {where}"
        print(msg, flush=True)
        summary_lines.append(msg)
        summary_lines.append(panic_excerpt(lines))
        break
    if func in blacklist:
        msg = f"STOP: {func} already blacklisted; panic may not be initcall-driven"
        print(msg, flush=True)
        summary_lines.append(msg)
        summary_lines.append(panic_excerpt(lines))
        break
    if func in FORBIDDEN or func.startswith("__") or func.endswith("_initcall"):
        msg = f"STOP: refusing to blacklist core/forbidden symbol {func}"
        print(msg, flush=True)
        summary_lines.append(msg)
        summary_lines.append(panic_excerpt(lines))
        break
    print(f"[iter {iteration}] next fatal initcall: {func}", flush=True)
    summary_lines.append(f"next fatal initcall: {func}")
    blacklist.append(func)
    SUMMARY.write_text("\n".join(summary_lines) + "\n")
else:
    summary_lines.append("STOP: max iterations reached")
    SUMMARY.write_text("\n".join(summary_lines) + "\n")

print("FINAL_BLACKLIST=" + ",".join(blacklist), flush=True)
print(f"SUMMARY={SUMMARY}", flush=True)
print(f"LOG={LOG}", flush=True)
