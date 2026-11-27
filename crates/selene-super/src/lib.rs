//! `selene-super`: Android dynamic partition (LP) metadata.
//!
//! Public source, named at the point of use: **AOSP
//! `platform_system_core`** (GitHub mirror `aosp-mirror/platform_system_core`),
//! file `fs_mgr/liblp/include/liblp/metadata_format.h`, ref `main`, commit
//! `a3b721a32242006b59cb12bd62c9133632af3a2d`, blob
//! `8d77097ed67b047603d4571e514730ca98b63cf8`. It defines the geometry magic
//! `0x616c4467`, 4096-byte geometry block, header magic `0x414C5030`,
//! 256-byte header, major version 10, 512-byte sectors, table descriptors,
//! partition/extent/group/block-device entries, and little-endian
//! serialization. Fidelity is FAITHFUL for those named fields; exact
//! checksum/Virtual A/B behavior still needs `lpmake`/`lpunpack` and a real
//! selene `super.img` before it can be called EXACT (`TODO(verify)`).
//!
//! REF-DUMP-1 gives `super = 0x220000000` (EXACT). Logical partition names,
//! sizes, and `is-logical:*` values are derived ONLY from real LP metadata and
//! are never guessed.

use anyhow::{bail, Context, Result};
use byteorder::{LittleEndian, ReadBytesExt, WriteBytesExt};
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const AOSP_LIBLP_SOURCE: &str = "AOSP platform_system_core (aosp-mirror/platform_system_core), fs_mgr/liblp/include/liblp/metadata_format.h, ref main, commit a3b721a32242006b59cb12bd62c9133632af3a2d, blob 8d77097ed67b047603d4571e514730ca98b63cf8";
pub const LP_METADATA_GEOMETRY_MAGIC: u32 = 0x616c_4467;
pub const LP_METADATA_HEADER_MAGIC: u32 = 0x414c_5030;
pub const LP_METADATA_GEOMETRY_SIZE: u64 = 4096;
pub const LP_METADATA_HEADER_SIZE: u32 = 256;
pub const LP_METADATA_MAX_SIZE: u32 = 65536; // SPEC default; TODO(verify) with a real super.img
pub const LP_METADATA_SLOT_COUNT: u32 = 2;
pub const LP_SECTOR_SIZE: u64 = 512;
pub const LP_ALIGNMENT: u64 = 1024 * 1024; // SPEC default; TODO(verify)
pub const LP_MAJOR_VERSION: u16 = 10;
pub const LP_MINOR_VERSION: u16 = 0;
pub const SUPER_PARTITION_SIZE: u64 = 0x2_2000_0000; // EXACT, REF-DUMP-1

pub const LP_TARGET_TYPE_LINEAR: u32 = 0;
pub const LP_TARGET_TYPE_ZERO: u32 = 1;
pub const LP_PARTITION_ATTR_SLOT_SUFFIXED: u32 = 1 << 1;
pub const LP_PARTITION_ATTR_UPDATED: u32 = 1 << 2;
pub const LP_PARTITION_ATTR_DISABLED: u32 = 1 << 3;
pub const LP_GROUP_FLAG_SLOT_SUFFIXED: u32 = 1 << 0;

const PARTITION_ENTRY_SIZE: u32 = 52;
const EXTENT_ENTRY_SIZE: u32 = 24;
const GROUP_ENTRY_SIZE: u32 = 48;
const BLOCK_DEVICE_ENTRY_SIZE: u32 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity { Pass, Warn, Fail }

impl std::fmt::Display for Severity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self { Severity::Pass => "PASS", Severity::Warn => "WARN", Severity::Fail => "FAIL" })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue { pub severity: Severity, pub message: String }

impl Issue {
    fn pass(m: impl Into<String>) -> Self { Issue { severity: Severity::Pass, message: m.into() } }
    fn warn(m: impl Into<String>) -> Self { Issue { severity: Severity::Warn, message: m.into() } }
    fn fail(m: impl Into<String>) -> Self { Issue { severity: Severity::Fail, message: m.into() } }
}

