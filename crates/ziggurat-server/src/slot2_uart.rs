//! Inherited Slot 2 UART. The site guard owns the lock and termios.
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use tokio::io::{Interest, unix::AsyncFd};

pub struct Uart {
    fd: AsyncFd<File>,
}

impl Uart {
    fn register(file: File) -> io::Result<Self> {
        // SAFETY: File owns a stable open descriptor. Keep the registration
        // private so callers cannot replace the File through get_mut().
        let fd = unsafe { AsyncFd::register(file) }?;
        Ok(Self { fd })
    }
}

pub struct Serial<'a>(pub &'a Uart);

impl embedded_io_async::ErrorType for Serial<'_> {
    type Error = io::Error;
}

impl embedded_io_async::Read for Serial<'_> {
    async fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0
            .fd
            .async_io(Interest::READABLE, |mut f| f.read(buf))
            .await
    }
}

impl embedded_io_async::Write for Serial<'_> {
    async fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .fd
            .async_io(Interest::WRITABLE, |mut f| f.write(buf))
            .await
    }

    async fn flush(&mut self) -> io::Result<()> {
        self.0.fd.get_ref().flush()
    }
}

pub fn inherited() -> Result<Uart, Box<dyn std::error::Error>> {
    let input = File::from(io::stdin().as_fd().try_clone_to_owned()?);
    let meta = input.metadata()?;
    // Linux ttyS2 is major 4, minor 66. Never accept a TCP bridge or Slot 1.
    if !cfg!(target_os = "linux") || !meta.file_type().is_char_device() || meta.rdev() != 0x442 {
        return Err("expected inherited Slot 2 UART on stdin".into());
    }
    let info = std::fs::read_to_string("/proc/self/fdinfo/0")?;
    let flags = info
        .lines()
        .find_map(|s| s.strip_prefix("flags:"))
        .ok_or("missing file flags")?;
    // Linux O_NONBLOCK and O_RDWR. A blocking read would defeat the timeout.
    if u32::from_str_radix(flags.trim(), 8)? & 0o4003 != 0o4002 {
        return Err("expected nonblocking read/write UART".into());
    }
    Ok(Uart::register(input)?)
}

#[cfg(test)]
#[tokio::test]
async fn registered_file_supports_split_io_and_closes_on_drop() {
    use embedded_io_async::{Read as _, Write as _};
    use std::os::{fd::OwnedFd, unix::net::UnixStream};

    let (local, mut peer) = UnixStream::pair().unwrap();
    local.set_nonblocking(true).unwrap();
    peer.set_nonblocking(true).unwrap();
    let uart = Uart::register(File::from(OwnedFd::from(local))).unwrap();
    let mut byte = [0];
    peer.write_all(b"r").unwrap();
    assert_eq!(Serial(&uart).read(&mut byte).await.unwrap(), 1);
    assert_eq!(byte, *b"r");
    assert_eq!(Serial(&uart).write(b"w").await.unwrap(), 1);
    peer.read_exact(&mut byte).unwrap();
    assert_eq!(byte, *b"w");
    drop(uart);
    assert_eq!(peer.read(&mut byte).unwrap(), 0);
}
