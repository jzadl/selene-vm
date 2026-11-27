//! DTS -> TOML memory-map generator.
//!
//! The attached repo has no DTS, so this tool **fails closed**: it never emits
//! guessed addresses. Once a selene DTS/DTB is supplied it extracts `reg`,
//! `interrupts`, `compatible`, and `bootargs` from the actual file with exact
//! path:line provenance.

use crate::*;
use anyhow::{bail, Context, Result};
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DtsNode {
    pub path: String,
    pub line: usize,
    pub properties: Vec<(String, String, usize)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DtsFacts {
    pub path: String,
    pub nodes: Vec<DtsNode>,
    pub memory: Vec<MemoryRegion>,
    pub interrupts: Vec<String>,
    pub chosen_bootargs: Option<String>,
}

fn node_name(line: &str) -> Option<String> {
    let before = line.split('{').next()?.trim();
    if before.is_empty() || before.starts_with('/') && !before.contains('@') && before == "/" {
        return None;
    }
    Some(before.to_string())
}

fn hex_tokens(value: &str) -> Vec<u64> {
    value
        .trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim_end_matches(';')
        .split_whitespace()
        .filter_map(|t| {
            let t = t.trim_matches(|c: char| c == ',' || c == ';');
            let t = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
            u64::from_str_radix(t, 16).ok()
        })
        .collect()
}

/// Minimal, line-oriented DTS reader. It understands node nesting and
/// `name = value;` properties; it does not attempt a full DTS grammar. Every
/// extracted fact keeps its `path:line` so the TOML can cite the source.
pub fn parse_dts(path: &Path) -> Result<DtsFacts> {
    let text = std::fs::read_to_string(path).with_context(|| {
        format!(
            "TODO(verify): cannot read DTS {}. Supply the selene DTS (or `dtc -I dtb -O dts` output) before generating a memory map; failing closed.",
            path.display()
        )
    })?;
    let mut stack: Vec<String> = Vec::new();
    let mut facts = DtsFacts {
        path: path.display().to_string(),
        ..Default::default()
    };

    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with("//") || line.starts_with("/dts-v1/") || line.starts_with("#include") {
            continue;
        }
        if line.contains('{') {
            if let Some(name) = node_name(line) {
                let parent = stack.last().cloned().unwrap_or_default();
                let full = if parent.is_empty() || parent == "/" {
                    format!("/{}", name.trim_start_matches('/'))
                } else {
                    format!("{}/{}", parent, name)
                };
                stack.push(full.clone());
                facts.nodes.push(DtsNode { path: full, line: line_no, properties: vec![] });
            }
            continue;
        }
        if line.starts_with('}') || line.starts_with("};") {
            stack.pop();
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim().to_string();
            let value = v.trim().trim_end_matches(';').trim().to_string();
            if let Some(current) = stack.last() {
                if let Some(node) = facts.nodes.iter_mut().find(|n| n.path == *current) {
                    node.properties.push((key, value, line_no));
                }
            }
        }
    }

    for node in &facts.nodes {
        let reg = node
            .properties
            .iter()
            .find(|(k, _, _)| k == "reg")
            .map(|(_, v, l)| (v.clone(), *l));
        if let Some((value, line_no)) = reg {
            let t = hex_tokens(&value);
            let (base, size) = match t.len() {
                4 => ((t[0] << 32) | t[1], (t[2] << 32) | t[3]),
                2 => (t[0], t[1]),
                _ => {
                    facts.memory.push(MemoryRegion {
                        name: node.path.clone(),
                        node: node.path.clone(),
                        base: "TODO(verify)".into(),
                        size: "TODO(verify)".into(),
                        provenance: format!("REPO ({}:{})", facts.path, line_no),
                        fidelity: FIDELITY_STUB.into(),
                        note: "reg cell count was not 2 or 4; needs #address-cells/#size-cells resolution".into(),
                    });
                    continue;
                }
            };
            let is_memory = node.path.starts_with("/memory") || node.path.contains("reserved-memory");
            facts.memory.push(MemoryRegion {
                name: if is_memory { "dram_or_reserved".into() } else { node.path.clone() },
                node: node.path.clone(),
                base: format!("0x{:x}", base),
                size: format!("0x{:x}", size),
                provenance: format!("REPO ({}:{})", facts.path, line_no),
                fidelity: FIDELITY_FAITHFUL.into(),
                note: if is_memory {
                    "Memory node from DTS; TODO(verify) against the compiled DTB with dtc".into()
                } else {
                    "Peripheral reg from DTS; confirm against the kernel driver".into()
                },
            });
        }
        for (key, value, line_no) in &node.properties {
            if key == "interrupts" {
                facts.interrupts.push(format!(
                    "{} interrupts = {} (REPO ({}:{}))",
                    node.path, value, facts.path, line_no
                ));
            }
            if key == "bootargs" && node.path.contains("chosen") {
                facts.chosen_bootargs = Some(value.trim_matches('"').to_string());
            }
        }
    }

    if facts.memory.is_empty() {
        bail!(
            "TODO(verify): {} contains no usable `reg` properties. Failing closed; no memory map was generated. Supply the real selene DTS with /memory and /soc nodes.",
            path.display()
        );
    }
    Ok(facts)
}

