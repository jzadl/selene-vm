# Section 8 — restatement, repository tree, toolchain, roadmap

## 8.1 Restatement of the task and current state

Build a greenfield Rust workspace called `selene-vm` for a host-side virtual
Xiaomi Redmi 10 2022 (`selene`) device. The original `main` contained only
`LICENSE` (MIT, © 2026 jzadl); that empty state is intentional and the license
is the only reused artifact. Section 8 and Phase 1 were delivered first; after
`continue`, Phase 2 was advanced on the same fixed active branch
`arena/d5ae37ae-selene-vm`, not a separate phase-2 branch.

Phase 1 delivered:

- complete Rust sources and tests for the user's machine;
- repaired `REF-DUMP-1` and deterministic profile import that generates a fresh
  per-device serial/token (never copies fixture identity);
- GPT, boot image, AVB, super, image/overlay, device state, doctor,
  `flash-offline`, `dt-to-toml`, `dt-trim`, and testkit CLI paths;
- synthetic **STUB** build output and conformance tests that **SKIP** when host
  binaries are absent;
- green CI, README, `docs/` per phase, generated `selene.toml`, per-crate
  build/run/expected-output reports, and final import/doctor/flash-offline
  reports;
- explicit `TODO(verify)` for DTS/boot.img facts, fail-closed DTS generator and
  `selene-dt-trim`, dormant fastbootd variables, and no guessed `is-logical`,
  logical group sizes, or Virtual A/B without real LP metadata.

Phase 2 delivered:

- AOSP-fastboot TCP v1 client/server and protocol model over TCP only:
  `FB01`, 8-byte big-endian frames, `OKAY`/`FAIL`/`INFO`/`TEXT`/`DATA`,
  command/response caps, `getvar`, `download`, `flash`, `erase`, `set_active`,
  `continue`, and `reboot`;
- profile-driven live variables, slot resolution, bounded virtual `0xFF`
  erase, sparse expansion, and writes into the Phase 1 overlay;
- optional `is-logical:*` derivation only from supplied real LP metadata;
- conservative fail-closed MediaTek scatter parsing with no guessed USB IDs,
  BROM registers, DA payloads, or hardware addresses;
- CLI commands, TCP integration/unit tests, a Phase 2 testkit scenario,
  generated reports, updated docs, and a refreshed `selene.toml`;
- explicit `UNSUPPORTED` for USB, UDP, USB/IP, real BROM/DA, QEMU boot, and
  hardware-in-the-loop conformance.

Standing constraints remain active: DTS/boot.img facts stay `TODO(verify)`;
the generator and `selene-dt-trim` fail closed; no guessed `is-logical`,
logical sizes, groups, Virtual A/B state, memory map, USB IDs, BROM/LK traces,
or scatter addresses; all files made in this session are committed and pushed;
and each phase end stops with works/stubs/limits until `continue`. Phase 3/4
behavior is not authorized.

Active branch: `arena/d5ae37ae-selene-vm`, branched from `main` base
`db01ef9de881d7148571bb919838c7ed197029be`. PR target:
`https://github.com/jzadl/selene-vm/pull/new/arena/d5ae37ae-selene-vm`.
Remote `main` has a Phase 1 PR merge, but this session never switches to it.

## 8.2 Repository tree (REUSED / NEW markers)

`[REUSED]` = existed on original `main`; `[NEW]` = added for Phase 1 or Phase
2. `target/`, `.git/`, `.selene-vm/`, and generated `Cargo.lock` are
intentionally not committed.

