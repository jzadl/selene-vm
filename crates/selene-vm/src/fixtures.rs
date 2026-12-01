//! Synthetic build-output generator for offline tests.
//!
//! Fidelity: STUB. These images are spec-conformant so the Phase 1 validators
//! can be exercised without a phone, stock firmware, or a real ROM build. They
//! are explicitly NOT hardware facts and must never be flashed to a real device.

use anyhow::{Context, Result};
use byteorder::{BigEndian, LittleEndian, WriteBytesExt};
use selene_profile::Profile;
use selene_avb::AVB_BLOCK_ALIGNMENT;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

const PAGE: u32 = 4096;

fn align_up(v: u64, a: u64) -> u64 { ((v + a - 1) / a) * a }

pub fn make_boot_v0(kernel: &[u8], ramdisk: &[u8], cmdline: &str) -> Vec<u8> {
    let mut h = vec![0u8; 1632];
    h[0..8].copy_from_slice(b"ANDROID!");
    {
        let mut c = Cursor::new(&mut h[8..48]);
        c.write_u32::<LittleEndian>(kernel.len() as u32).unwrap();
        c.write_u32::<LittleEndian>(0x4008_0000).unwrap();
        c.write_u32::<LittleEndian>(ramdisk.len() as u32).unwrap();
        c.write_u32::<LittleEndian>(0x4400_0000).unwrap();
        c.write_u32::<LittleEndian>(0).unwrap();
        c.write_u32::<LittleEndian>(0).unwrap();
        c.write_u32::<LittleEndian>(0x4000_0100).unwrap();
        c.write_u32::<LittleEndian>(PAGE).unwrap();
        c.write_u32::<LittleEndian>(0).unwrap(); // header_version
        // OS 13.0.0, patch 2026-11
        c.write_u32::<LittleEndian>(((13u32 << 14) << 11) | ((26u32 << 4) | 11)).unwrap();
    }
    let name = b"selene-vm";
    h[48..48 + name.len()].copy_from_slice(name);
    let cl = cmdline.as_bytes();
    h[64..64 + cl.len()].copy_from_slice(cl);
    let digest = Sha256::digest(kernel);
    h[576..608].copy_from_slice(&digest);
    let koff = align_up(1632, PAGE as u64) as usize;
    let roff = align_up((koff + kernel.len()) as u64, PAGE as u64) as usize;
    let mut out = vec![0u8; roff + ramdisk.len()];
    out[..h.len()].copy_from_slice(&h);
    out[koff..koff + kernel.len()].copy_from_slice(kernel);
    out[roff..roff + ramdisk.len()].copy_from_slice(ramdisk);
    out
}

pub fn make_dtbo() -> Vec<u8> {
    let dtb = vec![0xd0, 0x0d, 0xfe, 0xed, 0, 0, 0, 8];
    let dt_offset = 24u32 + 32;
    let total = dt_offset + dtb.len() as u32;
    let mut out = vec![0u8; total as usize];
    {
        let mut c = Cursor::new(&mut out[0..24]);
        c.write_u32::<BigEndian>(0xd7b7_ab1e).unwrap();
        c.write_u32::<BigEndian>(total).unwrap();
        c.write_u32::<BigEndian>(24).unwrap();
        c.write_u32::<BigEndian>(2048).unwrap();
        c.write_u32::<BigEndian>(0).unwrap();
        c.write_u32::<BigEndian>(1).unwrap();
    }
    {
        let mut c = Cursor::new(&mut out[24..56]);
        c.write_u32::<BigEndian>(dtb.len() as u32).unwrap();
        c.write_u32::<BigEndian>(dt_offset).unwrap();
        c.write_u32::<BigEndian>(0).unwrap();
        c.write_u32::<BigEndian>(0).unwrap();
        for _ in 0..4 { c.write_u32::<BigEndian>(0).unwrap(); }
    }
    out[dt_offset as usize..].copy_from_slice(&dtb);
    out
}

