# Recovery Boot with Real Selene Kernel

**Status:** Recovery boots to `init` (opencode log). Android UI blocked on MSDC/display.

## Real Kernel, No Patches

The selene kernel (`4.19.325-cip136`) is **unmodified**. The QEMU `selene`
machine adapts to the kernel, not vice versa. No kernel source is patched.
No GKI is used. The boot.img from `FIRMWARE:s` or `FIRMWARE:l24` is loaded
as-is.

## Build QEMU

```sh
scripts/build-qemu.sh
# Output: build/qemu-selene/qemu-11.1.3/build-selene/qemu-system-aarch64
build/qemu-selene/qemu-11.1.3/build-selene/qemu-system-aarch64 -M help | grep selene
```

If the toolchain is missing, the script SKIPs (exit 0). QEMU is not built in CI.

## Flash LineageOS 24 ROM

```sh
# Extract ROM (7z required, SKIP if absent)
selene-vm flash <rom.7z> --device selene --kaeru

# Or via real fastboot (SKIP if fastboot absent)
selene-vm fastboot serve --device selene --listen 127.0.0.1:5554 &
selene-vm flash-fastboot <rom.7z> --server 127.0.0.1:5554 --kaeru
```

Expected: `15 flashed, 4 erased, 0 skipped` (opencode REPORTED, not VERIFIED).

## Boot Recovery (Real Kernel)

```sh
selene-vm boot --generation l24 --machine selene --accel auto \
  --device selene --mode recovery --kernel-only --headless
```

Or directly with QEMU:

```sh
Q=build/qemu-selene/qemu-11.1.3/build-selene/qemu-system-aarch64
W=/tmp/selene-qemu-l24/payloads

"$Q" -M selene -cpu cortex-a76 -accel tcg,thread=multi -smp 4 -m 1024 \
  -no-reboot \
  -kernel "$W/kernel.img" \
  -initrd "$W/ramdisk.cpio.gz" \
  -append 'nokaslr initcall_debug ignore_loglevel loglevel=8 initcall_blacklist=BTIF_init,scp_init,mtk_sleep_init,mt65xx_leds_init,log_store_late_init cgroup_disable=pressure earlycon=uart8250,mmio32,0x11002000 console=ttyS0,921600n1 root=/dev/ram init=/system/bin/init androidboot.selinux=permissive bootopt=64S3,32N2,64N2 buildvariant=user' \
  -serial file:serial.log \
  -display none -nographic -nodefaults -monitor none
```

Expected serial log (opencode REPORTED):

```text
Linux version 4.19.325-cip136-st20-dieD
Machine model: MT6768 (selene)
Freeing unused kernel memory: 1088K
Run /init as init process
init: init first stage started!
init: init second stage started!
init: starting service 'recovery'...
```

This is **recovery** (OrangeFox), not Android UI. No QEMU window is opened
(no framebuffer evidence). `--gpu` remains a SPEC stand-in.

## Android UI: Blocked

Android UI requires:

1. **MSDC storage** (`mediatek,msdc` at `0x11230000`): kernel mounts `/system`
   from `super`. Currently absent; virtio-blk is invisible to the ROM kernel.
   See `crates/selene-qemu/src/msdc.rs` (STUB register map).
2. **Display** (`mediatek,mtkfb`, DSI, SMI, M4U, GCE, clocks, `atag,videolfb*`):
   kernel expects LK-initialized display. No `simplefb`. No framebuffer
   evidence. Do not open a QEMU window.

Until MSDC and display are modelled, Android UI is **UNSUPPORTED**.

## Real BROM: UNSUPPORTED

Real MediaTek BROM/preloader handshake, DA loading, USB transport, and
hardware-in-the-loop remain UNSUPPORTED. The `selene-brom` crate provides
a transport-independent state machine (`crates/selene-brom/src/state.rs`)
and boot-mode pure functions (`crates/selene-brom/src/bootmode.rs`), but
no USB IDs, BROM registers, hwcode, DA payload, or hardware addresses are
copied. Real BROM needs verified USB traces, `preloader.bin`, and `lk.img`.

## Initcall Blacklist (WORKAROUNDs)

These are kernel cmdline choices, not kernel patches. They hide missing
hardware (SCP, BTIF, LEDs, log store):

```text
initcall_blacklist=BTIF_init,scp_init,mtk_sleep_init,mt65xx_leds_init,log_store_late_init
```

**Critical warning:** Do NOT add `param_sysfs_init` to the blacklist. It
breaks `module_kset` and causes HID panics.

## QEMU Machine: `selene`

Derived from `hw/arm/virt.c` (QEMU 11.1.3). Addresses from real DTB:

| Component | Address | DTB |
|-----------|---------|-----|
| RAM | `0x40000000` size `0x3e605000` | `/memory` |
| GIC distributor | `0x0c000000` size `0x40000` | `gic-v3` |
| GIC redistributors | `0x0c040000` size `0x200000` | `gic-v3` (FIXED from `0x0c400000`) |
| UART | `0x11002000` IRQ `<0 0x70 8>` | `serial@11002000` |
| MSDC | `0x11230000` IRQ `<0 0x64 8>` | `msdc@11230000` (not modelled) |

STUBs: SMC `0xc2xxxxxx`/`0xb4xxxxxx` return 0, Picachu/EEM at `0x1100b000`
zero-filled, SSPM tags published, `orig_dram_info` 72B injected.

Patch: `qemu/patches/0001-selene-machine-model.patch` (709 lines).
Build: `scripts/build-qemu.sh`.
