//! Supervised, headless lab AP. No client socket, discovery or provisioning.
//! A site guard must fence the old coordinator and own the inherited UART.
#[path = "../slot2_uart.rs"]
mod slot2_uart;

use clap::Parser;
use ring::digest::{Context, SHA256, digest};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::net::Ipv4Addr;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::timeout;
use ziggurat_driver::runtime::{TokioRuntime, TokioSpawner};
use ziggurat_driver::zigbee_stack::{Tunables, ZigbeeStack};
use ziggurat_driver::ziggurat_ieee_802154::types::{Eui64, Nwk};
use ziggurat_phy_spinel::{ApIdentity, SpinelPhy};
use ziggurat_phy_zloe::{ZloePhy, Zls2Peer};
use ziggurat_protocol as proto;
use ziggurat_zigbee::zcl::application::Application;

type Error = Box<dyn std::error::Error>;
type Phy = ZloePhy<SpinelPhy<TokioRuntime>>;
type Stack = ZigbeeStack<Phy, TokioRuntime>;

#[derive(Parser)]
struct Args {
    #[arg(long)]
    dir: PathBuf,
    #[arg(long, value_parser = Eui64::try_from_hex)]
    factory_eui: Eui64,
    #[arg(long, value_parser = Eui64::try_from_hex)]
    ap_eui: Eui64,
    #[arg(long, value_parser = Nwk::try_from_hex)]
    nwk: Nwk,
    #[arg(long)]
    coordinator_ip: Ipv4Addr,
    /// SHA-256 pin derived independently during enrollment.
    #[arg(long)]
    binding: String,
    /// Validate the enrollment without touching the radio, network or files.
    #[arg(long)]
    check: bool,
}

// Cover the immutable network settings and both ends of the transport.
// The two evolving counters are covered by the checkpoint instead.
fn binding(radio: &[u8], peer: &[u8], transport: &[u8], snapshot: &[u8]) -> String {
    let mut hash = Context::new(&SHA256);
    for part in [
        radio,
        peer,
        &transport[..40],
        &snapshot[..42],
        &snapshot[46..81],
    ] {
        hash.update(part);
    }
    hash.finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn read(dir: &Path, name: &str) -> Result<Vec<u8>, Error> {
    let path = dir.join(name);
    let m = path.symlink_metadata()?;
    if !m.is_file()
        || m.mode() & 0o7777 != 0o600
        || m.nlink() != 1
        || m.uid() != dir.metadata()?.uid()
        || m.len() > 16384
    {
        return Err("expected a private AP record".into());
    }
    Ok(fs::read(path)?)
}

fn durable(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), Error> {
    let tmp = dir.join(format!("{name}.pending"));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    fs::rename(tmp, dir.join(name))?;
    File::open(dir)?.sync_all()?;
    Ok(())
}

struct Ledger<'a> {
    args: &'a Args,
    last: Vec<u8>,
    limits: (u32, u32),
    _lock: File,
}

fn limits(s: &proto::RouterSnapshot) -> (u32, u32) {
    let n = &s.config.state;
    (n.network_key_tx_counter, n.aps_frame_counter)
}

