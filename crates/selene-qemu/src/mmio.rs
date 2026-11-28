//! `selene-qemu::mmio` — MMIO trace hardening and generator.
//!
//! Provides a pure-function MMIO trace recorder and a generator that
//! produces a QEMU `-trace` event list from a trace log.
//!
//! Fidelity: STUB (trace format is DERIVED from QEMU trace events).
//! Provenance: DERIVED.

use std::collections::BTreeMap;

/// A single MMIO access.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MmioAccess {
    pub addr: u64,
    pub size: u32,
    pub is_write: bool,
    pub value: u64,
}

/// MMIO trace: ordered list of accesses with per-address counts.
#[derive(Debug, Clone, Default)]
pub struct MmioTrace {
    pub accesses: Vec<MmioAccess>,
    pub counts: BTreeMap<u64, usize>,
}

impl MmioTrace {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&mut self, addr: u64, size: u32, is_write: bool, value: u64) {
        self.counts.entry(addr).and_modify(|c| *c += 1).or_insert(1);
        self.accesses.push(MmioAccess { addr, size, is_write, value });
    }

    pub fn count_for(&self, addr: u64) -> usize {
        self.counts.get(&addr).copied().unwrap_or(0)
    }

    pub fn total(&self) -> usize {
        self.accesses.len()
    }

    /// Generate a QEMU `-trace` event list from the trace.
    /// Format: `events=<trace-file>` where the file contains lines like
    /// `memory_region_access(size, addr, value, is_write)`.
    pub fn generate_trace_events(&self) -> String {
        let mut lines = Vec::new();
        for access in &self.accesses {
            lines.push(format!(
                "memory_region_access({},0x{:x},0x{:x},{})",
                access.size,
                access.addr,
                access.value,
                if access.is_write { "1" } else { "0" }
            ));
        }
        lines.join("\n")
    }

    /// Hardening: check for unaligned accesses or accesses outside the
    /// expected MMIO regions.
    pub fn hardening_violations(&self, regions: &[(u64, u64)]) -> Vec<String> {
        let mut violations = Vec::new();
        for access in &self.accesses {
            let in_region = regions.iter().any(|(base, size)| {
                access.addr >= *base && access.addr < base + size
            });
            if !in_region {
                violations.push(format!(
                    "access to 0x{:x} outside known MMIO regions",
                    access.addr
                ));
            }
            if access.size > 0 && access.addr % (access.size as u64) != 0 {
                violations.push(format!(
                    "unaligned access to 0x{:x} size {}",
                    access.addr, access.size
                ));
            }
        }
        violations
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_records_and_counts() {
        let mut trace = MmioTrace::new();
        trace.record(0x11230000, 4, true, 0x1234);
        trace.record(0x11230000, 4, false, 0);
        trace.record(0x11002000, 4, true, 0x5678);
        assert_eq!(trace.total(), 3);
        assert_eq!(trace.count_for(0x11230000), 2);
        assert_eq!(trace.count_for(0x11002000), 1);
        assert_eq!(trace.count_for(0x99999999), 0);
    }

    #[test]
    fn trace_generates_events() {
        let mut trace = MmioTrace::new();
        trace.record(0x11230000, 4, true, 0x1234);
        let events = trace.generate_trace_events();
        assert!(events.contains("memory_region_access(4,0x11230000,0x1234,1)"));
    }

    #[test]
    fn hardening_detects_out_of_region() {
        let mut trace = MmioTrace::new();
        trace.record(0x99999000, 4, true, 0);
        let regions = vec![(0x11230000, 0x10000)];
        let violations = trace.hardening_violations(&regions);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].contains("outside known MMIO"));
    }

    #[test]
    fn hardening_detects_out_of_region_and_unaligned() {
        let mut trace = MmioTrace::new();
        trace.record(0x99999999, 4, true, 0);
        let regions = vec![(0x11230000, 0x10000)];
        let violations = trace.hardening_violations(&regions);
        assert_eq!(violations.len(), 2);
        assert!(violations.iter().any(|v| v.contains("outside known MMIO")));
        assert!(violations.iter().any(|v| v.contains("unaligned")));
    }

    #[test]
    fn hardening_detects_unaligned() {
        let mut trace = MmioTrace::new();
        trace.record(0x11230001, 4, true, 0);
        let regions = vec![(0x11230000, 0x10000)];
        let violations = trace.hardening_violations(&regions);
        assert!(violations.iter().any(|v| v.contains("unaligned")));
    }
}
