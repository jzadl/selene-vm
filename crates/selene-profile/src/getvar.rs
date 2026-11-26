//! `fastboot getvar all` dump parsing and data-driven re-export.
//!
//! The dump is REF-DUMP-1 (fixtures/selene-getvar-ref1.txt). Its line order is
//! part of the observable device behavior, so the profile stores an ordered
//! table of key/value entries rather than a Rust sequence of strings.

use crate::{GetvarEntry, GetvarTable, FIDELITY_EXACT, PROV_REF_DUMP_1};
use anyhow::{anyhow, bail, Context, Result};

/// Only these fields may differ when a virtual device is compared with the
/// golden fixture. See section -0.5 of the project specification.
pub const VOLATILE_KEYS: [&str; 3] = ["serialno", "token", "battery-voltage"];

#[derive(Debug, Clone, Default)]
pub struct GetvarOverrides {
    pub serialno: Option<String>,
    pub token: Option<String>,
    pub battery_voltage: Option<String>,
}

/// Lines produced by the host `fastboot` binary or by the chat paste, not by
/// the bootloader. They are ignored when repairing a dump.
fn is_host_noise(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() {
        return true;
    }
    if t.starts_with("fastboot ")
        || t.starts_with("all: Done")
        || t.starts_with("Finished. Total time")
        || t.starts_with('>')
        || t.contains("fastboot getvar all")
    {
        return true;
    }
    // Box-drawing decorations from the pasted terminal capture.
    matches!(t.chars().next(), Some('│' | '─' | '╭' | '╮' | '╰' | '╯' | '┌' | '┐' | '└' | '┘' | '═' | '╒' | '╘'))
}

fn strip_prefix(line: &str) -> Result<String> {
    let s = line.trim();
    if let Some(rest) = s.strip_prefix("(bootloader) ") {
        return Ok(rest.to_string());
    }
    if let Some(rest) = s.strip_prefix("(bootloader)") {
        return Ok(rest.trim_start().to_string());
    }
    if let Some(rest) = s.strip_prefix("INFO") {
        return Ok(rest.trim_start().to_string());
    }
    // Some host builds omit the prefix entirely. Tolerate that.
    if s.contains(": ") || s.ends_with(':') {
        return Ok(s.to_string());
    }
    bail!("unrecognized fastboot getvar line: {:?}", s)
}

/// Keys such as `partition-size:sgpt` contain colons, so the first `": "`
/// (colon + space) is the key/value separator. Empty values are preserved.
fn split_kv(body: &str) -> Result<(String, String)> {
    if let Some(idx) = body.find(": ") {
        return Ok((body[..idx].trim().to_string(), body[idx + 2..].to_string()));
    }
    if let Some(key) = body.strip_suffix(':') {
        return Ok((key.trim().to_string(), String::new()));
    }
    bail!("cannot split getvar key/value: {:?}", body)
}

/// Parse a dump. Tolerates the `(bootloader) ` prefix, empty values, host tool
/// header/footer lines, and wrapping where `(bootloader)` appears alone on a
/// line and the variable name continues on the next line.
pub fn parse_getvar_dump(text: &str) -> Result<Vec<GetvarEntry>> {
    let raw: Vec<&str> = text.lines().collect();
    let mut logical: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < raw.len() {
        let line = raw[i].trim_end_matches('\r');
        let t = line.trim();
        if is_host_noise(t) {
            i += 1;
            continue;
        }
        if t == "(bootloader)" || t == "INFO" {
            let mut j = i + 1;
            let mut joined: Option<String> = None;
            while j < raw.len() {
                let n = raw[j].trim_end_matches('\r').trim();
                if !is_host_noise(n) {
                    joined = Some(n.to_string());
                    break;
                }
                j += 1;
            }
            let n = joined.ok_or_else(|| {
                anyhow!("dangling (bootloader) wrap artifact at input line {}", i + 1)
            })?;
            logical.push(format!("(bootloader) {}", n));
            i = j + 1;
            continue;
        }
        logical.push(t.to_string());
        i += 1;
    }

    let mut entries = Vec::with_capacity(logical.len());
    for (n, line) in logical.iter().enumerate() {
        let body = strip_prefix(line)?;
        let (key, value) =
            split_kv(&body).with_context(|| format!("getvar line {} of repaired dump", n + 1))?;
        let volatile = VOLATILE_KEYS.contains(&key.as_str());
        entries.push(GetvarEntry {
            key,
            value,
            provenance: PROV_REF_DUMP_1.to_string(),
            fidelity: FIDELITY_EXACT.to_string(),
            volatile,
        });
    }
    Ok(entries)
}

