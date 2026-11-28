//! Fastboot backend traits and the two implementations used by Phase 2.
//!
//! `MemoryBackend` is an in-memory device for unit tests and external
//! `fastboot` conformance. `ProfileDiskBackend` is the real virtual device: it
//! resolves partitions through `selene.toml` and writes flashed payloads into
//! the Phase 1 `disk.overlay.img` / eMMC boot backing files.
//!
//! Single source of truth: `ProfileDiskBackend::variables()` serves every
//! non-volatile variable straight from `getvar.entries` (value, order,
//! provenance REF-DUMP-1). Only volatile or stateful variables come from live
//! state: `serialno`, `token`, `battery-voltage`, slot state
//! (`current-slot`, `slot-count`, `slot-successful:*`, `slot-unbootable:*`,
//! `slot-retry-count:*`), `unlocked`, `is-userspace`, and fastbootd-only
//! `is-logical:*` from real LP metadata. The duplicated scalar fields in
//! `[device]` and `[bootloader]` are derived caches, never the source.
//!
//! Fastbootd-only `is-logical:*` variables are derived only from real LP
//! metadata through `selene-super::SuperMetadata::getvar_is_logical_lines()`.
//! Public source, named at the point of use: **AOSP `platform_system_core`**
//! (GitHub mirror `aosp-mirror/platform_system_core`), file
//! `fs_mgr/liblp/include/liblp/metadata_format.h`, ref `main`, commit
//! `a3b721a32242006b59cb12bd62c9133632af3a2d`, blob
//! `8d77097ed67b047603d4571e514730ca98b63cf8`; see
//! `selene_super::AOSP_LIBLP_SOURCE`. No `is-logical`, logical size, group, or
//! Virtual A/B value is guessed here.

use anyhow::{bail, Context, Result};
use selene_image::sparse::{parse_sparse, SPARSE_MAGIC};
use selene_image::DeviceImages;
use selene_profile::{Profile, LOCATION_EMMC_BOOT, LOCATION_USER_AREA};
use selene_super::SuperMetadata;
use std::io::Cursor;
use std::path::{Path, PathBuf};

