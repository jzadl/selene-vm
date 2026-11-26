//! `selene-gpt`: create and validate a selene-shaped GPT on a virtual eMMC.
//!
//! Fidelity: FAITHFUL for the GPT structures (public UEFI spec + correct
//! CRCs). The `pgpt`/`sgpt` MediaTek wrapper regions are EXACT sizes from
//! REF-DUMP-1 but their interpretation is DERIVED/TODO(verify): the primary
//! GPT is written at the start of the `pgpt` region and the backup GPT at the
//! end of the `sgpt` region (i.e. at the end of the disk image).

pub mod guid;

pub use guid::{deterministic_guid, format_guid, parse_guid, LINUX_FILESYSTEM_GUID};

use anyhow::{bail, Context, Result};
use byteorder::{LittleEndian, ReadBytesExt, WriteBytesExt};
use crc32fast;
use selene_profile::Profile;
use std::fs::{File, OpenOptions};
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::Path;

pub const GPT_SECTOR_SIZE: u64 = 512;
pub const GPT_NUM_ENTRIES: u32 = 128;
pub const GPT_ENTRY_SIZE: u32 = 128;
pub const GPT_HEADER_SIZE: u32 = 92;
pub const GPT_SIGNATURE: &[u8; 8] = b"EFI PART";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GptGeometry {
    pub disk_size: u64,
    pub lba_size: u64,
    pub pgpt_region_size: u64,
    pub sgpt_region_size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartitionExtent {
    pub name: String,
    pub offset: u64,
    pub size: u64,
    pub fs_type: String,
}

impl PartitionExtent {
    pub fn first_lba(&self, lba: u64) -> u64 {
        self.offset / lba
    }
    pub fn last_lba(&self, lba: u64) -> u64 {
        (self.offset + self.size) / lba - 1
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GptHeader {
    pub revision: u32,
    pub header_size: u32,
    pub header_crc32: u32,
    pub current_lba: u64,
    pub backup_lba: u64,
    pub first_usable_lba: u64,
    pub last_usable_lba: u64,
    pub disk_guid: [u8; 16],
    pub partition_entries_lba: u64,
    pub num_entries: u32,
    pub entry_size: u32,
    pub entries_crc32: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GptEntry {
    pub type_guid: String,
    pub unique_guid: String,
    pub first_lba: u64,
    pub last_lba: u64,
    pub attributes: u64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GptDisk {
    pub header: GptHeader,
    pub entries: Vec<GptEntry>,
    pub backup_header: GptHeader,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GptSummary {
    pub disk_size: u64,
    pub lba_size: u64,
    pub primary_entries_lba: u64,
    pub backup_entries_lba: u64,
    pub backup_header_lba: u64,
    pub entries_written: usize,
    pub entries_crc32: u32,
    pub pgpt_region_size: u64,
    pub sgpt_region_size: u64,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Pass,
    Warn,
    Fail,
}

impl std::fmt::Display for Severity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Severity::Pass => "PASS",
            Severity::Warn => "WARN",
            Severity::Fail => "FAIL",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub severity: Severity,
    pub message: String,
}

impl Issue {
    pub fn pass(m: impl Into<String>) -> Self { Issue { severity: Severity::Pass, message: m.into() } }
    pub fn warn(m: impl Into<String>) -> Self { Issue { severity: Severity::Warn, message: m.into() } }
    pub fn fail(m: impl Into<String>) -> Self { Issue { severity: Severity::Fail, message: m.into() } }
}

/// Build GPT extents from a profile. `pgpt`, `sgpt`, and the three
/// `preloader*` partitions are deliberately excluded: they are wrapper or
/// eMMC boot areas, not normal GPT entries (DERIVED, TODO(verify)).
pub fn extents_from_profile(profile: &Profile) -> Vec<PartitionExtent> {
    let mut v: Vec<PartitionExtent> = profile
        .gpt_partitions()
        .into_iter()
        .filter_map(|p| {
            p.offset_bytes.map(|off| PartitionExtent {
                name: p.name.clone(),
                offset: off,
                size: p.size_bytes,
                fs_type: p.fs_type.clone(),
            })
        })
        .collect();
    v.sort_by_key(|e| e.offset);
    v
}

pub fn geometry_from_profile(profile: &Profile) -> GptGeometry {
    GptGeometry {
        disk_size: profile.derived.disk_size_bytes,
        lba_size: profile.device.logical_block_size,
        pgpt_region_size: profile.partition("pgpt").map(|p| p.size_bytes).unwrap_or(0x8000),
        sgpt_region_size: profile.partition("sgpt").map(|p| p.size_bytes).unwrap_or(0x3b08000),
    }
}

/// Create a sparse disk image of exactly `size` bytes.
pub fn create_disk_image(path: &Path, size: u64) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let f = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
    f.set_len(size)?;
    Ok(())
}

fn entries_sectors(lba: u64) -> u64 {
    (GPT_NUM_ENTRIES as u64 * GPT_ENTRY_SIZE as u64 + lba - 1) / lba
}

fn encode_name(name: &str) -> [u8; 72] {
    let mut out = [0u8; 72];
    for (i, unit) in name.encode_utf16().take(36).enumerate() {
        out[i * 2] = (unit & 0xff) as u8;
        out[i * 2 + 1] = (unit >> 8) as u8;
    }
    out
}

fn decode_name(raw: &[u8; 72]) -> String {
    let mut units = Vec::new();
    for i in 0..36 {
        let u = u16::from_le_bytes([raw[i * 2], raw[i * 2 + 1]]);
        if u == 0 {
            break;
        }
        units.push(u);
    }
    String::from_utf16_lossy(&units)
}

fn entry_bytes(e: &PartitionExtent, lba: u64) -> [u8; 128] {
    let mut b = [0u8; 128];
    let type_guid = parse_guid(LINUX_FILESYSTEM_GUID).expect("built-in GUID must parse");
    b[0..16].copy_from_slice(&guid::to_gpt_bytes(&type_guid));
    let unique = deterministic_guid(&format!("selene/{}", e.name));
    b[16..32].copy_from_slice(&guid::to_gpt_bytes(&unique));
    let mut c = Cursor::new(&mut b[32..]);
    c.write_u64::<LittleEndian>(e.first_lba(lba)).unwrap();
    c.write_u64::<LittleEndian>(e.last_lba(lba)).unwrap();
    c.write_u64::<LittleEndian>(0).unwrap();
    b[56..128].copy_from_slice(&encode_name(&e.name));
    b
}

fn header_bytes(h: &GptHeader, crc_field_zeroed: bool) -> Vec<u8> {
    let mut v = Vec::with_capacity(GPT_HEADER_SIZE as usize);
    v.extend_from_slice(GPT_SIGNATURE);
    v.write_u32::<LittleEndian>(h.revision).unwrap();
    v.write_u32::<LittleEndian>(h.header_size).unwrap();
    v.write_u32::<LittleEndian>(if crc_field_zeroed { 0 } else { h.header_crc32 }).unwrap();
    v.write_u32::<LittleEndian>(0).unwrap();
    v.write_u64::<LittleEndian>(h.current_lba).unwrap();
    v.write_u64::<LittleEndian>(h.backup_lba).unwrap();
    v.write_u64::<LittleEndian>(h.first_usable_lba).unwrap();
    v.write_u64::<LittleEndian>(h.last_usable_lba).unwrap();
    v.extend_from_slice(&guid::to_gpt_bytes(&h.disk_guid));
    v.write_u64::<LittleEndian>(h.partition_entries_lba).unwrap();
    v.write_u32::<LittleEndian>(h.num_entries).unwrap();
    v.write_u32::<LittleEndian>(h.entry_size).unwrap();
    v.write_u32::<LittleEndian>(h.entries_crc32).unwrap();
    v.resize(GPT_HEADER_SIZE as usize, 0);
    v
}

fn parse_header(bytes: &[u8]) -> Result<GptHeader> {
    if bytes.len() < GPT_HEADER_SIZE as usize || &bytes[0..8] != GPT_SIGNATURE {
        bail!("missing EFI PART signature");
    }
    let mut c = Cursor::new(bytes);
    c.set_position(8);
    Ok(GptHeader {
        revision: c.read_u32::<LittleEndian>()?,
        header_size: c.read_u32::<LittleEndian>()?,
        header_crc32: c.read_u32::<LittleEndian>()?,
        current_lba: {
            let _reserved = c.read_u32::<LittleEndian>()?;
            c.read_u64::<LittleEndian>()?
        },
        backup_lba: c.read_u64::<LittleEndian>()?,
        first_usable_lba: c.read_u64::<LittleEndian>()?,
        last_usable_lba: c.read_u64::<LittleEndian>()?,
        disk_guid: {
            let mut g = [0u8; 16];
            c.read_exact(&mut g)?;
            guid::from_gpt_bytes(&g)
        },
        partition_entries_lba: c.read_u64::<LittleEndian>()?,
        num_entries: c.read_u32::<LittleEndian>()?,
        entry_size: c.read_u32::<LittleEndian>()?,
        entries_crc32: c.read_u32::<LittleEndian>()?,
    })
}

fn parse_entries(bytes: &[u8]) -> Vec<GptEntry> {
    let mut out = Vec::new();
    for chunk in bytes.chunks(GPT_ENTRY_SIZE as usize) {
        if chunk.len() < GPT_ENTRY_SIZE as usize {
            break;
        }
        let mut type_raw = [0u8; 16];
        type_raw.copy_from_slice(&chunk[0..16]);
        if type_raw == [0u8; 16] {
            continue;
        }
        let mut unique_raw = [0u8; 16];
        unique_raw.copy_from_slice(&chunk[16..32]);
        let mut c = Cursor::new(&chunk[32..56]);
        let first_lba = c.read_u64::<LittleEndian>().unwrap();
        let last_lba = c.read_u64::<LittleEndian>().unwrap();
        let attributes = c.read_u64::<LittleEndian>().unwrap();
        let mut name_raw = [0u8; 72];
        name_raw.copy_from_slice(&chunk[56..128]);
        out.push(GptEntry {
            type_guid: format_guid(&guid::from_gpt_bytes(&type_raw)),
            unique_guid: format_guid(&guid::from_gpt_bytes(&unique_raw)),
            first_lba,
            last_lba,
            attributes,
            name: decode_name(&name_raw),
        });
    }
    out
}

fn protective_mbr(disk_lbas: u64) -> [u8; 512] {
    let mut m = [0u8; 512];
    // One partition entry at offset 446, type 0xEE, starting at LBA 1.
    m[446] = 0x00; // not bootable
    m[447] = 0x00;
    m[448] = 0x00;
    m[449] = 0x00;
    m[450] = 0xEE;
    m[451] = 0x00;
    m[452] = 0x00;
    m[453] = 0x00;
    let start: u32 = 1;
    m[454..458].copy_from_slice(&start.to_le_bytes());
    let size = disk_lbas.saturating_sub(1).min(u32::MAX as u64) as u32;
    m[458..462].copy_from_slice(&size.to_le_bytes());
    m[510] = 0x55;
    m[511] = 0xAA;
    m
}

/// Write protective MBR, primary GPT, and backup GPT. CRCs are computed over
/// the exact byte arrays that land on disk.
pub fn write_gpt(f: &mut File, geom: &GptGeometry, extents: &[PartitionExtent]) -> Result<GptSummary> {
    let lba = geom.lba_size;
    if lba == 0 || geom.disk_size < lba * 64 {
        bail!("disk too small or invalid LBA size for a GPT");
    }
    if extents.len() > GPT_NUM_ENTRIES as usize {
        bail!("{} partitions exceed the {} GPT entries available", extents.len(), GPT_NUM_ENTRIES);
    }
    let last_lba = geom.disk_size / lba - 1;
    let entry_sectors = entries_sectors(lba);
    let first_usable = 2 + entry_sectors;
    let last_usable = last_lba - 1 - entry_sectors;
    let backup_entries_lba = last_usable + 1;

    let mut entries = vec![0u8; GPT_NUM_ENTRIES as usize * GPT_ENTRY_SIZE as usize];
    for (i, e) in extents.iter().enumerate() {
        if e.size == 0 || e.size % lba != 0 || e.offset % lba != 0 {
            bail!("partition {} is not LBA aligned (offset 0x{:x}, size 0x{:x})", e.name, e.offset, e.size);
        }
        if e.last_lba(lba) > last_usable {
            bail!("partition {} extends past the last usable LBA {}", e.name, last_usable);
        }
        let b = entry_bytes(e, lba);
        entries[i * GPT_ENTRY_SIZE as usize..(i + 1) * GPT_ENTRY_SIZE as usize].copy_from_slice(&b);
    }
    let entries_crc = crc32fast::hash(&entries);
    let disk_guid = deterministic_guid("selene-vm/disk");

    let mut primary = GptHeader {
        revision: 0x0001_0000,
        header_size: GPT_HEADER_SIZE,
        header_crc32: 0,
        current_lba: 1,
        backup_lba: last_lba,
        first_usable_lba: first_usable,
        last_usable_lba: last_usable,
        disk_guid,
        partition_entries_lba: 2,
        num_entries: GPT_NUM_ENTRIES,
        entry_size: GPT_ENTRY_SIZE,
        entries_crc32: entries_crc,
    };
    primary.header_crc32 = crc32fast::hash(&header_bytes(&primary, true));

    let mut backup = primary.clone();
    backup.current_lba = last_lba;
    backup.backup_lba = 1;
    backup.partition_entries_lba = backup_entries_lba;
    backup.header_crc32 = crc32fast::hash(&header_bytes(&backup, true));

    f.seek(SeekFrom::Start(0))?;
    f.write_all(&protective_mbr(geom.disk_size / lba))?;
    f.seek(SeekFrom::Start(lba))?;
    f.write_all(&header_bytes(&primary, false))?;
    f.seek(SeekFrom::Start(2 * lba))?;
    f.write_all(&entries)?;
    f.seek(SeekFrom::Start(backup_entries_lba * lba))?;
    f.write_all(&entries)?;
    f.seek(SeekFrom::Start(last_lba * lba))?;
    f.write_all(&header_bytes(&backup, false))?;
    f.sync_all()?;

    // pgpt/sgpt consistency (DERIVED interpretation, TODO(verify)).
    let primary_end = (2 + entry_sectors) * lba;
    let backup_start = backup_entries_lba * lba;
    let mut notes = Vec::new();
    notes.push(format!(
        "Primary GPT occupies LBA 0..{} (0x{:x} bytes) inside the pgpt region (0x{:x})",
        2 + entry_sectors - 1,
        primary_end,
        geom.pgpt_region_size
    ));
    notes.push(format!(
        "Backup GPT occupies LBA {}..{} at the end of the sgpt region (0x{:x})",
        backup_entries_lba, last_lba, geom.sgpt_region_size
    ));
    notes.push("pgpt/sgpt wrapper interpretation is DERIVED; TODO(verify) with a real GPT dump or scatter file.".into());
    notes.push("All partition type GUIDs use the public Linux filesystem GUID; Android-specific GUIDs are TODO(verify).".into());

    Ok(GptSummary {
        disk_size: geom.disk_size,
        lba_size: lba,
        primary_entries_lba: 2,
        backup_entries_lba,
        backup_header_lba: last_lba,
        entries_written: extents.len(),
        entries_crc32: entries_crc,
        pgpt_region_size: geom.pgpt_region_size,
        sgpt_region_size: geom.sgpt_region_size,
        notes,
    })
}

pub fn read_gpt(f: &mut File) -> Result<GptDisk> {
    let lba = GPT_SECTOR_SIZE;
    let mut hdr = vec![0u8; lba as usize];
    f.seek(SeekFrom::Start(lba))?;
    f.read_exact(&mut hdr)?;
    let header = parse_header(&hdr)?;
    if header.header_crc32 != crc32fast::hash(&header_bytes(&header, true)) {
        bail!("primary GPT header CRC mismatch");
    }
    let entries_len = header.num_entries as u64 * header.entry_size as u64;
    let mut entries = vec![0u8; entries_len as usize];
    f.seek(SeekFrom::Start(header.partition_entries_lba * lba))?;
    f.read_exact(&mut entries)?;
    if header.entries_crc32 != crc32fast::hash(&entries) {
        bail!("partition entry array CRC mismatch");
    }
    let parsed = parse_entries(&entries);

    let mut bhdr = vec![0u8; lba as usize];
    f.seek(SeekFrom::Start(header.backup_lba * lba))?;
    f.read_exact(&mut bhdr)?;
    let backup_header = parse_header(&bhdr)?;
    if backup_header.header_crc32 != crc32fast::hash(&header_bytes(&backup_header, true)) {
        bail!("backup GPT header CRC mismatch");
    }
    Ok(GptDisk { header, entries: parsed, backup_header })
}

pub fn verify_gpt(f: &mut File) -> Vec<Issue> {
    let mut out = Vec::new();
    let disk = match read_gpt(f) {
        Ok(d) => d,
        Err(e) => {
            out.push(Issue::fail(format!("GPT CRC/signature check failed: {}", e)));
            return out;
        }
    };
    out.push(Issue::pass("primary and backup GPT headers and entry CRCs are valid"));
    let mut mbr = [0u8; 512];
    if f.seek(SeekFrom::Start(0)).is_ok() && f.read_exact(&mut mbr).is_ok() {
        if mbr[450] == 0xEE && mbr[510] == 0x55 && mbr[511] == 0xAA {
            out.push(Issue::pass("protective MBR has type 0xEE and signature 0x55AA"));
        } else {
            out.push(Issue::fail("protective MBR is missing or malformed"));
        }
    }
    let mut overlaps = 0;
    for w in disk.entries.windows(2) {
        if w[0].last_lba >= w[1].first_lba {
            overlaps += 1;
        }
    }
    if overlaps == 0 {
        out.push(Issue::pass(format!("{} GPT entries do not overlap", disk.entries.len())));
    } else {
        out.push(Issue::fail(format!("{} overlapping GPT entry pairs", overlaps)));
    }
    if disk.header.first_usable_lba <= disk.header.last_usable_lba {
        out.push(Issue::pass("usable LBA range is sane"));
    } else {
        out.push(Issue::fail("usable LBA range is inverted"));
    }
    out.push(Issue::warn(
        "pgpt/sgpt MediaTek wrapper semantics and Android-specific type GUIDs are TODO(verify)",
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small_geometry() -> GptGeometry {
        GptGeometry {
            disk_size: 64 * 1024 * 1024,
            lba_size: 512,
            pgpt_region_size: 0x8000,
            sgpt_region_size: 0x3b08000,
        }
    }

    fn small_extents() -> Vec<PartitionExtent> {
        vec![
            PartitionExtent { name: "misc".into(), offset: 0x100000, size: 0x80000, fs_type: "raw data".into() },
            PartitionExtent { name: "boot_a".into(), offset: 0x200000, size: 0x400000, fs_type: "raw data".into() },
            PartitionExtent { name: "boot_b".into(), offset: 0x600000, size: 0x400000, fs_type: "raw data".into() },
            PartitionExtent { name: "userdata".into(), offset: 0x1000000, size: 0x1000000, fs_type: "f2fs".into() },
        ]
    }

    #[test]
    fn write_read_verify_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("disk.img");
        create_disk_image(&p, small_geometry().disk_size).unwrap();
        let mut f = OpenOptions::new().read(true).write(true).open(&p).unwrap();
        let summary = write_gpt(&mut f, &small_geometry(), &small_extents()).unwrap();
        assert_eq!(summary.entries_written, 4);
        let disk = read_gpt(&mut f).unwrap();
        assert_eq!(disk.entries.len(), 4);
        assert_eq!(disk.entries[1].name, "boot_a");
        assert_eq!(disk.entries[1].first_lba, 0x200000 / 512);
        assert!(verify_gpt(&mut f).iter().all(|i| i.severity != Severity::Fail));
    }

    #[test]
    fn corrupted_entry_crc_is_detected() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("disk.img");
        create_disk_image(&p, small_geometry().disk_size).unwrap();
        let mut f = OpenOptions::new().read(true).write(true).open(&p).unwrap();
        write_gpt(&mut f, &small_geometry(), &small_extents()).unwrap();
        f.seek(SeekFrom::Start(2 * 512 + 56)).unwrap();
        f.write_all(b"X").unwrap();
        let issues = verify_gpt(&mut f);
        assert!(issues.iter().any(|i| i.severity == Severity::Fail));
    }

    #[test]
    fn profile_extents_exclude_wrappers_and_boot_partitions() {
        let p = selene_profile::import::profile_from_dump(
            &std::fs::read_to_string(
                std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/selene-getvar-ref1.txt"),
            )
            .unwrap(),
            "REF-DUMP-1",
            "test",
        )
        .unwrap();
        let exts = extents_from_profile(&p);
        assert_eq!(exts.len(), 56, "61 - 3 preloader - pgpt - sgpt");
        assert!(exts.iter().all(|e| !e.name.starts_with("preloader")));
        assert!(exts.iter().all(|e| e.name != "pgpt" && e.name != "sgpt"));
        // pgpt is excluded, so the first real entry is misc.
        assert_eq!(exts.first().unwrap().name, "misc");
        assert!(exts.iter().all(|e| e.offset % 512 == 0 && e.size % 512 == 0));
    }
}
