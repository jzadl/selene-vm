//! `selene-brom::bootmode` — preloader/LK boot-mode pure functions.
//!
//! Public source, named at the point of use: **bkerler/mtkclient**, ref
//! `main`, commit `f591dcffa90684ea6e6973c373dd06a8a0a5c640`, file
//! `mtkclient/config/brom_config.py` (blob
//! `8bb0c14757a0839a67dc48bfe377d153f9ec274a`).
//!
//! Pure functions for boot-mode detection and selection. No USB, no hardware.
//!
//! Fidelity: STUB (mode names from public source).
//! Provenance: DERIVED (bkerler/mtkclient vocabulary).

/// Boot modes (from mtkclient vocabulary).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootMode {
    Normal,
    Recovery,
    Fastboot,
    Edl,
    Brom,
    Preloader,
}

impl BootMode {
    pub fn as_str(self) -> &'static str {
        match self {
            BootMode::Normal => "normal",
            BootMode::Recovery => "recovery",
            BootMode::Fastboot => "fastboot",
            BootMode::Edl => "edl",
            BootMode::Brom => "brom",
            BootMode::Preloader => "preloader",
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "normal" => Ok(BootMode::Normal),
            "recovery" => Ok(BootMode::Recovery),
            "fastboot" => Ok(BootMode::Fastboot),
            "edl" => Ok(BootMode::Edl),
            "brom" => Ok(BootMode::Brom),
            "preloader" => Ok(BootMode::Preloader),
            other => Err(format!("unknown boot mode: {}", other)),
        }
    }
}

/// Detect boot mode from a string (e.g., from `getprop` or fastboot).
pub fn detect_boot_mode(s: &str) -> Result<BootMode, String> {
    BootMode::parse(s)
}

/// Select the boot mode for a given target.
/// Pure function: no I/O, no hardware.
pub fn select_boot_mode(target: &str) -> Result<BootMode, String> {
    match target {
        "android" => Ok(BootMode::Normal),
        "recovery" => Ok(BootMode::Recovery),
        "fastboot" => Ok(BootMode::Fastboot),
        "brom" => Ok(BootMode::Brom),
        "preloader" => Ok(BootMode::Preloader),
        other => Err(format!("unknown target: {}", other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_all_modes() {
        assert_eq!(BootMode::parse("normal").unwrap(), BootMode::Normal);
        assert_eq!(BootMode::parse("recovery").unwrap(), BootMode::Recovery);
        assert_eq!(BootMode::parse("fastboot").unwrap(), BootMode::Fastboot);
        assert_eq!(BootMode::parse("edl").unwrap(), BootMode::Edl);
        assert_eq!(BootMode::parse("brom").unwrap(), BootMode::Brom);
        assert_eq!(BootMode::parse("preloader").unwrap(), BootMode::Preloader);
        assert!(BootMode::parse("unknown").is_err());
    }

    #[test]
    fn detect_is_pure() {
        assert_eq!(detect_boot_mode("normal").unwrap(), BootMode::Normal);
        assert_eq!(detect_boot_mode("NORMAL").unwrap(), BootMode::Normal);
    }

    #[test]
    fn select_maps_targets() {
        assert_eq!(select_boot_mode("android").unwrap(), BootMode::Normal);
        assert_eq!(select_boot_mode("recovery").unwrap(), BootMode::Recovery);
        assert_eq!(select_boot_mode("fastboot").unwrap(), BootMode::Fastboot);
        assert!(select_boot_mode("unknown").is_err());
    }
}
