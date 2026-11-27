# selene-vm

`selene-vm` is a greenfield Rust workspace for a **host-side virtual Xiaomi
Redmi 10 2022 (`selene`) device**. Phase 1 and Phase 2 are delivered on this
branch. Phase 1 builds a reproducible device profile from the repaired
`REF-DUMP-1` `fastboot getvar all` dump, writes a virtual GPT, flashes synthetic
STUB images offline, validates boot/AVB/super/GPT structure, and provides
snapshot / wipe / restore over a sparse copy-on-write disk overlay. Phase 2 adds
an AOSP-faithful **fastboot TCP v1 client/server**, profile-driven live variables,
bounded virtual flashing/erasing, slot handling, a conservative fail-closed
MediaTek scatter parser, CLI commands, tests, and generated reports.

**Phase 3 (QEMU boot) and Phase 4 (polish/conformance) remain `UNSUPPORTED`
scaffolding.** USB, UDP, USB/IP, real BROM/DA, hardware-in-the-loop conformance,
and QEMU boot are not implemented. Phase 2 was delivered on the fixed active
branch `arena/d5ae37ae-selene-vm`; no separate phase-2 branch was created.

The repository originally contained only `LICENSE` (MIT, © 2026 jzadl). That
file is the only reused artifact; every other file is new.

## Architecture

```text
  fixtures/selene-          +---------------------------+      selene.toml
  getvar-ref1.txt --------> | selene-profile            | ------------------+
  (REF-DUMP-1, 204         | getvar / import / dt      |                  |
   ordered lines)          +---------------------------+                  v
  fixtures/selene-          +--------------------------------------------------+
  scatter-stub.txt --------> | selene-vm CLI                                   |
                             | Phase 1: import/export/validate, device/image,  |
                             | gpt, bootimg, avb, super, fixtures, flash,     |
                             | doctor, dt-to-toml, dt-trim, testkit           |
                             | Phase 2: fastboot, brom                        |
                             +--------------------------------------------------+
                                  |          |          |          |
                                  v          v          v          v
                          +-----------+ +----------+ +----------+ +------------+
                          | selene-   | | selene-  | | selene-  | | selene-    |
                          | image     | | gpt      | | bootimg  | | avb        |
                          | overlay   | | CRC      | | v0/v3    | | libavb     |
                          +-----------+ +----------+ +----------+ +------------+
                                  |          |          |          |
                                  v          v          v          v
                          +--------------------------------------------------+
                          | selene-super / selene-dt / selene-testkit         |
                          | LP metadata, DTS fail-closed, phase1+2 scenarios  |
                          +--------------------------------------------------+

  Phase 2 transport boundary:
      selene-fastboot  TCP FB01 client/server + ProfileDiskBackend
      selene-brom      fail-closed scatter parser + real-BROM UNSUPPORTED
      selene-qemu      Phase 3 UNSUPPORTED scaffold
```

`disk.base.img` holds immutable factory geometry (including the GPT);
`disk.overlay.img` holds every flashed payload and guest write. The preloader
family is mapped to separate `emmc-boot1.img` / `emmc-boot2.img` files
(DERIVED, `TODO(verify)`). The Phase 2 TCP backend writes to the same overlay,
never to a physical phone.

## Quick start (on a machine with Rust)

```sh
# Build and test the whole workspace (103 tests, green on GitHub Actions).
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

# Phase 2: status, one-process TCP selftest, and input-driven scatter parse.
cargo run -p selene-vm -- fastboot status
cargo run -p selene-vm -- brom status
cargo run -p selene-vm -- fastboot selftest --device selene \
  --profile selene.toml --out .selene-vm/phase2-selftest.txt
cargo run -p selene-vm -- brom parse-scatter \
  fixtures/selene-scatter-stub.txt --out .selene-vm/scatter.json

# Optional: run a real TCP server, then query it with the built-in client.
cargo run -p selene-vm -- fastboot serve --device selene \
  --profile selene.toml --listen 127.0.0.1:5554 \
  --port-file .selene-vm/fastboot-port.txt
cargo run -p selene-vm -- fastboot --server \
  "$(cat .selene-vm/fastboot-port.txt)" getvar version
```

The checked-in `selene.toml`, `reports/*.txt`, `reports/fastboot-vars.json`, and
`reports/scatter.json` are real outputs from the `reports.yml` workflow
(`workflow_dispatch` on this branch). Re-run that workflow to regenerate them;
the workflow commits `reports/` and `selene.toml` back to the branch.

