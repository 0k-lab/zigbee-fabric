use super::*;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::time::Duration;
use ziggurat_driver::zigbee_stack::{NwkDeviceType, Persisted as P, TclkFlavor, TclkSeed};
use ziggurat_driver::ziggurat_ieee_802154::types::{Eui64, Key, Nwk, PanId};

use crate::tests::Fixture;

// Exercise the storage API independently of the singleton crypto backend.
fn storage(store: Store) -> Storage {
    Storage {
        inner: Arc::new(Mutex::new(store)),
        limits: Arc::new(
            Limits::new(&[
                P::IeeeAddress(Eui64([1; 8])),
                P::NwkFrameCounter(0),
                P::ApsFrameCounter(0),
            ])
            .unwrap(),
        ),
    }
}

#[test]
fn all_rows_roundtrip_and_detect_corruption() {
    let ieee = Eui64([7; 8]);
    let key = Key([8; 16]);
    let nwk = Nwk(0x1234);
    let entries = vec![
        P::DeviceType(NwkDeviceType::Coordinator),
        P::Depth(0),
        P::PanId(PanId(0x3456)),
        P::ExtendedPanId(Eui64([91; 8])),
        P::NwkAddress(Nwk(0)),
        P::IeeeAddress(ieee),
        P::NetworkKey {
            key: key.clone(),
            seq: 253,
        },
        P::TcLinkKey(Key([99; 16])),
        P::TclkSeed(TclkSeed {
            flavor: TclkFlavor::Ezsp,
            seed: Key([104; 16]),
        }),
        P::TrustCenterAddress(ieee),
        P::Channel(18),
        P::UpdateId(1),
        P::TxPower(-3),
        P::Concentrator(true),
        P::NetworkManager(nwk),
        P::ChannelMask(1 << 18),
        P::NwkFrameCounter(39000),
        P::ApsFrameCounter(93000),
        P::LinkKey {
            ieee,
            key,
            rx_counter: 34,
        },
        P::Child {
            ieee,
            nwk,
            device_type: NwkDeviceType::EndDevice,
            rx_on_when_idle: false,
            timeout: Some(Duration::new(17, 11)),
        },
        P::Address { ieee, nwk },
        P::Route {
            destination: nwk,
            next_hop: Nwk(12),
            path_cost: 4,
        },
        P::SourceRoute {
            destination: nwk,
            relays: vec![Nwk(18), Nwk(81)],
        },
    ];
    let replay = Replay::from([(([11; 32], ieee.0), 65)]);
    let raw = codec::encode(&entries, &replay).unwrap();
    let (restored, counters) = codec::decode(&raw).unwrap();
    assert_eq!(counters, replay);
    assert!(P::hold_network(&restored));
    assert!(codec::encode(&restored, &counters).unwrap() == raw);
    for n in 0..raw.len() {
        assert!(codec::decode(&raw[..n]).is_none());
        let mut damaged = raw.clone();
        damaged[n] ^= 1;
        assert!(codec::decode(&damaged).is_none());
    }
    let duplicate =
        codec::encode(&[P::NwkFrameCounter(8), P::NwkFrameCounter(1)], &replay).unwrap();
    assert!(codec::decode(&duplicate).is_none());
}

#[test]
fn store_releases_lock_even_with_a_duplicated_directory_handle() {
    let f = Fixture::new();
    let dir = f.path();
    let first = Store::create(&dir, vec![P::NwkFrameCounter(42)]).unwrap();
    // A process being spawned can still hold a duplicate until exec.
    let inherited = first.directory.try_clone().unwrap();
    assert_eq!(
        Store::open(&dir).err().unwrap().kind(),
        io::ErrorKind::WouldBlock
    );
    drop(first);
    let second = Store::open(&dir).unwrap();
    assert!(matches!(second.entries(), [P::NwkFrameCounter(42)]));
    drop(inherited);
    assert_eq!(
        Store::open(&dir).err().unwrap().kind(),
        io::ErrorKind::WouldBlock
    );
    drop(second);
    Store::open(&dir).unwrap();
}

