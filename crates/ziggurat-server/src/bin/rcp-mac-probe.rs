//! Linux bench helper. A separate owner guard must fence the coordinator,
//! hold the Slot 2 lock, configure the UART and pass it as nonblocking stdin.
//! This process never opens a serial device or starts a network.
use clap::Parser;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::time::Duration;
use tokio::io::{Interest, unix::AsyncFd};
use ziggurat_driver::runtime::TokioRuntime;
use ziggurat_driver::ziggurat_ieee_802154::types::Eui64;
use ziggurat_phy_spinel::{ApIdentity, SpinelPhy};

#[derive(Parser)]
#[command(about = "Check volatile Slot 2 MAC addressing on a fenced, sleeping RCP")]
struct Args {
    #[arg(long, value_parser = Eui64::try_from_hex)]
    factory_eui: Eui64,
    #[arg(long, value_parser = Eui64::try_from_hex)]
    ap_eui: Eui64,
}

struct Serial<'a>(&'a AsyncFd<File>);

impl embedded_io_async::ErrorType for Serial<'_> {
    type Error = io::Error;
}

impl embedded_io_async::Read for Serial<'_> {
    async fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0
            .async_io(Interest::READABLE, |mut f| f.read(buf))
            .await
    }
}

impl embedded_io_async::Write for Serial<'_> {
    async fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .async_io(Interest::WRITABLE, |mut f| f.write(buf))
            .await
    }

    async fn flush(&mut self) -> io::Result<()> {
        self.0.get_ref().flush()
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    let pins = ApIdentity::new(args.factory_eui, args.ap_eui)?;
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
    let port = AsyncFd::new(input)?;
    let phy = SpinelPhy::<TokioRuntime>::new();
    tokio::select! {
        error = phy.run(Serial(&port), Serial(&port)) => return Err(error.into()),
        result = tokio::time::timeout(Duration::from_secs(25), phy.probe_ap_address(pins)) => result??,
    }
    println!("MAC_PROBE_OK cycles=2 idle=1");
    Ok(())
}
