# Selene VM boot progress (checkpoint before macOS 26 update)

This document records the exact reproducible state of the current work. It is
not a claim that a full LineageOS GUI boots: the real, unmodified ROM kernel
does boot under the prototype `selene` QEMU machine, reaches Android
userspace, and runs the bundled OrangeFox recovery, but the LineageOS system
UI has not been reached yet.

## Host limitation

This host is macOS/x86_64. The installed QEMU exposes only `tcg` acceleration;
`-accel hvf` and `-accel kvm` fail explicitly on this host. The CLI still
supports `--accel auto|tcg|kvm|hvf`, but `auto` currently means TCG emulation,
not hardware acceleration. This must be reported honestly, never silently
reported as `PASS`.

## Required QEMU build

The unmodified QEMU 11.1.3 tarball was patched with a prototype `selene`
machine derived from `hw/arm/virt.c`. The current working binary is:

```text
/private/var/folders/5p/1rlynysx37n32_x4f7_m4vnw0000gn/T/opencode/qemu-src/qemu-11.1.3/build-selene/qemu-system-aarch64
```

The reproducible patch lives in:

```text
qemu/patches/0001-selene-machine-model.patch
```

It was regenerated against pristine QEMU 11.1.3 and currently touches:

```text
hw/arm/virt.c
target/arm/cpu.h
target/arm/cpu.c
target/arm/helper.c
target/arm/tcg/op_helper.c
```

Rebuild command:

```sh
cd /private/var/folders/5p/1rlynysx37n32_x4f7_m4vnw0000gn/T/opencode/qemu-src/qemu-11.1.3/build-selene
ninja -j8 qemu-system-aarch64
```

Configure used originally:

```sh
MESON=meson-3.14 ../configure \
  --target-list=aarch64-softmmu \
  --disable-kvm --disable-hvf --enable-tcg --enable-cocoa
```

The Rust repo is wired for `--machine selene`; without the patched QEMU binary
the boot path must report `SKIP`, not success. `cargo check -p selene-qemu -p
selene-vm` passes after the last cleanup.

## Flashing state

The supplied unmodified LineageOS 24 ROM was flashed into a temporary virtual
GPT device with the repo flash pipeline:

```text
15 flashed, 4 erased, 0 skipped
```

Post-flash plan check with `--generation s --plan-only` reported `READY`:
boot/vbmeta/super present, AVB0 parsed, CoW disk exported, DTB decompile
passed.

Use these payload paths, not a duplicated `gui/gui` path:

```text
S=/private/var/folders/5p/1rlynysx37n32_x4f7_m4vnw0000gn/T/opencode
W=$S/lineage24/flash-test/gui
$W/payloads/kernel.img
$W/payloads/ramdisk.cpio.gz
```

## Current working boot command shape

```sh
S=/private/var/folders/5p/1rlynysx37n32_x4f7_m4vnw0000gn/T/opencode
W=$S/lineage24/flash-test/gui
Q=$S/qemu-src/qemu-11.1.3/build-selene/qemu-system-aarch64

"$Q" -M selene -cpu cortex-a76 -accel tcg -smp 4 -m 1024 \
  -no-reboot \
  -kernel "$W/payloads/kernel.img" \
  -initrd "$W/payloads/ramdisk.cpio.gz" \
  -append 'nokaslr initcall_debug ignore_loglevel loglevel=8 initcall_blacklist=BTIF_init,scp_init,mtk_sleep_init,mt65xx_leds_init,log_store_late_init cgroup_disable=pressure earlycon=uart8250,mmio32,0x11002000 console=ttyS0,921600n1 root=/dev/ram init=/system/bin/init androidboot.selinux=permissive bootopt=64S3,32N2,64N2 buildvariant=user' \
  -serial file:"$S/<log>.log" \
  -display none -nographic -nodefaults -monitor none
```

`nokaslr` is only for deterministic debugging; KASLR/KPTI was not the root
cause. Do not boot with `-m 1046499328`; it fails with a memory allocation
error. Use `-m 1024`.

## Proven progress

The real ROM kernel boots:

```text
Linux version 4.19.325-cip136-st20-dieD
Machine model: MT6768 (selene)
GICv3 at 0x0c000000, redistributors at 0x0c040000
SMP: Brought up 1 node, 4 CPUs
```