/// Minimal AOSP-spec-conformant vbmeta with one hash descriptor for `system`.
///
/// Layout: 256-byte header, 64-byte-aligned authentication block (hash at
/// block offset 0), 64-byte-aligned auxiliary block (descriptors at block
/// offset 0). Header offsets are block-relative, not absolute file offsets.
/// Source: LineageOS/android_external_avb `libavb/avb_vbmeta_image.h`,
/// ref `lineage-21.0` (mirror of AOSP `platform_external_avb`).
pub fn make_vbmeta(image: &[u8]) -> Vec<u8> {
    let salt = vec![0x11u8; 32];
    let mut hasher = Sha256::new();
    hasher.update(&salt);
    hasher.update(image);
    let root = hasher.finalize().to_vec();
    let name = b"system";
    let mut desc = Vec::new();
    desc.write_u64::<BigEndian>(image.len() as u64).unwrap();
    desc.extend_from_slice(&{
        let mut a = [0u8; 32];
        a[..6].copy_from_slice(b"sha256");
        a
    });
    desc.write_u32::<BigEndian>(name.len() as u32).unwrap();
    desc.write_u32::<BigEndian>(salt.len() as u32).unwrap();
    desc.write_u32::<BigEndian>(root.len() as u32).unwrap();
    desc.write_u32::<BigEndian>(0).unwrap();
    desc.extend_from_slice(&[0u8; 60]);
    desc.extend_from_slice(name);
    desc.extend_from_slice(&salt);
    desc.extend_from_slice(&root);
    let mut payload = Vec::new();
    payload.write_u64::<BigEndian>(2).unwrap(); // AVB_DESCRIPTOR_TAG_HASH
    payload.write_u64::<BigEndian>(desc.len() as u64).unwrap();
    payload.extend_from_slice(&desc);
    while payload.len() % 8 != 0 { payload.push(0); }

    let hash_size = 32u64;
    let auth_block_size = 64u64;
    let aux_block_size = align_up(payload.len() as u64, AVB_BLOCK_ALIGNMENT);
    let aux_pad = aux_block_size - payload.len() as u64;
    let mut header = vec![0u8; 256];
    header[0..4].copy_from_slice(b"AVB0");
    {
        let mut c = Cursor::new(&mut header[4..]);
        c.write_u32::<BigEndian>(1).unwrap();
        c.write_u32::<BigEndian>(0).unwrap();
        c.write_u64::<BigEndian>(auth_block_size).unwrap();
        c.write_u64::<BigEndian>(aux_block_size).unwrap();
        c.write_u32::<BigEndian>(0).unwrap(); // algorithm NONE
        c.write_u64::<BigEndian>(0).unwrap(); // hash_offset (auth block relative)
        c.write_u64::<BigEndian>(hash_size).unwrap();
        c.write_u64::<BigEndian>(0).unwrap(); // signature_offset
        c.write_u64::<BigEndian>(0).unwrap(); // signature_size
        c.write_u64::<BigEndian>(0).unwrap(); // public_key_offset
        c.write_u64::<BigEndian>(0).unwrap(); // public_key_size
        c.write_u64::<BigEndian>(0).unwrap(); // public_key_metadata_offset
        c.write_u64::<BigEndian>(0).unwrap(); // public_key_metadata_size
        c.write_u64::<BigEndian>(0).unwrap(); // descriptors_offset (aux block relative)
        c.write_u64::<BigEndian>(payload.len() as u64).unwrap();
        c.write_u64::<BigEndian>(1).unwrap(); // rollback_index
        c.write_u32::<BigEndian>(0).unwrap(); // flags
        c.write_u32::<BigEndian>(0).unwrap(); // rollback_index_location
    }
    let rel = b"selene-vm synthetic";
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
    out
}

/// Write a complete synthetic Android build output directory.
pub fn make_build(dir: &Path, _profile: &Profile) -> Result<Vec<PathBuf>> {
    fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let mut written = Vec::new();
    let put = |name: &str, data: &[u8]| -> Result<PathBuf> {
        let p = dir.join(name);
        fs::write(&p, data)?;
        Ok(p)
    };

    let system = vec![0xa5u8; 2 * 1024 * 1024];
    let vendor = vec![0x5au8; 1024 * 1024];
    written.push(put("system.img", &system)?);
    written.push(put("vendor.img", &vendor)?);
    written.push(put("boot.img", &make_boot_v0(&vec![0x7fu8; 4096], &[0x1f, 0x8b, 0x08, 0], "console=tty0 androidboot.slot_suffix=_a"))?);
    written.push(put("dtbo.img", &make_dtbo())?);
    let vb = make_vbmeta(&system);
    written.push(put("vbmeta.img", &vb)?);
    written.push(put("vbmeta_system.img", &vb)?);
    written.push(put("vbmeta_vendor.img", &vb)?);
    written.push(put("userdata.img", &vec![0x33u8; 1024 * 1024])?);
    written.push(put("lk.img", &vec![0x4cu8; 8192])?);
    written.push(put("logo.bin", &vec![0x00u8; 8192])?);
    written.push(put("preloader.bin", &vec![0x50u8; 8192])?);

    // A small, sparse super.img. The real partition is 0x220000000 (EXACT);
    // this synthetic stand-in is explicitly STUB data.
    let logical = vec![
        ("system".to_string(), dir.join("system.img")),
        ("vendor".to_string(), dir.join("vendor.img")),
    ];
    let super_path = dir.join("super.img");
    selene_super::pack_super(&super_path, &logical, 32 * 1024 * 1024, 0)?;
    written.push(super_path);

    written.push(put("README.txt", b"Synthetic selene-vm test build output (STUB fidelity). Do not flash to a real device.\n")?);
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_images_are_valid() {
        let boot = make_boot_v0(&vec![1u8; 16], &[0x1f, 0x8b], "console=tty0");
        assert!(selene_bootimg::parse_auto(&boot).is_ok());
        let dtbo = make_dtbo();
        assert_eq!(selene_bootimg::parse_auto(&dtbo).unwrap().dt_entries.len(), 1);
        let system = vec![0x42u8; 4096];
        let vb = make_vbmeta(&system);
        let img = selene_avb::parse_vbmeta(&vb).unwrap();
        assert_eq!(img.descriptors.len(), 1);
        let issues = selene_avb::verify(&img, &selene_avb::VerifyOptions::default());
        assert!(!issues.iter().any(|i| i.severity == selene_avb::Severity::Fail && i.message.contains("hash MISMATCH")));
    }
}
