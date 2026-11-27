use anyhow::Result;
use selene_fastboot::{FastbootClient, MemoryBackend, serve_with_listener};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

#[test]
fn tcp_client_and_server_complete_a_fastboot_session() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let backend = Arc::new(Mutex::new(MemoryBackend::with_fastboot_defaults()));
    let server_backend = backend.clone();
    let server = thread::spawn(move || serve_with_listener(listener, server_backend, 1));

    let mut client = FastbootClient::connect(addr)?;
    assert_eq!(client.getvar("version")?, "0.5");
    let vars = client.getvar_all()?;
    assert!(vars.iter().any(|(k, _)| k == "partition-size:boot_a"));
    client.download(b"TCP-PAYLOAD")?;
    client.flash("boot")?;
    client.erase("boot")?;
    client.set_active("b")?;
    assert_eq!(client.getvar("current-slot")?, "b");
    client.continue_boot()?;
    let _ = client.shutdown();

    server
        .join()
        .map_err(|_| anyhow::anyhow!("server thread panicked"))??;
    let b = backend.lock().unwrap();
    assert_eq!(b.flashed.len(), 1);
    assert_eq!(b.erased, vec!["boot".to_string()]);
    assert_eq!(b.active_slot, "b");
    assert!(b.continued);
    Ok(())
}
