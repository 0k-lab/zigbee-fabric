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
    run_trial(75, trial);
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

#[derive(Clone, Copy, PartialEq)]
enum Loss {
    None,
    Both,
    ToAp,
}

// Keep both ends enrolled and powered. Only the loopback UDP path to AP 2
// is interrupted, so the coordinator has no out-of-band failure signal.
async fn isolated_link(
    socket: tokio::net::UdpSocket,
    host: u16,
    ap: u16,
    blocked: tokio::sync::watch::Receiver<Loss>,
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
        let loss = *blocked.borrow();
        if loss == Loss::Both || (loss == Loss::ToAp && dst == ap) {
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
    let mut radios = vec![];
    let proxy = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let proxy_port = proxy.local_addr().unwrap().port();
    let (block, blocked) = tokio::sync::watch::channel(Loss::None);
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
        let udp = if id == 2 { ap_port } else { port() };
        let from_host = if id == 2 { proxy_port } else { udp };
        let from_ap = if id == 2 { proxy_port } else { host_port };
        let parent = Nwk(id.into());
        registry.push(Zls2Peer {
            addr: ([127, 0, 0, 1], from_host).into(),
            eui64: Eui64([id; 8]),
            nwk: parent,
            state: state(&fixture.0, id, 1),
        });
        host.replace_peers(registry.clone()).unwrap();
        let peer = Zls2Peer {
            addr: ([127, 0, 0, 1], from_ap).into(),
            eui64: TC,
            nwk: Nwk(0),
            state: state(&fixture.0, id, (1u64 << 63) | 1),
        };
        let radio = medium.radio().with_factory(TC);
        let child = medium.radio();
        medium.connect(&radio, &child);
        radios.push((radio.clone(), child.clone()));
        let ap = provision(
            Arc::new(
                ZloePhy::loopback_router(radio, udp, peer, Eui64([id; 8]), parent)
                    .await
                    .unwrap(),
            ),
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
    // Coordinator exchanges can work before Link Status has populated
    // both directions. Cross-zone discovery needs every hop to be usable.
    for (ap, child) in &zones {
        establish_link(coordinator, ap).await;
        establish_link(ap, child).await;
    }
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
    block.send(Loss::Both).unwrap();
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
    block.send(Loss::None).unwrap();
    let restored = std::time::Instant::now();
    // A fresh exchange after restoration, never a retry of the failed command.
    send(affected, coordinator, 75).await;
    send(coordinator, affected, 76).await;
    eprintln!(
        "isolated exchange after restoration {:?}",
        restored.elapsed()
    );
    // The same device can now hear AP 3 too. Establish both links,
    // then reproduce cached routes via AP 2 independently of the
    // periodic concentrator advertisements during the isolated trial.
    medium.connect(&radios[1].0, &radios[0].1);
    let stack = coordinator.stack().unwrap();
    establish_link(coordinator, &zones[0].0).await;
    establish_link(&zones[0].0, affected).await;
    establish_link(&zones[1].0, affected).await;
    establish_link(coordinator, &zones[1].0).await;
    let route = || stack.state.core.lock().nib.routing.next_hop(dst);
    let mut events = affected.notifications();
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let device = affected.stack().unwrap();
    let seed_routes = |hop| {
        let mut core = stack.state.core.lock();
        core.nib.routing.remove_route_record(dst);
        core.nib
            .routing
            .restore_route(dst, hop, 2, stack.core_now(), stack.activity_params());
        drop(core);
        device.state.core.lock().nib.routing.restore_route(
            Nwk(0),
            hop,
            2,
            device.core_now(),
            device.activity_params(),
        );
    };
    let ap = zones[0].0.stack().unwrap();
    let monitored = ap.clone();
    let monitor = tokio::spawn(async move {
        let mut uplink = crate::uplink::Uplink::default();
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            tick.tick().await;
            if monitored.radio.take_uplink_failure() {
                uplink.failed(&monitored);
            }
        }
    });
    seed_routes(Nwk(2));
    block.send(Loss::Both).unwrap();
    // The original ACK can be lost before the AP can detect the cut.
    // Time NWK repair independently of the original sender's ACK timeout.
    let (first, (), ()) = tokio::join!(
        managed_command(&second, dst, &mut events, 77),
        wait_for_route(&zones[0].0, dst),
        wait_for_route(affected, Nwk(3)),
    );
    assert!(matches!(
        first,
        Ok(()) | Err(ziggurat_driver::zigbee_stack::DeliveryError::ApsAckTimeout)
    ));
    assert_eq!(route(), Some(Nwk(3)));
    send(coordinator, unaffected, 80).await;
    managed_command(&second, dst, &mut events, 78)
        .await
        .unwrap();
    ap_uplink(&second, &zones[0].0, 84, 3).await;
    block.send(Loss::None).unwrap();
    managed_command(&second, dst, &mut events, 79)
        .await
        .unwrap();

    establish_link(coordinator, &zones[0].0).await;
    ap_uplink(&second, &zones[0].0, 85, 2).await;
    // Give AP 2 a fresh source route over a working table route via AP 3.
    // Its broadcasts still arrive, but coordinator -> AP 2 is now broken.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    // Isolate the outbound decision from the separate reverse-path failure.
    seed_routes(Nwk(3));
    block.send(Loss::ToAp).unwrap();
    let mut arrivals = second.ingress.subscribe();
    ap.send_link_status_broadcast(false)
        .unwrap()
        .delivered()
        .await
        .unwrap();
    while arrivals.recv().await.unwrap().ap != Eui64([2; 8]) {}
    {
        let mut core = stack.state.core.lock();
        assert!(core.nib.neighbors.link(Nwk(2)).unwrap().outgoing_cost > 0);
        core.nib.routing.restore_route_record(dst, vec![Nwk(2)]);
    }
    assert_eq!(route(), Some(Nwk(3)));
    managed_command(&second, dst, &mut events, 81)
        .await
        .unwrap();
    assert_eq!(route(), Some(Nwk(3)));
    assert!(
        stack
            .state
            .core
            .lock()
            .nib
            .routing
            .route_record(dst)
            .is_none_or(|path| path.last() != Some(&Nwk(2)))
    );
    assert_eq!(stack.radio.managed_ap_ids().unwrap().len(), 2);
    managed_command(&second, dst, &mut events, 82)
        .await
        .unwrap();
    block.send(Loss::None).unwrap();
    managed_command(&second, dst, &mut events, 83)
        .await
        .unwrap();
    assert_eq!(stack.radio.unresponsive_ap(Nwk(2)).await, None);
    let probes = || {
        stack
            .radio
            .stats()
            .unwrap()
            .split_once("probes=")
            .unwrap()
            .1
            .parse::<u64>()
            .unwrap()
    };
    let before = probes();
    assert_eq!(stack.radio.unresponsive_ap(Nwk(2)).await, None);
    assert_eq!(probes(), before, "recent ACK was not reused");
    monitor.abort();
    drop(stack);
    second.stop().await.unwrap();
    relay.abort();
}

// Keep one receiver across requests so a replay fails the next tag check.
async fn managed_command(
    host: &Coordinator,
    dst: Nwk,
    events: &mut ziggurat_driver::ziggurat::Subscription,
    tag: u8,
) -> Result<(), ziggurat_driver::zigbee_stack::DeliveryError> {
    let stack = host.driver.stack().unwrap();
    let started = std::time::Instant::now();
    // Same stack-selected unicast as Herdsman, normal APS timeout here.
    let mut body = vec![2];
    body.extend(dst.0.to_le_bytes());
    body.extend([0; 8]);
    body.extend([4, 1, 6, 0, 1, 1, 0, 30, 0, 0, 3, 0, 1, tag, 2]);
    let Ok(request) = fabric_wire::Request::parse(fabric_wire::RequestCommand::SendUnicast, &body)
    else {
        panic!("invalid unicast")
    };
    let Ok((_, _, Some(handle))) = crate::client::dispatch(&stack, request, None).await else {
        panic!("unicast rejected")
    };
    handle.handed_off().await.unwrap();
    loop {
        if let ZigbeeNotification::ReceivedApsCommand {
            source: Nwk(0),
            data,
            ..
        } = events.recv().await
        {
            assert_eq!(data, [1, tag, 2]);
            break;
        }
    }
    let received = started.elapsed();
    let result = handle.delivered().await;
    eprintln!(
        "overlap {tag} received {received:?}, {result:?} after {:?}, {:?}",
        started.elapsed(),
        stack.radio.stats()
    );
    result
}

// A completed broadcast is a local handoff. Check both neighbor tables
// before taking down the old path.
async fn establish_link<P: RadioPhy, Q: RadioPhy, A: Nvram + 'static, B: Nvram + 'static>(
    a: &Ziggurat<P, TokioRuntime, A>,
    b: &Ziggurat<Q, TokioRuntime, B>,
) {
    use ziggurat_driver::ziggurat_zigbee::nwk::next_hop::is_direct_neighbor;
    let a = a.stack().unwrap();
    let b = b.stack().unwrap();
    let left = a.state.core.lock().nib.network_address;
    let right = b.state.core.lock().nib.network_address;
    for _ in 0..5 {
        if is_direct_neighbor(&a.state.core.lock().nib.neighbors, right, 1)
            && is_direct_neighbor(&b.state.core.lock().nib.neighbors, left, 1)
        {
            return;
        }
        a.send_link_status_broadcast(false)
            .unwrap()
            .delivered()
            .await
            .unwrap();
        b.send_link_status_broadcast(false)
            .unwrap()
            .delivered()
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    panic!("no bidirectional link between {left:?} and {right:?}");
}

async fn wait_for_route<P: RadioPhy>(node: &Node<P>, hop: Nwk) {
    let stack = node.stack().unwrap();
    let route = || stack.state.core.lock().nib.routing.next_hop(Nwk(0));
    let start = std::time::Instant::now();
    for _ in 0..200 {
        if route() == Some(hop) {
            eprintln!("return route via {hop:?} after {:?}", start.elapsed());
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(route(), Some(hop));
}

async fn ap_uplink(host: &Coordinator, ap: &Node<ZloePhy<SimRadio>>, tag: u8, via: u8) {
    let mut ingress = host.ingress.subscribe();
    send(ap, &host.driver, tag).await;
    loop {
        let frame = ingress.recv().await.unwrap();
        if frame.source == Nwk(2) && frame.cluster == 6 && frame.endpoint == 1 {
            assert_eq!(frame.ap, Eui64([via; 8]));
            break;
        }
    }
}