fn le32(d: &[u8], o: usize) -> Result<u32> {
    let mut c = Cursor::new(d.get(o..o + 4).context("truncated LP metadata (u32)")?);
    c.read_u32::<LittleEndian>().context("reading LE u32")
}
fn le64(d: &[u8], o: usize) -> Result<u64> {
    let mut c = Cursor::new(d.get(o..o + 8).context("truncated LP metadata (u64)")?);
    c.read_u64::<LittleEndian>().context("reading LE u64")
}
fn le16(d: &[u8], o: usize) -> Result<u16> {
    let mut c = Cursor::new(d.get(o..o + 2).context("truncated LP metadata (u16)")?);
    c.read_u16::<LittleEndian>().context("reading LE u16")
}
fn cstr(b: &[u8]) -> String {
    let end = b.iter().position(|x| *x == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).to_string()
}
fn put_str(dst: &mut [u8], s: &str) {
    let n = s.len().min(dst.len());
    dst[..n].copy_from_slice(&s.as_bytes()[..n]);
}
fn align_up(v: u64, a: u64) -> u64 { if a == 0 { v } else { ((v + a - 1) / a) * a } }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LpGeometry {
    pub struct_size: u32,
    pub metadata_max_size: u32,
    pub metadata_slot_count: u32,
    pub logical_block_size: u32,
    pub checksum: [u8; 32],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableDescriptor { pub offset: u32, pub num_entries: u32, pub entry_size: u32 }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LpMetadataHeader {
    pub major_version: u16,
    pub minor_version: u16,
    pub header_size: u32,
    pub tables_size: u32,
    pub flags: u32,
    pub partitions: TableDescriptor,
    pub extents: TableDescriptor,
    pub groups: TableDescriptor,
    pub block_devices: TableDescriptor,
    pub header_checksum: [u8; 32],
    pub tables_checksum: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LpPartition {
    pub name: String,
    pub attributes: u32,
    pub first_extent_index: u32,
    pub num_extents: u32,
    pub groups: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LpExtent {
    pub num_sectors: u64,
    pub target_type: u32,
    pub target_data: u64,
    pub target_source: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LpGroup { pub name: String, pub flags: u32, pub maximum_size: u64 }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LpBlockDevice {
    pub first_logical_sector: u64,
    pub alignment: u32,
    pub alignment_offset: u32,
    pub size: u64,
    pub partition_name: String,
    pub flags: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuperMetadata {
    pub geometry: LpGeometry,
    pub header: LpMetadataHeader,
    pub partitions: Vec<LpPartition>,
    pub extents: Vec<LpExtent>,
    pub groups: Vec<LpGroup>,
    pub block_devices: Vec<LpBlockDevice>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogicalPartition {
    pub name: String,
    pub size: u64,
    /// (absolute byte offset inside super.img, byte length)
    pub extents: Vec<(u64, u64)>,
    pub attributes: u32,
}

fn parse_geometry(d: &[u8]) -> Result<LpGeometry> {
    if d.len() < 52 { bail!("truncated LP geometry"); }
    if le32(d, 0)? != LP_METADATA_GEOMETRY_MAGIC { bail!("bad LP geometry magic"); }
    let mut checksum = [0u8; 32];
    checksum.copy_from_slice(&d[8..40]);
    Ok(LpGeometry {
        struct_size: le32(d, 4)?,
        metadata_max_size: le32(d, 40)?,
        metadata_slot_count: le32(d, 44)?,
        logical_block_size: le32(d, 48)?,
        checksum,
    })
}

fn parse_table_descriptor(d: &[u8], o: usize) -> Result<TableDescriptor> {
    Ok(TableDescriptor { offset: le32(d, o)?, num_entries: le32(d, o + 4)?, entry_size: le32(d, o + 8)? })
}

fn parse_header(d: &[u8]) -> Result<LpMetadataHeader> {
    if d.len() < LP_METADATA_HEADER_SIZE as usize { bail!("truncated LP metadata header"); }
    if le32(d, 0)? != LP_METADATA_HEADER_MAGIC { bail!("bad LP metadata header magic"); }
    let mut hc = [0u8; 32];
    hc.copy_from_slice(&d[12..44]);
    let mut tc = [0u8; 32];
    tc.copy_from_slice(&d[48..80]);
    Ok(LpMetadataHeader {
        major_version: le16(d, 4)?,
        minor_version: le16(d, 6)?,
        header_size: le32(d, 8)?,
        tables_size: le32(d, 44)?,
        flags: le32(d, 128)?,
        partitions: parse_table_descriptor(d, 80)?,
        extents: parse_table_descriptor(d, 92)?,
        groups: parse_table_descriptor(d, 104)?,
        block_devices: parse_table_descriptor(d, 116)?,
        header_checksum: hc,
        tables_checksum: tc,
    })
}

fn table_bytes<'a>(metadata: &'a [u8], t: &TableDescriptor) -> Result<&'a [u8]> {
    let start = t.offset as usize;
    let end = start.saturating_add((t.num_entries * t.entry_size) as usize);
    if end > metadata.len() { bail!("LP table at {}..{} is outside metadata ({} bytes)", start, end, metadata.len()); }
    Ok(&metadata[start..end])
}

fn parse_partitions(d: &[u8], t: &TableDescriptor) -> Result<Vec<LpPartition>> {
    let mut out = Vec::new();
    for e in d.chunks(t.entry_size.max(PARTITION_ENTRY_SIZE) as usize) {
        if e.len() < PARTITION_ENTRY_SIZE as usize { break; }
        out.push(LpPartition {
            name: cstr(&e[0..36]),
            attributes: le32(e, 36)?,
            first_extent_index: le32(e, 40)?,
            num_extents: le32(e, 44)?,
            groups: le32(e, 48)?,
        });
    }
    Ok(out)
}

fn parse_extents(d: &[u8], t: &TableDescriptor) -> Result<Vec<LpExtent>> {
    let mut out = Vec::new();
    for e in d.chunks(t.entry_size.max(EXTENT_ENTRY_SIZE) as usize) {
        if e.len() < EXTENT_ENTRY_SIZE as usize { break; }
        out.push(LpExtent {
            num_sectors: le64(e, 0)?,
            target_type: le32(e, 8)?,
            target_data: le64(e, 12)?,
            target_source: le32(e, 20)?,
        });
    }
    Ok(out)
}

fn parse_groups(d: &[u8], t: &TableDescriptor) -> Result<Vec<LpGroup>> {
    let mut out = Vec::new();
    for e in d.chunks(t.entry_size.max(GROUP_ENTRY_SIZE) as usize) {
        if e.len() < GROUP_ENTRY_SIZE as usize { break; }
        out.push(LpGroup { name: cstr(&e[0..36]), flags: le32(e, 36)?, maximum_size: le64(e, 40)? });
    }
    Ok(out)
}

fn parse_block_devices(d: &[u8], t: &TableDescriptor) -> Result<Vec<LpBlockDevice>> {
    let mut out = Vec::new();
    for e in d.chunks(t.entry_size.max(BLOCK_DEVICE_ENTRY_SIZE) as usize) {
        if e.len() < BLOCK_DEVICE_ENTRY_SIZE as usize { break; }
        out.push(LpBlockDevice {
            first_logical_sector: le64(e, 0)?,
            alignment: le32(e, 8)?,
            alignment_offset: le32(e, 12)?,
            size: le64(e, 16)?,
            partition_name: cstr(&e[24..60]),
            flags: le32(e, 60)?,
        });
    }
    Ok(out)
}

impl SuperMetadata {
    /// Read metadata from the primary slot only. Fails closed on bad magic.
    pub fn read_from<R: Read + Seek>(r: &mut R) -> Result<Self> {
        let mut geom = vec![0u8; LP_METADATA_GEOMETRY_SIZE as usize];
        r.seek(SeekFrom::Start(0))?;
        r.read_exact(&mut geom)?;
        let geometry = parse_geometry(&geom)?;
        if geometry.metadata_max_size == 0 || geometry.logical_block_size == 0 {
            bail!("LP geometry has zero metadata_max_size or logical_block_size");
        }
        let mut meta = vec![0u8; geometry.metadata_max_size as usize];
        r.seek(SeekFrom::Start(LP_METADATA_GEOMETRY_SIZE))?;
        r.read_exact(&mut meta)?;
        let header = parse_header(&meta)?;
        let mut warnings = Vec::new();
        if header.major_version != LP_MAJOR_VERSION {
            warnings.push(format!("LP major version {} != {} (TODO(verify) against metadata_format.h)", header.major_version, LP_MAJOR_VERSION));
        }
        if header.header_size < LP_METADATA_HEADER_SIZE {
            warnings.push("LP header_size is smaller than the AOSP v1.0 header".into());
        }
        let partitions = parse_partitions(table_bytes(&meta, &header.partitions)?, &header.partitions)?;
        let extents = parse_extents(table_bytes(&meta, &header.extents)?, &header.extents)?;
        let groups = parse_groups(table_bytes(&meta, &header.groups)?, &header.groups)?;
        let block_devices = parse_block_devices(table_bytes(&meta, &header.block_devices)?, &header.block_devices)?;
        warnings.push("LP checksum semantics and exact struct sizes are TODO(verify) with lpunpack/lpmake and a real super.img".into());
        Ok(SuperMetadata { geometry, header, partitions, extents, groups, block_devices, warnings })
    }

    pub fn open(path: &Path) -> Result<Self> {
        let mut f = File::open(path).with_context(|| format!("opening {}", path.display()))?;
        Self::read_from(&mut f)
    }

    pub fn logical_partitions(&self) -> Vec<LogicalPartition> {
        let mut out = Vec::new();
        for p in &self.partitions {
            let mut es = Vec::new();
            let mut size = 0u64;
            for i in p.first_extent_index..(p.first_extent_index + p.num_extents) {
                if let Some(e) = self.extents.get(i as usize) {
                    let bytes = e.num_sectors * LP_SECTOR_SIZE;
                    size += bytes;
                    if e.target_type == LP_TARGET_TYPE_LINEAR {
                        es.push((e.target_data * LP_SECTOR_SIZE, bytes));
                    }
                }
            }
            out.push(LogicalPartition { name: p.name.clone(), size, extents: es, attributes: p.attributes });
        }
        out
    }

    pub fn find(&self, name: &str) -> Option<LogicalPartition> {
        self.logical_partitions().into_iter().find(|p| p.name == name)
    }

    /// Data-driven fastbootd variables. Derived ONLY from real LP metadata;
    /// never guessed (section -0.5C).
    pub fn getvar_is_logical_lines(&self) -> Vec<(String, String)> {
        self.logical_partitions()
            .iter()
            .flat_map(|p| vec![
                (format!("is-logical:{}", p.name), "yes".to_string()),
                (format!("partition-size:{}", p.name), format!("{:x}", p.size)),
            ])
            .collect()
    }

    pub fn virtual_ab_report(&self) -> Vec<String> {
        let mut out = Vec::new();
        let slot_groups = self.groups.iter().filter(|g| g.name.ends_with("_a") || g.name.ends_with("_b")).count();
        let slot_partitions = self.partitions.iter().filter(|p| p.attributes & LP_PARTITION_ATTR_SLOT_SUFFIXED != 0).count();
        out.push(format!("groups with slot-suffixed names: {}", slot_groups));
        out.push(format!("partitions with SLOT_SUFFIXED attribute: {}", slot_partitions));
        out.push(format!("metadata slot count: {}", self.geometry.metadata_slot_count));
        out.push("REF-DUMP-1 has a single non-slotted super plus metadata, which suggests Virtual A/B (DERIVED). Confirm with LP metadata of a real super.img.".into());
        out
    }
}

fn encode_partition(p: &LpPartition) -> Vec<u8> {
    let mut v = vec![0u8; PARTITION_ENTRY_SIZE as usize];
    put_str(&mut v[0..36], &p.name);
    let mut c = Cursor::new(&mut v[36..]);
    c.write_u32::<LittleEndian>(p.attributes).unwrap();
    c.write_u32::<LittleEndian>(p.first_extent_index).unwrap();
    c.write_u32::<LittleEndian>(p.num_extents).unwrap();
    c.write_u32::<LittleEndian>(p.groups).unwrap();
    v
}
fn encode_extent(e: &LpExtent) -> Vec<u8> {
    let mut v = vec![0u8; EXTENT_ENTRY_SIZE as usize];
    let mut c = Cursor::new(&mut v[..]);
    c.write_u64::<LittleEndian>(e.num_sectors).unwrap();
    c.write_u32::<LittleEndian>(e.target_type).unwrap();
    c.write_u64::<LittleEndian>(e.target_data).unwrap();
    c.write_u32::<LittleEndian>(e.target_source).unwrap();
    v
}
fn encode_group(g: &LpGroup) -> Vec<u8> {
    let mut v = vec![0u8; GROUP_ENTRY_SIZE as usize];
    put_str(&mut v[0..36], &g.name);
    let mut c = Cursor::new(&mut v[36..]);
    c.write_u32::<LittleEndian>(g.flags).unwrap();
    c.write_u64::<LittleEndian>(g.maximum_size).unwrap();
    v
}
fn encode_block_device(b: &LpBlockDevice) -> Vec<u8> {
    let mut v = vec![0u8; BLOCK_DEVICE_ENTRY_SIZE as usize];
    let mut c = Cursor::new(&mut v[..24]);
    c.write_u64::<LittleEndian>(b.first_logical_sector).unwrap();
    c.write_u32::<LittleEndian>(b.alignment).unwrap();
    c.write_u32::<LittleEndian>(b.alignment_offset).unwrap();
    c.write_u64::<LittleEndian>(b.size).unwrap();
    put_str(&mut v[24..60], &b.partition_name);
    let mut c = Cursor::new(&mut v[60..]);
    c.write_u32::<LittleEndian>(b.flags).unwrap();
    v
}

fn build_geometry(metadata_max_size: u32) -> Vec<u8> {
    let mut v = vec![0u8; LP_METADATA_GEOMETRY_SIZE as usize];
    let mut c = Cursor::new(&mut v[..52]);
    c.write_u32::<LittleEndian>(LP_METADATA_GEOMETRY_MAGIC).unwrap();
    c.write_u32::<LittleEndian>(52).unwrap();
    // checksum bytes [8..40] are filled after the other fields are written.
    c.set_position(40);
    c.write_u32::<LittleEndian>(metadata_max_size).unwrap();
    c.write_u32::<LittleEndian>(LP_METADATA_SLOT_COUNT).unwrap();
    c.write_u32::<LittleEndian>(4096).unwrap();
    let digest = Sha256::digest(&v[40..52]);
    v[8..40].copy_from_slice(&digest);
    v
}

fn build_metadata(
    partitions: &[LpPartition],
    extents: &[LpExtent],
    groups: &[LpGroup],
    block_devices: &[LpBlockDevice],
    metadata_max_size: u32,
) -> Result<Vec<u8>> {
    let tables: Vec<Vec<u8>> = vec![
        partitions.iter().map(encode_partition).collect::<Vec<_>>().concat(),
        extents.iter().map(encode_extent).collect::<Vec<_>>().concat(),
        groups.iter().map(encode_group).collect::<Vec<_>>().concat(),
        block_devices.iter().map(encode_block_device).collect::<Vec<_>>().concat(),
    ];
    let header_size = LP_METADATA_HEADER_SIZE as usize;
    let mut offsets = [0u32; 4];
    let mut cursor = header_size;
    for (i, t) in tables.iter().enumerate() {
        offsets[i] = cursor as u32;
        cursor += t.len();
        cursor = (cursor + 7) & !7;
    }
    let tables_size = (cursor - header_size) as u32;
    let mut block = vec![0u8; header_size + tables_size as usize];
    {
        let mut c = Cursor::new(&mut block[..]);
        c.write_u32::<LittleEndian>(LP_METADATA_HEADER_MAGIC).unwrap();
        c.write_u16::<LittleEndian>(LP_MAJOR_VERSION).unwrap();
        c.write_u16::<LittleEndian>(LP_MINOR_VERSION).unwrap();
        c.write_u32::<LittleEndian>(LP_METADATA_HEADER_SIZE).unwrap();
        // header_checksum @12..44
        c.set_position(44);
        c.write_u32::<LittleEndian>(tables_size).unwrap();
        // tables_checksum @48..80
        c.set_position(80);
        for (i, _t) in tables.iter().enumerate() {
            c.write_u32::<LittleEndian>(offsets[i]).unwrap();
            c.write_u32::<LittleEndian>(match i {
                0 => partitions.len() as u32,
                1 => extents.len() as u32,
                2 => groups.len() as u32,
                _ => block_devices.len() as u32,
            }).unwrap();
            c.write_u32::<LittleEndian>(match i {
                0 => PARTITION_ENTRY_SIZE,
                1 => EXTENT_ENTRY_SIZE,
                2 => GROUP_ENTRY_SIZE,
                _ => BLOCK_DEVICE_ENTRY_SIZE,
            }).unwrap();
        }
    }
    for (i, t) in tables.iter().enumerate() {
        let o = offsets[i] as usize;
        block[o..o + t.len()].copy_from_slice(t);
    }
    // Checksums: header bytes excluding the checksum fields, and the tables.
    let mut hc_input = Vec::new();
    hc_input.extend_from_slice(&block[0..12]);
    hc_input.extend_from_slice(&block[44..header_size]);
    let hc = Sha256::digest(&hc_input);
    block[12..44].copy_from_slice(&hc);
    let tc = Sha256::digest(&block[header_size..]);
    block[48..80].copy_from_slice(&tc);
    if block.len() > metadata_max_size as usize {
        bail!("LP metadata block {} exceeds metadata_max_size {}", block.len(), metadata_max_size);
    }
    block.resize(metadata_max_size as usize, 0);
    Ok(block)
}

/// Pack logical images into a new sparse `super.img`. The super partition size
/// comes from the profile (EXACT: 0x220000000), so `pack` never guesses it.
pub fn pack_super(
    out_path: &Path,
    images: &[(String, PathBuf)],
    super_size: u64,
    group_size: u64,
) -> Result<SuperMetadata> {
    let metadata_max_size = LP_METADATA_MAX_SIZE;
    let data_start = align_up(
        LP_METADATA_GEOMETRY_SIZE + 2 * metadata_max_size as u64,
        LP_ALIGNMENT,
    );
    let backup_reserve = 2 * metadata_max_size as u64;
    let usable_end = super_size.saturating_sub(backup_reserve);
    if data_start >= usable_end {
        bail!("super partition 0x{:x} is too small for LP metadata", super_size);
    }
    let usable = usable_end - data_start;
    let total: u64 = images.iter().map(|(_, p)| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)).sum();
    if total > usable {
        bail!("logical images total 0x{:x} exceed usable super data area 0x{:x}", total, usable);
    }
    let effective_group = if group_size == 0 { usable } else { group_size };
    if total > effective_group {
        bail!("logical images total 0x{:x} exceed group maximum_size 0x{:x}", total, effective_group);
    }
    if images.iter().map(|(n, _)| n).collect::<std::collections::BTreeSet<_>>().len() != images.len() {
        bail!("duplicate logical partition name in pack input");
    }

    let mut partitions = Vec::new();
    let mut extents = Vec::new();
    let mut spans: Vec<(String, PathBuf, u64, u64)> = Vec::new();
    let mut cursor = data_start;
    for (i, (name, path)) in images.iter().enumerate() {
        let len = std::fs::metadata(path)?.len();
        let aligned = align_up(cursor, LP_ALIGNMENT);
        cursor = aligned;
        let sectors = (len + LP_SECTOR_SIZE - 1) / LP_SECTOR_SIZE;
        partitions.push(LpPartition {
            name: name.clone(),
            attributes: 0,
            first_extent_index: extents.len() as u32,
            num_extents: 1,
            groups: 1, // bitmask: group index 0
        });
        extents.push(LpExtent {
            num_sectors: sectors,
            target_type: LP_TARGET_TYPE_LINEAR,
            target_data: cursor / LP_SECTOR_SIZE,
            target_source: 0,
        });
        spans.push((name.clone(), path.clone(), cursor, len));
        cursor = align_up(cursor + sectors * LP_SECTOR_SIZE, LP_ALIGNMENT);
        let _ = i;
    }
    let groups = vec![LpGroup { name: "selene_dynamic_partitions".into(), flags: 0, maximum_size: effective_group }];
    let block_devices = vec![LpBlockDevice {
        first_logical_sector: data_start / LP_SECTOR_SIZE,
        alignment: LP_ALIGNMENT as u32,
        alignment_offset: 0,
        size: usable,
        partition_name: "super".into(),
        flags: 0,
    }];

    let geometry = build_geometry(metadata_max_size);
    let metadata = build_metadata(&partitions, &extents, &groups, &block_devices, metadata_max_size)?;

    if let Some(parent) = out_path.parent() { std::fs::create_dir_all(parent)?; }
    let mut f = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(out_path)?;
    f.set_len(super_size)?;
    f.seek(SeekFrom::Start(0))?;
    f.write_all(&geometry)?;
    for slot in 0..LP_METADATA_SLOT_COUNT {
        f.seek(SeekFrom::Start(LP_METADATA_GEOMETRY_SIZE + slot as u64 * metadata_max_size as u64))?;
        f.write_all(&metadata)?;
    }
    // Backup copies at the end of the super partition (DERIVED layout;
    // TODO(verify) with a real super.img).
    let backup_start = super_size - backup_reserve;
    for slot in 0..LP_METADATA_SLOT_COUNT {
        f.seek(SeekFrom::Start(backup_start + slot as u64 * metadata_max_size as u64))?;
        f.write_all(&metadata)?;
    }
    for (name, path, offset, len) in &spans {
        let mut src = File::open(path).with_context(|| format!("opening {} for {}", path.display(), name))?;
        f.seek(SeekFrom::Start(*offset))?;
        let mut remaining = *len;
        let mut buf = vec![0u8; 1024 * 1024];
        while remaining > 0 {
            let n = (buf.len() as u64).min(remaining) as usize;
            src.read_exact(&mut buf[..n])?;
            f.write_all(&buf[..n])?;
            remaining -= n as u64;
        }
    }
    f.sync_all()?;
    let mut meta = SuperMetadata::read_from(&mut f)?;
    // make sure warnings from the builder are visible
    meta.warnings.push("Packed by selene-super with SPEC-default metadata_max_size/alignment; TODO(verify) with lpmake and a real super.img".into());
    Ok(meta)
}

/// Stream one logical partition out of a super.img.
pub fn extract_partition<R: Read + Seek, W: Write>(
    r: &mut R,
    meta: &SuperMetadata,
    name: &str,
    w: &mut W,
) -> Result<u64> {
    let lp = meta.find(name).ok_or_else(|| anyhow::anyhow!("logical partition {:?} not found", name))?;
    let mut written = 0u64;
    let mut buf = vec![0u8; 1024 * 1024];
    for (offset, len) in &lp.extents {
        r.seek(SeekFrom::Start(*offset))?;
        let mut remaining = *len;
        while remaining > 0 {
            let n = (buf.len() as u64).min(remaining) as usize;
            r.read_exact(&mut buf[..n])?;
            w.write_all(&buf[..n])?;
            remaining -= n as u64;
            written += n as u64;
        }
    }
    Ok(written)
}

pub fn validate_super(meta: &SuperMetadata, super_size: u64) -> Vec<Issue> {
    let mut out = Vec::new();
    if super_size > SUPER_PARTITION_SIZE {
        out.push(Issue::fail(format!("super.img 0x{:x} exceeds the 0x{:x} super partition (REF-DUMP-1)", super_size, SUPER_PARTITION_SIZE)));
    } else {
        out.push(Issue::pass(format!("super.img fits in the 0x{:x} super partition", SUPER_PARTITION_SIZE)));
    }
    if meta.partitions.is_empty() {
        out.push(Issue::warn("LP metadata contains no logical partitions"));
    } else {
        out.push(Issue::pass(format!("{} logical partitions", meta.partitions.len())));
    }
    let mut names = std::collections::BTreeSet::new();
    let mut total = 0u64;
    for p in &meta.partitions {
        if !names.insert(p.name.clone()) {
            out.push(Issue::fail(format!("duplicate logical partition {}", p.name)));
        }
        let lp = meta.find(&p.name).unwrap();
        total += lp.size;
        for (off, len) in &lp.extents {
            if off.saturating_add(*len) > super_size {
                out.push(Issue::fail(format!("{} extent 0x{:x}+0x{:x} is outside super.img", p.name, off, len)));
            }
        }
    }
    let group_max: u64 = meta.groups.iter().map(|g| g.maximum_size).sum();
    if group_max == 0 {
        out.push(Issue::warn("LP groups declare no maximum_size"));
    } else if total > group_max {
        out.push(Issue::fail(format!("logical partitions total 0x{:x} exceed group maximum 0x{:x}", total, group_max)));
    } else {
        out.push(Issue::pass(format!("logical partitions 0x{:x} fit within group maximum 0x{:x}", total, group_max)));
    }
    if meta.geometry.metadata_slot_count >= 2 {
        out.push(Issue::pass("LP metadata has two slots (Virtual A/B capable, DERIVED)"));
    }
    for line in meta.virtual_ab_report() {
        out.push(Issue::warn(line));
    }
    for w in &meta.warnings { out.push(Issue::warn(format!("parser: {}", w))); }
    out
}

pub fn list_text(meta: &SuperMetadata) -> String {
    use std::fmt::Write as FmtWrite;
    let mut s = String::new();
    let _ = writeln!(s, "geometry: struct_size={} metadata_max_size=0x{:x} slot_count={} logical_block_size={}",
        meta.geometry.struct_size, meta.geometry.metadata_max_size, meta.geometry.metadata_slot_count, meta.geometry.logical_block_size);
    let _ = writeln!(s, "header: version {}.{} header_size={} tables_size={} flags=0x{:x}",
        meta.header.major_version, meta.header.minor_version, meta.header.header_size, meta.header.tables_size, meta.header.flags);
    let _ = writeln!(s, "groups: {}", meta.groups.len());
    for g in &meta.groups {
        let _ = writeln!(s, "  group {}: flags=0x{:x} maximum_size=0x{:x}", g.name, g.flags, g.maximum_size);
    }
    let _ = writeln!(s, "logical partitions: {}", meta.partitions.len());
    for p in meta.logical_partitions() {
        let _ = writeln!(s, "  {}: size=0x{:x} extents={} attributes=0x{:x}", p.name, p.size, p.extents.len(), p.attributes);
    }
    let _ = writeln!(s, "is-logical variables (DERIVED from this LP metadata):");
    for (k, v) in meta.getvar_is_logical_lines() {
        let _ = writeln!(s, "  {}: {}", k, v);
    }
    for w in &meta.warnings { let _ = writeln!(s, "WARNING: {}", w); }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn aosp_liblp_constants_match_the_named_public_header() {
        assert_eq!(LP_METADATA_GEOMETRY_MAGIC, 0x616c_4467);
        assert_eq!(LP_METADATA_HEADER_MAGIC, 0x414c_5030);
        assert_eq!(LP_METADATA_GEOMETRY_SIZE, 4096);
        assert_eq!(LP_METADATA_HEADER_SIZE, 256);
        assert_eq!(LP_MAJOR_VERSION, 10);
        assert_eq!(LP_SECTOR_SIZE, 512);
        assert!(AOSP_LIBLP_SOURCE.contains("fs_mgr/liblp/include/liblp/metadata_format.h"));
        assert!(AOSP_LIBLP_SOURCE.contains("8d77097ed67b047603d4571e514730ca98b63cf8"));
    }

    fn make_inputs(dir: &Path) -> Vec<(String, PathBuf)> {
        let a = dir.join("system.img");
        let b = dir.join("vendor.img");
        std::fs::write(&a, vec![0xaau8; 3 * 1024 * 1024]).unwrap();
        std::fs::write(&b, vec![0xbbu8; 1024 * 1024]).unwrap();
        vec![("system".into(), a), ("vendor".into(), b)]
    }

    #[test]
    fn pack_list_extract_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let inputs = make_inputs(dir.path());
        let out = dir.path().join("super.img");
        // Small super for the test; the CLI uses the EXACT 0x220000000.
        let size = 32 * 1024 * 1024u64;
        let meta = pack_super(&out, &inputs, size, 0).unwrap();
        assert_eq!(meta.partitions.len(), 2);
        let mut f = File::open(&out).unwrap();
        let meta2 = SuperMetadata::read_from(&mut f).unwrap();
        assert_eq!(meta2.partitions.len(), 2);
        let sys = meta2.find("system").unwrap();
        assert_eq!(sys.size, 3 * 1024 * 1024);
        let mut buf = Vec::new();
        let n = extract_partition(&mut f, &meta2, "system", &mut buf).unwrap();
        assert_eq!(n, 3 * 1024 * 1024);
        assert!(buf.iter().all(|b| *b == 0xaa));
        let text = list_text(&meta2);
        assert!(text.contains("is-logical:system: yes"));
        assert!(text.contains("is-logical:vendor: yes"));
        assert!(validate_super(&meta2, size).iter().all(|i| i.severity != Severity::Fail));
    }

    #[test]
    fn oversized_group_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let inputs = make_inputs(dir.path());
        let out = dir.path().join("super.img");
        assert!(pack_super(&out, &inputs, 32 * 1024 * 1024, 1024).is_err());
    }

    #[test]
    fn bad_geometry_magic_fails_closed() {
        let mut data = vec![0u8; 4096 + 65536];
        let mut c = Cursor::new(&mut data[..4]);
        c.write_u32::<LittleEndian>(0xdeadbeef).unwrap();
        assert!(SuperMetadata::read_from(&mut Cursor::new(data)).is_err());
    }

    #[test]
    fn super_larger_than_partition_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let inputs = make_inputs(dir.path());
        let out = dir.path().join("super.img");
        let meta = pack_super(&out, &inputs, 32 * 1024 * 1024, 0).unwrap();
        let issues = validate_super(&meta, SUPER_PARTITION_SIZE + 1);
        assert!(issues.iter().any(|i| i.severity == Severity::Fail && i.message.contains("exceeds")));
    }

    #[test]
    fn duplicate_names_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.img");
        std::fs::write(&p, vec![0u8; 4096]).unwrap();
        let inputs = vec![("system".into(), p.clone()), ("system".into(), p)];
        assert!(pack_super(&dir.path().join("super.img"), &inputs, 32 * 1024 * 1024, 0).is_err());
    }
}