#[tokio::test]
async fn durable_updates_and_single_owner() {
    let fixture = Fixture::new();
    let dir = fixture.path();
    let store =
        Store::create(&dir, vec![P::NwkFrameCounter(200), P::ApsFrameCounter(100)]).unwrap();
    assert!(Store::open(&dir).is_err());
    assert!(Store::create(&dir, vec![]).is_err());
    fs::write(dir.join("pan.state.next"), b"incomplete").unwrap();
    let mut store = storage(store);
    store.commit(P::NwkFrameCounter(400)).await;
    store.write(P::Channel(25)).await;
    assert!(
        store
            .inner
            .lock()
            .unwrap()
            .upsert(P::ApsFrameCounter(99))
            .is_err()
    );
    assert!(
        store
            .inner
            .lock()
            .unwrap()
            .upsert(P::NwkFrameCounter(399))
            .is_err()
    );
    drop(store);
    let reopened = Store::open(&dir).unwrap();
    assert!(matches!(
        reopened.entries(),
        [
            P::NwkFrameCounter(400),
            P::ApsFrameCounter(100),
            P::Channel(25)
        ]
    ));
    let mut reopened = storage(reopened);
    reopened.erase(PersistedKey::Channel).await;
    assert_eq!(reopened.inner.lock().unwrap().entries().len(), 2);
    reopened.erase_network().await;
    assert!(matches!(
        reopened.inner.lock().unwrap().entries(),
        [P::NwkFrameCounter(400)]
    ));
    reopened.erase_all().await;
    drop(reopened);
    assert!(Store::open(&dir).unwrap().entries().is_empty());
}

#[test]
fn retained_link_key_cannot_lose_its_replay_floor_on_restart() {
    let fixture = Fixture::new();
    let dir = fixture.path();
    let link = |peer, key, rx_counter| P::LinkKey {
        ieee: Eui64([peer; 8]),
        key: Key([key; 16]),
        rx_counter,
    };
    let mut store = Store::create(&dir, vec![link(2, 7, 10)]).unwrap();
    store.upsert(link(2, 7, 12)).unwrap();
    drop(store);
    let mut store = Store::open(&dir).unwrap();
    let saved = fs::read(dir.join(STATE)).unwrap();
    for stale in [11, 0] {
        assert!(store.upsert(link(2, 7, stale)).is_err());
        assert_eq!(fs::read(dir.join(STATE)).unwrap(), saved);
    }
    assert!(matches!(
        store.entries(),
        [P::LinkKey { rx_counter: 12, .. }]
    ));
    store.upsert(link(2, 7, 12)).unwrap();
    store.upsert(link(3, 7, 1)).unwrap();
    store.upsert(link(2, 8, 0)).unwrap();
    drop(store);
    assert!(matches!(
        Store::open(&dir).unwrap().entries(),
        [P::LinkKey { key, rx_counter: 0, .. }, P::LinkKey { rx_counter: 1, .. }]
            if key.0 == [8; 16]
    ));
}

#[test]
fn reject_insecure_or_corrupt_state() {
    let fixture = Fixture::new();
    let dir = fixture.path();
    drop(Store::create(&dir, vec![P::NwkFrameCounter(900)]).unwrap());
    let path = dir.join(STATE);
    let alias = fixture.0.join("alias");
    symlink(&dir, &alias).unwrap();
    assert!(Store::open(&alias).is_err());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(Store::open(&dir).is_err());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let copy = dir.join("copy");
    fs::rename(&path, &copy).unwrap();
    symlink(&copy, &path).unwrap();
    assert!(Store::open(&dir).is_err());
    fs::rename(copy, &path).unwrap();
    fs::write(&path, b"truncated").unwrap();
    assert!(Store::open(&dir).is_err());
}

