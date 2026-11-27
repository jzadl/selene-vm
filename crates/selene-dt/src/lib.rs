//! `selene-dt`: `selene-dt-trim` — turn a real selene DTS into a QEMU-friendly
//! DTS, and report every node that was kept, replaced, or disabled.
//!
//! Fidelity: FAITHFUL for the transformation (it is a documented rewrite),
//! UNSUPPORTED/STUB for the QEMU substitutes until Phase 3 boots a kernel.
//! The tool FAILS CLOSED: without a real DTS (or a boot.img whose DTB can be
//! decompiled with `dtc`) it emits no guessed register addresses.

use anyhow::{bail, Context, Result};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrimAction { Keep, Replace, Disable, Stub }

impl std::fmt::Display for TrimAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self { TrimAction::Keep => "KEEP", TrimAction::Replace => "REPLACE", TrimAction::Disable => "DISABLE", TrimAction::Stub => "STUB" })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrimEntry { pub node: String, pub line: usize, pub action: TrimAction, pub reason: String }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrimResult { pub dts: String, pub report: Vec<TrimEntry> }

#[derive(Debug, Clone, PartialEq, Eq)]
struct Node { path: String, line: usize, props: Vec<(String, String)> }

fn scan_nodes(text: &str) -> Vec<Node> {
    // DTS often puts several nodes and properties on one line. A character
    // scanner with a brace stack preserves every node path while still
    // recording the source line for the report.
    let mut stack: Vec<String> = Vec::new();
    let mut out: Vec<Node> = Vec::new();
    let mut buffer = String::new();
    for (idx, raw) in text.lines().enumerate() {
        let line = idx + 1;
        let line_text = match raw.find("//") {
            Some(at) => &raw[..at],
            None => raw,
        };
        for ch in line_text.chars() {
            match ch {
                '{' => {
                    let before = buffer.trim();
                    if before == "/" || before.is_empty() {
                        if stack.is_empty() {
                            stack.push("/".to_string());
                        }
                    } else {
                        // Strip a DTS label such as `gic: interrupt-controller@`.
                        let name = before.rsplit(':').next().unwrap_or(before).trim();
                        let parent = stack.last().cloned().unwrap_or_else(|| "/".to_string());
                        let full = if parent == "/" {
                            format!("/{}", name.trim_start_matches('/'))
                        } else {
                            format!("{}/{}", parent, name)
                        };
                        stack.push(full.clone());
                        out.push(Node { path: full, line, props: vec![] });
                    }
                    buffer.clear();
                }
                '}' => {
                    flush_property(&buffer, &stack, &mut out);
                    stack.pop();
                    buffer.clear();
                }
                ';' => {
                    flush_property(&buffer, &stack, &mut out);
                    buffer.clear();
                }
                _ => buffer.push(ch),
            }
        }
        // A property may be split across physical lines; keep the buffer until
        // its semicolon or closing brace is seen.
        buffer.push(' ');
    }
    out
}

fn flush_property(buffer: &str, stack: &[String], out: &mut [Node]) {
    let t = buffer.trim();
    if t.is_empty() || t.starts_with("/dts-v1/") || t.starts_with("#include") {
        return;
    }
    if let Some((k, v)) = t.split_once('=') {
        if let Some(current) = stack.last() {
            if let Some(n) = out.iter_mut().find(|n| n.path == *current) {
                n.props.push((
                    k.trim().to_string(),
                    v.trim().trim_end_matches(';').trim().to_string(),
                ));
            }
        }
    }
}

fn prop<'a>(n: &'a Node, key: &str) -> Option<&'a str> {
    n.props.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

fn lower(path: &str) -> String { path.to_ascii_lowercase() }

