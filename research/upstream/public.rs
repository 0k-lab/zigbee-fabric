//! Fabric transport with an unmodified zigpy/ziggurat stack, synthetic state only.
//! Provisioning and endpoint adapted from zigpy/ziggurat's simulator at 86662bd.
//! Modified for Zigbee Fabric by kricha in 2026 (Apache-2.0).
#[allow(dead_code)]
mod medium;
use fabric_probe::{DenyList, ZloeConfig, ZloePhy, Zls2Peer};
use medium::{SimMedium, SimRadio};
use std::fs::{DirBuilder, OpenOptions};
use std::io::Write;
use std::net::UdpSocket;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::timeout;
use ziggurat_driver::runtime::{TokioRuntime, TokioSpawner};
use ziggurat_driver::zigbee_stack::{
    ApsAck, NwkDeviceType, Persisted, RouteDirective, TxPriority, WELL_KNOWN_LINK_KEY,
    ZigbeeNotification,
};
use ziggurat_driver::ziggurat::Ziggurat;
use ziggurat_driver::ziggurat_nwk_join::{ChannelMask, SteeringConfig};
use ziggurat_driver::ziggurat_zigbee::nwk::routing::Status;
use ziggurat_driver::ziggurat_zigbee::zcl::application::{Application, Endpoint};
use ziggurat_ieee_802154::types::{Eui64, Nwk};
use ziggurat_phy::RadioPhy;
use ziggurat_sim::{
    network::{CHANNEL, CREDENTIALS},
    nvram::MemoryNvram,
};

type Node<P> = Arc<Ziggurat<P, TokioRuntime, MemoryNvram>>;
const TC: Eui64 = Eui64([1; 8]);

fn node<P: RadioPhy>(phy: Arc<P>) -> Node<P> {
    let z = Arc::new(Ziggurat::new(
        phy,
        TokioSpawner::default(),
        // Without a local endpoint the stack delegates ZDP to an absent client.
        || {
            Application::new(vec![Endpoint {
                endpoint: 1,
                profile_id: 0x0104,
                device_id: 8,
                device_version: 0,
                servers: vec![],
                client_clusters: vec![],
            }])
        },
        |_| MemoryNvram::default(),
    ));
    let task = z.clone();
    tokio::spawn(async move { task.run().await });
    z
}

async fn provision(phy: Arc<ZloePhy<SimRadio>>, eui: Eui64, nwk: Nwk) -> Node<ZloePhy<SimRadio>> {
    let tc = nwk == Nwk(0);
    phy.set_extended_pan_id(CREDENTIALS.extended_pan_id);
    let z = node(phy);
    for entry in [
        Persisted::DeviceType(if tc {
            NwkDeviceType::Coordinator
        } else {
            NwkDeviceType::Router
        }),
        Persisted::Depth(u8::from(!tc)),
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
        Persisted::Channel(CHANNEL),
        Persisted::UpdateId(0),
        Persisted::TxPower(0),
        Persisted::Concentrator(tc),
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

fn state(id: u8, sender: u64) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zls2-{id}-{sender}"));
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

async fn send<P: RadioPhy, Q: RadioPhy>(from: &Node<P>, to: &Node<Q>, tag: u8) {
    let mut events = to.notifications();
    let src = from.stack().unwrap().state.core.lock().nib.network_address;
    let dst = to.stack().unwrap().state.core.lock().nib.network_address;
    let payload = vec![1, tag, 2];
    let (handle, _) = from
        .stack()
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
            payload.clone(),
            None,
            false,
            TxPriority::UserNormal,
            RouteDirective::StackDecides,
        )
        .unwrap();
    handle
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fabric_on_public_ziggurat() {
    timeout(Duration::from_secs(45), trial()).await.unwrap();
}

async fn trial() {
    let medium = SimMedium::default();
    // A reset event source only. Neither AP has an RF edge to this node.
    let dormant = medium.radio();
    let host_port = port();
    let host = Arc::new(
        ZloePhy::new_managed(dormant.clone(), config(host_port), vec![])
            .await
            .unwrap(),
    );
    let coordinator = provision(host.clone(), TC, Nwk(0)).await;
    let mut registry = vec![];
    let mut zones = vec![];
    for id in [2u8, 3] {
        let mut cfg = config(port());
        let parent = Nwk(id.into());
        registry.push(Zls2Peer {
            addr: ([127, 0, 0, 1], cfg.port).into(),
            eui64: Eui64([id; 8]),
            nwk: parent,
            state: state(id, 1),
        });
        host.replace_peers(registry.clone()).unwrap();
        cfg.static_peers.push(([127, 0, 0, 1], host_port).into());
        cfg.psk_state = Some(state(id, (1u64 << 63) | u64::from(id)));
        let radio = medium.radio();
        let child = medium.radio();
        medium.connect(&radio, &child);
        let ap = provision(
            Arc::new(ZloePhy::new(radio, cfg).await.unwrap()),
            Eui64([id; 8]),
            parent,
        )
        .await;
        zones.push((ap, node(Arc::new(child))));
    }
    for (i, (ap, child)) in zones.iter().enumerate() {
        let parent = Nwk(2 + i as u16);
        send(&coordinator, ap, 10 + i as u8).await;
        send(ap, &coordinator, 20 + i as u8).await;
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
        send(child, &coordinator, 30 + i as u8).await;
        send(&coordinator, child, 40 + i as u8).await;
    }
    // Neither zone sees the other over RF.
    send(&zones[0].1, &zones[1].1, 48).await;
    send(&zones[1].1, &zones[0].1, 49).await;

    let counters = || {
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
    send(&zones[1].1, &coordinator, 50).await;
    host.replace_peers(registry).unwrap();
    send(&zones[0].1, &coordinator, 51).await;
    // Only the upstream stack restarts. MemoryNvram and ZLS2 sessions stay alive.
    let before = counters();
    // The public driver restores Route rows but leaves saving them to the host.
    // This fixture has a fixed PAN, fixed parents and no concurrent topology changes.
    let routes = {
        let stack = coordinator.stack().unwrap();
        let core = stack.state.core.lock();
        core.nib
            .routing
            .entries()
            .filter(|e| e.status == Status::Active)
            .map(|e| Persisted::Route {
                destination: e.destination,
                next_hop: e.next_hop_address,
                path_cost: e.path_cost,
            })
            .collect::<Vec<_>>()
    };
    eprintln!("restoring {} active routes", routes.len());
    // A new stack picks a random APS sequence. Let the receivers expire their
    // old duplicate entries before this planned restart. Rapid reboot is a separate test.
    let expiry = coordinator
        .stack()
        .unwrap()
        .tunables
        .aps_duplicate_rejection_timeout();
    coordinator.shutdown().await.unwrap();
    tokio::time::sleep(expiry).await;
    for route in routes {
        coordinator.write(route).await.unwrap();
    }
    coordinator.start().await.unwrap();
    let after = counters();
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
        send(child, &coordinator, 60 + i as u8).await;
        send(&coordinator, child, 70 + i as u8).await;
    }
    assert!(dormant.transmitted().is_empty());
}
