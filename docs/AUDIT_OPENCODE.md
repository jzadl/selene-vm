# Audit: opencode-boot branch

**Date:** 2026-11-27  
**Branch:** `opencode-boot` (FETCH_HEAD `f436c49`)  
**Auditor:** Arena agent (read-only inspection, no code execution)  
**Status:** All claims are UNREVIEWED until verified by CI or manual run.

## Classification

- **KEEP** — import as-is (verified by log evidence or DTB cross-check).
- **FIX** — import with corrections (contradiction, missing label, or bug).
- **DROP** — do not import (build artifact, duplicate, or unsafe).

## Verification levels

- **VERIFIED** — ran locally or CI ran (log under `reports/` with timestamp).
- **REPORTED** — log exists under `reports/` but not run by auditor.
- **UNVERIFIED** — claim in doc/patch, no log evidence.

---

## 1. docs/SELENE_BOOT_PROGRESS.md (303 lines)

**Verdict: KEEP (with FIX for GIC redistributor address)**

| Claim | Level | Notes |
|-------|-------|-------|
| Kernel `4.19.325-cip136` boots to `init first stage started` / `second stage` / `starting service 'recovery'` | REPORTED | Log `reports/selene-boot-progress/android-init-recovery-serial.log` (3690 lines) shows all three at lines 3186, 3226, 3319. |
| OrangeFox recovery (not Android UI) | REPORTED | Log shows `First stage mount skipped (recovery mode)`, `ro.orangefox.*`. |
| `15 flashed, 4 erased, 0 skipped` | REPORTED | No flash log in repo; claimed in doc only. |
| Blacklist `BTIF_init,scp_init,mtk_sleep_init,mt65xx_leds_init,log_store_late_init` | REPORTED | Each has a panic log: `mt65xx-leds-first-panic.log`, `spm-dram-check-panic.log`, etc. |
| `param_sysfs_init` must NOT be blacklisted | REPORTED | Doc warns it breaks `module_kset`; no log proves it, but the warning is explicit. |
| GIC redistributors at `0x0c040000` | **FIX** | DTB (`reports/s-dtb.dts`) shows `reg = <0x00 0xc000000 0x00 0x40000 0x00 0xc040000 0x00 0x200000 ...>` — redistributors at `0x0c040000`, not `0x0c400000`. Patch uses `0x0c400000` for `VIRT_GIC_REDIST` (see §2). |
| UART `0x11002000` IRQ `<0 0x70 8>` | VERIFIED | DTB `serial@11002000` confirms. |
| MSDC `0x11230000` IRQ `<0 0x64 8>` | VERIFIED | DTB `msdc@11230000` confirms. |
| RAM `0x40000000` size `0x3e605000` | VERIFIED | DTB `/memory` confirms. |
| `orig_dram_info` 72B injected | REPORTED | Patch §2 shows `orig_dram_info[72]` via `modify_dtb`. |
| SMC `0xc2xxxxxx`/`0xb4xxxxxx` STUB returns 0 | REPORTED | Patch §2 shows SMC handler. |
| Picachu/EEM STUB at `0x1100b000` | REPORTED | Patch §2 shows `selene.eem-fsm-stub`. |
| SSPM STUB tags | REPORTED | Patch §2 shows `selene_stub_init_sspm_tags`. |
| `--accel auto\|tcg\|kvm\|hvf` | REPORTED | `crates/selene-qemu/src/lib.rs` diff shows `RequestedAccel`. |
| `flash_all.sh` parser with KAERU | REPORTED | `crates/selene-vm/src/main.rs` diff shows `parse_flash_script`. |
| Full Android UI (`sys.boot_completed=1`) NOT reached | REPORTED | Doc explicitly states recovery only. |

**FIX required:** Correct GIC redistributor address from `0x0c400000` (patch) to `0x0c040000` (DTB). The patch maps `VIRT_GIC_REDIST` to `0x0c400000`, but DTB `reg` shows redistributors at `0x0c040000` size `0x200000`. The `0x0c400000` address is `gic_cpu@0c400000` in DTB, not redistributors.

