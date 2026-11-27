//! `selene-vm import-getvar`: build (or update) a device profile from a real
//! `fastboot getvar all` dump. Mandatory Phase 1 deliverable, first tested
//! against REF-DUMP-1.

use crate::getvar::{parse_getvar_dump, VOLATILE_KEYS};
use crate::*;
use anyhow::{anyhow, Context, Result};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64[((n >> 18) & 63) as usize] as char);
        out.push(B64[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { B64[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[(n & 63) as usize] as char } else { '=' });
    }
    out
}

/// 12 lowercase hex characters, deterministic per virtual device seed.
/// Never derived from a real device identifier.
pub fn generated_serialno(seed: &str) -> String {
    let d = Sha256::digest(format!("selene-vm/serialno/{}", seed).as_bytes());
    hex::encode(&d[..6])
}

/// Plausible base64-looking token, deterministic per virtual device seed.
/// Never derived from a real device identifier.
pub fn generated_token(seed: &str) -> String {
    let d = Sha256::digest(format!("selene-vm/token/{}", seed).as_bytes());
    base64_encode(&d)
}

fn parse_hex(s: &str, what: &str) -> Result<u64> {
    let t = s.trim();
    let body = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    u64::from_str_radix(body, 16)
        .or_else(|_| t.parse::<u64>())
        .with_context(|| format!("parsing {} from {:?}", what, s))
}

fn parse_dec(s: &str, what: &str) -> Result<u32> {
    s.trim()
        .parse::<u32>()
        .with_context(|| format!("parsing {} from {:?}", what, s))
}

fn yes(s: Option<&String>) -> bool {
    s.map(|v| v.trim() == "yes").unwrap_or(false)
}

fn base_and_slot(name: &str, yes_bases: &BTreeSet<String>) -> (String, String, bool) {
    if name.len() > 2 && (name.ends_with("_a") || name.ends_with("_b")) {
        let base = &name[..name.len() - 2];
        let slot = &name[name.len() - 1..];
        if yes_bases.contains(base) {
            return (base.to_string(), slot.to_string(), true);
        }
    }
    if yes_bases.contains(name) {
        return (name.to_string(), String::new(), true);
    }
    (name.to_string(), String::new(), false)
}

fn fidelity_entry(feature: &str, label: &str, note: &str) -> FidelityEntry {
    FidelityEntry {
        feature: feature.to_string(),
        label: label.to_string(),
        note: note.to_string(),
    }
}

