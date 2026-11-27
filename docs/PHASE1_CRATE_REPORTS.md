# Phase 1 per-crate reports (historical)

> **Historical note:** this document records the final Phase 1 workspace at
> commit `818a136` (76/76 green). Phase 2 was later delivered on the same fixed
> branch; current sources, test counts, and CLI commands are in
> `docs/PHASE2_CRATE_REPORTS.md`. Current `reports/test.txt` has 103 tests.

For each workspace member: **source inventory**, **tests**, **build command**,
**run command**, and **expected output**. “Full source” here means the complete
file inventory; the Rust sources themselves are in the paths listed. The
historical `test result` lines came from `reports/test.txt` (76/76 green at the
Phase 1 stop). Commands are run from the repository root with stable Rust.

Common build/test forms:

```sh
cargo build -p <crate>
cargo test  -p <crate> --all-targets
cargo run   -p <crate> -- <args>          # only for crates with binaries
```

---

## 1. `selene-profile`

- **Sources:** `Cargo.toml`, `src/lib.rs`, `src/getvar.rs`, `src/import.rs`,
  `src/dt.rs`, `src/bin/selene-dt-to-toml.rs`.
- **Direct deps:** `anyhow`, `clap`, `serde`, `toml`, `sha2`, `hex`; dev `tempfile`.
- **Tests:** 22 lib + 1 bin = 23. Includes
  `import_produces_204_ordered_entries`, `import_produces_exact_partition_table`,
  `asymmetric_sizes_survive_toml_round_trip`, `re_export_diff_is_empty_except_volatile_keys`,
  `dts_without_reg_fails_closed`, `generated_identifiers_are_not_real_device_values`.
- **Build:** `cargo build -p selene-profile`.
- **Run:** `cargo run -p selene-profile --bin selene-dt-to-toml -- --help`
  (fails closed without `--dts`), or via `selene-vm import-getvar`.
- **Expected output:** 23 passing tests; `import-getvar` emits
  `204 getvar entries, 61 partitions`; `profile-validate` preserves asymmetric
  `tee`/`logo` sizes and prints `WARN` for USB IDs / memory map / boot header.

## 2. `selene-image`

- **Sources:** `Cargo.toml`, `src/lib.rs`, `src/sparse.rs`, `src/device.rs`.
- **Direct deps:** `anyhow`, `serde`, `sha2`, `crc32fast`, `byteorder`,
  `thiserror`; dev `tempfile`.
- **Tests:** 14. Includes `overlay_writes_do_not_touch_the_base`,
  `snapshot_wipe_restore_returns_userdata`, `sparse_copy_round_trips_dirty_blocks`,
  `bad_magic_is_rejected`, `partial_block_write_preserves_base_bytes`.
- **Build:** `cargo build -p selene-image`.
- **Run:** library only; exercised through `selene-vm image`, `device`,
  `flash-offline`, and `doctor`.
- **Expected output:** 14 passing tests; overlay header/bitmap offsets aligned
  at 64 bytes; `snapshot-byte-check.txt` shows `0x33… → 0x00… → 0x33…`.

## 3. `selene-gpt`

- **Sources:** `Cargo.toml`, `src/lib.rs`, `src/guid.rs`.
- **Direct deps:** `selene-profile` (path), `anyhow`, `serde`, `crc32fast`,
  `hex`, `sha2`, `byteorder`, `thiserror`; dev `tempfile`.
- **Public source used:** **UAPI.2 Discoverable Partitions Specification**,
  Generic Linux Data Partition GUID `0fc63daf-8483-4772-8e79-3d69d8477de4`.
  Android-specific GUIDs remain `TODO(verify)`. See `docs/SOURCES.md`.
- **Tests:** 5. Includes `write_read_verify_round_trip`,
  `corrupted_entry_crc_is_detected`, `profile_extents_exclude_wrappers_and_boot_partitions`,
  GUID mixed-endian round trips.
- **Build:** `cargo build -p selene-gpt`.
- **Run:** `cargo run -p selene-vm -- gpt create --device <name> --profile selene.toml`.
- **Expected output:** 5 passing tests; `reports/gpt-create.txt` reports
  `wrote GPT: 56 entries, entries_crc 0xfb3c7a18`; `gpt-verify` reports
  primary/backup headers and CRCs valid.

## 4. `selene-bootimg`

- **Sources:** `Cargo.toml`, `src/lib.rs`.
- **Direct deps:** `hex`, `anyhow`, `serde`, `sha2`, `byteorder`; dev `tempfile`.
- **Tests:** 6. Includes `v0_header_is_fully_inspected`, `vendor_boot_v3_parses`,
  `dtbo_table_parses_entries_and_dtbs`, `corrupted_magic_fails_closed`,
  `validate_warns_on_unverified_header_version`.
