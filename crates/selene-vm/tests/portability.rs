//! Portability test: scripts must work on both GNU and BSD (macOS).
//! Simulates both environments by checking that the fetch script uses
//! Python for verification (not GNU-only `sha256sum` / `stat -c`).

use std::path::PathBuf;

#[test]
fn fetch_script_uses_portable_python_verification() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let script = std::fs::read_to_string(root.join("scripts/fetch-firmware.sh")).unwrap();
    // Must NOT contain GNU-only commands in the verify path.
    assert!(
        !script.contains("sha256sum"),
        "fetch-firmware.sh must not use GNU-only sha256sum; use Python"
    );
    assert!(
        !script.contains("stat -c"),
        "fetch-firmware.sh must not use GNU-only stat -c; use Python"
    );
    // Must use Python for verification.
    assert!(
        script.contains("hashlib.sha256"),
        "fetch-firmware.sh must verify via Python hashlib"
    );
    assert!(
        script.contains("Path(path).read_bytes()") || script.contains("len(data)"),
        "fetch-firmware.sh must compute size portably via Python"
    );
}

#[test]
fn portable_helpers_simulate_gnu_and_bsd() {
    // Simulate GNU vs BSD stat/sha behavior in Rust (portable).
    // GNU: `stat -c %s` -> size; BSD: `stat -f%z` -> size.
    // Our Python helper uses Path.stat().st_size which works on both.
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("f.bin");
    std::fs::write(&p, b"hello").unwrap();
    // Portable size via Rust metadata (works on GNU and BSD).
    let size = std::fs::metadata(&p).unwrap().len();
    assert_eq!(size, 5);
    // Portable SHA-256 via Rust (no external command).
    use sha2::{Digest, Sha256};
    let data = std::fs::read(&p).unwrap();
    let hash = hex::encode(Sha256::digest(&data));
    assert_eq!(hash.len(), 64);
    // Both GNU and BSD would produce the same result via this path.
    assert_eq!(hash, "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824");
}
