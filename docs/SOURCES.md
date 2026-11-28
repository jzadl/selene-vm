# Public sources consulted (named each time they are used)

The project deliberately distinguishes **device facts** (only REF-DUMP-1),
**public specifications** (named below), **input-driven STUBs**, and **guesses
we refuse to make** (`TODO(verify)`, `UNSUPPORTED`, fail-closed).

## 1. AOSP libavb vbmeta header

- **Source:** Android Open Source Project `platform_external_avb`, mirrored at
  `LineageOS/android_external_avb`.
- **File:** `libavb/avb_vbmeta_image.h`.
- **Ref:** `lineage-21.0`.
- **How consulted:** GitHub contents API
  `api.github.com/repos/LineageOS/android_external_avb/contents/libavb/avb_vbmeta_image.h?ref=lineage-21.0`.
- **What it established:** the 256-byte `AvbVBMetaImageHeader`, the three-block
  layout (header / authentication data / auxiliary data), that header offsets
  are **block-relative**, and that each data block must be **64-byte aligned**.
- **Where used:** `crates/selene-avb/src/lib.rs` (parser, verifier,
  `computed_vbmeta_hash`, `inspect_text`) and
  `crates/selene-vm/src/fixtures.rs::make_vbmeta`. The generated
  `reports/avb-inspect.txt` shows `auth_block_size: 0x40`,
  `aux_block_size: 0x100`, and block-relative offsets `0x0`.
- **Named again in:** `README.md`, `docs/PHASE1.md`,
  `docs/PHASE1_CRATE_REPORTS.md` (selene-avb, selene-vm), and the source
  comments beside `AVB_BLOCK_ALIGNMENT`.

## 2. UAPI Group Discoverable Partitions Specification

- **Source:** UAPI Group Specifications, **UAPI.2 The Discoverable Partitions
  Specification (DPS)**.
- **URL:** `https://uapi-group.org/specifications/specs/discoverable_partitions_specification/`.
- **Entry used:** “Generic Linux Data Partition”
  `0fc63daf-8483-4772-8e79-3d69d8477de4` (`SD_GPT_LINUX_GENERIC`).
- **Where used:** `crates/selene-gpt/src/guid.rs` as
  `LINUX_FILESYSTEM_GUID`. `reports/gpt-create.txt` and
  `reports/gpt-verify.txt` explicitly warn that Android-specific GUIDs are
  `TODO(verify)`.
- **Named again in:** `README.md`, `docs/PHASE1.md`,
  `docs/PHASE1_CRATE_REPORTS.md` (selene-gpt).

## 3. AOSP fastboot protocol and command flow

- **Source:** Android Open Source Project `platform_system_core`, GitHub mirror
  `aosp-mirror/platform_system_core`, ref `main`, commit
  `a3b721a32242006b59cb12bd62c9133632af3a2d`.
- **Files consulted:**
  - `fastboot/README.md`, blob `6996d4a0024713cf53884985e05af214c720d3aa`.
  - `fastboot/fastboot.cpp`, `fastboot/fastboot.h`,
    `fastboot/device/commands.cpp`, `fastboot/device/variables.cpp`.
- **What it established:** host-driven synchronous fastboot; TCP v1 `FB01`
  handshake; 8-byte big-endian length framing; command packets ≤ 4096 bytes;
  responses ≤ 256 bytes with `OKAY`, `FAIL`, `DATA`, `INFO`, `TEXT`; `INFO`
  prints `(bootloader) `; `DATA%08x` is 12 bytes; unknown `getvar` must
  `FAIL`; `ParseNetworkSerial()` supports `-s tcp:<host>:<port>`;
  `SetActiveHandler` uses `set_active:<slot>`, validates suffix/range/lock
  state, no-ops on the same slot, and warns on snapshot-merge state.
- **Port inconsistency:** the README prose says a TCP device opens port 5554,
  while its example connects to 5555. `selene-vm` documents this, defaults the
  host client to `127.0.0.1:5554`, and lets `fastboot serve --listen` and
  `--server` choose any address. Tests use an ephemeral port.
- **Where used:** `crates/selene-fastboot/src/protocol.rs`,
  `backend.rs`, `server.rs`, `client.rs`, `conformance.rs`, `selftest.rs`,
  `lib.rs`; `crates/selene-vm/src/main.rs`; `reports/fastboot-status.txt`,
  `reports/fastboot-selftest.txt`, and `reports/fastboot-conformance.txt`.
- **Named again in:** `README.md`, `docs/PHASE2.md`,
  `docs/PHASE2_CLI_REPORTS.md`, `docs/PHASE2_CRATE_REPORTS.md`,
  `docs/SECTION_8.md`.

## 4. AOSP liblp metadata format

- **Source:** the same AOSP `platform_system_core` mirror, ref `main`, commit
  `a3b721a32242006b59cb12bd62c9133632af3a2d`.
- **File:** `fs_mgr/liblp/include/liblp/metadata_format.h`, blob
  `8d77097ed67b047603d4571e514730ca98b63cf8`.
