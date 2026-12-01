# Selene Display Path Research (Step 5)

## DTB Findings (`reports/s-dtb.dts`)
- Primary framebuffer node: `mtkfb@0` with `compatible = "mediatek,mtkfb"` (line 3356).
- Display subsystem: `dispsys` with `compatible = "mediatek,dispsys"` (line 3361).
- GCE subsystems: `0x14000000` (MMSYS/DISP config), `0x14010000` (DISP_DITHER/MUTEX `0x14016000`), `0x14020000` (DSI0).
- Bootloader handoff: MediaTek `mtkfb` reads `/chosen/atag,videolfb` (or `/chosen/atag,videolfb2`) populated by LK, plus `bootargs` (`lcm=...`, `fps=...`, `vram=...`).

## QEMU Strategy
- **Scan-out device**: QEMU `ramfb` (`-device ramfb`) + reserved framebuffer RAM (`0x7f000000`, 16 MiB for `1080x2400x32bpp`).
- **MMIO Stubs (`STUB`)**: Inert register region at `0x14000000` (size `0x30000`, covering MMSYS/DISP/MUTEX/DSI0) so `mtkfb`/`dispsys` probes do not data-abort on unmapped MMIO.
- **Evidence**: CI smoke test captures `screen.png` via QMP `screendump` and uploads it to `ci-logs` and the Release.

## S vendor (MIUI 14, V14.0.7.0.TKUMIXM) — value provenance

Firmware inventory (real MIUI 14 fastboot ROM, in `vendor-firmware/images/`,
identified by `boot.img` build fingerprint `Redmi/selene/selene:12/TP1A.220624.014/V14.0.7.0.TKUMIXM:user/release-keys`):
`boot.img`, `lk.img`, `dtbo.img`, `logo.bin`, `preloader_selene.bin`, `MT6768_Android_scatter.txt`, …
Generated inspection reports in `reports/vendor-s/` (bootimg facts, `s-vendor.dts`,
`kernel.bin` = decompressed guest kernel Image, `s-vendor-dtbo.dts`).

| Value | Provenance | Status |
|-------|-----------|--------|
| `/mtkfb@0` node path + `compatible = "mediatek,mtkfb"`, no reg/interrupts/status | Real boot.img DTB: `reports/vendor-s/s-vendor.dts` (byte-equivalent to `reports/s-dtb.dts:3356` modulo labels) | SOURCED |
| `compatible = "mediatek,MTKFB"` (uppercase) | Present in the actual guest kernel binary: `strings reports/vendor-s/kernel.bin \| grep MTKFB` returns both `mediatek,MTKFB` and `mediatek,mtkfb` | SOURCED (kernel binary) |
| Kernel reads `/chosen` `atag,videolfb` (legacy struct) and split props `atag,videolfb-{fb_base_h,fb_base_l,islcmfound,islcm_inited,fps,vramSize,lcmname}` | All present as strings in the actual kernel binary (`kernel.bin`); parse logic per mt6768 4.19 videox `mtkfb.c` `__parse_tag_videolfb` / `__parse_tag_videolfb_extra` | SOURCED |
| LK publishes split props (fb_base_h/l, vramSize) and builds legacy struct + cmdline `lcm=%1d-%s`, `fps=%1d`, `vram=%1d` | Strings at `lk.img:0x71fa4` (fb_base_h/fb_base_l/vramSize), `lk.img:0x74160` (videolfb dump fmt), `lk.img:0x90198` (cmdline fmt) | SOURCED |
| `islcmfound=1`, `islcm_inited=0`, `fps=6000 (0x1770)`, `vramSize=0x17e8000` | Shipped defaults in the firmware's own `dtbo.img` overlay, fragment@4 (`reports/vendor-s/s-vendor-dtbo.dts:230-236`) | SOURCED (default values; LK rewrites at runtime on real HW) |
| Panel LCM driver names: `dsi_panel_k19a_36_02_0a_dsc_vdo_lcm_drv`, `dsi_panel_k19a_43_02_0b_dsc_vdo_lcm_drv`, `dsi_panel_k19s_36_03_0c_dsc_vdo_lcm_drv` | `lk.img` strings (0x968b0, 0x96a0c, 0x96b24) — all three also compiled into the actual kernel (`kernel.bin` strings, incl. `panel_name=` cmdline support) | SOURCED. The dtbo's baked default `nt36672c_fhdp_dsi_vdo_60hz_shenchao_wo_dsc_lcm_drv` is absent from this kernel binary (another MT6768 variant) — not used |
| Panel geometry `1080x2400` | Same firmware: `dtbo.img` `tpd-resolution = <0x438 0x960>` (`s-vendor-dtbo.dts:11`) and `logo.bin` boot-logo payload decompresses to exactly 2,592,000 BGRA px = 1080·2400·4 | SOURCED |
| fb placement `0x7f000000`, fb RAM size `0x17e8000` | QEMU-side STUB placement (above guest RAM top 0x40000000+0x3e605000 from the real DTB); RAM size = firmware `atag,videolfb-vramSize` | fb_base = QEMU STUB value; size SOURCED |
| Legacy struct `atag,videolfb` byte property | Deliberately NOT emitted by QEMU: this LK's FDT writes of the legacy struct were not verifiable from the binary alone, and the split properties (dtbo format, fully read by `__parse_tag_videolfb_extra`) cover every field the kernel consumes | omitted (documented) |
| Display MMIO block `0x14000000..0x14030000` | `reports/s-dtb.dts` lines 3168-3222, 3314-3390 (mmsys_config/disp_mutex0/smi_common/smi_larb0/disp blocks/dsi0/mm_mutex) | SOURCED addresses; inert zero-filled STUB content |
| `eem_fsm` stub `0x1100b000` | `reports/s-dtb.dts:2761` | SOURCED (address; inert STUB) |

## Remaining unknowns / open blockers for a real mtkfb probe (S vendor)
1. Whether the guest kernel consumes QEMU's generated DTB vs a built-in/appended DTB — verifiable only by booting and reading serial output.
2. Whether the kernel's `mtk-smi-common`/`smi_larb`/clock providers are required by the display probe path and need further DT nodes (they exist in the real DTB: topckgen `s-dtb.dts:422`, apmixed `971`, mmsys_config `3168`, smi_common `3185`, smi_larb0 `3216` — not yet emitted by QEMU).
3. Runtime panel choice: LK probes by hardware ID; QEMU's STUB picks `dsi_panel_k19a_36_02_0a_dsc_vdo_lcm_drv` (documented choice among the three real names).
4. Which DSI/lcm init steps fail against the inert `0x14000000` stubs — only observable via real serial output after the next test boot.

Note: R vendor (MIUI 12.5, `12.5.12.0.RKUCNXM`) must get the same treatment; its DTB is already decompiled in-repo (`reports/r-dtb.dts`), and its firmware images need the same lk/dtbo/logo inspection pass before any values are reused.
