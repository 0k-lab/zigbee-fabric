//! Linux bench helper. A separate owner guard must fence the coordinator,
//! hold the Slot 2 lock, configure the UART and pass it as nonblocking stdin.
//! This process never opens a serial device or starts a network.
use clap::Parser;
#[path = "../slot2_uart.rs"]
mod slot2_uart;
use slot2_uart::Serial;
use std::time::Duration;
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
    /// Exercise and clear the volatile short and extended source match tables.
    #[arg(long)]
    source_match: bool,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    let pins = ApIdentity::new(args.factory_eui, args.ap_eui)?;
    let port = slot2_uart::inherited()?;
    let phy = SpinelPhy::<TokioRuntime>::new();
    let check = async {
        if args.source_match {
            phy.probe_source_match(pins).await?;
            Ok::<_, ziggurat_phy::RadioError>("SOURCE_MATCH_PROBE_OK")
        } else {
            phy.probe_ap_address(pins).await?;
            Ok("MAC_PROBE_OK")
        }
    };
    let message = tokio::select! {
        error = phy.run(Serial(&port), Serial(&port)) => return Err(error.into()),
        result = tokio::time::timeout(Duration::from_secs(25), check) => result??,
    };
    println!("{message} cycles=2 idle=1");
    Ok(())
}
