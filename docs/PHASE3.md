# Phase 3 — real firmware, open-ended vendor generations, QEMU boot plan

**Status:** implemented with explicit `EXACT` / `FAITHFUL` / `STUB` /
`UNSUPPORTED` labels. A full Android userspace boot is **not claimed** on this
runner: `qemu-system-aarch64`, `fastboot`, `adb`, a GSI/system image,
`vbmeta.img`, and `super.img`/`lpdump` are absent. The reports workflow
installs `dtc` and runs the real DTB decompile; the local sandbox has no
`dtc`, and its Python `fdt` output is labelled STUB. Missing QEMU host tools
and firmware produce clean `SKIP`, never a false `PASS`.

## What works

- **Real primary input.** GitHub Release tag `bootimg` assets were listed
  first, with exact sizes and SHA-256 values in `firmware/MANIFEST.toml`.
  `scripts/fetch-firmware.sh` obtains the exact API asset name/URL/digest,
  verifies size and SHA-256, stores binaries under gitignored `firmware/s/`
  and `firmware/r/`, and never commits them. The connected Dropbox mirror was
  used only to materialize the same bytes when direct asset download failed in
  the sandbox.
- **Real boot.img inspection and detection.** `scripts/firmware_inspect.py`
  reads AOSP v2 boot headers, gzip ramdisk CPIO entry names, `default.prop`,
  and the Android DT table. `selene-vm bootimg inspect` (without
  `--generation`) detects the overlay from OS version, patch level, cmdline,
  MIUI version, build fingerprint, and Android release string, then prints each
  value with `FIRMWARE:<generation>` provenance. `validate --generation s/r`
  and the real CLI outputs are in `docs/FIRMWARE_S_REPORT.md`. Ambiguous or
  absent detection asks for an explicit key and never picks a closest match.
- **Real DTB facts.** The v2 DTB section is split according to
  `dt_table_header`/`dt_table_entry` (no guessed FDT offset), decompiled with
  `dtc` in the reports workflow, and reported with node/property citations
  in `docs/DTB_S_REPORT.md` and `docs/DTB_R_REPORT.md`. The standalone
  `selene-dt-to-toml` and `selene-dt-trim` binaries as well as the
  `selene-vm dt-to-toml` / `dt-trim` commands run on those DTS files; the
  trim report lists every node kept, replaced, disabled, or stubbed and why.
- **Open-ended generation axis.** `profiles/selene/generations.toml` lists
  keys `s` and `r`. `gen-s.toml` / `gen-r.toml` hold all differing values over
  the shared `selene.toml` base: header/cmdline, fstab/vbmeta/super notes,
  init services, kernel config fragment, DTBO, and firmware manifest.
  Detection compares only TOML `[detection]` fields with real boot.img facts.
  Adding `t` needs a new overlay TOML and one manifest entry, zero Rust code
  changes. Ambiguous or absent detection prints `ASK` and never picks a closest
  match. Doctor warns on mixed generations.
- **S/R reconciliation.** The user said `r` = MIUI 12-era vendor and `s` =
  MIUI 13/14-era vendor; letters are not Android versions. S firmware header
  says Android 12.0.0 / 2024-04 with a MIUI 14 fingerprint; public listings
  say Android 13 and the ramdisk contains conflicting `13` props. Detection
  continues with firmware values. A real R boot.img was supplied, so R header
  and DTB facts are `FIRMWARE:r`; full R boot still SKIPs and names
  `boot.img`, `vendor_boot.img if any`, `vbmeta`, `super/lpdump output`, and
  `system.img or GSI system.img`.
- **QEMU launch plan.** `crates/selene-qemu` builds `qemu-system-aarch64 -M
  virt` argv with `cortex-a76`, KVM only on aarch64 hosts else TCG, direct
  `-kernel/-initrd/-dtb/-append`, virtio-blk, PL011 `ttyAMA0` with `earlycon`,
  `serial.log`, QMP socket, user-mode virtio-net with forwarded ADB, headless
  display, optional `--gdb`, `--trace`, `--no-kvm`, and a permissive/enforcing
  SELinux cmdline switch. A minimal bootloader stage reads the virtual disk
  through virtio-blk to exercise real GPT partitions and A/B suffixes; this is
  STUB, not MediaTek LK.
- **Storage/init shims.** `profiles/selene/storage-shim.toml` drives a tiny
  `newc` CPIO initramfs that creates `/dev/block/by-name/*` links and `_a/_b`
  aliases. `profiles/selene/init-services.toml` drives `.rc` override stubs and
  disable entries. Tradeoffs are documented in the TOML and emitted by
  `selene-vm phase3 initramfs`.
