//! State directory layout for one virtual selene device.
//!
//! ~/.selene-vm/devices/<name>/
//!   device.toml          (profile copy plus user overrides; written by CLI)
//!   disk.base.img        (pristine factory image, user area)
//!   disk.overlay.img     (all writes land here)
//!   emmc-boot1.img       (preloader / preloader_a, DERIVED mapping)
//!   emmc-boot2.img       (preloader_b, DERIVED mapping)
//!   nvram/  logs/  snapshots/
//!
//! qmp.sock and serial.log belong to Phase 3 and are not created here.

use crate::*;
use anyhow::{bail, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};

pub struct DeviceImages {
    pub dir: PathBuf,
    pub base_path: PathBuf,
    pub overlay_path: PathBuf,
    pub boot1_path: PathBuf,
    pub boot2_path: PathBuf,
    pub device_toml_path: PathBuf,
    pub snapshots_dir: PathBuf,
    pub nvram_dir: PathBuf,
    pub logs_dir: PathBuf,
    overlay: Overlay,
    boot1: RawImage,
    boot2: RawImage,
}

fn paths(dir: &Path) -> (PathBuf, PathBuf, PathBuf, PathBuf, PathBuf, PathBuf, PathBuf, PathBuf) {
    (
        dir.join("disk.base.img"),
        dir.join("disk.overlay.img"),
        dir.join("emmc-boot1.img"),
        dir.join("emmc-boot2.img"),
        dir.join("device.toml"),
        dir.join("snapshots"),
        dir.join("nvram"),
        dir.join("logs"),
    )
}

fn safe_snapshot_name(name: &str) -> Result<()> {
    if name.is_empty() || name.contains('/') || name.contains('\\') || name == "." || name == ".." {
        bail!("invalid snapshot name {:?}", name);
    }
    Ok(())
}

impl DeviceImages {
    pub fn create(dir: &Path, disk_size: u64, boot1_size: u64, boot2_size: u64, block_size: u64) -> Result<Self> {
        fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        let (base, overlay, boot1, boot2, dev, snaps, nvram, logs) = paths(dir);
        fs::create_dir_all(&snaps)?;
        fs::create_dir_all(&nvram)?;
        fs::create_dir_all(&logs)?;
        let ov = Overlay::create(&base, &overlay, disk_size, block_size)?;
        let b1 = RawImage::create(&boot1, boot1_size)?;
        let b2 = RawImage::create(&boot2, boot2_size)?;
        Ok(DeviceImages {
            dir: dir.to_path_buf(),
            base_path: base,
            overlay_path: overlay,
            boot1_path: boot1,
            boot2_path: boot2,
            device_toml_path: dev,
            snapshots_dir: snaps,
            nvram_dir: nvram,
            logs_dir: logs,
            overlay: ov,
            boot1: b1,
            boot2: b2,
        })
    }

    pub fn open(dir: &Path) -> Result<Self> {
        if !dir.is_dir() {
            bail!("virtual device {} does not exist", dir.display());
        }
        let (base, overlay, boot1, boot2, dev, snaps, nvram, logs) = paths(dir);
        let ov = Overlay::open(&base, &overlay)?;
        let b1 = RawImage::open(&boot1)?;
        let b2 = RawImage::open(&boot2)?;
        Ok(DeviceImages {
            dir: dir.to_path_buf(),
            base_path: base,
            overlay_path: overlay,
            boot1_path: boot1,
            boot2_path: boot2,
            device_toml_path: dev,
            snapshots_dir: snaps,
            nvram_dir: nvram,
            logs_dir: logs,
            overlay: ov,
            boot1: b1,
            boot2: b2,
        })
    }

    pub fn status(&self) -> OverlayStatus {
        self.overlay.status()
    }

    /// Write a raw (or already expanded sparse) image into a user-area
    /// partition. `size` is the partition size from the profile, so an
    /// oversized image fails before any byte is written.
    pub fn write_user_partition(&mut self, offset: u64, size: u64, data: &[u8]) -> Result<()> {
        if data.len() as u64 > size {
            bail!(
                "image size 0x{:x} exceeds partition size 0x{:x}",
                data.len(),
                size
            );
        }
        self.overlay.write_at(offset, data)?;
        Ok(())
    }