pub trait FastbootBackend: Send {
    fn variables(&self) -> Vec<(String, String)>;
    fn variable(&self, key: &str) -> Option<String> {
        self.variables().into_iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    fn download_limit(&self) -> u64;
    fn flash(&mut self, partition: &str, data: &[u8]) -> Result<Vec<String>>;
    fn erase(&mut self, partition: &str) -> Result<Vec<String>>;
    fn set_active(&mut self, slot: &str) -> Result<Vec<String>>;
    fn snapshot(&self) -> Vec<(String, String)> {
        self.variables()
    }
    fn continue_boot(&mut self) -> Result<Vec<String>> {
        Ok(vec!["continue: STUB (no bootloader is executed)".into()])
    }
    fn reboot(&mut self, target: &str) -> Result<Vec<String>> {
        Ok(vec![format!("reboot {}: STUB (no bootloader is executed)", target)])
    }
}

fn set_var(vars: &mut Vec<(String, String)>, key: &str, value: String) {
    if let Some((_, v)) = vars.iter_mut().find(|(k, _)| k == key) {
        *v = value;
    } else {
        vars.push((key.to_string(), value));
    }
}

fn yes_no(v: bool) -> String {
    if v { "yes".into() } else { "no".into() }
}

#[derive(Debug, Clone, Default)]
pub struct MemoryBackend {
    pub variables: Vec<(String, String)>,
    pub download_limit: u64,
    pub flashed: Vec<(String, Vec<u8>)>,
    pub erased: Vec<String>,
    pub active_slot: String,
    pub reboots: Vec<String>,
    pub continued: bool,
}

impl MemoryBackend {
    pub fn with_fastboot_defaults() -> Self {
        // STUB values for conformance only; never claimed as REF-DUMP-1.
        // version-bootloader is a placeholder, not a real bootloader string.
        let mut variables: Vec<(String, String)> = vec![
            ("version".into(), "0.5".into()),
            ("product".into(), "selene".into()),
            ("serialno".into(), "phase2stub01".into()),
            ("secure".into(), "no".into()),
            ("unlocked".into(), "no".into()),
            ("is-userspace".into(), "no".into()),
            ("max-download-size".into(), "0x8000000".into()),
            ("current-slot".into(), "a".into()),
            ("slot-count".into(), "2".into()),
            ("version-bootloader".into(), "STUB".into()),
            ("has-slot:boot".into(), "yes".into()),
            ("partition-size:boot_a".into(), "4000000".into()),
            ("partition-type:boot_a".into(), "raw data".into()),
        ];
        variables.sort_by(|a, b| a.0.cmp(&b.0));
        MemoryBackend {
            variables,
            download_limit: 0x8000000,
            active_slot: "a".into(),
            ..MemoryBackend::default()
        }
    }
}

impl FastbootBackend for MemoryBackend {
    fn variables(&self) -> Vec<(String, String)> {
        self.variables.clone()
    }
    fn download_limit(&self) -> u64 {
        self.download_limit
    }
    fn flash(&mut self, partition: &str, data: &[u8]) -> Result<Vec<String>> {
        if data.is_empty() {
            bail!("no data staged for flash:{}", partition);
        }
        self.flashed.push((partition.to_string(), data.to_vec()));
        Ok(vec![format!("writing flash:{}", partition)])
    }
    fn erase(&mut self, partition: &str) -> Result<Vec<String>> {
        self.erased.push(partition.to_string());
        Ok(vec![format!("erasing flash:{} (STUB)", partition)])
    }
    fn set_active(&mut self, slot: &str) -> Result<Vec<String>> {
        if slot != "a" && slot != "b" {
            bail!("Bad slot suffix: {}", slot);
        }
        self.active_slot = slot.to_string();
        set_var(&mut self.variables, "current-slot", slot.to_string());
        Ok(vec![format!("set active slot to {} (STUB)", slot)])
    }
    fn continue_boot(&mut self) -> Result<Vec<String>> {
        self.continued = true;
        Ok(vec!["continue: STUB (no bootloader is executed)".into()])
    }
    fn reboot(&mut self, target: &str) -> Result<Vec<String>> {
        self.reboots.push(target.to_string());
        Ok(vec![format!("reboot {}: STUB (no bootloader is executed)", target)])
    }
}

pub struct ProfileDiskBackend {
    pub profile_path: PathBuf,
    pub profile: Profile,
    pub device: DeviceImages,
    pub fastbootd: bool,
    pub super_vars: Vec<(String, String)>,
    pub max_erase_bytes: u64,
    pub persist_slot: bool,
}

impl ProfileDiskBackend {
    pub fn new(
        device_dir: &Path,
        profile_path: &Path,
        fastbootd: bool,
        super_path: Option<&Path>,
        max_erase_bytes: u64,
        persist_slot: bool,
    ) -> Result<Self> {
        let profile = Profile::load(profile_path)
            .with_context(|| format!("loading profile {}", profile_path.display()))?;
        let device = DeviceImages::open(device_dir)
            .with_context(|| format!("opening virtual device {}", device_dir.display()))?;
        let super_vars = match super_path {
            Some(path) => SuperMetadata::open(path)
                .with_context(|| format!("reading real LP metadata from {}", path.display()))?
                .getvar_is_logical_lines(),
            None => Vec::new(),
        };
        Ok(ProfileDiskBackend {
            profile_path: profile_path.to_path_buf(),
            profile,
            device,
            fastbootd,
            super_vars,
            max_erase_bytes,
            persist_slot,
        })
    }

    fn resolve(&self, name: &str) -> Result<(String, selene_profile::Partition)> {
        let target = self
            .profile
            .resolve_flash_target(name, &self.profile.device.current_slot)
            .ok_or_else(|| anyhow::anyhow!("unknown partition {:?}", name))?;
        let part = self
            .profile
            .partition(&target)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("profile is missing partition {:?}", target))?;
        Ok((target, part))
    }

