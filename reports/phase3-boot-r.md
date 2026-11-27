# selene-vm Phase 3 boot report

- generation: `r`
- status: `SKIP`
- fidelity: `UNSUPPORTED`
- provenance: `TODO(verify)`
- failure classification: `SKIP`
- failure detail: SKIP: missing host tools [qemu-system-aarch64, fastboot, adb]; missing firmware files [vendor_boot.img if any, vbmeta, super/lpdump output, system.img or GSI system.img, qemu-system-aarch64, dtc, virtual GPT disk (/home/runner/work/selene-vm/selene-vm/crates/selene-vm/../../disk.base.img)]
- missing tools: qemu-system-aarch64, fastboot, adb
- missing files: vendor_boot.img if any, vbmeta, super/lpdump output, system.img or GSI system.img, qemu-system-aarch64, dtc, virtual GPT disk (/home/runner/work/selene-vm/selene-vm/crates/selene-vm/../../disk.base.img)

## Timeline
- `kernel started`: NOT_REACHED — NOT_REACHED
- `first init`: NOT_REACHED — NOT_REACHED
- `mounts done`: NOT_REACHED — NOT_REACHED
- `zygote`: NOT_REACHED — NOT_REACHED
- `boot completed`: NOT_REACHED — NOT_REACHED
- `first fatal`: NOT_REACHED — NOT_REACHED

## AVC denial groups
- none

## Last 50 relevant log lines
- none (SKIP or empty serial.log)

## Notes
- SKIP is not PASS: no kernel was started, no init log was printed, and no ADB property was read
- SKIP: missing host tools [qemu-system-aarch64, fastboot, adb]; missing firmware files [vendor_boot.img if any, vbmeta, super/lpdump output, system.img or GSI system.img, qemu-system-aarch64, dtc, virtual GPT disk (/home/runner/work/selene-vm/selene-vm/crates/selene-vm/../../disk.base.img)]
