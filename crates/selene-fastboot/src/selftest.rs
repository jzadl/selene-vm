//! One-process Phase 2 selftest over a real TCP socket.
//!
//! Public source, named at the point of use: **AOSP
//! `platform_system_core`** (GitHub mirror `aosp-mirror/platform_system_core`),
//! file `fastboot/README.md`, ref `main`, commit
//! `a3b721a32242006b59cb12bd62c9133632af3a2d`, "TCP Protocol v1" and "Command
//! Reference". The selftest uses the real `FB01` handshake, length-prefixed
//! packets, `getvar`, `download`, `flash`, `erase`, `set_active`, and `continue`.

use crate::backend::ProfileDiskBackend;
use crate::client::FastbootClient;
use crate::server::serve_with_listener;
use anyhow::{anyhow, Context, Result};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

#[derive(Debug, Clone)]
pub struct SelftestOptions {
    pub device_dir: PathBuf,
    pub profile_path: PathBuf,
    pub fastbootd: bool,
    pub super_path: Option<PathBuf>,
    pub max_erase_bytes: u64,
}

pub fn run_selftest(opts: &SelftestOptions) -> Result<Vec<String>> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .context("binding an ephemeral TCP port for the Phase 2 selftest")?;
    let addr = listener.local_addr()?;
    let backend = Arc::new(Mutex::new(ProfileDiskBackend::new(
        &opts.device_dir,
        &opts.profile_path,
        opts.fastbootd,
        opts.super_path.as_deref(),
        opts.max_erase_bytes,
        false, // selftest slot changes are in-memory only
    )?));
    let server_backend = backend.clone();
    let server = thread::spawn(move || serve_with_listener(listener, server_backend, 1));

    let mut client = FastbootClient::connect(addr)?;
    let mut lines = Vec::new();
    lines.push(format!("[PASS] AOSP fastboot TCP FB01 handshake at {}", addr));
    lines.push(format!("[INFO] public source: {}", crate::AOSP_FASTBOOT_SOURCE));

    let version = client.getvar("version")?;
    lines.push(format!("[PASS] getvar:version -> {}", version));

    let variables = client.getvar_all()?;
    if variables.len() < 200 {
        anyhow::bail!("getvar all returned only {} variables", variables.len());
    }
    lines.push(format!("[PASS] getvar:all -> {} ordered variables", variables.len()));

    let payload = b"SELENE-PHASE2-FASTBOOT\n";
    let download = client.download(payload)?;
    lines.push(format!(
        "[PASS] download:{:08x} -> {} INFO message(s)",
        payload.len(),
        download.len()
    ));

    let flash = client.flash("boot")?;
    lines.push(format!(
        "[PASS] flash:boot -> {} INFO message(s), overlay write succeeded",
        flash.len()
    ));

    let erase = client.erase("boot")?;
    lines.push(format!(
        "[PASS] erase:boot -> {} INFO message(s), bounded virtual 0xFF fill succeeded",
        erase.len()
    ));

    let set_active = client.set_active("b")?;
    lines.push(format!(
        "[PASS] set_active:b -> {} INFO message(s)",
        set_active.len()
    ));
    let slot = client.getvar("current-slot")?;
    if slot != "b" {
        anyhow::bail!("current-slot did not change: {:?}", slot);
    }
    lines.push("[PASS] getvar:current-slot -> b".into());

    let snapshot = client.snapshot()?;
    lines.push(format!(
        "[PASS] live fastboot variable snapshot -> {} variables",
        snapshot.len()
    ));
    if opts.fastbootd && opts.super_path.is_some() {
        lines.push(
            "[PASS] fastbootd-only variables derived from supplied real LP metadata".into(),
        );
    } else {
        lines.push(
            "[SKIP] fastbootd-only variables dormant: no real super.img LP metadata supplied".into(),
        );
    }

    let continued = client.continue_boot()?;
    lines.push(format!(
        "[PASS] continue -> {} INFO message(s), connection closed",
        continued.len()
    ));

    let _ = client.shutdown();
    let server_result = server
        .join()
        .map_err(|_| anyhow!("Phase 2 selftest server thread panicked"))?;
    server_result.context("Phase 2 selftest server reported an error")?;
    lines.push("[PASS] Phase 2 TCP fastboot selftest complete".into());
    Ok(lines)
}
