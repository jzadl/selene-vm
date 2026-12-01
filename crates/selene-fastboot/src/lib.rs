//! `selene-fastboot` — Phase 2 virtual fastboot TCP transport.
//!
//! Public source, named at the point of use: **AOSP
//! `platform_system_core`** (GitHub mirror `aosp-mirror/platform_system_core`),
//! files `fastboot/README.md`, `fastboot/device/commands.cpp`, and
//! `fastboot/fastboot.cpp`, ref `main`, commit
//! `a3b721a32242006b59cb12bd62c9133632af3a2d`. The README defines the protocol
//! framing and command set; `commands.cpp` defines `set_active:<slot>`;
//! `fastboot.cpp` defines `-s tcp:<host>:<port>`.
//!
//! The TCP protocol is FAITHFUL to that public source. The virtual device is a
//! STUB: it writes the Phase 1 overlay, never a real phone. USB, UDP, USB/IP,
//! OEM commands, real lock-state enforcement, and hardware-in-the-loop
//! conformance remain UNSUPPORTED / TODO(verify).

pub mod backend;
pub mod client;
pub mod conformance;
pub mod protocol;
pub mod selftest;
pub mod server;

pub use backend::{FastbootBackend, MemoryBackend, ProfileDiskBackend};
pub use client::FastbootClient;
pub use conformance::fastboot_binary_conformance;
pub use protocol::{parse_response, read_frame, write_frame, Response, HANDSHAKE};
pub use selftest::{run_selftest, SelftestOptions};
pub use server::{handle_connection, serve_with_listener};

pub const PHASE: u8 = 2;
pub const FIDELITY: &str = "FAITHFUL";
pub const AOSP_FASTBOOT_SOURCE: &str = "AOSP platform_system_core (aosp-mirror/platform_system_core), fastboot/README.md, fastboot/device/commands.cpp, fastboot/fastboot.cpp, ref main, commit a3b721a32242006b59cb12bd62c9133632af3a2d";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhaseStatus {
    pub crate_name: &'static str,
    pub phase: u8,
    pub fidelity: &'static str,
    pub note: &'static str,
}

pub fn status() -> PhaseStatus {
    PhaseStatus {
        crate_name: "selene-fastboot",
        phase: PHASE,
        fidelity: FIDELITY,
        note: "TCP FB01 protocol FAITHFUL to AOSP platform_system_core; virtual device STUB; USB/UDP/USB-IP UNSUPPORTED; USB IDs TODO(verify)",
    }
}

pub fn transport_report() -> Vec<(&'static str, &'static str)> {
    vec![
        ("tcp", "IMPLEMENTED: FB01 handshake + 8-byte big-endian length frames"),
        ("udp", "UNSUPPORTED: AOSP UDP reliability is out of Phase 2 scope"),
        ("usb", "UNSUPPORTED: no verified USB IDs/descriptors"),
        ("usb_ip", "UNSUPPORTED: no verified USB/IP topology"),
        ("usb_ids", "TODO(verify): descriptor dump or stock firmware required"),
        ("fastbootd", "STUB: real LP metadata enables is-logical:* only when supplied"),
        ("public_source", AOSP_FASTBOOT_SOURCE),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_is_implemented_but_explicit_about_stubs() {
        let s = status();
        assert_eq!(s.phase, 2);
        assert_eq!(s.fidelity, "FAITHFUL");
        assert!(s.note.contains("UNSUPPORTED"));
        assert!(s.note.contains("TODO(verify)"));
    }

    #[test]
    fn transport_policy_is_explicit() {
        let report = transport_report();
        assert!(report.iter().any(|(k, v)| *k == "tcp" && v.contains("IMPLEMENTED")));
        assert!(report.iter().any(|(k, v)| *k == "usb" && v.contains("UNSUPPORTED")));
        assert!(report.iter().any(|(k, v)| *k == "usb_ids" && v.contains("TODO(verify)")));
    }

    #[test]
    fn aosp_source_is_named() {
        assert!(AOSP_FASTBOOT_SOURCE.contains("aosp-mirror/platform_system_core"));
        assert!(AOSP_FASTBOOT_SOURCE.contains("a3b721a32242006b59cb12bd62c9133632af3a2d"));
    }
}
