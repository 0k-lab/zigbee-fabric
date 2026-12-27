//! Fabric transport with an unmodified zigpy/ziggurat stack, synthetic state only.
//! Provisioning and endpoint adapted from zigpy/ziggurat's simulator at 86662bd.
//! Modified for Zigbee Fabric by kricha in 2026 (Apache-2.0).
mod compat;
#[allow(dead_code)]
#[path = "../../crates/ziggurat-sim/src/lib.rs"]
mod medium;
#[cfg(feature = "linux-ap")]
mod router;
use super::{Coordinator, Host, Pan, Storage, Store, ZloePhy, Zls2Peer, application, config};
use medium::{SimMedium, SimRadio};
use ring::rand::{SecureRandom, SystemRandom};
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write;
use std::net::UdpSocket;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::time::timeout;
use ziggurat_driver::runtime::{TokioRuntime, TokioSpawner};
use ziggurat_driver::zigbee_stack::{
    ApsAck, Nvram, NwkDeviceType, Persisted, RouteDirective, SendHandle, TxPriority,
    WELL_KNOWN_LINK_KEY, ZigbeeNotification,
};
use ziggurat_driver::ziggurat::Ziggurat;
use ziggurat_driver::ziggurat_nwk_join::{ChannelMask, SteeringConfig};
use ziggurat_ieee_802154::types::{Eui64, Nwk};
use ziggurat_phy::{RadioPhy, Receiver};
use ziggurat_sim::{
    network::{CHANNEL, CREDENTIALS},
    nvram::MemoryNvram,
};

pub(crate) struct Fixture(pub(crate) PathBuf);

impl Fixture {
    pub(crate) fn new() -> Self {
        let mut id = [0; 8];
        SystemRandom::new().fill(&mut id).unwrap();
        let dir = std::env::temp_dir().join(format!("fabric-store-{:x}", u64::from_ne_bytes(id)));
        DirBuilder::new().mode(0o700).create(&dir).unwrap();
        Self(dir)
    }

    pub(crate) fn path(&self) -> PathBuf {
        self.0.join("store")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

type Node<P> = Arc<Ziggurat<P, TokioRuntime, MemoryNvram>>;
const TC: Eui64 = Eui64([1; 8]);

pub(crate) fn simulated_peer(source: &[u8]) -> bool {
    [2, 3, 0xa0, 0xa1].iter().any(|&id| source == [id; 8])
}

pub(crate) fn create_pan(dir: &Path) {
    let pan = Pan {
        eui: TC,
        id: CREDENTIALS.pan_id,
        extended: CREDENTIALS.extended_pan_id,
        channel: CHANNEL,
    };
    pan.create(dir, CREDENTIALS.network_key, 0).unwrap();
}

#[test]
fn reject_invalid_network_before_startup() {
    let fixture = Fixture::new();
    let dir = fixture.path();
    create_pan(&dir);
    let store = Store::open(&dir).unwrap();
    let valid = store.entries();
    assert!(Pan::validate(valid).is_ok());
    for row in [
        Persisted::DeviceType(NwkDeviceType::Router),
        Persisted::NwkAddress(Nwk(4)),
        Persisted::TrustCenterAddress(Eui64([2; 8])),
        Persisted::Channel(27),
        Persisted::NetworkKey {
            key: WELL_KNOWN_LINK_KEY,
            seq: 0,
        },
        Persisted::NwkFrameCounter(u32::MAX),
        Persisted::ApsFrameCounter(u32::MAX),
    ] {
        let mut rows = valid.to_vec();
        rows.retain(|old| old.key() != row.key());
        assert!(Pan::validate(&rows).is_err());
        rows.push(row);
        assert!(Pan::validate(&rows).is_err());
    }
}

fn node<P: RadioPhy>(phy: Arc<P>) -> Node<P> {
    let z = Arc::new(Ziggurat::new(
        phy,
        TokioSpawner::default(),
        application,
        |_| MemoryNvram::default(),
    ));
    let task = z.clone();
    tokio::spawn(async move { task.run().await });
    z
}

async fn provision(
    phy: Arc<ZloePhy<SimRadio>>,
    eui: Eui64,
    nwk: Nwk,
    channel: u8,
) -> Node<ZloePhy<SimRadio>> {
    phy.set_extended_pan_id(CREDENTIALS.extended_pan_id);
    let z = node(phy);
    for entry in [
        Persisted::DeviceType(NwkDeviceType::Router),
        Persisted::Depth(1),
        Persisted::PanId(CREDENTIALS.pan_id),
        Persisted::ExtendedPanId(CREDENTIALS.extended_pan_id),
        Persisted::NwkAddress(nwk),
        Persisted::IeeeAddress(eui),
        Persisted::NetworkKey {
            key: CREDENTIALS.network_key,
            seq: 0,
        },
        Persisted::TcLinkKey(WELL_KNOWN_LINK_KEY),
        Persisted::TrustCenterAddress(TC),
        Persisted::Channel(channel),
        Persisted::UpdateId(0),
        Persisted::TxPower(0),
        Persisted::Concentrator(false),
        Persisted::ApsFrameCounter(0),
    ] {
        z.write(entry).await.unwrap();
    }
    z.start().await.unwrap();
    z
}

fn port() -> u16 {
    UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn state(root: &Path, id: u8, sender: u64) -> PathBuf {
    let dir = root.join(format!("zls2-{id}-{sender}"));
    DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let path = dir.join("linux.state");
    let mut bytes = [0; 64];
    bytes[..32].fill(id);
    bytes[32..40].copy_from_slice(&sender.to_be_bytes());
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&path)
        .unwrap()
        .write_all(&bytes)
        .unwrap();
    path
}

fn request_aps<P: RadioPhy, A: Nvram + 'static>(
    from: &Ziggurat<P, TokioRuntime, A>,
    dst: Nwk,
    payload: Vec<u8>,
) -> SendHandle {
    from.stack()
        .unwrap()
        .send_aps_unicast(
            dst,
            0x0104,
            6,
            1,
            1,
            ApsAck::Request,
            None,
            30,
            payload,
            None,
            false,
            TxPriority::UserNormal,
            RouteDirective::StackDecides,
        )
        .unwrap()
        .0
}

async fn send<P: RadioPhy, Q: RadioPhy, A: Nvram + 'static, B: Nvram + 'static>(
    from: &Arc<Ziggurat<P, TokioRuntime, A>>,
    to: &Arc<Ziggurat<Q, TokioRuntime, B>>,
    tag: u8,
) {
    let mut events = to.notifications();
    let src = from.stack().unwrap().state.core.lock().nib.network_address;
    let dst = to.stack().unwrap().state.core.lock().nib.network_address;
    let payload = vec![1, tag, 2];
    request_aps(from, dst, payload.clone())
        .delivered()
        .await
        .unwrap_or_else(|e| panic!("tag {tag} {src:?} -> {dst:?} {e:?}"));
    eprintln!("acked {src:?} -> {dst:?} tag={tag}");
    loop {
        if let ZigbeeNotification::ReceivedApsCommand { source, data, .. } = events.recv().await
            && source == src
            && data == payload
        {
            break;
        }
    }
    eprintln!("received {src:?} -> {dst:?} tag={tag}");
}

#[test]
fn fabric_on_public_ziggurat() {
    run_trial(45, trial);
}

fn run_trial(seconds: u64, trial: impl AsyncFnOnce(&Fixture)) {
    // Tokio drains blocking ZLS2 writes when the runtime drops. Keep the
    // fixture alive until then, even if a simulated peer is still sending.
    let fixture = Fixture::new();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        timeout(Duration::from_secs(seconds), trial(&fixture))
            .await
            .unwrap();
    });
}