- **Boot reports.** `selene-vm boot` writes a boot report with a timeline,
  last 50 relevant log lines, failure classification (panic, init crash loop,
  SELinux denial storm, missing partition, AVB failure, ADB unreachable),
  grouped `avc: denied` source/target counts, and pstore/ramoops extraction.
  `serial.log`, live tail, QMP `savevm`/`loadvm`, and overlay rewind are wired
  through `selene-vm phase3 snapshot`.
- **Tests.** Unit tests cover the generation axis, ambiguity/no-closest
  behavior, Android DT table splitting, QEMU argv/accel/SELinux/virtio,
  service filtering, failure classification, AVC grouping, CPIO output, QMP
  snapshots, and SKIP reports. Integration tests drive the real binary without
  firmware. `crates/selene-testkit/scenarios/phase3.toml` is parametrized over
  every manifest generation; S uses real boot.img/DTS, R boots SKIP.

## Stubs and deliberate limits

- `QEMU virt`, GICv3, ARM arch timer, PL011, virtio-mmio/net/blk, and the
  `cortex-a76` CPU are `STUB`/`SPEC` replacements. The real DTB has A55 little
  and A75 big cores; QEMU supports `cortex-a76` as a big-core stand-in but does
  not reproduce MT6768 big.LITTLE, clocks, PMIC, MSDC, errata, or timing.
- `selene-kconfig-vm.fragment` cites the real S kernel's embedded IKCONFIG
  payload (`reports/kconfig-fragment-s.json`: 1,600 config lines found) with
  `FAITHFUL` provenance. QEMU-virt additions are SPEC/STUB and every option has
  an explanation; the exact kernel source commit is still `TODO(verify)`. The
  generic arm64 fallback is in `docs/GENERIC_KERNEL_FALLBACK.md` with exact
  `gregkh/linux` tag/commit/tarball SHA-256.
- A GSI/fresh AOSP system reaching `sys.boot_completed=1`, `adb shell getprop`,
  recovery userspace, and broken-fstab acceptance are **SKIP** here because the
  exact required images and host tools are absent. The CLI says `SKIP`, lists
  missing files/tools, and writes a classified report; it does not claim PASS.
- Snapshot rewind is a plan over QMP plus the existing copy-on-write overlay;
  "seconds" is a DERIVED/STUB estimate until a live QEMU acceptance run exists.
- virtio-gpu is not enabled; headless boot is first. USB/IP, real BROM/DA,
  hardware-in-the-loop, and real fastboot conformance remain UNSUPPORTED.
- Synthetic fixtures are STUBs and never for real phones. Firmware binaries
  are gitignored; only the checksum manifest is committed.

## Provenance and fidelity

- EXACT: release asset bytes, boot.img header fields, ramdisk presence,
  `default.prop` values, DTB table fields, and DTS node/property values.
- FAITHFUL: AOSP header/DT-table parsers, `dtc` decompile, and `selene-dt-trim`
  transformation with a complete node report.
- STUB / SPEC: QEMU virt devices, trimmed DTS replacements, initramfs links,
  service overrides, QEMU-virt kconfig additions (real S IKCONFIG lines are
  FAITHFUL), QMP snapshot timing, and boot-mode shims.
- UNSUPPORTED / TODO(verify): stock kernel source/config, vbmeta/AVB keys,
  real LP metadata and Virtual A/B snapshots, R vendor init policy, GSI images,
  USB IDs, DA/BROM traces, and any hardware register not in the supplied DTB.
- Every data value is labelled `REF-DUMP-1`, `FIRMWARE:<generation>` with
  file/field, `DERIVED`, or `TODO(verify)`.

## Evidence

- `reports/test.txt`, `reports/testkit-phase3.txt`,
  `reports/phase3-bootimg-inspect-s.txt`,
  `reports/phase3-bootimg-validate-s.txt`,
  `reports/s-dt-trim-report.txt`, `reports/r-dt-trim-report.txt`,
  `reports/phase3-selene-dt-trim-s.txt`,
  `reports/phase3-selene-dt-to-toml-s.txt`, `reports/phase3-boot-s.md`,
  `reports/phase3-boot-r.md`, and `reports/phase3-launch-*.json` are real
  CLI/CI outputs.
- Green GitHub Actions evidence for this branch is in the `selene-vm CI` and
  `Phase 1+2+3 CLI reports` workflow runs; `reports/test.txt` and
  `reports/build.txt` are captured from the reports runner. The final task
  response names the exact run IDs for the final HEAD.

## Stop condition

Phase 3 is complete to the evidence available from the supplied boot.img
assets. At each phase end we stop, summarize works/stubs/limits, and wait for
`continue` before Phase 4.