#[tokio::test]
async fn failed_commit_stops_the_process() {
    const FLAG: &str = "FABRIC_STORE_FAILURE_TEST";
    if std::env::var_os(FLAG).is_some() {
        assert!(Path::new("pan.state.next").is_dir());
        let mut store = storage(Store::open(Path::new(".")).unwrap());
        store.commit(P::NwkFrameCounter(1000)).await;
        panic!("a failed commit returned");
    }
    let fixture = Fixture::new();
    let dir = fixture.path();
    drop(Store::create(&dir, vec![P::NwkFrameCounter(500)]).unwrap());
    fs::create_dir(dir.join("pan.state.next")).unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("failed_commit_stops_the_process")
        .env(FLAG, "1")
        .current_dir(&dir)
        .output()
        .unwrap()
        .status;
    assert_eq!(status.code(), Some(1));
    assert!(matches!(
        Store::open(&dir).unwrap().entries(),
        [P::NwkFrameCounter(500)]
    ));
}

#[tokio::test]
async fn route_hints_are_consumed_once_and_source_routes_survive() {
    let fixture = Fixture::new();
    let dir = fixture.path();
    let destination = Nwk(7);
    let next_hop = Nwk(4);
    let mut store = Store::create(
        &dir,
        vec![
            P::Route {
                destination,
                next_hop,
                path_cost: 2,
            },
            P::Route {
                destination: Nwk(9),
                next_hop: Nwk(6),
                path_cost: 1,
            },
            P::SourceRoute {
                destination,
                relays: vec![next_hop],
            },
        ],
    )
    .unwrap();
    store.filter_routes(|hop| hop == next_hop).unwrap();
    let mut store = storage(store);
    assert!(matches!(
        store.load().await.as_slice(),
        [
            P::Route {
                destination: Nwk(7),
                next_hop: Nwk(4),
                path_cost: 2
            },
            P::SourceRoute { .. }
        ]
    ));
    drop(store);
    let mut reopened = storage(Store::open(&dir).unwrap());
    assert!(matches!(
        reopened.load().await.as_slice(),
        [P::SourceRoute {
            destination: Nwk(7),
            ..
        }]
    ));
}

#[test]
fn replaced_directory_does_not_receive_old_state() {
    let fixture = Fixture::new();
    let dir = fixture.path();
    let mut original = Store::create(&dir, vec![P::NwkFrameCounter(700)]).unwrap();
    fs::rename(&dir, fixture.0.join("old")).unwrap();
    drop(Store::create(&dir, vec![P::NwkFrameCounter(900)]).unwrap());
    assert!(original.upsert(P::NwkFrameCounter(800)).is_err());
    assert!(matches!(
        Store::open(&dir).unwrap().entries(),
        [P::NwkFrameCounter(900)]
    ));
}

fn secured(sender: u8, counter: u32, key: &Key, seq: u8) -> Vec<u8> {
    use ziggurat_driver::ziggurat_zigbee::nwk::frame::{
        EncryptedNwkFrame, Nsdu, NwkFrame, NwkPayload,
    };
    // Short-address MAC unicast and secured NWK data with extended nonce.
    let mut mac = vec![0x41, 0x88, 1, 0x2b, 0x1a, 0, 0, sender, 0];
    let mut nwk = vec![8, 2, 0, 0, sender, 0, 15, 4, 0x28];
    nwk.extend(counter.to_le_bytes());
    nwk.extend([sender; 8]);
    nwk.push(seq);
    let header = EncryptedNwkFrame::from_bytes(&nwk).unwrap();
    let data = NwkFrame {
        nwk_header: header.nwk_header,
        aux_header: header.aux_header,
        payload: NwkPayload::Opaque(Nsdu::from_slice(&[1, 2, 3]).unwrap()),
    };
    mac.extend_from_slice(&data.encrypt(key));
    mac
}

#[cfg(feature = "linux-ap")]
#[test]
fn router_replay_survives_import_and_reopen() {
    let f = Fixture::new();
    let dir = f.path();
    let tc = Eui64([3; 8]);
    let mut snapshot = router::fixture();
    snapshot.replay.push(fabric_wire::NwkReplayEntry {
        sender: tc,
        frame_counter: 41,
    });
    let (rows, replay) = router::convert(&snapshot, tc).unwrap();
    let mut db = Store::create_with_replay(&dir, rows, replay).unwrap();
    let frame = |counter, dst: u16| {
        let mut bytes = secured(3, counter, &snapshot.config.state.network_key, 0);
        bytes[3..5].copy_from_slice(&snapshot.config.state.pan_id.0.to_le_bytes());
        bytes[5..7].copy_from_slice(&dst.to_le_bytes());
        bytes
    };
    assert!(!db.receive(&frame(41, 2)).unwrap());
    assert!(!db.receive(&frame(42, 0)).unwrap());
    assert!(db.receive(&frame(42, 2)).unwrap());
    drop(db);
    let mut db = Store::open(&dir).unwrap();
    assert!(!db.receive(&frame(42, 2)).unwrap());
    assert!(db.receive(&frame(43, 2)).unwrap());
}

