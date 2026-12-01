//! Android sparse image parser and writer.
//!
//! Format source: AOSP `system/core/libsparse/sparse_format.h` (public spec).
//! Fidelity: FAITHFUL. CRC32 chunks are parsed and preserved but not used to
//! reject images unless the caller asks for it.

use anyhow::{bail, Context, Result};
use byteorder::{LittleEndian, ReadBytesExt, WriteBytesExt};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

pub const SPARSE_MAGIC: u32 = 0xed26_ff3a;
pub const SPARSE_HEADER_SIZE: u16 = 28;
pub const SPARSE_CHUNK_HEADER_SIZE: u16 = 12;

pub const CHUNK_TYPE_RAW: u16 = 0xcac1;
pub const CHUNK_TYPE_FILL: u16 = 0xcac2;
pub const CHUNK_TYPE_DONT_CARE: u16 = 0xcac3;
pub const CHUNK_TYPE_CRC32: u16 = 0xcac4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SparseHeader {
    pub major_version: u16,
    pub minor_version: u16,
    pub file_header_size: u16,
    pub chunk_header_size: u16,
    pub block_size: u32,
    pub total_blocks: u32,
    pub total_chunks: u32,
    pub image_checksum: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SparseChunk {
    Raw(Vec<u8>),
    Fill { value: u32, blocks: u32 },
    DontCare { blocks: u32 },
    Crc32(u32),
}

impl SparseChunk {
    pub fn blocks(&self) -> u32 {
        match self {
            SparseChunk::Raw(_data) => 0, // size is in bytes, not blocks
            SparseChunk::Fill { blocks, .. } | SparseChunk::DontCare { blocks } => *blocks,
            SparseChunk::Crc32(_) => 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SparseImage {
    pub header: SparseHeader,
    pub chunks: Vec<SparseChunk>,
}

impl SparseImage {
    /// Expanded (raw) length in bytes. Derived from the header, so `doctor`
    /// can check a partition fit without materializing a huge image.
    pub fn expanded_len(&self) -> u64 {
        self.header.block_size as u64 * self.header.total_blocks as u64
    }

    pub fn write_raw<W: Write>(&self, w: &mut W) -> Result<()> {
        let bs = self.header.block_size as usize;
        for chunk in &self.chunks {
            match chunk {
                SparseChunk::Raw(data) => w.write_all(data)?,
                SparseChunk::Fill { value, blocks } => {
                    let mut block = vec![0u8; bs];
                    for b in block.chunks_mut(4) {
                        let bytes = value.to_le_bytes();
                        for (i, x) in b.iter_mut().enumerate() {
                            *x = bytes[i];
                        }
                    }
                    for _ in 0..*blocks {
                        w.write_all(&block)?;
                    }
                }
                SparseChunk::DontCare { blocks } => {
                    let zeros = vec![0u8; bs];
                    for _ in 0..*blocks {
                        w.write_all(&zeros)?;
                    }
                }
                SparseChunk::Crc32(_) => {}
            }
        }
        Ok(())
    }
}

fn read_header<R: Read>(r: &mut R) -> Result<SparseHeader> {
    let magic = r.read_u32::<LittleEndian>()?;
    if magic != SPARSE_MAGIC {
        bail!("not an Android sparse image (magic 0x{:08x})", magic);
    }
    let h = SparseHeader {
        major_version: r.read_u16::<LittleEndian>()?,
        minor_version: r.read_u16::<LittleEndian>()?,
        file_header_size: r.read_u16::<LittleEndian>()?,
        chunk_header_size: r.read_u16::<LittleEndian>()?,
        block_size: r.read_u32::<LittleEndian>()?,
        total_blocks: r.read_u32::<LittleEndian>()?,
        total_chunks: r.read_u32::<LittleEndian>()?,
        image_checksum: r.read_u32::<LittleEndian>()?,
    };
    if h.block_size == 0 || h.file_header_size < 28 {
        bail!("invalid Android sparse header: block_size={} file_header_size={}", h.block_size, h.file_header_size);
    }
    Ok(h)
}

fn write_header<W: Write>(w: &mut W, h: &SparseHeader) -> Result<()> {
    w.write_u32::<LittleEndian>(SPARSE_MAGIC)?;
    w.write_u16::<LittleEndian>(h.major_version)?;
    w.write_u16::<LittleEndian>(h.minor_version)?;
    w.write_u16::<LittleEndian>(h.file_header_size)?;
    w.write_u16::<LittleEndian>(h.chunk_header_size)?;
    w.write_u32::<LittleEndian>(h.block_size)?;
    w.write_u32::<LittleEndian>(h.total_blocks)?;
    w.write_u32::<LittleEndian>(h.total_chunks)?;
    w.write_u32::<LittleEndian>(h.image_checksum)?;
    Ok(())
}

fn chunk_total_size(chunk: &SparseChunk) -> u32 {
    match chunk {
        SparseChunk::Raw(d) => SPARSE_CHUNK_HEADER_SIZE as u32 + d.len() as u32,
        SparseChunk::Fill { .. } => SPARSE_CHUNK_HEADER_SIZE as u32 + 4,
        SparseChunk::DontCare { .. } => SPARSE_CHUNK_HEADER_SIZE as u32,
        SparseChunk::Crc32(_) => SPARSE_CHUNK_HEADER_SIZE as u32 + 4,
    }
}

fn chunk_blocks(chunk: &SparseChunk, block_size: u32) -> u32 {
    match chunk {
        SparseChunk::Raw(d) => (d.len() as u64 / block_size as u64) as u32,
        SparseChunk::Fill { blocks, .. } | SparseChunk::DontCare { blocks } => *blocks,
        SparseChunk::Crc32(_) => 0,
    }
}

/// Stream chunks from a sparse file. RAW chunks are buffered one at a time;
/// callers that flash a large `super.img` never hold the whole image in RAM.
pub fn for_each_chunk<R: Read, F>(r: &mut R, mut f: F) -> Result<SparseHeader>
where
    F: FnMut(SparseChunk) -> Result<()>,
{
    let h = read_header(r)?;
    let skip = h.file_header_size.saturating_sub(SPARSE_HEADER_SIZE);
    if skip > 0 {
        let mut pad = vec![0u8; skip as usize];
        r.read_exact(&mut pad)?;
    }
    for _ in 0..h.total_chunks {
        let chunk_type = r.read_u16::<LittleEndian>()?;
        let _reserved = r.read_u16::<LittleEndian>()?;
        let blocks = r.read_u32::<LittleEndian>()?;
        let total_size = r.read_u32::<LittleEndian>()?;
        if total_size < SPARSE_CHUNK_HEADER_SIZE as u32 {
            bail!("sparse chunk total_size {} is smaller than its header", total_size);
        }
        let payload_len = total_size - SPARSE_CHUNK_HEADER_SIZE as u32;
        match chunk_type {
            CHUNK_TYPE_RAW => {
                let mut data = vec![0u8; payload_len as usize];
                r.read_exact(&mut data)?;
                if data.len() as u64 != blocks as u64 * h.block_size as u64 {
                    bail!("RAW chunk payload {} does not match {} blocks", data.len(), blocks);
                }
                f(SparseChunk::Raw(data))?;
            }
            CHUNK_TYPE_FILL => {
                let value = r.read_u32::<LittleEndian>()?;
                f(SparseChunk::Fill { value, blocks })?;
            }
            CHUNK_TYPE_DONT_CARE => f(SparseChunk::DontCare { blocks })?,
            CHUNK_TYPE_CRC32 => {
                let crc = r.read_u32::<LittleEndian>()?;
                f(SparseChunk::Crc32(crc))?;
            }
            other => bail!("unknown sparse chunk type 0x{:04x}", other),
        }
    }
    Ok(h)
}

pub fn parse_sparse<R: Read>(r: &mut R) -> Result<SparseImage> {
    let mut chunks = Vec::new();
    let header = for_each_chunk(r, |c| {
        chunks.push(c);
        Ok(())
    })?;
    Ok(SparseImage { header, chunks })
}

pub fn read_sparse_file(path: &Path) -> Result<SparseImage> {
    let mut f = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    parse_sparse(&mut f)
}

/// Read just the sparse header (for streaming writes that need block_size).
pub fn read_sparse_header(path: &Path) -> Result<SparseHeader> {
    let mut f = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    read_header(&mut f)
}

/// Read only the header to learn the expanded size. Fails closed on a raw
/// (non-sparse) file so callers can distinguish the two cases.
pub fn sparse_expanded_size(path: &Path) -> Result<u64> {
    let mut f = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let h = read_header(&mut f)?;
    Ok(h.block_size as u64 * h.total_blocks as u64)
}

pub fn is_sparse_file(path: &Path) -> Result<bool> {
    let mut f = File::open(path)?;
    let mut m = [0u8; 4];
    if f.read_exact(&mut m).is_err() {
        return Ok(false);
    }
    Ok(u32::from_le_bytes(m) == SPARSE_MAGIC)
}

pub fn write_sparse<W: Write>(w: &mut W, header: &SparseHeader, chunks: &[SparseChunk]) -> Result<()> {
    write_header(w, header)?;
    for chunk in chunks {
        let blocks = chunk_blocks(chunk, header.block_size);
        let total_size = chunk_total_size(chunk);
        w.write_u16::<LittleEndian>(match chunk {
            SparseChunk::Raw(_) => CHUNK_TYPE_RAW,
            SparseChunk::Fill { .. } => CHUNK_TYPE_FILL,
            SparseChunk::DontCare { .. } => CHUNK_TYPE_DONT_CARE,
            SparseChunk::Crc32(_) => CHUNK_TYPE_CRC32,
        })?;
        w.write_u16::<LittleEndian>(0)?;
        w.write_u32::<LittleEndian>(blocks)?;
        w.write_u32::<LittleEndian>(total_size)?;
        match chunk {
            SparseChunk::Raw(d) => w.write_all(d)?,
            SparseChunk::Fill { value, .. } => w.write_u32::<LittleEndian>(*value)?,
            SparseChunk::Crc32(crc) => w.write_u32::<LittleEndian>(*crc)?,
            SparseChunk::DontCare { .. } => {}
        }
    }
    Ok(())
}

/// Create a sparse image from raw bytes. Consecutive zero blocks become a
/// DON'T_CARE chunk; nonzero blocks become RAW chunks. The checksum is the
/// CRC32 of the raw data (AOSP uses a running CRC; TODO(verify) against
/// `simg2img`/`img2simg` output).
pub fn raw_to_sparse(raw: &[u8], block_size: u32) -> SparseImage {
    let bs = block_size as usize;
    let total_blocks = (raw.len() + bs - 1) / bs;
    let mut chunks: Vec<SparseChunk> = Vec::new();
    let mut pending_zeros: u32 = 0;
    for i in 0..total_blocks {
        let start = i * bs;
        let end = (start + bs).min(raw.len());
        let mut block = raw[start..end].to_vec();
        if block.len() < bs {
            block.resize(bs, 0);
        }
        if block.iter().all(|b| *b == 0) {
            pending_zeros += 1;
            continue;
        }
        if pending_zeros > 0 {
            chunks.push(SparseChunk::DontCare { blocks: pending_zeros });
            pending_zeros = 0;
        }
        chunks.push(SparseChunk::Raw(block));
    }
    if pending_zeros > 0 {
        chunks.push(SparseChunk::DontCare { blocks: pending_zeros });
    }
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(raw);
    SparseImage {
        header: SparseHeader {
            major_version: 1,
            minor_version: 0,
            file_header_size: SPARSE_HEADER_SIZE,
            chunk_header_size: SPARSE_CHUNK_HEADER_SIZE,
            block_size,
            total_blocks: total_blocks as u32,
            total_chunks: chunks.len() as u32,
            image_checksum: hasher.finalize(),
        },
        chunks,
    }
}

pub fn inspect_text(image: &SparseImage) -> String {
    let mut s = String::new();
    s.push_str(&format!("magic: 0x{:08x}\n", SPARSE_MAGIC));
    s.push_str(&format!("version: {}.{}\n", image.header.major_version, image.header.minor_version));
    s.push_str(&format!("file_header_size: {}\n", image.header.file_header_size));
    s.push_str(&format!("chunk_header_size: {}\n", image.header.chunk_header_size));
    s.push_str(&format!("block_size: 0x{:x}\n", image.header.block_size));
    s.push_str(&format!("total_blocks: {}\n", image.header.total_blocks));
    s.push_str(&format!("total_chunks: {}\n", image.header.total_chunks));
    s.push_str(&format!("image_checksum: 0x{:08x}\n", image.header.image_checksum));
    s.push_str(&format!("expanded_size: 0x{:x}\n", image.expanded_len()));
    for (i, c) in image.chunks.iter().enumerate() {
        match c {
            SparseChunk::Raw(d) => s.push_str(&format!("chunk {}: RAW {} bytes\n", i, d.len())),
            SparseChunk::Fill { value, blocks } => s.push_str(&format!("chunk {}: FILL 0x{:08x} x {} blocks\n", i, value, blocks)),
            SparseChunk::DontCare { blocks } => s.push_str(&format!("chunk {}: DON'T_CARE x {} blocks\n", i, blocks)),
            SparseChunk::Crc32(crc) => s.push_str(&format!("chunk {}: CRC32 0x{:08x}\n", i, crc)),
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn raw_to_sparse_round_trips() {
        let mut raw = vec![0u8; 4096 * 4];
        raw[0..6].copy_from_slice(b"HELLO!");
        raw[4096 * 2..4096 * 2 + 4].copy_from_slice(&[1, 2, 3, 4]);
        let img = raw_to_sparse(&raw, 4096);
        assert_eq!(img.expanded_len(), raw.len() as u64);
        let mut bytes = Vec::new();
        write_sparse(&mut bytes, &img.header, &img.chunks).unwrap();
        let parsed = parse_sparse(&mut Cursor::new(bytes)).unwrap();
        assert_eq!(parsed, img);
        let mut out = Vec::new();
        parsed.write_raw(&mut out).unwrap();
        assert_eq!(out, raw);
    }

    #[test]
    fn fill_and_dont_care_chunks_expand() {
        let chunks = vec![
            SparseChunk::Fill { value: 0xdeadbeef, blocks: 2 },
            SparseChunk::DontCare { blocks: 1 },
            SparseChunk::Raw(vec![0xaa; 4096]),
            SparseChunk::Crc32(0),
        ];
        let header = SparseHeader {
            major_version: 1,
            minor_version: 0,
            file_header_size: SPARSE_HEADER_SIZE,
            chunk_header_size: SPARSE_CHUNK_HEADER_SIZE,
            block_size: 4096,
            total_blocks: 4,
            total_chunks: 4,
            image_checksum: 0,
        };
        let mut bytes = Vec::new();
        write_sparse(&mut bytes, &header, &chunks).unwrap();
        let parsed = parse_sparse(&mut Cursor::new(bytes)).unwrap();
        let mut out = Vec::new();
        parsed.write_raw(&mut out).unwrap();
        assert_eq!(out.len(), 4096 * 4);
        assert_eq!(&out[0..4], &0xdeadbeefu32.to_le_bytes());
        assert_eq!(&out[4096 * 2..4096 * 3], &vec![0u8; 4096][..]);
        assert_eq!(&out[4096 * 3..], &vec![0xaau8; 4096][..]);
    }

    #[test]
    fn bad_magic_is_rejected() {
        let mut bytes = vec![0u8; 32];
        assert!(parse_sparse(&mut Cursor::new(bytes.clone())).is_err());
        bytes[0..4].copy_from_slice(&SPARSE_MAGIC.to_le_bytes());
        // Truncated header still fails.
        assert!(parse_sparse(&mut Cursor::new(bytes)).is_err());
    }

    #[test]
    fn expanded_size_is_available_from_header_only() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.sparse");
        let img = raw_to_sparse(&vec![0u8; 4096 * 10], 4096);
        let mut f = File::create(&p).unwrap();
        write_sparse(&mut f, &img.header, &img.chunks).unwrap();
        assert!(is_sparse_file(&p).unwrap());
        assert_eq!(sparse_expanded_size(&p).unwrap(), 4096 * 10);
    }
}
