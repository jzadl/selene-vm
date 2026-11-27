# selene-vm

`selene-vm` is a greenfield Rust workspace for a **host-side virtual Xiaomi
Redmi 10 2022 (`selene`) device**. Phases 1, 2, and 3 are delivered on this
branch. Phase 1 builds a reproducible device profile from the repaired
`REF-DUMP-1` `fastboot getvar all` dump, writes a virtual GPT, flashes synthetic
STUB images offline, validates boot/AVB/super/GPT structure, and provides
snapshot / wipe / restore over a sparse copy-on-write disk overlay. Phase 2 adds
an AOSP-faithful **fastboot TCP v1 client/server**, profile-driven live variables,
bounded virtual flashing/erasing, slot handling, conservative fail-closed
MediaTek scatter parsing, CLI commands, tests, and generated reports. Phase 3
adds real `bootimg` Release firmware facts, an open-ended `vendor_generation`
axis, DTB/DTS extraction and trimming, generation-aware profiles/CLI, QEMU
`virt` launch/report/snapshot plumbing, and clean SKIPs for missing tools/images.

**Phase 4 (polish/conformance) remains `UNSUPPORTED`.** A full Android userspace
boot, `sys.boot_completed=1`, `adb shell getprop`, graphical recovery userspace,
and hardware-in-the-loop conformance are not claimed. Flashing arbitrary raw or
sparse images (including `super.img`, `vbmeta.img`, kernels, and recoveries) is
implemented, but a flashed virtual partition is not proof that a real Android
userspace booted. The local x86_64 macOS runner has `qemu-system-aarch64`,
`dtc`, `fastboot`, and `adb`, but the installed QEMU lists only `tcg`; `--accel
auto` therefore reports MTTCG emulation and explicit `--accel kvm`/`--accel
hvf` fails cleanly instead of pretending native acceleration exists. Missing
host tools or images produce `SKIP`, never a false `PASS`. USB, UDP, USB/IP,
real BROM/DA, and physical-phone conformance remain `UNSUPPORTED`.

The repository originally contained only `LICENSE` (MIT, © 2026 jzadl). That
file is the only reused artifact; every other file is new.

## Architecture

```text
  fixtures/selene-          +---------------------------+      selene.toml
  getvar-ref1.txt --------> | selene-profile            | ------------------+
  (REF-DUMP-1, 204         | getvar/import/dt/generation                  |
   ordered lines)          +---------------------------+                  v
  GitHub Release bootimg     +--------------------------------------------------+
  + Dropbox mirror --------> | firmware/MANIFEST.toml + scripts               |
  (real S/R boot.img)        | header/DTB/ramdisk facts, checksum fetch       |
                             +---------------------------+                  |
  profiles/selene/ --------> | generations.toml + gen-s/r + dt-s/r + shims   |
                             +---------------------------+                  |
                             | selene-vm CLI                                   |
                             | Phase 1+2 commands, bootimg/validate,          |
                             | doctor/create/flash/fastboot/boot/phase3       |
                             +--------------------------------------------------+
                                  |          |          |          |
                                  v          v          v          v
                          +-----------+ +----------+ +----------+ +------------+
                          | selene-   | | selene-  | | selene-  | | selene-    |
                          | image/gpt | | bootimg  | | avb/super| | dt         |
                          +-----------+ +----------+ +----------+ +------------+
                                  |          |          |          |
                                  v          v          v          v
                          +--------------------------------------------------+
                          | selene-fastboot / brom / qemu / testkit            |
                          | TCP FB01, fail-closed scatter, QEMU virt plan,     |
                          | generation-parametrized Phase 3 scenario          |
                          +--------------------------------------------------+
```

`disk.base.img` holds immutable factory geometry (including the GPT);
`disk.overlay.img` holds every flashed payload and guest write. The preloader
family is mapped to separate `emmc-boot1.img` / `emmc-boot2.img` files
(DERIVED, `TODO(verify)`). Firmware binaries are gitignored and never
committed; only `firmware/MANIFEST.toml` with exact sizes/SHA-256 is checked in.

## Quick start (on a machine with Rust)

