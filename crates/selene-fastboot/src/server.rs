//! Virtual fastboot TCP server.
//!
//! Public source, named at the point of use: **AOSP
//! `platform_system_core`** (GitHub mirror `aosp-mirror/platform_system_core`),
//! files `fastboot/README.md` and `fastboot/device/commands.cpp`, ref `main`,
//! commit `a3b721a32242006b59cb12bd62c9133632af3a2d`. The README defines the
//! `OKAY`/`FAIL`/`INFO`/`TEXT`/`DATA` flow and `COMMAND:ARG` syntax;
//! `SetActiveHandler` in `commands.cpp` defines `set_active:<slot>` and the
//! locked-device rule. REF-DUMP-1's `unlocked: no` / `secure: no` combination
//! is `TODO(verify)`, so this virtual backend reports a warning instead of
//! emulating kaeru / LK lock-state behavior.

use crate::backend::FastbootBackend;
use crate::protocol::{
    handshake_server, read_data, read_frame, write_response, MAX_COMMAND_BYTES, Response,
};
use anyhow::{anyhow, Context, Result};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex, MutexGuard};

fn lock_backend<'a, B>(backend: &'a Arc<Mutex<B>>) -> Result<MutexGuard<'a, B>>
where
    B: FastbootBackend + Send + 'static,
{
    backend.lock().map_err(|e| anyhow!("fastboot backend lock poisoned: {}", e))
}

fn validate(response: Response) -> Result<Response> {
    response.encode()?;
    Ok(response)
}

fn okay(payload: String) -> Result<Response> {
    validate(Response::Okay(payload))
}

fn fail(message: impl Into<String>) -> Result<Response> {
    validate(Response::Fail(message.into()))
}

fn info(message: impl Into<String>) -> Result<Response> {
    validate(Response::Info(message.into()))
}

pub fn serve_with_listener<B>(
    listener: TcpListener,
    backend: Arc<Mutex<B>>,
    max_connections: usize,
) -> Result<()>
where
    B: FastbootBackend + Send + 'static,
{
    let mut served = 0usize;
    for incoming in listener.incoming() {
        let stream = match incoming {
            Ok(s) => s,
            Err(e) => {
                eprintln!("selene-fastboot: accept error (continuing): {}", e);
                continue;
            }
        };
        // A single bad connection (for example "Connection reset by peer")
        // must not kill the server, even with --max-connections 0.
        if let Err(e) = handle_connection(stream, &backend) {
            eprintln!(
                "selene-fastboot: connection #{} failed (continuing): {:#}",
                served + 1,
                e
            );
        }
        served += 1;
        if max_connections > 0 && served >= max_connections {
            break;
        }
    }
    Ok(())
}

pub fn handle_connection<S, B>(mut stream: S, backend: &Arc<Mutex<B>>) -> Result<()>
where
    S: Read + Write,
    B: FastbootBackend + Send + 'static,
{
    let negotiated = handshake_server(&mut stream)?;
    let _ = negotiated;
    let mut staged: Option<Vec<u8>> = None;
    loop {
        let command = match read_frame(&mut stream, MAX_COMMAND_BYTES)? {
            Some(bytes) => bytes,
            None => return Ok(()),
        };
        let command = String::from_utf8(command).context("fastboot command is not UTF-8")?;
        let command = command.trim_end_matches('\0');
        let mut close = false;
        let responses = dispatch(command, &mut staged, backend, &mut stream, &mut close)?;
        for response in responses {
            write_response(&mut stream, &response)?;
        }
        if close {
            return Ok(());
        }
    }
}