- **What it established:** geometry magic `0x616c4467`, 4096-byte geometry
  block, header magic `0x414C5030`, 256-byte header, major version 10,
  512-byte sectors, packed little-endian structures, table descriptors, and
  partition/extent/group/block-device entry layouts.
- **Where used:** `crates/selene-super/src/lib.rs` (constants, parser, packer,
  validator, and `AOSP_LIBLP_SOURCE`),
  `crates/selene-fastboot/src/backend.rs` (optional `is-logical:*` from real
  LP metadata), and `crates/selene-profile/src/import.rs` (fidelity table).
  Phase 2 source recon corrected the previous synthetic geometry magic
  `0x616c5067` to the AOSP value `0x616c4467`.
- **Named again in:** `README.md`, `docs/PHASE1_CRATE_REPORTS.md`,
  `docs/PHASE2.md`, `docs/PHASE2_CRATE_REPORTS.md`, `docs/SECTION_8.md`.

## 5. mtkclient MediaTek vocabulary

- **Source:** `bkerler/mtkclient`, ref `main`, commit
  `f591dcffa90684ea6e6973c373dd06a8a0a5c640`.
- **Files consulted:**
  - `mtkclient/config/usb_ids.py`, blob
    `5e1dc51e293eb313f32647e40c2fcba4d00557bf`.
  - `mtkclient/config/brom_config.py`, blob
    `8bb0c14757a0839a67dc48bfe377d153f9ec274a`.
  - `mtkclient/Library/partition.py` and
    `mtkclient/Library/DA/xmlflash/xml_cmd.py` (searched for scatter/DA
    vocabulary; no public scatter parser was reviewed).
- **How used:** only for field/mode vocabulary around BROM, preloader, DA,
  `EMMC_BOOT`/`UFS_BOOT`, and partition parsing. **No USB ID, BROM register,
  hwcode, DA payload, or hardware address was copied.** Public MediaTek IDs are
  not selene facts; profile USB IDs remain disabled / `TODO(verify)`.
- **Where used:** `crates/selene-brom/src/lib.rs`,
  `crates/selene-brom/src/scatter.rs`, `crates/selene-brom/src/state.rs`,
  `crates/selene-brom/src/bootmode.rs`, `crates/selene-vm/src/main.rs`,
  `fixtures/selene-scatter-stub.txt`, `reports/brom-status.txt`, and
  `reports/brom-parse-scatter.txt`.
- **Named again in:** `README.md`, `docs/PHASE2.md`,
  `docs/PHASE2_CLI_REPORTS.md`, `docs/PHASE2_CRATE_REPORTS.md`,
  `docs/SECTION_8.md`.

## 6. GitHub Actions runner facts (not a specification)

- `selene-vm CI` and `reports.yml` runs used `ubuntu-26.04` runners,
  `rustc 1.100.0 (0ef1bc386 2026-11-09)` and
  `cargo 1.100.0 (3acc79c0c 2026-11-05)`.
- Current full evidence: `reports/build.txt`, `reports/test.txt` (103 tests,
  all `ok`), green CI run `45918287551`, and green reports workflow
  `45918402425`. Generated outputs were committed as `2a720d0`.
- GitHub's workflow API still displays the registered workflow name
  `Phase 1 CLI reports`; the checked-in `.github/workflows/reports.yml`
  declares `Phase 1+2 CLI reports` and now generates both report sets.

## Inputs and facts NOT consulted or NOT copied

- REF-DUMP-1 is user-supplied fixture data, not a public source; it is treated
  as the only exact fastboot evidence.
- The `bootimg` Release assets and the connected-Dropbox mirror are
  user-supplied firmware, not public hardware documentation. Their exact file
  names, sizes, and SHA-256 values are in `firmware/MANIFEST.toml` and
  `docs/FIRMWARE_S_REPORT.md`; binaries are gitignored and never committed.
- No MediaTek datasheet, real selene scatter file, GPT/EXT_CSD dump,
  `preloader.bin`, `lk.img`, USB descriptor dump, USB trace, BROM/LK trace,
  AVB key, real `vbmeta.img`, real `super.img` LP metadata, `vendor_boot.img`,
  full vendor/system/GSI image, or stock kernel source/defconfig was supplied.
- No real device USB ID, DA payload, BROM register, hwcode, Android-specific
  GPT GUID, logical partition size/group, Virtual A/B snapshot value, or QEMU
  hardware register was invented. Those remain `TODO(verify)` / `UNSUPPORTED`
  or are explicit `STUB`/`SPEC` QEMU substitutions.
- USB, UDP, USB/IP, real BROM/preloader handshake, DA loading, and
  hardware-in-the-loop conformance remain `UNSUPPORTED`.

## 7. Android boot image header (Phase 3)

- **Source:** AOSP `system/tools/mkbootimg`, file
  `include/bootimg/bootimg.h`, mirrored as
  `LineageOS/android_system_tools_mkbootimg`, ref `lineage-21.0`, commit
  `90054adc0017398ae868e990e85fd8dc58020c75`, blob
  `8ad95a8eeaaf1397160cdb26f3a8bfddabd27fc0`.
