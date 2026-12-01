# Green build and test report (Phase 1 + Phase 2)

## Environment

The local Arena sandbox has **no Rust toolchain** (`cargo`, `rustc` absent) and
no Android/QEMU host tools, so no local `cargo build` / `cargo test` was run.
All evidence below comes from GitHub Actions on the fixed branch
`arena/d5ae37ae-selene-vm`.

- Runner: `ubuntu-26.04` (image `ubuntu-26.04`, version `20261116.202.1`).
- Toolchain: `rustc 1.100.0 (0ef1bc386 2026-11-09)`,
  `cargo 1.100.0 (3acc79c0c 2026-11-05)`.
- Workspace `rust-toolchain.toml` asks for `stable` with `rustfmt`/`clippy`;
  `Cargo.toml` declares MSRV `1.74`.
- CI workflow: `.github/workflows/ci.yml`, job `Cargo workspace tests`,
  command `cargo test --workspace --all-targets`.
- Reports workflow: `.github/workflows/reports.yml`, job `Generate CLI reports`,
  dispatch-only via `if: github.event_name == 'workflow_dispatch'`. It builds,
  tests, runs the real CLI, writes `reports/`, and commits generated outputs.

## Build

`reports/build.txt` is the full `cargo build -p selene-vm` log from the reports
workflow. It resolves 67 crates.io packages, compiles all 12 workspace
members, and finishes successfully with no build warnings. The CI test job
separately reports `Finished 'test' profile [unoptimized + debuginfo] target(s)`
in ~28–43 s depending on cache warmth.

## Tests

`reports/test.txt` is the full `cargo test --workspace --all-targets` log.
Every `test result:` line is `ok`; **103 tests passed, 0 failed, 0 ignored**.

| Target | Tests |
| --- | --- |
| `selene-avb` lib | 6 |
| `selene-bootimg` lib | 6 |
| `selene-brom` lib | 8 |
| `selene-brom` integration `tests/conformance.rs` | 1 |
| `selene-dt` lib | 4 |
| `selene-dt` bin `selene-dt-trim` | 1 |
| `selene-fastboot` lib | 15 |
| `selene-fastboot` integration `tests/conformance.rs` | 1 |
| `selene-fastboot` integration `tests/tcp_roundtrip.rs` | 1 |
| `selene-gpt` lib | 5 |
| `selene-image` lib | 14 |
| `selene-profile` lib | 22 |
| `selene-profile` bin `selene-dt-to-toml` | 1 |
| `selene-qemu` lib | 1 |
| `selene-super` lib | 6 |
| `selene-testkit` lib | 4 |
| `selene-testkit` bin `selene-testkit` | 1 |
| `selene-vm` main | 4 |
| `selene-vm` integration `tests/phase1.rs` | 1 |
| `selene-vm` integration `tests/phase2.rs` | 1 |
| **Total** | **103** |

Phase 2 adds protocol/backend/client/server unit tests, a real TCP client/server
round-trip test, external-tool SKIP tests, BROM/scatter parser tests, the AOSP
LP constant regression test, the Phase 2 testkit scenario, and CLI acceptance.
`phase2_end_to_end_acceptance` drives the real binary through fastboot/BROM
status, device create, GPT create, TCP selftest, scatter parse, conformance
SKIP policy, and the 8-step `phase2.toml` scenario.

## Green CI and reports runs

- `45910161259` — first fully green Phase 1 workspace test run.
- `45910876561` — green after AOSP-conformant vbmeta alignment.
- `45910991018` — green after silencing the test-only warning.
- `45911827679` — Phase 1 reports workflow: 76 tests and CLI reports.
- `45917027845` — first green Phase 2 workspace test run after protocol fixes.
- `45917286569` — green after Phase 2 report-generator changes.
- `45918287551` — green after correcting AOSP LP geometry magic and naming the
  public liblp source; 103 tests.
- `45918402425` — Phase 1+2 reports workflow: build, 103 tests, all CLI
  reports, and generated `reports/` + `selene.toml` committed as `2a720d0`.

The only annotation on green runs is the nonfatal
`actions/checkout@v4` / `actions/upload-artifact@v4` Node.js 20 deprecation
notice.

## Conformance SKIP policy

Tests that would require `fastboot`, `adb`, `mtkclient`,
`qemu-system-aarch64`, `dtc`, `sgdisk`, `cmake`, `clang`, `lld`,
`mkfs.f2fs`, `simg2img`, `lpunpack`, `avbtool`, `unpack_bootimg`, or `cpio`
are **SKIP** in this environment. `reports/fastboot-conformance.txt` reports
`[SKIP] external fastboot binary not found`; `reports/brom-conformance.txt`
reports `[SKIP] mtkclient import failed`. No conformance claim against a real
phone or stock firmware is made.