```text
[NEW] .github/workflows/ci.yml
[NEW] .github/workflows/reports.yml
[NEW] .gitignore
[NEW] Cargo.toml
[REUSED] LICENSE
[NEW] README.md
[NEW] crates/selene-avb/Cargo.toml
[NEW] crates/selene-avb/src/lib.rs
[NEW] crates/selene-bootimg/Cargo.toml
[NEW] crates/selene-bootimg/src/lib.rs
[NEW] crates/selene-brom/Cargo.toml
[NEW] crates/selene-brom/src/lib.rs
[NEW] crates/selene-brom/src/scatter.rs
[NEW] crates/selene-brom/tests/conformance.rs
[NEW] crates/selene-dt/Cargo.toml
[NEW] crates/selene-dt/src/bin/selene-dt-trim.rs
[NEW] crates/selene-dt/src/lib.rs
[NEW] crates/selene-fastboot/Cargo.toml
[NEW] crates/selene-fastboot/src/backend.rs
[NEW] crates/selene-fastboot/src/client.rs
[NEW] crates/selene-fastboot/src/conformance.rs
[NEW] crates/selene-fastboot/src/lib.rs
[NEW] crates/selene-fastboot/src/protocol.rs
[NEW] crates/selene-fastboot/src/selftest.rs
[NEW] crates/selene-fastboot/src/server.rs
[NEW] crates/selene-fastboot/tests/conformance.rs
[NEW] crates/selene-fastboot/tests/tcp_roundtrip.rs
[NEW] crates/selene-gpt/Cargo.toml
[NEW] crates/selene-gpt/src/guid.rs
[NEW] crates/selene-gpt/src/lib.rs
[NEW] crates/selene-image/Cargo.toml
[NEW] crates/selene-image/src/device.rs
[NEW] crates/selene-image/src/lib.rs
[NEW] crates/selene-image/src/sparse.rs
[NEW] crates/selene-profile/Cargo.toml
[NEW] crates/selene-profile/src/bin/selene-dt-to-toml.rs
[NEW] crates/selene-profile/src/dt.rs
[NEW] crates/selene-profile/src/getvar.rs
[NEW] crates/selene-profile/src/import.rs
[NEW] crates/selene-profile/src/lib.rs
[NEW] crates/selene-qemu/Cargo.toml
[NEW] crates/selene-qemu/src/lib.rs
[NEW] crates/selene-super/Cargo.toml
[NEW] crates/selene-super/src/lib.rs
[NEW] crates/selene-testkit/Cargo.toml
[NEW] crates/selene-testkit/scenarios/phase1.toml
[NEW] crates/selene-testkit/scenarios/phase2.toml
[NEW] crates/selene-testkit/src/bin/selene-testkit.rs
[NEW] crates/selene-testkit/src/lib.rs
[NEW] crates/selene-vm/Cargo.toml
[NEW] crates/selene-vm/src/fixtures.rs
[NEW] crates/selene-vm/src/main.rs
[NEW] crates/selene-vm/tests/phase1.rs
[NEW] crates/selene-vm/tests/phase2.rs
[NEW] docs/BUILD_AND_TEST_REPORT.md
[NEW] docs/PHASE1.md
[NEW] docs/PHASE1_CLI_REPORTS.md
[NEW] docs/PHASE1_CRATE_REPORTS.md
[NEW] docs/PHASE2.md
[NEW] docs/PHASE2_CLI_REPORTS.md
[NEW] docs/PHASE2_CRATE_REPORTS.md
[NEW] docs/PHASE3.md
[NEW] docs/PHASE4.md
[NEW] docs/SECTION_8.md
[NEW] docs/SOURCES.md
[NEW] fixtures/selene-getvar-ref1.txt
[NEW] fixtures/selene-scatter-stub.txt
[NEW] reports/avb-inspect.txt
[NEW] reports/avb-verify-broken-hash.txt
[NEW] reports/bootimg-inspect.txt
[NEW] reports/brom-conformance.txt
[NEW] reports/brom-parse-scatter.txt
[NEW] reports/brom-status.txt
[NEW] reports/build.txt
[NEW] reports/device-create.txt
[NEW] reports/device-wipe.txt
[NEW] reports/doctor-corrupt-boot.txt
[NEW] reports/doctor.txt
[NEW] reports/fastboot-conformance.txt
[NEW] reports/fastboot-selftest.txt
[NEW] reports/fastboot-serve.txt
[NEW] reports/fastboot-snapshot.txt
[NEW] reports/fastboot-status.txt
[NEW] reports/fastboot-vars.json
[NEW] reports/fixtures-make-build.txt
[NEW] reports/flash-offline.txt
[NEW] reports/getvar-export.txt
[NEW] reports/gpt-create.txt
[NEW] reports/gpt-verify.txt
[NEW] reports/image-read-before.txt
[NEW] reports/image-read-restored.txt
[NEW] reports/image-read-wiped.txt
[NEW] reports/image-restore.txt
[NEW] reports/image-snapshot.txt
[NEW] reports/import-getvar.txt
[NEW] reports/phase2-device-create.txt
[NEW] reports/phase2-gpt-create.txt
[NEW] reports/profile-validate.txt
[NEW] reports/scatter.json
[NEW] reports/snapshot-byte-check.txt
[NEW] reports/test.txt
[NEW] reports/testkit-phase2.txt
[NEW] rust-toolchain.toml
[NEW] scripts/generate_reports.sh
[NEW] selene.toml
```

## 8.3 Dependency and toolchain list

### Workspace / toolchain

- `Cargo.toml`: 12-member workspace, `resolver = "2"`, edition 2021,
  `rust-version = "1.74"`, MIT license, repository
  `https://github.com/jzadl/selene-vm`.
- `rust-toolchain.toml`: `channel = "stable"`, `profile = "minimal"`,
  components `rustfmt`, `clippy`. No nightly features.
- CI uses `rustc 1.100.0` / `cargo 1.100.0` on `ubuntu-26.04`.
- Local sandbox has **no** `cargo`/`rustc`; build/test evidence is remote.
- Current `reports/test.txt`: **103 tests, 0 failed, 0 ignored**.