Console reaches `ttyS0` through the MTK 16550-compatible UART model. SSPM
reaches `SSPM platform service is ready`.

Several early crashes were fixed in the QEMU machine model:

- `dt_scan_dram_info`: inject raw 72-byte little-endian `orig_dram_info` via
  `arm_boot_info.modify_dtb`.
- Picachu/EEM abort: zero-filled STUB region at `0x1100b000-0x1100bfff`.
- `mtk8250_probe`: `0x1000` UART container plus `selene.uart-ext-stub` above
  QEMU's `0x20` decode window.
- SMC `0xc200050b` (`MTK_SIP_EMIMPU_CONTROL`) and `0xffffffffb400000d`
  (OP-TEE/SOTER range): accept `0xc2xxxxxx` MediaTek SiP and `0xb4xxxxxx`
  OP-TEE/SOTER SMCs, returning `x0..x3 = 0`.

The SMC acceptance is an explicit firmware-contract STUB: there is no EL3
TF-A/OP-TEE firmware in this machine. It is not a claim of real secure-world
emulation. All QEMU STUB regions and SMC handling must keep explicit
`STUB`/unsupported labels in comments and reports.

## Latest verified boot result

With the blacklist
`BTIF_init,scp_init,mtk_sleep_init,mt65xx_leds_init,log_store_late_init`, the
kernel reaches real Android userspace:

```text
Freeing unused kernel memory: 1088K
Run /init as init process
init: init first stage started!
init: init second stage started!
init: starting service 'recovery'...
```

The log is:

```text
/private/var/folders/5p/1rlynysx37n32_x4f7_m4vnw0000gn/T/opencode/selene-blacklist-loop-serial.log
```

Durable copies were saved inside the repo, so the evidence survives a macOS
update:

```text
reports/selene-boot-progress/android-init-recovery-serial.log
reports/selene-boot-progress/blacklist-loop-summary.txt
reports/selene-boot-progress/selene_blacklist_loop.py
reports/selene-boot-progress/mt65xx-leds-panic-serial.log
reports/selene-boot-progress/mt65xx-leds-first-panic.log
reports/selene-boot-progress/spm-dram-check-panic.log
```

The orchestration script and summary are also still in the temp directory:

```text
/private/var/folders/5p/1rlynysx37n32_x4f7_m4vnw0000gn/T/opencode/selene_blacklist_loop.py
/private/var/folders/5p/1rlynysx37n32_x4f7_m4vnw0000gn/T/opencode/selene-blacklist-loop-summary.txt
```

Important: the supplied Lineage ROM's `boot.img` contains an OrangeFox
recovery ramdisk (`boot [dieD 4.19 kernel + OrangeFox recovery]` in the ROM's
own `flash_all.sh`). The init log confirms `First stage mount skipped
(recovery mode)`, `/init.recovery.usb.rc`, `ro.orangefox.*`, and repeated
`starting service 'recovery'`. This is real Android userspace on the real ROM
kernel, but it is **recovery**, not the LineageOS system UI. No QEMU window was
opened for this result; `--gpu` remains a SPEC stand-in.

## Initcall blacklist state

The current supported cmdline uses:

```text
initcall_blacklist=BTIF_init,scp_init,mtk_sleep_init,mt65xx_leds_init,log_store_late_init
```

These are kernel cmdline choices, not kernel patches:

- `BTIF_init`: blacklisted because it crashes before later vendor initcalls.
- `scp_init`: blacklisted because it loops forever with
  `[scp_dvfs]: SCP dvfs driver init fail`.
- `mtk_sleep_init`: blacklisted because it panics in
  `spm_do_dram_config_check`.
- `mt65xx_leds_init`: blacklisted because it panics in `simple_strtol` via
  `get_cust_led_dtsi` and `mt_get_cust_led_list`.
- `log_store_late_init`: blacklisted because it panics in `set_boot_phase` via
  `log_store_late_init`.

Earlier traces were:

```text
pc : simple_strtol+0x2c/0x134
lr : get_cust_led_dtsi+0x70/0x368
mt_get_cust_led_list+0x10/0x1c
mt65xx_leds_probe+0x28/0x294
mt65xx_leds_init+0x2c/0x4c
do_one_initcall+0xc4/0x2a0
```

