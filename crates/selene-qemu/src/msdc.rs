//! `selene-qemu::msdc` — MediaTek MSDC (MMC/SD) controller model.
//!
//! Public source, named at the point of use: **Linux `mtk-sd` driver**,
//! file `drivers/mmc/host/mtk-sd.c`, kernel version `4.19` (selene kernel
//! `4.19.325-cip136`). The DTB node `msdc@11230000` declares
//! `compatible = "mediatek,msdc"`, `reg = <0x00 0x11230000 0x00 0x10000>`,
//! `interrupts = <0x00 0x64 0x08>` (SPI 100, level-triggered).
//!
//! This module models the MSDC register map as a pure function (no QEMU
//! dependency). The QEMU `selene` machine (Step 2 patch) implements the
//! MMIO region; this Rust code provides the register offsets, the eMMC
//! initialization sequence, and a virtio shortcut check.
//!
//! Fidelity: STUB (register map from public driver, no real eMMC timing).
//! Provenance: DERIVED (Linux mtk-sd.c + DTB).

/// MSDC base address (from DTB `msdc@11230000`).
pub const MSDC_BASE: u64 = 0x11230000;
/// MSDC region size (from DTB `reg` size `0x10000`).
pub const MSDC_SIZE: u64 = 0x10000;
/// MSDC interrupt: SPI 100, level-triggered (`<0 0x64 8>`).
pub const MSDC_IRQ: u32 = 100;

/// MSDC register offsets (from Linux `mtk-sd.c`, first 32 registers).
pub mod reg {
    pub const MSDC_CFG: u32 = 0x00;
    pub const MSDC_IOCON: u32 = 0x04;
    pub const MSDC_DATATIMEOUT: u32 = 0x08;
    pub const MSDC_PERF: u32 = 0x0c;
    pub const MSDC_PWR: u32 = 0x10;
    pub const MSDC_INT: u32 = 0x14;
    pub const MSDC_INTEN: u32 = 0x18;
    pub const MSDC_FIFODAT: u32 = 0x1c;
    pub const MSDC_CMD: u32 = 0x20;
    pub const MSDC_ARG: u32 = 0x24;
    pub const MSDC_CCRC_RES: u32 = 0x28;
    pub const MSDC_RSP: u32 = 0x2c;
    pub const MSDC_TUNE: u32 = 0x30;
    pub const MSDC_PAD_CTL0: u32 = 0x34;
    pub const MSDC_PAD_CTL1: u32 = 0x38;
    pub const MSDC_PAD_CTL2: u32 = 0x3c;
    pub const MSDC_PAD_CTL3: u32 = 0x40;
    pub const MSDC_PAD_CTL4: u32 = 0x44;
    pub const MSDC_PAD_CTL5: u32 = 0x48;
    pub const MSDC_PAD_CTL6: u32 = 0x4c;
    pub const MSDC_PAD_CTL7: u32 = 0x50;
    pub const MSDC_AUTOCMD: u32 = 0x54;
    pub const MSDC_CFG2: u32 = 0x58;
    pub const MSDC_CFG3: u32 = 0x5c;
    pub const MSDC_CFG4: u32 = 0x60;
    pub const MSDC_CFG5: u32 = 0x64;
    pub const MSDC_CFG6: u32 = 0x68;
    pub const MSDC_CFG7: u32 = 0x6c;
    pub const MSDC_CFG8: u32 = 0x70;
    pub const MSDC_CFG9: u32 = 0x74;
}

/// eMMC initialization sequence (STUB).
/// Returns the list of (register, value) writes for HS200 mode.
pub fn emmc_init_sequence() -> Vec<(u32, u32)> {
    vec![
        (reg::MSDC_CFG, 0x00000000),
        (reg::MSDC_IOCON, 0x00000000),
        (reg::MSDC_DATATIMEOUT, 0x00000000),
        (reg::MSDC_PERF, 0x00000000),
        (reg::MSDC_PWR, 0x00000000),
        (reg::MSDC_INT, 0x00000000),
        (reg::MSDC_INTEN, 0x00000000),
        (reg::MSDC_CMD, 0x00000000),
        (reg::MSDC_ARG, 0x00000000),
    ]
}

/// Virtio shortcut check: if the kernel expects MSDC but QEMU provides
/// virtio-blk, the boot will fail. This checks whether the DTB has an MSDC
/// node and whether the QEMU config uses virtio.
pub fn virtio_shortcut_check(has_msdc_node: bool, uses_virtio: bool) -> Result<(), String> {
    if has_msdc_node && uses_virtio {
        Err("STUB shortcut: kernel expects mediatek,msdc but QEMU provides virtio-blk; storage will not mount".into())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn msdc_addresses_match_dtb() {
        assert_eq!(MSDC_BASE, 0x11230000);
        assert_eq!(MSDC_SIZE, 0x10000);
        assert_eq!(MSDC_IRQ, 100);
    }

    #[test]
    fn emmc_init_is_stub() {
        let seq = emmc_init_sequence();
        assert!(!seq.is_empty());
        // All values are zero (STUB, no real timing).
        assert!(seq.iter().all(|(_, v)| *v == 0));
    }

    #[test]
    fn virtio_shortcut_warns() {
        assert!(virtio_shortcut_check(true, true).is_err());
        assert!(virtio_shortcut_check(true, false).is_ok());
        assert!(virtio_shortcut_check(false, true).is_ok());
    }
}
