//! Old AP process, public-driver coordinator. Both use synthetic PAN data.
use super::*;
use std::process::{Child, Command, Stdio};
use tokio::time::sleep;
use ziggurat_ieee_802154::types::{Key, PanId};

type Stack = ziggurat_driver::zigbee_stack::ZigbeeStack<Host, TokioRuntime>;
#[path = "../../../crates/ziggurat-server/src/join_routes.rs"]
mod join_routes;

struct Peer(Child);

impl Peer {
    async fn wait_for(&mut self, path: PathBuf) {
        while !path.exists() {
            assert!(
                self.0.try_wait().unwrap().is_none(),
                "AP exited before {path:?}"
            );
            sleep(Duration::from_millis(20)).await;
        }
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        self.0.wait().unwrap();
    }
}

#[test]
#[ignore = "run with tools/test-compat.sh"]
fn pilot_ap_compatibility() {
    run_trial(60, async |f| mixed_trial(f, false).await);
    run_trial(60, async |f| mixed_trial(f, true).await);
}

async fn mixed_trial(fixture: &Fixture, migrate: bool) {
    let dir = fixture.path();
    let proxy = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let proxy_port = proxy.local_addr().unwrap().port();
    let reserved = [(); 3].map(|_| UdpSocket::bind("127.0.0.1:0").unwrap());
    let [host, hub, esp] = reserved.each_ref().map(|s| s.local_addr().unwrap().port());
    drop(reserved);
    let peers: Vec<_> = [(2u8, hub, 2), (3, proxy_port, 0x42)]
        .into_iter()
        .map(|(id, port, key)| Zls2Peer {
            addr: ([127, 0, 0, 1], port).into(),
            eui64: Eui64([id; 8]),
            nwk: Nwk(id.into()),
            state: state(&fixture.0, key, 1),
        })
        .collect();
    let (done, stop) = tokio::sync::oneshot::channel();
    let forward = tokio::spawn(capture(proxy, host, esp, stop));
    let spawn = |test: &str| {
        let mut child = Command::new(std::env::var_os("FABRIC_PILOT_PEER").unwrap());
        child.env_remove("PILOT_MIGRATION");
        if migrate {
            child.env("PILOT_MIGRATION", "1");
        }
        Peer(
            child
                .args(["--exact", test, "--ignored", "--nocapture"])
                .current_dir(&fixture.0)
                .env("HOST", host.to_string())
                .env("HUB", hub.to_string())
                .env("ESP", esp.to_string())
                .env("PROXY", proxy_port.to_string())
                .env("HUB_STATE", &peers[0].state)
                .env("ESP_STATE", &peers[1].state)
                .stdin(Stdio::piped())
                .spawn()
                .unwrap(),
        )
    };
    let mut addresses = [None; 2];
    let mut peer = spawn("pilot_ap_peer");
    let mut floors_after_transfer = None;
    if migrate {
        let mut old = spawn("pilot_previous_owner");
        while old.0.try_wait().unwrap().is_none() {
            assert!(
                peer.0.try_wait().unwrap().is_none(),
                "AP exited before transfer"
            );
            sleep(Duration::from_millis(20)).await;
        }
        assert!(old.0.wait().unwrap().success());
        let bytes = fs::read(fixture.0.join("pilot.snapshot")).unwrap();
        let floors = fs::read_to_string(fixture.0.join("pilot.floor")).unwrap();
        let (nwk, aps) = floors.split_once(' ').unwrap();
        let registry: Vec<_> = peers.iter().map(|p| (p.nwk, p.eui64)).collect();
        let floors = (nwk.parse().unwrap(), aps.parse().unwrap());
        floors_after_transfer = Some(floors);
        let (rows, replay) = crate::store::pilot::convert(&bytes, TC, floors, &registry).unwrap();
        for row in &rows {
            if let Persisted::Address { ieee, nwk } = row {
                for i in 0..2 {
                    if *ieee == Eui64([0xa0 + i as u8; 8]) {
                        addresses[i] = Some(*nwk);
                    }
                }
            }
        }
        assert!(addresses.iter().all(Option::is_some));
        assert_eq!(replay.len(), 2);
        Store::create_with_replay(&dir, rows, replay).unwrap();
        eprintln!("pilot owner exited, imported both children and replay floors");
    } else {
        Pan {
            eui: TC,
            id: PanId(0x1234),
            extended: Eui64([0xaa; 8]),
            channel: 15,
        }
        .create(&dir, Key([0x55; 16]), 255)
        .unwrap();
    }
    let mut coordinator = Coordinator::start(&dir, host, peers.clone()).await.unwrap();
    if let Some((nwk, aps)) = floors_after_transfer {
        let stack = coordinator.driver.stack().unwrap();
        let core = stack.state.core.lock();
        assert!(core.nib.nwk_security.outgoing_frame_counter() >= nwk);
        assert!(core.aib.aps_security.outgoing_frame_counter() >= aps);
        assert!(core.has_unique_link_key(Eui64([0x59; 8])));
        assert!(
            core.aib
                .aps_security
                .device_key(Eui64([0x59; 8]))
                .unwrap()
                .key
                .0
                == [0x29; 16]
        );
        assert_eq!(
            core.aib
                .aps_security
                .incoming_frame_counter(Eui64([0x59; 8])),
            Some(1234)
        );
    }
    for round in u8::from(migrate)..=1 {
        let mut joins = join_routes::JoinRoutes::default();
        let mut events = coordinator.driver.notifications();
        let stack = coordinator.driver.stack().unwrap();
        if round == 0 {
            peer.wait_for(fixture.0.join("listening")).await;
            stack.open_network(60).unwrap().handed_off().await.unwrap();
        } else {
            peer.0.stdin.take().unwrap().write_all(b"resume\n").unwrap();
        }
        for i in 0..2 {
            let tag = 10 + 2 * round + i as u8;
            let uplink = format!("satellite-uplink-{tag}");
            loop {
                let Ok(event) = timeout(Duration::from_millis(100), events.recv()).await else {
                    assert!(
                        peer.0.try_wait().unwrap().is_none(),
                        "AP process exited early"
                    );
                    continue;
                };
                joins.observe(&stack, &event);
                match event {
                    ZigbeeNotification::DeviceJoined {
                        ieee, nwk, parent, ..
                    } => {
                        let index = [Eui64([0xa0; 8]), Eui64([0xa1; 8])]
                            .iter()
                            .position(|&e| e == ieee)
                            .expect("unexpected child");
                        assert_eq!(round, 0);
                        assert_eq!(parent, peers[index].nwk);
                        addresses[index] = Some(nwk);
                        eprintln!("joined {nwk:?} via {parent:?}");
                    }
                    ZigbeeNotification::ReceivedApsCommand { source, data, .. }
                        if data == uplink.as_bytes() =>
                    {
                        assert_eq!(Some(source), addresses[i]);
                        eprintln!("coordinator received {uplink} from {source:?}");
                        break;
                    }
                    _ => {}
                }
            }
            let hint = joins.hint(&stack, addresses[i].unwrap());
            assert_eq!(hint, (round == 0).then_some(peers[i].nwk));
            let (sent, _) = stack
                .send_aps_unicast(
                    addresses[i].unwrap(),
                    0x0104,
                    6,
                    1,
                    1,
                    ApsAck::None,
                    None,
                    30,
                    format!("downlink-{tag}").into_bytes(),
                    None,
                    i == 0,
                    TxPriority::UserNormal,
                    hint.map_or(RouteDirective::StackDecides, |hop| {
                        RouteDirective::Hint(ziggurat_driver::zigbee_stack::HostRoute::NextHop(hop))
                    }),
                )
                .unwrap();
            sent.delivered().await.unwrap();
        }
        if round == 0 {
            assert_ne!(addresses[0], addresses[1]);
            peer.wait_for(fixture.0.join("ready")).await;
            stack.open_network(0).unwrap().delivered().await.unwrap();
            drop(stack);
            drop(events);
            coordinator.stop().await.unwrap();
            coordinator = Coordinator::start(&dir, host, peers.clone()).await.unwrap();
        }
    }
    while peer.0.try_wait().unwrap().is_none() {
        sleep(Duration::from_millis(20)).await;
    }
    assert!(peer.0.wait().unwrap().success());
    coordinator.stop().await.unwrap();
    done.send(()).unwrap();
    verify_codec(forward.await.unwrap());
}