// Keep both ends enrolled and powered. Only the loopback UDP path to AP 2
// is interrupted, so the coordinator has no out-of-band failure signal.
async fn isolated_link(
    socket: tokio::net::UdpSocket,
    host: u16,
    ap: u16,
    blocked: tokio::sync::watch::Receiver<bool>,
    dropped: Arc<AtomicUsize>,
) {
    let mut buf = [0; 2048];
    loop {
        let (n, src) = socket.recv_from(&mut buf).await.unwrap();
        let dst = match src.port() {
            port if port == host => ap,
            port if port == ap => host,
            _ => continue,
        };
        if *blocked.borrow() {
            dropped.fetch_add(1, Ordering::Relaxed);
            continue;
        }
        socket
            .send_to(&buf[..n], std::net::SocketAddr::from(([127, 0, 0, 1], dst)))
            .await
            .unwrap();
    }
}

async fn trial(fixture: &Fixture) {
    let medium = SimMedium::default();
    let dir = fixture.path();
    create_pan(&dir);
    let host_port = port();
    let first = Coordinator::start(&dir, host_port, vec![]).await.unwrap();
    assert!(Store::open(&dir).is_err());
    let coordinator = &first.driver;
    let host = coordinator.stack().unwrap().radio.clone();
    let mut observer = host.subscribe_rx();
    let mut registry = vec![];
    let mut zones = vec![];
    let proxy = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let proxy_port = proxy.local_addr().unwrap().port();
    let (block, blocked) = tokio::sync::watch::channel(false);
    let dropped = Arc::new(AtomicUsize::new(0));
    let ap_port = port();
    let relay = tokio::spawn(isolated_link(
        proxy,
        host_port,
        ap_port,
        blocked,
        dropped.clone(),
    ));
    for id in [2u8, 3] {
        let mut cfg = config(if id == 2 { ap_port } else { port() });
        let from_host = if id == 2 { proxy_port } else { cfg.port };
        let from_ap = if id == 2 { proxy_port } else { host_port };
        let parent = Nwk(id.into());
        registry.push(Zls2Peer {
            addr: ([127, 0, 0, 1], from_host).into(),
            eui64: Eui64([id; 8]),
            nwk: parent,
            state: state(&fixture.0, id, 1),
        });
        host.replace_peers(registry.clone()).unwrap();
        cfg.static_peers.push(([127, 0, 0, 1], from_ap).into());
        cfg.psk_state = Some(state(&fixture.0, id, (1u64 << 63) | u64::from(id)));
        let radio = medium.radio();
        let child = medium.radio();
        medium.connect(&radio, &child);
        let ap = provision(
            Arc::new(ZloePhy::new(radio, cfg).await.unwrap()),
            Eui64([id; 8]),
            parent,
            CHANNEL,
        )
        .await;
        zones.push((ap, node(Arc::new(child))));
    }
    for (i, (ap, child)) in zones.iter().enumerate() {
        let parent = Nwk(2 + i as u16);
        send(coordinator, ap, 10 + i as u8).await;
        send(ap, coordinator, 20 + i as u8).await;
        coordinator.stack().unwrap().permit_joins(60, false);
        ap.stack().unwrap().permit_joins(60, true);
        let ieee_address = Eui64([0xa0 + i as u8; 8]);
        let mut events = coordinator.notifications();
        let joined = child
            .steer(SteeringConfig {
                ieee_address,
                tc_link_key: WELL_KNOWN_LINK_KEY,
                extended_pan_id: None,
                primary_channels: ChannelMask(1 << CHANNEL),
                secondary_channels: ChannelMask(0),
                scan_duration: 4,
            })
            .await
            .unwrap();
        loop {
            if let ZigbeeNotification::DeviceJoined {
                ieee,
                nwk,
                parent: via,
                ..
            } = events.recv().await
                && ieee == ieee_address
            {
                assert_eq!(via, parent);
                let core = joined.state.core.lock();
                assert_eq!(nwk, core.nib.network_address);
                assert!(core.has_unique_link_key(TC));
                eprintln!("joined {nwk:?} via {via:?}");
                break;
            }
        }
        ap.stack().unwrap().permit_joins(0, true);
        send(child, coordinator, 30 + i as u8).await;
        send(coordinator, child, 40 + i as u8).await;
    }
    // Subscribing a second time must leave the driver receiving frames too.
    assert_eq!(observer.recv().await.unwrap().channel, CHANNEL);
    drop(observer);
    // Neither zone sees the other over RF.
    send(&zones[0].1, &zones[1].1, 48).await;
    send(&zones[1].1, &zones[0].1, 49).await;

    let counters = |coordinator: &Arc<Ziggurat<Host, TokioRuntime, Storage>>| {
        let stack = coordinator.stack().unwrap();
        let core = stack.state.core.lock();
        (
            core.nib.nwk_security.outgoing_frame_counter(),
            core.aib.aps_security.outgoing_frame_counter(),
        )
    };
    coordinator.stack().unwrap().permit_joins(0, false);
    host.replace_peers(registry[1..].to_vec()).unwrap();
    assert_eq!(
        host.managed_ap_ids().unwrap(),
        vec![(Nwk(3), Eui64([3; 8]))]
    );
    send(&zones[1].1, coordinator, 50).await;
    host.replace_peers(registry.clone()).unwrap();
    send(&zones[0].1, coordinator, 51).await;
    let before = counters(coordinator);
    drop(host);
    first.stop().await.unwrap();
    {
        let disk = Store::open(&dir).unwrap();
        for id in [2, 3] {
            assert!(disk.saw_relayer([id; 8]));
        }
    }
    // Reload disk state, reopen the UDP socket and reacquire all session locks.
    let second = Coordinator::start(&dir, host_port, registry).await.unwrap();
    let coordinator = &second.driver;
    let after = counters(coordinator);
    eprintln!("NWK/APS before {before:?}, after {after:?}");
    assert!(after.0 > before.0 && after.1 > before.1);
    for (i, (_, child)) in zones.iter().enumerate() {
        assert!(
            coordinator
                .stack()
                .unwrap()
                .state
                .core
                .lock()
                .has_unique_link_key(Eui64([0xa0 + i as u8; 8]))
        );
        send(child, coordinator, 60 + i as u8).await;
        send(coordinator, child, 70 + i as u8).await;
    }
    let affected = &zones[0].1;
    let unaffected = &zones[1].1;
    let dst = affected
        .stack()
        .unwrap()
        .state
        .core
        .lock()
        .nib
        .network_address;
    block.send(true).unwrap();
    let started = std::time::Instant::now();
    let failure = request_aps(coordinator, dst, vec![1, 72, 2])
        .delivered()
        .await
        .unwrap_err();
    let lost = dropped.load(Ordering::Relaxed);
    eprintln!(
        "isolated failure {failure:?} after {:?}, dropped {lost}",
        started.elapsed()
    );
    assert!(matches!(
        failure,
        ziggurat_driver::zigbee_stack::DeliveryError::NwkNoAck {
            next_hop: ziggurat_ieee_802154::Ieee802154Address::Nwk(Nwk(2)),
        }
    ));
    assert!(lost > 0);
    send(coordinator, unaffected, 73).await;
    send(unaffected, coordinator, 74).await;
    block.send(false).unwrap();
    let restored = std::time::Instant::now();
    // A fresh exchange after restoration, never a retry of the failed command.
    send(affected, coordinator, 75).await;
    send(coordinator, affected, 76).await;
    eprintln!(
        "isolated exchange after restoration {:?}",
        restored.elapsed()
    );
    second.stop().await.unwrap();
    relay.abort();
}