impl<'a> Ledger<'a> {
    fn open(a: &'a Args) -> Result<(Self, proto::RouterSnapshot), Error> {
        let d = &a.dir;
        let m = d.symlink_metadata()?;
        if !m.is_dir()
            || m.mode() & 0o7777 != 0o700
            || d.canonicalize()? != *d
            || d.join("stop").try_exists()?
        {
            return Err("invalid AP directory or stop requested".into());
        }
        let radio = read(d, "radio.bin")?;
        let lock = File::open(d.join("radio.bin"))?;
        lock.try_lock()?;
        let peer = read(d, "peer.bin")?;
        let state = read(d, "router.state")?;
        let last = read(d, "router.snapshot")?;
        let saved: proto::RouterSnapshot = proto::parse(&last).ok_or("invalid snapshot")?;
        let s = &saved.config.state;
        let pins = ApIdentity::new(a.factory_eui, a.ap_eui)?;
        pins.check(
            Eui64::from_be_bytes(radio.as_slice().try_into()?),
            s.ieee_address,
        )?;
        let mut expected = [0u8; 43];
        expected[..8].copy_from_slice(&a.factory_eui.to_bytes());
        expected[8..16].copy_from_slice(&s.extended_pan_id.to_bytes());
        expected[18] = 1;
        expected[19..35].copy_from_slice(&a.coordinator_ip.to_ipv6_mapped().octets());
        expected[35..37].copy_from_slice(&19790u16.to_le_bytes());
        if state.len() != 64
            || state[32] & 128 == 0
            || peer != expected
            || !a.coordinator_ip.is_private()
            || !saved.supported()
            || proto::encode_router_snapshot(&saved).as_ref() != Some(&last)
            || saved.config.role != proto::NodeRole::Router
            || saved.config.source_routing
            || saved.config.depth != 1
            || s.nwk_address != a.nwk
            || !(1..0xfff8).contains(&a.nwk.0)
            || s.channel != 25
            || s.tx_power != -10
            || binding(&radio, &peer, &state, &last) != a.binding
        {
            return Err("AP enrollment mismatch".into());
        }
        let limits = limits(&saved);
        // The provisioning host seals the first snapshot. An interrupted update
        // requires review. Never silently repair a mismatch from an old copy.
        if read(d, "router.seal")? != digest(&SHA256, &last).as_ref()
            || ["router.snapshot.pending", "router.seal.pending"]
                .iter()
                .any(|x| d.join(x).symlink_metadata().is_ok())
            || (limits != (0, 0) && !d.join("router.state.floor").is_file())
        {
            return Err("unsealed AP or interrupted checkpoint".into());
        }
        Ok((
            Self {
                args: a,
                last,
                limits,
                _lock: lock,
            },
            saved,
        ))
    }
    fn sync<P: ziggurat_phy::RadioPhy>(
        &mut self,
        saved: &proto::RouterSnapshot,
        stack: &ZigbeeStack<P, TokioRuntime>,
    ) -> Result<(), Error> {
        let (nwk, aps) = limits(saved);
        let dir = &self.args.dir;
        let next = proto::encode_router_snapshot(saved).ok_or("oversize snapshot")?;
        if next == self.last {
            return Ok(());
        }
        if nwk < self.limits.0
            || aps < self.limits.1
            || next.len() > 16384
            || next[..42] != self.last[..42]
            || next[46..81] != self.last[46..81]
            || read(dir, "router.snapshot")? != self.last
            || read(dir, "router.seal")? != digest(&SHA256, &self.last).as_ref()
        {
            return Err("AP state conflict".into());
        }
        durable(dir, "router.snapshot", &next)?;
        durable(dir, "router.seal", digest(&SHA256, &next).as_ref())?;
        if !stack.commit_frame_counter_lease(nwk, aps) {
            return Err("counter renewal failed".into());
        }
        self.last = next;
        self.limits = (nwk, aps);
        Ok(())
    }
}

async fn serve(phy: &Phy, stack: &Arc<Stack>, ledger: &mut Ledger<'_>) -> Result<(), Error> {
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut ticks = 0;
    loop {
        tick.tick().await;
        if phy.inner().access_point_failed() {
            return Err("AP radio fault".into());
        }
        let saved = proto::router_snapshot(&**stack).ok_or("reservation exhausted")?;
        ledger.sync(&saved, stack)?;
        if ticks == 0 {
            println!("AP_HEALTH {}", phy.stats().ok_or("missing transport")?);
        }
        ticks = (ticks + 1) % 30;
        if ledger.args.dir.join("stop").try_exists()? {
            return Ok(());
        }
    }
}
fn resume<P: ziggurat_phy::RadioPhy>(
    phy: Arc<P>,
    ledger: &mut Ledger<'_>,
    saved: &proto::RouterSnapshot,
) -> Result<Arc<ZigbeeStack<P, TokioRuntime>>, Error> {
    let stack = ZigbeeStack::new(
        phy,
        proto::network_config(&saved.config),
        Application::default(),
        Tunables::default(),
        TokioSpawner::default(),
    );
    // NetworkConfig seeds NWK only. APS has a separate outgoing counter.
    stack
        .state
        .core
        .lock()
        .aib
        .aps_security
        .restore_outgoing_frame_counter(saved.config.state.aps_frame_counter);
    if !proto::apply_router_snapshot(&*stack, saved) {
        return Err("restore rejected".into());
    }
    let reserved = proto::router_snapshot(&*stack).ok_or("initial reservation exhausted")?;
    if limits(&reserved).0 <= ledger.limits.0 || limits(&reserved).1 <= ledger.limits.1 {
        return Err("failed to advance both counters".into());
    }
    ledger.sync(&reserved, &stack)?;
    Ok(stack)
}