- **Build:** `cargo build -p selene-bootimg`.
- **Run:** `cargo run -p selene-vm -- bootimg inspect build-out/boot.img`.
- **Expected output:** 6 passing tests; `reports/bootimg-inspect.txt` shows
  `ANDROID!`, `header_version: 0`, `page_size: 0x1000`, gzip ramdisk;
  corrupt magic yields `boot.img header is corrupt` and exit 1.

## 5. `selene-avb`

- **Sources:** `Cargo.toml`, `src/lib.rs`.
- **Direct deps:** `anyhow`, `serde`, `sha2`, `num-bigint`, `byteorder`; dev `tempfile`.
- **Public source used:** **AOSP `platform_external_avb`** (LineageOS mirror
  `LineageOS/android_external_avb`, file `libavb/avb_vbmeta_image.h`, ref
  `lineage-21.0`). Offsets are block-relative; auth/aux blocks are 64-byte
  aligned. See `docs/SOURCES.md`.
- **Tests:** 6. Includes `parses_and_inspects_a_vbmeta_image`,
  `tampered_vbmeta_hash_fails_with_the_right_reason`,
  `broken_hash_descriptor_fails_when_partition_image_is_supplied`,
  `verification_disabled_flag_explains_locked_vs_unlocked`, footer round trip.
- **Build:** `cargo build -p selene-avb`.
- **Run:** `cargo run -p selene-vm -- avb inspect build-out/vbmeta.img`.
- **Expected output:** 6 passing tests; `reports/avb-inspect.txt` shows
  `auth_block_size: 0x40`, `aux_block_size: 0x100`, relative offsets `0x0`;
  broken hash yields `[LOCKED] vbmeta hash MISMATCH` + `[UNLOCKED] ... only warn`.

## 6. `selene-super`

- **Sources:** `Cargo.toml`, `src/lib.rs`.
- **Direct deps:** `anyhow`, `serde`, `sha2`, `byteorder`, `crc32fast`; dev `tempfile`.
- **Public source (current):** **AOSP `platform_system_core`** (GitHub mirror
  `aosp-mirror/platform_system_core`), file
  `fs_mgr/liblp/include/liblp/metadata_format.h`, ref `main`, commit
  `a3b721a32242006b59cb12bd62c9133632af3a2d`, blob
  `8d77097ed67b047603d4571e514730ca98b63cf8`. Phase 2 source recon corrected
  the synthetic geometry magic to AOSP `0x616c4467`.
- **Tests:** 5 at the Phase 1 stop; **6 now**. Includes
  `pack_list_extract_round_trip`, `bad_geometry_magic_fails_closed`,
  `duplicate_names_are_rejected`, `oversized_group_is_rejected`,
  `super_larger_than_partition_is_rejected`, and Phase 2's
  `aosp_liblp_constants_match_the_named_public_header`.
- **Build:** `cargo build -p selene-super`.
- **Run:** `cargo run -p selene-vm -- super validate build-out/super.img --profile selene.toml`.
- **Expected output:** 6 passing tests now; `doctor` reports 2 logical
  partitions and fit within the `0x220000000` super partition, with `WARN`
  notes that LP checksum/struct sizes and Virtual A/B need real metadata.

## 7. `selene-dt`

- **Sources:** `Cargo.toml`, `src/lib.rs`, `src/bin/selene-dt-trim.rs`.
- **Direct deps:** `selene-bootimg` (path), `anyhow`, `serde`, `clap`, `sha2`; dev `tempfile`.
- **Tests:** 4 lib + 1 bin = 5. Includes `trim_produces_qemu_nodes_and_full_report`,
  `fails_closed_without_input`, `fails_closed_on_empty_dts`,
  `every_node_appears_in_the_report`.
- **Build:** `cargo build -p selene-dt`.
- **Run:** `cargo run -p selene-dt --bin selene-dt-trim -- --dts <real.dts>`.
  Without `--dts` it **fails closed** with `TODO(verify)`.
- **Expected output:** 5 passing tests; report lists KEEP/REPLACE/DISABLE/STUB
  node decisions; QEMU substitutes are labelled `SPEC`, never hardware facts.

## 8. `selene-fastboot` (historical UNSUPPORTED scaffold)

- **Sources at Phase 1 stop:** `Cargo.toml`, `src/lib.rs`.
- **Direct deps at Phase 1 stop:** `anyhow`, `serde`; dev `tempfile`.
- **Tests at Phase 1 stop:** 1 (`status_is_explicitly_unsupported`).
- **Build:** `cargo build -p selene-fastboot`.
- **Run:** no binary at Phase 1 stop; status was queried by later phases.
- **Expected output at Phase 1 stop:** 1 passing test,
  `PhaseStatus::Unsupported`.
