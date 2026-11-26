//! `selene-fastboot` — virtual fastboot server (TCP, USB/IP, fastbootd, slot logic).
//!
//! This crate is Phase 2 scaffolding only. It is intentionally
//! UNSUPPORTED in Phase 1: no protocol, USB, or QEMU behavior is implemented
//! yet. See docs/phase2.md for the deliverables.

pub const PHASE: u8 = 2;
pub const FIDELITY: &str = "UNSUPPORTED";

/// A minimal status object so the workspace has a testable API today.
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
        note: "TODO(verify): implementation is deferred to its phase; no hardware facts are assumed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_is_explicitly_unsupported() {
        let s = status();
        assert_eq!(s.fidelity, "UNSUPPORTED");
        assert_eq!(s.phase, 2);
        assert!(s.note.contains("TODO(verify)"));
    }
}