// Forward unchanged. Run mbedTLS after delivery, outside the ACK deadline.
async fn capture(
    proxy: tokio::net::UdpSocket,
    host: u16,
    esp: u16,
    mut stop: tokio::sync::oneshot::Receiver<()>,
) -> Vec<(u64, Vec<u8>)> {
    let mut packets = Vec::new();
    let mut buf = [0; 2048];
    loop {
        let (len, src) = tokio::select! {
            _ = &mut stop => return packets,
            packet = proxy.recv_from(&mut buf) => packet.unwrap(),
        };
        let (dst, sender) = if src.port() == host {
            (esp, 1u64)
        } else if src.port() == esp {
            (host, 1u64 << 63)
        } else {
            continue;
        };
        proxy
            .send_to(&buf[..len], ("127.0.0.1", dst))
            .await
            .unwrap();
        packets.push((sender, buf[..len].to_vec()));
    }
}

fn verify_codec(packets: Vec<(u64, Vec<u8>)>) {
    let verify = |packet: &[u8]| {
        let mut cmd = Command::new(std::env::var_os("ZLS2_PEER").unwrap())
            .arg("--verify")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        cmd.stdin.take().unwrap().write_all(packet).unwrap();
        cmd.wait_with_output().unwrap()
    };
    let mut data = [0; 2];
    let mut seen = std::collections::HashSet::new();
    for (sender, wire) in &packets {
        let result = verify(wire);
        assert!(result.status.success());
        assert_eq!(wire[5..13], sender.to_be_bytes());
        let counter = u64::from_be_bytes(wire[13..21].try_into().unwrap());
        assert!(seen.insert((*sender, counter)), "reused ZLS2 nonce");
        if result.stdout.starts_with(b"ZL\x02\x00") && result.stdout.len() > 27 {
            data[(sender >> 63) as usize] += 1;
        }
    }
    assert!(data.iter().all(|&n| n > 0));
    let mut bad = packets[0].1.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert_eq!(verify(&bad).status.code(), Some(1));
    eprintln!(
        "SLZB codec verified {} packets, data host/AP {data:?}, bad tag rejected",
        packets.len()
    );
}
