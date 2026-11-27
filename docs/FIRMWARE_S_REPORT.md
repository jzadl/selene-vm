# Firmware S report — real `bootimg` release assets

**Fidelity ladder:** release asset bytes and header fields are `EXACT`;
DTB decompilation and trim are `FAITHFUL` when `dtc` is present;
QEMU virt replacements and init service stubs are `STUB`/`SPEC`;
missing GSI/system, vbmeta, super/LP metadata, and host tools are
`UNSUPPORTED` or `TODO(verify)` and cause `SKIP`, never a false `PASS`.

## 1. GitHub Release tag `bootimg` assets (listed first, exact API digest)

| Generation | File | Size (bytes) | SHA-256 | Source tag |
| --- | --- | ---: | --- | --- |
| `s` | `14.0.7.0.TKUMIXM_boot.img` | 67108864 | `eef9a7a908e78044529f0ff3665ea8dfe735001670ca524c08d1da0424b2bdb3` | `bootimg` |
| `r` | `12.5.12.0.RKUCNXM_boot.img.zip` | 30431586 | `71f9a983db6e79df9fe98c383ed77578b171d688b09146534e3f333b8965b44c` | `bootimg` |
| `r` | `12.5.12.0.RKUCNXM_boot.img` | 67108864 | `e32a640235132dd69bbfd18a4cb982be49212f33f21919d353bbac351844a6cc` | `bootimg` |

- **Tag / asset check:** `gh release view bootimg` and `gh api repos/jzadl/selene-vm/releases/tags/bootimg` found both assets above. No download URL was guessed; `scripts/fetch-firmware.sh` uses the exact API asset name/URL/digest.
- **Storage:** firmware binaries are gitignored under `firmware/s/` and `firmware/r/`; only `firmware/MANIFEST.toml` is committed.
- **R extraction:** the R zip contains `12.5.12.0.RKUCNXM_boot.img`, 67,108,864 bytes, SHA-256 `e32a640235132dd69bbfd18a4cb982be49212f33f21919d353bbac351844a6cc` (`FIRMWARE:r`).

## 2. `selene-vm bootimg inspect` — real output

```text
# selene-vm CLI report: phase3-bootimg-inspect-s
# command: selene-vm bootimg inspect /home/runner/work/selene-vm/selene-vm/firmware/s/14.0.7.0.TKUMIXM_boot.img
# exit_code: 0
# generated_utc: 2026-11-27T03:23:44Z

[ASK] supply --generation or a matching boot.img; no closest match was chosen (boot.img detection matched no generation overlay. Supply --generation explicitly; no closest match was chosen.)
kind: boot
source_len: 0x4000000
magic: ANDROID!
header_version: 2
page_size: 0x800
header_size: 0x67c
kernel_size: 0xa2c1d5
kernel_addr: 0x40080000
ramdisk_size: 0x14827fb
ramdisk_addr: 0x47c80000
second_size: 0x0
second_addr: 0x0
tags_addr: 0x4bc80000
os_version: 0x18000184
name: 
cmdline: bootopt=64S3,32N2,64N2 buildvariant=user
extra_cmdline: 
id: 6612878494dcca5b8a863ca35785f00c21ea291d000000000000000000000000
recovery_dtbo_size: 0x0
recovery_dtbo_offset: 0x0
dtb_size: 0x218e7
dtb_addr: 0x4bc80000
os_version: 12.0.0, patch 2024-04 (raw 0x18000184)
cmdline: "bootopt=64S3,32N2,64N2 buildvariant=user"
extra_cmdline: ""
kernel_size: 0xa2c1d5
ramdisk_size: 0x14827fb (gzip)
vendor_ramdisk_size: 0x0 (empty)
second_size: 0x0
dtb_size: 0x218e7
recovery_dtbo_size: 0x0
signature_size: 0x0
dt_entry_count: 0
fdt_magic_count: 1
```

## 3. `selene-vm bootimg validate --generation s` — real output

```text
# selene-vm CLI report: phase3-bootimg-validate-s
# command: selene-vm bootimg validate /home/runner/work/selene-vm/selene-vm/firmware/s/14.0.7.0.TKUMIXM_boot.img --generation s
# exit_code: 0
# generated_utc: 2026-11-27T03:23:44Z

generation s (explicit --generation)
detection: explicit; no closest match was chosen
[PASS] image fits in boot partition 0x4000000
[PASS] page_size 0x800 is sane
[PASS] header_version 2 matches the profile
[PASS] ramdisk compression detected: gzip
[PASS] 1 DTB(s) found
[WARN] expected androidboot.* cmdline keys are TODO(verify) in the profile; none checked
```

## 4. Decoded S firmware facts and provenance