```sh
# Build and test the whole workspace (green on GitHub Actions).
cargo test --workspace --all-targets

# Import REF-DUMP-1 to a fresh per-device profile (new serial/token).
cargo run -p selene-vm -- import-getvar fixtures/selene-getvar-ref1.txt \
  --out selene.toml

# Phase 1/2 offline device, GPT, flash, doctor, fastboot selftest.
cargo run -p selene-vm -- profile-validate --profile selene.toml
cargo run -p selene-vm -- device create selene --profile selene.toml
cargo run -p selene-vm -- gpt create --device selene --profile selene.toml
cargo run -p selene-vm -- fixtures make-build --out build-out --profile selene.toml
cargo run -p selene-vm -- flash-offline build-out --device selene --profile selene.toml
cargo run -p selene-vm -- doctor build-out --device selene --profile selene.toml
cargo run -p selene-vm -- fastboot selftest --device selene --profile selene.toml

# Flash arbitrary artifacts: raw/sparse images, recovery/kernel aliases, slots.
cargo run -p selene-vm -- flash path/to/recovery.img --partition recovery \
  --device selene --profile selene.toml
cargo run -p selene-vm -- flash path/to/kernel.img --partition kernel --slot b \
  --device selene --profile selene.toml --dry-run

# Flash a fastboot ROM archive or extracted directory by parsing flash_all.sh.
cargo run -p selene-vm -- flash-fastboot path/to/rom.7z --device selene \
  --profile selene.toml --dry-run
cargo run -p selene-vm -- flash-fastboot path/to/rom.7z --device selene \
  --profile selene.toml --wipe --kaeru

# Phase 3: exact release assets, verified locally (binaries stay gitignored).
bash scripts/fetch-firmware.sh --generation all
python3 scripts/apply_generation_profiles.py
cargo run -p selene-vm -- phase3 generations
cargo run -p selene-vm -- bootimg inspect firmware/s/14.0.7.0.TKUMIXM_boot.img
cargo run -p selene-vm -- bootimg validate firmware/s/14.0.7.0.TKUMIXM_boot.img --generation s
cargo run -p selene-vm -- dt-to-toml --dts reports/s-dtb.dts --generation s \
  --profile selene.toml --out /tmp/phase3-dt-s.toml
cargo run -p selene-vm -- dt-trim --dts reports/s-dtb.dts --generation s \
  --out /tmp/phase3-qemu-s.dts --report /tmp/phase3-trim-s.txt
cargo run -p selene-dt --bin selene-dt-trim -- --dts reports/s-dtb.dts \
  --out /tmp/standalone-qemu-s.dts --report /tmp/standalone-trim-s.txt
cargo run -p selene-profile --bin selene-dt-to-toml -- --dts reports/s-dtb.dts \
  --profile selene.toml --out /tmp/standalone-dt-s.toml
cargo run -p selene-vm -- phase3 initramfs --generation s --out /tmp/shim-s.cpio
cargo run -p selene-vm -- boot --generation s --headless --kernel-only --mode android
cargo run -p selene-vm -- boot --generation r --headless --kernel-only --mode android
# Boot plan from flashed virtual partitions; no host GSI is required once
# boot/vbmeta/super are flashed. --plan-only never launches QEMU.
cargo run -p selene-vm -- boot --generation s --device selene --headless \
  --accel auto --plan-only
# --gpu is a SPEC virtio-gpu framebuffer stand-in, not real selene display.
cargo run -p selene-vm -- boot --generation s --device selene --headless \
  --accel tcg --gpu --plan-only
cargo run -p selene-vm -- testkit run \
  --scenario crates/selene-testkit/scenarios/phase3.toml --workdir .
```

`--generation` is available on `create`, `doctor`, `flash-offline`,
`fastboot serve`, `boot`, `bootimg`, `dt-to-toml`, `dt-trim`, and `phase3`.
When omitted, the boot.img is detected from TOML `[detection]` fields and the
result is printed. No/ambiguous detection asks for an explicit key; the CLI
never picks a closest match. Adding a third generation needs only a new overlay
TOML and one `generations.toml` entry, no Rust code changes.

`flash` writes one raw or sparse artifact to any flashable partition;
`--partition recovery` and `--partition kernel` warn and alias to `boot` because
selene has no separate recovery/kernel partitions. `flash-fastboot` accepts a
`.7z`/`.zip`/`.tar` fastboot ROM or an extracted directory, locates
`flash_all.sh`, and parses plain `flash <partition> <file>` / `erase <partition>`
calls plus `[ "$KAERU" = Y|N ] && flash ...` branches. It does **not** execute
shell code. Erase steps are skipped unless `--wipe` is given; the default is a
bounded 1 MiB `0xff` erase, and `--full-wipe` erases whole partitions.
`--dry-run` prints every bounds-checked step without writing.

`boot --accel auto|tcg|kvm|hvf` resolves the accelerator from the host and the
installed QEMU binary. KVM is only selected on Linux/aarch64 and HVF only on
macOS/aarch64; an explicit `--accel kvm` or `--accel hvf` fails cleanly on any
other host or when QEMU was built without that accelerator. `auto` falls back to
`-accel tcg,thread=multi` (MTTCG) and prints the reason; MTTCG is emulation, not
hardware acceleration. `--gpu` adds `virtio-gpu-pci` as a SPEC framebuffer
stand-in, and `--mode recovery` only changes the reported boot stages—neither
flags a real selene display or graphical recovery.

The checked-in `selene.toml`, `reports/*.txt`, `reports/*.json`,
`reports/*-dtb.dts`, generated `docs/FIRMWARE_S_REPORT.md`,
`docs/DTB_*_REPORT.md`, and `profiles/selene/selene-*.toml` are real outputs
from the `Phase 1+2+3 CLI reports` workflow (`workflow_dispatch` on this branch).
Re-run that workflow to regenerate them; the workflow commits reports/docs back
to the branch.

## Fidelity and limits

