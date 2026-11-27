# Phase 2 per-crate reports (current workspace)

For each changed workspace member: **source inventory**, **direct deps**,
**tests**, **build command**, **run command**, and **expected output**. Current
`test result` lines come from `reports/test.txt` (103/103 green). Commands are
run from the repository root with stable Rust. Unchanged Phase 1 crates are
listed in the summary table; their detailed historical reports remain in
`docs/PHASE1_CRATE_REPORTS.md`.

Common build/test forms:

```sh
cargo build -p <crate>
cargo test  -p <crate> --all-targets
cargo run   -p selene-vm -- <args>
```

Public source, named at the point of use: **AOSP `platform_system_core`**
(GitHub mirror `aosp-mirror/platform_system_core`), ref `main`, commit
`a3b721a32242006b59cb12bd62c9133632af3a2d`, files `fastboot/README.md` (blob
`6996d4a0024713cf53884985e05af214c720d3aa`),
`fastboot/device/commands.cpp`, `fastboot/fastboot.cpp`, and
`fs_mgr/liblp/include/liblp/metadata_format.h` (blob
`8d77097ed67b047603d4571e514730ca98b63cf8`). MediaTek vocabulary source, named
at the point of use: **bkerler/mtkclient**, ref `main`, commit
`f591dcffa90684ea6e6973c373dd06a8a0a5c640`, files
`mtkclient/config/usb_ids.py` (blob
`5e1dc51e293eb313f32647e40c2fcba4d00557bf`) and
`mtkclient/config/brom_config.py` (blob
`8bb0c14757a0839a67dc48bfe377d153f9ec274a`). No values were copied.

---

## 1. `selene-fastboot` (Phase 2 implementation)

- **Sources:** `Cargo.toml`, `src/lib.rs`, `src/protocol.rs`,
  `src/backend.rs`, `src/server.rs`, `src/client.rs`,
  `src/conformance.rs`, `src/selftest.rs`, `tests/conformance.rs`,
  `tests/tcp_roundtrip.rs`.
- **Direct deps:** `anyhow`, `serde`, `serde_json`, `selene-profile`,
  `selene-image`, `selene-super`; dev `tempfile`.
- **Public source used:** the AOSP `platform_system_core` fastboot files above
  for TCP v1 framing, command flow, `set_active`, and `-s tcp:`; the AOSP liblp
  header above for optional fastbootd `is-logical:*` derivation.
- **Tests:** 15 lib + 1 conformance + 1 TCP round-trip = **17**. Includes
  response/frame round trips, oversized frame rejection, malformed handshake
  rejection, memory-backend slot/flash/erase behavior, `getvar:all` and unknown
  variable dispatch, `DATA`-before-payload ordering, response-cap enforcement,
  transport policy, source-name assertions, external fastboot SKIP, and a real
  TCP client/server session ending in `continue`.
- **Build:** `cargo build -p selene-fastboot`.
- **Run:** through `selene-vm fastboot status|serve|getvar|download|flash|erase|set-active|snapshot|selftest|conformance`.
- **Expected output:** `FAITHFUL (TCP only)` for the reviewed AOSP subset;
  `USB`, `UDP`, and `USB/IP` `UNSUPPORTED`; `USB IDs TODO(verify)`; TCP selftest
  reports 204 ordered variables, `set_active:b`, and `current-slot -> b`.
  External fastboot conformance SKIPs when the host binary is absent.

## 2. `selene-brom` (Phase 2 fail-closed boundary)

- **Sources:** `Cargo.toml`, `src/lib.rs`, `src/scatter.rs`,
  `tests/conformance.rs`.
- **Direct deps:** `anyhow`, `serde`, `serde_json`; dev `tempfile`.
- **Public source used:** the `bkerler/mtkclient` files above for vocabulary
  only. No USB ID, BROM register, hwcode, DA payload, or address is copied.
- **Tests:** 8 lib + 1 conformance = **9**. Includes valid STUB scatter parse,
  duplicate/missing-name fail-closed cases, downloadable entry requiring
  `file_name`, checked-in 61-entry synthetic STUB fixture parse, explicit
  Phase 2 STUB status, BROM/DA fail-closed errors, public-source assertion, and
  mtkclient SKIP policy.
- **Build:** `cargo build -p selene-brom`.
- **Run:** `cargo run -p selene-vm -- brom status|parse-scatter|conformance`.
- **Expected output:** `STUB (scatter parser only)`; real handshake/DA/USB/IP
  `UNSUPPORTED/TODO(verify)`; scatter parser preserves 61 synthetic STUB
  entries and emits `TODO(verify)` warnings. mtkclient conformance SKIPs when
  the module is absent.

## 3. `selene-super` (AOSP LP correction)

- **Sources:** `Cargo.toml`, `src/lib.rs`.
- **Direct deps:** `anyhow`, `serde`, `sha2`, `byteorder`, `crc32fast`; dev
  `tempfile`.