#[test]
fn replay_is_authenticated_and_scoped_to_sender_and_key() {
    use ziggurat_sim::network::CREDENTIALS;
    let fixture = Fixture::new();
    let dir = fixture.path();
    crate::tests::create_pan(&dir);
    let mut db = Store::open(&dir).unwrap();
    let first = CREDENTIALS.network_key;
    let other = Key([8; 16]);
    let mut bad = secured(2, 80, &first, 0);
    *bad.last_mut().unwrap() ^= 1;
    let mut wrong_pan = secured(2, 90, &first, 0);
    wrong_pan[3] ^= 1;
    for frame in [
        bad,
        wrong_pan,
        secured(2, 90, &first, 1),
        secured(2, 90, &other, 0),
        secured(2, u32::MAX, &first, 0),
    ] {
        assert!(!db.receive(&frame).unwrap());
    }
    assert!(db.replay.is_empty());
    assert!(db.receive(&secured(2, 17, &first, 0)).unwrap());
    assert!(db.receive(&secured(3, 17, &first, 0)).unwrap());
    drop(db);
    let mut db = Store::open(&dir).unwrap();
    for n in [17, 16] {
        assert!(!db.receive(&secured(2, n, &first, 0)).unwrap());
    }
    assert!(db.receive(&secured(2, 18, &first, 0)).unwrap());
    // A different key with the same 8-bit sequence has its own history.
    db.upsert(P::NetworkKey {
        key: other.clone(),
        seq: 0,
    })
    .unwrap();
    assert!(db.receive(&secured(2, 1, &other, 0)).unwrap());
    db.upsert(P::NetworkKey {
        key: first.clone(),
        seq: 1,
    })
    .unwrap();
    assert!(!db.receive(&secured(2, 18, &first, 1)).unwrap());
    assert!(db.receive(&secured(2, 19, &first, 1)).unwrap());
}

#[test]
fn concurrent_replay_floors_survive_sigkill() {
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;
    use ziggurat_sim::network::CREDENTIALS;

    const MODE: &str = "FABRIC_REPLAY_CRASH_TEST";
    if let Ok(mode) = std::env::var(MODE) {
        // Separate processes also isolate the simulator's crypto backend.
        let dir = Path::new("store");
        let packet = |id, n| secured(id, n, &CREDENTIALS.network_key, 0);
        if mode == "write" {
            crate::tests::create_pan(dir);
            let db = storage(Store::open(dir).unwrap());
            let receive = db.ingress(None);
            std::thread::scope(|scope| {
                for worker in 0..4 {
                    let receive = &receive;
                    let packet = &packet;
                    scope.spawn(move || {
                        for n in 1..=4 {
                            for id in (2 + worker..66).step_by(4) {
                                assert!(receive(None, &packet(id, n)));
                            }
                        }
                    });
                }
            });
            // SAFETY: send SIGKILL only to this test child, still holding
            // its owner lock. No shutdown handler or destructor can flush.
            unsafe { libc::raise(libc::SIGKILL) };
            panic!("SIGKILL returned");
        }
        assert_eq!(mode, "recover");
        let mut db = Store::open(dir).unwrap();
        assert_eq!(db.replay.len(), 64);
        for id in 2..66 {
            for n in 1..=4 {
                assert!(!db.receive(&packet(id, n)).unwrap());
            }
            assert!(db.receive(&packet(id, 5)).unwrap());
        }
        return;
    }
    let fixture = Fixture::new();
    let run = |mode| {
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "store::tests::concurrent_replay_floors_survive_sigkill",
            ])
            .env(MODE, mode)
            .current_dir(&fixture.0)
            .status()
            .unwrap()
    };
    assert_eq!(run("write").signal(), Some(libc::SIGKILL));
    assert!(run("recover").success());
}