- **EXACT** from REF-DUMP-1: 204 ordered getvar lines, 61 partition size/type
  pairs, 46 `has-slot` entries, A/B state, kaeru/spoofing flags.
- **EXACT** from `FIRMWARE:s` / `FIRMWARE:r`: boot.img v2 header fields,
  Android version/patch level decoded from `os_version`, cmdline, gzip ramdisk
  presence of recovery/first-stage init, `default.prop` release/SDK/fingerprint,
  Android DT table count/size/offset, and DTS node/property values with
  path/line citations.
- **FAITHFUL (implemented subset)**: AOSP TCP v1 framing, AOSP boot image
  header/DT-table parsers, `dtc` decompile, and `selene-dt-trim` with a full
  KEEP/REPLACE/DISABLE/STUB node report.
- **DERIVED**: reverse-order cumulative GPT offsets, preloader eMMC boot
  mapping, generation detection fingerprints, QEMU virt command line, and
  copy-on-write rewind estimate.
- **STUB / TODO(verify)**: QEMU virt/PL011/GICv3/virtio replacements, initramfs
  by-name links, vendor init overrides, QEMU-virt additions to the kernel
  config fragment (real S IKCONFIG lines are FAITHFUL), GSI/system images,
  AVB keys, real LP metadata, Virtual A/B snapshots, R vendor init policy,
  USB IDs, scatter addresses, BROM/LK traces.
- `r`/`s` are user labels for vendor eras (MIUI 12 and MIUI 13/14), not Android
  versions. S header says Android 12.0.0 / 2024-04 while public MIUI 14
  listings say Android 13 and the ramdisk contains conflicting `13` props;
  `docs/FIRMWARE_S_REPORT.md` reports the conflict and detection continues with
  firmware values.
- R has a real boot.img and DTB, but full R boot SKIPs with exact missing files:
  `boot.img`, `vendor_boot.img if any`, `vbmeta`, `super/lpdump output`,
  `system.img or GSI system.img`, plus missing host tools.
- `selene-vm boot` writes a timeline, failure classification, grouped AVC
  denials, last 50 relevant serial lines, and pstore/ramoops notes. A kernel
  panic, init crash loop, SELinux denial storm, missing partition, AVB failure,
  or unreachable adbd is classified rather than silently passed.
- Missing any of `qemu-system-aarch64`, `dtc`, `fastboot`, or `adb` produces
  `SKIP`. On the current local runner those tools are present, but QEMU only
  lists `tcg`: `--accel auto` reports MTTCG emulation, and `--accel kvm`/`hvf`
  exits with an explicit host/QEMU capability error.
- `flash` and `flash-fastboot` copy bytes into the virtual CoW overlay with
  partition bounds checks; sparse `DontCare` chunks are skipped like fastboot.
  Erases default to bounded 1 MiB `0xff` fills, with `--full-wipe` for whole
  partitions. This is virtual-device state, not a claim about a physical phone.
- A flashed `boot_*`, `vbmeta_*`, or `super` partition satisfies the generation
  host-file checklist for the boot plan. The supplied LineageOS 24 fastboot ROM
  flashes 15 images and 4 bounded erases, then `boot --plan-only --generation s`
  reports `READY` with no missing files; that is a **plan**, not a booted
  Android userspace. A live MTTCG launch on this host produced no serial output
  and class `UNKNOWN`, so no userspace PASS is claimed.

## Public sources named

- AVB header layout: AOSP `platform_external_avb`, mirrored as
  `LineageOS/android_external_avb`, `libavb/avb_vbmeta_image.h`, ref
  `lineage-21.0`.
- GPT Linux data GUID: UAPI Group Discoverable Partitions Specification.
- Fastboot TCP and LP metadata: AOSP `platform_system_core` mirror, commit
  `a3b721a32242006b59cb12bd62c9133632af3a2d`.
- MediaTek vocabulary only: `bkerler/mtkclient`, commit
  `f591dcffa90684ea6e6973c373dd06a8a0a5c640`.
- Boot image header: AOSP `system/tools/mkbootimg` via
  `LineageOS/android_system_tools_mkbootimg`, ref `lineage-21.0`, commit
  `90054adc0017398ae868e990e85fd8dc58020c75`.
- DT table: Android Open Source Project DTB/DTBO partition documentation and
  AOSP `platform/system/libufdt` `dt_table.h`/`mkdtimg` README.
- QEMU `virt`: QEMU ARM `virt` documentation (GICv3, PL011, virtio-mmio,
  KVM-on-aarch64/TCG, `cortex-a76`); `dtc` and Python `fdt==0.3.3` fallback.
- Generic arm64 fallback: `gregkh/linux` tag `v6.6`, exact codeload tarball
  SHA-256 in `docs/GENERIC_KERNEL_FALLBACK.md`.
- Public MIUI listing used only for Android-version conflict notice:
  XiaomiROM `V14.0.7.0.TKUMIXM` page.

All public URLs, commits, blobs, and usage notes are in `docs/SOURCES.md`.
Phase 3 works/stubs/limits are in `docs/PHASE3.md`; stop and wait for
`continue` before Phase 4.
