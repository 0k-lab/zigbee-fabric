//! Standalone Fabric coordinator. Never load a historical pilot backup here.
extern crate alloc;
#[cfg(feature = "linux-ap")]
mod ap;
mod client;
mod guard;
mod lan;
mod radio;
#[cfg(target_os = "linux")]
#[path = "../../crates/ziggurat-server/src/ready.rs"]
mod ready;
mod store;
#[cfg(test)]
mod tests;
#[cfg(any(test, feature = "linux-ap"))]
mod uplink;

use fabric_transport::{DenyList, ZloeConfig, ZloePhy, Zls2Peer};
use radio::EthernetOnly;
use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::Arc;
use store::{Storage, Store};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tokio::task::JoinHandle;
use ziggurat_driver::rng::{random_array, random_u16};
use ziggurat_driver::runtime::{TokioRuntime, TokioSpawner};
use ziggurat_driver::zigbee_stack::{
    NwkDeviceType, Persisted as Row, Tunables, WELL_KNOWN_LINK_KEY,
};
use ziggurat_driver::ziggurat::Ziggurat;
use ziggurat_driver::ziggurat_zigbee::nwk::routing::Status;
use ziggurat_driver::ziggurat_zigbee::zcl::application::{Application, Endpoint};
use ziggurat_ieee_802154::types::{Eui64, Key, Nwk, PanId};

type Error = Box<dyn std::error::Error + Send + Sync>;
type Host = ZloePhy<EthernetOnly>;

struct Pan {
    eui: Eui64,
    id: PanId,
    extended: Eui64,
    channel: u8,
}

impl Pan {
    fn create(&self, dir: &Path, key: Key, seq: u8) -> Result<(), Error> {
        let initial = vec![
            Row::DeviceType(NwkDeviceType::Coordinator),
            Row::Depth(0),
            Row::PanId(self.id),
            Row::ExtendedPanId(self.extended),
            Row::NwkAddress(Nwk(0)),
            Row::IeeeAddress(self.eui),
            Row::NetworkKey { key, seq },
            Row::TcLinkKey(WELL_KNOWN_LINK_KEY),
            Row::TrustCenterAddress(self.eui),
            Row::Channel(self.channel),
            Row::UpdateId(0),
            Row::TxPower(0),
            Row::Concentrator(true),
            Row::NwkFrameCounter(0),
            Row::ApsFrameCounter(0),
        ];
        Self::validate(&initial)?;
        Store::create(dir, initial)?;
        Ok(())
    }

    fn validate(rows: &[Row]) -> Result<Self, Error> {
        if rows.iter().any(|row| matches!(row, Row::NwkFrameCounter(n) | Row::ApsFrameCounter(n) if *n >= u32::MAX - 1)) {
            return Err("counter exhausted".into());
        }
        Self::identity(rows)
    }

    // A stopped, exhausted network must still be inspectable and archivable.
    fn identity(rows: &[Row]) -> Result<Self, Error> {
        if !Row::hold_network(rows) {
            return Err("incomplete PAN".into());
        }
        let mut pan = Self {
            eui: Eui64([0; 8]),
            id: PanId(0xffff),
            extended: Eui64([0; 8]),
            channel: 0,
        };
        let mut tc = None;
        for row in rows {
            match row {
                Row::IeeeAddress(eui) => pan.eui = *eui,
                Row::PanId(id) => pan.id = *id,
                Row::ExtendedPanId(id) => pan.extended = *id,
                Row::Channel(channel) => pan.channel = *channel,
                Row::TrustCenterAddress(eui) => tc = Some(*eui),
                Row::NetworkKey { key, .. } if key.0 == [0; 16] || *key == WELL_KNOWN_LINK_KEY => {
                    return Err("invalid network key".into());
                }
                Row::DeviceType(role) if *role != NwkDeviceType::Coordinator => {
                    return Err("expected coordinator".into());
                }
                Row::NwkAddress(nwk) if *nwk != Nwk(0) => {
                    return Err("expected address zero".into());
                }
                Row::Depth(d) if *d != 0 => return Err("invalid coordinator depth".into()),
                Row::Concentrator(false) => return Err("expected a concentrator".into()),
                _ => {}
            }
        }
        if tc != Some(pan.eui)
            || !(11..=26).contains(&pan.channel)
            || pan.id.0 == 0xffff
            || [pan.eui, pan.extended]
                .iter()
                .any(|e| e.0 == [0; 8] || e.0 == [255; 8])
        {
            return Err("invalid network or Trust Center identity".into());
        }
        Ok(pan)
    }
}

fn config(port: u16) -> ZloeConfig {
    ZloeConfig {
        port,
        static_peers: vec![],
        mdns: false,
        interface: None,
        prefer_ipv4: true,
        mcast_port: 0,
        mcast_block_file: None,
        ipv4_only: true,
        psk_state: None,
        quic: None,
        deny: DenyList::default(),
        backbone_link_cost: 1,
    }
}

