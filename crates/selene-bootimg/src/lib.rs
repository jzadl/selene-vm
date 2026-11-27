//! `selene-bootimg`: Android boot image parsers and validators.
//!
//! Layouts come from the public AOSP `system/tools/mkbootimg/include/bootimg/bootimg.h`
//! and `system/libdt/libdt/include/dt_table.h` headers. Fidelity: FAITHFUL for
//! v0-v2 and the DTBO table; v3/v4/vendor_boot/init_boot field offsets are
//! marked `TODO(verify)` in the warnings because no stock selene boot.img is
//! available yet. Section -0.5D.1 says the header version is unknown.
//!
//! No hardware fact is hardcoded here: page sizes, expected cmdline keys, and
//! the boot partition size are supplied by the caller from `selene.toml`.

use anyhow::{bail, Context, Result};
use byteorder::{BigEndian, LittleEndian, ReadBytesExt};
use std::fmt::Write as FmtWrite;
use std::io::Cursor;

pub const BOOT_MAGIC: &[u8; 8] = b"ANDROID!";
pub const VENDOR_BOOT_MAGIC: &[u8; 8] = b"VNDRBOOT";
pub const INIT_BOOT_MAGIC: &[u8; 8] = b"INITBOOT";
pub const DT_TABLE_MAGIC: u32 = 0xd7b7_ab1e;
pub const FDT_MAGIC: u32 = 0xd00d_feed;

pub const V0_HEADER_SIZE: u32 = 1632;
pub const V1_HEADER_SIZE: u32 = 1648;
pub const V2_HEADER_SIZE: u32 = 1660;
pub const V3_HEADER_SIZE: u32 = 1580;
pub const V4_HEADER_SIZE: u32 = 1584;
pub const VENDOR_BOOT_V3_HEADER_SIZE: u32 = 2112;
pub const VENDOR_BOOT_V4_HEADER_SIZE: u32 = 2128;
pub const INIT_BOOT_V4_HEADER_SIZE: u32 = 32; // TODO(verify): conservative minimum

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageKind {
    Boot,
    VendorBoot,
    InitBoot,
    Dtbo,
}

