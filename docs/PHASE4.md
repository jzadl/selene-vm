# Phase 4 — MSDC, MMIO trace, BROM state machine, boot modes (STUB)

**Status:** `STUB`. Phase 4 adds pure-function models for MSDC, MMIO tracing,
BROM state machine, and boot-mode selection. No QEMU binary is built in CI;
the `selene` machine model is a patch (Step 2) that must be built manually.

## 3a. MSDC `mediatek,msdc` at `0x11230000`

**Module:** `crates/selene-qemu/src/msdc.rs`

- **Address:** `0x11230000` size `0x10000` (DTB `msdc@11230000`).
- **IRQ:** SPI 100, level-triggered (`<0 0x64 8>`).
- **Compatible:** `mediatek,msdc`.
- **Register map:** From Linux `mtk-sd.c` (kernel 4.19). First 32 registers
  modelled; full map is TODO(verify).
- **eMMC model:** STUB. `emmc_init_sequence()` returns zero writes (no real
  timing). HS200/HS400 modes are TODO(verify).
- **Virtio shortcut check:** `virtio_shortcut_check(has_msdc, uses_virtio)`
  warns when kernel expects MSDC but QEMU provides virtio-blk. The selene
  kernel will not mount `/system` from virtio-blk; MSDC must be modelled.

**Fidelity:** STUB. **Provenance:** DERIVED (Linux mtk-sd.c + DTB).

## 3b. MMIO trace hardening/generator

**Module:** `crates/selene-qemu/src/mmio.rs`

- **Trace recorder:** `MmioTrace` records `(addr, size, is_write, value)`.
- **Generator:** `generate_trace_events()` produces QEMU `-trace` event lines.
- **Hardening:** `hardening_violations(regions)` checks for out-of-region
  accesses and unaligned accesses.

**Fidelity:** STUB. **Provenance:** DERIVED (QEMU trace events).

## 3c. `selene-brom` transport-independent state machine

**Module:** `crates/selene-brom/src/state.rs`

- **Source:** `bkerler/mtkclient` commit `f591dcffa90684ea6e6973c373dd06a8a0a5c640`.
- **States:** Idle, Handshake, DaLoad, DaReady, Flash, Done, Error.
- **Events:** Start, HandshakeOk/Fail, DaLoaded/Fail, FlashStart/Done, Reset.
- **Transitions:** Pure function `transition(state, event) -> Option<state>`.
- **Machine:** `BromMachine` with `step(event)`.

Real USB transport, DA loading, and hardware-in-the-loop remain UNSUPPORTED.

**Fidelity:** STUB. **Provenance:** DERIVED (mtkclient vocabulary).

## 3d. Preloader/LK boot-mode pure functions

**Module:** `crates/selene-brom/src/bootmode.rs`

- **Modes:** Normal, Recovery, Fastboot, Edl, Brom, Preloader.
- **Functions:** `detect_boot_mode(s)`, `select_boot_mode(target)`.
- Pure functions, no I/O.

**Fidelity:** STUB. **Provenance:** DERIVED (mtkclient vocabulary).

## 3e. Conformance + limits table

### Host-tool conformance matrix

| Tool | Test | SKIP if absent |
|------|------|----------------|
| `fastboot` | `crates/selene-vm/tests/fake_tools.rs` | Yes |
| `adb` | `crates/selene-vm/tests/fake_tools.rs` | Yes |
| `qemu-system-aarch64` | `crates/selene-vm/tests/fake_tools.rs` | Yes |
| `dtc` | `crates/selene-vm/tests/fake_tools.rs` | Yes |
| `mtkclient` | `crates/selene-vm/tests/fake_tools.rs` | Yes |
| `7z` | `crates/selene-vm/tests/fake_tools.rs` | Yes |

### Limits table

| Feature | Fidelity | Provenance | Notes |
|---------|----------|------------|-------|
| MSDC register map | STUB | DERIVED (mtk-sd.c) | First 32 regs only |
| eMMC HS200/HS400 | TODO(verify) | — | No timing model |
| MMIO trace | STUB | DERIVED (QEMU) | No real hardware |
| BROM state machine | STUB | DERIVED (mtkclient) | No USB transport |
| BROM DA loading | UNSUPPORTED | — | Needs real DA payload |
| Boot-mode selection | STUB | DERIVED (mtkclient) | Pure functions only |
| QEMU `selene` machine | STUB | DERIVED (virt.c) | Patch, not built in CI |
| SMC/Picachu/SSPM | STUB | DERIVED | No EL3 firmware |
| `orig_dram_info` | STUB | DERIVED | Injected by QEMU |

### Golden-image regression set

- REF-DUMP-1 (`fixtures/selene-getvar-ref1.txt`): VERIFIED (Step 1.4).
- Synthetic STUB scatter fixture: STUB (Phase 2).
- No other golden images. Real firmware images are gitignored.

## Blocking inputs

- QEMU 11.1.3 tarball + patch build (manual, not CI).
- Real `super.img` for LP metadata (gitignored).
- Linux host with full toolchain for QEMU build.

## Estimate

Phase 4 STUB models: **done** (this document). QEMU build and real hardware
validation: **1–2 developer-weeks** (manual).
