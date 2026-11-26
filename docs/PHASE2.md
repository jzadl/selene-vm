# Phase 2 — transports (UNSUPPORTED scaffolding)

**Status:** `UNSUPPORTED`. Only `crates/selene-fastboot/src/lib.rs`,
`crates/selene-brom/src/lib.rs`, and their unit tests exist. They compile and
report `PhaseStatus::Unsupported`; no protocol behavior is implemented.

## Intended scope (not built)

- Fastboot / fastbootd client over TCP first; USB/IP explicitly `UNSUPPORTED`
  until USB IDs and descriptors are `TODO(verify)`-resolved.
- `getvar`, `download`, `flash`, `erase`, `set_active`, snapshot of live
  fastbootd variables. Fastbootd-only variables remain dormant in Phase 1.
- MediaTek BROM / preloader handshake, DA loading, and scatter-file parsing —
  only after real `preloader.bin`, `lk.img`, and USB traces exist.
- Conformance tests against a real phone or `fastboot`/`mtkclient` binaries.
  These **SKIP** while the binaries are absent.

## Blocking inputs

- Real device USB IDs/descriptors (`TODO(verify)`).
- Verified BROM/LK traces, boot mode names, and scatter file.
- Public MediaTek/mtkclient source review; **none has been consulted yet**.
  Any later use must name the source at the point of use.

## Estimate

Rough order-of-magnitude only: **2–3 developer-weeks** after the blocking
inputs exist, plus hardware-in-the-loop time. This is a roadmap estimate, not
a commitment or implemented behavior.

Do not start Phase 2 until `continue`.