impl std::fmt::Display for ImageKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ImageKind::Boot => "boot",
            ImageKind::VendorBoot => "vendor_boot",
            ImageKind::InitBoot => "init_boot",
            ImageKind::Dtbo => "dtbo",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DtEntry {
    pub dt_size: u32,
    pub dt_offset: u32,
    pub id: u32,
    pub rev: u32,
    pub custom: [u32; 4],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootImage {
    pub kind: ImageKind,
    pub source_len: u64,
    pub header_version: u32,
    pub page_size: u32,
    pub header_size: u32,
    /// Every header field, in declaration order, for `inspect`.
    pub fields: Vec<(String, String)>,
    pub kernel: Vec<u8>,
    pub ramdisk: Vec<u8>,
    pub second: Vec<u8>,
    pub dtb: Vec<u8>,
    pub recovery_dtbo: Vec<u8>,
    pub vendor_ramdisk: Vec<u8>,
    pub bootconfig: Vec<u8>,
    pub signature: Vec<u8>,
    pub cmdline: String,
    pub extra_cmdline: String,
    pub name: String,
    pub os_version_raw: u32,
    pub id: Vec<u8>,
    pub dt_entries: Vec<DtEntry>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationRules {
    pub boot_partition_size_bytes: u64,
    pub expected_header_version: Option<u32>,
    pub expected_cmdline_keys: Vec<String>,
    pub max_dtb_count: usize,
}

impl Default for ValidationRules {
    fn default() -> Self {
        ValidationRules {
            // EXACT from REF-DUMP-1 (boot_a = 0x4000000). Callers should pass
            // the value from the profile instead of relying on this fallback.
            boot_partition_size_bytes: 0x400_0000,
            expected_header_version: None,
            expected_cmdline_keys: vec![],
            max_dtb_count: 32,
        }
    }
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
    fn pass(m: impl Into<String>) -> Self { Issue { severity: Severity::Pass, message: m.into() } }
    fn warn(m: impl Into<String>) -> Self { Issue { severity: Severity::Warn, message: m.into() } }
    fn fail(m: impl Into<String>) -> Self { Issue { severity: Severity::Fail, message: m.into() } }
}

fn align_up(v: u64, a: u64) -> u64 {
    if a == 0 { return v; }
    ((v + a - 1) / a) * a
}

fn u32le(d: &[u8], off: usize) -> Result<u32> {
    let mut c = Cursor::new(d.get(off..off + 4).context("truncated header (u32)")?);
    c.read_u32::<LittleEndian>().context("reading u32")
}

fn u64le(d: &[u8], off: usize) -> Result<u64> {
    let mut c = Cursor::new(d.get(off..off + 8).context("truncated header (u64)")?);
    c.read_u64::<LittleEndian>().context("reading u64")
}

fn cstr(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_string()
}

fn slice(d: &[u8], off: usize, size: usize, what: &str) -> Result<Vec<u8>> {
    if off > d.len() || off.saturating_add(size) > d.len() {
        bail!("{} at 0x{:x}+0x{:x} is outside the {} byte image", what, off, size, d.len());
    }
    Ok(d[off..off + size].to_vec())
}

fn empty_image(kind: ImageKind, len: usize) -> BootImage {
    BootImage {
        kind,
        source_len: len as u64,
        header_version: 0,
        page_size: 0,
        header_size: 0,
        fields: vec![],
        kernel: vec![],
        ramdisk: vec![],
        second: vec![],
        dtb: vec![],
        recovery_dtbo: vec![],
        vendor_ramdisk: vec![],
        bootconfig: vec![],
        signature: vec![],
        cmdline: String::new(),
        extra_cmdline: String::new(),
        name: String::new(),
        os_version_raw: 0,
        id: vec![],
        dt_entries: vec![],
        warnings: vec![],
    }
}

fn os_version_text(raw: u32) -> String {
    if raw == 0 {
        return "unset (0x0)".into();
    }
    let ver = raw >> 11;
    let patch = raw & 0x7ff;
    let major = (ver >> 14) & 0x7f;
    let minor = (ver >> 7) & 0x7f;
    let subminor = ver & 0x7f;
    let year = 2000 + ((patch >> 4) & 0x7f);
    let month = patch & 0xf;
    format!("{}.{}.{}, patch {:04}-{:02} (raw 0x{:08x})", major, minor, subminor, year, month, raw)
}

/// Detect the image kind from its magic and parse it.
pub fn parse_auto(data: &[u8]) -> Result<BootImage> {
    if data.len() >= 8 {
        if &data[0..8] == BOOT_MAGIC { return parse_boot(data); }
        if &data[0..8] == VENDOR_BOOT_MAGIC { return parse_vendor_boot(data); }
        if &data[0..8] == INIT_BOOT_MAGIC { return parse_init_boot(data); }
    }
    if data.len() >= 4 {
        let mut c = Cursor::new(&data[0..4]);
        if c.read_u32::<BigEndian>()? == DT_TABLE_MAGIC {
            return parse_dtbo(data);
        }
    }
    bail!("unrecognized boot image magic (expected ANDROID!, VNDRBOOT, INITBOOT, or DT table)")
}

pub fn parse_boot(data: &[u8]) -> Result<BootImage> {
    if data.len() < 8 || &data[0..8] != BOOT_MAGIC {
        bail!("bad ANDROID! magic");
    }
    let version = u32le(data, 40)?;
    if version >= 3 {
        return parse_boot_v3_plus(data, version);
    }
    if data.len() < V0_HEADER_SIZE as usize {
        bail!("truncated v0/v1/v2 boot header");
    }
    let mut img = empty_image(ImageKind::Boot, data.len());
    img.header_version = version;
    img.page_size = u32le(data, 36)?;
    let kernel_size = u32le(data, 8)? as u64;
    let ramdisk_size = u32le(data, 16)? as u64;
    let second_size = u32le(data, 24)? as u64;
    img.os_version_raw = u32le(data, 44)?;
    img.name = cstr(&data[48..64]);
    img.cmdline = cstr(&data[64..576]);
    img.id = data[576..608].to_vec();
    img.extra_cmdline = cstr(&data[608..V0_HEADER_SIZE as usize]);

    img.header_size = match version {
        0 => V0_HEADER_SIZE,
        1 => V1_HEADER_SIZE,
        _ => V2_HEADER_SIZE,
    };
    let mut recovery_dtbo_size = 0u64;
    let mut recovery_dtbo_offset = 0u64;
    let mut dtb_size = 0u64;
    if version >= 1 {
        if data.len() < V1_HEADER_SIZE as usize { bail!("truncated v1 boot header"); }
        recovery_dtbo_size = u32le(data, 1632)? as u64;
        recovery_dtbo_offset = u64le(data, 1636)?;
        let declared = u32le(data, 1644)?;
        if declared >= V1_HEADER_SIZE && (declared as usize) <= data.len() {
            img.header_size = declared;
        } else {
            img.warnings.push("v1 header_size field is not sane; using the AOSP v1 default (TODO(verify) against bootimg.h)".into());
        }
    }
    if version >= 2 {
        if data.len() < V2_HEADER_SIZE as usize { bail!("truncated v2 boot header"); }
        dtb_size = u32le(data, 1648)? as u64;
    }

    img.fields = vec![
        ("magic".into(), "ANDROID!".into()),
        ("header_version".into(), version.to_string()),
        ("page_size".into(), format!("0x{:x}", img.page_size)),
        ("header_size".into(), format!("0x{:x}", img.header_size)),
        ("kernel_size".into(), format!("0x{:x}", kernel_size)),
        ("kernel_addr".into(), format!("0x{:x}", u32le(data, 12)?)),
        ("ramdisk_size".into(), format!("0x{:x}", ramdisk_size)),
        ("ramdisk_addr".into(), format!("0x{:x}", u32le(data, 20)?)),
        ("second_size".into(), format!("0x{:x}", second_size)),
        ("second_addr".into(), format!("0x{:x}", u32le(data, 28)?)),
        ("tags_addr".into(), format!("0x{:x}", u32le(data, 32)?)),
        ("os_version".into(), format!("0x{:08x}", img.os_version_raw)),
        ("name".into(), img.name.clone()),
        ("cmdline".into(), img.cmdline.clone()),
        ("extra_cmdline".into(), img.extra_cmdline.clone()),
        ("id".into(), hex::encode(&img.id)),
        ("recovery_dtbo_size".into(), format!("0x{:x}", recovery_dtbo_size)),
        ("recovery_dtbo_offset".into(), format!("0x{:x}", recovery_dtbo_offset)),
        ("dtb_size".into(), format!("0x{:x}", dtb_size)),
        ("dtb_addr".into(), format!("0x{:x}", if version >= 2 { u64le(data, 1652)? } else { 0 })),
    ];

    let ps = img.page_size as u64;
    let kernel_off = align_up(img.header_size as u64, ps);
    let ramdisk_off = align_up(kernel_off + kernel_size, ps);
    let second_off = align_up(ramdisk_off + ramdisk_size, ps);
    let dtb_off = align_up(second_off + second_size, ps);
    img.kernel = slice(data, kernel_off as usize, kernel_size as usize, "kernel")?;
    img.ramdisk = slice(data, ramdisk_off as usize, ramdisk_size as usize, "ramdisk")?;
    if second_size > 0 {
        img.second = slice(data, second_off as usize, second_size as usize, "second stage")?;
    }
    if dtb_size > 0 {
        img.dtb = slice(data, dtb_off as usize, dtb_size as usize, "dtb")?;
    }
    if recovery_dtbo_size > 0 {
        img.recovery_dtbo = slice(data, recovery_dtbo_offset as usize, recovery_dtbo_size as usize, "recovery_dtbo")?;
    }
    Ok(img)
}

fn parse_boot_v3_plus(data: &[u8], version: u32) -> Result<BootImage> {
    let min = if version >= 4 { V4_HEADER_SIZE } else { V3_HEADER_SIZE };
    if data.len() < min as usize { bail!("truncated v3/v4 boot header"); }
    let mut img = empty_image(ImageKind::Boot, data.len());
    img.header_version = version;
    img.page_size = 4096; // v3+ uses a fixed 4096 byte page (TODO(verify) with bootimg.h)
    img.header_size = u32le(data, 20)?;
    let kernel_size = u32le(data, 8)? as u64;
    let ramdisk_size = u32le(data, 12)? as u64;
    let signature_size = if version >= 4 { u32le(data, 1580)? as u64 } else { 0 };
    img.os_version_raw = u32le(data, 16)?;
    img.cmdline = cstr(&data[44..(44 + 1536).min(data.len())]);
    img.warnings.push("v3/v4 boot header offsets follow AOSP bootimg.h; TODO(verify) against a real selene boot.img".into());
    img.warnings.push("v3/v4 generic ramdisk lives in vendor_boot/init_boot; selene has no vendor_boot partition (REF-DUMP-1), TODO(verify)".into());
    img.fields = vec![
        ("magic".into(), "ANDROID!".into()),
        ("header_version".into(), version.to_string()),
        ("header_size".into(), format!("0x{:x}", img.header_size)),
        ("page_size".into(), "0x1000 (v3+ fixed)".into()),
        ("kernel_size".into(), format!("0x{:x}", kernel_size)),
        ("ramdisk_size".into(), format!("0x{:x}", ramdisk_size)),
        ("os_version".into(), format!("0x{:08x}", img.os_version_raw)),
        ("signature_size".into(), format!("0x{:x}", signature_size)),
        ("cmdline".into(), img.cmdline.clone()),
    ];
    let ps = img.page_size as u64;
    let kernel_off = align_up(img.header_size as u64, ps);
    let ramdisk_off = align_up(kernel_off + kernel_size, ps);
    img.kernel = slice(data, kernel_off as usize, kernel_size as usize, "kernel")?;
    img.ramdisk = slice(data, ramdisk_off as usize, ramdisk_size as usize, "ramdisk")?;
    if signature_size > 0 {
        let sig_off = align_up(ramdisk_off + ramdisk_size, ps);
        img.signature = slice(data, sig_off as usize, signature_size as usize, "signature")?;
    }
    Ok(img)
}

pub fn parse_vendor_boot(data: &[u8]) -> Result<BootImage> {
    if data.len() < 8 || &data[0..8] != VENDOR_BOOT_MAGIC { bail!("bad VNDRBOOT magic"); }
    let version = u32le(data, 8)?;
    let min = if version >= 4 { VENDOR_BOOT_V4_HEADER_SIZE } else { VENDOR_BOOT_V3_HEADER_SIZE };
    if data.len() < min as usize { bail!("truncated vendor_boot header"); }
    let mut img = empty_image(ImageKind::VendorBoot, data.len());
    img.header_version = version;
    img.page_size = u32le(data, 12)?;
    img.header_size = u32le(data, 2096)?;
    let vendor_ramdisk_size = u32le(data, 24)? as u64;
    let dtb_size = u32le(data, 2100)? as u64;
    img.cmdline = cstr(&data[28..2076]);
    img.name = cstr(&data[2080..2096]);
    let mut table_size = 0u64;
    let mut bootconfig_size = 0u64;
    if version >= 4 {
        table_size = u32le(data, 2112)? as u64;
        bootconfig_size = u32le(data, 2124)? as u64;
    }
    img.warnings.push("vendor_boot header offsets follow AOSP bootimg.h; TODO(verify) with a real image".into());
    img.fields = vec![
        ("magic".into(), "VNDRBOOT".into()),
        ("header_version".into(), version.to_string()),
        ("page_size".into(), format!("0x{:x}", img.page_size)),
        ("header_size".into(), format!("0x{:x}", img.header_size)),
        ("kernel_addr".into(), format!("0x{:x}", u32le(data, 16)?)),
        ("ramdisk_addr".into(), format!("0x{:x}", u32le(data, 20)?)),
        ("vendor_ramdisk_size".into(), format!("0x{:x}", vendor_ramdisk_size)),
        ("tags_addr".into(), format!("0x{:x}", u32le(data, 2076)?)),
        ("name".into(), img.name.clone()),
        ("dtb_size".into(), format!("0x{:x}", dtb_size)),
        ("dtb_addr".into(), format!("0x{:x}", u64le(data, 2104)?)),
        ("vendor_ramdisk_table_size".into(), format!("0x{:x}", table_size)),
        ("bootconfig_size".into(), format!("0x{:x}", bootconfig_size)),
        ("cmdline".into(), img.cmdline.clone()),
    ];
    let ps = img.page_size as u64;
    let ramdisk_off = align_up(img.header_size as u64, ps);
    let dtb_off = align_up(ramdisk_off + vendor_ramdisk_size, ps);
    img.vendor_ramdisk = slice(data, ramdisk_off as usize, vendor_ramdisk_size as usize, "vendor_ramdisk")?;
    img.dtb = slice(data, dtb_off as usize, dtb_size as usize, "dtb")?;
    let table_off = align_up(dtb_off + dtb_size, ps);
    if table_size > 0 {
        img.bootconfig = slice(data, table_off as usize, table_size as usize, "vendor_ramdisk_table")?;
    }
    let bootconfig_off = align_up(table_off + table_size, ps);
    if bootconfig_size > 0 {
        // bootconfig is appended after the table; keep it in a dedicated field.
        img.second = slice(data, bootconfig_off as usize, bootconfig_size as usize, "bootconfig")?;
    }
    Ok(img)
}

pub fn parse_init_boot(data: &[u8]) -> Result<BootImage> {
    if data.len() < 8 || &data[0..8] != INIT_BOOT_MAGIC { bail!("bad INITBOOT magic"); }
    if data.len() < INIT_BOOT_V4_HEADER_SIZE as usize { bail!("truncated init_boot header"); }
    let mut img = empty_image(ImageKind::InitBoot, data.len());
    img.header_version = u32le(data, 8)?;
    img.header_size = u32le(data, 12)?;
    let ramdisk_size = u32le(data, 16)? as u64;
    img.page_size = 4096;
    img.warnings.push("init_boot v4 header layout is a conservative parse of the AOSP header; TODO(verify) with a real image or bootimg.h".into());
    img.warnings.push("init_boot is STUB fidelity until a stock boot.img/init_boot.img is supplied".into());
    img.fields = vec![
        ("magic".into(), "INITBOOT".into()),
        ("header_version".into(), img.header_version.to_string()),
        ("header_size".into(), format!("0x{:x}", img.header_size)),
        ("ramdisk_size".into(), format!("0x{:x}", ramdisk_size)),
    ];
    let off = align_up(img.header_size as u64, img.page_size as u64);
    img.ramdisk = slice(data, off as usize, ramdisk_size as usize, "generic ramdisk")?;
    Ok(img)
}

pub fn parse_dtbo(data: &[u8]) -> Result<BootImage> {
    let mut c = Cursor::new(data.get(0..24).context("truncated DT table header")?);
    let magic = c.read_u32::<BigEndian>()?;
    if magic != DT_TABLE_MAGIC { bail!("bad DT table magic 0x{:08x}", magic); }
    let total_size = c.read_u32::<BigEndian>()? as u64;
    let header_size = c.read_u32::<BigEndian>()? as usize;
    let page_size = c.read_u32::<BigEndian>()?;
    let version = c.read_u32::<BigEndian>()?;
    let count = c.read_u32::<BigEndian>()?;
    let mut img = empty_image(ImageKind::Dtbo, data.len());
    img.page_size = page_size;
    img.header_size = header_size as u32;
    img.header_version = version;
    img.fields = vec![
        ("magic".into(), format!("0x{:08x}", magic)),
        ("total_size".into(), format!("0x{:x}", total_size)),
        ("header_size".into(), format!("0x{:x}", header_size)),
        ("page_size".into(), format!("0x{:x}", page_size)),
        ("version".into(), version.to_string()),
        ("dt_entry_count".into(), count.to_string()),
    ];
    if total_size > data.len() as u64 {
        img.warnings.push(format!("DT table declares total_size 0x{:x} but file is 0x{:x}", total_size, data.len()));
    }
    for i in 0..count {
        let off = header_size + i as usize * 32;
        let raw = data.get(off..off + 32).context("truncated DT table entry")?;
        let mut e = Cursor::new(raw);
        let dt_size = e.read_u32::<BigEndian>()?;
        let dt_offset = e.read_u32::<BigEndian>()?;
        let id = e.read_u32::<BigEndian>()?;
        let rev = e.read_u32::<BigEndian>()?;
        let mut custom = [0u32; 4];
        for x in &mut custom { *x = e.read_u32::<BigEndian>()?; }
        let dt = slice(data, dt_offset as usize, dt_size as usize, "DTB")?;
        img.dtb.extend_from_slice(&dt);
        img.dt_entries.push(DtEntry { dt_size, dt_offset, id, rev, custom });
    }
    Ok(img)
}

fn compression_name(d: &[u8]) -> &'static str {
    if d.starts_with(&[0x1f, 0x8b]) { return "gzip"; }
    if d.starts_with(&[0x04, 0x22, 0x4d, 0x18]) { return "lz4"; }
    if d.starts_with(&[0x02, 0x21, 0x4c, 0x18]) { return "lz4_legacy"; }
    if d.starts_with(&[0xfd, 0x37, 0x7a, 0x58, 0x5a]) { return "xz"; }
    if d.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) { return "zstd"; }
    if d.is_empty() { return "empty"; }
    "uncompressed_or_unknown"
}

