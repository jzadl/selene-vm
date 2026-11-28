use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Output};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn run(bin: &Path, args: &[String], workdir: &Path) -> Output {
    ProcessCommand::new(bin)
        .args(args)
        .current_dir(workdir)
        .output()
        .unwrap_or_else(|e| panic!("running {:?}: {}", args, e))
}

fn expect_ok(out: &Output, needle: &str) {
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "command failed: stdout={}\nstderr={}",
        stdout,
        stderr
    );
    assert!(
        stdout.contains(needle),
        "stdout missing {:?}: {}\nstderr={}",
        needle,
        stdout,
        stderr
    );
}

fn s(value: &Path) -> String {
    value.to_string_lossy().to_string()
}

#[test]
fn phase2_end_to_end_acceptance() {
    let root = root();
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_selene-vm"));
    let profile = root.join("selene.toml");
    let fixture = root.join("fixtures/selene-scatter-stub.txt");
    let scenario = root.join("crates/selene-testkit/scenarios/phase2.toml");
    let temp = tempfile::tempdir().unwrap();
    let device_dir = temp.path().join("device");
    let selftest_out = temp.path().join("selftest.txt");
    let scatter_out = temp.path().join("scatter.json");

    let out = run(&bin, &vec!["fastboot".into(), "status".into()], &root);
    expect_ok(&out, "IMPLEMENTED");

    let out = run(&bin, &vec!["brom".into(), "status".into()], &root);
    expect_ok(&out, "UNSUPPORTED");

    let out = run(
        &bin,
        &vec![
            "device".into(),
            "create".into(),
            "phase2-it".into(),
            "--dir".into(),
            s(&device_dir),
            "--profile".into(),
            s(&profile),
        ],
        &root,
    );
    expect_ok(&out, "Created virtual device");

    let out = run(
        &bin,
        &vec![
            "gpt".into(),
            "create".into(),
            "--device".into(),
            "phase2-it".into(),
            "--dir".into(),
            s(&device_dir),
        ],
        &root,
    );
    expect_ok(&out, "wrote GPT");

    let out = run(
        &bin,
        &vec![
            "fastboot".into(),
            "selftest".into(),
            "--dir".into(),
            s(&device_dir),
            "--profile".into(),
            s(&profile),
            "--out".into(),
            s(&selftest_out),
        ],
        &root,
    );
    expect_ok(&out, "selftest complete");
    assert!(selftest_out.is_file());
    assert!(std::fs::read_to_string(&selftest_out)
        .unwrap()
        .contains("set_active:b"));

    let out = run(
        &bin,
        &vec![
            "brom".into(),
            "parse-scatter".into(),
            s(&fixture),
            "--out".into(),
            s(&scatter_out),
        ],
        &root,
    );
    expect_ok(&out, "parsed 61 scatter entries");
    assert!(scatter_out.is_file());

    // Conformance must accept [PASS] (real fastboot present) or [SKIP]
    // (binary absent), and must fail on [FAIL] or a missing line.
    let out = run(&bin, &vec!["fastboot".into(), "conformance".into()], &root);
    {
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(out.status.success(), "fastboot conformance failed: {}\n{}", stdout, stderr);
        assert!(
            stdout.contains("[PASS]") || stdout.contains("[SKIP]"),
            "fastboot conformance must print [PASS] or [SKIP]: {}",
            stdout
        );
        assert!(
            !stdout.contains("[FAIL]"),
            "fastboot conformance must not print [FAIL]: {}",
            stdout
        );
    }

    let out = run(&bin, &vec!["brom".into(), "conformance".into()], &root);
    {
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(out.status.success(), "brom conformance failed: {}\n{}", stdout, stderr);
        assert!(
            stdout.contains("[PASS]") || stdout.contains("[SKIP]"),
            "brom conformance must print [PASS] or [SKIP]: {}",
            stdout
        );
        assert!(
            !stdout.contains("[FAIL]"),
            "brom conformance must not print [FAIL]: {}",
            stdout
        );
    }

    let out = run(
        &bin,
        &vec![
            "testkit".into(),
            "run".into(),
            "--scenario".into(),
            s(&scenario),
            "--selene-vm".into(),
            s(&bin),
            "--workdir".into(),
            s(&root),
        ],
        &root,
    );
    expect_ok(&out, "phase2");
    expect_ok(&out, "steps passed");
}
