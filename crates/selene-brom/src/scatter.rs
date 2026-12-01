//! Conservative MediaTek scatter-file parser (STUB).
//!
//! Public source, named at the point of use: **bkerler/mtkclient**, ref `main`,
//! commit `f591dcffa90684ea6e6973c373dd06a8a0a5c640`, files
//! `mtkclient/config/usb_ids.py` (blob
//! `5e1dc51e293eb313f32647e40c2fcba4d00557bf`) and
//! `mtkclient/config/brom_config.py` (blob
//! `8bb0c14757a0839a67dc48bfe377d153f9ec274a`). Those sources were consulted
//! for mode/field vocabulary only. **No USB ID, BROM register, hwcode, DA
//! payload, or hardware address is copied into this project.**

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write as FmtWrite;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScatterEntry {
    pub partition_index: Option<String>,
    pub partition_name: String,
    pub file_name: Option<String>,
    pub is_download: Option<bool>,
    pub partition_size: Option<u64>,
    pub linear_start_addr: Option<u64>,
    pub physical_start_addr: Option<u64>,
    pub region: Option<String>,
    pub storage: Option<String>,
    /// Scatter files spell this key `type`; `type` is a Rust keyword.
    pub partition_type: Option<String>,
    pub operation_type: Option<String>,
    /// Every recognized or unrecognized key is preserved verbatim.
    pub raw: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScatterFile {
    pub fidelity: String,
    pub provenance: String,
    pub entries: Vec<ScatterEntry>,
    pub warnings: Vec<String>,
}

fn parse_num(value: &str) -> Result<u64> {
    let t = value.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).with_context(|| format!("parsing hex value {:?}", value))
    } else {
        t.parse::<u64>().with_context(|| format!("parsing decimal value {:?}", value))
    }
}

fn parse_bool(value: &str) -> Result<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "1" => Ok(true),
        "false" | "no" | "0" => Ok(false),
        other => bail!("unrecognized boolean {:?}", other),
    }
}

fn optional_num(raw: &BTreeMap<String, String>, key: &str) -> Result<Option<u64>> {
    raw.get(key).map(|v| parse_num(v)).transpose()
}

fn optional_bool(raw: &BTreeMap<String, String>, key: &str) -> Result<Option<bool>> {
    raw.get(key).map(|v| parse_bool(v)).transpose()
}

fn finalize(raw: BTreeMap<String, String>, entries: &mut Vec<ScatterEntry>) -> Result<()> {
    let partition_name = raw.get("partition_name").cloned().unwrap_or_default();
    if partition_name.trim().is_empty() {
        bail!("scatter entry is missing partition_name (fail closed)");
    }
    if entries.iter().any(|e| e.partition_name == partition_name) {
        bail!("duplicate scatter partition_name {:?} (fail closed)", partition_name);
    }
    let file_name = raw.get("file_name").cloned();
    let is_download = optional_bool(&raw, "is_download")?;
    if is_download == Some(true) && file_name.as_deref().unwrap_or("").trim().is_empty() {
        bail!(
            "downloadable scatter entry {:?} is missing file_name (fail closed)",
            partition_name
        );
    }
    entries.push(ScatterEntry {
        partition_index: raw.get("partition_index").cloned(),
        partition_name,
        file_name,
        is_download,
        partition_size: optional_num(&raw, "partition_size")?,
        linear_start_addr: optional_num(&raw, "linear_start_addr")?,
        physical_start_addr: optional_num(&raw, "physical_start_addr")?,
        region: raw.get("region").cloned(),
        storage: raw.get("storage").cloned(),
        partition_type: raw.get("type").cloned(),
        operation_type: raw.get("operation_type").cloned(),
        raw,
    });
    Ok(())
}

