# Phase 2 — AOSP fastboot TCP and fail-closed BROM/scatter boundary

**Status:** `DELIVERED` for the implemented subset on the fixed active branch
`arena/d5ae37ae-selene-vm`. No separate phase-2 branch was created because the
session branch is fixed. Phase 3/4 behavior remains out of scope.

## Public sources, named at each point of use

1. **AOSP `platform_system_core`**, GitHub mirror
   `aosp-mirror/platform_system_core`, ref `main`, commit
   `a3b721a32242006b59cb12bd62c9133632af3a2d`.
   - `fastboot/README.md`, blob `6996d4a0024713cf53884985e05af214c720d3aa`:
     host-driven/synchronous protocol; `FB01` TCP v1 handshake; 8-byte
     big-endian length frames; commands ≤ 4096 bytes; responses ≤ 256 bytes;
     `OKAY`, `FAIL`, `INFO`, `TEXT`, `DATA`; `INFO` is `(bootloader) ` text;
     `DATA%08x` is 12 bytes; unknown `getvar` must `FAIL`. The README prose
     names device TCP port 5554 but its example connects to 5555; this project
     documents the inconsistency and makes addresses caller-configurable.
   - `fastboot/device/commands.cpp`: `SetActiveHandler` validates `a`/`b`
     suffixes and slot range, rejects locked devices, no-ops on the same slot,
     warns on snapshot-merge state, and calls `SetActiveBootSlot`.
   - `fastboot/fastboot.cpp`: `ParseNetworkSerial()` defines
     `-s tcp:<host>:<port>` used by optional external conformance.
   - `fs_mgr/liblp/include/liblp/metadata_format.h`, blob
     `8d77097ed67b047603d4571e514730ca98b63cf8`: geometry magic `0x616c4467`,
     geometry size 4096, header magic `0x414C5030`, header size 256, major
     version 10, 512-byte sectors, table descriptors, and little-endian
     serialization. Phase 2 source recon corrected the previously synthetic
     geometry magic to this AOSP value.

2. **bkerler/mtkclient**, ref `main`, commit
   `f591dcffa90684ea6e6973c373dd06a8a0a5c640`.
   - `mtkclient/config/usb_ids.py`, blob
     `5e1dc51e293eb313f32647e40c2fcba4d00557bf`.
   - `mtkclient/config/brom_config.py`, blob
     `8bb0c14757a0839a67dc48bfe377d153f9ec274a`.
   - `mtkclient/Library/partition.py` and
     `mtkclient/Library/DA/xmlflash/xml_cmd.py` were searched for scatter/DA
     vocabulary. No public scatter parser was reviewed. These files were used
     for vocabulary only: **no USB ID, BROM register, hwcode, DA payload, or
     hardware address was copied**. Public MediaTek IDs are not selene facts;
     profile USB IDs remain disabled / `TODO(verify)`.

Sources are also named in `crates/selene-fastboot/src/{lib,protocol,backend,server,client,conformance,selftest}.rs`,
`crates/selene-brom/src/{lib,scatter}.rs`, `crates/selene-super/src/lib.rs`,
`crates/selene-profile/src/import.rs`, `README.md`, and `docs/SOURCES.md`.

## Works

- `selene-fastboot/src/protocol.rs`: `FB01` handshake client/server helpers,
  `OKAY`/`FAIL`/`INFO`/`TEXT`/`DATA` response codec, 256-byte response cap,
  4096-byte command cap, 8-byte big-endian frames, clean EOF detection, and
  `DATA` phase helpers.
- `selene-fastboot/src/backend.rs`: `FastbootBackend` trait, `MemoryBackend`
  for tests, and `ProfileDiskBackend` that loads `selene.toml`, exposes 204
  ordered profile variables, resolves unsuffixed slotted partitions through
  `Profile::resolve_flash_target`, expands sparse payloads, writes raw payloads
  to the Phase 1 overlay or eMMC boot backing files, boundedly fills erase
  ranges with `0xFF`, validates `set_active:a|b`, and optionally derives
  `is-logical:*` from supplied real LP metadata.
- `selene-fastboot/src/server.rs`: real TCP listener, synchronous command loop,
  `getvar` / `getvar:all`, `download`, `flash`, `erase`, `set_active`,
  `continue`, `reboot`, `reboot-bootloader`, and explicit `FAIL` for unknown
  variables, missing staged data, oversized downloads, OEM commands, and
  `upload`.