/// Build a complete profile from a repaired `getvar all` dump.
///
/// `source_label` is recorded in metadata (for example "REF-DUMP-1").
/// `seed` is used only to generate per-device identifiers.
pub fn profile_from_dump(text: &str, source_label: &str, seed: &str) -> Result<Profile> {
    let entries = parse_getvar_dump(text)?;
    let getvar = GetvarTable {
        provenance: PROV_REF_DUMP_1.to_string(),
        fidelity: FIDELITY_EXACT.to_string(),
        volatile_keys: VOLATILE_KEYS.iter().map(|s| s.to_string()).collect(),
        todo_verify: vec![
            "fastbootd-only variables (snapshot-update-status, super-partition-name, is-logical:*, current-fastboot-mode, version-vndk) are absent; TODO(verify) with a fastbootd dump and a real super.img".into(),
            "version-bootloader payload is 59 characters and may be truncated by LK; TODO(verify) with an LK UART log".into(),
        ],
        entries,
    };

    let mut sizes: BTreeMap<String, u64> = BTreeMap::new();
    let mut types: BTreeMap<String, String> = BTreeMap::new();
    let mut has_slot: BTreeMap<String, bool> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut scalars: BTreeMap<String, String> = BTreeMap::new();

    for e in &getvar.entries {
        if let Some(n) = e.key.strip_prefix("partition-size:") {
            let v = parse_hex(&e.value, &format!("partition-size:{}", n))?;
            sizes.insert(n.to_string(), v);
            order.push(n.to_string());
        } else if let Some(n) = e.key.strip_prefix("partition-type:") {
            types.insert(n.to_string(), e.value.clone());
        } else if let Some(n) = e.key.strip_prefix("has-slot:") {
            has_slot.insert(n.to_string(), e.value.trim() == "yes");
        } else {
            scalars.insert(e.key.clone(), e.value.clone());
        }
    }

    if sizes.len() != types.len() || sizes.keys().collect::<BTreeSet<_>>() != types.keys().collect::<BTreeSet<_>>() {
        return Err(anyhow!("partition-size and partition-type entries do not match"));
    }
    let yes_bases: BTreeSet<String> = has_slot
        .iter()
        .filter(|(_, v)| **v)
        .map(|(k, _)| k.clone())
        .collect();

    // DERIVED geometry: the dump lists partitions in reverse GPT order. Reverse
    // it to approximate on-disk order and sum sizes. No alignment gaps are
    // invented. preloader* are excluded from the user area (section -0.5D.4).
    let mut cursor: u64 = 0;
    let mut offsets: BTreeMap<String, u64> = BTreeMap::new();
    for name in order.iter().rev() {
        let (base, _, _) = base_and_slot(name, &yes_bases);
        if base == "preloader" {
            continue;
        }
        let size = sizes[name];
        offsets.insert(name.clone(), cursor);
        cursor = cursor
            .checked_add(size)
            .ok_or_else(|| anyhow!("derived partition offsets overflow u64"))?;
    }
    let all_sum: u64 = sizes.values().sum();
    let user_sum = cursor;

    let mut partitions = Vec::with_capacity(order.len());
    for name in &order {
        let (base, slot, slotted) = base_and_slot(name, &yes_bases);
        let size = sizes[name];
        let fs_type = types.get(name).cloned().unwrap_or_else(|| "raw data".into());
        let emmc_boot = base == "preloader";
        let location = if emmc_boot { LOCATION_EMMC_BOOT } else { LOCATION_USER_AREA };
        let gpt_entry = !emmc_boot && name != "pgpt" && name != "sgpt";
        let custom = name == "xnusys";
        let todo = if emmc_boot {
            "preloader* most likely live in eMMC BOOT1/BOOT2, not the user-area GPT (DERIVED). TODO(verify) with a scatter file, EXT_CSD, or mtkclient printgpt.".to_string()
        } else if name == "pgpt" || name == "sgpt" {
            "MediaTek GPT wrapper region; sizes are EXACT but the interpretation is DERIVED. TODO(verify) with a real GPT dump.".to_string()
        } else {
            "Real start LBA and any GPT alignment gap are unknown; offset is DERIVED from cumulative sizes. TODO(verify) with a scatter file or GPT dump.".to_string()
        };
        partitions.push(Partition {
            name: name.clone(),
            base_name: base,
            slot,
            slotted,
            size_bytes: size,
            size_hex: format!("0x{:x}", size),
            fs_type,
            gpt_entry,
            flashable: true,
            custom,
            optional: custom,
            offset_bytes: offsets.get(name).copied(),
            offset_provenance: PROV_DERIVED.to_string(),
            location: location.to_string(),
            provenance: PROV_REF_DUMP_1.to_string(),
            fidelity: FIDELITY_EXACT.to_string(),
            todo_verify: todo,
        });
    }

    let is_userspace = scalars
        .get("is-userspace")
        .map(|v| v.trim() == "yes")
        .unwrap_or(false);
    let slot_count = parse_dec(
        scalars.get("slot-count").map(|s| s.as_str()).unwrap_or("2"),
        "slot-count",
    )?;
    let device = Device {
        product: scalars.get("product").cloned().unwrap_or_default(),
        kernel: scalars.get("kernel").cloned().unwrap_or_default(),
        is_userspace,
        slot_count,
        current_slot: scalars.get("current-slot").cloned().unwrap_or_else(|| "a".into()),
        a_b_default: slot_count == 2,
        logical_block_size: parse_hex(
            scalars.get("logical-block-size").map(|s| s.as_str()).unwrap_or("0x200"),
            "logical-block-size",
        )?,
        erase_block_size: parse_hex(
            scalars.get("erase-block-size").map(|s| s.as_str()).unwrap_or("0x80000"),
            "erase-block-size",
        )?,
        max_download_size: parse_hex(
            scalars.get("max-download-size").map(|s| s.as_str()).unwrap_or("0x8000000"),
            "max-download-size",
        )?,
        hw_revision: scalars.get("hw-revision").cloned().unwrap_or_default(),
        variant: scalars.get("variant").cloned().unwrap_or_default(),
        version: scalars.get("version").cloned().unwrap_or_default(),
        battery_voltage_mv: scalars
            .get("battery-voltage")
            .and_then(|v| v.trim().strip_suffix("mV"))
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(4123),
        serialno: generated_serialno(seed),
        token: generated_token(seed),
        // DERIVED from the fastboot protocol and Android boot flow, not from
        // the dump. Exact mode names TODO(verify) with preloader.bin/lk.img.
        boot_modes: vec![
            "bootloader".into(),
            "fastbootd".into(),
            "recovery".into(),
            "android".into(),
            "meta".into(),
            "factory".into(),
        ],
    };

    let slots = Slots {
        current: device.current_slot.clone(),
        a: SlotState {
            successful: yes(scalars.get("slot-successful:a")),
            unbootable: yes(scalars.get("slot-unbootable:a")),
            retry_count: parse_dec(
                scalars.get("slot-retry-count:a").map(|s| s.as_str()).unwrap_or("0"),
                "slot-retry-count:a",
            )?,
        },
        b: SlotState {
            successful: yes(scalars.get("slot-successful:b")),
            unbootable: yes(scalars.get("slot-unbootable:b")),
            retry_count: parse_dec(
                scalars.get("slot-retry-count:b").map(|s| s.as_str()).unwrap_or("0"),
                "slot-retry-count:b",
            )?,
        },
    };

    let bootloader = Bootloader {
        patched: "kaeru".to_string(),
        lock_state_spoofing: scalars.get("is-spoofing").map(|v| v.trim() == "1").unwrap_or(false),
        kaeru_version: scalars.get("kaeru-version").cloned().unwrap_or_default(),
        is_spoofing: parse_dec(
            scalars.get("is-spoofing").map(|s| s.as_str()).unwrap_or("0"),
            "is-spoofing",
        )?,
        unlocked: scalars.get("unlocked").map(|v| v.trim() == "yes").unwrap_or(false),
        secure: scalars.get("secure").map(|v| v.trim() == "yes").unwrap_or(false),
        fuse: scalars.get("fuse").map(|v| v.trim() == "yes").unwrap_or(false),
        warranty: scalars.get("warranty").map(|v| v.trim() == "yes").unwrap_or(false),
        version: scalars.get("version").cloned().unwrap_or_default(),
        version_baseband: scalars.get("version-baseband").cloned().unwrap_or_default(),
        version_preloader: scalars.get("version-preloader").cloned().unwrap_or_default(),
        todo_verify: vec![
            "What kaeru actually spoofs, and how, is TODO(verify): needs the patched lk.img and an LK UART log. No behavior is invented.".into(),
            "Model unlocked: no and secure: no exactly as reported. The semantics of that combination are TODO(verify).".into(),
            "seccfg lock-state control and orange-state warnings are TODO(verify): needs lk.img and a seccfg image.".into(),
        ],
    };

    let usb = Usb {
        ids_provenance: PROV_TODO_VERIFY.to_string(),
        ids_fidelity: FIDELITY_UNSUPPORTED.to_string(),
        todo_verify: vec![
            "USB IDs are not in the repo (main contains only LICENSE) and not in REF-DUMP-1. TODO(verify) with `lsusb -v` from a working device or a named public mtkclient source.".into(),
            "Until verified, Phase 2 uses the TCP transport and USB/IP stays UNSUPPORTED.".into(),
        ],
        ids: vec![],
        // Section 2 draft values, retained for traceability only. They are
        // disabled and are never treated as facts.
        draft_values: vec![
            UsbId { mode: "brom".into(), vid: "0x0E8D".into(), pid: "0x0003".into(), provenance: "DRAFT (section 2, unverified)".into(), enabled: false },
            UsbId { mode: "preloader".into(), vid: "0x0E8D".into(), pid: "0x2000".into(), provenance: "DRAFT (section 2, unverified)".into(), enabled: false },
            UsbId { mode: "fastboot".into(), vid: "0x18D1".into(), pid: "0xD00D".into(), provenance: "DRAFT (section 2, unverified)".into(), enabled: false },
        ],
    };

    let memory_map = MemoryMap {
        source: "TODO(verify): the attached repository on main contains only LICENSE; no DTS, DTB, defconfig, or kernel source exists".to_string(),
        provenance: PROV_TODO_VERIFY.to_string(),
        fidelity: FIDELITY_UNSUPPORTED.to_string(),
        interrupts: vec![],
        todo_verify: vec![
            "Supply a selene DTS/DTB and run `selene-dt-to-toml --dts <file> --profile selene.toml` to fill memory_map.regions and interrupts.".into(),
            "DRAM base/size, CPU topology, GIC wiring, MSDC/PMIC/UART/clocks reg properties: TODO(verify) from the repo DTS (or `dtc -I dtb -O dts`).".into(),
            "cmdline and boot image header version: TODO(verify) from boot.img and the kernel defconfig.".into(),
        ],
        regions: vec![],
    };

    let boot = BootExpectations {
        header_version: PROV_TODO_VERIFY.to_string(),
        recovery_location: "TODO(verify): REF-DUMP-1 has no recovery partition; check boot.img ramdisk".to_string(),
        vendor_boot_partition: false,
        init_boot_partition: false,
        boot_partition_size_bytes: *sizes.get("boot_a").unwrap_or(&0x4000000),
        vbmeta_partition_size_bytes: *sizes.get("vbmeta_a").unwrap_or(&0x800000),
        super_partition_size_bytes: *sizes.get("super").unwrap_or(&0x220000000),
        expected_cmdline_keys: vec![],
        todo_verify: vec![
            "Boot image header version, page size, and ramdisk/DTB layout: TODO(verify) with boot.img.".into(),
            "Expected androidboot.* cmdline keys: TODO(verify) with boot.img / BoardConfig; empty list means the doctor rule emits WARN, not FAIL.".into(),
            "AVB version, flags, and public keys: TODO(verify) with vbmeta.img.".into(),
            "LP metadata (logical partitions, groups, Virtual A/B): TODO(verify) with a real super.img.".into(),
        ],
    };

    let storage = Storage {
        emmc_boot1_size_bytes: 0x100000,
        emmc_boot2_size_bytes: 0x80000,
        mapping_provenance: PROV_DERIVED.to_string(),
        todo_verify: vec![
            "Mapping of preloader, preloader_a, preloader_b to BOOT1/BOOT2 backing files is DERIVED. TODO(verify) with a scatter file or EXT_CSD.".into(),
        ],
        preloader_map: vec![
            PreloaderMapping { partition: "preloader".into(), backing_file: "emmc-boot1.img".into(), offset_bytes: 0, provenance: PROV_DERIVED.into() },
            PreloaderMapping { partition: "preloader_a".into(), backing_file: "emmc-boot1.img".into(), offset_bytes: 0x80000, provenance: PROV_DERIVED.into() },
            PreloaderMapping { partition: "preloader_b".into(), backing_file: "emmc-boot2.img".into(), offset_bytes: 0, provenance: PROV_DERIVED.into() },
        ],
    };

    let derived = Derived {
        all_partition_sum_bytes: all_sum,
        user_area_size_bytes: user_sum,
        disk_size_bytes: user_sum,
        alignment_bytes: 0,
        order: "DERIVED: reverse of the REF-DUMP-1 partition-size listing, with preloader* excluded from the user area; offsets are cumulative size sums with no invented alignment gaps".to_string(),
        provenance: PROV_DERIVED.to_string(),
        todo_verify: vec![
            "Real start LBAs, GPT alignment gaps, and eMMC capacity: TODO(verify) with a scatter file or a real GPT dump.".into(),
            "Computed user area is 0x1d22700000 (125.13 GB / 116.54 GiB), consistent with a 128 GB class device but not proven.".into(),
        ],
    };

    let fidelity = FidelityTable {
        entries: vec![
            fidelity_entry("getvar table (content and order)", FIDELITY_EXACT, "REF-DUMP-1"),
            fidelity_entry("partition names, sizes, types, has-slot", FIDELITY_EXACT, "REF-DUMP-1"),
            fidelity_entry("slot state", FIDELITY_EXACT, "REF-DUMP-1; initial state is a profile option"),
            fidelity_entry("bootloader flags (kaeru, spoofing)", FIDELITY_EXACT, "Reported values only; behavior UNSUPPORTED, TODO(verify)"),
            fidelity_entry("partition offsets / on-disk order", FIDELITY_FAITHFUL, "DERIVED cumulative sums; TODO(verify) with scatter/GPT dump"),
            fidelity_entry("preloader BOOT1/BOOT2 backing files", FIDELITY_FAITHFUL, "DERIVED mapping; TODO(verify)"),
            fidelity_entry("pgpt/sgpt GPT wrapper regions", FIDELITY_FAITHFUL, "Sizes EXACT, interpretation DERIVED; TODO(verify)"),
            fidelity_entry("GPT structures (MBR, CRCs, GUIDs)", FIDELITY_FAITHFUL, "UEFI/Android spec; GUIDs are deterministic virtual defaults, TODO(verify) with a real GPT"),
            fidelity_entry("sparse images, raw images, COW overlay", FIDELITY_FAITHFUL, "Android sparse spec; overlay is a host-side implementation detail"),
            fidelity_entry("boot.img / vendor_boot / init_boot / dtbo parsing", FIDELITY_FAITHFUL, "AOSP bootimg.h layouts; exact header version TODO(verify)"),
            fidelity_entry("AVB vbmeta parsing and verification", FIDELITY_FAITHFUL, "AOSP libavb formats; keys/flags TODO(verify)"),
            fidelity_entry("LP (super) metadata", FIDELITY_FAITHFUL, "AOSP platform_system_core (aosp-mirror/platform_system_core), fs_mgr/liblp/include/liblp/metadata_format.h, ref main, commit a3b721a32242006b59cb12bd62c9133632af3a2d, blob 8d77097ed67b047603d4571e514730ca98b63cf8; TODO(verify) with lpunpack and a real super.img"),
            fidelity_entry("USB IDs", FIDELITY_UNSUPPORTED, "TODO(verify); TCP fastboot transport needs none"),
            fidelity_entry("memory map / interrupts / MSDC / PMIC", FIDELITY_UNSUPPORTED, "TODO(verify); DTS generator fails closed"),
            fidelity_entry("fastbootd-only variables", FIDELITY_STUB, "dormant until real super.img LP metadata is supplied; is-logical:* can then be derived from AOSP liblp; other fastbootd variables TODO(verify)"),
            fidelity_entry("BROM / preloader / peripheral models", FIDELITY_STUB, "Phase 2 scatter parser is input-driven STUB; real BROM/DA/USB and peripheral models remain UNSUPPORTED/TODO(verify)"),
        ],
    };

    let meta = Meta {
        profile_name: "selene".to_string(),
        generated_by: "selene-vm import-getvar (fixtures/selene-getvar-ref1.txt)".to_string(),
        source: source_label.to_string(),
        notes: "Greenfield project: the attached repo intentionally contains only MIT LICENSE. All device facts come from REF-DUMP-1; everything else is TODO(verify).".to_string(),
        license: "MIT (LICENSE:1-21)".to_string(),
        todo_verify: vec![
            "Stock firmware (scatter, preloader.bin, lk.img, boot.img, dtbo.img, vbmeta*.img, super.img) is needed for header/AVB/LP facts.".into(),
            "A selene DTS/DTB is needed for the memory map, interrupt numbers, cmdline, USB IDs, MSDC and PMIC nodes.".into(),
            "Exact boot mode names and preloader/LK behavior need preloader.bin and a patched lk.img.".into(),
        ],
    };

    Ok(Profile {
        format_version: PROFILE_FORMAT_VERSION,
        meta,
        device,
        bootloader,
        slots,
        getvar,
        usb,
        memory_map,
        boot,
        storage,
        derived,
        fidelity,
        vendor_generation: {
            let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../profiles/selene/generations.toml");
            let mut axis = GenerationAxis::default();
            axis.keys = GenerationSet::load(&manifest).map(|s| s.keys()).unwrap_or_default();
            axis.provenance = PROV_DERIVED.to_string();
            axis.fidelity = FIDELITY_FAITHFUL.to_string();
            axis.detection = "DERIVED (generation manifest); use --generation or boot.img detection to select a key".to_string();
            axis
        },
        partitions,
    })
}

