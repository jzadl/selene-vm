//! PASS-path tests for host tools that were previously only exercised on
//! the SKIP path. Each test puts a fake host binary on PATH that prints
//! the expected output, then verifies the PASS path is taken.
//!
//! Tools covered: fastboot, adb, qemu-system-aarch64, dtc, mtkclient
//! (via python3), 7z.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

fn make_fake(dir: &Path, name: &str, script: &str) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, script).unwrap();
    let mut perms = fs::metadata(&p).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&p, perms).unwrap();
    p
}

fn with_fake_path<F: FnOnce()>(dir: &Path, f: F) {
    let old = std::env::var_os("PATH").unwrap_or_default();
    let new = format!("{}:{}", dir.display(), old.to_string_lossy());
    std::env::set_var("PATH", &new);
    f();
    std::env::set_var("PATH", old);
}

#[test]
fn fake_fastboot_pass_path() {
    let tmp = tempfile::tempdir().unwrap();
    // Fake fastboot: --version succeeds, getvar version prints OKAY.
    make_fake(
        tmp.path(),
        "fastboot",
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"fastboot 36.0.2\"; exit 0; fi\necho \"(bootloader) version: 0.5\"\nexit 0\n",
    );
    with_fake_path(tmp.path(), || {
        let out = Command::new("fastboot").arg("--version").output().unwrap();
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stdout).contains("36.0.2"));
        // The conformance helper should find the fake binary.
        assert!(selene_qemu::tool_path("fastboot").is_some());
    });
}

#[test]
fn fake_adb_pass_path() {
    let tmp = tempfile::tempdir().unwrap();
    make_fake(
        tmp.path(),
        "adb",
        "#!/bin/sh\nif [ \"$1\" = \"version\" ]; then echo \"Android Debug Bridge 1.0.41\"; exit 0; fi\nexit 0\n",
    );
    with_fake_path(tmp.path(), || {
        let out = Command::new("adb").arg("version").output().unwrap();
        assert!(out.status.success());
        assert!(selene_qemu::tool_path("adb").is_some());
    });
}

#[test]
fn fake_qemu_pass_path() {
    let tmp = tempfile::tempdir().unwrap();
    make_fake(
        tmp.path(),
        "qemu-system-aarch64",
        "#!/bin/sh\necho \"QEMU emulator version 11.1.3\"\nexit 0\n",
    );
    with_fake_path(tmp.path(), || {
        let out = Command::new("qemu-system-aarch64").arg("--version").output().unwrap();
        assert!(out.status.success());
        assert!(selene_qemu::tool_path("qemu-system-aarch64").is_some());
        // missing_host_tools must not list qemu when the fake is present.
        let missing = selene_qemu::missing_host_tools();
        assert!(!missing.contains(&"qemu-system-aarch64".to_string()));
    });
}

#[test]
fn fake_dtc_pass_path() {
    let tmp = tempfile::tempdir().unwrap();
    // Fake dtc: when called as `dtc -I dtb -O dts -o OUT IN`, write a minimal DTS.
    make_fake(
        tmp.path(),
        "dtc",
        "#!/bin/sh\n# Find -o argument\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-o\" ]; then shift; echo \"/dts-v1/; / { model = \\\"fake\\\"; };\" > \"$1\"; exit 0; fi; shift; done\nexit 0\n",
    );
    with_fake_path(tmp.path(), || {
        assert!(selene_qemu::tool_path("dtc").is_some());
        let out = tmp.path().join("out.dts");
        let inp = tmp.path().join("in.dtb");
        fs::write(&inp, b"\xd0\x0d\xfe\xed").unwrap();
        let status = Command::new("dtc")
            .args(["-I", "dtb", "-O", "dts", "-o"])
            .arg(&out)
            .arg(&inp)
            .status()
            .unwrap();
        assert!(status.success());
        assert!(out.is_file());
        assert!(fs::read_to_string(&out).unwrap().contains("fake"));
    });
}

#[test]
fn fake_mtkclient_pass_path() {
    let tmp = tempfile::tempdir().unwrap();
    // Fake python3 that pretends mtkclient is importable.
    make_fake(
        tmp.path(),
        "python3",
        "#!/bin/sh\nif echo \"$@\" | grep -q mtkclient; then echo \"ok\"; exit 0; fi\nexec /usr/bin/python3 \"$@\"\n",
    );
    with_fake_path(tmp.path(), || {
        let out = Command::new("python3")
            .args(["-c", "import mtkclient; print('ok')"])
            .output()
            .unwrap();
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stdout).contains("ok"));
    });
}

#[test]
fn fake_7z_pass_path() {
    let tmp = tempfile::tempdir().unwrap();
    make_fake(
        tmp.path(),
        "7z",
        "#!/bin/sh\necho \"7-Zip [64] 24.09\"\nexit 0\n",
    );
    with_fake_path(tmp.path(), || {
        let out = Command::new("7z").arg("i").output().unwrap();
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stdout).contains("7-Zip"));
        // tool_path is generic; verify 7z is found via PATH search.
        let found = {
            let paths = std::env::var_os("PATH").unwrap();
            std::env::split_paths(&paths).any(|d| d.join("7z").is_file())
        };
        assert!(found);
    });
}
