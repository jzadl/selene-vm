# Phase 1 — offline profile, disk, and validation (DELIVERED, historical)

> **Historical note:** this document records the Phase 1 stop at commit
> `818a136`. Phase 2 was later delivered on the same fixed branch; see
> `docs/PHASE2.md` for the current fastboot/BROM status and
> `docs/PHASE2_CLI_REPORTS.md` / `docs/PHASE2_CRATE_REPORTS.md` for current
> reports. The current workspace has 103 tests, not 76.

## Goal

Deliver a complete, testable, offline Phase 1 for the greenfield `selene-vm`
Rust workspace: REF-DUMP-1 import → `selene.toml` → virtual device / GPT →
synthetic STUB build output → `flash-offline` → `doctor` → snapshot/wipe/restore,
with CI green and full reports.

## What was built

- 12-member Cargo workspace with stable Rust pin, MIT license reuse, and
  `cargo test --workspace --all-targets` green on GitHub Actions.
- `selene-profile`: 204-line getvar parser, exact 61-partition table, A/B slot
  state, volatile-key diff, per-device generated serial/token, DTS fail-closed
  helper, `selene-dt-to-toml` binary.
- `selene-image`: raw/sparse image utilities, 64-byte overlay header with
  bitmap, copy-on-write writes, snapshot/restore, eMMC boot backing files.
- `selene-gpt`: protective MBR, primary/backup GPT, CRC verification,
  profile-derived extents, public Linux filesystem GUID.
- `selene-bootimg`: boot v0 / vendor-boot v3 / init-boot / dtbo parsing and
  validation with `TODO(verify)` warnings.
- `selene-avb`: AOSP-block-relative vbmeta header, hash descriptors, self-hash,
  locked/unlocked wording, RSA key-blob parser stub.
- `selene-super`: LP metadata pack/list/extract/validate with no guessed
  `is-logical`, group sizes, or Virtual A/B claims. Phase 2 later corrected the
  LP geometry magic to the AOSP `0x616c4467` value.
- `selene-dt`: DTS → QEMU-friendly DTS rewrite that **fails closed** without a
  real DTS; full node report.
- `selene-testkit`: scenario parser/runner and the 12-step `phase1.toml`.
- `selene-vm`: the orchestrator CLI (`import-getvar`, `getvar-export`,
  `profile-validate`, `device`, `image`, `gpt`, `bootimg`, `avb`, `super`,
  `fixtures`, `flash-offline`, `doctor`, `dt-to-toml`, `dt-trim`, `testkit`).
- `fixtures/selene-getvar-ref1.txt`: repaired REF-DUMP-1 golden.
- `.github/workflows/ci.yml`: green workspace test workflow.
- `.github/workflows/reports.yml` + `scripts/generate_reports.sh`: manual
  workflow that builds/tests, runs every Phase 1 and (now) Phase 2 CLI path,
  and commits `reports/` + generated `selene.toml`.

## Exact / derived / unverified

| Class | Examples |
| --- | --- |
| EXACT (REF-DUMP-1) | 204 ordered `(bootloader) ` lines; empty `variant` and `version-preloader`; 61 size/type pairs; 46 `has-slot` (14 yes / 32 no); `tee_a=0x600000`/`tee_b=0x500000`; `logo_a=0x800000`/`logo_b=0x880000`; plain `preloader`; `xnusys`; kaeru/spoofing; battery/rollback/secure/unlocked flags. |
| DERIVED | Reverse-order cumulative GPT offsets, zero invented alignment, `pgpt`/`sgpt` wrappers, preloader* → eMMC boot files, single non-slotted `super` → Virtual A/B hint, patched/lock-spoofing flags. |
| TODO(verify) / STUB | DTS, memory map, IRQs, cmdline, USB IDs, boot header version, AVB keys, real LP metadata, Android-specific GPT GUIDs, scatter/fstab, BROM/LK traces, stock images. |

Derived user-area geometry: Σ61 = `0x1d22880000` (116.540 GiB); minus three
`preloader*` = `0x1d22700000` (116.538 GiB); minus `preloader* + pgpt/sgpt` =
`0x1d1ebf0000` (116.480 GiB). The ~128 GB class is plausible but unproven.

## CLI evidence

Actual outputs are in `reports/`; see `docs/PHASE1_CLI_REPORTS.md` for the
historical Phase 1 report table and `docs/PHASE2_CLI_REPORTS.md` for current
Phase 2 reports.

- `reports/import-getvar.txt`: `[PASS] 204 getvar entries, 61 partitions`.
- `reports/flash-offline.txt`: `[PASS] flash-offline complete: 10 images`.
- `reports/doctor.txt`: `[PASS] doctor summary: 43 PASS, 14 WARN, 0 FAIL`.
- `reports/doctor-corrupt-boot.txt`: exit 1, `boot.img header is corrupt`.
- `reports/avb-verify-broken-hash.txt`: exit 1, `[LOCKED] vbmeta hash MISMATCH`
  and `[UNLOCKED] ... only warn`.
- `reports/snapshot-byte-check.txt`: `0x33…` → `0x00…` → `0x33…` PASS.

## Semantic decisions

- `cmd_gpt` writes the GPT into `disk.base.img` **intentionally**: the
  partition table is immutable factory geometry, not a guest write. Flashed
  payloads and user writes still land in `disk.overlay.img`.
- Synthetic `vbmeta.img` follows **AOSP `platform_external_avb`
  `libavb/avb_vbmeta_image.h` (LineageOS mirror, ref `lineage-21.0`)**:
  offsets are block-relative and the authentication/auxiliary blocks are
  64-byte aligned. See `docs/SOURCES.md`.
- GPT entries use the **UAPI.2 DPS Generic Linux Data Partition GUID**
  `0fc63daf-8483-4772-8e79-3d69d8477de4`; Android-specific GUIDs stay
  `TODO(verify)`. See `docs/SOURCES.md`.
- DTS generator and `selene-dt-trim` fail closed. Fastbootd-only variables
  stayed dormant at the Phase 1 stop; in Phase 2 they can be derived only from
  supplied real LP metadata. No `is-logical`, logical group size, or Virtual
  A/B state is invented without that input.

## Works (at the Phase 1 stop)

Everything needed for offline Phase 1 works: profile import/export/diff,
profile validation, synthetic fixture generation, device create/status/wipe,
GPT create/list/verify, sparse/raw utilities, boot/AVB/super inspection,
`flash-offline`, `doctor`, snapshot/wipe/restore, testkit scenario parsing,
and the 12-step CLI-compatible scenario. CI was green
(`cargo test --workspace --all-targets`, 76 tests at that time).

## Stubs / limits (at the Phase 1 stop)

- At commit `818a136`, `selene-fastboot`, `selene-brom`, and `selene-qemu`
  were `UNSUPPORTED` scaffolds. Phase 2 later implemented the first two as
  described in `docs/PHASE2.md`; `selene-qemu` remains unsupported.
- All synthetic images are STUBs and must never be flashed to a real phone.
- Conformance against host tools is **SKIP** here: the sandbox lacks Rust,
  QEMU, Android platform tools, dtc, sgdisk, lpunpack, avbtool, etc. All
  build/test/run evidence is from GitHub Actions.
- `Cargo.lock` is generated by CI and is not committed.
- The checked-in `selene.toml` contains one generated serial/token pair; a new
  import produces a different pair by design.

## Historical phase-end stop

**Phase 1 was complete at `818a136` and stopped pending `continue`.** The user
then advanced to Phase 2 on the same fixed active branch. Current works,
stubs, and limits are in `docs/PHASE2.md`.
