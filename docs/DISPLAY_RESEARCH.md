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