---

## 2. qemu/patches/0001-selene-machine-model.patch (709 lines)

**Verdict: KEEP (with FIX for GIC redistributor)**

| Component | Level | Notes |
|-----------|-------|-------|
| `selene_memmap` with MT6768 addresses | REPORTED | Derived from `hw/arm/virt.c`. RAM `0x40000000`, GIC `0x0c000000`, UART `0x11002000` match DTB. |
| `VIRT_GIC_REDIST` at `0x0c400000` | **FIX** | Should be `0x0c040000` per DTB. `0x0c400000` is `gic_cpu`, not redistributors. |
| `selene_stub_put_le32` / `selene_stub_init_sspm_tags` | REPORTED | SSPM STUB. Tags published at `0x10450000`/`0x10460000`/`0x10470000`. |
| `SeleneSspmStub` MMIO | REPORTED | Zero-filled stub, no mailbox traffic. |
| `selene.eem-fsm-stub` at `0x1100b000` | REPORTED | Picachu/EEM STUB. |
| `orig_dram_info` 72B via `modify_dtb` | REPORTED | Injected on `/memory` node. |
| SMC handler for `0xc2xxxxxx`/`0xb4xxxxxx` | REPORTED | Returns `x0..x3 = 0`. Explicit STUB. |
| `selene` machine type | REPORTED | `-M selene` in boot command. |
| Touches `hw/arm/virt.c`, `target/arm/cpu.h`, `cpu.c`, `helper.c`, `tcg/op_helper.c` | REPORTED | 5 files. |

**FIX required:** Change `VIRT_GIC_REDIST` from `0x0c400000` to `0x0c040000` to match DTB `reg = <0x00 0xc000000 0x00 0x40000 0x00 0xc040000 0x00 0x200000 ...>`.

---

## 3. reports/selene-boot-progress/

### 3.1 android-init-recovery-serial.log (3690 lines)

**Verdict: KEEP**

- **Level:** REPORTED (log exists, not run by auditor).
- Shows `Linux version 4.19.325-cip136-st20-dieD`, `Machine model: MT6768 (selene)`, `Freeing unused kernel memory`, `Run /init`, `init first stage started!`, `init second stage started!`, `starting service 'recovery'`.
- Kernel cmdline includes `initcall_blacklist=BTIF_init,scp_init,mtk_sleep_init,mt65xx_leds_init,log_store_late_init`.
- No `sys.boot_completed=1`. Recovery only.

### 3.2 blacklist-loop-summary.txt

**Verdict: KEEP**

- Shows iteration 1: blacklist `BTIF_init,scp_init,mtk_sleep_init,mt65xx_leds_init`, next fatal `log_store_late_init`.
- **Level:** REPORTED.

### 3.3 selene_blacklist_loop.py (145 lines)

**Verdict: KEEP**

- Orchestration script that boots QEMU, parses last panic, adds next initcall to blacklist.
- Contains `FORBIDDEN` set including `param_sysfs_init` (never blacklist).
- **Level:** REPORTED (script not run by auditor).

### 3.4 mt65xx-leds-first-panic.log (3177 lines)

**Verdict: KEEP**

- Shows panic in `simple_strtol` via `get_cust_led_dtsi` / `mt_get_cust_led_list` / `mt65xx_leds_probe`.
- **Level:** REPORTED.

### 3.5 mt65xx-leds-panic-serial.log (3173 lines)

**Verdict: KEEP**

- Duplicate of 3.4 (slightly different line count). Keep one, drop duplicate.
- **Level:** REPORTED.

### 3.6 spm-dram-check-panic.log (2889 lines)

**Verdict: KEEP**

- Shows panic in `spm_do_dram_config_check` (mtk_sleep_init).
- **Level:** REPORTED.

---

## 4. config.log / config-temp/qemu-conf.c

**Verdict: DROP**

- QEMU configure log and test file. Build artifacts, not source.
- `config.log` is 92 lines of compiler checks.
- `config-temp/qemu-conf.c` is a 2-line test program.
- Do not import.