```text
pc : set_boot_phase+0x34/0x280
lr : log_store_late_init+0x24/0x26c
do_one_initcall+0xc4/0x2a0
```

After `log_store_late_init`, no further kernel panic was observed; the loop
stopped only because QEMU kept running past the 75-second timeout while
recovery repeatedly restarted.

### Critical warning

Do **not** add `param_sysfs_init` to the blacklist. With it blacklisted,
`module_kset` stays NULL and HID drivers panic in
`module_add_driver`/`kset_find_obj`/`_raw_spin_lock`. The warning
`sysfs: cannot create duplicate filename '/module/tee/version'` is non-fatal.

## Parser recipe for the next fatal initcall

When a new panic appears, parse the last `Kernel panic` block, not an earlier
warning trace. Strip `[timestamp]`, find the last `Call trace:` before that
panic, and take the function immediately before `do_one_initcall`. Example
Python:

```python
import re, sys
lines = open(sys.argv[1], errors='replace').read().splitlines()
p = max(i for i, l in enumerate(lines) if 'Kernel panic' in l)
j = max(i for i in range(p) if 'Call trace:' in lines[i])
prev = ''
for l in lines[j + 1:p]:
    s = re.sub(r'^\[[^\]]*\]\s*', '', l).strip()
    if not s:
        continue
    if s.startswith('do_one_initcall'):
        print(prev.split('+')[0])
        break
    prev = s.split()[0]
```

Use this only as a debugging aid; any resulting blacklist must be recorded
explicitly in notes/reports.

## Real DTB values

```text
RAM:             0x40000000 size 0x3e605000
GIC:             0x0c000000 size 0x40000
GIC redistribs:  0x0c040000 size 0x200000
UART:            0x11002000 IRQ <0 0x70 8>
MSDC:            0x11230000 IRQ <0 0x64 8>
DSI:             0x14014000
Mali:            0x13040000
SSPM:            node sspm@10440000
SSPM IRQs:       <0 0xd7 4>, <0 0xda 4>, <0 0xdb 4>, <0 0xdc 4>, <0 0xdd 4>, <0 0xde 4>
SSPM reserved:   0x50000000 size 0x510000, no-map, key mediatek,reserve-memory-sspm_share
```

`qemu_fdt_setprop_sized_cells()` takes `(ncells, value)` pairs; do not manually
split high/low cells.

## Still blocked / not yet real

- Android `init:`/`Run /init`/`Freeing unused kernel memory` **is reached**;
  what is not reached is the LineageOS system UI. The guest currently boots
  the ROM's bundled OrangeFox recovery ramdisk.
- Storage is not modelled: the kernel expects `mediatek,msdc` at
  `0x11230000` IRQ `<0 0x64 8>`; it is absent. Consequently `/system` from
  `super` is not mounted and normal Lineage first-stage mount is skipped.
- Display is not modelled: the kernel uses `mediatek,mtkfb`, expects
  LK-initialized DDP/DSI/SMI/M4U/GCE/clocks and `atag,videolfb*`; no
  `simplefb`.
- Virtio/PCI devices from `virt` are invisible to this ROM kernel; no
  virtio or PL011 console driver is used by the ROM.
- No visible QEMU window should be opened until real guest display evidence
  exists. The current recovery run reaches Android userspace over serial but
  has no `/dev/graphics/fb0` evidence. `--gpu` remains a SPEC virtio
  framebuffer stand-in, not a real selene display.
- Native hardware acceleration is unavailable on this host; only TCG is
  available.

## Resume checklist

1. Verify patched QEMU binary exists and `-M help` lists `selene`.
2. Rebuild QEMU if needed; regenerate the patch only if QEMU sources changed.
3. Run `cargo check -p selene-qemu -p selene-vm`.
4. Boot with
   `initcall_blacklist=BTIF_init,scp_init,mtk_sleep_init,mt65xx_leds_init,log_store_late_init`.
5. Parse the last panic correctly and add the next explicit blacklist, if any.
6. Android `init:` is already reached; next goal is normal (non-recovery)
   first-stage mount of `/system` from `super`.
7. Implement `mediatek,msdc` and real framebuffer evidence before opening a
   visible QEMU window.