    fn write_partition(&mut self, part: &selene_profile::Partition, data: &[u8]) -> Result<()> {
        if data.len() as u64 > part.size_bytes {
            bail!(
                "image size 0x{:x} exceeds partition size 0x{:x}",
                data.len(),
                part.size_bytes
            );
        }
        if part.location == LOCATION_USER_AREA {
            let off = part.offset_bytes.unwrap_or(0);
            self.device.write_user_partition(off, part.size_bytes, data)?;
        } else if part.location == LOCATION_EMMC_BOOT {
            let map = self
                .profile
                .storage
                .preloader_map
                .iter()
                .find(|m| m.partition == part.name)
                .ok_or_else(|| anyhow::anyhow!("no eMMC boot mapping for {}", part.name))?;
            let backing = map.backing_file.clone();
            let base = map.offset_bytes;
            self.device
                .write_boot_partition(&backing, base, part.size_bytes, data)?;
        } else {
            bail!("unknown partition location {}", part.location);
        }
        Ok(())
    }

    fn write_erase_pattern(&mut self, part: &selene_profile::Partition, len: u64) -> Result<()> {
        let chunk = vec![0xFFu8; 1024 * 1024];
        let mut pos = 0u64;
        while pos < len {
            let n = (len - pos).min(chunk.len() as u64) as usize;
            let remaining = part.size_bytes.saturating_sub(pos);
            if part.location == LOCATION_USER_AREA {
                let off = part.offset_bytes.unwrap_or(0) + pos;
                self.device
                    .write_user_partition(off, remaining, &chunk[..n])?;
            } else if part.location == LOCATION_EMMC_BOOT {
                let map = self
                    .profile
                    .storage
                    .preloader_map
                    .iter()
                    .find(|m| m.partition == part.name)
                    .ok_or_else(|| anyhow::anyhow!("no eMMC boot mapping for {}", part.name))?;
                let backing = map.backing_file.clone();
                let base = map.offset_bytes + pos;
                self.device
                    .write_boot_partition(&backing, base, remaining, &chunk[..n])?;
            } else {
                bail!("unknown partition location {}", part.location);
            }
            pos += n as u64;
        }
        Ok(())
    }
}

impl FastbootBackend for ProfileDiskBackend {
    fn variables(&self) -> Vec<(String, String)> {
        let p = &self.profile;
        // Single source of truth: every non-volatile variable comes straight
        // from getvar.entries (REF-DUMP-1 value, order, provenance). Only
        // volatile/stateful keys are overridden from live state below.
        let mut vars: Vec<(String, String)> = p
            .getvar
            .entries
            .iter()
            .map(|e| (e.key.clone(), e.value.clone()))
            .collect();
        // Volatile / stateful overrides (live state, not REF-DUMP-1):
        set_var(&mut vars, "serialno", p.device.serialno.clone());
        set_var(&mut vars, "token", p.device.token.clone());
        set_var(
            &mut vars,
            "battery-voltage",
            format!("{}mV", p.device.battery_voltage_mv),
        );
        set_var(&mut vars, "current-slot", p.device.current_slot.clone());
        set_var(&mut vars, "slot-count", p.device.slot_count.to_string());
        set_var(
            &mut vars,
            "is-userspace",
            if self.fastbootd { "yes".into() } else { yes_no(p.device.is_userspace) },
        );
        set_var(&mut vars, "unlocked", yes_no(p.bootloader.unlocked));
        // Slot state that can change at runtime:
        set_var(&mut vars, "slot-successful:a", yes_no(p.slots.a.successful));
        set_var(&mut vars, "slot-unbootable:a", yes_no(p.slots.a.unbootable));
        set_var(&mut vars, "slot-retry-count:a", p.slots.a.retry_count.to_string());
        set_var(&mut vars, "slot-successful:b", yes_no(p.slots.b.successful));
        set_var(&mut vars, "slot-unbootable:b", yes_no(p.slots.b.unbootable));
        set_var(&mut vars, "slot-retry-count:b", p.slots.b.retry_count.to_string());
        // NOTE: version, product, kernel, variant, max-download-size,
        // logical-block-size, erase-block-size, hw-revision, secure,
        // version-bootloader, version-baseband, version-preloader and all
        // partition-size/type/has-slot entries are intentionally NOT
        // overwritten here. They are served straight from getvar.entries.
        // The duplicated [device]/[bootloader] scalar fields are derived
        // caches and must never shadow getvar.entries.
        if self.fastbootd && !self.super_vars.is_empty() {
            for (k, v) in &self.super_vars {
                set_var(&mut vars, k, v.clone());
            }
            if p.partition("super").is_some() {
                set_var(&mut vars, "super-partition-name", "super".into());
            }
        }
        vars
    }

