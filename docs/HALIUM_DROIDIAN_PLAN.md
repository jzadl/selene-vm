# Halium / Ubuntu Touch / Droidian Plan (Step 8)

## Data-Driven `userspace_kind`
`selene-vm` treats userspace as profile data (`userspace_kind` in `profiles/selene/generations.toml` / `gen-*.toml`):
- `android` — AOSP / LineageOS / MIUI (`init` first/second stage, `apexd`, `zygote`, `SurfaceFlinger`)
- `recovery` — OrangeFox / TWRP (`recovery` binary, `adbd`, `mtkfb` framebuffer UI)
- `gsi` — Generic System Image (`system.img` on `super`)
- `halium` / `ubuntu-touch` — Halium `initrd` + `lxc-android-boot` + `lomiri`
- `droidian` — Halium `initrd` + Debian `systemd` + `phosh`
- `generic-linux` — direct kernel + `initramfs` shell

## Per-Kind Milestones
- `halium` / `ubuntu-touch`: `kernel_start` -> `halium initrd` -> `lxc-android` -> `lomiri`
- `droidian`: `kernel_start` -> `halium initrd` -> `systemd` -> `phosh`