async fn operate(
    phy: &Arc<Phy>,
    mut ledger: Ledger<'_>,
    saved: proto::RouterSnapshot,
) -> Result<(), Error> {
    let a = ledger.args;
    phy.inner().verify_idle().await?;
    phy.inner().diagnostics().await?;
    let pins = ApIdentity::new(a.factory_eui, a.ap_eui)?;
    pins.check(
        phy.inner().hw_address().await?,
        saved.config.state.ieee_address,
    )?;
    let stack = resume(phy.clone(), &mut ledger, &saved)?;
    let outcome = async {
        timeout(Duration::from_secs(25), stack.start_network()).await??;
        println!("AP_STARTED");
        tokio::select! {
            _ = stack.run()=> Err::<(),Error>("stack exited".into()),
            result = serve(phy,&stack,&mut ledger)=>result,
        }
    }
    .await;
    let stopped = timeout(Duration::from_secs(8), stack.shutdown()).await;
    timeout(Duration::from_secs(20), phy.inner().stop_access_point()).await??;
    println!("AP_IDLE");
    stopped?;
    outcome
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let args = Args::parse();
    let (ledger, saved) = Ledger::open(&args)?;
    if args.check {
        println!("AP_BINDING_OK");
        return Ok(());
    }
    let pins = ApIdentity::new(args.factory_eui, args.ap_eui)?;
    let uart = slot2_uart::inherited()?;
    let peer = Zls2Peer {
        eui64: args.factory_eui,
        nwk: Nwk(0),
        addr: (args.coordinator_ip, 19790).into(),
        state: args.dir.join("router.state"),
    };
    let inner = SpinelPhy::<TokioRuntime>::access_point(pins);
    let phy = Arc::new(Phy::new_router(inner, peer, args.ap_eui, args.nwk).await?);
    phy.set_extended_pan_id(saved.config.state.extended_pan_id);
    tokio::select! {
        error=phy.inner().run(slot2_uart::Serial(&uart),slot2_uart::Serial(&uart))=>Err(error.into()),
        result=operate(&phy,ledger,saved)=>result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::DirBuilderExt;
    use ziggurat_driver::ziggurat_ieee_802154::types::{Key, PanId};
    use ziggurat_sim::SimMedium;

    #[tokio::test]
    async fn only_resume_sealed_ap() {
        let mut a = Args {
            dir: std::env::temp_dir()
                .canonicalize()
                .unwrap()
                .join(format!("slot2-ledger-{}", std::process::id())),
            factory_eui: Eui64::from_hex("0011223344556677"),
            ap_eui: Eui64::from_hex("0200000000000002"),
            nwk: Nwk(0x3142),
            coordinator_ip: Ipv4Addr::new(10, 11, 12, 13),
            binding: String::new(),
            check: true,
        };
        fs::DirBuilder::new().mode(0o700).create(&a.dir).unwrap();
        let state = proto::NetworkState {
            channel: 25,
            nwk_update_id: 0,
            pan_id: PanId(0x1234),
            extended_pan_id: Eui64([3; 8]),
            nwk_address: a.nwk,
            ieee_address: a.ap_eui,
            network_key: Key([6; 16]),
            network_key_seq: 0,
            network_key_tx_counter: 0,
            tc_link_key: Key(*b"ZigBeeAlliance09"),
            has_tclk_seed: false,
            tclk_seed: Key([0; 16]),
            tclk_flavor: proto::TclkFlavorId::ZStack,
            tx_power: -10,
            aps_frame_counter: 0,
        };
        let snapshot = proto::RouterSnapshot {
            version: proto::ROUTER_SNAPSHOT_VERSION,
            config: proto::ConfigurePayload {
                role: proto::NodeRole::Router,
                source_routing: false,
                depth: 1,
                state,
            },
            keys: vec![],
            children: vec![],
            addresses: vec![],
            routes: vec![],
            replay: vec![],
            aps_seq: None,
        };
        let raw = proto::encode_router_snapshot(&snapshot).unwrap();
        let radio = a.factory_eui.to_be_bytes();
        let mut peer = [0; 43];
        peer[..8].copy_from_slice(&a.factory_eui.to_bytes());
        peer[8..16].copy_from_slice(&[3; 8]);
        peer[18] = 1;
        peer[29..37].copy_from_slice(&[255, 255, 10, 11, 12, 13, 78, 77]);
        let mut transport = [0; 64];
        transport[..40].fill(130);
        for (name, data) in [
            ("router.snapshot", raw.as_slice()),
            ("router.seal", digest(&SHA256, &raw).as_ref()),
            ("peer.bin", &peer),
            ("radio.bin", &radio),
            ("router.state", &transport),
        ] {
            durable(&a.dir, name, data).unwrap();
        }
        assert!(Ledger::open(&a).is_err());
        a.binding = binding(&radio, &peer, &transport, &raw);
        let (mut log, saved) = Ledger::open(&a).unwrap();
        assert!(Ledger::open(&a).is_err());
        let medium = SimMedium::default();
        let stack = resume(Arc::new(medium.radio()), &mut log, &saved).unwrap();
        assert!(log.sync(&snapshot, &stack).is_err());
        stack.start_network().await.unwrap();
        let next = proto::router_snapshot(&*stack).unwrap();
        log.sync(&next, &stack).unwrap();
        stack.shutdown().await;
        drop(log);
        assert!(Ledger::open(&a).is_err());
        durable(&a.dir, "router.state.floor", &[1; 32]).unwrap();
        let (mut log, resumed) = Ledger::open(&a).unwrap();
        assert_eq!(limits(&resumed), limits(&next));
        let restarted = resume(Arc::new(medium.radio()), &mut log, &resumed).unwrap();
        assert!(log.limits.0 > limits(&next).0 && log.limits.1 > limits(&next).1);
        restarted.start_network().await.unwrap();
        restarted.shutdown().await;
        drop(log);
        durable(&a.dir, "router.snapshot", &raw).unwrap();
        assert!(Ledger::open(&a).is_err());

        // A valid seal cannot make an exhausted counter safe. Neither failure
        // may publish a replacement snapshot or consume the other counter.
        let exhausted = u32::MAX - proto::ROUTER_COUNTER_RESERVATION + 1;
        for (nwk, aps) in [(exhausted, 100), (100, exhausted)] {
            let mut near_end = resumed.clone();
            near_end.config.state.network_key_tx_counter = nwk;
            near_end.config.state.aps_frame_counter = aps;
            let bytes = proto::encode_router_snapshot(&near_end).unwrap();
            durable(&a.dir, "router.snapshot", &bytes).unwrap();
            durable(&a.dir, "router.seal", digest(&SHA256, &bytes).as_ref()).unwrap();
            let (mut log, saved) = Ledger::open(&a).unwrap();
            let err = resume(Arc::new(medium.radio()), &mut log, &saved)
                .err()
                .unwrap();
            assert_eq!(err.to_string(), "initial reservation exhausted");
            assert_eq!(log.limits, (nwk, aps));
            drop(log);
            assert_eq!(limits(&Ledger::open(&a).unwrap().1), (nwk, aps));
        }
        fs::remove_dir_all(a.dir).unwrap();
    }
}