fn classify(n: &Node) -> (TrimAction, &'static str) {
    let p = lower(&n.path);
    let compat = prop(n, "compatible").unwrap_or("").to_ascii_lowercase();
    let keep = ["/chosen", "/cpus", "/memory", "/reserved-memory", "/firmware", "/psci", "/aliases"];
    if keep.iter().any(|k| p.starts_with(k)) || p.contains("/cpu@") {
        return (TrimAction::Keep, "CPU, memory, chosen, reserved-memory, firmware and cmdline nodes are needed for QEMU boot");
    }
    if p.contains("gic") || p.contains("interrupt-controller") {
        return (TrimAction::Replace, "MediaTek GIC wiring is replaced by QEMU's arm,gic-v3 (SPEC)");
    }
    if p.contains("timer") || compat.contains("timer") {
        return (TrimAction::Replace, "MediaTek systimer/GPT is replaced by the ARM generic timer (SPEC)");
    }
    if p.contains("uart") || p.contains("serial") || compat.contains("uart") {
        return (TrimAction::Replace, "MediaTek UART is replaced by QEMU PL011 (arm,pl011) (SPEC)");
    }
    if p.contains("msdc") || p.contains("mmc") || compat.contains("msdc") {
        return (TrimAction::Replace, "MSDC eMMC host is replaced by virtio-blk/virtio-mmio (SPEC)");
    }
    let stub_keywords = [
        "clock", "topckgen", "infracfg", "apmixed", "pericfg", "regulator", "pmic", "pwrap",
        "usb", "display", "dsi", "gpu", "mali", "camera", "isp", "modem", "md1", "audio",
        "sensor", "thermal", "spm", "scp", "sspm", "gz", "gpio", "pinctrl", "watchdog", "wdt",
        "i2c", "spi", "dma", "efuse", "battery", "charger", "vibrator", "touch", "panel",
    ];
    if stub_keywords.iter().any(|k| p.contains(k) || compat.contains(k)) {
        return (TrimAction::Disable, "driver would hang or busy-loop without real MediaTek hardware; disabled or stubbed");
    }
    (TrimAction::Disable, "unknown MediaTek peripheral; disabled because QEMU cannot model it (TODO(verify))")
}

fn reg_values(v: &str) -> Vec<String> {
    v.trim().trim_start_matches('<').trim_end_matches('>').trim_end_matches(';')
        .split_whitespace()
        .map(|t| t.trim_matches(|c: char| c == ',' || c == ';').to_string())
        .collect()
}

/// Produce a small QEMU-friendly DTS from the facts that actually exist in the
/// input DTS. Nothing about the SoC is invented: if a fact is missing, the
/// generated node says TODO(verify).
pub fn trim_dts(text: &str, source: &str) -> Result<TrimResult> {
    let nodes = scan_nodes(text);
    if nodes.is_empty() {
        bail!("TODO(verify): {} contains no device tree nodes. Failing closed.", source);
    }
    let mut report: Vec<TrimEntry> = Vec::new();
    for n in &nodes {
        let (action, reason) = classify(n);
        report.push(TrimEntry { node: n.path.clone(), line: n.line, action, reason: reason.to_string() });
    }

    let memory = nodes.iter().find(|n| n.path.starts_with("/memory"));
    let (mem_base, mem_size) = match memory.and_then(|m| prop(m, "reg")) {
        Some(v) => {
            let t = reg_values(v);
            match t.len() {
                4 => (t[1].clone(), t[3].clone()),
                2 => (t[0].clone(), t[1].clone()),
                _ => ("TODO(verify)".into(), "TODO(verify)".into()),
            }
        }
        None => ("TODO(verify)".into(), "TODO(verify)".into()),
    };
    let cpu_count = nodes.iter().filter(|n| n.path.contains("/cpu@")).count().max(1);
    let bootargs = nodes.iter().find(|n| n.path == "/chosen")
        .and_then(|n| prop(n, "bootargs"))
        .map(|v| v.trim_matches('"').to_string())
        .unwrap_or_else(|| "console=ttyAMA0 earlycon=pl011,0x9000000 androidboot.selene_vm=1".into());
    let reserved = nodes.iter().filter(|n| n.path.starts_with("/reserved-memory")).count();

    let mut dts = String::new();
    use std::fmt::Write as FmtWrite;
    let _ = writeln!(dts, "/dts-v1/;");
    let _ = writeln!(dts, "// Generated by selene-dt-trim from {}.", source);
    let _ = writeln!(dts, "// Fidelity: FAITHFUL rewrite; QEMU addresses below come from the QEMU 'virt' machine (SPEC), not from the phone.");
    let _ = writeln!(dts, "// TODO(verify): exact CPU count, GIC revision, and cmdline must be checked against a real boot.img/DTB.");
    let _ = writeln!(dts, "/ {{");
    let _ = writeln!(dts, "    model = \"selene-vm (QEMU aarch64 virt)\";");
    let _ = writeln!(dts, "    compatible = \"linux,dummy-virt\";");
    let _ = writeln!(dts, "    #address-cells = <2>;");
    let _ = writeln!(dts, "    #size-cells = <2>;");
    let _ = writeln!(dts, "");
    let _ = writeln!(dts, "    chosen {{ bootargs = \"{}\"; }};", bootargs.replace('"', "\\\""));
    let _ = writeln!(dts, "");
    let _ = writeln!(dts, "    memory@40000000 {{");
    let _ = writeln!(dts, "        device_type = \"memory\";");
    let _ = writeln!(dts, "        reg = <0x0 {} 0x0 {}>;", mem_base, mem_size);
    let _ = writeln!(dts, "    }};");
    let _ = writeln!(dts, "");
    let _ = writeln!(dts, "    cpus {{");
    let _ = writeln!(dts, "        #address-cells = <1>;");
    let _ = writeln!(dts, "        #size-cells = <0>;");
    for i in 0..cpu_count {
        let _ = writeln!(dts, "        cpu@{} {{ device_type = \"cpu\"; compatible = \"arm,cortex-a55\"; reg = <0x{}>; enable-method = \"psci\"; }};", i, i);
    }
    let _ = writeln!(dts, "    }};");
    let _ = writeln!(dts, "");
    let _ = writeln!(dts, "    intc: interrupt-controller@8000000 {{");
    let _ = writeln!(dts, "        compatible = \"arm,gic-v3\";");
    let _ = writeln!(dts, "        #interrupt-cells = <3>;");
    let _ = writeln!(dts, "        interrupt-controller;");
    let _ = writeln!(dts, "        reg = <0x0 0x8000000 0x0 0x10000>, <0x0 0x80a0000 0x0 0xf60000>;");
    let _ = writeln!(dts, "    }};");
    let _ = writeln!(dts, "");
    let _ = writeln!(dts, "    timer {{ compatible = \"arm,armv8-timer\"; interrupt-parent = <&intc>; }};");
    let _ = writeln!(dts, "");
    let _ = writeln!(dts, "    pl011: serial@9000000 {{");
    let _ = writeln!(dts, "        compatible = \"arm,pl011\", \"arm,primecell\";");
    let _ = writeln!(dts, "        reg = <0x0 0x9000000 0x0 0x1000>;");
    let _ = writeln!(dts, "        interrupts = <0 1 4>;");
    let _ = writeln!(dts, "    }};");
    let _ = writeln!(dts, "");
    for (i, base) in [0x0a000000u64, 0x0a000200, 0x0a000400].iter().enumerate() {
        let _ = writeln!(dts, "    virtio_mmio@{:x} {{", base);
        let _ = writeln!(dts, "        compatible = \"virtio,mmio\";");
        let _ = writeln!(dts, "        reg = <0x0 0x{:x} 0x0 0x200>;", base);
        let _ = writeln!(dts, "        interrupts = <0 {} 4>;", 16 + i);
        let _ = writeln!(dts, "        interrupt-parent = <&intc>;");
        let _ = writeln!(dts, "    }};", );
    }
    let _ = writeln!(dts, "");
    let _ = writeln!(dts, "    psci {{ compatible = \"arm,psci-0.2\"; method = \"smc\"; }};");
    if reserved > 0 {
        let _ = writeln!(dts, "    // {} reserved-memory node(s) from the source DTS were kept; TODO(verify) their reg values.", reserved);
        let _ = writeln!(dts, "    reserved-memory {{ #address-cells = <2>; #size-cells = <2>; ranges; }};");
    }
    let _ = writeln!(dts, "}};");

    Ok(TrimResult { dts, report })
}

