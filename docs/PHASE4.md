# Phase 4 — polish, conformance matrix, release (UNSUPPORTED scaffolding)

**Status:** `UNSUPPORTED`. No Phase 4 behavior is implemented. The existing
CI and report workflows are Phase 1 deliverables, not a release pipeline.

## Intended scope (not built)

- Host-tool conformance matrix: `fastboot`, `adb`, `sgdisk`, `simg2img`,
  `lpunpack`, `avbtool`, `unpack_bootimg`, `dtc`, `qemu-system-aarch64`,
  `mkfs.f2fs`, `mtkclient`. Each test **SKIPs** when its binary is absent.
- Cross-distro checks (Fedora / Ubuntu), clippy/rustfmt gates, MSRV pin
  validation, and a committed `Cargo.lock` policy.
- Golden-image regression set (dormant except REF-DUMP-1 in Phase 1).
- Packaging, changelog, tagged releases, and user-facing troubleshooting docs.

## Blocking inputs

- Real stock firmware, keys, DTS, and LP metadata from earlier phases.
- Continuous access to a Linux host with the full Android/QEMU toolchain.

## Estimate

Rough order-of-magnitude only: **1–2 developer-weeks** once Phases 2–3 are
real and host tools are available. Roadmap estimate only.

Do not start Phase 4 until `continue`.