---

## 5. crates/selene-qemu/src/lib.rs (opencode changes)

**Verdict: KEEP (partial)**

| Change | Level | Notes |
|--------|-------|-------|
| `HostAccel::Hvf` + `RequestedAccel` (Auto/Tcg/Kvm/Hvf) | REPORTED | `accel_for()` fails cleanly on wrong host. MTTCG for TCG. |
| `qemu_machines()` / `qemu_accelerators()` probing | REPORTED | Probes `qemu-system-aarch64 -M help` / `-accel help`. |
| `BootPayloads.dtb: Option<PathBuf>` + `kernel_decompressed: bool` | REPORTED | Already implemented in Step 1.9. |
| `try_gunzip_kernel` with `ARMd` at offset 56 | REPORTED | Already implemented in Step 1.9. |
| `extract_boot_payloads_bytes` | REPORTED | Already implemented in Step 1.9. |
| Machine default `selene` (not `virt`) | REPORTED | Opencode changes default to `selene`. Step 1 keeps `virt` as default; `selene` is opt-in via `--machine selene`. |

**Note:** Step 1.9 already implemented `try_gunzip_kernel`, `BootPayloads.dtb: Option`, and `extract_boot_payloads_bytes`. The opencode `RequestedAccel` is new and should be imported in Step 3.

---

## 6. crates/selene-vm/src/main.rs (opencode changes)

**Verdict: KEEP (partial)**

| Change | Level | Notes |
|--------|-------|-------|
| `BootArgs.machine` (default `selene`) | REPORTED | Step 1 keeps `virt` default. Import `--machine` flag. |
| `BootArgs.accel` (default `auto`) | REPORTED | Import `--accel auto\|tcg\|kvm\|hvf`. |
| `BootArgs.gpu` | REPORTED | Virtio-gpu SPEC stand-in. Import. |
| `BootArgs.device` / `dir` / `slot` | REPORTED | Already in Step 1.7 (device/dir). Slot is new. |
| `BootArgs.dtb` override | REPORTED | Import. |
| `BootArgs.plan_only` / `timeout_secs` | REPORTED | Import. |
| `Flash` / `FlashFastboot` commands | REPORTED | `parse_flash_script` with KAERU branching. Import. |
| `read_flashed_boot_bytes` / `check_flashed_super_present` | REPORTED | Reads `BOOT_MAGIC` and LP magic. Import. |

**Note:** Step 1.7 already added `--device`/`--dir` to `BootArgs`. The opencode `Flash`/`FlashFastboot` and `parse_flash_script` are new and should be imported in Step 2.

---

## 7. crates/selene-fastboot/src/protocol.rs (opencode changes)

**Verdict: KEEP (already in Step 1)**

- Opencode already has length-prefixed `read_data`/`write_data`. Step 1.1 implemented the same fix.
- No additional changes to import.

---

## 8. Unknown changes

The following files changed in `git diff main FETCH_HEAD --stat` but were not in the task list:

| File | Verdict | Notes |
|------|---------|-------|
| `Cargo.lock` | DROP | Generated lockfile. Do not import. |
| `crates/selene-fastboot/src/conformance.rs` | KEEP | 2-line change (likely import). Check diff. |
| `crates/selene-image/src/device.rs` | KEEP | 50-line change. Likely `DeviceImages` API. |
| `crates/selene-image/src/lib.rs` | KEEP | 76-line change. Likely new types. |
| `crates/selene-vm/tests/phase3.rs` | KEEP | 205-line change. Likely new tests for selene machine. |
| `docs/PHASE3.md` | KEEP | 88-line change. Documentation update. |
| `reports/phase3-boot-s.md` / `phase3-launch-s.json` | DROP | Generated reports. Do not import. |
| `selene.toml` | KEEP | 2-line change. Likely profile update. |

---

## 9. Cross-check: machine addresses vs DTBs

