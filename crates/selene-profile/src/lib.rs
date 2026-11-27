//! `selene-profile`: the single source of truth for every device-specific value.
//!
//! Design rules (see docs/fidelity.md):
//! * No partition name, size, USB ID, memory address, or getvar value is
//!   hardcoded in Rust. They all live in `selene.toml`.
//! * Every value carries a provenance label: REF-DUMP-1, REPO (with path),
//!   DERIVED, or TODO(verify).
//! * Every feature carries a fidelity label: EXACT, FAITHFUL, STUB, or
//!   UNSUPPORTED.
//! * The attached repository is intentionally empty (only MIT LICENSE), so
//!   nothing about the SoC can be extracted from it. All such fields are
//!   TODO(verify) until a DTS, scatter file, or stock firmware is supplied.

pub mod dt;
pub mod generation;
pub mod getvar;
pub mod import;

pub use dt::{build_memory_map, build_memory_map_with_provenance, DtsFacts, DtsNode};
pub use generation::{GenerationAxis, GenerationEntry, GenerationManifest, GenerationSet, ResolvedGeneration};
pub use getvar::{
    diff_getvar, export_getvar_lines, parse_getvar_dump, GetvarOverrides,
};
pub use import::{
    generated_serialno, generated_token, merge_profile, profile_from_dump,
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;

pub const PROFILE_FORMAT_VERSION: u32 = 1;

pub const PROV_REF_DUMP_1: &str = "REF-DUMP-1";
pub const PROV_REPO: &str = "REPO";
pub const PROV_DERIVED: &str = "DERIVED";
pub const PROV_TODO_VERIFY: &str = "TODO(verify)";

pub const FIDELITY_EXACT: &str = "EXACT";
pub const FIDELITY_FAITHFUL: &str = "FAITHFUL";
pub const FIDELITY_STUB: &str = "STUB";
pub const FIDELITY_UNSUPPORTED: &str = "UNSUPPORTED";

pub const LOCATION_USER_AREA: &str = "user_area";
pub const LOCATION_EMMC_BOOT: &str = "emmc_boot_partition";

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_zero(v: &u64) -> bool {
    *v == 0
}

/// Full device profile. All tables are emitted before arrays of tables so the
/// TOML serializer never has to write a value after a table header.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub format_version: u32,
    pub meta: Meta,
    pub device: Device,
    pub bootloader: Bootloader,
    pub slots: Slots,
    pub getvar: GetvarTable,
    pub usb: Usb,
    pub memory_map: MemoryMap,
    pub boot: BootExpectations,
    pub storage: Storage,
    pub derived: Derived,
    pub fidelity: FidelityTable,
    /// Open-ended, data-driven vendor-generation axis. Generation keys are
    /// listed in the TOML manifest; Rust code never branches on `r`/`s`/`t`.
    pub vendor_generation: GenerationAxis,
    /// Last: arrays of tables must terminate the document.
    pub partitions: Vec<Partition>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    pub profile_name: String,
    pub generated_by: String,
    pub source: String,
    pub notes: String,
    pub license: String,
    pub todo_verify: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Device {
    pub product: String,
    pub kernel: String,
    pub is_userspace: bool,
    pub slot_count: u32,
    pub current_slot: String,
    pub a_b_default: bool,
    pub logical_block_size: u64,
    pub erase_block_size: u64,
    pub max_download_size: u64,
    pub hw_revision: String,
    pub variant: String,
    pub version: String,
    pub battery_voltage_mv: u32,
    /// Per-device generated values. Never copied from REF-DUMP-1 into a VM.
    pub serialno: String,
    pub token: String,
    pub boot_modes: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bootloader {
    pub patched: String,
    pub lock_state_spoofing: bool,
    pub kaeru_version: String,
    pub is_spoofing: u32,
    pub unlocked: bool,
    pub secure: bool,
    pub fuse: bool,
    pub warranty: bool,
    pub version: String,
    pub version_baseband: String,
    pub version_preloader: String,
    pub todo_verify: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Slots {
    pub current: String,
    pub a: SlotState,
    pub b: SlotState,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SlotState {
    pub successful: bool,
    pub unbootable: bool,
    pub retry_count: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetvarTable {
    pub provenance: String,
    pub fidelity: String,
    /// Keys whose values are per-device or volatile. Export may override them.
    pub volatile_keys: Vec<String>,
    pub todo_verify: Vec<String>,
    /// Fixed, data-driven output order. Never a hardcoded Rust string list.
    pub entries: Vec<GetvarEntry>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetvarEntry {
    pub key: String,
    pub value: String,
    pub provenance: String,
    pub fidelity: String,
    #[serde(skip_serializing_if = "is_false")]
    pub volatile: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Partition {
    pub name: String,
    pub base_name: String,
    /// "a", "b", or "" for the plain (unsuffixed) preloader entry.
    pub slot: String,
    pub slotted: bool,
    pub size_bytes: u64,
    pub size_hex: String,
    pub fs_type: String,
    pub gpt_entry: bool,
    pub flashable: bool,
    pub custom: bool,
    pub optional: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset_bytes: Option<u64>,
    pub offset_provenance: String,
    pub location: String,
    pub provenance: String,
    pub fidelity: String,
    pub todo_verify: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Usb {
    pub ids_provenance: String,
    pub ids_fidelity: String,
    pub todo_verify: Vec<String>,
    /// Verified USB IDs. Empty until a descriptor dump or named public source
    /// is supplied. Nothing here is a fact yet.
    pub ids: Vec<UsbId>,
    /// Section 2 draft values, kept only for traceability. `enabled = false`
    /// and provenance = "DRAFT" so they are never promoted to facts.
    pub draft_values: Vec<UsbId>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsbId {
    pub mode: String,
    pub vid: String,
    pub pid: String,
    pub provenance: String,
    #[serde(skip_serializing_if = "is_false")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryMap {
    pub source: String,
    pub provenance: String,
    pub fidelity: String,
    /// Interrupt facts extracted from the DTS. Empty until a DTS is supplied.
    pub interrupts: Vec<String>,
    pub todo_verify: Vec<String>,
    pub regions: Vec<MemoryRegion>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryRegion {
    pub name: String,
    pub node: String,
    pub base: String,
    pub size: String,
    pub provenance: String,
    pub fidelity: String,
    pub note: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BootExpectations {
    pub header_version: String,
    pub recovery_location: String,
    pub vendor_boot_partition: bool,
    pub init_boot_partition: bool,
    pub boot_partition_size_bytes: u64,
    pub vbmeta_partition_size_bytes: u64,
    pub super_partition_size_bytes: u64,
    pub expected_cmdline_keys: Vec<String>,
    pub todo_verify: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Storage {
    pub emmc_boot1_size_bytes: u64,
    pub emmc_boot2_size_bytes: u64,
    pub mapping_provenance: String,
    pub todo_verify: Vec<String>,
    pub preloader_map: Vec<PreloaderMapping>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PreloaderMapping {
    pub partition: String,
    pub backing_file: String,
    pub offset_bytes: u64,
    pub provenance: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Derived {
    pub all_partition_sum_bytes: u64,
    pub user_area_size_bytes: u64,
    pub disk_size_bytes: u64,
    /// 0 means "no alignment gap invented"; sizes are summed as-is.
    #[serde(skip_serializing_if = "is_zero")]
    pub alignment_bytes: u64,
    pub order: String,
    pub provenance: String,
    pub todo_verify: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FidelityTable {
    pub entries: Vec<FidelityEntry>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FidelityEntry {
    pub feature: String,
    pub label: String,
    pub note: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Pass,
    Warn,
    Fail,
}

impl std::fmt::Display for Severity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Severity::Pass => "PASS",
            Severity::Warn => "WARN",
            Severity::Fail => "FAIL",
        };
        f.write_str(s)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub severity: Severity,
    pub message: String,
}

impl Issue {
    pub fn pass(message: impl Into<String>) -> Self {
        Issue { severity: Severity::Pass, message: message.into() }
    }
    pub fn warn(message: impl Into<String>) -> Self {
        Issue { severity: Severity::Warn, message: message.into() }
    }
    pub fn fail(message: impl Into<String>) -> Self {
        Issue { severity: Severity::Fail, message: message.into() }
    }
}

impl Profile {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading profile {}", path.display()))?;
        let profile: Profile = toml::from_str(&text)
            .with_context(|| format!("parsing TOML profile {}", path.display()))?;
        Ok(profile)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = toml::to_string(self).context("serializing profile to TOML")?;
        std::fs::write(path, text)
            .with_context(|| format!("writing profile {}", path.display()))?;
        Ok(())
    }

    pub fn partition(&self, name: &str) -> Option<&Partition> {
        self.partitions.iter().find(|p| p.name == name)
    }

    pub fn slotted_base_names(&self) -> BTreeSet<String> {
        self.partitions
            .iter()
            .filter(|p| p.slotted)
            .map(|p| p.base_name.clone())
            .collect()
    }

    /// `fastboot flash <name>` resolution: exact names win, otherwise an
    /// unsuffixed slotted base name resolves to `<base>_<current_slot>`.
    pub fn resolve_flash_target(&self, name: &str, current_slot: &str) -> Option<String> {
        if self.partition(name).is_some() {
            return Some(name.to_string());
        }
        if self.slotted_base_names().contains(name) {
            let suffixed = format!("{}_{}", name, current_slot);
            if self.partition(&suffixed).is_some() {
                return Some(suffixed);
            }
        }
        None
    }

    pub fn gpt_partitions(&self) -> Vec<&Partition> {
        self.partitions.iter().filter(|p| p.gpt_entry).collect()
    }

    pub fn user_area_partitions(&self) -> Vec<&Partition> {
        self.partitions
            .iter()
            .filter(|p| p.location == LOCATION_USER_AREA)
            .collect()
    }

    /// Structural validation. Unverifiable hardware facts produce WARN, never
    /// a silently accepted guess.
    pub fn validate(&self) -> Vec<Issue> {
        let mut out = Vec::new();
        if self.format_version != PROFILE_FORMAT_VERSION {
            out.push(Issue::fail(format!(
                "format_version {} != {}",
                self.format_version, PROFILE_FORMAT_VERSION
            )));
        } else {
            out.push(Issue::pass("profile format version is supported"));
        }

        if self.partitions.is_empty() {
            out.push(Issue::fail("partition table is empty"));
            return out;
        }

        let mut names = BTreeSet::new();
        let mut sum = 0u64;
        for p in &self.partitions {
            if !names.insert(p.name.clone()) {
                out.push(Issue::fail(format!("duplicate partition name {}", p.name)));
            }
            if p.size_bytes == 0 {
                out.push(Issue::fail(format!("{} has zero size", p.name)));
            }
            let lbs = self.device.logical_block_size.max(1);
            if p.size_bytes % lbs != 0 {
                out.push(Issue::fail(format!(
                    "{} size {} is not a multiple of logical block size {}",
                    p.name, p.size_bytes, lbs
                )));
            }
            if p.location == LOCATION_USER_AREA {
                if let Some(off) = p.offset_bytes {
                    if off % lbs != 0 {
                        out.push(Issue::fail(format!(
                            "{} derived offset {} is not block aligned",
                            p.name, off
                        )));
                    }
                    sum = sum.saturating_add(p.size_bytes);
                }
            } else if p.offset_bytes.is_some() {
                out.push(Issue::fail(format!(
                    "{} is outside the user area but has a user-area offset",
                    p.name
                )));
            }
        }
        out.push(Issue::pass(format!(
            "{} unique partitions, total user-area sizes sum to 0x{:x}",
            self.partitions.len(),
            sum
        )));

        if sum != self.derived.user_area_size_bytes {
            out.push(Issue::fail(format!(
                "derived user_area_size_bytes 0x{:x} != summed sizes 0x{:x}",
                self.derived.user_area_size_bytes, sum
            )));
        }
        if self.derived.disk_size_bytes != self.derived.user_area_size_bytes {
            out.push(Issue::fail("disk_size_bytes != user_area_size_bytes"));
        }
        if self.derived.alignment_bytes != 0 {
            out.push(Issue::warn("an alignment gap was configured; verify against a real GPT"));
        }

        // Asymmetric slots must survive round trips untouched.
        for (a, b) in [("tee_a", "tee_b"), ("logo_a", "logo_b")] {
            match (self.partition(a), self.partition(b)) {
                (Some(x), Some(y)) => out.push(Issue::pass(format!(
                    "asymmetric {}=0x{:x} / {}=0x{:x} preserved",
                    a, x.size_bytes, b, y.size_bytes
                ))),
                _ => out.push(Issue::fail(format!("missing asymmetric pair {}/{}", a, b))),
            }
        }

        if self.getvar.entries.is_empty() {
            out.push(Issue::fail("getvar table is empty"));
        } else {
            out.push(Issue::pass(format!(
                "getvar table has {} ordered entries",
                self.getvar.entries.len()
            )));
        }

        if self.usb.ids.is_empty() {
            out.push(Issue::warn(
                "USB IDs are UNSUPPORTED/TODO(verify): no repo DTS and no descriptor dump",
            ));
        }
        if self.memory_map.regions.is_empty() {
            out.push(Issue::warn(
                "memory map is UNSUPPORTED/TODO(verify): supply a selene DTS to selene-dt-to-toml",
            ));
        }
        if self.boot.header_version == PROV_TODO_VERIFY {
            out.push(Issue::warn(
                "boot image header version is TODO(verify): supply boot.img",
            ));
        }
        out
    }

    /// Acceptance test helper: verify that a regenerated profile reproduces
    /// REF-DUMP-1 except for the three volatile keys.
    pub fn validate_against_dump(&self, dump: &str) -> Vec<Issue> {
        let expected = parse_getvar_dump(dump)
            .expect("REF-DUMP-1 fixture must parse")
            .iter()
            .map(|e| format!("(bootloader) {}: {}", e.key, e.value))
            .collect::<Vec<_>>();
        let actual = export_getvar_lines(&self.getvar, &GetvarOverrides::default());
        let diffs = diff_getvar(&expected, &actual, &self.getvar.volatile_keys);
        if diffs.is_empty() {
            vec![Issue::pass("getvar re-export matches REF-DUMP-1 except volatile keys")]
        } else {
            diffs.into_iter().map(|d| Issue::fail(d)).collect()
        }
    }


}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> String {
        // The fixture is checked into the repository, so tests do not depend on
        // a working phone or on the current working directory of the binary.
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/selene-getvar-ref1.txt");
        std::fs::read_to_string(&p).expect("fixtures/selene-getvar-ref1.txt must exist")
    }

    fn profile() -> Profile {
        profile_from_dump(&fixture(), "REF-DUMP-1", "unit-test").expect("import must succeed")
    }

    #[test]
    fn import_produces_204_ordered_entries() {
        let entries = parse_getvar_dump(&fixture()).unwrap();
        assert_eq!(entries.len(), 204, "repaired REF-DUMP-1 has 204 lines");
        assert_eq!(entries[0].key, "fuse");
        assert_eq!(entries[0].value, "yes");
        assert_eq!(entries[4].key, "variant");
        assert_eq!(entries[4].value, "", "empty value must survive repair");
        assert_eq!(entries[200].key, "version-preloader");
        assert_eq!(entries[200].value, "", "empty value must survive repair");
        assert!(entries.iter().all(|e| e.provenance == PROV_REF_DUMP_1));
        assert!(entries.iter().all(|e| e.fidelity == FIDELITY_EXACT));
    }

    #[test]
    fn import_produces_exact_partition_table() {
        let p = profile();
        assert_eq!(p.partitions.len(), 61);
        assert_eq!(p.partition("tee_a").unwrap().size_bytes, 0x600000);
        assert_eq!(p.partition("tee_b").unwrap().size_bytes, 0x500000);
        assert_eq!(p.partition("logo_a").unwrap().size_bytes, 0x800000);
        assert_eq!(p.partition("logo_b").unwrap().size_bytes, 0x880000);
        assert_eq!(p.partition("boot_a").unwrap().size_bytes, 0x4000000);
        assert_eq!(p.partition("userdata").unwrap().fs_type, "f2fs");
        assert_eq!(p.partition("protect2").unwrap().fs_type, "ext4");
        assert_eq!(p.partition("super").unwrap().size_bytes, 0x220000000);
        assert_eq!(p.partition("sgpt").unwrap().size_bytes, 0x3b08000);
        assert_eq!(p.partition("pgpt").unwrap().size_bytes, 0x8000);
        assert!(p.partition("recovery").is_none());
        assert!(p.partition("vendor_boot").is_none());
        assert!(p.partition("xnusys").unwrap().custom);
        assert!(p.partition("xnusys").unwrap().optional);
        assert_eq!(p.partition("preloader").unwrap().location, LOCATION_EMMC_BOOT);
        assert_eq!(p.derived.all_partition_sum_bytes, 0x1d22880000);
        assert_eq!(p.derived.user_area_size_bytes, 0x1d22700000);
        assert_eq!(p.partition("pgpt").unwrap().offset_bytes, Some(0));
    }

    #[test]
    fn asymmetric_sizes_survive_toml_round_trip() {
        let p = profile();
        let text = toml::to_string(&p).unwrap();
        let back: Profile = toml::from_str(&text).unwrap();
        assert_eq!(back, p, "full profile must round trip");
        assert_eq!(back.partition("tee_a").unwrap().size_bytes, 0x600000);
        assert_eq!(back.partition("tee_b").unwrap().size_bytes, 0x500000);
        assert_eq!(back.partition("logo_a").unwrap().size_bytes, 0x800000);
        assert_eq!(back.partition("logo_b").unwrap().size_bytes, 0x880000);
    }

    #[test]
    fn re_export_diff_is_empty_except_volatile_keys() {
        let p = profile();
        let issues = p.validate_against_dump(&fixture());
        assert!(issues.iter().all(|i| i.severity == Severity::Pass), "{:?}", issues);
        let golden = export_getvar_lines(&p.getvar, &GetvarOverrides::default());
        let expected = parse_getvar_dump(&fixture())
            .unwrap()
            .iter()
            .map(|e| format!("(bootloader) {}: {}", e.key, e.value))
            .collect::<Vec<_>>();
        assert_eq!(golden, expected, "golden export is byte-identical to the fixture");
        let overridden = export_getvar_lines(
            &p.getvar,
            &GetvarOverrides {
                serialno: Some("0123456789ab".into()),
                token: Some("GENERATEDTOKEN".into()),
                battery_voltage: Some("4000mV".into()),
            },
        );
        let diffs = diff_getvar(&expected, &overridden, &p.getvar.volatile_keys);
        assert!(diffs.is_empty(), "only the three volatile keys may differ: {:?}", diffs);
    }

    #[test]
    fn validation_reports_todo_and_exact_facts() {
        let p = profile();
        let issues = p.validate();
        assert!(!issues.iter().any(|i| i.severity == Severity::Fail), "{:?}", issues);
        assert!(issues.iter().any(|i| i.severity == Severity::Warn && i.message.contains("memory map")));
        assert!(issues.iter().any(|i| i.severity == Severity::Warn && i.message.contains("USB IDs")));
    }

    #[test]
    fn flash_target_resolution_uses_current_slot() {
        let p = profile();
        assert_eq!(p.resolve_flash_target("boot", "a"), Some("boot_a".into()));
        assert_eq!(p.resolve_flash_target("boot", "b"), Some("boot_b".into()));
        assert_eq!(p.resolve_flash_target("super", "a"), Some("super".into()));
        assert_eq!(p.resolve_flash_target("preloader", "a"), Some("preloader".into()));
        assert_eq!(p.resolve_flash_target("vendor_boot", "a"), None);
    }

    #[test]
    fn wrapped_lines_and_host_noise_are_tolerated() {
        let text = "fastboot getvar all\n(bootloader) fuse: yes\n(bootloader)\npartition-type:persistbak: ext4\nall: Done!!\nFinished. Total time: 0.010s\n";
        let entries = parse_getvar_dump(text).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].key, "partition-type:persistbak");
        assert_eq!(entries[1].value, "ext4");
    }

    #[test]
    fn merge_keeps_hand_maintained_sections() {
        let mut old = profile();
        old.memory_map.regions.push(MemoryRegion {
            name: "dram".into(),
            node: "/memory@40000000".into(),
            base: "0x40000000".into(),
            size: "0x100000000".into(),
            provenance: "REPO (test.dts:12)".into(),
            fidelity: FIDELITY_FAITHFUL.into(),
            note: "supplied DTS".into(),
        });
        let new = profile();
        merge_profile(&mut old, new);
        assert_eq!(old.memory_map.regions.len(), 1, "memory map must survive re-import");
        assert_eq!(old.partitions.len(), 61);
    }
}
