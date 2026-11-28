# Android Userspace & UI Feasibility Report (Step 7)

## Graphics Stack on `selene` (MT6768 / Mali-G52 MC2)
- **Vendor `gralloc` / `hwcomposer`**: Android userspace (`SurfaceFlinger`) expects `android.hardware.graphics.allocator@4.0` / `composer@2.1` backed by MediaTek ION/DMA-BUF + `mtkfb`/`dispsys`.
- **Mali-G52 EGL/GLES**: Proprietary userspace `libGLES_mali.so` talks to `/dev/mali0` (kernel `midgard`/`bifrost` driver). **UNSUPPORTED** on QEMU without a Mali GPU model.
- **Honest Alternative**: Software rendering (`ro.hardware.egl=swiftshader` or Mesa `llvmpipe` + `drm_hwcomposer` / `fbdev` gralloc) via ramdisk/system property overlay (labeled `WORKAROUND`), or `virtio-gpu` + `virgl` when using a kernel with `virtio_gpu` enabled.