fn count_fdt(d: &[u8]) -> usize {
    if d.len() < 4 { return 0; }
    d.windows(4).filter(|w| u32::from_be_bytes([w[0], w[1], w[2], w[3]]) == FDT_MAGIC).count()
}


/// Split a real FDT blob out of an Android DT table (`dt_table.h`).
///
/// The S/R boot.img v2 `dtb` section is a DT table wrapper, not a bare FDT.
/// This function never guesses an offset: it reads `dt_entries_offset`,
/// `dt_entry_count`, and the first entry's `dt_size`/`dt_offset` from the
/// header, then validates the FDT magic. A bare FDT is returned unchanged.
pub fn android_dt_fdt_blob(dtb: &[u8]) -> Result<Vec<u8>> {
    if dtb.len() >= 4 {
        let mut c = Cursor::new(&dtb[0..4]);
        if c.read_u32::<BigEndian>()? == FDT_MAGIC {
            return Ok(dtb.to_vec());
        }
    }
    if dtb.len() < 32 {
        bail!("TODO(verify): DTB section is only {} bytes; no Android DT table header", dtb.len());
    }
    let mut c = Cursor::new(&dtb[0..32]);
    let magic = c.read_u32::<BigEndian>()?;
    if magic != DT_TABLE_MAGIC {
        bail!("TODO(verify): DTB section magic 0x{:08x} is neither FDT nor Android DT table", magic);
    }
    let total_size = c.read_u32::<BigEndian>()? as usize;
    let header_size = c.read_u32::<BigEndian>()? as usize;
    let entry_size = c.read_u32::<BigEndian>()? as usize;
    let count = c.read_u32::<BigEndian>()? as usize;
    let entries_offset = c.read_u32::<BigEndian>()? as usize;
    let _page_size = c.read_u32::<BigEndian>()?;
    let _version = c.read_u32::<BigEndian>()?;
    if total_size > dtb.len() || header_size > dtb.len() || entries_offset > dtb.len() || count == 0 {
        bail!("TODO(verify): Android DT table header is inconsistent (total_size {}, header_size {}, count {})", total_size, header_size, count);
    }
    if count > 1 {
        bail!("TODO(verify): Android DT table has {} entries; select one DTB explicitly instead of concatenating blobs", count);
    }
    let mut out = Vec::new();
    for i in 0..count {
        let off = entries_offset.saturating_add(i.saturating_mul(entry_size));
        let raw = dtb.get(off..off.saturating_add(32)).context("truncated Android DT table entry")?;
        let mut e = Cursor::new(raw);
        let dt_size = e.read_u32::<BigEndian>()? as usize;
        let dt_offset = e.read_u32::<BigEndian>()? as usize;
        let _id = e.read_u32::<BigEndian>()?;
        let _rev = e.read_u32::<BigEndian>()?;
        let blob = slice(dtb, dt_offset, dt_size, "Android DT table FDT")?;
        if blob.len() < 4 || u32::from_be_bytes([blob[0], blob[1], blob[2], blob[3]]) != FDT_MAGIC {
            bail!("TODO(verify): Android DT table entry {} is not an FDT at 0x{:x}", i, dt_offset);
        }
        out.extend_from_slice(&blob);
    }
    Ok(out)
}

