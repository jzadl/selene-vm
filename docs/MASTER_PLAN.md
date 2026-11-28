# Master Plan — selene-vm

See user message for full plan. Saved 2026-11-28.

**Priority order (updated):** 2 (finish), 5, 6, 4, 3, 7, 8, 9, 10.

## 0. GOAL

selene-vm is a virtual Xiaomi Redmi 10 2022 (selene, MediaTek MT6768) that can test ANY ROM, recovery (TWRP, OrangeFox, PBRP, stock), custom kernel, GSI, Halium or Ubuntu Touch image, and Droidian image, running the REAL, UNMODIFIED kernel that ships with that image. Known kernels: 4.14.186 (MIUI 14), 4.19.325 (LineageOS 24), others later. A 6.6 port exists but has no usable DTB yet: mark it UNSUPPORTED until one exists.

Headless is not the goal. The goal is to SEE the userspace (recovery UI first, then Android UI, then Halium and Droidian UI) and to talk to it with the real `fastboot`, `adb`, and `mtkclient`. The VM models the hardware and the bootloader contract. The userspace kind is data in the profile, never code.

## 1. RULES

- Never patch the kernel binary and never use GKI. Kernel command line parameters (initcall_blacklist and similar) are allowed as WORKAROUNDS. Userspace compatibility overlays (stubbed vendor services, a software renderer) are allowed only if they are injected at boot through the ramdisk or an initramfs, never by modifying the user's images on disk, and each one is labeled STUB.

- Every kernel specific workaround lives in the profile overlay under profiles/ with its reason, the evidence (log lines), and a TODO(verify). Nothing kernel specific is hardcoded in the QEMU machine or in Rust code. Every boot report prints the number of active workarounds, and each time hardware gets modeled for real, the matching workaround must be tried for removal.

- The DTB always comes from the image under test (boot.img or dtb partition), as a real LK would hand it over. The QEMU machine models only the SoC at its real MT6768 addresses, and a small LK-like fixup stage (memory, chosen, bootargs, DRAM info, framebuffer) driven by data adapts to each kernel.

- Never report a result you did not see in a log. Cite the log path and say who ran it. SKIP when a tool or an input is missing, never PASS. Fidelity labels: EXACT, FAITHFUL, STUB, UNSUPPORTED. Provenance labels: REF-DUMP-1, FIRMWARE:<key>, REPO, DERIVED, TODO(verify). All files in English.

- Peripheral models are driven by evidence: use the MMIO trace (`-d unimp,guest_errors` plus our trace hook) to find what the kernel touches, and add the smallest model that makes the next probe succeed. Cite the kernel driver file and version you rely on for each register map.

- Firmware binaries are never committed. The MIUI boot.img comes from the private Release `bootimg` (checked against firmware/MANIFEST.toml). The LineageOS 24 images (key `l24`) are local only and CI must SKIP them.

- If a step is infeasible, or only partly feasible, say so plainly with the evidence and propose the closest honest alternative, labeled as such. Do not fake it.

## 2. STEPS (in order)

### STEP 1. CI HEALTH

CI fails with exit 101 and you could not read the logs. Diagnose it. Make every cargo step tee its output to reports/ci/<step>.txt, always upload that folder as an artifact (if: always()), and write the failing test names and first panic message to the job summary. Fetch results with `gh run download` and retry on network errors. Run the matrix on ubuntu and on an Intel macOS runner (check which label GitHub offers today), because my machine is macOS x86_64. Do not start anything else until CI is green on both.

### STEP 2. PATCHED QEMU IN CI

Make scripts/build-qemu.sh reproducible: QEMU 11.1.3 tarball with a verified SHA-256 (portable on macOS and Linux), out-of-tree build that never creates config.log or config-temp in the repo root, aarch64-softmmu only, dependencies documented for apt, dnf, and MacPorts. Move the machine out of virt.c into its own files (hw/arm/mt6768-selene.c with meson and Kconfig entries) so the patch stays small. Add a CI job that builds it, caches the build directory (key: QEMU version plus patch hash), and runs boot smoke tests with `-M selene` using the MIUI boot.img from the Release. Upload serial.log, the QEMU command line, and the boot report as artifacts, never firmware. Parse the log for milestones (kernel start, init first stage, init second stage, service start) and fail only on regressions against reports/milestones.json. Import and audit what is on the opencode-boot branch (docs/SELENE_BOOT_PROGRESS.md, the QEMU patch, reports/selene-boot-progress/), already classified in docs/AUDIT_OPENCODE.md.

### STEP 3. DATA DRIVEN TARGETS AND TEST MATRIX

Userspace kind is a profile field: android, recovery, gsi, halium, droidian, generic-linux. Kernel and ROM combinations are profiles under profiles/ (keys like s for MIUI, l24 for LineageOS 24). Rootfs image based systems (Halium, Droidian) boot through their own initramfs, which finds a rootfs image on userdata or another partition: support flashing them through the virtual fastboot with the flash scripts those projects ship, treat the layout as data, and mark anything not seen in a real script or image TODO(verify). Add `selene-vm test-matrix`, which runs every profile and prints one table: input, kernel version, userspace kind, milestone reached, workarounds in use, result (PASS, FAIL, SKIP, UNSUPPORTED). Write docs/TARGETS.md: for each input type (fastboot ROM directories with flash_all.sh, OTA zips with payload.bin, recovery flashable zips, GSIs, custom kernel boot.img repacks, Halium, Droidian) say what it needs from the VM. Flashable zips need adb sideload from a booted recovery, which needs the USB gadget of step 6: UNSUPPORTED until then.