// Serve ZDP (including the TC node descriptor) without a Z2M client.
fn application() -> Application {
    Application::new(vec![Endpoint {
        endpoint: 1,
        profile_id: 0x0104,
        device_id: 8,
        device_version: 0,
        servers: vec![],
        client_clusters: vec![],
    }])
}

struct Coordinator {
    driver: Arc<Ziggurat<Host, TokioRuntime, Storage>>,
    task: JoinHandle<()>,
    ingress: tokio::sync::broadcast::Sender<fabric_wire::IngressPayload>,
}

impl Coordinator {
    async fn start(dir: &Path, port: u16, peers: Vec<Zls2Peer>) -> Result<Self, Error> {
        Self::launch(Store::open(dir)?, port, peers, None).await
    }

    async fn launch(
        mut store: Store,
        port: u16,
        peers: Vec<Zls2Peer>,
        local: Option<Ipv4Addr>,
    ) -> Result<Self, Error> {
        let pan = Pan::validate(store.entries())?;
        if local.is_none() && peers.iter().any(|p| !p.addr.ip().is_loopback()) {
            return Err("expected loopback APs".into());
        }
        // This driver starts with a random 8-bit APS duplicate sequence.
        // Do not transmit on a recovered network until the old cache expires.
        if store
            .entries()
            .iter()
            .any(|r| matches!(r, Row::ApsFrameCounter(n) if *n != 0))
        {
            tokio::time::sleep(Tunables::default().aps_duplicate_rejection_timeout()).await;
        }
        let radio = EthernetOnly::new(pan.eui);
        let host = match local {
            Some(ip) => Host::new_managed_lan(radio, ip, peers).await?,
            None => Host::new_managed(radio, config(port), peers).await?,
        };
        let registered = host.managed_ap_ids().ok_or("missing AP registry")?;
        store.filter_routes(|hop| registered.iter().any(|p| p.0 == hop))?;
        let store = Storage::arm(store)?;
        let (ingress, _) = tokio::sync::broadcast::channel(256);
        host.set_ingress_guard(store.ingress(Some(ingress.clone())))?;
        host.set_extended_pan_id(pan.extended);
        let driver = Arc::new(Ziggurat::new(
            Arc::new(host),
            TokioSpawner::default(),
            application,
            |_| store,
        ));
        let runner = driver.clone();
        let task = tokio::spawn(async move { runner.run().await });
        let mut this = Self {
            driver,
            task,
            ingress,
        };
        tokio::select! {
            r = this.driver.start() => { r?; }
            _ = &mut this.task => return Err("driver stopped during startup".into()),
        }
        Ok(this)
    }

    async fn stop(mut self) -> Result<(), Error> {
        // Freeze the driver before reading hints. Only restore routes through
        // currently registered peers, and consume them on the next boot.
        let stack = self.driver.stack().ok_or("network is down")?;
        self.driver.shutdown().await?;
        let peers = stack.radio.managed_ap_ids().ok_or("missing AP registry")?;
        // The registry write lock drains in-flight authenticated receives,
        // including their disk writes, before releasing the PAN directory.
        stack.radio.replace_peers(Vec::new())?;
        let routes = {
            let core = stack.state.core.lock();
            core.nib
                .routing
                .entries()
                .filter(|e| {
                    e.status == Status::Active && peers.iter().any(|p| p.0 == e.next_hop_address)
                })
                .map(|e| Row::Route {
                    destination: e.destination,
                    next_hop: e.next_hop_address,
                    path_cost: e.path_cost,
                })
                .collect::<Vec<_>>()
        };
        for route in routes {
            self.driver.write(route).await?;
        }
        self.task.abort();
        let _ = (&mut self.task).await;
        Ok(())
    }
}