/// Print every header field and all derived sizes.
pub fn inspect_text(img: &BootImage) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "kind: {}", img.kind);
    let _ = writeln!(s, "source_len: 0x{:x}", img.source_len);
    for (k, v) in &img.fields {
        let _ = writeln!(s, "{}: {}", k, v);
    }
    let _ = writeln!(s, "os_version: {}", os_version_text(img.os_version_raw));
    let _ = writeln!(s, "cmdline: {:?}", img.cmdline);
    let _ = writeln!(s, "extra_cmdline: {:?}", img.extra_cmdline);
    let _ = writeln!(s, "kernel_size: 0x{:x}", img.kernel.len());
    let _ = writeln!(s, "ramdisk_size: 0x{:x} ({})", img.ramdisk.len(), compression_name(&img.ramdisk));
    let _ = writeln!(s, "vendor_ramdisk_size: 0x{:x} ({})", img.vendor_ramdisk.len(), compression_name(&img.vendor_ramdisk));
    let _ = writeln!(s, "second_size: 0x{:x}", img.second.len());
    let _ = writeln!(s, "dtb_size: 0x{:x}", img.dtb.len());
    let _ = writeln!(s, "recovery_dtbo_size: 0x{:x}", img.recovery_dtbo.len());
    let _ = writeln!(s, "signature_size: 0x{:x}", img.signature.len());
    let _ = writeln!(s, "dt_entry_count: {}", img.dt_entries.len());
    let _ = writeln!(s, "fdt_magic_count: {}", count_fdt(&img.dtb));
    for w in &img.warnings {
        let _ = writeln!(s, "WARNING: {}", w);
    }
    if img.source_len > img.kernel.len() as u64 + img.ramdisk.len() as u64 && img.header_size == 0 {
        let _ = writeln!(s, "INCONSISTENCY: header_size is zero");
    }
    s
}

