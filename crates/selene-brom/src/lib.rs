//! `selene-brom` — Phase 2 MediaTek BROM boundary (STUB / fail-closed).
//!
//! Public source, named at the point of use: **bkerler/mtkclient**, ref `main`,
//! commit `f591dcffa90684ea6e6973c373dd06a8a0a5c640`, files
//! `mtkclient/config/usb_ids.py` (blob
//! `5e1dc51e293eb313f32647e40c2fcba4d00557bf`) and
//! `mtkclient/config/brom_config.py` (blob
//! `8bb0c14757a0839a67dc48bfe377d153f9ec274a`). They were consulted for
//! mode/field vocabulary only. No USB ID, BROM register, hwcode, DA payload,
//! or hardware address is copied into this project.
//!
//! Delivered: a conservative scatter-file parser that preserves supplied
//! fields verbatim. Deliberately UNSUPPORTED: a real MediaTek BROM/preloader
//! handshake, DA loading, USB transport, USB/IP, and hardware-in-the-loop
//! conformance. Those need verified USB IDs/descriptors, real `preloader.bin`
//! and `lk.img`, and USB traces; all remain `TODO(verify)`.

pub mod bootmode;
pub mod scatter;
pub mod state;

pub use bootmode::{detect_boot_mode, select_boot_mode, BootMode};
pub use scatter::{ScatterEntry, ScatterFile};
pub use state::{BromEvent, BromMachine, BromState, transition};

use anyhow::{bail, Result};

pub const PHASE: u8 = 2;
pub const FIDELITY: &str = "STUB";
pub const MTK_PUBLIC_SOURCE: &str = "bkerler/mtkclient ref main commit f591dcffa90684ea6e6973c373dd06a8a0a5c640: mtkclient/config/usb_ids.py blob 5e1dc51e293eb313f32647e40c2fcba4d00557bf; mtkclient/config/brom_config.py blob 8bb0c14757a0839a67dc48bfe377d153f9ec274a";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhaseStatus {
    pub crate_name: &'static str,
    pub phase: u8,
    pub fidelity: &'static str,
    pub note: &'static str,
}

pub fn status() -> PhaseStatus {
    PhaseStatus {
        crate_name: "selene-brom",
        phase: PHASE,
        fidelity: FIDELITY,
        note: "scatter parser STUB; real BROM/preloader handshake, DA loading, USB and USB/IP UNSUPPORTED; USB IDs TODO(verify)",
    }
}

pub fn real_handshake_status() -> &'static str {
    "UNSUPPORTED/TODO(verify): real MediaTek BROM/preloader handshake needs verified USB IDs, descriptors, preloader.bin, lk.img, and USB traces"
}

pub fn da_load_status() -> &'static str {
    "UNSUPPORTED/TODO(verify): DA loading needs a verified DA payload and a real BROM/preloader transport"
}

pub fn usb_ip_status() -> &'static str {
    "UNSUPPORTED/TODO(verify): no verified USB IDs or USB/IP topology"
}

pub fn public_source_note() -> &'static str {
    MTK_PUBLIC_SOURCE
}

/// Fail closed rather than inventing a BROM protocol.
pub fn real_handshake() -> Result<()> {
    bail!("{}", real_handshake_status())
}

/// Fail closed rather than inventing a DA payload or loader sequence.
pub fn da_load() -> Result<()> {
    bail!("{}", da_load_status())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_is_explicit_stub() {
        let s = status();
        assert_eq!(s.phase, 2);
        assert_eq!(s.fidelity, "STUB");
        assert!(s.note.contains("UNSUPPORTED"));
        assert!(s.note.contains("TODO(verify)"));
    }

    #[test]
    fn real_brom_and_da_paths_fail_closed() {
        let e = real_handshake().unwrap_err();
        assert!(format!("{}", e).contains("TODO(verify)"));
        let e = da_load().unwrap_err();
        assert!(format!("{}", e).contains("TODO(verify)"));
        assert!(usb_ip_status().contains("UNSUPPORTED"));
    }

    #[test]
    fn public_source_is_named() {
        assert!(public_source_note().contains("bkerler/mtkclient"));
        assert!(public_source_note().contains("f591dcffa90684ea6e6973c373dd06a8a0a5c640"));
    }
}
