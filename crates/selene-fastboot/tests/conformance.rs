use selene_fastboot::fastboot_binary_conformance;
use std::process::Command;

#[test]
fn external_fastboot_conformance_skips_when_binary_is_absent() {
    match Command::new("fastboot").arg("--version").output() {
        Ok(_) => {
            // A real host binary exists. Do not turn a unit test into a
            // hardware-in-the-loop test; the CLI conformance command covers it.
            println!("SKIP: external fastboot present; automated unit run does not invoke hardware conformance");
        }
        Err(_) => {
            let line = fastboot_binary_conformance().unwrap();
            assert!(line.contains("SKIP"), "{}", line);
            println!("{}", line);
        }
    }
}
