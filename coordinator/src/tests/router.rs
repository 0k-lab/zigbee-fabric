//! Exercise the AP as the sole owner of the guarded crypto backend.
use super::*;
#[path = "rejoin.rs"]
mod rejoin;
use crate::{ap, radio::EthernetOnly, store::router};
use tokio::runtime::Runtime;
use ziggurat_driver::zigbee_stack::{DeliveryError, Tunables, ZigbeeStack};
use ziggurat_driver::ziggurat_zigbee::nwk::next_hop::is_direct_neighbor;

#[test]
fn durable_ap_restart() {
    restart("tests::router::durable_ap_restart", Restart::Planned);
}

#[test]
fn cold_ap_restart() {
    restart("tests::router::cold_ap_restart", Restart::Cold);
}

#[test]
fn unmeasured_ap_restart() {
    restart("tests::router::unmeasured_ap_restart", Restart::Unmeasured);
}

#[derive(Clone, Copy, PartialEq)]
enum Restart {
    Planned,
    Cold,
    Unmeasured,
}

fn restart(name: &str, mode: Restart) {
    // The host trials in this test binary require their own singleton.
    if std::env::var_os("FABRIC_TEST_AP_OWNER").is_some() {
        // The cold case drops the AP's entire runtime. The other nodes
        // keep running in the trial runtime throughout the outage.
        let mut isolated = (mode != Restart::Planned).then(|| {
            tokio::runtime::Builder::new_multi_thread()
                // Cancellation must not destroy the storage owner on one
                // worker while another still runs a pending transmit.
                .worker_threads(1)
                .enable_all()
                .build()
                .unwrap()
        });
        run_trial(60, async |f| trial(f, mode, &mut isolated).await);
    } else {
        assert!(
            std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name, "--nocapture"])
                .env("FABRIC_TEST_AP_OWNER", "1")
                .status()
                .unwrap()
                .success()
        );
    }
}

async fn trial(f: &Fixture, mode: Restart, isolated: &mut Option<Runtime>) {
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
            if mode == Restart::Unmeasured {
                assert!(
                    !db.entries()
                        .iter()
                        .any(|r| matches!(r, Persisted::Route { .. }))
                );
            } else {
                assert!(!db.entries().iter().any(|r| matches!(
                    r,
                    Persisted::Route {
                        destination: Nwk(0),
                        ..
                    }
                )));
                assert!(db.entries().iter().any(|r| matches!(r, Persisted::Route {destination,next_hop,..} if *destination==nwk && *next_hop == nwk)));
            }
            assert!(db.saw_relayer(tc.0));
            assert!(db.saw_relayer(end.0));
            assert!(db.saw_relayer(sleepy.0));
            assert!(
                db.entries()
                    .iter()
                    .any(|r| matches!(r,Persisted::Child { ieee, .. } if *ieee == sleepy))
            );
        }
        // A fresh hub does not share the Trust Center's factory address.
        let factory = if mode == Restart::Planned {
            Eui64([8; 8])
        } else {
            tc
        };
        let radio = medium.radio().with_factory(factory);
        medium.connect(&radio, &child_radio);
        let runtime = isolated
            .as_ref()
            .map(|r| r.handle().clone())
            .unwrap_or_else(tokio::runtime::Handle::current);
        let peer = peer.clone();
        let (router, runner, routes) = runtime
            .spawn(async move {
                let phy = Arc::new(
                    ZloePhy::loopback_router(radio, ap_port, peer, ap_id, Nwk(2))
                        .await
                        .unwrap(),
                );
                phy.set_extended_pan_id(extended);
                let (router, routes) = ap::driver(phy, db).unwrap();
                let router = Arc::new(router);
                let task = router.clone();
                let runner = tokio::spawn(async move { task.run().await });
                (router, runner, routes)
            })
            .await
            .unwrap();
        let stack = router.start().await.unwrap();
        {
            let core = stack.state.core.lock();
            assert!(core.trust_center.is_none());
            assert_eq!(core.nib.routing.next_hop(Nwk(0)), Some(Nwk(0)));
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
        if mode == Restart::Unmeasured && boot != 0 {
            cold_delivery(&stack, &child, &coordinator).await;
        } else {
            let start = std::time::Instant::now();
            send(&child, &coordinator, 84 + boot).await;
            if boot != 0 {
                eprintln!("confirmed tag=85 after {:?}", start.elapsed());
            }
        }
        send(&coordinator, &child, 86 + boot).await;
        if boot != 0 {
            send(&router, &coordinator, 81).await;
            send(&coordinator, &router, 83).await;
        }
        assert_eq!(observer.recv().await.unwrap().channel, channel);
        if boot == 0 && mode != Restart::Unmeasured {
            // Let the radio report its actual outgoing cost before the cut.
            let mut ticks = tokio::time::interval(Duration::from_secs(1));
            loop {
                ticks.tick().await;
                if routes.save(&stack).unwrap() {
                    break;
                }
            }
        }
        if let Some(runtime) = isolated.take() {
            tokio::task::spawn_blocking(move || drop(runtime))
                .await
                .unwrap();
            assert!(runner.await.unwrap_err().is_cancelled());
        } else {
            ap::shutdown(&router, &routes).await.unwrap();
            runner.abort();
            let _ = runner.await;
        }
    }
}

// Receipt at the TC and reception of its ACK at the sending router are
// separate observations while the AP relearns its radio neighbors.
async fn cold_delivery(
    ap: &ZigbeeStack<ZloePhy<SimRadio>, TokioRuntime>,
    child: &Node<SimRadio>,
    coordinator: &Node<Host>,
) {
    let nwk = child.stack().unwrap().state.core.lock().nib.network_address;
    let direct = || {
        is_direct_neighbor(
            &ap.state.core.lock().nib.neighbors,
            nwk,
            Tunables::default().direct_max_link_cost(),
        )
    };
    let ready = direct();
    let mut events = coordinator.notifications();
    let start = std::time::Instant::now();
    let first = request_aps(child, Nwk(0), vec![1, 85, 2]);
    let ack = async {
        let result = first.delivered().await;
        eprintln!("tag=85 ACK {result:?} after {:?}", start.elapsed());
        if let Err(error) = result {
            assert!(
                !ready && matches!(error, DeliveryError::ApsAckTimeout),
                "{error:?}"
            );
        }
    };
    let recovery = async {
        loop {
            if let ZigbeeNotification::ReceivedApsCommand { source, data, .. } = events.recv().await
                && source == nwk
                && data == [1, 85, 2]
            {
                eprintln!("received tag=85 after {:?}", start.elapsed());
                break;
            }
        }
        while !direct() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        eprintln!("RF link ready after {:?}", start.elapsed());
        // Test a fresh message, without resending the first command.
        send(child, coordinator, 88).await;
        eprintln!("confirmed tag=88 after {:?}", start.elapsed());
    };
    tokio::join!(ack, recovery);
}
