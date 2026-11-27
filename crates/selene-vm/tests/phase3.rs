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

fn run<S: AsRef<str>>(args: &[S]) -> Output {
    Command::new(bin())
        .args(args.iter().map(|s| s.as_ref()))
        .current_dir(std::env::temp_dir())
        .output()
        .expect("running selene-vm")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).to_string()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).to_string()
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

#[test]
fn boot_reads_flashed_rom_and_kernel_from_cow_overlay_disk() {
    let dir = tempfile::tempdir().unwrap();
    let dev_dir = dir.path().join("dev");
    let build_dir = dir.path().join("build-out");
    let out_dir = dir.path().join("boot-out");
    let profile = repo_path("selene.toml");
    let manifest = repo_path("profiles/selene/generations.toml");

    let out = Command::new(bin())
        .args(["device", "create", "selene", "--dir", dev_dir.to_str().unwrap(), "--profile", profile.to_str().unwrap()])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "device create failed: {}", String::from_utf8_lossy(&out.stderr));

    let out = Command::new(bin())
        .args(["gpt", "create", "--device", "selene", "--dir", dev_dir.to_str().unwrap(), "--profile", profile.to_str().unwrap()])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "gpt create failed: {}", String::from_utf8_lossy(&out.stderr));

    let out = Command::new(bin())
        .args(["fixtures", "make-build", "--out", build_dir.to_str().unwrap(), "--profile", profile.to_str().unwrap()])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "fixtures make-build failed: {}", String::from_utf8_lossy(&out.stderr));

    let out = Command::new(bin())
        .args(["flash-offline", build_dir.to_str().unwrap(), "--device", "selene", "--dir", dev_dir.to_str().unwrap(), "--profile", profile.to_str().unwrap()])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "flash-offline failed: {}", String::from_utf8_lossy(&out.stderr));

    let out = Command::new(bin())
        .args([
            "boot",
            "--generation", "s",
            "--generations", manifest.to_str().unwrap(),
            "--dir", dev_dir.to_str().unwrap(),
            "--out-dir", out_dir.to_str().unwrap(),
            "--headless",
            "--plan-only",
        ])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "boot from flashed disk failed: {}", String::from_utf8_lossy(&out.stderr));
    let text = stdout(&out);
    assert!(text.contains("Bootloader stage read"), "expected bootloader to read flashed boot_a: {}", text);
    assert!(text.contains("Materialized CoW disk overlay"), "expected CoW disk export: {}", text);
    assert!(text.contains("AVB check: vbmeta_a: AVB0"), "expected AVB check note: {}", text);
    assert!(!text.contains("missing files: system.img"), "flashed super should satisfy system image check: {}", text);
    assert!(out_dir.join("boot-disk.raw").is_file());
    assert!(out_dir.join("boot-initrd.cpio.gz").is_file());
    assert!(out_dir.join("payloads/payloads.json").is_file());
}

#[test]
fn generic_flash_aliases_warn_and_fail_closed_for_unknown_partitions() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("recovery.img");
    std::fs::write(&image, b"STUB-RECOVERY").unwrap();
    let profile = repo_path("selene.toml");
    let image_s = image.to_string_lossy().to_string();
    let profile_s = profile.to_string_lossy().to_string();

    let out = run(&[
        "flash", image_s.as_str(),
        "--partition", "recovery",
        "--dry-run",
        "--profile", profile_s.as_str(),
    ]);
    assert!(out.status.success(), "flash alias failed: {}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("aliasing to boot"), "missing alias warning: {}", text);
    assert!(text.contains("would flash recovery.img -> boot_a"), "missing dry-run result: {}", text);
    assert!(text.contains("flash complete"), "missing completion line: {}", text);

    let out = run(&[
        "flash", image_s.as_str(),
        "--partition", "definitely-not-a-partition",
        "--dry-run",
        "--profile", profile_s.as_str(),
    ]);
    assert!(!out.status.success(), "unknown partition must fail closed");
    assert!(stderr(&out).contains("unknown partition"), "unexpected stderr: {}", stderr(&out));
}