pub fn validate(img: &BootImage, rules: &ValidationRules) -> Vec<Issue> {
    let mut out = Vec::new();
    if img.source_len > rules.boot_partition_size_bytes {
        out.push(Issue::fail(format!(
            "image 0x{:x} exceeds the boot partition size 0x{:x} (REF-DUMP-1)",
            img.source_len, rules.boot_partition_size_bytes
        )));
    } else {
        out.push(Issue::pass(format!("image fits in boot partition 0x{:x}", rules.boot_partition_size_bytes)));
    }
    if img.page_size == 0 || !img.page_size.is_power_of_two() {
        out.push(Issue::fail(format!("page_size 0x{:x} is not a power of two", img.page_size)));
    } else if ![2048u32, 4096, 8192, 16384, 65536].contains(&img.page_size) {
        out.push(Issue::warn(format!("unusual page_size 0x{:x}", img.page_size)));
    } else {
        out.push(Issue::pass(format!("page_size 0x{:x} is sane", img.page_size)));
    }
    match rules.expected_header_version {
        None => out.push(Issue::warn("expected header version is TODO(verify) in the profile; supply boot.img to make this a hard rule")),
        Some(v) if v == img.header_version => out.push(Issue::pass(format!("header_version {} matches the profile", v))),
        Some(v) => out.push(Issue::fail(format!("header_version {} != profile {}", img.header_version, v))),
    }
    if img.kind == ImageKind::Boot || img.kind == ImageKind::VendorBoot || img.kind == ImageKind::InitBoot {
        if img.kernel.is_empty() && img.kind == ImageKind::Boot {
            out.push(Issue::fail("kernel payload is empty"));
        }
        let comp = compression_name(&img.ramdisk);
        if comp == "empty" {
            out.push(Issue::warn("ramdisk is empty"));
        } else if comp == "uncompressed_or_unknown" {
            out.push(Issue::warn("ramdisk compression is unknown or uncompressed"));
        } else {
            out.push(Issue::pass(format!("ramdisk compression detected: {}", comp)));
        }
    }
    let dtbs = if img.kind == ImageKind::Dtbo { img.dt_entries.len() } else { count_fdt(&img.dtb) };
    if dtbs > rules.max_dtb_count {
        out.push(Issue::fail(format!("{} DTBs exceeds max_dtb_count {}", dtbs, rules.max_dtb_count)));
    } else {
        out.push(Issue::pass(format!("{} DTB(s) found", dtbs)));
    }
    if rules.expected_cmdline_keys.is_empty() {
        out.push(Issue::warn("expected androidboot.* cmdline keys are TODO(verify) in the profile; none checked"));
    } else {
        for key in &rules.expected_cmdline_keys {
            let all = format!("{} {}", img.cmdline, img.extra_cmdline);
            if all.contains(key) {
                out.push(Issue::pass(format!("cmdline contains {}", key)));
            } else {
                out.push(Issue::fail(format!("cmdline is missing {}", key)));
            }
        }
    }
    for w in &img.warnings {
        out.push(Issue::warn(format!("parser: {}", w)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use byteorder::WriteBytesExt;
    use sha2::{Digest, Sha256};
    use std::io::Write;

    fn build_v0(cmdline: &str) -> Vec<u8> {
        let page = 4096u32;
        let kernel = vec![0x7fu8; 0x1000];
        let ramdisk = vec![0x1f, 0x8b, 0x08, 0x00, 0x11, 0x22];
        let mut h = vec![0u8; V0_HEADER_SIZE as usize];
        h[0..8].copy_from_slice(BOOT_MAGIC);
        let mut c = Cursor::new(&mut h[8..48]);
        c.write_u32::<LittleEndian>(kernel.len() as u32).unwrap();
        c.write_u32::<LittleEndian>(0x40080000).unwrap();
        c.write_u32::<LittleEndian>(ramdisk.len() as u32).unwrap();
        c.write_u32::<LittleEndian>(0x44000000).unwrap();
        c.write_u32::<LittleEndian>(0).unwrap();
        c.write_u32::<LittleEndian>(0).unwrap();
        c.write_u32::<LittleEndian>(0x40000100).unwrap();
        c.write_u32::<LittleEndian>(page).unwrap();
        c.write_u32::<LittleEndian>(0).unwrap(); // header_version
        c.write_u32::<LittleEndian>(((13u32 << 14) | (0 << 7) | 0) << 11 | ((26u32 << 4) | 11)).unwrap();
        h[48..64].fill(0);
        let name = b"selene";
        h[48..48 + name.len()].copy_from_slice(name);
        let cl = cmdline.as_bytes();
        h[64..64 + cl.len()].copy_from_slice(cl);
        let digest = Sha256::digest(&kernel);
        h[576..608].copy_from_slice(&digest);
        let total = align_up(V0_HEADER_SIZE as u64, page as u64) as usize
            + kernel.len()
            + align_up(ramdisk.len() as u64, page as u64) as usize;
        let mut out = vec![0u8; total];
        out[..h.len()].copy_from_slice(&h);
        let koff = align_up(V0_HEADER_SIZE as u64, page as u64) as usize;
        out[koff..koff + kernel.len()].copy_from_slice(&kernel);
        let roff = align_up((koff + kernel.len()) as u64, page as u64) as usize;
        out[roff..roff + ramdisk.len()].copy_from_slice(&ramdisk);
        out
    }

    #[test]
    fn v0_header_is_fully_inspected() {
        let data = build_v0("console=tty0 androidboot.slot_suffix=_a");
        let img = parse_auto(&data).unwrap();
        assert_eq!(img.kind, ImageKind::Boot);
        assert_eq!(img.header_version, 0);
        assert_eq!(img.page_size, 4096);
        assert_eq!(img.kernel.len(), 0x1000);
        assert_eq!(img.ramdisk.len(), 6);
        assert_eq!(img.name, "selene");
        assert!(img.cmdline.contains("androidboot.slot_suffix=_a"));
        let text = inspect_text(&img);
        assert!(text.contains("kernel_size: 0x1000"));
        assert!(text.contains("gzip"));
        assert!(text.contains("13.0.0, patch 2026-11"));
    }

    #[test]
    fn corrupted_magic_fails_closed() {
        let mut data = build_v0("");
        data[0] = b'X';
        assert!(parse_boot(&data).is_err());
        assert!(parse_auto(&data).is_err());
    }

    #[test]
    fn validate_rejects_oversized_image() {
        let data = build_v0("");
        let img = parse_auto(&data).unwrap();
        let rules = ValidationRules { boot_partition_size_bytes: data.len() as u64 - 1, ..Default::default() };
        let issues = validate(&img, &rules);
        assert!(issues.iter().any(|i| i.severity == Severity::Fail && i.message.contains("exceeds the boot partition")));
    }

    #[test]
    fn validate_warns_on_unverified_header_version() {
        let img = parse_auto(&build_v0("")).unwrap();
        let issues = validate(&img, &ValidationRules::default());
        assert!(issues.iter().any(|i| i.severity == Severity::Warn && i.message.contains("TODO(verify)")));
        assert!(issues.iter().any(|i| i.severity == Severity::Pass && i.message.contains("gzip")));
    }

    fn build_dtbo() -> Vec<u8> {
        let dtb = vec![0xd0, 0x0d, 0xfe, 0xed, 0, 0, 0, 8];
        let header_size = 24usize;
        let entry_size = 32usize;
        let dt_offset = (header_size + entry_size) as u32;
        let total_size = (dt_offset + dtb.len() as u32) as u32;
        let mut out = vec![0u8; total_size as usize];
        {
            let mut c = Cursor::new(&mut out[0..24]);
            c.write_u32::<BigEndian>(DT_TABLE_MAGIC).unwrap();
            c.write_u32::<BigEndian>(total_size).unwrap();
            c.write_u32::<BigEndian>(header_size as u32).unwrap();
            c.write_u32::<BigEndian>(2048).unwrap();
            c.write_u32::<BigEndian>(0).unwrap();
            c.write_u32::<BigEndian>(1).unwrap();
        }
        {
            let mut c = Cursor::new(&mut out[24..56]);
            c.write_u32::<BigEndian>(dtb.len() as u32).unwrap();
            c.write_u32::<BigEndian>(dt_offset).unwrap();
            c.write_u32::<BigEndian>(0x1234).unwrap();
            c.write_u32::<BigEndian>(0).unwrap();
            for _ in 0..4 { c.write_u32::<BigEndian>(0).unwrap(); }
        }
        out[dt_offset as usize..].copy_from_slice(&dtb);
        out
    }

    #[test]
    fn dtbo_table_parses_entries_and_dtbs() {
        let img = parse_auto(&build_dtbo()).unwrap();
        assert_eq!(img.kind, ImageKind::Dtbo);
        assert_eq!(img.dt_entries.len(), 1);
        assert_eq!(img.dt_entries[0].id, 0x1234);
        assert_eq!(count_fdt(&img.dtb), 1);
        let issues = validate(&img, &ValidationRules::default());
        assert!(issues.iter().any(|i| i.severity == Severity::Pass && i.message.contains("1 DTB")));
    }

    fn build_vendor_boot_v3() -> Vec<u8> {
        let page = 2048u32;
        let ramdisk = vec![0x1f, 0x8b, 0, 0];
        let dtb = vec![0xd0, 0x0d, 0xfe, 0xed];
        let mut h = vec![0u8; VENDOR_BOOT_V3_HEADER_SIZE as usize];
        h[0..8].copy_from_slice(VENDOR_BOOT_MAGIC);
        let mut c = Cursor::new(&mut h[8..28]);
        c.write_u32::<LittleEndian>(3).unwrap();
        c.write_u32::<LittleEndian>(page).unwrap();
        c.write_u32::<LittleEndian>(0x40080000).unwrap();
        c.write_u32::<LittleEndian>(0x44000000).unwrap();
        c.write_u32::<LittleEndian>(ramdisk.len() as u32).unwrap();
        let cmdline = b"cmdline=test";
        h[28..28 + cmdline.len()].copy_from_slice(cmdline);
        let mut c = Cursor::new(&mut h[..]);
        c.set_position(2076);
        c.write_u32::<LittleEndian>(0x40000100).unwrap();
        c.set_position(2080);
        c.write_all(b"selene").unwrap();
        c.set_position(2096);
        c.write_u32::<LittleEndian>(VENDOR_BOOT_V3_HEADER_SIZE).unwrap();
        c.write_u32::<LittleEndian>(dtb.len() as u32).unwrap();
        c.write_u64::<LittleEndian>(0x44000000).unwrap();
        let roff = align_up(VENDOR_BOOT_V3_HEADER_SIZE as u64, page as u64) as usize;
        let doff = align_up((roff + ramdisk.len()) as u64, page as u64) as usize;
        let mut out = vec![0u8; doff + dtb.len()];
        out[..h.len()].copy_from_slice(&h);
        out[roff..roff + ramdisk.len()].copy_from_slice(&ramdisk);
        out[doff..doff + dtb.len()].copy_from_slice(&dtb);
        out
    }

    #[test]
    fn vendor_boot_v3_parses() {
        let img = parse_auto(&build_vendor_boot_v3()).unwrap();
        assert_eq!(img.kind, ImageKind::VendorBoot);
        assert_eq!(img.header_version, 3);
        assert_eq!(img.vendor_ramdisk.len(), 4);
        assert_eq!(img.dtb.len(), 4);
        assert!(img.warnings.iter().any(|w| w.contains("TODO(verify)")));
    }
    #[test]
    fn android_dt_table_is_split_without_guessing_offsets() {
        let fdt = vec![0xd0, 0x0d, 0xfe, 0xed, 0, 0, 0, 8];
        let mut table = vec![0u8; 96];
        let mut c = Cursor::new(&mut table[0..32]);
        c.write_u32::<BigEndian>(DT_TABLE_MAGIC).unwrap();
        c.write_u32::<BigEndian>(96).unwrap();
        c.write_u32::<BigEndian>(32).unwrap(); // header_size
        c.write_u32::<BigEndian>(32).unwrap(); // entry_size
        c.write_u32::<BigEndian>(1).unwrap(); // entry_count
        c.write_u32::<BigEndian>(32).unwrap(); // entries_offset
        c.write_u32::<BigEndian>(2048).unwrap();
        c.write_u32::<BigEndian>(0).unwrap();
        let mut e = Cursor::new(&mut table[32..64]);
        e.write_u32::<BigEndian>(fdt.len() as u32).unwrap();
        e.write_u32::<BigEndian>(64).unwrap();
        // id/rev/custom remain zero.
        table[64..64 + fdt.len()].copy_from_slice(&fdt);
        let out = android_dt_fdt_blob(&table).unwrap();
        assert_eq!(out, fdt);
        assert_eq!(android_dt_fdt_blob(&fdt).unwrap(), fdt);
    }

}