## Fidelity and limits

- **EXACT** from REF-DUMP-1: 204 ordered getvar lines, 61 partition size/type
  pairs, 46 `has-slot` entries, asymmetric `tee_a`/`tee_b` and
  `logo_a`/`logo_b`, A/B state, empty `variant` / `version-preloader`,
  kaeru/spoofing flags.
- **FAITHFUL (implemented subset)** to the reviewed AOSP TCP v1 framing:
  `FB01` handshake, 8-byte big-endian length frames, 4096-byte command cap,
  256-byte response cap, `OKAY` / `FAIL` / `INFO` / `TEXT` / 12-byte `DATA`,
  and synchronous host-driven `getvar`, `download`, `flash`, `erase`,
  `set_active`, `continue`, and `reboot` flows. This is **not** a full AOSP
  fastboot implementation; OEM commands, `upload`, UDP, USB, and USB/IP are
  `UNSUPPORTED`.
- **DERIVED**: reverse-order cumulative GPT offsets, `pgpt`/`sgpt` wrappers,
  preloader eMMC boot mapping, Virtual A/B hint from a single `super`.
- **STUB / TODO(verify)**: DTS, memory map, IRQs, cmdline, USB IDs and
  descriptors, boot header version, AVB keys, real LP metadata, Android-specific
  GPT type GUIDs, scatter addresses, BROM/LK traces, and MediaTek USB/DA facts.
- Fastbootd-only `is-logical:*` variables are dormant by default and derived
  only from a supplied real `super.img` via AOSP LP metadata; no `is-logical`,
  logical size, group, or Virtual A/B value is guessed.
- `set_active` validates A/B suffixes and slot count but deliberately does not
  emulate kaeru/LK lock-state enforcement; it returns an INFO warning instead.
- Virtual `erase` is bounded to 1 MiB by default; `--full-erase` can be very
  large and is a STUB, not a verified eMMC erase.
- The DTS generator and `selene-dt-trim` **fail closed**: without a real DTS
  they emit no guessed register addresses.
- Conformance tests that need host binaries **SKIP** when those binaries are
  absent. This sandbox has no `cargo`/`rustc`, `fastboot`, `adb`, `mtkclient`,
  `qemu-system-aarch64`, `dtc`, `sgdisk`, `cmake`, `clang`, `lld`,
  `mkfs.f2fs`, `simg2img`, `lpunpack`, `avbtool`, `unpack_bootimg`, or `cpio`;
  all build/test evidence comes from GitHub Actions (Ubuntu 26.04,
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
- Fastboot TCP and command flow: **AOSP `platform_system_core`** (GitHub mirror
  `aosp-mirror/platform_system_core`), files `fastboot/README.md`,
  `fastboot/device/commands.cpp`, `fastboot/fastboot.cpp`, ref `main`, commit
  `a3b721a32242006b59cb12bd62c9133632af3a2d`; README blob
  `6996d4a0024713cf53884985e05af214c720d3aa`.
- LP metadata fields: the same **AOSP `platform_system_core`** ref/commit,
  file `fs_mgr/liblp/include/liblp/metadata_format.h`, blob
  `8d77097ed67b047603d4571e514730ca98b63cf8`.
- MediaTek vocabulary only: **bkerler/mtkclient**, ref `main`, commit
  `f591dcffa90684ea6e6973c373dd06a8a0a5c640`, files
  `mtkclient/config/usb_ids.py` (blob
  `5e1dc51e293eb313f32647e40c2fcba4d00557bf`) and
  `mtkclient/config/brom_config.py` (blob
  `8bb0c14757a0839a67dc48bfe377d153f9ec274a`). No USB ID, BROM register, DA
  payload, or hardware address was copied.

See `docs/SOURCES.md`, `docs/SECTION_8.md`, `docs/PHASE1.md`,
`docs/PHASE2.md`, `docs/PHASE2_CLI_REPORTS.md`, and
`docs/PHASE2_CRATE_REPORTS.md` for source notes, repository tree, per-crate
reports, build/test/CLI reports, and the full works/stubs/limits list.

## License

MIT — see the reused `LICENSE` file.

**Phase 2 stops here.** Works, stubs, and limits are summarized at the end of
`docs/PHASE2.md`; wait for `continue` before Phase 3 or 4.