/// Build the `memory_map` profile section from a DTS, with an explicit
/// provenance label. Phase 3 passes `FIRMWARE:<generation>` so every value
/// cites the real boot.img DTB. Fails closed on a missing or unusable DTS;
/// never fills gaps from memory.
pub fn build_memory_map_with_provenance(dts_path: &Path, provenance: &str) -> Result<MemoryMap> {
    let mut facts = parse_dts(dts_path)?;
    let prefix = format!("{} (", provenance);
    for region in &mut facts.memory {
        region.provenance = region.provenance.replacen("REPO (", &prefix, 1);
        if provenance.starts_with("FIRMWARE:") {
            region.fidelity = FIDELITY_EXACT.to_string();
            if region.note.starts_with("Memory node from DTS") {
                region.note = "Memory/reg value read from the real boot.img DTB; QEMU virt replacement is SPEC/STUB".to_string();
            } else if region.note.starts_with("Peripheral reg from DTS") {
                region.note = "Peripheral reg value read from the real boot.img DTB; QEMU virt replacement is SPEC/STUB".to_string();
            }
        }
    }
    for irq in &mut facts.interrupts {
        *irq = irq.replacen("REPO (", &prefix, 1);
    }
    let mut todo = vec![
        "CPU topology, GIC type, timer, UART, MSDC, and PMIC register maps: TODO(verify) from this DTS and the kernel drivers.".into(),
        format!("cmdline: TODO(verify) from boot.img / chosen/bootargs; provenance {}", provenance),
    ];
    if let Some(bootargs) = &facts.chosen_bootargs {
        todo.push(format!("chosen/bootargs found: {:?}; TODO(verify) against boot.img cmdline", bootargs));
    } else {
        todo.push("No chosen/bootargs in the DTS; TODO(verify) cmdline from boot.img.".into());
    }
    let fidelity = if provenance.starts_with("FIRMWARE:") { FIDELITY_EXACT } else { FIDELITY_FAITHFUL };
    Ok(MemoryMap {
        source: facts.path.clone(),
        provenance: provenance.to_string(),
        fidelity: fidelity.to_string(),
        interrupts: facts.interrupts.clone(),
        todo_verify: todo,
        regions: facts.memory.clone(),
    })
}

/// Backwards-compatible wrapper used by older callers and unit tests.
pub fn build_memory_map(dts_path: &Path) -> Result<MemoryMap> {
    build_memory_map_with_provenance(dts_path, PROV_REPO)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const SYNTHETIC_DTS: &str = r#"/dts-v1/;
/ {
    #address-cells = <2>;
    #size-cells = <2>;
    chosen {
        bootargs = "console=ttyAMA0 androidboot.slot_suffix=_a";
    };
    memory@40000000 {
        device_type = "memory";
        reg = <0x0 0x40000000 0x0 0x100000000>;
    };
    soc {
        uart0: serial@11002000 {
            compatible = "mediatek,mt6768-uart";
            reg = <0x0 0x11002000 0x0 0x1000>;
            interrupts = <GIC_SPI 91 IRQ_TYPE_LEVEL_HIGH 0>;
        };
    };
};
"#;

    fn temp_dts(text: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("selene.dts");
        let mut f = std::fs::File::create(&p).unwrap();
        f.write_all(text.as_bytes()).unwrap();
        (dir, p)
    }

    #[test]
    fn missing_dts_fails_closed() {
        let (_d, p) = temp_dts("");
        std::fs::remove_file(&p).unwrap();
        let err = build_memory_map(&p).unwrap_err().to_string();
        assert!(err.contains("TODO(verify)"));
        assert!(err.contains("failing closed") || err.contains("Failing closed"));
    }

    #[test]
    fn dts_without_reg_fails_closed() {
        let (_d, p) = temp_dts("/dts-v1/;\n/ { chosen { bootargs = \"x\"; }; };\n");
        let err = build_memory_map(&p).unwrap_err().to_string();
        assert!(err.contains("no usable `reg`"));
    }

    #[test]
    fn synthetic_dts_yields_cited_regions_and_interrupts() {
        let (_d, p) = temp_dts(SYNTHETIC_DTS);
        let facts = parse_dts(&p).unwrap();
        assert_eq!(facts.memory.len(), 2);
        assert_eq!(facts.memory[0].base, "0x40000000");
        assert_eq!(facts.memory[0].size, "0x100000000");
        assert!(facts.memory[0].provenance.contains("selene.dts:"));
        assert_eq!(facts.interrupts.len(), 1);
        assert!(facts.interrupts[0].contains("serial@11002000"));
        assert_eq!(facts.chosen_bootargs.as_deref(), Some("console=ttyAMA0 androidboot.slot_suffix=_a"));
        let mm = build_memory_map(&p).unwrap();
        assert_eq!(mm.regions.len(), 2);
        assert_eq!(mm.provenance, PROV_REPO);
    }

    #[test]
    fn generated_region_is_cited_to_exact_line() {
        let (_d, p) = temp_dts(SYNTHETIC_DTS);
        let mm = build_memory_map(&p).unwrap();
        let line = SYNTHETIC_DTS.lines().position(|l| l.contains("reg = <0x0 0x40000000")).unwrap() + 1;
        assert!(mm.regions[0].provenance.contains(&format!(":{}", line)));
    }
}
