//! Deterministic GUID helpers for a virtual GPT.
//!
//! Fidelity: FAITHFUL. Real Android/MediaTek partition type GUIDs are not in
//! the repo or in REF-DUMP-1, so the writer uses the public UEFI/Linux
//! "Linux filesystem data" GUID for every entry and marks this TODO(verify).
//! Unique GUIDs are derived from the partition name with SHA-256 so a rebuild
//! is reproducible (SPEC-derived, not a hardware fact).

use sha2::{Digest, Sha256};

pub const LINUX_FILESYSTEM_GUID: &str = "0FC63DAF-8483-4772-8E79-3D69D8477DE4";

pub fn deterministic_guid(label: &str) -> [u8; 16] {
    let d = Sha256::digest(label.as_bytes());
    let mut g = [0u8; 16];
    g.copy_from_slice(&d[..16]);
    g[6] = (g[6] & 0x0f) | 0x40; // UUID version 4 shape
    g[8] = (g[8] & 0x3f) | 0x80; // RFC 4122 variant
    g
}

/// Parse a canonical `XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX` string.
pub fn parse_guid(s: &str) -> anyhow::Result<[u8; 16]> {
    let hex: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() != 32 {
        anyhow::bail!("GUID {:?} has {} hex digits, expected 32", s, hex.len());
    }
    let bytes = hex::decode(&hex).map_err(|e| anyhow::anyhow!("decoding GUID {:?}: {}", s, e))?;
    let mut g = [0u8; 16];
    g.copy_from_slice(&bytes);
    Ok(g)
}

/// UEFI stores the first three GUID fields little-endian ("mixed endian").
pub fn to_gpt_bytes(g: &[u8; 16]) -> [u8; 16] {
    let mut o = [0u8; 16];
    o[0] = g[3];
    o[1] = g[2];
    o[2] = g[1];
    o[3] = g[0];
    o[4] = g[5];
    o[5] = g[4];
    o[6] = g[7];
    o[7] = g[6];
    o[8..16].copy_from_slice(&g[8..16]);
    o
}

pub fn from_gpt_bytes(b: &[u8; 16]) -> [u8; 16] {
    let mut g = [0u8; 16];
    g[0] = b[3];
    g[1] = b[2];
    g[2] = b[1];
    g[3] = b[0];
    g[4] = b[5];
    g[5] = b[4];
    g[6] = b[7];
    g[7] = b[6];
    g[8..16].copy_from_slice(&b[8..16]);
    g
}

pub fn format_guid(g: &[u8; 16]) -> String {
    format!(
        "{:02X}{:02X}{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        g[0], g[1], g[2], g[3], g[4], g[5], g[6], g[7],
        g[8], g[9], g[10], g[11], g[12], g[13], g[14], g[15]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_guid_parses_and_mixed_endian_round_trips() {
        let g = parse_guid(LINUX_FILESYSTEM_GUID).unwrap();
        assert_eq!(format_guid(&g), LINUX_FILESYSTEM_GUID);
        let b = to_gpt_bytes(&g);
        assert_eq!(from_gpt_bytes(&b), g);
    }

    #[test]
    fn deterministic_guid_is_stable_and_versioned() {
        let a = deterministic_guid("selene/boot_a");
        let b = deterministic_guid("selene/boot_a");
        let c = deterministic_guid("selene/boot_b");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a[6] & 0xf0, 0x40);
        assert_eq!(a[8] & 0xc0, 0x80);
    }
}
