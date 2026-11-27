# selene-vm Phase 3 boot report

- generation: `s`
- status: `FAIL`
- fidelity: `FAITHFUL`
- provenance: `FIRMWARE:s (serial.log)`
- failure classification: `KERNEL_PANIC`
- failure detail: kernel panic / fatal exception found in serial log
- missing tools: none
- missing files: none

## Timeline
- `kernel started`: REACHED — [    0.000000] Booting Linux on physical CPU 0x0
- `first init`: REACHED — [    0.412000] init: init first stage started!
- `mounts done`: REACHED — [    0.510000] init: mount_all returned
- `zygote`: NOT_REACHED — NOT_REACHED
- `boot completed`: NOT_REACHED — NOT_REACHED
- `first fatal`: REACHED — kernel panic / fatal exception found in serial log

## AVC denial groups
- u:r:init:s0 -> u:object_r:vendor_file:s0: 2

## Last 50 relevant log lines
[    0.000000] Linux version 5.10.198-android12 (selene-vm STUB serial fixture)
[    0.412000] init: init first stage started!
[    0.510000] init: mount_all returned
[    0.990000] init: failed to mount /dev/block/by-name/vendor: No such file or directory
[    1.010000] avb: vbmeta verification failed for vendor
[    1.020000] avc: denied { read } scontext=u:r:init:s0 tcontext=u:object_r:vendor_file:s0
[    1.030000] avc: denied { open } scontext=u:r:init:s0 tcontext=u:object_r:vendor_file:s0
[    1.040000] Kernel panic - not syncing: Attempted to kill init!
[    1.050000] pstore: console-ramoops-0 captured

## Notes
- QEMU virt hardware and init services are STUB/SPEC; only payload bytes are EXACT firmware