- **URL:** `https://github.com/LineageOS/android_system_tools_mkbootimg/blob/lineage-21.0/include/bootimg/bootimg.h`
- **What it established:** v0/v1/v2 field offsets used by `selene-bootimg`
  and `scripts/firmware_inspect.py`: kernel/ramdisk/second sizes, page size,
  header version, `os_version`, cmdline, v1 recovery DTBO, v2 `dtb_size` and
  `dtb_addr`; `os_version` encodes Android `A.B.C`, year-2000, and month.
- **Where used:** `crates/selene-bootimg/src/lib.rs`,
  `scripts/firmware_inspect.py`, `docs/FIRMWARE_S_REPORT.md`, and generation
  detection in `crates/selene-profile/src/generation.rs`.

## 8. Android DT table / DTBO format (Phase 3)

- **Sources:** Android Open Source Project “DTB and DTBO partitions”
  documentation, `https://source.android.com/docs/core/architecture/dto/partitions`;
  AOSP `platform/system/libufdt` `utils/README.md` and `utils/src/dt_table.h`,
  e.g. tag `android-9.0.0_r47` at
  `https://android.googlesource.com/platform/system/libufdt/+/refs/tags/android-9.0.0_r47/utils/README.md`;
  U-Boot's mirrored `include/dt_table.h` at
  `https://github.com/u-boot/u-boot/blob/master/include/dt_table.h`.
- **What it established:** `DT_TABLE_MAGIC 0xd7b7ab1e`, 32-byte
  `dt_table_header`, 32-byte `dt_table_entry`, `dt_entry_count`,
  `dt_entries_offset`, `dt_size`, and `dt_offset`; a single DTB still uses the
  table with `dt_entry_count = 1`.
- **Where used:** `crates/selene-bootimg::android_dt_fdt_blob`,
  `scripts/firmware_inspect.py`, `scripts/dtb_to_dts.py`, and the real S/R
  DTB reports. No FDT offset was guessed.

## 9. QEMU `virt`, device-tree compiler, and Python fallback (Phase 3)

- **Sources:** QEMU ARM `virt` documentation,
  `https://qemu.readthedocs.io/en/v7.2.19/system/arm/virt.html` and
  `https://wiki.qemu.org/index.php/Documentation/Platforms/ARM`; QEMU 10.1
  `virt` page `https://qemu.eu/doc/10.1/system/arm/virt.html`; Device Tree
  Compiler (`dtc`) shipped by Ubuntu's `device-tree-compiler` package;
  Python `fdt==0.3.3` from PyPI (`https://pypi.org/project/fdt/`).
- **What it established:** `virt` is a generic platform with PL011, GICv3,
  virtio-mmio, KVM on aarch64 hosts, and TCG elsewhere; supported CPU models
  include `cortex-a76` but not a full A75/A55 big.LITTLE reproduction. The
  `dtc -I dtb -O dts` command is the real decompiler; Python `fdt` is a
  labelled STUB fallback used only when `dtc` is absent.
- **Where used:** `profiles/selene/gen-s.toml`, `profiles/selene/gen-r.toml`,
  `crates/selene-qemu/src/lib.rs`, `crates/selene-dt/src/lib.rs`,
  `scripts/dtb_to_dts.py`, `scripts/dtb_report.py`,
  `docs/DTB_S_REPORT.md`, `docs/DTB_R_REPORT.md`.

## 10. Generic arm64 kernel fallback source

- **Source:** `gregkh/linux` Linux stable mirror, tag `v6.6`, commit
  `5260836abb7056beed3f3f0d0e4262c11f36f0d0`, exact tarball
  `https://codeload.github.com/gregkh/linux/tar.gz/refs/tags/v6.6`.
- **SHA-256:** `9a72c005a62f109f96ee00552502d16c4f06c248e6baba1629506627396ac0a7`;
  size 229,314,609 bytes.
- **Where used:** `docs/GENERIC_KERNEL_FALLBACK.md` only. It is a documented
  STUB fallback, not a substitute for the S/R boot.img kernels; exact stock
  kernel source/config remains `TODO(verify)`.

## 11. Public MIUI listing used only for conflict notice

- **Source:** XiaomiROM download page
  `https://xiaomirom.com/en/download/redmi-10-10-2022-10-prime-selene-stable-V14.0.7.0.TKUMIXM/`
  and mirom.ezbox.idv.tw selene listing
  `https://mirom.ezbox.idv.tw/en/phone/selene/`.
- **What it established:** public listings describe
  `V14.0.7.0.TKUMIXM` as MIUI 14 / Android 13 / April 2024. The real boot.img
  header says Android 12.0.0 / 2024-04 and the ramdisk contains conflicting
  `13` build props. `docs/FIRMWARE_S_REPORT.md` reports the conflict and
  detection continues with firmware values, not the public listing.
