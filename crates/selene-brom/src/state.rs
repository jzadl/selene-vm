//! `selene-brom::state` — transport-independent BROM state machine.
//!
//! Public source, named at the point of use: **bkerler/mtkclient**, ref
//! `main`, commit `f591dcffa90684ea6e6973c373dd06a8a0a5c640`, files
//! `mtkclient/config/brom_config.py` (blob
//! `8bb0c14757a0839a67dc48bfe377d153f9ec274a`) and
//! `mtkclient/Library/DA/xmlflash/xml_cmd.py`.
//!
//! This is a pure state machine (no USB, no transport). It models the
//! BROM handshake states and transitions. Real USB transport, DA loading,
//! and hardware-in-the-loop remain UNSUPPORTED.
//!
//! Fidelity: STUB (state names from public source, no real protocol).
//! Provenance: DERIVED (bkerler/mtkclient vocabulary).

/// BROM states (from mtkclient vocabulary).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BromState {
    Idle,
    Handshake,
    DaLoad,
    DaReady,
    Flash,
    Done,
    Error,
}

impl BromState {
    pub fn as_str(self) -> &'static str {
        match self {
            BromState::Idle => "idle",
            BromState::Handshake => "handshake",
            BromState::DaLoad => "da_load",
            BromState::DaReady => "da_ready",
            BromState::Flash => "flash",
            BromState::Done => "done",
            BromState::Error => "error",
        }
    }
}

/// BROM events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BromEvent {
    Start,
    HandshakeOk,
    HandshakeFail,
    DaLoaded,
    DaFail,
    FlashStart,
    FlashDone,
    Reset,
}

/// Transition table: (state, event) -> next state.
pub fn transition(state: BromState, event: BromEvent) -> Option<BromState> {
    match (state, event) {
        (BromState::Idle, BromEvent::Start) => Some(BromState::Handshake),
        (BromState::Handshake, BromEvent::HandshakeOk) => Some(BromState::DaLoad),
        (BromState::Handshake, BromEvent::HandshakeFail) => Some(BromState::Error),
        (BromState::DaLoad, BromEvent::DaLoaded) => Some(BromState::DaReady),
        (BromState::DaLoad, BromEvent::DaFail) => Some(BromState::Error),
        (BromState::DaReady, BromEvent::FlashStart) => Some(BromState::Flash),
        (BromState::Flash, BromEvent::FlashDone) => Some(BromState::Done),
        (BromState::Error, BromEvent::Reset) => Some(BromState::Idle),
        (BromState::Done, BromEvent::Reset) => Some(BromState::Idle),
        _ => None,
    }
}

/// BROM state machine (transport-independent).
#[derive(Debug, Clone)]
pub struct BromMachine {
    pub state: BromState,
}

impl BromMachine {
    pub fn new() -> Self {
        Self { state: BromState::Idle }
    }

    pub fn step(&mut self, event: BromEvent) -> Result<BromState, String> {
        match transition(self.state, event) {
            Some(next) => {
                self.state = next;
                Ok(next)
            }
            None => Err(format!(
                "invalid transition: {} + {:?}",
                self.state.as_str(),
                event
            )),
        }
    }
}

impl Default for BromMachine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn happy_path_transitions() {
        let mut m = BromMachine::new();
        assert_eq!(m.state, BromState::Idle);
        assert_eq!(m.step(BromEvent::Start).unwrap(), BromState::Handshake);
        assert_eq!(m.step(BromEvent::HandshakeOk).unwrap(), BromState::DaLoad);
        assert_eq!(m.step(BromEvent::DaLoaded).unwrap(), BromState::DaReady);
        assert_eq!(m.step(BromEvent::FlashStart).unwrap(), BromState::Flash);
        assert_eq!(m.step(BromEvent::FlashDone).unwrap(), BromState::Done);
        assert_eq!(m.step(BromEvent::Reset).unwrap(), BromState::Idle);
    }

    #[test]
    fn invalid_transition_errors() {
        let mut m = BromMachine::new();
        assert!(m.step(BromEvent::FlashStart).is_err());
        assert!(m.step(BromEvent::DaLoaded).is_err());
    }

    #[test]
    fn error_recovery() {
        let mut m = BromMachine::new();
        m.step(BromEvent::Start).unwrap();
        assert_eq!(m.step(BromEvent::HandshakeFail).unwrap(), BromState::Error);
        assert_eq!(m.step(BromEvent::Reset).unwrap(), BromState::Idle);
    }
}
