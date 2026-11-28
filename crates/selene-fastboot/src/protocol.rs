//! Fastboot TCP framing and response packets.
//!
//! Public source, named at the point of use: **AOSP
//! `platform_system_core`** (GitHub mirror `aosp-mirror/platform_system_core`),
//! files `fastboot/README.md`, `fastboot/tcp.cpp`, and `fastboot/socket.cpp`,
//! ref `main`, commit `a3b721a32242006b59cb12bd62c9133632af3a2d`.
//! The README defines the 4-byte `FB01` handshake, the 8-byte big-endian TCP
//! length prefix, the 4096-byte command cap, the 256-byte response cap, and
//! the `OKAY` / `FAIL` / `INFO` / `TEXT` / `DATA` response types.
//! `tcp.cpp` (`TcpTransport::Read`, `TcpTransport::Write`) and `socket.cpp`
//! (`Socket::Read`, `Socket::Write`) show that *every* TCP fastboot write,
//! including the `download` data phase, is length-prefixed: an 8-byte
//! big-endian length followed by that many bytes. The data phase is one or
//! more such frames until the announced `DATA%08X` size has arrived.
//! USB, UDP, and USB/IP transports are deliberately not implemented.

use anyhow::{bail, Context, Result};
use std::io::{Read, Write};

pub const HANDSHAKE: &[u8; 4] = b"FB01";
pub const MAX_COMMAND_BYTES: usize = 4096;
pub const MAX_RESPONSE_BYTES: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    Okay(String),
    Fail(String),
    Info(String),
    Text(String),
    /// `DATA%08X` announces a data phase of exactly this many bytes.
    Data(u32),
}

impl Response {
    pub fn encode(&self) -> Result<Vec<u8>> {
        let bytes = match self {
            Response::Okay(s) => format!("OKAY{}", s).into_bytes(),
            Response::Fail(s) => format!("FAIL{}", s).into_bytes(),
            Response::Info(s) => format!("INFO{}", s).into_bytes(),
            Response::Text(s) => format!("TEXT{}", s).into_bytes(),
            Response::Data(n) => format!("DATA{:08X}", n).into_bytes(),
        };
        if bytes.len() > MAX_RESPONSE_BYTES {
            bail!(
                "fastboot response is {} bytes, exceeding the AOSP 256-byte cap",
                bytes.len()
            );
        }
        Ok(bytes)
    }
}

pub fn parse_response(bytes: &[u8]) -> Result<Response> {
    if bytes.len() < 4 {
        bail!("fastboot response is shorter than the 4-byte status prefix");
    }
    if bytes.len() > MAX_RESPONSE_BYTES {
        bail!("fastboot response exceeds the AOSP 256-byte cap");
    }
    let prefix = &bytes[..4];
    let payload = String::from_utf8_lossy(&bytes[4..]).to_string();
    match prefix {
        b"OKAY" => Ok(Response::Okay(payload)),
        b"FAIL" => Ok(Response::Fail(payload)),
        b"INFO" => Ok(Response::Info(payload)),
        b"TEXT" => Ok(Response::Text(payload.trim_end_matches('\0').to_string())),
        b"DATA" => {
            if bytes.len() != 12 {
                bail!("DATA response must be exactly 12 bytes");
            }
            let hex = std::str::from_utf8(&bytes[4..12]).context("DATA size is not ASCII")?;
            let n = u32::from_str_radix(hex, 16).context("parsing DATA hexadecimal size")?;
            Ok(Response::Data(n))
        }
        _ => bail!("unknown fastboot response prefix {:?}", prefix),
    }
}

/// Write one TCP fastboot packet: 8-byte big-endian length followed by data.
pub fn write_frame<W: Write>(w: &mut W, data: &[u8]) -> Result<()> {
    w.write_all(&(data.len() as u64).to_be_bytes())?;
    w.write_all(data)?;
    w.flush()?;
    Ok(())
}

