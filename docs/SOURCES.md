# Public sources consulted (named each time they are used)

The project deliberately distinguishes **device facts** (only REF-DUMP-1),
**public specifications** (named below), and **guesses we refuse to make**
(`TODO(verify)`, `UNSUPPORTED`, fail-closed).

## 1. AOSP libavb vbmeta header

- **Source:** Android Open Source Project `platform_external_avb`, mirrored at
  `LineageOS/android_external_avb`.
- **File:** `libavb/avb_vbmeta_image.h`.
- **Ref:** `lineage-21.0`.
- **How consulted:** GitHub contents API
  `api.github.com/repos/LineageOS/android_external_avb/contents/libavb/avb_vbmeta_image.h?ref=lineage-21.0`.
- **What it established:** the 256-byte `AvbVBMetaImageHeader`, the three-block
  layout (header / authentication data / auxiliary data), that header offsets
  are **block-relative**, and that each data block must be **64-byte aligned**.
- **Where used:** `crates/selene-avb/src/lib.rs` (parser, verifier,
  `computed_vbmeta_hash`, `inspect_text`) and
  `crates/selene-vm/src/fixtures.rs::make_vbmeta`. The generated
  `reports/avb-inspect.txt` shows `auth_block_size: 0x40`,
  `aux_block_size: 0x100`, and block-relative offsets `0x0`.
- **Named again in:** `README.md`, `docs/PHASE1.md`,
  `docs/PHASE1_CRATE_REPORTS.md` (selene-avb, selene-vm), and the source
  comments beside `AVB_BLOCK_ALIGNMENT`.

## 2. UAPI Group Discoverable Partitions Specification

- **Source:** UAPI Group Specifications, **UAPI.2 The Discoverable Partitions
  Specification (DPS)**.
- **URL:** `https://uapi-group.org/specifications/specs/discoverable_partitions_specification/`.
- **Entry used:** “Generic Linux Data Partition”
  `0fc63daf-8483-4772-8e79-3d69d8477de4` (`SD_GPT_LINUX_GENERIC`).
- **Where used:** `crates/selene-gpt/src/guid.rs` as
  `LINUX_FILESYSTEM_GUID`. `reports/gpt-create.txt` and
  `reports/gpt-verify.txt` explicitly warn that Android-specific GUIDs are
  `TODO(verify)`.
- **Named again in:** `README.md`, `docs/PHASE1.md`,
  `docs/PHASE1_CRATE_REPORTS.md` (selene-gpt).

## 3. GitHub Actions runner facts (not a specification)

- `selene-vm CI` and `Phase 1 CLI reports` runs used `ubuntu-26.04` runners,
  `rustc 1.100.0 (0ef1bc386 2026-11-09)` and
  `cargo 1.100.0 (3acc79c0c 2026-11-05)`.
- Evidence: `reports/build.txt`, `reports/test.txt`, and the green run
  `45910991018`.

## Sources NOT consulted

- No MediaTek datasheet, mtkclient source, kernel tree, vendor DTS, defconfig,
  fstab, scatter file, stock firmware, AVB key, or LP metadata was available
  or consulted. All such facts remain `TODO(verify)` / `UNSUPPORTED`.
- REF-DUMP-1 is user-supplied fixture data, not a public source; it is treated
  as the only exact hardware evidence.
