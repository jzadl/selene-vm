//! `selene-avb`: Android Verified Boot 2.0 vbmeta parsing and verification.
//!
//! Formats follow the public AOSP `external/avb/libavb/avb_vbmeta_image.h`,
//! `avb_descriptor.h`, `avb_footer.h`, and `avb_rsa_public_key.h` headers.
//! Fidelity: FAITHFUL. Exact AVB version, public keys, flags, and chain
//! partition layout are TODO(verify) until stock `vbmeta*.img` files exist.
//!
//! The checker reports both what a LOCKED bootloader would reject (FAIL) and
//! what an UNLOCKED bootloader would only warn about (WARN), as required.

use anyhow::{bail, Context, Result};
use byteorder::{BigEndian, ReadBytesExt};
use num_bigint::BigUint;
use sha2::{Digest, Sha256, Sha512};
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;

pub const AVB_MAGIC: &[u8; 4] = b"AVB0";
pub const AVB_FOOTER_MAGIC: &[u8; 4] = b"AVBf";
pub const AVB_VBMETA_HEADER_SIZE: usize = 256;
pub const AVB_FOOTER_SIZE: usize = 64;

pub const AVB_DESCRIPTOR_TAG_PROPERTY: u64 = 0;
pub const AVB_DESCRIPTOR_TAG_HASHTREE: u64 = 1;
pub const AVB_DESCRIPTOR_TAG_HASH: u64 = 2;
pub const AVB_DESCRIPTOR_TAG_CHAIN_PARTITION: u64 = 3;
pub const AVB_DESCRIPTOR_TAG_KERNEL_CMDLINE: u64 = 4;

pub const AVB_ALGORITHM_TYPE_NONE: u32 = 0;
pub const AVB_FLAG_HASHTREE_DISABLED: u32 = 1 << 0;
pub const AVB_FLAG_VERIFICATION_DISABLED: u32 = 1 << 1;

const DIGEST_INFO_SHA256: &[u8] = &[
    0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01,
    0x05, 0x00, 0x04, 0x20,
];
const DIGEST_INFO_SHA512: &[u8] = &[
    0x30, 0x51, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03,
    0x05, 0x00, 0x04, 0x40,
];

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

