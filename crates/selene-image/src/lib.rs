//! `selene-image`: raw images, Android sparse images, and a copy-on-write
//! overlay so a base (factory) disk image is never modified.
//!
//! Fidelity: FAITHFUL. The overlay is a host-side implementation detail; the
//! observable behavior (writes land in an overlay, base stays pristine,
//! snapshots rewind state) matches the requirement. Sparse image handling
//! follows the public Android sparse format.

pub mod device;
pub mod sparse;

pub use device::DeviceImages;
pub use sparse::{SparseChunk, SparseHeader, SparseImage};

use anyhow::{Context, Result};
use byteorder::{LittleEndian, ReadBytesExt, WriteBytesExt};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const OVERLAY_MAGIC: &[u8; 16] = b"SELENE-OV-1\0\0\0\0\0";
pub const OVERLAY_HEADER_SIZE: u64 = 64;
pub const DEFAULT_BLOCK_SIZE: u64 = 4096;
/// Writes larger than this are streamed in chunks by the CLI.
pub const WIPE_CHUNK_SIZE: usize = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error("range 0x{offset:x}+0x{len:x} exceeds image size 0x{size:x}")]
    OutOfRange { offset: u64, len: u64, size: u64 },
    #[error("bad overlay magic in {0}")]
    BadOverlayMagic(String),
    #[error("overlay header mismatch in {0}: {1}")]
    HeaderMismatch(String, String),
}

pub trait BlockDevice {
    fn len(&self) -> u64;
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<()>;
    fn write_at(&mut self, offset: u64, buf: &[u8]) -> Result<()>;
}

/// A plain, sparse-on-disk raw image. `create` uses `set_len` so a 116 GiB
/// virtual eMMC costs almost nothing on the host filesystem.
pub struct RawImage {
    pub path: PathBuf,
    file: File,
    len: u64,
}

impl RawImage {
    pub fn create(path: &Path, len: u64) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .with_context(|| format!("creating {}", path.display()))?;
        file.set_len(len)
            .with_context(|| format!("setting length of {}", path.display()))?;
        Ok(RawImage { path: path.to_path_buf(), file, len })
    }

    pub fn open(path: &Path) -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .with_context(|| format!("opening {}", path.display()))?;
        let len = file.metadata()?.len();
        Ok(RawImage { path: path.to_path_buf(), file, len })
    }
}

impl BlockDevice for RawImage {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<()> {
        check_range(offset, buf.len() as u64, self.len)?;
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read_exact(buf)?;
        Ok(())
    }

    fn write_at(&mut self, offset: u64, buf: &[u8]) -> Result<()> {
        check_range(offset, buf.len() as u64, self.len)?;
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.write_all(buf)?;
        Ok(())
    }
}