fn dispatch<S, B>(
    command: &str,
    staged: &mut Option<Vec<u8>>,
    backend: &Arc<Mutex<B>>,
    stream: &mut S,
    close: &mut bool,
) -> Result<Vec<Response>>
where
    S: Read + Write,
    B: FastbootBackend + Send + 'static,
{
    if let Some(key) = command.strip_prefix("getvar:") {
        let vars = lock_backend(backend)?.variables();
        if key == "all" {
            let mut out = Vec::with_capacity(vars.len() + 1);
            for (k, v) in vars {
                // AOSP INFO payload is the text after "(bootloader) ".
                out.push(info(format!("{}: {}", k, v))?);
            }
            out.push(okay(String::new())?);
            return Ok(out);
        }
        return match vars.into_iter().find(|(k, _)| k == key) {
            Some((_, value)) => Ok(vec![okay(value)?]),
            None => Ok(vec![fail("Unknown variable")?]),
        };
    }

    if let Some(hex) = command.strip_prefix("download:") {
        let clean = hex.strip_prefix("0x").unwrap_or(hex);
        let size = u64::from_str_radix(clean, 16)
            .with_context(|| format!("parsing download size {:?}", hex))?;
        let limit = lock_backend(backend)?.download_limit();
        if size > limit {
            return Ok(vec![fail(format!(
                "data too large: 0x{:x} > max-download-size 0x{:x}",
                size, limit
            ))?]);
        }
        if size > u32::MAX as u64 {
            return Ok(vec![fail("DATA size exceeds the 8-digit hexadecimal field")?]);
        }
        // DATA must be emitted before the host starts the raw data phase.
        write_response(stream, &validate(Response::Data(size as u32))?)?;
        let data = read_data(stream, size)?;
        *staged = Some(data);
        return Ok(vec![
            info(format!("downloaded 0x{:x} bytes", size))?,
            okay(String::new())?,
        ]);
    }

    if let Some(partition) = command.strip_prefix("flash:") {
        let data = match staged.as_deref() {
            Some(data) => data,
            None => return Ok(vec![fail("no data staged; run download first")?]),
        };
        return match lock_backend(backend)?.flash(partition, data) {
            Ok(messages) => {
                let mut out = Vec::with_capacity(messages.len() + 1);
                for m in messages {
                    out.push(info(m)?);
                }
                out.push(okay(String::new())?);
                Ok(out)
            }
            Err(e) => Ok(vec![fail(format!("{}", e))?]),
        };
    }

    if let Some(partition) = command.strip_prefix("erase:") {
        return match lock_backend(backend)?.erase(partition) {
            Ok(messages) => {
                let mut out = Vec::with_capacity(messages.len() + 1);
                for m in messages {
                    out.push(info(m)?);
                }
                out.push(okay(String::new())?);
                Ok(out)
            }
            Err(e) => Ok(vec![fail(format!("{}", e))?]),
        };
    }

    // AOSP `fastboot/device/commands.cpp` SetActiveHandler uses
    // `set_active:<slot>` and refuses locked devices. The virtual backend
    // deliberately does not emulate kaeru/LK lock semantics; see its INFO
    // response and docs/PHASE2.md.
    if let Some(slot) = command.strip_prefix("set_active:") {
        return match lock_backend(backend)?.set_active(slot) {
            Ok(messages) => {
                let mut out = Vec::with_capacity(messages.len() + 1);
                for m in messages {
                    out.push(info(m)?);
                }
                out.push(okay(String::new())?);
                Ok(out)
            }
            Err(e) => Ok(vec![fail(format!("{}", e))?]),
        };
    }

    match command {
        "continue" => {
            let messages = lock_backend(backend)?.continue_boot()?;
            let mut out = Vec::with_capacity(messages.len() + 1);
            for m in messages {
                out.push(info(m)?);
            }
            out.push(okay(String::new())?);
            *close = true;
            Ok(out)
        }
        "reboot" | "reboot-bootloader" => {
            let target = if command == "reboot" { "" } else { "bootloader" };
            let messages = lock_backend(backend)?.reboot(target)?;
            let mut out = Vec::with_capacity(messages.len() + 1);
            for m in messages {
                out.push(info(m)?);
            }
            out.push(okay(String::new())?);
            *close = true;
            Ok(out)
        }
        "upload" => Ok(vec![fail(
            "upload is UNSUPPORTED: no OEM command stages data for upload",
        )?]),
        other if other.starts_with("oem ") => Ok(vec![fail(
            "OEM commands are UNSUPPORTED/TODO(verify) in the virtual device",
        )?]),
        _ => Ok(vec![fail("unknown command")?]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::MemoryBackend;
    use crate::protocol::HANDSHAKE;
    use std::io::Cursor;

    #[test]
    fn getvar_all_and_unknown_variable_round_trip() {
        let backend = Arc::new(Mutex::new(MemoryBackend::with_fastboot_defaults()));
        let mut sink = Cursor::new(Vec::new());
        let mut close = false;
        let mut staged = None;
        let getvar_all = dispatch(
            "getvar:all",
            &mut staged,
            &backend,
            &mut sink,
            &mut close,
        )
        .unwrap();
        assert!(matches!(getvar_all.last(), Some(Response::Okay(_))));
        assert!(getvar_all
            .iter()
            .any(|r| matches!(r, Response::Info(s) if s.starts_with("version: "))));

        let mut sink = Cursor::new(Vec::new());
        let mut close = false;
        let mut staged = None;
        let responses = dispatch(
            "getvar:missing",
            &mut staged,
            &backend,
            &mut sink,
            &mut close,
        )
        .unwrap();
        assert!(matches!(responses.as_slice(), [Response::Fail(s)] if s == "Unknown variable"));
    }

    #[test]
    fn tcp_handshake_helper_accepts_fb01() {
        let mut stream = Cursor::new(HANDSHAKE.to_vec());
        assert_eq!(handshake_server(&mut stream).unwrap(), 1);
        let bytes = stream.into_inner();
        assert_eq!(&bytes[4..8], HANDSHAKE);
    }

    #[test]
    fn response_cap_is_applied_to_info_lines() {
        assert!(info("x".repeat(300)).is_err());
    }

    #[test]
    fn download_data_phase_is_written_before_reading() {
        // A regression guard: DATA must be written before read_data() blocks.
        let backend = Arc::new(Mutex::new(MemoryBackend::with_fastboot_defaults()));
        let mut sink = Cursor::new(Vec::new());
        let mut staged = None;
        let mut close = false;
        // Use a zero-byte download so read_data() does not need a duplex stream.
        let responses = dispatch(
            "download:00000000",
            &mut staged,
            &backend,
            &mut sink,
            &mut close,
        )
        .unwrap();
        let bytes = sink.into_inner();
        assert!(bytes.starts_with(&12u64.to_be_bytes()));
        assert!(String::from_utf8_lossy(&bytes).contains("DATA00000000"));
        assert_eq!(staged, Some(Vec::new()));
        assert!(matches!(responses.last(), Some(Response::Okay(_))));
    }

    #[test]
    fn serve_survives_a_bad_connection() {
        use std::io::Write;
        use std::net::TcpListener;
        use std::thread;
        // First connection sends garbage and disconnects; the server must
        // keep serving the second, well-formed connection.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let backend = Arc::new(Mutex::new(MemoryBackend::with_fastboot_defaults()));
        let server_backend = backend.clone();
        let server = thread::spawn(move || serve_with_listener(listener, server_backend, 2));
        // Bad connection: garbage handshake.
        {
            let mut s = std::net::TcpStream::connect(addr).unwrap();
            s.write_all(b"XXXX").unwrap();
            s.flush().unwrap();
        }
        // Good connection: use the internal client.
        let mut client = crate::client::FastbootClient::connect(addr).unwrap();
        assert_eq!(client.getvar("version").unwrap(), "0.5");
        let _ = client.shutdown();
        server.join().unwrap().unwrap();
    }
}
