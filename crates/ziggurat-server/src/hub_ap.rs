//! Offline Slot 2 preparation. Only legacy handovers share the factory
//! EUI with the Trust Center. Always issue a distinct logical AP address.
use super::{Args, Error, Eui64, Nwk, proto, write_new};
use ring::digest::{SHA256, digest};
use std::collections::HashSet;
use std::fs::{self, DirBuilder, File};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::Path;
use ziggurat_phy_spinel::ApIdentity;

pub(super) fn check_addresses(
    args: &Args,
    dir: &Path,
    saved: &proto::RouterSnapshot,
    new_sender: u64,
) -> Result<(), Error> {
    let state = &saved.config.state;
    let floor = format!(
        "{} {} {}\n",
        super::hex(&args.coordinator_eui.to_be_bytes()),
        state.network_key_tx_counter,
        state.aps_frame_counter
    );
    if args.hub_radio_eui.is_some()
        && (fs::read_to_string(dir.join("coordinator.floor"))? != floor
            || state.tclk_seed.0 != [0; 16]
            || state.tx_power != -10)
    {
        return Err("unexpected Slot 2 network or counter floor".into());
    }
    if args.probed_ap_eui.is_some()
        && (saved.aps_seq.is_none()
            || state.network_key_tx_counter == 0
            || state.aps_frame_counter == 0
            || state.network_key.0 == [0; 16]
            || !(1..=0xfff0).contains(&state.pan_id.0)
            || [[0; 8], [255; 8]].contains(&state.extended_pan_id.0))
    {
        return Err("expected an active v2 coordinator checkpoint".into());
    }
    let (ieee, nwk) = (args.router_eui, args.router_nwk);
    let radio_marker =
        |eui: Eui64| dir.join(format!("hub-radio-{}", super::hex(&eui.to_be_bytes())));
    if super::present(&radio_marker(ieee))? {
        return Err("AP EUI already reserved as a physical radio".into());
    }
    if let Some(factory) = args.hub_radio_eui
        && super::present(&radio_marker(factory))?
    {
        return Err("Slot 2 radio already reserved".into());
    }
    if saved
        .children
        .iter()
        .any(|e| e.ieee == ieee || e.nwk == nwk)
        || saved
            .addresses
            .iter()
            .any(|e| e.ieee == ieee || e.nwk == nwk)
        || saved
            .routes
            .iter()
            .any(|e| e.destination == nwk || e.next_hop == nwk)
        || saved.keys.iter().any(|e| e.partner_ieee == ieee)
        || saved.replay.iter().any(|e| e.sender == ieee)
    {
        return Err("AP identity or address appears in saved PAN state".into());
    }
    // The snapshot need not yet contain every issued AP. Include offline
    // and revoked addresses in this conservative first-boot check.
    let mut issued = HashSet::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_name().as_encoded_bytes().starts_with(b"issued-") {
            continue;
        }
        let name = entry.file_name();
        let id = name
            .to_str()
            .and_then(|s| s.strip_prefix("issued-"))
            .ok_or("invalid AP issuance name")?;
        let prior = Eui64::try_from_hex(id)?;
        if prior == ieee
            || Some(prior) == args.hub_radio_eui
            || prior == args.coordinator_eui
            || [[0; 8], [255; 8]].contains(&prior.0)
            || id != super::hex(&prior.to_be_bytes())
            || !issued.insert(prior)
        {
            return Err("invalid or previously issued AP EUI".into());
        }
        let meta = fs::symlink_metadata(entry.path())?;
        if !meta.is_file() || meta.mode() & 0o077 != 0 || meta.nlink() != 1 || meta.len() != 22 {
            return Err("invalid private AP issuance record".into());
        }
        let text = fs::read_to_string(entry.path())?;
        let (address, sender) = text.trim_end().split_once(' ').ok_or("bad AP record")?;
        let address = Nwk::try_from_hex(address)?;
        let sender = u64::from_str_radix(sender, 16)?;
        if !(1..=0xfff7).contains(&address.0)
            || sender == 0
            || sender == new_sender
            || text != format!("{:04x} {sender:016x}\n", address.0)
            || address == nwk
        {
            return Err("invalid AP record or already issued address".into());
        }
    }
    if args.probed_ap_eui.is_some() {
        // Only the original handover requires an existing AP. An independent
        // radio can be the first AP of a standalone PAN.
        let text = fs::read_to_string(dir.join("aps.txt"))?;
        let mut lines = text.lines();
        if lines.next() != Some("v1")
            || !text.ends_with('\n')
            || (args.hub_radio_eui == Some(args.coordinator_eui) && lines.clone().next().is_none())
        {
            return Err("invalid AP registry or missing handover AP".into());
        }
        for line in lines {
            let (id, addr) = line.split_once(' ').ok_or("invalid AP inventory")?;
            let prior = Eui64::try_from_hex(id)?;
            let addr: SocketAddrV4 = addr.parse()?;
            if id != super::hex(&prior.to_be_bytes())
                || !issued.remove(&prior)
                || !addr.ip().is_private()
                || *addr.ip() == args.coordinator_ip
                || addr.port() == 0
            {
                return Err("unexpected prior AP in inventory".into());
            }
        }
    }
    Ok(())
}