    pub fn write_boot_partition(
        &mut self,
        backing_file: &str,
        offset: u64,
        size: u64,
        data: &[u8],
    ) -> Result<()> {
        if data.len() as u64 > size {
            bail!("image size 0x{:x} exceeds eMMC boot partition size 0x{:x}", data.len(), size);
        }
        let dev: &mut RawImage = match backing_file {
            "emmc-boot1.img" => &mut self.boot1,
            "emmc-boot2.img" => &mut self.boot2,
            other => bail!("unknown eMMC boot backing file {:?}", other),
        };
        dev.write_at(offset, data)?;
        Ok(())
    }

    pub fn wipe_user_partition(&mut self, offset: u64, size: u64) -> Result<()> {
        self.erase_user_partition(offset, size, 0)
    }

    /// Fastboot-style erase with an explicit fill byte. Chunked so a large
    /// userdata partition does not require an equally large allocation.
    pub fn erase_user_partition(&mut self, offset: u64, size: u64, fill: u8) -> Result<()> {
        let chunk = vec![fill; WIPE_CHUNK_SIZE];
        let mut pos = 0u64;
        while pos < size {
            let n = (size - pos).min(chunk.len() as u64) as usize;
            self.overlay.write_at(offset + pos, &chunk[..n])?;
            pos += n as u64;
        }
        Ok(())
    }

    pub fn erase_boot_partition(
        &mut self,
        backing_file: &str,
        offset: u64,
        size: u64,
        fill: u8,
    ) -> Result<()> {
        let dev: &mut RawImage = match backing_file {
            "emmc-boot1.img" => &mut self.boot1,
            "emmc-boot2.img" => &mut self.boot2,
            other => bail!("unknown eMMC boot backing file {:?}", other),
        };
        let chunk = vec![fill; WIPE_CHUNK_SIZE];
        let mut pos = 0u64;
        while pos < size {
            let n = (size - pos).min(chunk.len() as u64) as usize;
            dev.write_at(offset + pos, &chunk[..n])?;
            pos += n as u64;
        }
        Ok(())
    }

    pub fn read_user_partition(&mut self, offset: u64, len: usize) -> Result<Vec<u8>> {
        let mut buf = vec![0u8; len];
        self.overlay.read_at(offset, &mut buf)?;
        Ok(buf)
    }

    pub fn snapshot(&mut self, name: &str) -> Result<PathBuf> {
        safe_snapshot_name(name)?;
        self.overlay.sync()?;
        let dest = self.snapshots_dir.join(name);
        fs::create_dir_all(&dest)?;
        copy_overlay(&self.overlay_path, &dest.join("disk.overlay.img"))?;
        fs::copy(&self.boot1_path, dest.join("emmc-boot1.img"))?;
        fs::copy(&self.boot2_path, dest.join("emmc-boot2.img"))?;
        if self.device_toml_path.exists() {
            fs::copy(&self.device_toml_path, dest.join("device.toml"))?;
        }
        Ok(dest)
    }

    pub fn restore(&mut self, name: &str) -> Result<()> {
        safe_snapshot_name(name)?;
        let src = self.snapshots_dir.join(name);
        let snap_overlay = src.join("disk.overlay.img");
        if !snap_overlay.exists() {
            bail!("snapshot {:?} has no disk.overlay.img", name);
        }
        // Drop stale handles before replacing files.
        copy_overlay(&snap_overlay, &self.overlay_path)?;
        fs::copy(src.join("emmc-boot1.img"), &self.boot1_path)?;
        fs::copy(src.join("emmc-boot2.img"), &self.boot2_path)?;
        self.overlay = Overlay::open(&self.base_path, &self.overlay_path)?;
        self.boot1 = RawImage::open(&self.boot1_path)?;
        self.boot2 = RawImage::open(&self.boot2_path)?;
        Ok(())
    }

    pub fn list_snapshots(&self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        if !self.snapshots_dir.exists() {
            return Ok(out);
        }
        for e in fs::read_dir(&self.snapshots_dir)? {
            let e = e?;
            if e.file_type()?.is_dir() {
                out.push(e.file_name().to_string_lossy().to_string());
            }
        }
        out.sort();
        Ok(out)
    }

