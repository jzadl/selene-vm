//! Phase 3 integration tests that do NOT need firmware, QEMU, dtc, fastboot,
//! or adb. They drive the real binary and assert that missing inputs produce
//! explicit SKIP/STUB/ASK labels rather than a false PASS.

use std::path::PathBuf;
use std::process::{Command, Output};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_selene-vm"))
}

fn repo_path(p: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(p)
}

fn run(args: &[&str]) -> Output {
    Command::new(bin()).args(args).current_dir(std::env::temp_dir()).output().expect("running selene-vm")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).to_string()
}

#[test]
fn phase3_generation_axis_and_shim_work_without_firmware() {
    let manifest = repo_path("profiles/selene/generations.toml");
    let manifest = manifest.to_string_lossy().to_string();
    let out = run(&["phase3", "generations", "--generations", &manifest]);
    assert!(out.status.success(), "phase3 generations failed: {}", String::from_utf8_lossy(&out.stderr));
    let text = stdout(&out);
    assert!(text.contains("vendor-generation axis"));
    assert!(text.contains("generation s"));
    assert!(text.contains("generation r"));
    assert!(text.contains("zero Rust code changes"));

    let cpio = std::env::temp_dir().join("selene-vm-phase3-it.cpio");
    let cpio = cpio.to_string_lossy().to_string();
    let out = run(&["phase3", "initramfs", "--generation", "s", "--generations", &manifest, "--out", &cpio]);
    assert!(out.status.success(), "phase3 initramfs failed: {}", String::from_utf8_lossy(&out.stderr));
    let text = stdout(&out);
    assert!(text.contains("STUB"));
    assert!(text.contains("generation s"));
    let bytes = std::fs::read(PathBuf::from(&cpio)).unwrap();
    assert!(bytes.starts_with(b"070701"));
    assert!(String::from_utf8_lossy(&bytes).contains("TRAILER!!!"));
}

#[test]
fn boot_report_classifies_panic_and_boot_skips_cleanly() {
    let manifest = repo_path("profiles/selene/generations.toml");
    let fixture = repo_path("fixtures/phase3-serial-panic.txt");
    let report = std::env::temp_dir().join("selene-vm-phase3-boot-report.md");
    let out = run(&[
        "phase3", "boot-report",
        "--generation", "s",
        "--generations", manifest.to_string_lossy().as_ref(),
        "--serial-log", fixture.to_string_lossy().as_ref(),
        "--out", report.to_string_lossy().as_ref(),
    ]);
    assert!(out.status.success(), "phase3 boot-report failed: {}", String::from_utf8_lossy(&out.stderr));
    assert!(stdout(&out).contains("KERNEL_PANIC"));
    let text = std::fs::read_to_string(&report).unwrap();
    assert!(text.contains("failure classification: `KERNEL_PANIC`"));

    let out = run(&[
        "boot",
        "--generation", "s",
        "--generations", manifest.to_string_lossy().as_ref(),
        "--headless", "--kernel-only", "--mode", "android",
    ]);
    assert!(out.status.success(), "boot SKIP failed: {}", String::from_utf8_lossy(&out.stderr));
    let text = stdout(&out);
    assert!(text.contains("generation s"));
    assert!(text.contains("SKIP"));
    assert!(text.contains("SKIP is not PASS") || text.contains("no false PASS"));
}
