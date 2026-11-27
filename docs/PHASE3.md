# Phase 3 — QEMU boot (UNSUPPORTED scaffolding)

**Status:** `UNSUPPORTED`. Phase 2 is delivered on this branch (AOSP fastboot
TCP, virtual flashing, slot handling, and the fail-closed scatter boundary),
but `crates/selene-qemu/src/lib.rs` still only reports
`PhaseStatus::Unsupported`. `selene-dt` can trim a **real** DTS into a
QEMU-friendly DTS, but the generator fails closed without one and the
substitutes are explicitly `SPEC`/`STUB`, not bootable hardware facts.

## Intended scope (not built)

- Launch `qemu-system-aarch64 -M virt` with the trimmed DTS, a verified
  kernel/boot.img, and the virtual block device.
- Wire QEMU `virt` GICv3, ARM generic timer, PL011 UART, virtio-mmio, and
  PSCI — all labelled `SPEC` in `selene-dt` today.
- Feed the Phase 1 overlay disk as a block device; optionally expose QMP and
  serial logging under the device state directory.
- Boot conformance tests that **SKIP** while `qemu-system-aarch64`, `dtc`,
  `unpack_bootimg`, and a real boot.img are absent.

## Blocking inputs

- A real selene DTS/DTB (memory map, IRQs, cmdline, GIC revision, CPU count).
- Verified boot header version, vendor-boot/init-boot layout, ramdisk, and
  Android cmdline keys.
- AVB public keys and rollback policy; real LP metadata for `super`.
- A kernel that boots under QEMU `virt` (not a MediaTek phone kernel with
  unmodelled clocks/PMIC/MSDC).

## Estimate

Rough order-of-magnitude only: **3–5 developer-weeks** after the blocking
inputs exist, plus kernel/DTS bring-up debugging. This is a roadmap estimate,
not implemented behavior.

Do not start Phase 3 until `continue`.