#[test]
fn simultaneous_copies_only_advance_once() {
    use std::sync::Barrier;
    let fixture = Fixture::new();
    let dir = fixture.path();
    crate::tests::create_pan(&dir);
    let db = storage(Store::open(&dir).unwrap());
    let receive = db.ingress(None);
    let frame = secured(2, 1, &ziggurat_sim::network::CREDENTIALS.network_key, 0);
    let gate = Barrier::new(8);
    let count = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    gate.wait();
                    receive(None, &frame)
                })
            })
            .collect();
        threads
            .into_iter()
            .map(|t| t.join().unwrap() as usize)
            .sum::<usize>()
    });
    assert_eq!(count, 1);
    drop(db);
    assert!(!receive(None, &frame));
    assert!(!Store::open(&dir).unwrap().receive(&frame).unwrap());
}

#[test]
fn legacy_snapshot_does_not_reset_replay_state() {
    let fixture = Fixture::new();
    let dir = fixture.path();
    crate::tests::create_pan(&dir);
    let file = dir.join(STATE);
    // Reconstruct the old format with its correct checksum.
    let mut old = fs::read(&file).unwrap();
    old.truncate(old.len() - 32);
    old.drain(5..9);
    old[4] = 1;
    old.extend_from_slice(ring::digest::digest(&ring::digest::SHA256, &old).as_ref());
    fs::write(&file, &old).unwrap();
    assert!(Store::open(&dir).is_err());
    assert_eq!(fs::read(file).unwrap(), old);
}

#[tokio::test]
async fn stalled_aps_commit_stops_before_ccm_and_replay_survives_exit() {
    use std::process::Command;
    use ziggurat_driver::ziggurat_zigbee::{
        aps::{frame::*, security::ApsSecurity},
        nwk::frame::NwkSecurityHeaderKeyId as KeyId,
    };
    use ziggurat_sim::network::CREDENTIALS;

    const MODE: &str = "FABRIC_GUARD_CHILD";
    if let Ok(mode) = std::env::var(MODE) {
        let store = Store::open(Path::new(".")).unwrap();
        if mode == "occupied" {
            use ziggurat_driver::ziggurat_zigbee::crypto::{SoftwareBackend, install};
            install(&SoftwareBackend);
            assert!(Storage::arm(store).is_err());
            return;
        }
        let mut db = Storage::arm(store).unwrap();
        assert!(Limits::install(&db.load().await).is_err());
        let receive = db.ingress(None);
        let packet = secured(2, 17, &CREDENTIALS.network_key, 0);
        let key = Key([6; 16]);
        let mut aps = ApsSecurity::new(key.clone(), Eui64([1; 8]));
        let cmd = ApsCommandFrame {
            frame_control: ApsFrameControl {
                frame_type: ApsFrameType::Command,
                delivery_mode: ApsDeliveryMode::Unicast,
                reserved1: 0,
                security: true,
                ack_request: false,
                extended_header: false,
            },
            counter: 1,
            command: ApsCommandFrameCommand::RequestKey(ApsRequestKeyCommandFrame {
                key_type: ApsRequestKeyType::TrustCenterLinkKey,
                partner_address: None,
            }),
        };
        let encrypt = |aps: &mut ApsSecurity| {
            aps.encrypt_command_with_link_key(&key, KeyId::DataKey, &cmd)
                .to_bytes()
        };
        if mode == "restart" {
            assert!(!receive(None, &packet));
            assert!(receive(None, &secured(2, 18, &CREDENTIALS.network_key, 0)));
            let rows = db.load().await;
            assert!(
                rows.iter()
                    .any(|row| matches!(row, P::ApsFrameCounter(4096)))
            );
            aps.restore_outgoing_frame_counter(4096);
            let next = aps.request_frame_counter_reservation().unwrap();
            db.commit(P::ApsFrameCounter(next)).await;
            aps.frame_counter_reservation_stored(next);
            let _ = encrypt(&mut aps);
            assert_eq!(aps.outgoing_frame_counter(), 4097);
            return;
        }
        if mode == "disk_error" {
            receive(None, &packet);
            panic!("failed replay write returned");
        }
        assert!(receive(None, &packet));
        db.commit(P::NwkFrameCounter(8192)).await;
        db.commit(P::ApsFrameCounter(4096)).await;
        aps.restore_outgoing_frame_counter(4094);
        aps.frame_counter_reservation_stored(4096);
        let _ = encrypt(&mut aps);
        assert_eq!(aps.outgoing_frame_counter(), 4095);
        let next = aps.request_frame_counter_reservation().unwrap();
        if mode == "renew" {
            db.commit(P::ApsFrameCounter(next)).await;
            aps.frame_counter_reservation_stored(next);
            let _ = encrypt(&mut aps);
            assert_eq!(aps.outgoing_frame_counter(), 4096);
            return;
        }
        // Deliberately hold back the next write while upstream issues 4096.
        let _pending = db.commit(P::ApsFrameCounter(next));
        eprintln!("APS 4095 encrypted, next reservation pending");
        let _ = encrypt(&mut aps);
        panic!("unreserved APS counter reached CCM");
    }
    let fixture = Fixture::new();
    let dir = fixture.path();
    crate::tests::create_pan(&dir);
    let run = |mode, dir: &Path| {
        Command::new(std::env::current_exe().unwrap())
            .args(["stalled_aps_commit_stops", "--nocapture"])
            .current_dir(dir)
            .env(MODE, mode)
            .output()
            .unwrap()
    };
    let control = fixture.0.join("control");
    crate::tests::create_pan(&control);
    assert!(run("occupied", &control).status.success());
    assert!(run("renew", &control).status.success());
    fs::create_dir(dir.join("pan.state.next")).unwrap();
    assert_eq!(run("disk_error", &dir).status.code(), Some(1));
    fs::remove_dir(dir.join("pan.state.next")).unwrap();
    assert!(Store::open(&dir).unwrap().replay.is_empty());
    let child = run("stall", &dir);
    let log = String::from_utf8_lossy(&child.stderr);
    assert_eq!(child.status.code(), Some(78), "{log}");
    assert!(log.contains("4095 encrypted") && log.contains("stopped before CCM"));
    let restart = run("restart", &dir);
    assert!(
        restart.status.success(),
        "{}",
        String::from_utf8_lossy(&restart.stderr)
    );
    eprintln!(
        "APS 4095 encrypted, 4096 refused, 4097 after restart. NWK 17 refused after restart, 18 accepted."
    );
}

