# Section 8 — restatement, repository tree, toolchain, roadmap

## 8.1 Restatement of the task

Deliver **Phase 1** of a greenfield Rust workspace called `selene-vm` for a
host-side virtual Xiaomi Redmi 10 2022 (`selene`) device. The original `main`
contained only `LICENSE` (MIT, © 2026 jzadl); that empty state is intentional
and the license is reused. Phase 1 must provide:

- complete Rust sources and tests for the user's machine;
- repaired `REF-DUMP-1` fixture and a deterministic profile-import flow that
  generates a fresh per-device serial/token (never copies fixture identity);
- GPT, boot image, AVB, super, image/overlay, device state, doctor,
  `flash-offline`, `dt-to-toml`, `dt-trim`, and testkit CLI paths;
- synthetic **STUB** build output and conformance tests that **SKIP** when
  host binaries are absent;
- green CI, README, `docs/` per phase, generated `selene.toml`, per-crate
  build/run/expected-output reports, and final import/doctor/flash-offline
  reports;
- explicit `TODO(verify)` for DTS/boot.img facts, fail-closed DTS generator and
  `selene-dt-trim`, dormant fastbootd variables, and no guessed `is-logical`,
  logical group sizes, or Virtual A/B without real LP metadata;
- Phase 2/3/4 as `UNSUPPORTED` scaffolding only, then stop at phase end and
  wait for `continue`.

Active branch: `arena/d5ae37ae-selene-vm`, branched from `main` base
`db01ef9de881d7148571bb919838c7ed197029be`. PR target:
`https://github.com/jzadl/selene-vm/pull/new/arena/d5ae37ae-selene-vm`.
Every file made in this session is committed and pushed to that branch.

## 8.2 Repository tree (REUSED / NEW markers)

`[REUSED]` = existed on original `main`; `[NEW]` = added for Phase 1.
`target/`, `.git/`, and generated `Cargo.lock` are intentionally not committed.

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
[NEW] crates/selene-dt/Cargo.toml
[NEW] crates/selene-dt/src/bin/selene-dt-trim.rs
[NEW] crates/selene-dt/src/lib.rs
[NEW] crates/selene-fastboot/Cargo.toml
[NEW] crates/selene-fastboot/src/lib.rs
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
[NEW] crates/selene-testkit/src/bin/selene-testkit.rs
[NEW] crates/selene-testkit/src/lib.rs
[NEW] crates/selene-vm/Cargo.toml
[NEW] crates/selene-vm/src/fixtures.rs
[NEW] crates/selene-vm/src/main.rs
[NEW] crates/selene-vm/tests/phase1.rs
[NEW] docs/BUILD_AND_TEST_REPORT.md
[NEW] docs/PHASE1.md
[NEW] docs/PHASE1_CLI_REPORTS.md
[NEW] docs/PHASE1_CRATE_REPORTS.md
[NEW] docs/PHASE2.md
[NEW] docs/PHASE3.md
[NEW] docs/PHASE4.md
[NEW] docs/SECTION_8.md
[NEW] docs/SOURCES.md
[NEW] fixtures/selene-getvar-ref1.txt
[NEW] reports/avb-inspect.txt
[NEW] reports/avb-verify-broken-hash.txt
[NEW] reports/bootimg-inspect.txt
[NEW] reports/build.txt
[NEW] reports/device-create.txt
[NEW] reports/device-wipe.txt
[NEW] reports/doctor-corrupt-boot.txt
[NEW] reports/doctor.txt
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
[NEW] reports/profile-validate.txt
[NEW] reports/snapshot-byte-check.txt
[NEW] reports/test.txt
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
- CI actually used `rustc 1.100.0` / `cargo 1.100.0` on `ubuntu-26.04`.
- Local sandbox has **no** `cargo`/`rustc`; build/test evidence is remote.

### Workspace dependencies (`[workspace.dependencies]`)

| Crate | Version | Used for |
| --- | --- | --- |
| `anyhow` | 1.0 | error propagation |
| `thiserror` | 1.0 | typed image/GPT errors |
| `serde` | 1.0 (derive) | profile / metadata serialization |
| `serde_json` | 1.0 | testkit reports |
| `toml` | 0.8 | `selene.toml`, scenarios |
| `clap` | 4.5 (derive) | all CLIs |
| `crc32fast` | 1.4 | GPT / sparse / LP checksums |
| `sha2` | 0.10 | GUIDs, digests, vbmeta |
| `hex` | 0.4 | GUID / hash formatting |
| `byteorder` | 1.5 | binary headers |
| `num-bigint` | 0.4 | AVB RSA stub |
| `tracing`, `tracing-subscriber` | 0.1 / 0.3 | declared for later phases, currently unused |
| `tempfile` | 3.10 | dev-dependency for all crates |

Local path dependencies connect `selene-vm` to the nine Phase 1 libraries,
`selene-gpt` to `selene-profile`, and `selene-dt` to `selene-bootimg`.

### Host tools (assumed for the user's machine, absent here)

`cargo`, `rustc`, `git`, `gh`; optional conformance tools `fastboot`, `adb`,
`mtkclient`, `qemu-system-aarch64`, `dtc`, `sgdisk`, `cmake`, `clang`, `lld`,
`mkfs.f2fs`, `simg2img`, `lpunpack`, `avbtool`, `unpack_bootimg`, `cpio`.
Conformance is **SKIP** while a binary is missing. Fedora/Ubuntu package sets
are assumed but not verified in this sandbox.

### Public sources consulted

- AOSP `platform_external_avb` (`LineageOS/android_external_avb`,
  `libavb/avb_vbmeta_image.h`, ref `lineage-21.0`) for vbmeta layout.
- UAPI Group **UAPI.2 Discoverable Partitions Specification** for the
  Generic Linux Data Partition GUID.
- No MediaTek / mtkclient / kernel documentation consulted. Full detail:
  `docs/SOURCES.md`.

## 8.4 Roadmap with estimates

Estimates are rough developer-time order-of-magnitude, **not commitments**,
and assume the listed blocking inputs exist.

| Phase | Status | Scope | Estimate | Blocking inputs |
| --- | --- | --- | --- | --- |
| Phase 1 | **DELIVERED** | Offline profile, GPT, boot/AVB/super validation, overlay disk, doctor, flash-offline, testkit, CI, docs, reports | delivered in this branch; ~1 day of agent work plus CI iterations | none for offline path |
| Phase 2 | `UNSUPPORTED` scaffold | fastbootd/BROM transport, TCP first, USB/IP unsupported, live variables, scatter parsing | ~2–3 developer-weeks | USB IDs/descriptors, BROM/LK traces, real preloader/lk, public source review |
| Phase 3 | `UNSUPPORTED` scaffold | QEMU `virt` boot, trimmed DTS, virtio block, QMP/serial | ~3–5 developer-weeks | verified DTS/DTB, boot header, kernel, AVB keys, real LP metadata |
| Phase 4 | `UNSUPPORTED` scaffold | conformance matrix, cross-distro CI, clippy/rustfmt/MSRV, packaging, releases | ~1–2 developer-weeks | Phases 2–3 real, full host toolchain, stock firmware/key/DTS set |

Phase 1 deliberately stops here. Phase 2/3/4 crates compile and report
`UNSUPPORTED`; no behavior beyond Phase 1 is implemented. Wait for `continue`.