pub(super) fn write_kit(
    output: &Path,
    radio: Eui64,
    coordinator: Eui64,
    ip: Ipv4Addr,
    config: proto::ConfigurePayload,
    linux: &[u8; 64],
    peer: &[u8; 43],
) -> Result<(), Error> {
    let pins = ApIdentity::new(radio, config.state.ieee_address)?;
    let nwk = config.state.nwk_address;
    write_records(output, radio, config, linux, peer)?;
    read_hub_snapshot(&output.join("hub"), pins, nwk, coordinator, ip)?;
    Ok(())
}

fn write_records(
    output: &Path,
    radio: Eui64,
    config: proto::ConfigurePayload,
    linux: &[u8; 64],
    peer: &[u8; 43],
) -> Result<(), Error> {
    let snapshot = proto::RouterSnapshot {
        version: proto::ROUTER_SNAPSHOT_VERSION,
        config,
        keys: vec![],
        children: vec![],
        addresses: vec![],
        routes: vec![],
        replay: vec![],
        aps_seq: None,
    };
    let encoded = proto::encode_router_snapshot(&snapshot).ok_or("cannot encode router state")?;
    let hub = output.join("hub");
    DirBuilder::new().mode(0o700).create(&hub)?;
    // Separate sender domains for the two directions under one fresh PSK.
    // Session::seal derives its key from the sender ID and leases counters.
    let mut router = *linux;
    router[32] |= 0x80;
    write_new(&hub, "router.snapshot", &encoded)?;
    write_new(&hub, "router.state", &router)?;
    write_new(&hub, "radio.bin", &radio.to_be_bytes())?;
    write_new(&hub, "peer.bin", peer)?;
    write_new(&hub, "router.seal", digest(&SHA256, &encoded).as_ref())?;
    File::open(hub)?.sync_all()?;
    Ok(())
}

fn read_hub_snapshot(
    hub: &Path,
    pins: ApIdentity,
    nwk: Nwk,
    tc: Eui64,
    ip: Ipv4Addr,
) -> Result<proto::RouterSnapshot, Error> {
    let radio = Eui64::from_be_bytes(
        fs::read(hub.join("radio.bin"))?
            .try_into()
            .map_err(|_| "invalid radio record")?,
    );
    let peer: [u8; 43] = fs::read(hub.join("peer.bin"))?
        .try_into()
        .map_err(|_| "invalid coordinator record")?;
    let bytes = fs::read(hub.join("router.snapshot"))?;
    let saved: proto::RouterSnapshot = proto::parse(&bytes).ok_or("invalid AP snapshot")?;
    let state = &saved.config.state;
    pins.check(radio, state.ieee_address)?;
    let coordinator = proto::NetworkState {
        ieee_address: tc,
        nwk_address: Nwk(0),
        ..state.clone()
    };
    if fs::read(hub.join("router.seal"))? != digest(&SHA256, &bytes).as_ref()
        || !saved.supported()
        || proto::encode_router_snapshot(&saved).as_deref() != Some(bytes.as_slice())
        || saved.config.role != proto::NodeRole::Router
        || state.nwk_address != nwk
        || !(1..=0xfff7).contains(&nwk.0)
        || peer != super::peer_record(&coordinator, ip)
    {
        return Err("Slot 2 snapshot or coordinator identity mismatch".into());
    }
    Ok(saved)
}

