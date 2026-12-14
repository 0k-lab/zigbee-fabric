use std::io;

/// Type=notify. The coordinator holds its locks and has bound the local API.
/// APs may still be booting after a shared power loss.
#[cfg(target_os = "linux")]
pub fn notify_ready(socket: &std::ffi::OsStr) -> io::Result<()> {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::net::{SocketAddr, UnixDatagram};

    let addr = match socket.as_bytes() {
        [b'@', name @ ..] if !name.is_empty() => SocketAddr::from_abstract_name(name)?,
        [b'/', ..] => SocketAddr::from_pathname(socket)?,
        _ => return Err(io::Error::other("invalid NOTIFY_SOCKET")),
    };
    UnixDatagram::unbound()?.send_to_addr(b"READY=1", &addr)?;
    Ok(())
}

#[cfg(all(target_os = "linux", test))]
#[test]
fn manager_receives_readiness() {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixDatagram};

    let name = format!("ziggurat-test-{}", std::process::id());
    let address = SocketAddr::from_abstract_name(&name).unwrap();
    let manager = UnixDatagram::bind_addr(&address).unwrap();
    manager.set_nonblocking(true).unwrap();
    notify_ready(format!("@{name}").as_ref()).unwrap();
    let mut buf = [0; 64];
    let len = manager.recv(&mut buf).unwrap();
    assert_eq!(&buf[..len], b"READY=1");
    drop(manager);
    assert!(notify_ready(format!("@{name}").as_ref()).is_err());
    for invalid in ["", "@", "relative.sock"] {
        assert!(notify_ready(invalid.as_ref()).is_err());
    }
}