#[test]
fn pilot_conversion_preserves_leases_and_rejects_ambiguous_state() {
    use fabric_wire as w;
    let tc = Eui64([1; 8]);
    let ap = Eui64([2; 8]);
    let child = Eui64([3; 8]);
    let registry = [(Nwk(2), ap)];
    let floor = (5000, 7000);
    let snapshot = w::RouterSnapshot {
        version: 2,
        config: w::ConfigurePayload {
            role: w::NodeRole::Coordinator,
            source_routing: true,
            depth: 0,
            state: w::NetworkState {
                channel: 25,
                nwk_update_id: 8,
                pan_id: PanId(0x1a2b),
                extended_pan_id: Eui64([9; 8]),
                nwk_address: Nwk(0),
                ieee_address: tc,
                network_key: Key([7; 16]),
                network_key_seq: 255,
                network_key_tx_counter: floor.0,
                tc_link_key: Key(*b"ZigBeeAlliance09"),
                has_tclk_seed: true,
                tclk_seed: Key([8; 16]),
                tclk_flavor: w::TclkFlavorId::Ezsp,
                tx_power: -10,
                aps_frame_counter: floor.1,
            },
        },
        keys: vec![w::KeyEntry {
            key: Key([6; 16]),
            tx_counter: 123,
            rx_counter: 456,
            seq: 0,
            partner_ieee: child,
        }],
        children: vec![],
        addresses: vec![w::AddressEntry {
            ieee: child,
            nwk: Nwk(3),
        }],
        routes: vec![w::RouteEntry {
            destination: Nwk(3),
            next_hop: Nwk(2),
            path_cost: 2,
        }],
        replay: vec![w::NwkReplayEntry {
            sender: ap,
            frame_counter: 87,
        }],
        aps_seq: Some(254),
    };
    let encode = |s: &w::RouterSnapshot| w::encode_router_snapshot(s).unwrap();
    let raw = encode(&snapshot);
    let try_import = |bytes: &[u8]| pilot::convert(bytes, tc, floor, &registry);
    let (rows, replay) = try_import(&raw).unwrap();
    let f = Fixture::new();
    Store::create_with_replay(&f.path(), rows, replay).unwrap();
    let mut db = Store::open(&f.path()).unwrap();
    let rows = db.entries();
    assert!(rows.iter().any(|r| matches!(r, P::NwkFrameCounter(5000))));
    assert!(rows.iter().any(|r| matches!(r, P::ApsFrameCounter(7000))));
    assert!(rows.iter().any(
        |r| matches!(r, P::LinkKey { ieee, key, rx_counter: 456 } if *ieee == child && key.0 == [6; 16])
    ));
    assert!(rows.iter().any(|r| matches!(r, P::TclkSeed(seed) if seed.seed.0 == [8; 16] && seed.flavor == TclkFlavor::Ezsp)));
    assert!(!db.receive(&secured(2, 87, &Key([7; 16]), 255)).unwrap());
    assert!(db.receive(&secured(2, 88, &Key([7; 16]), 255)).unwrap());
    assert!(pilot::convert(&raw, ap, floor, &registry).is_err());
    assert!(pilot::convert(&raw, tc, (5001, 7000), &registry).is_err());
    assert!(pilot::convert(&raw, tc, floor, &[]).is_err());
    for n in 0..raw.len() {
        assert!(try_import(&raw[..n]).is_err());
    }
    assert!(try_import(&[raw, vec![1]].concat()).is_err());
    let invalid_cases: &[fn(&mut w::RouterSnapshot)] = &[
        |s| {
            s.version = 1;
            s.aps_seq = None;
        },
        |s| s.keys[0].tx_counter = 7001,
        |s| s.keys.push(s.keys[0].clone()),
        |s| s.addresses[0].nwk = Nwk(2),
        |s| s.routes[0].next_hop = Nwk(4),
        |s| s.replay.clear(),
        |s| s.replay.push(s.replay[0].clone()),
        |s| s.replay[0].frame_counter = u32::MAX,
    ];
    for change in invalid_cases {
        let mut bad = snapshot.clone();
        change(&mut bad);
        assert!(try_import(&encode(&bad)).is_err());
    }
}