impl Drop for Coordinator {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    #[cfg(feature = "linux-ap")]
    if args.first().is_some_and(|arg| arg == "ap") {
        return ap::run(args).await;
    }
    match args.as_slice() {
        [cmd, rest @ ..] if cmd == "check-pilot" => store::pilot::run(rest, false)?,
        [cmd, rest @ ..] if cmd == "archive-pilot" => store::pilot::run(rest, true)?,
        [cmd, dir, channel] if cmd == "init" => {
            let mut eui = random_array::<TokioRuntime, 8>();
            eui[7] = eui[7] & 0xfc | 2; // locally administered unicast
            let pan = Pan {
                eui: Eui64(eui),
                id: PanId(random_u16::<TokioRuntime>() % 0xffff),
                extended: Eui64(random_array::<TokioRuntime, 8>()),
                channel: channel.parse()?,
            };
            pan.create(Path::new(dir), Key(random_array::<TokioRuntime, 16>()), 0)?;
            println!(
                "Initialized test PAN {:?} on channel {}",
                pan.id, pan.channel
            );
        }
        [cmd, dir, eui, ip, mode] if cmd == "inspect-lan" => {
            store::transfer::inspect(Path::new(dir), Eui64::try_from_hex(eui)?, ip.parse()?, mode)?;
        }
        [cmd, dir, eui, ip, ap, nwk] if cmd == "check-issue" => {
            store::transfer::check_issue(
                Path::new(dir),
                Eui64::try_from_hex(eui)?,
                ip.parse()?,
                Eui64::try_from_hex(ap)?,
                Nwk::try_from_hex(nwk)?,
            )?;
        }
        [cmd, dir, eui, ip] if cmd == "check-lan" => {
            store::transfer::check(Path::new(dir), Eui64::try_from_hex(eui)?, ip.parse()?)?;
        }
        [cmd, dir, eui, ip] if cmd == "transfer" => {
            store::transfer::transfer(Path::new(dir), Eui64::try_from_hex(eui)?, ip.parse()?)?;
        }
        [cmd, dir, eui, ip, ws] if cmd == "serve-lan" => {
            let local = ip.parse()?;
            let api = ws.parse()?;
            // Keep the pilot configuration locked through shutdown.
            let store::transfer::Owner {
                store,
                peers,
                config: _config,
                inventory,
            } = store::transfer::resume(Path::new(dir), Eui64::try_from_hex(eui)?, local)?;
            run(
                Coordinator::launch(store, 19790, peers, Some(local)),
                local,
                19790,
                Some(api),
                Some((Path::new(dir), inventory)),
            )
            .await?;
        }
        [cmd, dir, port, rest @ ..] if cmd == "run" || cmd == "serve" => {
            let (api, peers) = if cmd == "serve" {
                let (ws, peers) = rest.split_first().ok_or("missing client port")?;
                (Some(ws.parse()?), peers)
            } else {
                (None, rest)
            };
            if peers.len() % 4 != 0 {
                return Err("incomplete AP parameters".into());
            }
            let mut registry = Vec::new();
            for p in peers.chunks_exact(4) {
                registry.push(Zls2Peer {
                    eui64: Eui64::try_from_hex(&p[0])?,
                    nwk: Nwk::try_from_hex(&p[1])?,
                    addr: ([127, 0, 0, 1], p[2].parse::<u16>()?).into(),
                    state: p[3].clone().into(),
                });
            }
            let port = port.parse()?;
            run(
                Coordinator::start(Path::new(dir), port, registry),
                Ipv4Addr::LOCALHOST,
                port,
                api,
                None,
            )
            .await?;
        }
        _ => {
            return Err(concat!(
                "usage: fabric-coordinator init DIR CHANNEL | ",
                "run DIR PORT [EUI64 NWK PORT STATE]... | ",
                "serve DIR PORT WS_PORT [EUI64 NWK PORT STATE]... | ",
                "inspect-lan DIR EUI IP counters|registry|backup | check-issue DIR EUI IP AP_EUI AP_NWK | ",
                "check-lan DIR EUI IP | transfer DIR EUI IP | serve-lan DIR EUI IP WS_PORT | ",
                "check-pilot EUI NWK_FLOOR APS_FLOOR [AP_EUI AP_NWK]..."
            )
            .into());
        }
    }
    Ok(())
}

async fn run(
    start: impl Future<Output = Result<Coordinator, Error>>,
    local: Ipv4Addr,
    port: u16,
    api: Option<u16>,
    inventory: Option<(&Path, std::fs::File)>,
) -> Result<(), Error> {
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let mut host = start.await?;
    let stack = host.driver.stack().ok_or("network is down")?;
    let radio = stack.radio.clone();
    let eui = stack.state.ieee_address;
    if let Some((_, current)) = &inventory {
        current.unlock()?;
    }
    let count = stack
        .radio
        .managed_ap_ids()
        .ok_or("missing AP registry")?
        .len();
    let listener = match api {
        Some(port) => Some(TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?),
        None => None,
    };
    let address = match &listener {
        Some(listener) => format!(" ws={}", listener.local_addr()?),
        None => String::new(),
    };
    #[cfg(target_os = "linux")]
    if listener.is_some()
        && let Some(socket) = std::env::var_os("NOTIFY_SOCKET")
    {
        ready::notify_ready(&socket)?;
    }
    {
        let core = stack.state.core.lock();
        println!(
            "Ready {local}:{port} ap_count={count} pan={:04x} channel={} nwk_tx={} aps_tx={}{address}",
            core.nib.pan_id.0,
            core.nib.channel,
            core.nib.nwk_security.outgoing_frame_counter(),
            core.aib.aps_security.outgoing_frame_counter()
        );
    }
    let events = host.driver.notifications();
    // Dropping this future closes the listener and every connection before
    // shutdown. No detached command or notification writer owns the stack.
    let result = tokio::select! {
        _ = interrupt.recv() => Ok(()),
        _ = terminate.recv() => Ok(()),
        _ = &mut host.task => return Err("driver stopped".into()),
        _ = async {
            match inventory {
                Some((root,current)) => store::transfer::watch(root,current,eui,local,&radio).await,
                None => std::future::pending().await,
            }
        } => Err("AP watcher stopped".into()),
        result = async {
            match listener {
                Some(socket) => client::serve(
                    socket, stack, events, host.ingress.clone(),
                    std::env::var("ZIGGURAT_ZCL").as_deref() == Ok("1"),
                ).await,
                None => std::future::pending().await,
            }
        } => result,
    };
    host.stop().await?;
    result
}