### STEP 4. FAITHFUL eMMC (MSDC)

Implement the `mediatek,mt6768-mmc` host controller at 0x11230000, IRQ SPI 100 (level high), from drivers/mmc/host/mtk-sd.c of the kernel in use. Back it with the virtual disk overlay. First check whether QEMU 11.1 has an eMMC card model (TYPE_EMMC in hw/sd/sd.c) and reuse it. Support EXT_CSD, the eMMC boot partitions BOOT1 and BOOT2 (where the preloader lives), and report HS200 and HS400 as tuning always passing. Add the smallest clock, PMIC wrapper, and regulator stubs that the trace proves are needed. Milestones with serial evidence: mmc probe, mmcblk0 and its partitions, first stage init mounting dynamic partitions from super (the by-name path and androidboot.boot_devices must come from the DTB and the ramdisk fstab, not guesses), second stage init. Then try removing initcall_blacklist entries one at a time and report which are still needed.

### STEP 5. DISPLAY AND RECOVERY UI

Find which display path each kernel uses (mediatek,mtkfb or mediatek-drm: check DTB nodes and kernel strings). Find how the kernel learns the framebuffer from the bootloader (atag videolfb, bootargs, DT properties) and reproduce that in the LK-like fixup stage with a reserved framebuffer region in RAM. Add a QEMU display device that scans that region out to the QEMU window (check for an existing QEMU device first). Give the display controller blocks (DISP, DSI, mutex, SMI, and similar) inert register stubs found through the trace, labeled STUB. Milestones: the display driver probes, /dev/graphics/fb0 or DRM card0 appears, the recovery draws its UI, the window shows it. The recovery UI only needs the ramdisk, so it must work before step 4 is complete if possible: do step 5 first if step 4 is blocked.

### STEP 6. INPUT AND USB

Input so the recovery is usable: model the keypad (volume and power keys) from the DTB node and map QEMU keyboard events to it, then touch (find the touch controller in the DTB and the kernel driver, model the smallest thing that works, or report that it is infeasible). USB gadget controller (find which one the DTB uses, musb or mtu3, and cite the kernel driver), enough for `adb` and `fastboot` against the virtual device and for RNDIS or ECM networking (needed for ssh on Halium and Droidian). Check the host side: libusb based tools need USB/IP (vhci_hcd, Linux only) or a TCP bridge. State exactly what works on Linux and on macOS.

### STEP 7. ANDROID USERSPACE

Headless first: init second stage, services, zygote, `sys.boot_completed=1` and `adb shell getprop` through the USB gadget or a network path. Every vendor service that hangs without hardware goes in a TOML list of stubs injected into the ramdisk, each labeled STUB with the log evidence. Then the UI: write a feasibility report on the graphics stack (vendor gralloc, hwcomposer, Mali EGL and GLES) with evidence from the vendor image, and implement the best honest path (for example a software renderer overlay), labeled as such. Report what the real GPU would add.

### STEP 8. HALIUM, UBUNTU TOUCH, DROIDIAN

Boot them through the same VM, with per kind milestones: initramfs mounted the rootfs, systemd reached its default target, the compositor started, the UI shows. Rootfs on userdata through the virtual eMMC. Record what each needs that Android does not (cgroups, binder, libhybris, usb networking) and which part is a kernel config issue in the image (report it, do not patch it).

### STEP 9. PHASE 4: BROM, PRELOADER, LK

`selene-brom` protocol core as a transport independent state machine (GET_HW_CODE, GET_HW_SW_VER, GET_TARGET_CONFIG, READ32, WRITE32, SEND_DA, JUMP_DA, GET_ME_ID, GET_SOC_ID) with a stub download agent that reads, writes, and erases the virtual eMMC including BOOT1 and BOOT2. Sources: bkerler/mtkclient at a pinned commit named in docs/SOURCES.md, including the USB IDs (take them from there with a citation, do not leave them as TODO). Add the pure table driven boot mode logic (normal, fastboot, recovery, meta, from the reboot reason, misc, para, boot_para; which partition the real preloader reads is TODO(verify)). On a Linux CI job, try a real `mtkclient` run (printgpt, read and write a partition) through USB/IP, and SKIP with the exact reason if the runner cannot load vhci_hcd. Without that, test with scripted byte exchanges and a TCP debug transport.

### STEP 10. CONFORMANCE AND LIMITS

docs/PHASE4.md, the limits table (EXACT, FAITHFUL, STUB, UNSUPPORTED across the whole project), the final test matrix, the count of remaining workarounds per profile, an honest section on what can never be validated in a VM (panel, touch tuning, camera, audio codec, modem, sensors, thermal, real power management, proprietary blobs), and README plus docs/SOURCES.md updates.