#[test]
fn ingress_only_publishes_durable_authenticated_arrivals() {
    use tokio::sync::broadcast::{channel, error::TryRecvError};
    let fixture = Fixture::new();
    let dir = fixture.path();
    crate::tests::create_pan(&dir);
    let mut db = Store::open(&dir).unwrap();
    let (tx, mut rx) = channel(2);
    let ap = Eui64([3; 8]);
    let tap = Some((ap, &tx));
    let packet = |counter| {
        secured(
            2,
            counter,
            &ziggurat_sim::network::CREDENTIALS.network_key,
            0,
        )
    };
    let mut bad = packet(5);
    *bad.last_mut().unwrap() ^= 1;
    let ack = [2, 0, 37]; // unsecured MAC ACK
    assert_eq!(
        db.receive_frames(&[&bad, &ack], tap).unwrap(),
        [false, true]
    );
    assert!(db.receive(&packet(4)).unwrap()); // no Ethernet peer
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
    // Later frames in the same commit must see the updated floor.
    assert_eq!(
        db.receive_frames(&[&packet(5), &packet(5), &packet(4), &bad], tap)
            .unwrap(),
        [true, false, false, false]
    );
    let event = rx.try_recv().unwrap();
    assert_eq!((event.ap, event.source, event.sequence), (ap, Nwk(2), 4));
    assert!(!db.receive(&packet(5)).unwrap());
    fs::rename(&dir, fixture.0.join("moved")).unwrap();
    assert!(
        db.receive_frames(&[&packet(6), &ack, &packet(7)], tap)
            .is_err()
    );
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
}