/// Re-import updates the getvar and partition sections (and all REF-DUMP-1
/// derived state) but keeps hand-maintained sections that contain real data:
/// a supplied memory map, verified USB IDs, a verified boot header version,
/// and a custom preloader backing-file mapping.
pub fn merge_profile(existing: &mut Profile, fresh: Profile) {
    let usb = if !existing.usb.ids.is_empty() { Some(existing.usb.clone()) } else { None };
    let memory_map = if !existing.memory_map.regions.is_empty() {
        Some(existing.memory_map.clone())
    } else {
        None
    };
    let boot = if existing.boot.header_version != PROV_TODO_VERIFY {
        Some(existing.boot.clone())
    } else {
        None
    };
    let storage = if !existing.storage.preloader_map.is_empty() {
        Some(existing.storage.clone())
    } else {
        None
    };
    let vendor_generation = if !existing.vendor_generation.keys.is_empty() {
        Some(existing.vendor_generation.clone())
    } else {
        None
    };
    *existing = fresh;
    if let Some(v) = usb { existing.usb = v; }
    if let Some(v) = memory_map { existing.memory_map = v; }
    if let Some(v) = boot { existing.boot = v; }
    if let Some(v) = storage { existing.storage = v; }
    if let Some(v) = vendor_generation { existing.vendor_generation = v; }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> String {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/selene-getvar-ref1.txt");
        std::fs::read_to_string(p).unwrap()
    }

    #[test]
    fn generated_identifiers_are_not_real_device_values() {
        let s = generated_serialno("vm-one");
        assert_eq!(s.len(), 12);
        assert!(s.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        let t = generated_token("vm-one");
        assert_eq!(t.len(), 44);
        assert_ne!(generated_serialno("vm-one"), generated_serialno("vm-two"));
        assert_ne!(t, "VQECIAEEJnQcUwMGc2VsZW5lAhD31ebJaztnJDZUJjMijyOf");
    }

    #[test]
    fn import_is_deterministic_and_reports_provenance() {
        let a = profile_from_dump(&fixture(), "REF-DUMP-1", "seed").unwrap();
        let b = profile_from_dump(&fixture(), "REF-DUMP-1", "seed").unwrap();
        assert_eq!(a, b);
        assert!(a.partitions.iter().all(|p| p.provenance == PROV_REF_DUMP_1));
        assert!(a.partitions.iter().all(|p| p.offset_provenance == PROV_DERIVED));
        assert_eq!(a.device.serialno, generated_serialno("seed"));
    }

    #[test]
    fn import_keeps_exact_slot_state_and_bootloader_flags() {
        let p = profile_from_dump(&fixture(), "REF-DUMP-1", "seed").unwrap();
        assert_eq!(p.slots.current, "a");
        assert!(p.slots.a.successful);
        assert!(!p.slots.a.unbootable);
        assert_eq!(p.slots.a.retry_count, 1);
        assert!(!p.slots.b.successful);
        assert!(p.slots.b.unbootable);
        assert_eq!(p.slots.b.retry_count, 0);
        assert_eq!(p.bootloader.patched, "kaeru");
        assert!(p.bootloader.lock_state_spoofing);
        assert!(!p.bootloader.unlocked);
        assert!(!p.bootloader.secure);
        assert!(p.bootloader.fuse);
    }

    #[test]
    fn merge_preserves_supplied_dts_facts() {
        let mut old = profile_from_dump(&fixture(), "REF-DUMP-1", "seed").unwrap();
        old.memory_map.regions.push(MemoryRegion {
            name: "dram".into(),
            node: "/memory@40000000".into(),
            base: "0x40000000".into(),
            size: "0x100000000".into(),
            provenance: "REPO (selene.dts:10)".into(),
            fidelity: FIDELITY_FAITHFUL.into(),
            note: "supplied".into(),
        });
        let fresh = profile_from_dump(&fixture(), "REF-DUMP-1", "other").unwrap();
        merge_profile(&mut old, fresh);
        assert_eq!(old.memory_map.regions.len(), 1);
        assert_eq!(old.memory_map.regions[0].base, "0x40000000");
        assert_eq!(old.partitions.len(), 61);
    }

    #[test]
    fn reject_mismatched_size_and_type_tables() {
        let bad = "(bootloader) partition-size:boot_a: 4000000\n(bootloader) partition-type:boot_a: raw data\n(bootloader) partition-size:boot_b: 4000000\n";
        assert!(profile_from_dump(bad, "REF-DUMP-1", "seed").is_err());
    }
}