impl ScatterFile {
    pub fn parse_text(text: &str) -> Result<Self> {
        let mut entries = Vec::new();
        let mut current: Option<BTreeMap<String, String>> = None;
        for (lineno, raw_line) in text.lines().enumerate() {
            let line = raw_line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let starts_entry = line.starts_with('-');
            let content = if starts_entry {
                line.trim_start_matches('-').trim()
            } else {
                line
            };
            if content.is_empty() {
                continue;
            }
            let (key, value) = content
                .split_once(':')
                .with_context(|| format!("scatter line {} has no key: value", lineno + 1))?;
            if starts_entry {
                if let Some(raw) = current.take() {
                    finalize(raw, &mut entries)?;
                }
                current = Some(BTreeMap::new());
            }
            if current.is_none() {
                bail!(
                    "scatter line {} appears before the first '- partition_index' entry",
                    lineno + 1
                );
            }
            current
                .as_mut()
                .unwrap()
                .insert(key.trim().to_string(), value.trim().to_string());
        }
        if let Some(raw) = current.take() {
            finalize(raw, &mut entries)?;
        }
        if entries.is_empty() {
            bail!("scatter file has no partition entries (fail closed)");
        }
        Ok(ScatterFile {
            fidelity: "STUB".into(),
            provenance: "INPUT (supplied scatter file; not a hardware fact)".into(),
            entries,
            warnings: vec![
                "Scatter parsing is input-driven STUB; no hardware addresses, USB IDs, or DA payloads are invented.".into(),
                "Physical/linear addresses are preserved as written and remain TODO(verify) until a real scatter file, GPT dump, and EXT_CSD are supplied.".into(),
                "Public source consulted for vocabulary only: bkerler/mtkclient ref main commit f591dcffa90684ea6e6973c373dd06a8a0a5c640 (config/usb_ids.py, config/brom_config.py); no values copied.".into(),
            ],
        })
    }

    pub fn parse_path(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path)
            .with_context(|| format!("reading scatter file {}", path.display()))?;
        Self::parse_text(&text)
    }

    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self).context("serializing scatter report to JSON")
    }

    pub fn summary_text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "[PASS] parsed {} scatter entries", self.entries.len());
        for (i, e) in self.entries.iter().enumerate().take(12) {
            let _ = writeln!(
                out,
                "  {:02}: {} size={} download={} file={}",
                i + 1,
                e.partition_name,
                e.partition_size
                    .map(|v| format!("0x{:x}", v))
                    .unwrap_or_else(|| "TODO(verify)".into()),
                e.is_download
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "TODO(verify)".into()),
                e.file_name.as_deref().unwrap_or("none")
            );
        }
        if self.entries.len() > 12 {
            let _ = writeln!(out, "  ... {} more entries", self.entries.len() - 12);
        }
        for warning in &self.warnings {
            let _ = writeln!(out, "[WARN] {}", warning);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const SAMPLE: &str = r#"
# STUB scatter input; not a real device scatter file
- partition_index: SYS0
  partition_name: preloader
  file_name: preloader.bin
  is_download: true
  type: SV5_BL_BIN
  linear_start_addr: 0x0
  physical_start_addr: 0x0
  partition_size: 0x80000
  region: EMMC_BOOT_1
  storage: HW_STORAGE_EMMC
  operation_type: BOOTLOADERS
- partition_index: SYS1
  partition_name: boot_a
  file_name: boot.img
  is_download: true
  type: raw data
  linear_start_addr: 0x4000000
  physical_start_addr: 0x4000000
  partition_size: 0x4000000
  region: USER
  storage: HW_STORAGE_EMMC
  operation_type: UPDATE
"#;

    #[test]
    fn parses_a_valid_stub_scatter() {
        let s = ScatterFile::parse_text(SAMPLE).unwrap();
        assert_eq!(s.fidelity, "STUB");
        assert_eq!(s.entries.len(), 2);
        assert_eq!(s.entries[0].partition_name, "preloader");
        assert_eq!(s.entries[0].partition_size, Some(0x80000));
        assert_eq!(s.entries[1].partition_type.as_deref(), Some("raw data"));
        assert_eq!(s.entries[1].linear_start_addr, Some(0x4000000));
        assert!(s.summary_text().contains("TODO(verify)"));
    }

    #[test]
    fn duplicate_names_fail_closed() {
        let text = SAMPLE.replace("boot_a", "preloader");
        assert!(ScatterFile::parse_text(&text).is_err());
    }

    #[test]
    fn missing_partition_name_fails_closed() {
        let text = SAMPLE.replace("  partition_name: preloader\n", "");
        assert!(ScatterFile::parse_text(&text).is_err());
    }

    #[test]
    fn downloadable_entry_requires_file_name() {
        let text = SAMPLE.replace("  file_name: boot.img\n", "");
        let err = ScatterFile::parse_text(&text).unwrap_err();
        assert!(format!("{}", err).contains("missing file_name"));
    }

    #[test]
    fn checked_in_stub_fixture_parses() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/selene-scatter-stub.txt");
        let s = ScatterFile::parse_path(&path).unwrap();
        assert!(s.entries.len() >= 10);
        assert!(s.warnings.iter().any(|w| w.contains("bkerler/mtkclient")));
    }
}
