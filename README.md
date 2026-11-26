# selene-vm

`selene-vm` is a greenfield Rust workspace for a **host-side virtual Xiaomi
Redmi 10 2022 (`selene`) device**. Phase 1 is complete on this branch: it
builds a reproducible device profile from the repaired `REF-DUMP-1`
`fastboot getvar all` dump, writes a virtual GPT, flashes synthetic STUB
images offline, validates boot/AVB/super/GPT structure, and provides
snapshot / wipe / restore over a sparse copy-on-write disk overlay.

**Phase 2 (fastbootd/BROM transport), Phase 3 (QEMU boot), and Phase 4
(polish/conformance) are deliberately `UNSUPPORTED` scaffolding only.** Their
crates compile and report `UNSUPPORTED`; no behavior has been implemented.

The repository originally contained only `LICENSE` (MIT, © 2026 jzadl). That
file is the only reused artifact; every other file is new.

## Architecture

```text
                         +---------------------------+
  fixtures/selene-       |  selene-profile           |     selene.toml
  getvar-ref1.txt  ----> |  getvar / import / dt     | ------------------+
  (REF-DUMP-1, 204      +---------------------------+                  |
   ordered lines)                                                       v
                         +--------------------------------------------------+
  scripts/ + docs/ ----> |  selene-vm CLI                                   |
  reports/ (generated)   |  import-getvar, getvar-export, profile-validate, |
                         |  device, image, gpt, bootimg, avb, super,       |
                         |  fixtures, flash-offline, doctor, dt-to-toml,   |
                         |  dt-trim, testkit                                |
                         +--------------------------------------------------+
                              |            |             |            |
                              v            v             v            v
                      +------------+ +-----------+ +-----------+ +------------+
                      | selene-    | | selene-   | | selene-   | | selene-    |
                      | image      | | gpt       | | bootimg   | | avb        |
                      | (overlay)  | | (GUID/    | | (v0/v3/   | | (libavb    |
                      | disk.base  | |  CRC)     | |  dtbo)    | |  layout)   |
                      | + overlay  | +-----------+ +-----------+ +------------+
                      +------------+       |             |            |
                              |            +------+------+            |
                              v                   v                   v
                      +--------------------------------------------------+
                      | selene-super / selene-dt / selene-testkit      |
                      | (LP metadata, DTS fail-closed, 12-step scenario)|
                      +--------------------------------------------------+

  UNSUPPORTED scaffolds (compile only):
      selene-fastboot   selene-brom   selene-qemu
```

`disk.base.img` holds immutable factory geometry (including the GPT);
`disk.overlay.img` holds every flashed payload and guest write. The preloader
family is mapped to separate `emmc-boot1.img` / `emmc-boot2.img` files
(DERIVED, `TODO(verify)`).

## Quick start (on a machine with Rust)

```sh
# Build and test the whole workspace (76 tests, green on GitHub Actions).
cargo test --workspace --all-targets

# Import REF-DUMP-1 to a fresh per-device profile (new serial/token).
cargo run -p selene-vm -- import-getvar fixtures/selene-getvar-ref1.txt \
  --out selene.toml

# Validate, re-export/diff, and generate synthetic STUB build output.
cargo run -p selene-vm -- profile-validate --profile selene.toml
cargo run -p selene-vm -- getvar-export --profile selene.toml \
  --diff fixtures/selene-getvar-ref1.txt
cargo run -p selene-vm -- fixtures make-build --out build-out \
  --profile selene.toml

# Create a virtual device, write GPT, flash offline, and run doctor.
cargo run -p selene-vm -- device create selene --profile selene.toml
cargo run -p selene-vm -- gpt create --device selene --profile selene.toml
cargo run -p selene-vm -- flash-offline build-out --device selene \
  --profile selene.toml
cargo run -p selene-vm -- doctor build-out --device selene \
  --profile selene.toml
```

The checked-in `selene.toml` and `reports/*.txt` are real outputs from the
`Phase 1 CLI reports` workflow (`workflow_dispatch` on this branch). Re-run
that workflow to regenerate them; the workflow commits `reports/` and
`selene.toml` back to the branch.

## Fidelity and limits

- **EXACT** from REF-DUMP-1: 204 ordered getvar lines, 61 partition
  size/type pairs, 46 `has-slot` entries, asymmetric `tee_a`/`tee_b` and
  `logo_a`/`logo_b`, A/B state, empty `variant` / `version-preloader`,
  kaeru/spoofing flags.
- **DERIVED**: reverse-order cumulative GPT offsets, `pgpt`/`sgpt` wrappers,
  preloader eMMC boot mapping, Virtual A/B hint from a single `super`.
- **TODO(verify)**: DTS, memory map, IRQs, cmdline, USB IDs, boot header
  version, AVB keys, real LP metadata, Android-specific GPT type GUIDs,
  scatter/fstab, BROM/LK traces.
- The DTS generator and `selene-dt-trim` **fail closed**: without a real DTS
  they emit no guessed register addresses.
- Conformance tests that need host binaries **SKIP** when those binaries are
  absent. This sandbox has no `cargo`/`rustc`, `fastboot`, `adb`, `mtkclient`,
  `qemu-system-aarch64`, `dtc`, `sgdisk`, `cmake`, `clang`, `lld`,
  `mkfs.f2fs`, `simg2img`, `lpunpack`, `avbtool`, `unpack_bootimg`, or `cpio`;
  all build/test evidence below comes from GitHub Actions (Ubuntu 26.04.1,
  `rustc 1.100.0` / `cargo 1.100.0`).

## Public sources named

- AVB header layout: **AOSP `platform_external_avb`**, mirrored as
  `LineageOS/android_external_avb`, file `libavb/avb_vbmeta_image.h`, ref
  `lineage-21.0`. Consulted through the GitHub contents API. The synthetic
  vbmeta writer/parser use its block-relative offsets and 64-byte alignment.
- Generic Linux GPT type GUID: **UAPI Group, Discoverable Partitions
  Specification (UAPI.2)**, “Generic Linux Data Partition”
  `0fc63daf-8483-4772-8e79-3d69d8477de4`. Android-specific GUIDs remain
  `TODO(verify)`.
- No public MediaTek, mtkclient, or kernel documentation has been consulted
  in this session.

See `docs/SOURCES.md`, `docs/SECTION_8.md`, `docs/PHASE1.md`, and the other
`docs/` files for the full restatement, repository tree, dependency list,
roadmap, per-crate reports, and build/test/CLI reports.

## License

MIT — see the reused `LICENSE` file.

**Phase 1 stops here.** Works, stubs, and limits are summarized at the end of
`docs/PHASE1.md`; wait for `continue` before Phase 2.
