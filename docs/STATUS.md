# Status — selene-vm Master Plan

**Next step:** STEP 5 — DISPLAY AND RECOVERY UI. Inspect DTB display nodes (`mediatek,mtkfb` / `mediatek-drm`), add reserved framebuffer RAM + scanout device + DISP/DSI/SMI STUBs, capture PNG via QMP `screendump` in CI smoke test.

| Step | Status | Evidence | Verified by |
|------|--------|----------|-------------|
| 1. CI HEALTH | DONE | Run 46097956246: PASS on ubuntu-latest and macos-15-intel; ci-logs branch active. | CI 46097956246 |
| 2. PATCHED QEMU IN CI | DONE | Run 46102104887: QEMU 11.1.3 + selene patch built on ubuntu-latest & macos-15-intel; artifacts & Release `qemu-build-*` uploaded. | CI 46102104887 |
| 3. DATA DRIVEN TARGETS AND TEST MATRIX | TODO | — | — |
| 4. FAITHFUL eMMC (MSDC) | TODO | — | — |
| 5. DISPLAY AND RECOVERY UI | IN_PROGRESS | Run 46108006502: `-device ramfb`, `/chosen/atag,videolfb`, `selene.dispsys` MMIO stub built & passing on ubuntu-latest. Needs `bootimg` Release for PNG `screendump`. | CI 46108814311 |
| 6. INPUT AND USB | IN_PROGRESS | Run 46108006502: `selene.kp` (`0x10010000`), `selene.usb0` (`0x11200000`), `selene.usbphy` (`0x11cc0000`) MMIO stubs built. | CI 46108814311 |
| 7. ANDROID USERSPACE | TODO | — | — |
| 8. HALIUM, UBUNTU TOUCH, DROIDIAN | TODO | — | — |
| 9. PHASE 4: BROM, PRELOADER, LK | TODO | — | — |
| 10. CONFORMANCE AND LIMITS | TODO | — | — |

## Prior work (before Master Plan)

| Item | Status | Evidence | Verified by |
|------|--------|----------|-------------|
| Step 1 (9 bugs) | DONE | commit 9354865, CI run 46088446884 FAIL (exit 101) | CI |
| Step 2 (audit) | DONE | docs/AUDIT_OPENCODE.md, commit 5c5c62a | me |
| Step 3 Phase 4 STUBs | DONE | commit cef5add, CI run 46088637726 FAIL | CI |
| Selene machine import | DONE | commit 07084b3, CI run 46089176649 FAIL | CI |
| L24 overlay | DONE | commit 607b904, CI run 46089386546 FAIL | CI |
| Recovery boot doc | DONE | docs/RECOVERY_BOOT.md, commit f13388d | me |
| MSDC/display spec | DONE | qemu/MSDC_DISPLAY_SPEC.md, commit 769eb1a | me |

## Notes

- CI has failed with exit 101 since Step 1 (9354865). Logs unavailable via `gh run view --log-failed` (EOF) and `gh api .../logs` (EOF). Step 1 must fix this first.
- Recovery boots to init with real kernel (opencode REPORTED log `reports/selene-boot-progress/android-init-recovery-serial.log`). Android UI blocked on MSDC/display.
