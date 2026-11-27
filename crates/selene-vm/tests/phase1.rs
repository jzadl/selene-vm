//! Phase 1 end-to-end integration test.
//!
//! This test drives the real `selene-vm` binary with Cargo's
//! `CARGO_BIN_EXE_selene-vm` path. It uses only temporary host files and
//! synthetic STUB images; no physical device or external Android tool is used.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_selene-vm"))
}

fn s(v: impl ToString) -> String {
    v.to_string()
}

fn run(args: &[String], cwd: &Path) -> Output {
    Command::new(bin())
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("running selene-vm")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).to_string()
}

fn assert_ok(out: &Output, label: &str) {
    assert!(
        out.status.success(),
        "{} failed (exit {:?})\nstdout:\n{}\nstderr:\n{}",
        label,
        out.status.code(),
        stdout(out),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn copy_dir(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for e in fs::read_dir(src).unwrap() {
        let e = e.unwrap();
        assert!(e.file_type().unwrap().is_file(), "synthetic build output has no subdirectories");
        fs::copy(e.path(), dst.join(e.file_name())).unwrap();
    }
}

fn image(args: &[String], root: &Path) -> Output {
    run(args, root)
}

#[test]
fn phase1_end_to_end_acceptance() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/selene-getvar-ref1.txt");
    assert!(fixture.is_file(), "REF-DUMP-1 fixture must exist");

    let profile = root.join("selene.toml");
    let build = root.join("build-out");
    let bad_build = root.join("build-bad");
    let devdir = root.join("device");
    let name = "phase1-it";

    let out = image(&[
        s("import-getvar"), s(fixture.display()), s("--out"), s(profile.display()),
    ], root);
    assert_ok(&out, "import-getvar");
    assert!(stdout(&out).contains("204 getvar entries, 61 partitions"));

    let out = image(&[
        s("getvar-export"), s("--profile"), s(profile.display()),
        s("--diff"), s(fixture.display()),
    ], root);
    assert_ok(&out, "getvar-export --diff");
    assert!(stdout(&out).contains("zero differences"));

    let out = image(&[s("profile-validate"), s("--profile"), s(profile.display())], root);
    assert_ok(&out, "profile-validate");
    let text = stdout(&out);
    assert!(text.contains("asymmetric tee_a=0x600000 / tee_b=0x500000 preserved"));
    assert!(text.contains("asymmetric logo_a=0x800000 / logo_b=0x880000 preserved"));
    assert!(text.contains("WARN"));

    let out = image(&[
        s("fixtures"), s("make-build"), s("--out"), s(build.display()),
        s("--profile"), s(profile.display()),
    ], root);
    assert_ok(&out, "fixtures make-build");
    assert!(stdout(&out).contains("wrote synthetic build output"));

    let out = image(&[
        s("device"), s("create"), s(name), s("--dir"), s(devdir.display()),
        s("--profile"), s(profile.display()),
    ], root);
    assert_ok(&out, "device create");
    assert!(stdout(&out).contains("Created virtual device"));

    let out = image(&[
        s("gpt"), s("create"), s("--device"), s(name), s("--dir"), s(devdir.display()),
        s("--profile"), s(profile.display()),
    ], root);
    assert_ok(&out, "gpt create");
    assert!(stdout(&out).contains("wrote GPT"));

    let out = image(&[
        s("gpt"), s("verify"), s("--device"), s(name), s("--dir"), s(devdir.display()),
        s("--profile"), s(profile.display()),
    ], root);
    assert_ok(&out, "gpt verify");
    assert!(stdout(&out).contains("primary and backup GPT headers"));

    let out = image(&[
        s("flash-offline"), s(build.display()), s("--device"), s(name),
        s("--dir"), s(devdir.display()), s("--profile"), s(profile.display()),
    ], root);
    assert_ok(&out, "flash-offline");
    assert!(stdout(&out).contains("flash-offline complete"));

    let out = image(&[
        s("doctor"), s(build.display()), s("--device"), s(name),
        s("--dir"), s(devdir.display()), s("--profile"), s(profile.display()),
    ], root);
    assert_ok(&out, "doctor");
    assert!(stdout(&out).contains("PASS"));
    assert!(stdout(&out).contains("0 FAIL"));

    // Snapshot -> wipe -> restore must return the synthetic userdata marker.
    let before = root.join("before.bin");
    let wiped = root.join("wiped.bin");
    let restored = root.join("restored.bin");
    let out = image(&[
        s("image"), s("read"), s("userdata"), s("--length"), s("16"),
        s("--out"), s(before.display()), s("--device"), s(name), s("--dir"), s(devdir.display()),
    ], root);
    assert_ok(&out, "image read before snapshot");
    assert_eq!(fs::read(&before).unwrap(), vec![0x33u8; 16]);

    let out = image(&[
        s("image"), s("snapshot"), s("before-wipe"), s("--device"), s(name),
        s("--dir"), s(devdir.display()),
    ], root);
    assert_ok(&out, "image snapshot");

    let out = image(&[
        s("device"), s("wipe"), s(name), s("userdata"), s("--length"), s("4096"),
        s("--dir"), s(devdir.display()), s("--profile"), s(profile.display()),
    ], root);
    assert_ok(&out, "device wipe");

    let out = image(&[
        s("image"), s("read"), s("userdata"), s("--length"), s("16"),
        s("--out"), s(wiped.display()), s("--device"), s(name), s("--dir"), s(devdir.display()),
    ], root);
    assert_ok(&out, "image read after wipe");
    assert_eq!(fs::read(&wiped).unwrap(), vec![0u8; 16]);

    let out = image(&[
        s("image"), s("restore"), s("before-wipe"), s("--device"), s(name),
        s("--dir"), s(devdir.display()),
    ], root);
    assert_ok(&out, "image restore");

    let out = image(&[
        s("image"), s("read"), s("userdata"), s("--length"), s("16"),
        s("--out"), s(restored.display()), s("--device"), s(name), s("--dir"), s(devdir.display()),
    ], root);
    assert_ok(&out, "image read after restore");
    assert_eq!(fs::read(&restored).unwrap(), vec![0x33u8; 16]);

    // A corrupt boot.img header must be caught by doctor and fail the command.
    copy_dir(&build, &bad_build);
    let boot_path = bad_build.join("boot.img");
    let mut boot = fs::read(&boot_path).unwrap();
    boot[0] = 0x00;
    fs::write(&boot_path, boot).unwrap();
    let out = image(&[
        s("doctor"), s(bad_build.display()), s("--profile"), s(profile.display()),
    ], root);
    assert!(!out.status.success(), "doctor must fail on a corrupt boot.img header");
    assert!(stdout(&out).contains("boot.img header is corrupt"));

    // A broken vbmeta hash must fail with the locked/unlocked explanation.
    let vb = fs::read(build.join("vbmeta.img")).unwrap();
    let mut bad_vb = vb.clone();
    bad_vb[256] ^= 0xff; // AVB_VBMETA_HEADER_SIZE: first byte of stored hash
    let bad_vb_path = root.join("vbmeta-bad.img");
    fs::write(&bad_vb_path, bad_vb).unwrap();
    let out = image(&[
        s("avb"), s("verify"), s(bad_vb_path.display()),
        s("--partition-image"), s(build.join("system.img").display()),
        s("--profile"), s(profile.display()),
    ], root);
    assert!(!out.status.success(), "avb verify must fail on a broken vbmeta hash");
    let text = stdout(&out);
    assert!(text.contains("vbmeta hash MISMATCH"));
    assert!(text.contains("LOCKED"));
    assert!(text.contains("UNLOCKED"));
}
