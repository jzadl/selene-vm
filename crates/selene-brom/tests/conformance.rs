use std::process::Command;

#[test]
fn mtkclient_conformance_skips_when_module_is_absent() {
    match Command::new("python3")
        .args(["-c", "import mtkclient; print('ok')"])
        .output()
    {
        Ok(out) if out.status.success() => {
            println!("SKIP: mtkclient module present; real hardware conformance still requires a device");
        }
        _ => {
            println!("SKIP: mtkclient module unavailable; real hardware conformance SKIP");
        }
    }
}