- **Current:** Phase 2 implements the AOSP TCP v1 client/server and backend;
  see `docs/PHASE2_CRATE_REPORTS.md` section 1 (17 tests now).

## 9. `selene-brom` (historical UNSUPPORTED scaffold)

- **Sources at Phase 1 stop:** `Cargo.toml`, `src/lib.rs`.
- **Direct deps at Phase 1 stop:** `anyhow`, `serde`; dev `tempfile`.
- **Tests at Phase 1 stop:** 1 (`status_is_explicitly_unsupported`).
- **Build:** `cargo build -p selene-brom`.
- **Run:** no binary at Phase 1 stop; status was queried by later phases.
- **Expected output at Phase 1 stop:** 1 passing test,
  `PhaseStatus::Unsupported`.
- **Current:** Phase 2 implements the fail-closed scatter parser but keeps real
  BROM/DA/USB UNSUPPORTED; see `docs/PHASE2_CRATE_REPORTS.md` section 2
  (9 tests now).

## 10. `selene-qemu` (UNSUPPORTED scaffold)

- **Sources:** `Cargo.toml`, `src/lib.rs`.
- **Direct deps:** `anyhow`, `serde`; dev `tempfile`.
- **Tests:** 1 (`status_is_explicitly_unsupported`).
- **Build:** `cargo build -p selene-qemu`.
- **Run:** no binary; status is queried by later phases.
- **Expected output:** 1 passing test, `PhaseStatus::Unsupported`.

## 11. `selene-testkit`

- **Sources:** `Cargo.toml`, `src/lib.rs`, `src/bin/selene-testkit.rs`,
  `scenarios/phase1.toml`, and now `scenarios/phase2.toml`.
- **Direct deps:** `clap`, `anyhow`, `serde`, `toml`, `serde_json`; dev `tempfile`.
- **Tests:** 3 lib + 1 bin = 4 at the Phase 1 stop; **4 lib + 1 bin = 5 now**.
  Includes `parse_and_evaluate_a_scenario`, `runs_a_real_binary`,
  `missing_stdout_substring_fails`, `parser_accepts_a_scenario_path`, and
  Phase 2's `phase2_scenario_parses`.
- **Build:** `cargo build -p selene-testkit`.
- **Run:** `cargo run -p selene-vm -- testkit run --scenario crates/selene-testkit/scenarios/phase1.toml`
  (12 CLI-compatible steps; also runnable via the `selene-testkit` binary with
  `--selene-vm`), or the 8-step `phase2.toml`.
- **Expected output:** 5 passing tests now; Phase 1 scenario `N / 12 steps passed`;
  Phase 2 scenario `8 / 8 steps passed`.

## 12. `selene-vm` (orchestrator)

- **Sources:** `Cargo.toml`, `src/main.rs`, `src/fixtures.rs`,
  `tests/phase1.rs`, and now `tests/phase2.rs`.
- **Direct deps:** all 11 library crates (Phase 2 added `selene-fastboot` and
  `selene-brom`) plus `anyhow`, `serde`, `toml`, `serde_json`, `clap`, `sha2`,
  `hex`, `byteorder`, `crc32fast`, `num-bigint`; dev `tempfile`.
- **Tests:** 4 main + 1 integration = 5 at the Phase 1 stop; **4 main + 2
  integration = 6 now**. Includes `phase1_end_to_end_acceptance`,
  `synthetic_images_are_valid`, `patch_vbmeta_flags_sets_expected_bits`,
  `boot_rules_come_from_the_profile`, and `phase2_end_to_end_acceptance`.
- **Build:** `cargo build -p selene-vm` (full log in `reports/build.txt`).
- **Run:** `cargo run -p selene-vm -- --help`, then the commands in
  `docs/PHASE1_CLI_REPORTS.md` and `docs/PHASE2_CLI_REPORTS.md`.
- **Expected output:** 6 passing tests now; `flash-offline complete: 10 images`;
  `doctor summary: 43 PASS, 14 WARN, 0 FAIL`; `Phase 2 TCP fastboot selftest
  complete`; `8 / 8 steps passed`; negative paths exit 1.

## Workspace totals

- 12 crates, 76 tests, 0 failures at the Phase 1 stop.
- **Current:** 12 crates, 103 tests, 0 failures; see
  `docs/PHASE2_CRATE_REPORTS.md` and `docs/BUILD_AND_TEST_REPORT.md`.
- `cargo test --workspace --all-targets` is the single green gate.
- `Cargo.lock` is generated by CI and intentionally not committed.
- Conformance tests requiring absent host binaries are **SKIP**, not PASS.