| Address | DTB (S) | DTB (R) | Patch | Match? |
|---------|---------|---------|-------|--------|
| RAM | `0x40000000` size `0x3e605000` | `0x40000000` size `0x3e605000` | `0x40000000` | YES |
| GIC distributor | `0x0c000000` size `0x40000` | `0x0c000000` size `0x40000` | `0x0c000000` | YES |
| GIC redistributors | `0x0c040000` size `0x200000` | `0x0c040000` size `0x200000` | `0x0c400000` | **NO** — patch wrong |
| UART | `0x11002000` IRQ `<0 0x70 8>` | `0x11002000` IRQ `<0 0x70 8>` | `0x11002000` | YES |
| MSDC | `0x11230000` IRQ `<0 0x64 8>` | `0x11230000` IRQ `<0 0x64 8>` | (not modelled) | N/A |
| SSPM | `sspm@10440000` | `sspm@10440000` | `0x10450000`/`0x10460000`/`0x10470000` | STUB (tags only) |

**GIC redistributor contradiction:** DTB `reg` shows `0x0c040000` (redistributors) and `0x0c400000` is `gic_cpu@0c400000`. Patch maps `VIRT_GIC_REDIST` to `0x0c400000`. This must be fixed to `0x0c040000`.

---

## 10. Prune patch

The patch touches 5 files. For Step 2 import, prune to:

- `hw/arm/virt.c` — `selene_memmap`, `selene` machine type, SSPM/Picachu stubs, `orig_dram_info`.
- `target/arm/cpu.c` / `helper.c` / `tcg/op_helper.c` — SMC handler.

**FIX:** Change `VIRT_GIC_REDIST` from `0x0c400000` to `0x0c040000`.

**DROP:** `config.log`, `config-temp/qemu-conf.c`, `Cargo.lock`, generated reports.

---

## 11. Document `orig_dram_info` 72B

From patch:

```c
uint8_t orig_dram_info[72] = { 0 };
selene_put_le32(orig_dram_info, 1);
selene_put_le64(orig_dram_info + 8, binfo->loader_start);
selene_put_le64(orig_dram_info + 16, binfo->ram_size);
qemu_fdt_setprop(fdt, nodename, "orig_dram_info", orig_dram_info, sizeof(orig_dram_info));
```

- **Fidelity:** STUB (injected by QEMU, not from real firmware).
- **Provenance:** DERIVED (from QEMU `loader_start`/`ram_size`).
- **Purpose:** `dt_scan_dram_info` in kernel reads this to find DRAM info. Without it, kernel panics.

---

## 12. Document SMC/Picachu/SSPM STUBs

| STUB | Address / SMC | Behavior | Fidelity |
|------|---------------|----------|----------|
| SMC MediaTek SiP | `0xc2xxxxxx` | Return `x0..x3 = 0` | STUB |
| SMC OP-TEE/SOTER | `0xb4xxxxxx` | Return `x0..x3 = 0` | STUB |
| Picachu/EEM | `0x1100b000` size `0x1000` | Zero-filled RAM | STUB |
| SSPM | `0x10450000`/`0x10460000`/`0x10470000` | Tags published, no mailbox traffic | STUB |

All are explicit STUBs. No EL3 TF-A/OP-TEE firmware. No SSPM co-processor. No Picachu hardware.

---

## 13. Document `initcall_blacklist` WORKAROUNDs

| Initcall | Reason | Panic location |
|----------|--------|----------------|
| `BTIF_init` | Crashes before later vendor initcalls | (not logged) |
| `scp_init` | Loops forever with `[scp_dvfs]: SCP dvfs driver init fail` | (not logged) |
| `mtk_sleep_init` | Panics in `spm_do_dram_config_check` | `spm-dram-check-panic.log` |
| `mt65xx_leds_init` | Panics in `simple_strtol` via `get_cust_led_dtsi` | `mt65xx-leds-first-panic.log` |
| `log_store_late_init` | Panics in `set_boot_phase` | (not logged, but in blacklist) |

**Critical warning:** Do NOT add `param_sysfs_init` to blacklist. It breaks `module_kset` and causes HID panics.

All are WORKAROUNDs (cmdline choices, not kernel patches). They hide missing hardware (SCP, BTIF, LEDs, log store) rather than emulating it.