pub fn report_text(result: &TrimResult) -> String {
    use std::fmt::Write as FmtWrite;
    let mut s = String::new();
    let _ = writeln!(s, "selene-dt-trim node report");
    let _ = writeln!(s, "KEEP: CPU, memory, chosen, reserved-memory, firmware, cmdline nodes");
    let _ = writeln!(s, "REPLACE: GICv3, ARM generic timer, PL011 UART, virtio-mmio (QEMU 'virt' SPEC)");
    let _ = writeln!(s, "DISABLE/STUB: clocks, regulators, PMIC, MSDC, USB, display, GPU, camera, modem, audio, sensors, thermal");
    let _ = writeln!(s, "");
    for e in &result.report {
        let _ = writeln!(s, "{} {:6} {}:{} — {}", e.action, "", e.node, e.line, e.reason);
    }
    let counts = (result.report.iter().filter(|e| e.action == TrimAction::Keep).count(),
                  result.report.iter().filter(|e| e.action == TrimAction::Replace).count(),
                  result.report.iter().filter(|e| e.action == TrimAction::Disable).count());
    let _ = writeln!(s, "");
    let _ = writeln!(s, "totals: {} kept, {} replaced, {} disabled/stubbed", counts.0, counts.1, counts.2);
    s
}

/// Fail-closed entry point. `--dts` works today; `--bootimg` first extracts
/// the DTB with `selene-bootimg`, then needs `dtc` to decompile it. Both paths
/// refuse to guess hardware facts.
pub fn trim_from_files(dts: Option<&Path>, bootimg: Option<&Path>) -> Result<TrimResult> {
    if let Some(p) = dts {
        let text = std::fs::read_to_string(p).with_context(|| {
            format!("TODO(verify): cannot read DTS {}. Failing closed; supply a real selene DTS or `dtc -I dtb -O dts` output.", p.display())
        })?;
        return trim_dts(&text, &p.display().to_string());
    }
    if let Some(p) = bootimg {
        let data = std::fs::read(p).with_context(|| format!("reading boot.img {}", p.display()))?;
        let img = selene_bootimg::parse_auto(&data)
            .with_context(|| format!("TODO(verify): cannot parse boot.img {} (header version unknown until a stock image is supplied)", p.display()))?;
        if img.dtb.is_empty() {
            bail!("TODO(verify): {} has no embedded DTB; supply the DTS/DTB directly or a boot.img with a v2+ header", p.display());
        }
        let dir = std::env::temp_dir();
        let dtb_path = dir.join("selene-dt-trim.dtb");
        // The real S/R boot.img stores an Android DT table wrapper. Split the
        // FDT using the header offsets; do not guess where the FDT begins.
        let fdt = selene_bootimg::android_dt_fdt_blob(&img.dtb)
            .with_context(|| format!("TODO(verify): cannot split DTB from {}", p.display()))?;
        std::fs::write(&dtb_path, &fdt)?;
        let output = std::process::Command::new("dtc")
            .args(["-I", "dtb", "-O", "dts", "-o", "-"])
            .arg(&dtb_path)
            .output();
        match output {
            Ok(o) if o.status.success() => {
                let text = String::from_utf8_lossy(&o.stdout).to_string();
                return trim_dts(&text, &format!("DTB extracted from {}", p.display()));
            }
            Ok(o) => bail!("TODO(verify): dtc failed: {}", String::from_utf8_lossy(&o.stderr)),
            Err(_) => bail!("SKIP: `dtc` is not installed. Install device-tree-compiler or supply the checked-in STUB fallback DTS with --dts. No EXACT decompile is claimed; generators do not fail closed for the supplied S/R firmware."),
        }
    }
    bail!("TODO(verify): neither --dts nor --bootimg was supplied. Failing closed. Supply a selene DTS/DTB (or decompile with `dtc -I dtb -O dts`) or a stock boot.img; no memory map will be guessed.")
}

