# Generic arm64 kernel fallback

**Status:** documented fallback only. It is not a substitute for the real S/R
`boot.img` kernels and is not used when firmware is present.

- **Source:** `gregkh/linux` Linux stable mirror, tag `v6.6`.
- **Exact download:** `https://codeload.github.com/gregkh/linux/tar.gz/refs/tags/v6.6`
- **Tag object / commit:** `5260836abb7056beed3f3f0d0e4262c11f36f0d0`
- **SHA-256 of the source tarball:** `9a72c005a62f109f96ee00552502d16c4f06c248e6baba1629506627396ac0a7`
- **Tarball size:** 229,314,609 bytes.
- **Checksum provenance:** computed in this session by downloading the exact
  codeload URL above; no guessed URL and no binary committed.

Build an aarch64 `Image.gz` with `ARCH=arm64`, `CROSS_COMPILE=aarch64-linux-gnu-`,
and `scripts/kconfig/merge_config.sh` using
`selene-kconfig-vm.fragment`. The resulting kernel is **STUB/SPEC**: it cannot
prove Android init compatibility for the MT6768 stock ramdisk, and any boot with
it is labelled `GENERIC_KERNEL_FALLBACK` in the boot report. A real S/R kernel
source commit/config remains `TODO(verify)`.

Public source named at the point of use: `gregkh/linux` GitHub mirror, tag
`v6.6`; exact URL and SHA-256 above. See `docs/SOURCES.md`.