#[cfg(test)]
#[path = "rotation_test.rs"]
mod rotation_test;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{hex, provision};
    use std::net::{Ipv4Addr, UdpSocket};
    use std::sync::Arc;
    use std::time::Duration;
    use ziggurat_driver::runtime::{TokioRuntime, TokioSpawner};
    use ziggurat_driver::zigbee_stack::{
        ApsAck, RouteDirective, Tunables, TxPriority, ZigbeeNotification, ZigbeeStack,
    };
    use ziggurat_phy::RadioPhy;
    use ziggurat_phy_zloe::{DenyList, ZloeConfig, ZloePhy, Zls2Peer};
    use ziggurat_sim::SimMedium;
    use ziggurat_zigbee::zcl::application::Application;

    #[test]
    fn private_hub_kit_requires_pins_and_spent_checkpoint_and_cannot_be_reissued() {
        let dir = std::env::temp_dir().join(format!("hub-lan-{}", std::process::id()));
        assert!(!dir.exists());
        let coord = Eui64::from_hex("0011223344556677");
        let ip = Ipv4Addr::new(10, 0, 0, 9);
        let first = Eui64([4; 8]);
        let ap = Eui64::from_hex("0200000000000002");
        let args = |router: Eui64, addr: u16, hub: bool| Args {
            fabric: Some(dir.clone()),
            output: dir.join(hex(&router.to_be_bytes())),
            importer: None,
            new_standalone: false,
            hub_radio_eui: hub.then_some(coord),
            probed_ap_eui: hub.then_some(router),
            coordinator_eui: coord,
            router_eui: router,
            coordinator_ip: ip,
            router_nwk: Nwk(addr),
            channel: 25,
        };
        let hub = || args(ap, 0x3142, true);
        let marker = dir.join("hub-radio-0011223344556677");
        assert!(provision(hub()).is_err());
        provision(args(first, 0x3141, false)).unwrap();
        let registry = dir.join("aps.txt");
        let original = b"v1\n0404040404040404 10.0.0.8:19790\n";
        fs::write(&registry, original).unwrap();
        assert!(provision(hub()).is_err());
        let network = dir.join("coordinator.snapshot");
        let mut saved: proto::RouterSnapshot = proto::parse(&fs::read(&network).unwrap()).unwrap();
        saved.version = 2;
        saved.aps_seq = Some(42);
        saved.config.state.network_key_tx_counter = 50_000_000;
        saved.config.state.aps_frame_counter = 40_000_000;
        let checkpoint = proto::encode_router_snapshot(&saved).unwrap();
        fs::write(&network, &checkpoint).unwrap();
        assert!(provision(hub()).is_err());
        fs::write(
            dir.join("coordinator.floor"),
            "0011223344556677 50000000 40000000\n",
        )
        .unwrap();
        let mut bad = hub();
        bad.probed_ap_eui = None;
        assert!(provision(bad).is_err());
        let mut bad = hub();
        bad.probed_ap_eui = Some(first);
        assert!(provision(bad).is_err());
        let mut bad = hub();
        bad.hub_radio_eui = Some(first);
        assert!(provision(bad).is_err());
        assert!(provision(args(ap, 0x3141, false)).is_err());
        assert!(provision(args(ap, 0x3141, true)).is_err());
        for bad in [
            "v1\n",
            "v1\n0404040404040404 127.0.0.1:19790\n",
            "v1\n0200000000000002 10.0.0.8:19790\n",
        ] {
            fs::write(&registry, bad).unwrap();
            assert!(provision(hub()).is_err());
        }
        fs::write(&registry, original).unwrap();
        let lock = File::open(&dir).unwrap();
        lock.try_lock().unwrap();
        assert!(provision(hub()).is_err());
        drop(lock);
        assert!(!marker.exists() && !hub().output.exists());
        provision(hub()).unwrap();
        let output = hub().output;
        let local = output.join("hub");
        assert_eq!(fs::read(&marker).unwrap(), b"0200000000000002");
        assert_eq!(fs::read_dir(&local).unwrap().count(), 5);
        let pins = ApIdentity::new(coord, ap).unwrap();
        let loaded = read_hub_snapshot(&local, pins, Nwk(0x3142), coord, ip).unwrap();
        assert!(read_hub_snapshot(&local, pins, Nwk(0x3142), coord, Ipv4Addr::LOCALHOST).is_err());
        assert!(loaded.config.state.network_key == saved.config.state.network_key);
        assert_eq!(loaded.config.state.network_key_tx_counter, 0);
        assert_eq!(loaded.config.state.aps_frame_counter, 0);
        let mut linux = fs::read(output.join("linux.state")).unwrap();
        assert_eq!(linux[32] & 0x80, 0);
        linux[32] |= 0x80;
        assert!(fs::read(local.join("router.state")).unwrap() == linux);
        assert!(!output.join("configure.bin").exists());
        assert!(fs::read(network).unwrap() == checkpoint);
        assert_eq!(fs::read(&registry).unwrap(), original);

        fs::remove_dir_all(&output).unwrap();
        assert!(provision(hub()).is_err());
        assert!(provision(args(Eui64::from_hex("0200000000000003"), 0x3143, true)).is_err());
        assert!(provision(args(ap, 0x3143, false)).is_err());
        let mut legacy = args(ap, 0x3143, false);
        legacy.fabric = None;
        assert!(provision(legacy).is_err());
        assert!(!output.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn second_ap_after_handover() {
        exercise_handover(false);
    }

    #[test]
    fn cold_rotation_with_two_isolated_aps() {
        exercise_handover(true);
    }

    fn exercise_handover(rotate: bool) {
        let dir = std::env::temp_dir().join(format!("hub-ap-{}-{rotate}", std::process::id()));
        assert!(!dir.exists());
        // Drop the runtime and join outstanding blocking checkpoint writes
        // before removing their directories.
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(run_handover(&dir, rotate));
        fs::remove_dir_all(dir).unwrap();
    }

    async fn run_handover(dir: &Path, rotate: bool) {
        let coord = Eui64::from_hex("0011223344556677");
        let ap = Eui64::from_hex("0200000000000002");
        let args = |radio, router: Eui64, nwk| Args {
            fabric: Some(dir.to_path_buf()),
            output: dir.join(hex(&router.to_be_bytes())),
            importer: None,
            new_standalone: false,
            hub_radio_eui: radio,
            probed_ap_eui: None,
            coordinator_eui: coord,
            router_eui: router,
            coordinator_ip: Ipv4Addr::LOCALHOST,
            router_nwk: Nwk(nwk),
            channel: 25,
        };
        let hub = || args(Some(coord), ap, 0x3142);
        assert!(provision(hub()).is_err());
        assert!(!dir.exists());
        let first = args(None, Eui64([4; 8]), 0x3141);
        let first_dir = first.output.clone();
        provision(first).unwrap();
        let network = dir.join("coordinator.snapshot");
        let original = fs::read(&network).unwrap();
        let mut invalid = hub();
        invalid.coordinator_ip = Ipv4Addr::new(10, 0, 0, 1);
        assert!(provision(invalid).is_err());
        assert!(provision(args(Some(coord), coord, 0x3142)).is_err());
        assert!(provision(args(Some(coord), Eui64([4; 8]), 0x3142)).is_err());
        assert!(provision(args(Some(ap), ap, 0x3142)).is_err());
        assert!(provision(args(Some(coord), ap, 0x3141)).is_err());
        let mut saved: proto::RouterSnapshot = proto::parse(&original).unwrap();
        saved.config.state.aps_frame_counter = 1;
        assert!(check_addresses(&hub(), dir, &saved, 1).is_err());
        saved.config.state.aps_frame_counter = 0;
        saved.addresses.push(proto::AddressEntry {
            ieee: Eui64([5; 8]),
            nwk: Nwk(0x3142),
        });
        assert!(check_addresses(&hub(), dir, &saved, 1).is_err());
        provision(hub()).unwrap();
        assert!(provision(hub()).is_err());
        assert!(fs::read(&network).unwrap() == original);
        assert_eq!(fs::read(dir.join("aps.txt")).unwrap(), b"v1\n");
        let output = hub().output;
        let local = output.join("hub");
        assert_eq!(
            fs::read(local.join("radio.bin")).unwrap(),
            coord.to_be_bytes()
        );
        assert_eq!(
            fs::read(local.join("peer.bin")).unwrap(),
            fs::read(first_dir.join("peer.bin")).unwrap()
        );
        assert!(!output.join("configure.bin").exists());
        // Model the first AP's ESP stack with a second isolated SimRadio.
        let first_cfg = fs::read(first_dir.join("configure.bin")).unwrap();
        write_records(
            &first_dir,
            Eui64([4; 8]),
            proto::parse(&first_cfg[3..]).unwrap(),
            &fs::read(first_dir.join("linux.state"))
                .unwrap()
                .try_into()
                .unwrap(),
            &fs::read(first_dir.join("peer.bin"))
                .unwrap()
                .try_into()
                .unwrap(),
        )
        .unwrap();
        let pins = ApIdentity::new(coord, ap).unwrap();
        let read = || read_hub_snapshot(&local, pins, Nwk(0x3142), coord, Ipv4Addr::LOCALHOST);
        assert!(read_hub_snapshot(&local, pins, Nwk(0x3141), coord, Ipv4Addr::LOCALHOST).is_err());
        assert!(
            read_hub_snapshot(
                &first_dir.join("hub"),
                pins,
                Nwk(0x3141),
                coord,
                Ipv4Addr::LOCALHOST
            )
            .is_err()
        );
        for (name, offset) in [
            ("radio.bin", 0),
            ("peer.bin", 0),
            ("peer.bin", 31),
            ("router.snapshot", 0),
            ("router.seal", 0),
        ] {
            let path = local.join(name);
            let mut data = fs::read(&path).unwrap();
            data[offset] ^= 1;
            fs::write(&path, &data).unwrap();
            assert!(read().is_err());
            data[offset] ^= 1;
            fs::write(&path, &data).unwrap();
        }
        let bind = || UdpSocket::bind("127.0.0.1:0").unwrap();
        let sockets = [bind(), bind(), bind()];
        let [host, first, second] = sockets.each_ref().map(|s| s.local_addr().unwrap());
        drop(sockets);
        let config = |port| ZloeConfig {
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
        };
        let medium = SimMedium::default();
        let registry = vec![
            Zls2Peer {
                eui64: Eui64([4; 8]),
                nwk: Nwk(0x3141),
                addr: first,
                state: first_dir.join("linux.state"),
            },
            Zls2Peer {
                eui64: ap,
                nwk: Nwk(0x3142),
                addr: second,
                state: output.join("linux.state"),
            },
        ];
        let coordinator = ZloePhy::new_managed(medium.radio(), config(host.port()), registry)
            .await
            .unwrap();
        let router = |path: &Path, port| {
            ZloePhy::new(
                medium.radio(),
                ZloeConfig {
                    static_peers: vec![host],
                    psk_state: Some(path.join("router.state")),
                    ..config(port)
                },
            )
        };
        let other = first_dir.join("hub");
        let hub = router(&local, second.port()).await.unwrap();
        let slzb = router(&other, first.port()).await.unwrap();
        assert!(!coordinator.has_local_radio() && hub.has_local_radio() && slzb.has_local_radio());
        let mut nodes = vec![];
        let mut states = [
            proto::parse(&fs::read(network).unwrap()).unwrap(),
            read().unwrap(),
            proto::parse(&fs::read(other.join("router.snapshot")).unwrap()).unwrap(),
        ];
        if rotate {
            states = rotation_test::rotate(dir, states);
        }
        for (phy, saved) in [coordinator, hub, slzb].into_iter().zip(states) {
            phy.set_extended_pan_id(saved.config.state.extended_pan_id);
            let node = ZigbeeStack::<_, TokioRuntime>::new(
                Arc::new(phy),
                proto::network_config(&saved.config),
                Application::default(),
                Tunables::default(),
                TokioSpawner::default(),
            );
            node.state
                .core
                .lock()
                .aib
                .aps_security
                .restore_outgoing_frame_counter(saved.config.state.aps_frame_counter);
            assert!(proto::apply_router_snapshot(&*node, &saved));
            node.start_network().await.unwrap();
            node.spawn_tracked(|s| async move { s.run().await });
            nodes.push(node);
        }
        assert_eq!(nodes[0].state.ieee_address, coord);
        assert_eq!(nodes[1].state.ieee_address, ap);
        tokio::time::timeout(Duration::from_secs(5), async {
            // Accelerate the normal link-status exchange after all three
            // endpoints have started, allowing bidirectional costs to converge.
            let ready = |from: usize, to: usize| {
                let peer = &nodes[to].state;
                nodes[from]
                    .state
                    .core
                    .lock()
                    .nib
                    .neighbors
                    .link(peer.network_address)
                    .is_some_and(|link| {
                        link.eui64 == peer.ieee_address
                            && link.incoming_cost > 0
                            && link.outgoing_cost > 0
                    })
            };
            while !(1..=2).all(|i| ready(0, i) && ready(i, 0)) {
                for node in &nodes {
                    node.send_link_status_broadcast(false)
                        .unwrap()
                        .handed_off()
                        .await
                        .unwrap();
                }
            }
            for (index, (from, to)) in [(0, 1), (1, 0), (0, 2), (2, 0), (0, 1)]
                .into_iter()
                .enumerate()
            {
                let destination = nodes[to].state.network_address;
                let payload = vec![0x11, index as u8, 1];
                let (tx, _) = nodes[from]
                    .send_aps_unicast(
                        destination,
                        0x0104,
                        6,
                        1,
                        1,
                        ApsAck::None,
                        None,
                        0,
                        payload.clone(),
                        None,
                        false,
                        TxPriority::UserNormal,
                        RouteDirective::StackDecides,
                    )
                    .unwrap();
                tx.delivered().await.unwrap();
                while !nodes[to]
                    .next_notifications()
                    .await
                    .into_iter()
                    .any(|event| {
                        matches!(event, ZigbeeNotification::ReceivedApsCommand {source,data,..}
                        if source == nodes[from].state.network_address && data == payload)
                    })
                {}
            }
        })
        .await
        .unwrap();
        for node in nodes {
            node.shutdown().await;
        }
    }
}
