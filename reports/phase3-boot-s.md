# selene-vm Phase 3 boot report

- generation: `s`
- status: `FAIL`
- fidelity: `FAITHFUL`
- provenance: `FIRMWARE:s (serial.log)`
- failure classification: `UNKNOWN`
- failure detail: no decisive fatal marker; inspect last 50 relevant lines
- missing tools: none
- missing files: none

## Timeline
- `kernel started`: NOT_REACHED — NOT_REACHED
- `first init`: NOT_REACHED — NOT_REACHED
- `mounts done`: NOT_REACHED — NOT_REACHED
- `zygote`: NOT_REACHED — NOT_REACHED
- `boot completed`: NOT_REACHED — NOT_REACHED
- `first fatal`: REACHED — no decisive fatal marker; inspect last 50 relevant lines

## AVC denial groups
- none

## Last 50 relevant log lines
- none (SKIP or empty serial.log)

## Notes
- QEMU virt hardware and init services are STUB/SPEC; only payload bytes are EXACT firmware
- QEMU run reached --timeout-secs 3600 and was terminated cleanly
