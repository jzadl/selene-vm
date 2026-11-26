# Green build and test report

## Environment

The local Arena sandbox has **no Rust toolchain** (`cargo`, `rustc` absent) and
no Android/QEMU host tools, so no local `cargo build` / `cargo test` was run.
All evidence below comes from GitHub Actions on the branch
`arena/d5ae37ae-selene-vm`.

- Runner: `ubuntu-26.04` (image `ubuntu-26.04`, version `20261116.202.1`).
- Toolchain: `rustc 1.100.0 (0ef1bc386 2026-11-09)`,
  `cargo 1.100.0 (3acc79c0c 2026-11-05)`.
- Workspace `rust-toolchain.toml` asks for `stable` with `rustfmt`/`clippy`;
  `Cargo.toml` declares MSRV `1.74`.
- CI workflow: `.github/workflows/ci.yml`, job `Cargo workspace tests`,
  command `cargo test --workspace --all-targets`.

## Build

`reports/build.txt` is the full `cargo build -p selene-vm` log from the reports
workflow. It resolves 67 crates.io packages, compiles all 12 workspace
members, and finishes successfully. The CI test job separately reports
`Finished 'test' profile [unoptimized + debuginfo] target(s)` in ~28–43 s
depending on cache warmth.

## Tests

`reports/test.txt` is the full `cargo test --workspace --all-targets` log.
Every `test result:` line is `ok`; **76 tests passed, 0 failed, 0 ignored**.

| Target | Tests |
| --- | --- |
| `selene-avb` lib | 6 |
| `selene-bootimg` lib | 6 |
| `selene-brom` lib | 1 |
| `selene-dt` lib | 4 |
| `selene-dt` bin `selene-dt-trim` | 1 |
| `selene-fastboot` lib | 1 |
| `selene-gpt` lib | 5 |
| `selene-image` lib | 14 |
| `selene-profile` lib | 22 |
| `selene-profile` bin `selene-dt-to-toml` | 1 |
| `selene-qemu` lib | 1 |
| `selene-super` lib | 5 |
| `selene-testkit` lib | 3 |
| `selene-testkit` bin `selene-testkit` | 1 |
| `selene-vm` main | 4 |
| `selene-vm` integration `tests/phase1.rs` | 1 |
| **Total** | **76** |

The integration test `phase1_end_to_end_acceptance` drives the real
`selene-vm` binary through import, re-export/diff, validation, synthetic build,
device create, GPT create/verify, flash-offline, doctor, snapshot/wipe/restore,
corrupt boot.img, and broken vbmeta hash. It passed in 1.94 s.

## Green CI runs

- `45910161259` — first fully green workspace test run.
- `45910876561` — green after AOSP-conformant vbmeta alignment.
- `45910991018` — green after silencing the test-only warning.
- `45911827679` — `Phase 1 CLI reports` workflow: build, 76 tests, all CLI
  reports, commit of `reports/` and `selene.toml`.

The only annotation on green runs is the nonfatal
`actions/checkout@v4` Node.js 20 deprecation notice.

## Conformance SKIP policy

Tests that would require `fastboot`, `adb`, `mtkclient`,
`qemu-system-aarch64`, `dtc`, `sgdisk`, `cmake`, `clang`, `lld`,
`mkfs.f2fs`, `simg2img`, `lpunpack`, `avbtool`, `unpack_bootimg`, or `cpio`
are **SKIP** in this environment. No conformance claim against a real phone
or stock firmware is made.