fn be32(d: &[u8], off: usize) -> Result<u32> {
    let mut c = Cursor::new(d.get(off..off + 4).context("truncated vbmeta (u32)")?);
    c.read_u32::<BigEndian>().context("reading big-endian u32")
}
fn be64(d: &[u8], off: usize) -> Result<u64> {
    let mut c = Cursor::new(d.get(off..off + 8).context("truncated vbmeta (u64)")?);
    c.read_u64::<BigEndian>().context("reading big-endian u64")
}
fn cstr(b: &[u8]) -> String {
    let end = b.iter().position(|x| *x == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).trim().to_string()
}
#[allow(dead_code)]
fn fixed<const N: usize>(b: &[u8]) -> [u8; N] {
    let mut o = [0u8; N];
    let n = b.len().min(N);
    o[..n].copy_from_slice(&b[..n]);
    o
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VbmetaHeader {
    pub required_libavb_version_major: u32,
    pub required_libavb_version_minor: u32,
    pub auth_block_size: u64,
    pub aux_block_size: u64,
    pub algorithm_type: u32,
    pub hash_offset: u64,
    pub hash_size: u64,
    pub signature_offset: u64,
    pub signature_size: u64,
    pub public_key_offset: u64,
    pub public_key_size: u64,
    pub public_key_metadata_offset: u64,
    pub public_key_metadata_size: u64,
    pub descriptors_offset: u64,
    pub descriptors_size: u64,
    pub rollback_index: u64,
    pub flags: u32,
    pub rollback_index_location: u32,
    pub release_string: String,
}

/// AOSP libavb requires the authentication and auxiliary data blocks to be
/// 64-byte aligned. Header offsets are relative to their respective blocks,
/// not absolute file offsets.
/// Source: LineageOS/android_external_avb `libavb/avb_vbmeta_image.h`,
/// ref `lineage-21.0` (mirror of AOSP `platform_external_avb`).
pub const AVB_BLOCK_ALIGNMENT: u64 = 64;

#[cfg(test)]
fn align_up_64(v: u64) -> u64 {
    v.saturating_add(AVB_BLOCK_ALIGNMENT - 1) & !(AVB_BLOCK_ALIGNMENT - 1)
}
fn auth_block_start() -> u64 { AVB_VBMETA_HEADER_SIZE as u64 }
fn aux_block_start(h: &VbmetaHeader) -> u64 {
    auth_block_start().saturating_add(h.auth_block_size)
}
fn abs_hash_offset(h: &VbmetaHeader) -> u64 {
    auth_block_start().saturating_add(h.hash_offset)
}
fn abs_signature_offset(h: &VbmetaHeader) -> u64 {
    auth_block_start().saturating_add(h.signature_offset)
}
fn abs_public_key_offset(h: &VbmetaHeader) -> u64 {
    aux_block_start(h).saturating_add(h.public_key_offset)
}
fn abs_public_key_metadata_offset(h: &VbmetaHeader) -> u64 {
    aux_block_start(h).saturating_add(h.public_key_metadata_offset)
}
fn abs_descriptors_offset(h: &VbmetaHeader) -> u64 {
    aux_block_start(h).saturating_add(h.descriptors_offset)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AvbDescriptor {
    Property { key: String, value: Vec<u8> },
    Hash {
        partition_name: String,
        image_size: u64,
        hash_algorithm: String,
        salt: Vec<u8>,
        root_digest: Vec<u8>,
        flags: u32,
    },
    Hashtree {
        partition_name: String,
        image_size: u64,
        hash_algorithm: String,
        root_digest: Vec<u8>,
        salt: Vec<u8>,
        flags: u32,
    },
    ChainPartition { partition_name: String, rollback_index_location: u32, flags: u32, public_key_len: u32 },
    KernelCmdline { cmdline: String },
    Unknown { tag: u64, len: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvbFooter {
    pub version_major: u32,
    pub version_minor: u32,
    pub original_image_size: u64,
    pub vbmeta_offset: u64,
    pub vbmeta_size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VbmetaImage {
    pub data: Vec<u8>,
    pub header: VbmetaHeader,
    pub descriptors: Vec<AvbDescriptor>,
    pub footer: Option<AvbFooter>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyOptions {
    /// EXACT from REF-DUMP-1: vbmeta_a = 0x800000.
    pub vbmeta_partition_size_bytes: u64,
    pub key_path: Option<PathBuf>,
    pub partition_image: Option<PathBuf>,
    pub expected_min_rollback: Option<u64>,
    pub unlocked: bool,
}

impl Default for VerifyOptions {
    fn default() -> Self {
        VerifyOptions {
            vbmeta_partition_size_bytes: 0x80_0000,
            key_path: None,
            partition_image: None,
            expected_min_rollback: None,
            unlocked: false,
        }
    }
}

pub fn parse_footer(data: &[u8]) -> Option<AvbFooter> {
    if data.len() < AVB_FOOTER_SIZE { return None; }
    let tail = &data[data.len() - AVB_FOOTER_SIZE..];
    if &tail[0..4] != AVB_FOOTER_MAGIC { return None; }
    Some(AvbFooter {
        version_major: be32(tail, 4).ok()?,
        version_minor: be32(tail, 8).ok()?,
        original_image_size: be64(tail, 12).ok()?,
        vbmeta_offset: be64(tail, 20).ok()?,
        vbmeta_size: be64(tail, 28).ok()?,
    })
}

fn parse_descriptors(data: &[u8], off: u64, size: u64) -> Result<Vec<AvbDescriptor>> {
    let mut out = Vec::new();
    let mut pos = off as usize;
    let end = off.saturating_add(size) as usize;
    if off > data.len() as u64 || end > data.len() {
        bail!("descriptor area extends past the vbmeta image");
    }
    while pos + 16 <= end {
        let tag = be64(data, pos)?;
        let len = be64(data, pos + 8)? as usize;
        let payload_start = pos + 16;
        let payload_end = payload_start.saturating_add(len);
        if payload_end > end { bail!("descriptor tag {} overruns its area", tag); }
        let p = &data[payload_start..payload_end];
        match tag {
            AVB_DESCRIPTOR_TAG_PROPERTY => {
                if p.len() >= 8 {
                    let kl = be32(p, 0)? as usize;
                    let vl = be32(p, 4)? as usize;
                    if 8 + kl + vl <= p.len() {
                        out.push(AvbDescriptor::Property {
                            key: String::from_utf8_lossy(&p[8..8 + kl]).to_string(),
                            value: p[8 + kl..8 + kl + vl].to_vec(),
                        });
                    }
                }
            }
            AVB_DESCRIPTOR_TAG_HASH => {
                if p.len() >= 116 {
                    let image_size = be64(p, 0)?;
                    let alg = cstr(&p[8..40]);
                    let name_len = be32(p, 40)? as usize;
                    let salt_len = be32(p, 44)? as usize;
                    let digest_len = be32(p, 48)? as usize;
                    let flags = be32(p, 52)?;
                    let mut at = 116;
                    if at + name_len + salt_len + digest_len <= p.len() {
                        let name = String::from_utf8_lossy(&p[at..at + name_len]).to_string();
                        at += name_len;
                        let salt = p[at..at + salt_len].to_vec();
                        at += salt_len;
                        let digest = p[at..at + digest_len].to_vec();
                        out.push(AvbDescriptor::Hash {
                            partition_name: name, image_size, hash_algorithm: alg,
                            salt, root_digest: digest, flags,
                        });
                    }
                }
            }
            AVB_DESCRIPTOR_TAG_HASHTREE => {
                if p.len() >= 164 {
                    let image_size = be64(p, 4)?;
                    let alg = cstr(&p[56..88]);
                    let name_len = be32(p, 88)? as usize;
                    let salt_len = be32(p, 92)? as usize;
                    let digest_len = be32(p, 96)? as usize;
                    let flags = be32(p, 100)?;
                    let mut at = 164;
                    if at + name_len + salt_len + digest_len <= p.len() {
                        let name = String::from_utf8_lossy(&p[at..at + name_len]).to_string();
                        at += name_len;
                        let salt = p[at..at + salt_len].to_vec();
                        at += salt_len;
                        let digest = p[at..at + digest_len].to_vec();
                        out.push(AvbDescriptor::Hashtree {
                            partition_name: name, image_size, hash_algorithm: alg,
                            root_digest: digest, salt, flags,
                        });
                    }
                }
            }
            AVB_DESCRIPTOR_TAG_CHAIN_PARTITION => {
                if p.len() >= 76 {
                    let loc = be32(p, 0)?;
                    let name_len = be32(p, 4)? as usize;
                    let pk_len = be32(p, 8)? as usize;
                    let flags = be32(p, 12)?;
                    let name = String::from_utf8_lossy(&p[76..(76 + name_len).min(p.len())]).to_string();
                    out.push(AvbDescriptor::ChainPartition {
                        partition_name: name, rollback_index_location: loc, flags, public_key_len: pk_len as u32,
                    });
                }
            }
            AVB_DESCRIPTOR_TAG_KERNEL_CMDLINE => {
                out.push(AvbDescriptor::KernelCmdline { cmdline: String::from_utf8_lossy(p).trim_end_matches('\0').to_string() });
            }
            other => out.push(AvbDescriptor::Unknown { tag: other, len: len as u64 }),
        }
        // libavb advances to the next 8-byte aligned descriptor.
        pos = (payload_end + 7) & !7;
    }
    Ok(out)
}

pub fn parse_vbmeta(data: &[u8]) -> Result<VbmetaImage> {
    if data.len() < AVB_VBMETA_HEADER_SIZE { bail!("vbmeta image is smaller than its 256 byte header"); }
    if &data[0..4] != AVB_MAGIC { bail!("bad AVB0 magic (got {:?})", &data[0..4]); }
    let header = VbmetaHeader {
        required_libavb_version_major: be32(data, 4)?,
        required_libavb_version_minor: be32(data, 8)?,
        auth_block_size: be64(data, 12)?,
        aux_block_size: be64(data, 20)?,
        algorithm_type: be32(data, 28)?,
        hash_offset: be64(data, 32)?,
        hash_size: be64(data, 40)?,
        signature_offset: be64(data, 48)?,
        signature_size: be64(data, 56)?,
        public_key_offset: be64(data, 64)?,
        public_key_size: be64(data, 72)?,
        public_key_metadata_offset: be64(data, 80)?,
        public_key_metadata_size: be64(data, 88)?,
        descriptors_offset: be64(data, 96)?,
        descriptors_size: be64(data, 104)?,
        rollback_index: be64(data, 112)?,
        flags: be32(data, 120)?,
        rollback_index_location: be32(data, 124)?,
        release_string: cstr(&data[128..176]),
    };
    let mut warnings = Vec::new();
    if header.required_libavb_version_major == 0 {
        warnings.push("required_libavb_version_major is 0; TODO(verify) against a real vbmeta.img".into());
    }
    // AOSP offsets are block-relative; convert before slicing the file.
    let descriptors = parse_descriptors(data, abs_descriptors_offset(&header), header.descriptors_size)?;
    let footer = parse_footer(data);
    Ok(VbmetaImage { data: data.to_vec(), header, descriptors, footer, warnings })
}

pub fn algorithm_name(t: u32) -> &'static str {
    match t {
        0 => "NONE",
        1 => "SHA256_RSA2048",
        2 => "SHA256_RSA4096",
        3 => "SHA256_RSA8192",
        4 => "SHA512_RSA2048",
        5 => "SHA512_RSA4096",
        6 => "SHA512_RSA8192",
        _ => "UNKNOWN(TODO(verify))",
    }
}

pub fn flags_text(flags: u32) -> String {
    let mut v = Vec::new();
    if flags & AVB_FLAG_HASHTREE_DISABLED != 0 { v.push("HASHTREE_DISABLED"); }
    if flags & AVB_FLAG_VERIFICATION_DISABLED != 0 { v.push("VERIFICATION_DISABLED"); }
    if v.is_empty() { "none".into() } else { v.join(",") }
}

pub fn inspect_text(img: &VbmetaImage) -> String {
    use std::fmt::Write as FmtWrite;
    let mut s = String::new();
    let h = &img.header;
    let _ = writeln!(s, "magic: AVB0");
    let _ = writeln!(s, "required_libavb_version: {}.{}", h.required_libavb_version_major, h.required_libavb_version_minor);
    let _ = writeln!(s, "algorithm_type: {} ({})", h.algorithm_type, algorithm_name(h.algorithm_type));
    let _ = writeln!(s, "auth_block_size: 0x{:x}", h.auth_block_size);
    let _ = writeln!(s, "aux_block_size: 0x{:x}", h.aux_block_size);
    let _ = writeln!(s, "hash: offset=0x{:x} (abs 0x{:x}) size=0x{:x}", h.hash_offset, abs_hash_offset(h), h.hash_size);
    let _ = writeln!(s, "signature: offset=0x{:x} (abs 0x{:x}) size=0x{:x}", h.signature_offset, abs_signature_offset(h), h.signature_size);
    let _ = writeln!(s, "public_key: offset=0x{:x} (abs 0x{:x}) size=0x{:x}", h.public_key_offset, abs_public_key_offset(h), h.public_key_size);
    let _ = writeln!(s, "public_key_metadata: offset=0x{:x} (abs 0x{:x}) size=0x{:x}", h.public_key_metadata_offset, abs_public_key_metadata_offset(h), h.public_key_metadata_size);
    let _ = writeln!(s, "descriptors: offset=0x{:x} (abs 0x{:x}) size=0x{:x}", h.descriptors_offset, abs_descriptors_offset(h), h.descriptors_size);
    let _ = writeln!(s, "rollback_index: {} (location {})", h.rollback_index, h.rollback_index_location);
    let _ = writeln!(s, "flags: 0x{:x} ({})", h.flags, flags_text(h.flags));
    let _ = writeln!(s, "release_string: {:?}", h.release_string);
    let _ = writeln!(s, "descriptor_count: {}", img.descriptors.len());
    for (i, d) in img.descriptors.iter().enumerate() {
        match d {
            AvbDescriptor::Hash { partition_name, image_size, hash_algorithm, root_digest, salt, flags } => {
                let _ = writeln!(s, "descriptor {}: HASH name={} image_size=0x{:x} alg={} salt=0x{:x} root_digest={} flags=0x{:x}",
                    i, partition_name, image_size, hash_algorithm, salt.len(), hex_encode(root_digest), flags);
            }
            AvbDescriptor::Hashtree { partition_name, image_size, hash_algorithm, root_digest, flags, .. } => {
                let _ = writeln!(s, "descriptor {}: HASHTREE name={} image_size=0x{:x} alg={} root_digest={} flags=0x{:x}",
                    i, partition_name, image_size, hash_algorithm, hex_encode(root_digest), flags);
            }
            AvbDescriptor::ChainPartition { partition_name, rollback_index_location, flags, .. } => {
                let _ = writeln!(s, "descriptor {}: CHAIN_PARTITION name={} rollback_location={} flags=0x{:x}",
                    i, partition_name, rollback_index_location, flags);
            }
            AvbDescriptor::Property { key, value } => {
                let _ = writeln!(s, "descriptor {}: PROPERTY key={} value_len={}", i, key, value.len());
            }
            AvbDescriptor::KernelCmdline { cmdline } => {
                let _ = writeln!(s, "descriptor {}: KERNEL_CMDLINE {:?}", i, cmdline);
            }
            AvbDescriptor::Unknown { tag, len } => {
                let _ = writeln!(s, "descriptor {}: UNKNOWN tag={} len={}", i, tag, len);
            }
        }
    }
    if let Some(f) = &img.footer {
        let _ = writeln!(s, "footer: version {}.{} original_image_size=0x{:x} vbmeta_offset=0x{:x} vbmeta_size=0x{:x}",
            f.version_major, f.version_minor, f.original_image_size, f.vbmeta_offset, f.vbmeta_size);
    } else {
        let _ = writeln!(s, "footer: none (raw vbmeta partition image)");
    }
    for w in &img.warnings { let _ = writeln!(s, "WARNING: {}", w); }
    s
}

fn hex_encode(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

fn digest_of(alg: &str, parts: &[&[u8]]) -> Option<Vec<u8>> {
    let name = alg.to_ascii_lowercase();
    if name.contains("sha256") {
        let mut h = Sha256::new();
        for p in parts { h.update(p); }
        return Some(h.finalize().to_vec());
    }
    if name.contains("sha512") {
        let mut h = Sha512::new();
        for p in parts { h.update(p); }
        return Some(h.finalize().to_vec());
    }
    None
}

/// Recompute the vbmeta hash over the image with the stored hash and signature
/// regions zeroed. This mirrors libavb's `avb_vbmeta_image_verify` closely
/// enough for offline checks; TODO(verify) against `avbtool verify_image`.
fn computed_vbmeta_hash(img: &VbmetaImage) -> Option<Vec<u8>> {
    let h = &img.header;
    let mut scratch = img.data.clone();
    let hs = abs_hash_offset(h) as usize;
    let he = hs.saturating_add(h.hash_size as usize);
    let ss = abs_signature_offset(h) as usize;
    let se = ss.saturating_add(h.signature_size as usize);
    if hs > scratch.len() || he > scratch.len() || ss > scratch.len() || se > scratch.len() {
        return None;
    }
    for b in &mut scratch[hs..he] { *b = 0; }
    for b in &mut scratch[ss..se] { *b = 0; }
    let alg = if algorithm_name(h.algorithm_type).contains("SHA512") { "sha512" } else { "sha256" };
    digest_of(alg, &[&scratch])
}

/// Parse an AVB RSA public key blob (libavb `avb_rsa_public_key.h`).
/// Layout: key_num_bits(u32 BE), n0inv(u32 BE), modulus(n bytes), rr(n bytes),
/// exponent(u32 BE). TODO(verify) against libavb and avbtool output.
pub fn parse_avb_public_key(blob: &[u8]) -> Result<(BigUint, BigUint)> {
    if blob.len() < 12 { bail!("AVB public key blob is too small"); }
    let bits = be32(blob, 0)? as usize;
    let n_len = bits / 8;
    if bits == 0 || 8 + n_len * 2 + 4 > blob.len() {
        bail!("AVB public key blob declares {} bits but has {} bytes", bits, blob.len());
    }
    let modulus = BigUint::from_bytes_be(&blob[8..8 + n_len]);
    let exponent = BigUint::from_bytes_be(&blob[8 + n_len * 2..8 + n_len * 2 + 4]);
    Ok((modulus, exponent))
}

fn verify_signature(img: &VbmetaImage, key_blob: &[u8]) -> Result<()> {
    let h = &img.header;
    if h.algorithm_type == AVB_ALGORITHM_TYPE_NONE {
        bail!("algorithm_type is NONE; there is no signature to verify");
    }
    let (n, e) = parse_avb_public_key(key_blob)?;
    let klen = (n.bits() as usize + 7) / 8;
    let hs = abs_hash_offset(h) as usize;
    let he = hs.saturating_add(h.hash_size as usize);
    let ss = abs_signature_offset(h) as usize;
    let se = ss.saturating_add(h.signature_size as usize);
    if hs > img.data.len() || he > img.data.len() || ss > img.data.len() || se > img.data.len() {
        bail!("hash/signature offsets are outside the image");
    }
    let stored_hash = &img.data[hs..he];
    let sig = BigUint::from_bytes_be(&img.data[ss..se]);
    let em_int = sig.modpow(&e, &n);
    let mut em = em_int.to_bytes_be();
    while em.len() < klen { em.insert(0, 0); }
    let digest_info = if algorithm_name(h.algorithm_type).contains("SHA512") { DIGEST_INFO_SHA512 } else { DIGEST_INFO_SHA256 };
    let mut expected = vec![0u8, 0x01];
    let pad_len = klen.saturating_sub(3 + digest_info.len() + stored_hash.len());
    expected.extend(std::iter::repeat(0xff).take(pad_len));
    expected.push(0x00);
    expected.extend_from_slice(digest_info);
    expected.extend_from_slice(stored_hash);
    if em != expected {
        bail!("RSA PKCS#1 v1.5 signature does not match the stored hash");
    }
    Ok(())
}

pub fn verify(img: &VbmetaImage, opts: &VerifyOptions) -> Vec<Issue> {
    let mut out = Vec::new();
    let h = &img.header;
    let state = if opts.unlocked { "UNLOCKED" } else { "LOCKED" };

    if img.data.len() as u64 > opts.vbmeta_partition_size_bytes {
        out.push(Issue::fail(format!("vbmeta image 0x{:x} exceeds partition 0x{:x} (REF-DUMP-1)", img.data.len(), opts.vbmeta_partition_size_bytes)));
    } else {
        out.push(Issue::pass(format!("vbmeta image fits in partition 0x{:x}", opts.vbmeta_partition_size_bytes)));
    }

    // Header arithmetic (AOSP libavb layout). Offsets are block-relative and
    // both data blocks must be 64-byte aligned.
    let auth_needed = h.hash_size.saturating_add(h.signature_size);
    let auth_inside = h.hash_offset.saturating_add(h.hash_size) <= h.auth_block_size
        && h.signature_offset.saturating_add(h.signature_size) <= h.auth_block_size;
    let auth_ok = h.auth_block_size % AVB_BLOCK_ALIGNMENT == 0
        && h.auth_block_size >= auth_needed && auth_inside;
    if auth_ok {
        out.push(Issue::pass("authentication block is 64-byte aligned and bounds the hash/signature"));
    } else {
        out.push(Issue::fail("authentication block is not AOSP-conformant (alignment or bounds)"));
    }
    let aux_needed = h.descriptors_size
        .saturating_add(h.public_key_size)
        .saturating_add(h.public_key_metadata_size);
    let aux_inside = h.descriptors_offset.saturating_add(h.descriptors_size) <= h.aux_block_size
        && h.public_key_offset.saturating_add(h.public_key_size) <= h.aux_block_size
        && h.public_key_metadata_offset.saturating_add(h.public_key_metadata_size) <= h.aux_block_size;
    let aux_ok = h.aux_block_size % AVB_BLOCK_ALIGNMENT == 0
        && h.aux_block_size >= aux_needed && aux_inside;
    if aux_ok {
        out.push(Issue::pass("auxiliary block is 64-byte aligned and bounds descriptors/key material"));
    } else {
        out.push(Issue::fail("auxiliary block is not AOSP-conformant (alignment or bounds)"));
    }
    if abs_descriptors_offset(h).saturating_add(h.descriptors_size) <= img.data.len() as u64 {
        out.push(Issue::pass(format!("{} descriptors parsed", img.descriptors.len())));
    } else {
        out.push(Issue::fail("descriptor area extends past the image"));
    }

    out.push(Issue::pass(format!("rollback_index={} at location {} ({})", h.rollback_index, h.rollback_index_location, state)));
    if let Some(min) = opts.expected_min_rollback {
        if h.rollback_index < min {
            out.push(Issue::fail(format!("rollback_index {} < required {} (LOCKED bootloader rejects rollback)", h.rollback_index, min)));
        } else {
            out.push(Issue::pass("rollback index is not stale"));
        }
    } else {
        out.push(Issue::warn("expected minimum rollback index is TODO(verify) in the profile"));
    }

    if h.flags & AVB_FLAG_VERIFICATION_DISABLED != 0 {
        out.push(Issue::fail(format!("[{}] VERIFICATION_DISABLED: a LOCKED bootloader rejects this image", state)));
        out.push(Issue::warn("[UNLOCKED] verification-disabled images boot with an orange-state warning only"));
    }
    if h.flags & AVB_FLAG_HASHTREE_DISABLED != 0 {
        out.push(Issue::warn("HASHTREE_DISABLED: dm-verity is off; a locked device shows a warning, an unlocked one does not"));
    }

    // vbmeta self-hash.
    match computed_vbmeta_hash(img) {
        None => out.push(Issue::fail("cannot recompute the vbmeta hash (offsets are out of range)")),
        Some(computed) => {
            let hs = abs_hash_offset(h) as usize;
            let he = hs.saturating_add(h.hash_size as usize);
            if hs > img.data.len() || he > img.data.len() {
                out.push(Issue::fail("stored hash region is outside the image"));
            } else if img.data[hs..he] != computed[..] {
                out.push(Issue::fail(format!("[{}] vbmeta hash MISMATCH: the image was modified after signing", state)));
                out.push(Issue::warn("[UNLOCKED] an unlocked bootloader would only warn about this modification"));
            } else {
                out.push(Issue::pass("vbmeta hash matches the recomputed digest"));
            }
        }
    }

    // Signature verification.
    if h.algorithm_type == AVB_ALGORITHM_TYPE_NONE {
        out.push(Issue::warn("algorithm_type NONE: no signature present; TODO(verify) with a real vbmeta.img"));
    } else {
        let key_blob: Option<Vec<u8>> = match &opts.key_path {
            Some(p) => fs::read(p).ok(),
            None if h.public_key_size > 0 => {
                let s = abs_public_key_offset(h) as usize;
                let e = s.saturating_add(h.public_key_size as usize);
                if e <= img.data.len() { Some(img.data[s..e].to_vec()) } else { None }
            }
            None => None,
        };
        match key_blob {
            None => out.push(Issue::warn("no AVB public key supplied; signature verification is UNSUPPORTED/TODO(verify)")),
            Some(k) => match verify_signature(img, &k) {
                Ok(()) => out.push(Issue::pass(format!("RSA signature verified ({})", algorithm_name(h.algorithm_type)))),
                Err(e) => {
                    out.push(Issue::fail(format!("[{}] signature verification failed: {}", state, e)));
                    out.push(Issue::warn("[UNLOCKED] an unlocked bootloader would only warn about a bad signature"));
                }
            },
        }
    }

    // Hash descriptors against a supplied partition image.
    for d in &img.descriptors {
        if let AvbDescriptor::Hash { partition_name, image_size, hash_algorithm, salt, root_digest, .. } = d {
            match &opts.partition_image {
                None => out.push(Issue::warn(format!("hash descriptor for {} has no partition image to check; TODO(verify)", partition_name))),
                Some(p) => match fs::read(p) {
                    Err(e) => out.push(Issue::fail(format!("reading {}: {}", p.display(), e))),
                    Ok(image) => {
                        if image.len() as u64 != *image_size {
                            out.push(Issue::fail(format!("{} image size 0x{:x} != descriptor image_size 0x{:x}", partition_name, image.len(), image_size)));
                        }
                        match digest_of(hash_algorithm, &[salt, &image]) {
                            None => out.push(Issue::warn(format!("unsupported hash algorithm {:?}; TODO(verify)", hash_algorithm))),
                            Some(digest) if digest == *root_digest => out.push(Issue::pass(format!("{} root digest matches", partition_name))),
                            Some(_) => {
                                out.push(Issue::fail(format!("[{}] {} root digest MISMATCH: partition content was modified", state, partition_name)));
                                out.push(Issue::warn("[UNLOCKED] an unlocked bootloader would only warn about this modification"));
                            }
                        }
                    }
                },
            }
        }
    }

    for w in &img.warnings { out.push(Issue::warn(format!("parser: {}", w))); }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use byteorder::WriteBytesExt;

    /// Build a minimal, AOSP-spec-conformant vbmeta image with one hash
    /// descriptor and algorithm_type NONE (no signature). Offsets are
    /// block-relative and both data blocks are 64-byte aligned.
    fn build_vbmeta(image: &[u8], tamper_hash: bool) -> Vec<u8> {
        let salt = vec![0x11u8; 32];
        let alg = b"sha256\0";
        let mut hasher = Sha256::new();
        hasher.update(&salt);
        hasher.update(image);
        let root = hasher.finalize().to_vec();
        let name = b"system";
        let mut desc = Vec::new();
        desc.write_u64::<BigEndian>(image.len() as u64).unwrap();
        desc.extend_from_slice(&fixed::<32>(alg));
        desc.write_u32::<BigEndian>(name.len() as u32).unwrap();
        desc.write_u32::<BigEndian>(salt.len() as u32).unwrap();
        desc.write_u32::<BigEndian>(root.len() as u32).unwrap();
        desc.write_u32::<BigEndian>(0).unwrap();
        desc.extend_from_slice(&[0u8; 60]);
        desc.extend_from_slice(name);
        desc.extend_from_slice(&salt);
        desc.extend_from_slice(&root);
        let mut payload = Vec::new();
        payload.write_u64::<BigEndian>(AVB_DESCRIPTOR_TAG_HASH).unwrap();
        payload.write_u64::<BigEndian>(desc.len() as u64).unwrap();
        payload.extend_from_slice(&desc);
        while payload.len() % 8 != 0 { payload.push(0); }

        let hash_size = 32u64;
        let auth_block_size = 64u64;
        let aux_block_size = align_up_64(payload.len() as u64);
        let aux_pad = aux_block_size - payload.len() as u64;
        let mut header = vec![0u8; AVB_VBMETA_HEADER_SIZE];
        header[0..4].copy_from_slice(AVB_MAGIC);
        {
            let mut c = Cursor::new(&mut header[4..]);
            c.write_u32::<BigEndian>(1).unwrap(); // required major
            c.write_u32::<BigEndian>(0).unwrap(); // required minor
            c.write_u64::<BigEndian>(auth_block_size).unwrap();
            c.write_u64::<BigEndian>(aux_block_size).unwrap();
            c.write_u32::<BigEndian>(AVB_ALGORITHM_TYPE_NONE).unwrap();
            c.write_u64::<BigEndian>(0).unwrap(); // hash_offset, relative to auth block
            c.write_u64::<BigEndian>(hash_size).unwrap();
            c.write_u64::<BigEndian>(0).unwrap(); // signature_offset
            c.write_u64::<BigEndian>(0).unwrap(); // signature_size
            c.write_u64::<BigEndian>(0).unwrap(); // public_key_offset
            c.write_u64::<BigEndian>(0).unwrap(); // public_key_size
            c.write_u64::<BigEndian>(0).unwrap(); // public_key_metadata_offset
            c.write_u64::<BigEndian>(0).unwrap(); // public_key_metadata_size
            c.write_u64::<BigEndian>(0).unwrap(); // descriptors_offset, relative to aux block
            c.write_u64::<BigEndian>(payload.len() as u64).unwrap();
            c.write_u64::<BigEndian>(1).unwrap(); // rollback index
            c.write_u32::<BigEndian>(0).unwrap(); // flags
            c.write_u32::<BigEndian>(0).unwrap(); // rollback location
        }
        let rel = b"selene-vm-test";
        header[128..128 + rel.len()].copy_from_slice(rel);

        let mut scratch = header.clone();
        scratch.extend_from_slice(&vec![0u8; auth_block_size as usize]);
        scratch.extend_from_slice(&payload);
        scratch.extend_from_slice(&vec![0u8; aux_pad as usize]);
        let hash = Sha256::digest(&scratch).to_vec();
        let mut out = header;
        out.extend_from_slice(&hash);
        out.extend_from_slice(&vec![0u8; (auth_block_size - hash_size) as usize]);
        out.extend_from_slice(&payload);
        out.extend_from_slice(&vec![0u8; aux_pad as usize]);
        if tamper_hash {
            out[AVB_VBMETA_HEADER_SIZE] ^= 0xff;
        }
        out
    }

    #[test]
    fn parses_and_inspects_a_vbmeta_image() {
        let img_data = vec![0xabu8; 4096];
        let vb = build_vbmeta(&img_data, false);
        let img = parse_vbmeta(&vb).unwrap();
        assert_eq!(img.descriptors.len(), 1);
        assert_eq!(img.header.rollback_index, 1);
        let text = inspect_text(&img);
        assert!(text.contains("algorithm_type: 0 (NONE)"));
        assert!(text.contains("HASH name=system"));
        assert!(text.contains("flags: 0x0 (none)"));
    }

    #[test]
    fn tampered_vbmeta_hash_fails_with_the_right_reason() {
        let vb = build_vbmeta(&vec![0u8; 4096], true);
        let img = parse_vbmeta(&vb).unwrap();
        let issues = verify(&img, &VerifyOptions::default());
        assert!(issues.iter().any(|i| i.severity == Severity::Fail && i.message.contains("vbmeta hash MISMATCH")));
        assert!(issues.iter().any(|i| i.severity == Severity::Warn && i.message.contains("only warn")));
    }

    #[test]
    fn broken_hash_descriptor_fails_when_partition_image_is_supplied() {
        let dir = tempfile::tempdir().unwrap();
        let image_path = dir.path().join("system.img");
        let good = vec![0x5au8; 4096];
        fs::write(&image_path, &good).unwrap();
        let vb = build_vbmeta(&good, false);
        let img = parse_vbmeta(&vb).unwrap();
        let mut opts = VerifyOptions::default();
        opts.partition_image = Some(image_path.clone());
        let issues = verify(&img, &opts);
        assert!(issues.iter().any(|i| i.severity == Severity::Pass && i.message.contains("root digest matches")));

        fs::write(&image_path, vec![0x00u8; 4096]).unwrap();
        let issues = verify(&img, &opts);
        assert!(issues.iter().any(|i| i.severity == Severity::Fail && i.message.contains("root digest MISMATCH")));
    }

    #[test]
    fn oversized_vbmeta_is_rejected_against_the_exact_partition_size() {
        let img = parse_vbmeta(&build_vbmeta(&vec![0u8; 16], false)).unwrap();
        let mut opts = VerifyOptions::default();
        opts.vbmeta_partition_size_bytes = 16;
        assert!(verify(&img, &opts).iter().any(|i| i.severity == Severity::Fail && i.message.contains("exceeds partition")));
    }

    #[test]
    fn avb_footer_round_trips() {
        let mut tail = vec![0u8; AVB_FOOTER_SIZE];
        tail[0..4].copy_from_slice(AVB_FOOTER_MAGIC);
        let mut c = Cursor::new(&mut tail[4..]);
        c.write_u32::<BigEndian>(1).unwrap();
        c.write_u32::<BigEndian>(0).unwrap();
        c.write_u64::<BigEndian>(0x1000).unwrap();
        c.write_u64::<BigEndian>(0x2000).unwrap();
        c.write_u64::<BigEndian>(0x8000).unwrap();
        let mut whole = vec![0u8; 100];
        whole.extend_from_slice(&tail);
        let f = parse_footer(&whole).unwrap();
        assert_eq!(f.original_image_size, 0x1000);
        assert_eq!(f.vbmeta_size, 0x8000);
        assert!(parse_footer(&vec![0u8; 64]).is_none());
    }

    #[test]
    fn verification_disabled_flag_explains_locked_vs_unlocked() {
        let mut vb = build_vbmeta(&vec![0u8; 16], false);
        // flags field at offset 120
        vb[120..124].copy_from_slice(&AVB_FLAG_VERIFICATION_DISABLED.to_be_bytes());
        // Recompute the stored hash so the only failure is the flag.
        let img0 = parse_vbmeta(&vb).unwrap();
        let hs = abs_hash_offset(&img0.header) as usize;
        let he = hs + img0.header.hash_size as usize;
        let recomputed = computed_vbmeta_hash(&img0).unwrap();
        let mut fixed = vb.clone();
        fixed[hs..he].copy_from_slice(&recomputed);
        let img = parse_vbmeta(&fixed).unwrap();
        let issues = verify(&img, &VerifyOptions::default());
        assert!(issues.iter().any(|i| i.severity == Severity::Fail && i.message.contains("LOCKED")));
        assert!(issues.iter().any(|i| i.message.contains("orange-state")));
    }
}