- `selene-fastboot/src/client.rs`: host-side TCP client with handshake,
  `getvar`, `getvar:all`, download/data phase, flash, erase, set_active,
  continue, reboot, and live variable snapshot.
- `selene-fastboot/src/selftest.rs`: one-process real-socket selftest that
  performs handshake → `getvar` → `getvar:all` → `download` → `flash` →
  `erase` → `set_active:b` → `current-slot` → snapshot → `continue`.
- `selene-fastboot/src/conformance.rs`: optional external `fastboot`
  `-s tcp:<host>:<port> getvar version` check; **SKIP** when the binary is
  absent.
- `selene-brom/src/scatter.rs`: conservative scatter parser that preserves all
  supplied keys verbatim, parses common hex/decimal/boolean fields, fails
  closed on duplicate/missing partition names and downloadable entries without
  `file_name`, and emits JSON plus `TODO(verify)` warnings.
- CLI: `selene-vm fastboot status|serve|getvar|download|flash|erase|set-active|snapshot|selftest|conformance`
  and `selene-vm brom status|parse-scatter|conformance`.
- Tests: protocol/backend/client/server unit tests, TCP client/server
  integration test, external-tool SKIP tests, BROM/scatter tests, Phase 2
  testkit scenario (`8/8` steps), and `tests/phase2.rs` CLI acceptance.
- Generated evidence: `reports/fastboot-status.txt`,
  `reports/brom-status.txt`, `reports/fastboot-selftest.txt`,
  `reports/fastboot-serve.txt`, `reports/fastboot-snapshot.txt`,
  `reports/fastboot-vars.json`, `reports/brom-parse-scatter.txt`,
  `reports/scatter.json`, `reports/fastboot-conformance.txt`,
  `reports/brom-conformance.txt`, `reports/testkit-phase2.txt`, and the
  refreshed `reports/build.txt` / `reports/test.txt`.
- CI: `cargo test --workspace --all-targets` green with **103 passed, 0 failed,
  0 ignored**; reports workflow `45918402425` green and generated outputs
  committed as `2a720d0`.

## Stubs

- The virtual device is a STUB. `continue`/`reboot` return INFO messages and do
  not execute a bootloader. `upload` and OEM commands return `FAIL`.
- `set_active` validates suffix/range and updates the profile's current slot;
  it does **not** enforce the AOSP locked-device rule or emulate kaeru/LK
  lock-state spoofing. `unlocked:no` / `secure:no` from REF-DUMP-1 is
  `TODO(verify)` behaviorally.
- Virtual `erase` is a bounded `0xFF` fill (1 MiB default); `--full-erase`
  removes the cap but remains a STUB, not verified eMMC behavior.
- Fastbootd-only variables are dormant unless `--fastbootd` plus a real
  `super.img` supply LP metadata. `snapshot-update-status`,
  `version-vndk`, and `current-fastboot-mode` need a real fastbootd dump and
  remain `TODO(verify)`.
- Scatter parsing is input-driven STUB. `fixtures/selene-scatter-stub.txt`
  uses EXACT REF-DUMP-1 names/sizes/types and DERIVED cumulative offsets; its
  physical addresses, regions, and operation types are not verified hardware
  facts. No real scatter file, GPT dump, EXT_CSD, `preloader.bin`, `lk.img`, or
  USB trace is in the repository.
- Real MediaTek BROM/preloader handshake, DA loading, USB, and USB/IP fail
  closed / report `UNSUPPORTED`. `selene_brom::real_handshake()` and
  `selene_brom::da_load()` intentionally return errors.

## Limits

- TCP only. UDP, USB, USB/IP, USB IDs/descriptors, real phone conformance,
  QEMU boot, DTS/memory map, boot header version, AVB keys, and stock firmware
  remain `UNSUPPORTED` / `TODO(verify)`.
- External `fastboot` and `mtkclient` conformance are SKIP in this environment:
  the binary/module are absent. Their CLI commands do not fake a PASS.
- The AOSP `FAITHFUL` label applies only to the reviewed TCP framing and
  command subset, not to a complete bootloader implementation.
- `fastboot serve --profile selene.toml` can persist slot changes to that
  profile; use a per-device profile copy if that is not desired. Selftest slot
  changes are in-memory only.
- `Cargo.lock` is generated by CI and intentionally not committed.

## Phase-end stop

**Phase 2 stops here.** Works, stubs, and limits are summarized above; wait for
`continue` before Phase 3 or Phase 4.