    fn download_limit(&self) -> u64 {
        self.profile.device.max_download_size
    }

    fn flash(&mut self, partition: &str, data: &[u8]) -> Result<Vec<String>> {
        let (target, part) = self.resolve(partition)?;
        let mut raw = data.to_vec();
        let mut sparse = false;
        if data.len() >= 4 && data[..4] == SPARSE_MAGIC.to_le_bytes() {
            let mut cursor = Cursor::new(data);
            let image = parse_sparse(&mut cursor).context("parsing downloaded sparse image")?;
            raw.clear();
            image.write_raw(&mut raw)?;
            sparse = true;
        }
        self.write_partition(&part, &raw)?;
        Ok(vec![
            format!("erasing flash:{}", target),
            format!(
                "writing flash:{} (0x{:x} bytes{})",
                target,
                raw.len(),
                if sparse { ", sparse expanded" } else { "" }
            ),
        ])
    }

    fn erase(&mut self, partition: &str) -> Result<Vec<String>> {
        let (target, part) = self.resolve(partition)?;
        let full = part.size_bytes;
        let len = full.min(self.max_erase_bytes);
        self.write_erase_pattern(&part, len)?;
        let mut out = vec![format!("erasing flash:{}", target)];
        if len < full {
            out.push(format!(
                "virtual 0xFF fill capped at 0x{:x} of 0x{:x} bytes; full flash erase is STUB/TODO(verify)",
                len, full
            ));
        }
        Ok(out)
    }

    fn set_active(&mut self, slot: &str) -> Result<Vec<String>> {
        let index = match slot {
            "a" => 0,
            "b" => 1,
            _ => bail!("Bad slot suffix: {}", slot),
        };
        if index >= self.profile.device.slot_count {
            bail!("Slot out of range: {}", slot);
        }
        self.profile.device.current_slot = slot.to_string();
        self.profile.slots.current = slot.to_string();
        for e in &mut self.profile.getvar.entries {
            if e.key == "current-slot" {
                e.value = slot.to_string();
            }
        }
        if self.persist_slot {
            self.profile.save(&self.profile_path)?;
        }
        Ok(vec![
            format!("set active slot to {}", slot),
            "lock-state enforcement is STUB/TODO(verify); kaeru/unlocked semantics are not emulated".into(),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_backend_round_trips_variables_and_slot() {
        let mut b = MemoryBackend::with_fastboot_defaults();
        assert_eq!(b.variable("version").as_deref(), Some("0.5"));
        assert_eq!(b.download_limit(), 0x8000000);
        b.set_active("b").unwrap();
        assert_eq!(b.variable("current-slot").as_deref(), Some("b"));
        assert!(b.set_active("z").is_err());
    }

    #[test]
    fn memory_backend_records_flash_erase_and_reboot() {
        let mut b = MemoryBackend::with_fastboot_defaults();
        b.flash("boot", b"PAYLOAD").unwrap();
        b.erase("boot").unwrap();
        b.reboot("bootloader").unwrap();
        assert_eq!(b.flashed.len(), 1);
        assert_eq!(b.erased, vec!["boot".to_string()]);
        assert_eq!(b.reboots, vec!["bootloader".to_string()]);
    }
}