- **Public source used:** the AOSP `platform_system_core` file
  `fs_mgr/liblp/include/liblp/metadata_format.h`, ref `main`, commit
  `a3b721a32242006b59cb12bd62c9133632af3a2d`, blob
  `8d77097ed67b047603d4571e514730ca98b63cf8`.
- **Tests:** **6** lib. Phase 2 added
  `aosp_liblp_constants_match_the_named_public_header`, which checks geometry
  magic `0x616c4467`, header magic `0x414C5030`, geometry size 4096, header size
  256, major version 10, sector size 512, and the named source/blob.
- **Build:** `cargo build -p selene-super`.
- **Run:** `cargo run -p selene-vm -- super validate build-out/super.img --profile selene.toml`.
- **Expected output:** 6 passing tests; synthetic pack/list/extract still round
  trips; real LP metadata remains `TODO(verify)`.

## 4. `selene-profile` (fidelity table refresh)

- **Sources:** `Cargo.toml`, `src/lib.rs`, `src/getvar.rs`, `src/import.rs`,
  `src/dt.rs`, `src/bin/selene-dt-to-toml.rs`.
- **Direct deps:** unchanged: `anyhow`, `clap`, `serde`, `toml`, `sha2`, `hex`;
  dev `tempfile`.
- **Phase 2 change:** `fidelity_entry("LP (super) metadata", ...)` names the
  exact AOSP liblp path/ref/commit/blob; fastbootd-only variables and BROM model
  entries are `STUB` with explicit dormant/UNSUPPORTED notes. Generated
  `selene.toml` was refreshed by the reports workflow.
- **Tests:** 22 lib + 1 bin = **23**.
- **Build:** `cargo build -p selene-profile`.
- **Run:** `cargo run -p selene-vm -- import-getvar fixtures/selene-getvar-ref1.txt --out selene.toml`.
- **Expected output:** 204 ordered entries, 61 partitions; generated profile
  contains the named AOSP liblp source in its fidelity table.

## 5. `selene-testkit` (Phase 2 scenario)

- **Sources:** `Cargo.toml`, `src/lib.rs`, `src/bin/selene-testkit.rs`,
  `scenarios/phase1.toml`, `scenarios/phase2.toml`.
- **Direct deps:** unchanged: `clap`, `anyhow`, `serde`, `toml`, `serde_json`;
  dev `tempfile`.
- **Tests:** 4 lib + 1 bin = **5**. Added `phase2_scenario_parses` to verify the
  8-step scenario and both `fastboot`/`brom` command groups.
- **Build:** `cargo build -p selene-testkit`.
- **Run:** `cargo run -p selene-vm -- testkit run --scenario crates/selene-testkit/scenarios/phase2.toml`.
- **Expected output:** `scenario: phase2 (8 / 8 steps passed)`; see
  `reports/testkit-phase2.txt`.

## 6. `selene-vm` (orchestrator CLI)

- **Sources:** `Cargo.toml`, `src/main.rs`, `src/fixtures.rs`,
  `tests/phase1.rs`, `tests/phase2.rs`.
- **Direct deps:** all 11 library crates (now including `selene-fastboot` and
  `selene-brom`) plus `anyhow`, `serde`, `toml`, `serde_json`, `clap`, `sha2`,
  `hex`, `byteorder`, `crc32fast`, `num-bigint`; dev `tempfile`.
- **Tests:** 4 main + 1 Phase 1 integration + 1 Phase 2 integration = **6**.
  `phase2_end_to_end_acceptance` drives status, device create, GPT create, TCP
  selftest, scatter parse, conformance SKIP, and testkit scenario.
- **Build:** `cargo build -p selene-vm` (full log in `reports/build.txt`).
- **Run:** `cargo run -p selene-vm -- --help`, then the commands in
  `docs/PHASE1_CLI_REPORTS.md` and `docs/PHASE2_CLI_REPORTS.md`.
- **Expected output:** Phase 1 headline reports plus `Phase 2 TCP fastboot
  selftest complete`, `parsed 61 scatter entries`, `8 / 8 steps passed`, and
  SKIP (not PASS) conformance lines.

## Current workspace test summary

| Crate / target | Tests |
| --- | --- |
| `selene-avb` lib | 6 |
| `selene-bootimg` lib | 6 |
| `selene-brom` lib + conformance integration | 9 |
| `selene-dt` lib + bin | 5 |
| `selene-fastboot` lib + 2 integration targets | 17 |
| `selene-gpt` lib | 5 |
| `selene-image` lib | 14 |
| `selene-profile` lib + bin | 23 |
| `selene-qemu` lib | 1 |
| `selene-super` lib | 6 |
| `selene-testkit` lib + bin | 5 |
| `selene-vm` main + 2 integration targets | 6 |
| **Total** | **103** |

- 12 crates, 103 tests, 0 failures.
- `cargo test --workspace --all-targets` is the single green gate.
- `Cargo.lock` is generated by CI and intentionally not committed.
- Conformance tests requiring absent host binaries are **SKIP**, not PASS.