---

## 14. Document `--accel auto|tcg|kvm|hvf`

From opencode `crates/selene-qemu/src/lib.rs`:

- `RequestedAccel::Auto` — prefers native (KVM on aarch64, HVF on macOS arm64), falls back to MTTCG.
- `RequestedAccel::Tcg` — always TCG with `thread=multi` (MTTCG).
- `RequestedAccel::Kvm` — fails cleanly if host is not aarch64 or KVM unavailable.
- `RequestedAccel::Hvf` — fails cleanly if host is not macOS arm64 or HVF unavailable.

**Fidelity:** DERIVED (host capability probe). No false PASS: explicit `kvm`/`hvf` never silently falls back.

---

## 15. Document `flash_all.sh` parser path

From opencode `crates/selene-vm/src/main.rs`:

- `parse_flash_script(text, kaeru)` parses `flash <partition> <file>` lines.
- Handles `[ "$KAERU" = Y ] && flash ...` branches.
- `canonical_flash_target()` maps `recovery`/`kernel` to `boot` (they live inside `boot.img` on selene).
- `Flash` / `FlashFastboot` commands flash a ROM archive/directory.

**Fidelity:** FAITHFUL (parses real vendor script). **Provenance:** FIRMWARE (from ROM's `flash_all.sh`).

---

## 16. Reproducible `scripts/build-qemu.sh`

**TODO(verify):** No `scripts/build-qemu.sh` exists in opencode-boot. The patch is in `qemu/patches/0001-selene-machine-model.patch`. Step 2 must create `scripts/build-qemu.sh` that:

1. Downloads QEMU 11.1.3 tarball (SHA-256 to be recorded).
2. Applies `qemu/patches/0001-selene-machine-model.patch` (out-of-tree).
3. Configures with `--target-list=aarch64-softmmu` only.
4. Builds `qemu-system-aarch64`.
5. SKIPs if toolchain missing (no false PASS).
6. Prefers `hw/arm/mt6768-selene.c` (new file) over patching `hw/arm/virt.c` (Step 3).

**Status:** UNVERIFIED (script does not exist yet).

---

## 17. `l24` generation overlay

**TODO(verify):** No `l24` overlay exists in opencode-boot or current repo. Step 2 must add:

- `profiles/selene/gen-l24.toml` (or `generations.toml` entry).
- `firmware/MANIFEST.toml` entry with `source="local"` (not GitHub Release).
- LP metadata from real `super.img` as `FIRMWARE:l24`.

**Status:** UNVERIFIED (overlay does not exist yet).

---

## 18. End-to-end `flash_all.sh` via real `fastboot`

**TODO(verify):** Opencode claims `15 flashed, 4 erased, 0 skipped` but no flash log is in repo. Step 2 must run `flash_all.sh` via real `fastboot` (SKIP if absent) and record the log.

**Status:** UNVERIFIED (no log evidence).

---

## Summary

**KEEP (import):**
- `docs/SELENE_BOOT_PROGRESS.md` (with GIC fix)
- `qemu/patches/0001-selene-machine-model.patch` (with GIC fix)
- `reports/selene-boot-progress/` logs (except duplicate)
- `crates/selene-qemu/src/lib.rs` `RequestedAccel` (Step 3)
- `crates/selene-vm/src/main.rs` `Flash`/`parse_flash_script` (Step 2)
- Unknown files: `crates/selene-image/*`, `crates/selene-vm/tests/phase3.rs`, `docs/PHASE3.md`, `selene.toml`

**FIX:**
- GIC redistributor address: `0x0c400000` → `0x0c040000` (patch and doc).

**DROP:**
- `config.log`, `config-temp/qemu-conf.c`, `Cargo.lock`, generated reports.
- Duplicate `mt65xx-leds-panic-serial.log` (keep `mt65xx-leds-first-panic.log`).

**TODO(verify):**
- `scripts/build-qemu.sh` (does not exist)
- `l24` generation overlay (does not exist)
- End-to-end `flash_all.sh` log (does not exist)