fn check_range(offset: u64, len: u64, size: u64) -> Result<()> {
    let end = offset
        .checked_add(len)
        .ok_or_else(|| ImageError::OutOfRange { offset, len, size })?;
    if end > size {
        return Err(ImageError::OutOfRange { offset, len, size }.into());
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlayHeader {
    pub magic: [u8; 16],
    pub block_size: u64,
    pub base_len: u64,
    pub bitmap_len: u64,
}

impl OverlayHeader {
    fn read_from<R: Read>(r: &mut R, path: &Path) -> Result<Self> {
        let mut magic = [0u8; 16];
        r.read_exact(&mut magic)?;
        if &magic != OVERLAY_MAGIC {
            return Err(ImageError::BadOverlayMagic(path.display().to_string()).into());
        }
        let block_size = r.read_u64::<LittleEndian>()?;
        let base_len = r.read_u64::<LittleEndian>()?;
        let bitmap_len = r.read_u64::<LittleEndian>()?;
        let mut reserved = [0u8; 24];
        r.read_exact(&mut reserved)?; // header totals 64 bytes; see write_to()
        if block_size == 0 || bitmap_len == 0 {
            return Err(ImageError::HeaderMismatch(
                path.display().to_string(),
                "zero block_size or bitmap_len".into(),
            )
            .into());
        }
        Ok(OverlayHeader { magic, block_size, base_len, bitmap_len })
    }

    fn write_to<W: Write>(&self, w: &mut W) -> Result<()> {
        w.write_all(OVERLAY_MAGIC)?;
        w.write_u64::<LittleEndian>(self.block_size)?;
        w.write_u64::<LittleEndian>(self.base_len)?;
        w.write_u64::<LittleEndian>(self.bitmap_len)?;
        w.write_all(&[0u8; 24])?; // reserved, header totals 64 bytes
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayStatus {
    pub block_size: u64,
    pub base_len: u64,
    pub num_blocks: u64,
    pub dirty_blocks: u64,
    pub bitmap_len: u64,
}

/// Block-level copy-on-write overlay.
///
/// File layout: 64-byte header, a bitmap with one bit per logical block, then
/// one physical block slot per logical block. Unwritten blocks are absent from
/// the bitmap and read through to the (read-only in normal use) base image.
pub struct Overlay {
    pub path: PathBuf,
    base: RawImage,
    file: File,
    header: OverlayHeader,
    bitmap: Vec<u8>,
}

fn num_blocks(base_len: u64, block_size: u64) -> u64 {
    (base_len + block_size - 1) / block_size
}

fn bitmap_len_for(num_blocks: u64) -> u64 {
    (num_blocks + 7) / 8
}

impl Overlay {
    pub fn create(base_path: &Path, overlay_path: &Path, base_len: u64, block_size: u64) -> Result<Self> {
        let base = if base_path.exists() {
            RawImage::open(base_path)?
        } else {
            RawImage::create(base_path, base_len)?
        };
        let blocks = num_blocks(base_len, block_size);
        let bitmap_len = bitmap_len_for(blocks);
        if let Some(parent) = overlay_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(overlay_path)
            .with_context(|| format!("creating overlay {}", overlay_path.display()))?;
        let header = OverlayHeader {
            magic: *OVERLAY_MAGIC,
            block_size,
            base_len,
            bitmap_len,
        };
        header.write_to(&mut file)?;
        file.write_all(&vec![0u8; bitmap_len as usize])?;
        file.set_len(OVERLAY_HEADER_SIZE + bitmap_len + blocks * block_size)?;
        file.sync_all()?;
        Ok(Overlay {
            path: overlay_path.to_path_buf(),
            base,
            file,
            header,
            bitmap: vec![0u8; bitmap_len as usize],
        })
    }

    pub fn open(base_path: &Path, overlay_path: &Path) -> Result<Self> {
        let base = RawImage::open(base_path)?;
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(overlay_path)
            .with_context(|| format!("opening overlay {}", overlay_path.display()))?;
        let header = OverlayHeader::read_from(&mut file, overlay_path)?;
        file.seek(SeekFrom::Start(OVERLAY_HEADER_SIZE))?;
        let mut bitmap = vec![0u8; header.bitmap_len as usize];
        file.read_exact(&mut bitmap)?;
        if header.base_len != base.len {
            return Err(ImageError::HeaderMismatch(
                overlay_path.display().to_string(),
                format!("base_len {} != base image length {}", header.base_len, base.len),
            )
            .into());
        }
        Ok(Overlay { path: overlay_path.to_path_buf(), base, file, header, bitmap })
    }

    fn data_offset(&self, index: u64) -> u64 {
        OVERLAY_HEADER_SIZE + self.header.bitmap_len + index * self.header.block_size
    }

    fn is_set(&self, index: u64) -> bool {
        let byte = (index / 8) as usize;
        if byte >= self.bitmap.len() {
            return false;
        }
        self.bitmap[byte] & (1 << (index % 8)) != 0
    }

    fn set_bit(&mut self, index: u64) -> Result<()> {
        let byte = (index / 8) as usize;
        if byte >= self.bitmap.len() {
            return Err(ImageError::OutOfRange {
                offset: index * self.header.block_size,
                len: self.header.block_size,
                size: self.header.base_len,
            }
            .into());
        }
        self.bitmap[byte] |= 1 << (index % 8);
        self.file.seek(SeekFrom::Start(OVERLAY_HEADER_SIZE + byte as u64))?;
        self.file.write_all(&[self.bitmap[byte]])?;
        Ok(())
    }

    /// Read one whole logical block. Missing base bytes are zero-filled so a
    /// partial write never corrupts the tail of a non-block-aligned image.
    fn read_block(&mut self, index: u64) -> Result<Vec<u8>> {
        let bs = self.header.block_size as usize;
        let mut block = vec![0u8; bs];
        if self.is_set(index) {
            self.file.seek(SeekFrom::Start(self.data_offset(index)))?;
            self.file.read_exact(&mut block)?;
        } else {
            let base_off = index * self.header.block_size;
            let avail = self
                .header
                .base_len
                .saturating_sub(base_off)
                .min(self.header.block_size) as usize;
            if avail > 0 {
                self.base.file.seek(SeekFrom::Start(base_off))?;
                self.base.file.read_exact(&mut block[..avail])?;
            }
        }
        Ok(block)
    }

    pub fn status(&self) -> OverlayStatus {
        let blocks = num_blocks(self.header.base_len, self.header.block_size);
        // Iterate bitmap bytes, not logical blocks: a 116 GiB device has tens
        // of millions of blocks and this must stay cheap.
        let dirty_blocks = self.bitmap.iter().map(|b| b.count_ones() as u64).sum::<u64>().min(blocks);
        OverlayStatus {
            block_size: self.header.block_size,
            base_len: self.header.base_len,
            num_blocks: blocks,
            dirty_blocks,
            bitmap_len: self.header.bitmap_len,
        }
    }

    /// Merge every dirty block into the base image, then clear the overlay.
    pub fn commit(&mut self) -> Result<u64> {
        let blocks = num_blocks(self.header.base_len, self.header.block_size);
        // Clone the bitmap: read_block() needs &mut self while we iterate it.
        let bitmap = self.bitmap.clone();
        let mut committed = 0u64;
        for (byte_index, byte) in bitmap.iter().enumerate() {
            if *byte == 0 { continue; }
            for bit in 0..8u64 {
                if byte & (1 << bit) == 0 { continue; }
                let index = byte_index as u64 * 8 + bit;
                if index >= blocks { break; }
                let block = self.read_block(index)?;
            let base_off = index * self.header.block_size;
            let avail = self
                .header
                .base_len
                .saturating_sub(base_off)
                .min(self.header.block_size) as usize;
                self.base.file.seek(SeekFrom::Start(base_off))?;
                self.base.file.write_all(&block[..avail])?;
                committed += 1;
            }
        }
        self.base.file.sync_all()?;
        self.discard()?;
        Ok(committed)
    }

    /// Drop all overlay writes, returning the virtual device to its base image.
    pub fn discard(&mut self) -> Result<()> {
        self.bitmap.fill(0);
        self.file.seek(SeekFrom::Start(OVERLAY_HEADER_SIZE))?;
        self.file.write_all(&self.bitmap)?;
        self.file.sync_all()?;
        Ok(())
    }

    pub fn sync(&mut self) -> Result<()> {
        self.file.sync_all()?;
        Ok(())
    }

    /// Materialize a QEMU-readable raw disk image combining `base` and every
    /// dirty block in the overlay without modifying `base`.
    pub fn export_raw(&mut self, dst: &Path) -> Result<u64> {
        self.sync()?;
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if dst.exists() {
            std::fs::remove_file(dst)?;
        }
        std::fs::copy(&self.base.path, dst)
            .with_context(|| format!("cloning base image {} to {}", self.base.path.display(), dst.display()))?;
        let mut out = OpenOptions::new()
            .read(true)
            .write(true)
            .open(dst)
            .with_context(|| format!("opening exported disk {}", dst.display()))?;
        let blocks = num_blocks(self.header.base_len, self.header.block_size);
        let bitmap = self.bitmap.clone();
        let mut written = 0u64;
        for (byte_index, byte) in bitmap.iter().enumerate() {
            if *byte == 0 {
                continue;
            }
            for bit in 0..8u64 {
                if byte & (1 << bit) == 0 {
                    continue;
                }
                let index = byte_index as u64 * 8 + bit;
                if index >= blocks {
                    break;
                }
                let block = self.read_block(index)?;
                let base_off = index * self.header.block_size;
                let avail = self
                    .header
                    .base_len
                    .saturating_sub(base_off)
                    .min(self.header.block_size) as usize;
                out.seek(SeekFrom::Start(base_off))?;
                out.write_all(&block[..avail])?;
                written += 1;
            }
        }
        out.sync_all()?;
        Ok(written)
    }
}

impl BlockDevice for Overlay {
    fn len(&self) -> u64 {
        self.header.base_len
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<()> {
        check_range(offset, buf.len() as u64, self.header.base_len)?;
        let bs = self.header.block_size as usize;
        let mut done = 0usize;
        while done < buf.len() {
            let pos = offset + done as u64;
            let index = pos / self.header.block_size;
            let within = (pos % self.header.block_size) as usize;
            let n = (bs - within).min(buf.len() - done);
            let block = self.read_block(index)?;
            buf[done..done + n].copy_from_slice(&block[within..within + n]);
            done += n;
        }
        Ok(())
    }

    fn write_at(&mut self, offset: u64, buf: &[u8]) -> Result<()> {
        check_range(offset, buf.len() as u64, self.header.base_len)?;
        let bs = self.header.block_size as usize;
        let mut done = 0usize;
        while done < buf.len() {
            let pos = offset + done as u64;
            let index = pos / self.header.block_size;
            let within = (pos % self.header.block_size) as usize;
            let n = (bs - within).min(buf.len() - done);
            let mut block = self.read_block(index)?;
            block[within..within + n].copy_from_slice(&buf[done..done + n]);
            self.file.seek(SeekFrom::Start(self.data_offset(index)))?;
            self.file.write_all(&block)?;
            self.set_bit(index)?;
            done += n;
        }
        Ok(())
    }
}

/// Sparse-aware copy of an overlay file. Only dirty blocks are written, so a
/// snapshot of a 116 GiB device stays small and sparse.
pub fn copy_overlay(src: &Path, dst: &Path) -> Result<()> {
    let mut srcf = File::open(src).with_context(|| format!("opening {}", src.display()))?;
    let header = OverlayHeader::read_from(&mut srcf, src)?;
    srcf.seek(SeekFrom::Start(OVERLAY_HEADER_SIZE))?;
    let mut bitmap = vec![0u8; header.bitmap_len as usize];
    srcf.read_exact(&mut bitmap)?;
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut dstf = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(dst)
        .with_context(|| format!("creating {}", dst.display()))?;
    header.write_to(&mut dstf)?;
    dstf.write_all(&bitmap)?;
    let blocks = num_blocks(header.base_len, header.block_size);
    dstf.set_len(OVERLAY_HEADER_SIZE + header.bitmap_len + blocks * header.block_size)?;
    let bs = header.block_size as usize;
    let mut block = vec![0u8; bs];
    for (byte_index, b) in bitmap.iter().enumerate() {
        if *b == 0 { continue; }
        for bit in 0..8u64 {
            if b & (1 << bit) == 0 { continue; }
            let index = byte_index as u64 * 8 + bit;
            if index >= blocks { break; }
            let off = OVERLAY_HEADER_SIZE + header.bitmap_len + index * header.block_size;
            srcf.seek(SeekFrom::Start(off))?;
            srcf.read_exact(&mut block)?;
            dstf.seek(SeekFrom::Start(off))?;
            dstf.write_all(&block)?;
        }
    }
    dstf.sync_all()?;
    Ok(())
}

/// Write `data` to an overlay in bounded chunks (used by flash-offline).
pub fn write_stream<D: BlockDevice, R: Read>(
    dev: &mut D,
    offset: u64,
    limit: u64,
    reader: &mut R,
) -> Result<u64> {
    let mut buf = vec![0u8; 1024 * 1024];
    let mut pos = 0u64;
    loop {
        let want = (buf.len() as u64).min(limit - pos) as usize;
        if want == 0 {
            break;
        }
        let n = reader.read(&mut buf[..want])?;
        if n == 0 {
            break;
        }
        dev.write_at(offset + pos, &buf[..n])?;
        pos += n as u64;
    }
    Ok(pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(_base_len: u64, _block_size: u64) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("disk.base.img");
        let overlay = dir.path().join("disk.overlay.img");
        (dir, base, overlay)
    }

    #[test]
    fn overlay_writes_do_not_touch_the_base() {
        let (_d, base, ov) = setup(64 * 1024, 4096);
        let mut o = Overlay::create(&base, &ov, 64 * 1024, 4096).unwrap();
        let magic = b"SELENE-SNAPSHOT-MARKER";
        o.write_at(0x3000, magic).unwrap();
        let mut buf = vec![0u8; magic.len()];
        o.read_at(0x3000, &mut buf).unwrap();
        assert_eq!(buf, magic);
        let mut rb = RawImage::open(&base).unwrap();
        let mut base_buf = vec![0u8; magic.len()];
        rb.read_at(0x3000, &mut base_buf).unwrap();
        assert_eq!(base_buf, vec![0u8; magic.len()], "base must stay pristine");
        assert_eq!(o.status().dirty_blocks, 1);
    }

    #[test]
    fn partial_block_write_preserves_base_bytes() {
        let (_d, base, ov) = setup(8192, 4096);
        let mut raw = RawImage::create(&base, 8192).unwrap();
        raw.write_at(0, b"BASEDATA").unwrap();
        drop(raw);
        let mut o = Overlay::create(&base, &ov, 8192, 4096).unwrap();
        o.write_at(8, b"OVERLAY").unwrap();
        let mut buf = vec![0u8; 15];
        o.read_at(0, &mut buf).unwrap();
        assert_eq!(&buf, b"BASEDATAOVERLAY");
    }

    #[test]
    fn discard_and_commit_behave_as_expected() {
        let (_d, base, ov) = setup(8192, 4096);
        let mut o = Overlay::create(&base, &ov, 8192, 4096).unwrap();
        o.write_at(0, b"DIRTY").unwrap();
        o.discard().unwrap();
        let mut buf = vec![0u8; 5];
        o.read_at(0, &mut buf).unwrap();
        assert_eq!(buf, vec![0u8; 5]);
        assert_eq!(o.status().dirty_blocks, 0);

        o.write_at(0, b"KEEP!").unwrap();
        let n = o.commit().unwrap();
        assert_eq!(n, 1);
        assert_eq!(o.status().dirty_blocks, 0);
        let mut rb = RawImage::open(&base).unwrap();
        let mut b2 = vec![0u8; 5];
        rb.read_at(0, &mut b2).unwrap();
        assert_eq!(&b2, b"KEEP!");
        o.read_at(0, &mut buf).unwrap();
        assert_eq!(&buf, b"KEEP!");
    }

    #[test]
    fn sparse_copy_round_trips_dirty_blocks() {
        let (_d, base, ov) = setup(64 * 1024, 4096);
        let mut o = Overlay::create(&base, &ov, 64 * 1024, 4096).unwrap();
        o.write_at(0x9000, b"MARKER").unwrap();
        o.sync().unwrap();
        let snap = _d.path().join("snapshot.img");
        copy_overlay(&ov, &snap).unwrap();
        let mut o2 = Overlay::open(&base, &ov).unwrap();
        o2.discard().unwrap();
        copy_overlay(&snap, &ov).unwrap();
        let mut o3 = Overlay::open(&base, &ov).unwrap();
        let mut buf = vec![0u8; 6];
        o3.read_at(0x9000, &mut buf).unwrap();
        assert_eq!(&buf, b"MARKER");
    }

    #[test]
    fn out_of_range_writes_are_rejected() {
        let (_d, base, ov) = setup(4096, 4096);
        let mut o = Overlay::create(&base, &ov, 4096, 4096).unwrap();
        assert!(o.write_at(4090, b"TOO LONG").is_err());
    }

    #[test]
    fn export_raw_merges_base_and_overlay_without_touching_base() {
        let (d, base, ov) = setup(16 * 1024, 4096);
        let mut raw = RawImage::create(&base, 16 * 1024).unwrap();
        raw.write_at(0, b"FACTORY-GPT").unwrap();
        drop(raw);

        let mut o = Overlay::create(&base, &ov, 16 * 1024, 4096).unwrap();
        o.write_at(0x2000, b"FLASHED-KERNEL").unwrap();

        let exported = d.path().join("boot-disk.raw");
        let dirty = o.export_raw(&exported).unwrap();
        assert_eq!(dirty, 1);

        let mut out = RawImage::open(&exported).unwrap();
        let mut b0 = vec![0u8; 11];
        out.read_at(0, &mut b0).unwrap();
        assert_eq!(&b0, b"FACTORY-GPT");
        let mut b1 = vec![0u8; 14];
        out.read_at(0x2000, &mut b1).unwrap();
        assert_eq!(&b1, b"FLASHED-KERNEL");

        let mut rb = RawImage::open(&base).unwrap();
        let mut base_check = vec![0u8; 14];
        rb.read_at(0x2000, &mut base_check).unwrap();
        assert_eq!(base_check, vec![0u8; 14]);
    }
}