| Field | Value | Source field | Fidelity / provenance |
| --- | --- | --- | --- |
| header version | `2` | `boot.img header.header_version` | `EXACT / FIRMWARE:s` |
| page size | `2048` | `boot.img header.page_size` | `EXACT / FIRMWARE:s` |
| kernel size | `10666453` | `boot.img header.kernel_size` | `EXACT / FIRMWARE:s` |
| ramdisk size | `21506043` | `boot.img header.ramdisk_size` | `EXACT / FIRMWARE:s` |
| DTB size | `137447` | `boot.img v2 header.dtb_size` | `EXACT / FIRMWARE:s` |
| DTB count | `1` | `Android dt_table_header.dt_entry_count` | `EXACT / FIRMWARE:s` |
| cmdline | `bootopt=64S3,32N2,64N2 buildvariant=user` | `boot.img header.cmdline` | `EXACT / FIRMWARE:s` |
| OS version | `12.0.0` | `boot.img header.os_version` | `EXACT / FIRMWARE:s` |
| OS patch level | `2024-04` | `boot.img header.os_version` | `EXACT / FIRMWARE:s` |
| ramdisk compression | `gzip` | `boot.img ramdisk magic` | `EXACT / FIRMWARE:s` |
| recovery in boot | `True` | `boot.img ramdisk CPIO entries` | `EXACT / FIRMWARE:s` |
| first-stage init | `True` | `boot.img ramdisk CPIO entries` | `EXACT / FIRMWARE:s` |
| Android release string | `12` | `ramdisk/default.prop:ro.build.version.release` | `EXACT / FIRMWARE:s` |
| Android SDK | `31` | `ramdisk/default.prop:ro.build.version.sdk` | `EXACT / FIRMWARE:s` |
| build fingerprint | `Redmi/selene/selene:12/TP1A.220624.014/V14.0.7.0.TKUMIXM:user/release-keys` | `ramdisk/default.prop:ro.bootimage.build.fingerprint` | `EXACT / FIRMWARE:s` |
| MIUI version | `V14.0.7.0.TKUMIXM` | `ramdisk/default.prop:ro.build.version.incremental` | `EXACT / FIRMWARE:s` |
| security patch | `2024-04-01` | `ramdisk/default.prop:ro.build.version.security_patch` | `EXACT / FIRMWARE:s` |
| MIUI release string from fingerprint | `Redmi/selene/selene:12/TP1A.220624.014/V14.0.7.0.TKUMIXM:user/release-keys` | `ramdisk/default.prop / boot.img header cmdline` | `EXACT / FIRMWARE:s` |

### Inconsistencies

- ramdisk contains conflicting build.version.release values: 12, 13 (`FIRMWARE:s` ramdisk build props; header/default.prop wins for detection).

### Android-version conflict notice (continued with firmware)

- The user labels `s` as the MIUI 13/14-era vendor and `r` as the MIUI 12-era vendor; those letters are **vendor eras**, not Android versions.
- Public listings described `V14.0.7.0.TKUMIXM` as MIUI 14 / Android 13 / April 2024. The real boot.img header `os_version` decodes **Android 12.0.0**, patch `2024-04`; `default.prop` says release `12` / SDK `31`; the build fingerprint embeds `:12/TP1A...`.
- The ramdisk also contains `ro.system/odm/product/bootimage.build.version.release=13` with SDK 31. This is a real inconsistency (`FIRMWARE:s`); generation detection uses the header/default.prop values, not the public listing or the letter S.

## 5. DTB extraction, decompile, and DTS-to-TOML

- DTB decompiler: `dtc`; fidelity `FAITHFUL`; format `android_dt_table`. See `reports/s-dtb-decompile.json`.
- DTS: `reports/s-dtb.dts`. Nodes parsed: `572`; CPUs: `8`; CPU compatible: `arm,cortex-a55, arm,cortex-a75`.
- `chosen/bootargs`: `console=tty0 console=ttyS0,921600n1 root=/dev/ram vmalloc=400M slub_debug=OFZPU swiotlb=noforce cgroup.memory=nosocket,nokmem firmware_class.path=/vendor/firmware page_owner=on loop.max_part=7` (`FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:dtb:/chosen:bootargs)`).
- Memory map, interrupt map, UART, MSDC, PMIC, and reserved-memory values are cited node/property in `docs/DTB_S_REPORT.md` and generated into `profiles/selene/dt-s.toml`. Every one is `FIRMWARE:s` plus file/field; DTB gaps stay `TODO(verify)`.
- `selene-vm dt-to-toml --generation s` and `selene-vm dt-trim --generation s` were run against `reports/s-dtb.dts`; the trim report lists every KEEP/REPLACE/DISABLE/STUB node with its reason.

## 6. R generation reconciliation

- R `os_version`: `11.0.0`, patch `2022-04` (`FIRMWARE:r (12.5.12.0.RKUCNXM_boot.img:header.os_version)`).
- R build fingerprint: `Redmi/selene/selene:11/RP1A.200720.011/V12.5.12.0.RKUCNXM:user/release-keys` (`FIRMWARE:r (12.5.12.0.RKUCNXM_boot.img:ramdisk/default.prop)`).
- The original Phase 3 spec said `gen-r` should be TODO(verify) and SKIP; the user then supplied a real R `boot.img` and said “12.5 is R vendor”. Both are honored: header/DTB fields are DETECTED from `FIRMWARE:r`, while anything needing `vendor_boot.img if any`, `vbmeta`, `super/lpdump output`, or a GSI/system image remains `TODO(verify)` and the R boot scenario cleanly SKIPs with those exact file names.

## 7. What remains unverified

- No `system.img`/GSI, `vbmeta.img`, `super.img`/`lpdump`, AVB keys, real LP metadata, R vendor init policy, or QEMU-bootable kernel source/config was supplied; these are `TODO(verify)`.
- Missing `qemu-system-aarch64`, `dtc`, `fastboot`, or `adb` produces `SKIP`, never a false `PASS`.
- QEMU `virt`, GICv3, arch timer, PL011, virtio-mmio, virtio-net, and service overrides are `STUB`/`SPEC`; they are not MediaTek hardware.

See `docs/SOURCES.md`, `docs/DTB_S_REPORT.md`, `docs/DTB_R_REPORT.md`, and `docs/PHASE3.md`.
