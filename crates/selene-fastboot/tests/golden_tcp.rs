//! Golden test: `getvar all` through the real TCP path must match
//! fixtures/selene-getvar-ref1.txt (REF-DUMP-1) except volatile keys.
//!
//! Why the earlier golden test reported zero differences: it used
//! `selene_profile::export_getvar_lines`, which reads `getvar.entries`
//! directly and bypasses `ProfileDiskBackend::variables()`. The backend
//! overwrote `version-bootloader` with `p.bootloader.version` ("0.5")
//! instead of the REF-DUMP-1 value, but the export path never went through
//! the backend, so the bug was invisible. This test goes through the real
//! TCP server and client, so it fails on the old code (200 of 201 lines
//! matched on a real machine; only version-bootloader differed).

use anyhow::Result;
use selene_fastboot::{FastbootClient, ProfileDiskBackend, serve_with_listener};
use selene_profile::{parse_getvar_dump, profile_from_dump};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

#[test]
fn getvar_all_via_tcp_matches_ref_dump_1_except_volatile() -> Result<()> {
    let root = repo_root();
    let fixture_path = root.join("fixtures/selene-getvar-ref1.txt");
    let fixture_text = std::fs::read_to_string(&fixture_path)?;
    let expected_entries = parse_getvar_dump(&fixture_text)?;
    let expected_lines: Vec<String> = expected_entries
        .iter()
        .map(|e| format!("(bootloader) {}: {}", e.key, e.value))
        .collect();

    // Build a profile from the fixture (same as import-getvar).
    let profile = profile_from_dump(&fixture_text, "REF-DUMP-1", "golden-tcp-test")?;
    // Write it to a temp file so ProfileDiskBackend can load it.
    let tmp = tempfile::tempdir()?;
    let profile_path = tmp.path().join("selene.toml");
    profile.save(&profile_path)?;

    // Create a minimal virtual device.
    let device_dir = tmp.path().join("device");
    let _dev = selene_image::DeviceImages::create(
        &device_dir,
        profile.derived.disk_size_bytes,
        profile.storage.emmc_boot1_size_bytes,
        profile.storage.emmc_boot2_size_bytes,
        4096,
    )?;

    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let backend = Arc::new(Mutex::new(ProfileDiskBackend::new(
        &device_dir,
        &profile_path,
        false,
        None,
        1024 * 1024,
        false,
    )?));
    let server_backend = backend.clone();
    let server = thread::spawn(move || serve_with_listener(listener, server_backend, 1));

    let mut client = FastbootClient::connect(addr)?;
    let vars = client.getvar_all()?;
    let _ = client.shutdown();
    server
        .join()
        .map_err(|_| anyhow::anyhow!("server thread panicked"))??;

    // Reconstruct "(bootloader) key: value" lines in order.
    let actual_lines: Vec<String> = vars
        .iter()
        .map(|(k, v)| format!("(bootloader) {}: {}", k, v))
        .collect();

    // Compare line by line, ignoring volatile keys.
    let volatile = ["serialno", "token", "battery-voltage"];
    assert_eq!(
        actual_lines.len(),
        expected_lines.len(),
        "getvar all line count differs: expected {}, got {}",
        expected_lines.len(),
        actual_lines.len()
    );
    let mut diffs = Vec::new();
    for (i, (exp, act)) in expected_lines.iter().zip(actual_lines.iter()).enumerate() {
        if exp == act {
            continue;
        }
        // Extract key for volatile check.
        let key = exp
            .strip_prefix("(bootloader) ")
            .unwrap_or(exp)
            .split(": ")
            .next()
            .unwrap_or("");
        if volatile.contains(&key) {
            continue;
        }
        diffs.push(format!("line {}: expected {:?}, got {:?}", i + 1, exp, act));
    }
    assert!(
        diffs.is_empty(),
        "getvar all via TCP differs from REF-DUMP-1 ({} diffs):\n{}",
        diffs.len(),
        diffs.join("\n")
    );
    Ok(())
}

#[test]
fn version_bootloader_via_tcp_is_not_0_5() -> Result<()> {
    // Regression for the "0.5" bug: version-bootloader must be the
    // REF-DUMP-1 value, not the `version` variable.
    let root = repo_root();
    let fixture_text = std::fs::read_to_string(root.join("fixtures/selene-getvar-ref1.txt"))?;
    let profile = profile_from_dump(&fixture_text, "REF-DUMP-1", "golden-tcp-test2")?;
    let tmp = tempfile::tempdir()?;
    let profile_path = tmp.path().join("selene.toml");
    profile.save(&profile_path)?;
    let device_dir = tmp.path().join("device");
    let _dev = selene_image::DeviceImages::create(
        &device_dir,
        profile.derived.disk_size_bytes,
        profile.storage.emmc_boot1_size_bytes,
        profile.storage.emmc_boot2_size_bytes,
        4096,
    )?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let backend = Arc::new(Mutex::new(ProfileDiskBackend::new(
        &device_dir,
        &profile_path,
        false,
        None,
        1024 * 1024,
        false,
    )?));
    let server_backend = backend.clone();
    let server = thread::spawn(move || serve_with_listener(listener, server_backend, 1));
    let mut client = FastbootClient::connect(addr)?;
    let vb = client.getvar("version-bootloader")?;
    let _ = client.shutdown();
    server
        .join()
        .map_err(|_| anyhow::anyhow!("server thread panicked"))??;
    assert_ne!(vb, "0.5", "version-bootloader must not be the version value");
    assert_eq!(vb, "selene-f7e84c13d-20230328191338-2024042");
    assert!(
        format!("version-bootloader: {}", vb).len() <= 60,
        "full INFO text must fit in 60-byte fastboot INFO payload"
    );
    Ok(())
}