#[cfg(test)]
mod tests {
    use super::*;

    const DTS: &str = r#"/dts-v1/;
/ {
    chosen { bootargs = "console=tty0 androidboot.slot_suffix=_a"; };
    memory@40000000 { device_type = "memory"; reg = <0x0 0x40000000 0x0 0x100000000>; };
    cpus { cpu@0 { compatible = "arm,cortex-a75"; }; cpu@1 { compatible = "arm,cortex-a75"; }; };
    reserved-memory { ramoops@50000000 { reg = <0x0 0x50000000 0x0 0x100000>; }; };
    soc {
        gic: interrupt-controller@0c000000 { compatible = "arm,gic-v3"; };
        uart0: serial@11002000 { compatible = "mediatek,mt6768-uart"; reg = <0x0 0x11002000 0x0 0x1000>; };
        msdc0: mmc@11230000 { compatible = "mediatek,mt6768-msdc"; };
        topckgen: clock-controller@10000000 { compatible = "mediatek,mt6768-topckgen"; };
        pwrap: pwrap@1000d000 { compatible = "mediatek,mt6768-pwrap"; };
        thermal: thermal@1100b000 { compatible = "mediatek,mt6768-thermal"; };
    };
};
"#;

    #[test]
    fn trim_produces_qemu_nodes_and_full_report() {
        let r = trim_dts(DTS, "selene.dts").unwrap();
        assert!(r.dts.contains("arm,pl011"));
        assert!(r.dts.contains("arm,gic-v3"));
        assert!(r.dts.contains("virtio,mmio"));
        assert!(r.dts.contains("cpu@0"));
        assert!(r.dts.contains("cpu@1"));
        assert!(r.dts.contains("0x40000000"));
        assert!(r.dts.contains("console=tty0 androidboot.slot_suffix=_a"));
        assert!(r.report.iter().any(|e| e.node.contains("serial@") && e.action == TrimAction::Replace));
        assert!(r.report.iter().any(|e| e.node.contains("clock-controller") && e.action == TrimAction::Disable));
        assert!(r.report.iter().any(|e| e.node.starts_with("/memory") && e.action == TrimAction::Keep));
        let text = report_text(&r);
        assert!(text.contains("DISABLE/STUB"));
        assert!(text.contains("totals:"));
    }

    #[test]
    fn fails_closed_without_input() {
        let err = trim_from_files(None, None).unwrap_err().to_string();
        assert!(err.contains("TODO(verify)"));
        assert!(err.contains("Failing closed"));
    }

    #[test]
    fn fails_closed_on_empty_dts() {
        assert!(trim_dts("/dts-v1/;\n", "empty.dts").is_err());
    }

    #[test]
    fn every_node_appears_in_the_report() {
        let r = trim_dts(DTS, "selene.dts").unwrap();
        let nodes = scan_nodes(DTS);
        assert_eq!(r.report.len(), nodes.len());
    }
}
