//! Optional external `fastboot` binary conformance.
//!
//! Public source, named at the point of use: **AOSP
//! `platform_system_core`** (GitHub mirror `aosp-mirror/platform_system_core`),
//! file `fastboot/fastboot.cpp`, ref `main`, commit
//! `a3b721a32242006b59cb12bd62c9133632af3a2d`, `ParseNetworkSerial()`. That
//! source defines the `-s tcp:<host>:<port>` syntax used below. When the host
//! `fastboot` binary is absent, conformance is SKIP rather than a fake PASS.

use crate::backend::MemoryBackend;
use crate::server::serve_with_listener;
use anyhow::{anyhow, bail, Context, Result};
use std::net::TcpListener;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;

pub fn fastboot_binary_conformance() -> Result<String> {
    match Command::new("fastboot").arg("--version").output() {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok("[SKIP] external fastboot binary not found; conformance SKIP".into());
        }
        Err(e) => return Err(e).context("checking for external fastboot binary"),
    }

    let listener = TcpListener::bind("127.0.0.1:0")
        .context("binding an ephemeral TCP port for external fastboot conformance")?;
    let addr = listener.local_addr()?;
    let backend = Arc::new(Mutex::new(MemoryBackend::with_fastboot_defaults()));
    let server_backend = backend.clone();
    let server = thread::spawn(move || serve_with_listener(listener, server_backend, 1));

    let serial = format!("tcp:{}:{}", addr.ip(), addr.port());
    let output = Command::new("fastboot")
        .args(["-s", &serial, "getvar", "version"])
        .output()
        .context("running external fastboot getvar version")?;

    let server_result = server
        .join()
        .map_err(|_| anyhow!("external fastboot conformance server thread panicked"))?;
    server_result.context("virtual fastboot server reported an error")?;

    if !output.status.success() {
        bail!(
            "external fastboot conformance failed (exit {:?}): {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(format!(
        "[PASS] external fastboot conformance: {} spoke AOSP TCP FB01 framing to the virtual device",
        serial
    ))
}