    pub fn commit(&mut self) -> Result<u64> {
        self.overlay.commit()
    }

    pub fn discard(&mut self) -> Result<()> {
        self.overlay.discard()
    }

    /// Export a flattened raw disk image merging `disk.base.img` with all
    /// dirty blocks from `disk.overlay.img` for QEMU `-drive`.
    pub fn export_boot_disk(&mut self, dst: &Path) -> Result<u64> {
        self.overlay.export_raw(dst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_device() -> (tempfile::TempDir, DeviceImages) {
        let dir = tempfile::tempdir().unwrap();
        let dev = DeviceImages::create(dir.path(), 8 * 1024 * 1024, 0x100000, 0x80000, 4096).unwrap();
        (dir, dev)
    }

    #[test]
    fn snapshot_wipe_restore_returns_userdata() {
        let (_d, mut dev) = make_device();
        let marker = b"USERDATA-CONTENT";
        dev.write_user_partition(0x2000, 0x100000, marker).unwrap();
        assert_eq!(dev.read_user_partition(0x2000, marker.len()).unwrap(), marker);
        let snap = dev.snapshot("before-wipe").unwrap();
        assert!(snap.join("disk.overlay.img").exists());
        dev.wipe_user_partition(0x2000, marker.len() as u64).unwrap();
        assert_eq!(dev.read_user_partition(0x2000, marker.len()).unwrap(), vec![0u8; marker.len()]);
        dev.restore("before-wipe").unwrap();
        assert_eq!(dev.read_user_partition(0x2000, marker.len()).unwrap(), marker);
        assert!(dev.list_snapshots().unwrap().contains(&"before-wipe".to_string()));
    }

    #[test]
    fn fastboot_style_erase_uses_requested_fill_byte() {
        let (_d, mut dev) = make_device();
        dev.write_user_partition(0x3000, 3, b"OLD").unwrap();
        dev.write_user_partition(0x4000, 4, b"KEEP").unwrap();
        dev.erase_user_partition(0x3000, 0x10, 0xff).unwrap();
        assert_eq!(dev.read_user_partition(0x3000, 4).unwrap(), vec![0xff; 4]);
        assert_eq!(dev.read_user_partition(0x4000, 4).unwrap(), b"KEEP".to_vec());
    }

    #[test]
    fn base_image_stays_pristine_after_writes() {
        let (_d, mut dev) = make_device();
        dev.write_user_partition(0, 0x1000, b"DIRTY").unwrap();
        let mut base = RawImage::open(&dev.base_path).unwrap();
        let mut b = vec![0u8; 5];
        base.read_at(0, &mut b).unwrap();
        assert_eq!(b, vec![0u8; 5]);
    }

    #[test]
    fn oversized_image_is_rejected() {
        let (_d, mut dev) = make_device();
        let data = vec![0u8; 0x2000];
        assert!(dev.write_user_partition(0, 0x1000, &data).is_err());
    }

    #[test]
    fn boot_partition_mapping_is_honored() {
        let (_d, mut dev) = make_device();
        dev.write_boot_partition("emmc-boot1.img", 0x80000, 0x80000, b"PRELOADER_A").unwrap();
        dev.write_boot_partition("emmc-boot2.img", 0, 0x80000, b"PRELOADER_B").unwrap();
        let mut b1 = RawImage::open(&dev.boot1_path).unwrap();
        let mut buf = vec![0u8; 11];
        b1.read_at(0x80000, &mut buf).unwrap();
        assert_eq!(&buf, b"PRELOADER_A");
        let mut b2 = RawImage::open(&dev.boot2_path).unwrap();
        b2.read_at(0, &mut buf).unwrap();
        assert_eq!(&buf, b"PRELOADER_B");
    }

    #[test]
    fn snapshot_name_cannot_escape_the_directory() {
        let (_d, mut dev) = make_device();
        assert!(dev.snapshot("../escape").is_err());
        assert!(dev.restore("a/b").is_err());
    }
}