### Workspace dependencies (`[workspace.dependencies]`)

| Crate | Version | Used for |
| --- | --- | --- |
| `anyhow` | 1.0 | error propagation |
| `thiserror` | 1.0 | typed image/GPT errors |
| `serde` | 1.0 (derive) | profile / metadata / scatter serialization |
| `serde_json` | 1.0 | testkit, snapshots, scatter JSON reports |
| `toml` | 0.8 | `selene.toml`, scenarios |
| `clap` | 4.5 (derive) | all CLIs |
| `crc32fast` | 1.4 | GPT / sparse / LP checksums |
| `sha2` | 0.10 | GUIDs, digests, vbmeta, LP checksums |
| `hex` | 0.4 | GUID / hash formatting |
| `byteorder` | 1.5 | binary headers |
| `num-bigint` | 0.4 | AVB RSA stub |
| `tracing`, `tracing-subscriber` | 0.1 / 0.3 | declared for later phases, currently unused |
| `tempfile` | 3.10 | dev-dependency for all crates |

Local path dependencies connect `selene-vm` to all 11 library crates,
`selene-fastboot` to `selene-profile`, `selene-image`, and `selene-super`,
`selene-gpt` to `selene-profile`, and `selene-dt` to `selene-bootimg`.

### Host tools (assumed for the user's machine, absent here)

`cargo`, `rustc`, `git`, `gh`; optional conformance tools `fastboot`, `adb`,
`mtkclient`, `qemu-system-aarch64`, `dtc`, `sgdisk`, `cmake`, `clang`, `lld`,
`mkfs.f2fs`, `simg2img`, `lpunpack`, `avbtool`, `unpack_bootimg`, `cpio`.
Conformance is **SKIP** while a binary/module is missing. Fedora/Ubuntu package
sets are assumed but not verified in this sandbox.

### Public sources consulted

- AOSP `platform_external_avb` (`LineageOS/android_external_avb`,
  `libavb/avb_vbmeta_image.h`, ref `lineage-21.0`) for vbmeta layout.
- UAPI Group **UAPI.2 Discoverable Partitions Specification** for the
  Generic Linux Data Partition GUID.
- AOSP `platform_system_core` (`aosp-mirror/platform_system_core`, ref `main`,
  commit `a3b721a32242006b59cb12bd62c9133632af3a2d`), files
  `fastboot/README.md` (blob `6996d4a0024713cf53884985e05af214c720d3aa`),
  `fastboot/device/commands.cpp`, `fastboot/fastboot.cpp`, and
  `fs_mgr/liblp/include/liblp/metadata_format.h` (blob
  `8d77097ed67b047603d4571e514730ca98b63cf8`) for TCP fastboot and LP fields.
- `bkerler/mtkclient` (ref `main`, commit
  `f591dcffa90684ea6e6973c373dd06a8a0a5c640`, `config/usb_ids.py` blob
  `5e1dc51e293eb313f32647e40c2fcba4d00557bf`, `config/brom_config.py` blob
  `8bb0c14757a0839a67dc48bfe377d153f9ec274a`) for MediaTek vocabulary only;
  no values copied.
- Full detail and exact point-of-use notes: `docs/SOURCES.md`.

## 8.4 Roadmap with estimates

Estimates are rough developer-time order-of-magnitude, **not commitments**,
and assume the listed blocking inputs exist.

| Phase | Status | Scope | Estimate | Blocking inputs |
| --- | --- | --- | --- | --- |
| Phase 1 | **DELIVERED** | Offline profile, GPT, boot/AVB/super validation, overlay disk, doctor, flash-offline, testkit, CI, docs, reports | delivered in this branch; ~1 day of agent work plus CI iterations | none for offline path |
| Phase 2 | **DELIVERED (implemented subset)** | AOSP TCP v1 client/server, profile variables, virtual flash/erase, slots, fail-closed scatter STUB, CLI, tests, reports | delivered on the fixed branch in this session | real USB IDs/descriptors, BROM/LK/USB traces, real scatter/DA payloads, host fastboot/mtkclient, real super.img for full fastbootd variables |
| Phase 3 | `UNSUPPORTED` scaffold | QEMU `virt` boot, trimmed DTS, virtio block, QMP/serial | ~3–5 developer-weeks | verified DTS/DTB, boot header, kernel, AVB keys, real LP metadata |
| Phase 4 | `UNSUPPORTED` scaffold | conformance matrix, cross-distro CI, clippy/rustfmt/MSRV, packaging, releases | ~1–2 developer-weeks | Phases 2–3 real, full host toolchain, stock firmware/key/DTS set |

**Phase 2 deliberately stops here.** Works, stubs, and limits are summarized in
`docs/PHASE2.md`; wait for `continue` before Phase 3 or Phase 4.
