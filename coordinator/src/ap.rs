//! Optional Linux AP role. Offline adoption fences the pilot before any
//! upstream transmission. A missing or partial adoption cannot auto-start.
#[path = "../../crates/ziggurat-server/src/ap_enrollment.rs"]
mod enrollment;
#[path = "../../crates/ziggurat-server/src/slot2_uart.rs"]
mod slot2_uart;

use crate::store::router::RouteCheckpoint;
use crate::{Error, Storage, Store, store};
use clap::Parser;
use fabric_rcp::{ApIdentity, SpinelPhy};
use fabric_transport::{ZloePhy, Zls2Peer};
use fabric_wire as proto;
use std::fs::{self, File};
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::timeout;
use ziggurat_driver::runtime::{TokioRuntime, TokioSpawner};
use ziggurat_driver::zigbee_stack::Tunables;
use ziggurat_driver::ziggurat::Ziggurat;
use ziggurat_driver::ziggurat_zigbee::zcl::application::Application;
use ziggurat_ieee_802154::types::Nwk;
use ziggurat_phy::RadioPhy;

type Phy = ZloePhy<SpinelPhy<TokioRuntime>>;
type Driver<P> = Ziggurat<ZloePhy<P>, TokioRuntime, Storage>;

#[derive(Parser)]
struct Options {
    #[command(flatten)]
    kit: enrollment::Args,
    /// Private address on this AP for the authenticated UDP socket.
    #[arg(long)]
    local_ip: Ipv4Addr,
    /// One-way offline transfer of a stopped AP. Does not open a radio.
    #[arg(long, conflicts_with = "check")]
    adopt: bool,
}

pub(crate) fn driver<P: RadioPhy>(
    phy: Arc<ZloePhy<P>>,
    db: Store,
) -> Result<(Driver<P>, RouteCheckpoint), Error> {
    let store = Storage::arm(db)?;
    let routes = store.ap_routes();
    phy.set_ingress_guard(store.ingress(None))?;
    Ok((
        Ziggurat::new(phy, TokioSpawner::default(), Application::default, |_| {
            store
        }),
        routes,
    ))
}

// Take a final snapshot after the driver stops changing its tables.
pub(crate) async fn shutdown<P: RadioPhy>(
    z: &Driver<P>,
    routes: &RouteCheckpoint,
) -> Result<(), Error> {
    let stack = z.stack();
    z.shutdown().await?;
    if let Some(stack) = stack {
        routes.save(&stack)?;
    }
    Ok(())
}

async fn operate(phy: &Arc<Phy>, db: Store, kit: &enrollment::Args) -> Result<(), Error> {
    let radio = phy.inner();
    radio.verify_idle().await?;
    radio.diagnostics().await?;
    ApIdentity::new(kit.factory_eui, kit.ap_eui)?.check(radio.hw_address().await?, kit.ap_eui)?;
    let (z, routes) = driver(phy.clone(), db)?;
    let serve = async {
        let result = async {
            timeout(Duration::from_secs(25), z.start()).await??;
            println!("AP_STARTED");
            let mut ticks = tokio::time::interval(Duration::from_secs(1));
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut count = 0;
            let mut uplink = crate::uplink::Uplink::default();
            loop {
                ticks.tick().await;
                if radio.access_point_failed() {
                    return Err::<(), Error>("AP stack or radio fault".into());
                }
                let stack = z.stack().ok_or("AP stack stopped")?;
                if store::present(&kit.dir.join("stop"))? {
                    break Ok(());
                }
                if phy.take_uplink_failure() {
                    uplink.failed(&stack);
                }
                routes.save(&stack)?;
                if count == 0 {
                    println!("AP_HEALTH {}", phy.stats().ok_or("missing transport")?);
                }
                count = (count + 1) % 30;
            }
        }
        .await;
        let stopped = timeout(Duration::from_secs(8), shutdown(&z, &routes)).await;
        timeout(Duration::from_secs(20), radio.stop_access_point()).await??;
        println!("AP_IDLE");
        result?;
        stopped??;
        Ok(())
    };
    tokio::select! {
        _ = z.run() => Err("AP driver exited".into()),
        result = serve => result,
    }
}

pub(super) async fn run(args: Vec<String>) -> Result<(), Error> {
    let options = Options::try_parse_from(args)?;
    let a = &options.kit;
    let dir = &a.dir;
    let retired = dir.join("router.retired");
    let adopted = store::present(&retired)?;
    let (_lock, snapshot, _) = enrollment::open(a, adopted)?;
    let (rows, replay) = store::router::convert(&snapshot, a.coordinator())?;
    let peer = Zls2Peer {
        eui64: a.coordinator(),
        nwk: Nwk(0),
        addr: (a.coordinator_ip, 19790).into(),
        state: dir.join("router.state"),
    };
    Zls2Peer::check_lan(options.local_ip, a.ap_eui, std::slice::from_ref(&peer))?;
    let path = dir.join("router.upstream");
    if options.adopt || a.check {
        peer.check_router()?;
    }
    if !adopted {
        if store::present(&path)? {
            return Err("incomplete AP transfer".into());
        }
        if a.check {
            println!("AP_BINDING_OK");
            return Ok(());
        }
        if !options.adopt {
            return Err("offline AP adoption required".into());
        }
        let _db = Store::create_with_replay(&path, rows, replay)?;
        fs::rename(dir.join("router.snapshot"), retired)?;
        File::open(dir)?.sync_all()?;
        println!("AP_ADOPTED");
        return Ok(());
    }
    if options.adopt {
        return Err("AP already adopted".into());
    }
    let db = Store::open(&path)?;
    db.verify_router(&rows, &replay)?;
    if a.check {
        println!("AP_BINDING_OK");
        return Ok(());
    }
    let pins = ApIdentity::new(a.factory_eui, a.ap_eui)?;
    let uart = slot2_uart::inherited().map_err(|e| e.to_string())?;
    // The APS duplicate cache can outlive the previous process.
    if db
        .entries()
        .iter()
        .any(|r| matches!(r, crate::Row::ApsFrameCounter(n) if *n != 0))
    {
        tokio::time::sleep(Tunables::default().aps_duplicate_rejection_timeout()).await;
    }
    if store::present(&dir.join("stop"))? {
        return Err("stop requested".into());
    }
    let radio = SpinelPhy::access_point(pins, snapshot.config.state.tx_power);
    let phy = Arc::new(Phy::new_router(radio, options.local_ip, peer, a.ap_eui, a.nwk).await?);
    phy.set_extended_pan_id(snapshot.config.state.extended_pan_id);
    tokio::select! {
        error = phy.inner().run(slot2_uart::Serial(&uart), slot2_uart::Serial(&uart)) => Err(error.into()),
        result = operate(&phy, db, a) => result,
    }
}

#[cfg(test)]
mod tests;
