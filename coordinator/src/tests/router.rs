//! Exercise the AP as the sole owner of the guarded crypto backend.
use super::*;
#[path = "rejoin.rs"]
mod rejoin;
use crate::{ap, radio::EthernetOnly, store::router};
use ziggurat_driver::zigbee_stack::Tunables;

#[test]
fn durable_ap_restart() {
    // The host trials in this test binary require their own singleton.
    if std::env::var_os("FABRIC_TEST_AP_OWNER").is_some() {
        run_trial(60, trial);
    } else {
        assert!(
            std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "tests::router::durable_ap_restart",
                    "--nocapture"
                ])
                .env("FABRIC_TEST_AP_OWNER", "1")
                .status()
                .unwrap()
                .success()
        );
    }
}

async fn trial(f: &Fixture) {
    // Only the synthetic TC and remote device are exempt from the guard.
    let tc = Eui64([3; 8]);
    let ap_id = Eui64([6; 8]);
    let end = Eui64([0xa0; 8]);
    assert!(!simulated_peer(&ap_id.0));
    let mut snapshot = router::fixture();
    // Steering joins a full-function router. Only sleepy children need
    // to be available before the first link status after a reboot.
    let sleepy = rejoin::CHILD;
    snapshot.children.push(fabric_wire::ChildEntry {
        ieee: sleepy,
        nwk: rejoin::ADDRESS,
        flags: fabric_wire::ChildFlags {
            device_type: fabric_wire::ChildDeviceType::EndDevice,
            rx_on_when_idle: false,
        },
    });
    snapshot.keys.push(fabric_wire::KeyEntry {
        key: rejoin::AP_TCLK,
        partner_ieee: tc,
        rx_counter: 0,
        tx_counter: 0,
        seq: 0,
    });
    let s = &mut snapshot.config.state;
    s.ieee_address = ap_id;
    let channel = s.channel;
    let extended = s.extended_pan_id;
    let host_port = port();
    let host = Host::new_managed(EthernetOnly::new(tc), config(host_port), vec![])
        .await
        .unwrap();
    host.set_extended_pan_id(extended);
    let ap_port = port();
    host.replace_peers(vec![Zls2Peer {
        addr: ([127, 0, 0, 1], ap_port).into(),
        eui64: ap_id,
        nwk: Nwk(2),
        state: state(&f.0, 6, 1),
    }])
    .unwrap();
    let coordinator = node(Arc::new(host));
    for row in [
        Persisted::DeviceType(NwkDeviceType::Coordinator),
        Persisted::Depth(0),
        Persisted::PanId(s.pan_id),
        Persisted::ExtendedPanId(extended),
        Persisted::NwkAddress(Nwk(0)),
        Persisted::IeeeAddress(tc),
        Persisted::NetworkKey {
            key: s.network_key.clone(),
            seq: 0,
        },
        Persisted::TcLinkKey(WELL_KNOWN_LINK_KEY),
        Persisted::TrustCenterAddress(tc),
        Persisted::Channel(channel),
        Persisted::UpdateId(0),
        Persisted::TxPower(0),
        Persisted::Concentrator(true),
        Persisted::ApsFrameCounter(0),
        Persisted::LinkKey {
            ieee: ap_id,
            key: rejoin::AP_TCLK,
            rx_counter: 0,
        },
        Persisted::LinkKey {
            ieee: sleepy,
            key: rejoin::TCLK,
            rx_counter: 0,
        },
    ] {
        coordinator.write(row).await.unwrap();
    }
    coordinator.start().await.unwrap();
    let (rows, replay) = router::convert(&snapshot, tc).unwrap();
    let dir = f.path();
    drop(Store::create_with_replay(&dir, rows.clone(), replay.clone()).unwrap());
    let peer = Zls2Peer {
        eui64: tc,
        nwk: Nwk(0),
        addr: ([127, 0, 0, 1], host_port).into(),
        state: state(&f.0, 6, (1u64 << 63) | 1),
    };
    let medium = SimMedium::default();
    let child_radio = medium.radio();
    let child = node(Arc::new(child_radio.clone()));
    let mut last = (0, 0);
    for boot in 0..2 {
        if boot != 0 {
            tokio::time::sleep(Tunables::default().aps_duplicate_rejection_timeout()).await;
        }
        let db = Store::open(&dir).unwrap();
        db.verify_router(&rows, &replay).unwrap();
        if boot != 0 {
            let nwk = child.stack().unwrap().state.core.lock().nib.network_address;
            assert!(db.entries().iter().any(|r| matches!(r, Persisted::Route {destination,next_hop,..} if *destination==nwk && *next_hop == nwk)));
            assert!(db.saw_relayer(tc.0));
            assert!(db.saw_relayer(end.0));
            assert!(db.saw_relayer(sleepy.0));
            assert!(
                db.entries()
                    .iter()
                    .any(|r| matches!(r,Persisted::Child { ieee, .. } if *ieee == sleepy))
            );
        }
        let radio = medium.radio().with_factory(tc);
        medium.connect(&radio, &child_radio);
        let phy = Arc::new(
            ZloePhy::loopback_router(radio, ap_port, peer.clone(), ap_id, Nwk(2))
                .await
                .unwrap(),
        );
        phy.set_extended_pan_id(extended);
        let router = Arc::new(ap::driver(phy, db).unwrap());
        let task = router.clone();
        let runner = tokio::spawn(async move { task.run().await });
        let stack = router.start().await.unwrap();
        {
            let core = stack.state.core.lock();
            assert!(core.trust_center.is_none());
            assert_eq!(
                core.nib.neighbors.sleepy_child_eui64(rejoin::ADDRESS),
                Some(sleepy)
            );
            let now = (
                core.nib.nwk_security.outgoing_frame_counter(),
                core.aib.aps_security.outgoing_frame_counter(),
            );
            eprintln!("AP boot {boot} NWK/APS {now:?}");
            if boot != 0 {
                assert!(now.0 > last.0 && now.1 > last.1);
            }
            last = now;
        }
        let mut observer = stack.radio.subscribe_rx();
        if boot == 0 {
            send(&router, &coordinator, 80).await;
            send(&coordinator, &router, 82).await;
            assert!(stack.state.core.lock().has_unique_link_key(tc));
            assert!(!stack.state.core.lock().has_unique_link_key(sleepy));
            rejoin::recover(
                &medium,
                stack.radio.inner(),
                &snapshot.config.state,
                &coordinator,
            )
            .await;
            coordinator.stack().unwrap().permit_joins(60, false);
            stack.permit_joins(60, true);
            let joined = child
                .steer(SteeringConfig {
                    ieee_address: end,
                    tc_link_key: WELL_KNOWN_LINK_KEY,
                    extended_pan_id: None,
                    primary_channels: ChannelMask(1 << channel),
                    secondary_channels: ChannelMask(0),
                    scan_duration: 4,
                })
                .await
                .unwrap();
            assert!(joined.state.core.lock().has_unique_link_key(tc));
            coordinator.stack().unwrap().permit_joins(0, false);
            stack.permit_joins(0, true);
        }
        send(&child, &coordinator, 84 + boot).await;
        send(&coordinator, &child, 86 + boot).await;
        if boot != 0 {
            send(&router, &coordinator, 81).await;
            send(&coordinator, &router, 83).await;
        }
        assert_eq!(observer.recv().await.unwrap().channel, channel);
        ap::shutdown(&router).await.unwrap();
        runner.abort();
        let _ = runner.await;
    }
}