/// Read one TCP fastboot packet. `Ok(None)` means a clean EOF before the next
/// length prefix; a partial length prefix is treated as a protocol error.
pub fn read_frame<R: Read>(r: &mut R, max: usize) -> Result<Option<Vec<u8>>> {
    let mut len_bytes = [0u8; 8];
    let mut filled = 0usize;
    while filled < len_bytes.len() {
        match r.read(&mut len_bytes[filled..]) {
            Ok(0) if filled == 0 => return Ok(None),
            Ok(0) => bail!("truncated fastboot frame length"),
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }
    let len = u64::from_be_bytes(len_bytes);
    if len > max as u64 {
        bail!(
            "fastboot frame length 0x{:x} exceeds the {} byte cap",
            len,
            max
        );
    }
    let mut data = vec![0u8; len as usize];
    r.read_exact(&mut data)?;
    Ok(Some(data))
}

pub fn write_response<W: Write>(w: &mut W, response: &Response) -> Result<()> {
    let bytes = response.encode()?;
    write_frame(w, &bytes)
}

pub fn read_response<R: Read>(r: &mut R) -> Result<Response> {
    let bytes = read_frame(r, MAX_RESPONSE_BYTES)?
        .context("unexpected EOF while reading a fastboot response")?;
    parse_response(&bytes)
}

/// The data phase is carried as one or more length-prefixed packets, like
/// every other TCP fastboot write (AOSP `fastboot/tcp.cpp` and
/// `fastboot/socket.cpp`). Accumulate frames until `len` bytes arrive.
pub fn read_data<R: Read>(r: &mut R, len: u64) -> Result<Vec<u8>> {
    if len > usize::MAX as u64 {
        bail!("fastboot data phase 0x{:x} is too large for this host", len);
    }
    let total = len as usize;
    let mut data = Vec::with_capacity(total);
    while data.len() < total {
        let remaining = total - data.len();
        let frame = read_frame(r, remaining)?
            .context("unexpected EOF during the fastboot data phase")?;
        if frame.is_empty() {
            bail!("empty packet in the fastboot data phase");
        }
        data.extend_from_slice(&frame);
    }
    Ok(data)
}

pub fn write_data<W: Write>(w: &mut W, data: &[u8]) -> Result<()> {
    write_frame(w, data)
}

fn verify_handshake(peer: &[u8; 4]) -> Result<u8> {
    if &peer[..2] != b"FB" {
        bail!("malformed fastboot TCP handshake (expected FBnn)");
    }
    let text = std::str::from_utf8(&peer[2..4]).context("handshake version is not ASCII")?;
    let version: u8 = text.parse().context("parsing fastboot TCP version")?;
    let negotiated = version.min(1);
    if negotiated != 1 {
        bail!("unsupported fastboot TCP protocol version {}", version);
    }
    Ok(negotiated)
}

pub fn handshake_client<S: Read + Write>(stream: &mut S) -> Result<u8> {
    stream.write_all(HANDSHAKE)?;
    stream.flush()?;
    let mut peer = [0u8; 4];
    stream.read_exact(&mut peer)?;
    verify_handshake(&peer)
}

pub fn handshake_server<S: Read + Write>(stream: &mut S) -> Result<u8> {
    let mut peer = [0u8; 4];
    stream.read_exact(&mut peer)?;
    let version = verify_handshake(&peer)?;
    stream.write_all(HANDSHAKE)?;
    stream.flush()?;
    Ok(version)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn response_round_trips() {
        for r in [
            Response::Okay("0.5".into()),
            Response::Fail("Unknown variable".into()),
            Response::Info("writing flash".into()),
            Response::Text("raw".into()),
            Response::Data(0x1234),
        ] {
            assert_eq!(parse_response(&r.encode().unwrap()).unwrap(), r);
        }
    }

    #[test]
    fn tcp_frame_round_trips_and_clean_eof_is_detected() {
        let mut out = Vec::new();
        write_frame(&mut out, b"getvar:version").unwrap();
        let mut cur = Cursor::new(out);
        assert_eq!(
            read_frame(&mut cur, MAX_COMMAND_BYTES).unwrap(),
            Some(b"getvar:version".to_vec())
        );
        assert_eq!(read_frame(&mut cur, MAX_COMMAND_BYTES).unwrap(), None);
    }

    #[test]
    fn oversized_frame_is_rejected() {
        let mut out = Vec::new();
        write_frame(&mut out, &vec![b'x'; 300]).unwrap();
        let mut cur = Cursor::new(out);
        assert!(read_frame(&mut cur, 256).is_err());
    }

    #[test]
    fn malformed_handshake_is_rejected() {
        assert!(verify_handshake(b"XX01").is_err());
        assert!(verify_handshake(b"FB00").is_err());
        assert_eq!(verify_handshake(HANDSHAKE).unwrap(), 1);
    }

    #[test]
    fn data_phase_single_frame_round_trips() {
        let payload = b"HELLO-DATA-PHASE";
        let mut out = Vec::new();
        write_data(&mut out, payload).unwrap();
        let mut cur = Cursor::new(out);
        assert_eq!(read_data(&mut cur, payload.len() as u64).unwrap(), payload);
    }

    #[test]
    fn data_phase_multi_frame_accumulates_until_size() {
        // AOSP fastboot may split the data phase into several length-prefixed
        // frames; read_data must accumulate until the announced size arrives.
        let mut out = Vec::new();
        write_frame(&mut out, b"AB").unwrap();
        write_frame(&mut out, b"CDE").unwrap();
        write_frame(&mut out, b"F").unwrap();
        let mut cur = Cursor::new(out);
        assert_eq!(read_data(&mut cur, 6).unwrap(), b"ABCDEF");
    }

    #[test]
    fn data_phase_independent_byte_level_client() {
        // Independent byte-level client written straight from the AOSP
        // framing in fastboot/tcp.cpp and fastboot/socket.cpp: every write
        // is an 8-byte big-endian length followed by that many bytes.
        // This test does not use write_frame/write_data; it builds the wire
        // bytes by hand so a shared wrong assumption cannot hide here.
        fn aosp_write(w: &mut Vec<u8>, data: &[u8]) {
            w.extend_from_slice(&(data.len() as u64).to_be_bytes());
            w.extend_from_slice(data);
        }
        let mut wire = Vec::new();
        aosp_write(&mut wire, b"download:00000008");
        // DATA response is itself a framed packet.
        aosp_write(&mut wire, b"DATA00000008");
        // The data phase is framed, not raw.
        aosp_write(&mut wire, b"12345678");
        // Next command after the data phase.
        aosp_write(&mut wire, b"flash:boot");

        let mut cur = Cursor::new(wire);
        // Server side: read the download command frame.
        let cmd = read_frame(&mut cur, MAX_COMMAND_BYTES).unwrap().unwrap();
        assert_eq!(cmd, b"download:00000008");
        // Server side: read the DATA response frame (as the client would send it).
        let data_resp = read_frame(&mut cur, MAX_RESPONSE_BYTES).unwrap().unwrap();
        assert_eq!(parse_response(&data_resp).unwrap(), Response::Data(8));
        // Server side: read the data phase as framed bytes.
        let payload = read_data(&mut cur, 8).unwrap();
        assert_eq!(payload, b"12345678");
        // The next frame must be the flash command, not trailing bytes parsed
        // as an empty command (the old raw-bytes bug).
        let next = read_frame(&mut cur, MAX_COMMAND_BYTES).unwrap().unwrap();
        assert_eq!(next, b"flash:boot");
    }

    #[test]
    fn data_phase_rejects_empty_frame() {
        let mut out = Vec::new();
        write_frame(&mut out, b"").unwrap();
        let mut cur = Cursor::new(out);
        assert!(read_data(&mut cur, 1).is_err());
    }
}