#[test]
fn flash_fastboot_dry_run_respects_kaeru_and_wipe() {
    let dir = tempfile::tempdir().unwrap();
    let rom = dir.path().join("rom");
    let images = rom.join("images");
    std::fs::create_dir_all(&images).unwrap();
    let script = r#"
# This is a synthetic flash_all.sh; no shell code is executed by selene-vm.
flash boot_a boot.img "boot"
flash vbmeta_a vbmeta.img
[ "$KAERU" = Y ] && flash lk_a kaeru.img
[ "$KAERU" = N ] && flash lk_a stock-lk.img
flash logo_a logo.bin
erase misc
erase userdata
"#;
    std::fs::write(rom.join("flash_all.sh"), script).unwrap();
    for name in ["boot.img", "vbmeta.img", "kaeru.img", "stock-lk.img", "logo.bin"] {
        std::fs::write(images.join(name), b"STUB").unwrap();
    }
    let rom_s = rom.to_string_lossy().to_string();
    let profile = repo_path("selene.toml");
    let profile_s = profile.to_string_lossy().to_string();

    let out = run(&[
        "flash-fastboot", rom_s.as_str(),
        "--dry-run",
        "--profile", profile_s.as_str(),
    ]);
    assert!(out.status.success(), "flash-fastboot dry run failed: {}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("parsed 6 flash/erase calls"), "missing parse summary: {}", text);
    assert!(text.contains("would flash stock-lk.img -> lk_a"), "KAERU=N branch not selected: {}", text);
    assert!(!text.contains("would flash kaeru.img"), "KAERU=Y branch leaked into default: {}", text);
    assert!(text.contains("skipping erase misc"), "erase steps must be skipped by default: {}", text);
    assert!(text.contains("4 flashed, 0 erased, 2 skipped"), "unexpected default summary: {}", text);

    let out = run(&[
        "flash-fastboot", rom_s.as_str(),
        "--dry-run", "--kaeru", "--wipe",
        "--erase-bytes", "4096",
        "--profile", profile_s.as_str(),
    ]);
    assert!(out.status.success(), "flash-fastboot --wipe failed: {}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("would flash kaeru.img -> lk_a"), "KAERU=Y branch not selected: {}", text);
    assert!(!text.contains("would flash stock-lk.img"), "KAERU=N branch leaked into --kaeru: {}", text);
    assert!(text.contains("bounded erase: only 0x1000 bytes"), "missing bounded-erase warning: {}", text);
    assert!(text.contains("would erase misc (0x1000"), "missing misc erase: {}", text);
    assert!(text.contains("would erase userdata (0x1000"), "missing userdata erase: {}", text);
    assert!(text.contains("4 flashed, 2 erased, 0 skipped"), "unexpected wipe summary: {}", text);
}

#[test]
fn boot_accel_is_honest_about_native_availability() {
    let manifest = repo_path("profiles/selene/generations.toml");
    let manifest_s = manifest.to_string_lossy().to_string();
    let out_dir = tempfile::tempdir().unwrap();
    let out_s = out_dir.path().to_string_lossy().to_string();

    let out = run(&[
        "boot", "--generation", "s",
        "--generations", manifest_s.as_str(),
        "--accel", "auto",
        "--headless", "--kernel-only", "--plan-only",
        "--out-dir", out_s.as_str(),
    ]);
    assert!(out.status.success(), "auto accel boot plan failed: {}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("accel: "), "missing accel report: {}", text);
    let native_host = (cfg!(target_os = "linux") && cfg!(target_arch = "aarch64"))
        || (cfg!(target_os = "macos") && cfg!(target_arch = "aarch64"));
    if native_host {
        assert!(
            text.contains("accel: kvm") || text.contains("accel: hvf") || text.contains("using MTTCG instead"),
            "native host must report KVM/HVF or an honest QEMU fallback: {}", text
        );
    } else {
        assert!(text.contains("accel: tcg"), "cross-arch host must report TCG: {}", text);
        assert!(text.contains("emulation, not hardware acceleration"), "missing MTTCG disclaimer: {}", text);
    }

    let wrong = if cfg!(all(target_os = "linux", target_arch = "aarch64")) || !native_host {
        "hvf"
    } else {
        "kvm"
    };
    let out = run(&[
        "boot", "--generation", "s",
        "--generations", manifest_s.as_str(),
        "--accel", wrong,
        "--headless", "--kernel-only", "--plan-only",
        "--out-dir", out_s.as_str(),
    ]);
    assert!(!out.status.success(), "--accel {} must fail cleanly on this host", wrong);
    assert!(
        stderr(&out).contains("needs a") || stderr(&out).contains("does not provide"),
        "unexpected accel error: {}", stderr(&out)
    );
}