/// Reproduce `getvar all` output from the ordered profile table. Overrides are
/// applied only to the three volatile keys, never to any other field.
pub fn export_getvar_lines(table: &GetvarTable, overrides: &GetvarOverrides) -> Vec<String> {
    table
        .entries
        .iter()
        .map(|e| {
            let value = match e.key.as_str() {
                "serialno" => overrides.serialno.as_deref().unwrap_or(&e.value),
                "token" => overrides.token.as_deref().unwrap_or(&e.value),
                "battery-voltage" => overrides.battery_voltage.as_deref().unwrap_or(&e.value),
                _ => &e.value,
            };
            format!("(bootloader) {}: {}", e.key, value)
        })
        .collect()
}

fn line_key(line: Option<&str>) -> String {
    line.map(|l| {
        let body = l.strip_prefix("(bootloader) ").unwrap_or(l);
        body.split(": ").next().unwrap_or("").to_string()
    })
    .unwrap_or_default()
}

/// Line-by-line diff. Differences on volatile keys are intentionally ignored.
pub fn diff_getvar(
    expected: &[String],
    actual: &[String],
    volatile_keys: &[String],
) -> Vec<String> {
    let mut out = Vec::new();
    let n = expected.len().max(actual.len());
    for i in 0..n {
        let e = expected.get(i).map(|s| s.as_str());
        let a = actual.get(i).map(|s| s.as_str());
        if e == a {
            continue;
        }
        let ke = line_key(e);
        let ka = line_key(a);
        if volatile_keys.iter().any(|k| k.as_str() == ke || k.as_str() == ka) {
            continue;
        }
        out.push(format!("line {}: expected {:?}, got {:?}", i + 1, e, a));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_values_and_prefixed_keys_parse() {
        let text = "(bootloader) variant: \n(bootloader) partition-size:sgpt: 3b08000\n(bootloader) partition-type:sgpt: raw data\n";
        let e = parse_getvar_dump(text).unwrap();
        assert_eq!(e[0].key, "variant");
        assert_eq!(e[0].value, "");
        assert_eq!(e[1].key, "partition-size:sgpt");
        assert_eq!(e[1].value, "3b08000");
        assert_eq!(e[2].value, "raw data");
    }

    #[test]
    fn multiple_wrap_artifacts_are_repaired() {
        let text = "(bootloader) fuse: yes\n(bootloader)\npartition-type:persistbak: ext4\n> chat header\n(bootloader)\nversion-bootloader: selene-abc\n";
        let e = parse_getvar_dump(text).unwrap();
        assert_eq!(e.len(), 3);
        assert_eq!(e[1].key, "partition-type:persistbak");
        assert_eq!(e[2].key, "version-bootloader");
        assert_eq!(e[2].value, "selene-abc");
    }

    #[test]
    fn host_noise_is_ignored() {
        let text = "fastboot getvar all\n─  fastboot getvar all ─╯\n(bootloader) secure: no\nall: Done!!\nFinished. Total time: 0.010s\n";
        let e = parse_getvar_dump(text).unwrap();
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].key, "secure");
    }

    #[test]
    fn diff_ignores_only_volatile_keys() {
        let expected = vec![
            "(bootloader) product: selene".to_string(),
            "(bootloader) serialno: aaaabbbbcccc".to_string(),
            "(bootloader) token: OLD".to_string(),
            "(bootloader) battery-voltage: 4123mV".to_string(),
        ];
        let actual = vec![
            "(bootloader) product: selene".to_string(),
            "(bootloader) serialno: 0123456789ab".to_string(),
            "(bootloader) token: NEW".to_string(),
            "(bootloader) battery-voltage: 4000mV".to_string(),
        ];
        assert!(diff_getvar(&expected, &actual, &["serialno".into(), "token".into(), "battery-voltage".into()]).is_empty());
        let broken = vec![
            "(bootloader) product: OTHER".to_string(),
            "(bootloader) serialno: 0123456789ab".to_string(),
            "(bootloader) token: NEW".to_string(),
            "(bootloader) battery-voltage: 4000mV".to_string(),
        ];
        assert_eq!(diff_getvar(&expected, &broken, &["serialno".into(), "token".into(), "battery-voltage".into()]).len(), 1);
    }

    #[test]
    fn export_keeps_trailing_space_for_empty_values() {
        let table = GetvarTable {
            provenance: PROV_REF_DUMP_1.into(),
            fidelity: FIDELITY_EXACT.into(),
            volatile_keys: VOLATILE_KEYS.iter().map(|s| s.to_string()).collect(),
            todo_verify: vec![],
            entries: vec![GetvarEntry {
                key: "variant".into(),
                value: "".into(),
                provenance: PROV_REF_DUMP_1.into(),
                fidelity: FIDELITY_EXACT.into(),
                volatile: false,
            }],
        };
        assert_eq!(export_getvar_lines(&table, &GetvarOverrides::default()), vec!["(bootloader) variant: "]);
    }
}
