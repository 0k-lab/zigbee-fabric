use super::*;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::time::Duration;
use ziggurat_driver::zigbee_stack::{NwkDeviceType, Persisted as P, TclkFlavor, TclkSeed};
use ziggurat_driver::ziggurat_ieee_802154::types::{Eui64, Key, Nwk, PanId};

use crate::tests::Fixture;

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
    let raw = codec::encode(&entries).unwrap();
    let restored = codec::decode(&raw).unwrap();
    assert!(P::hold_network(&restored));
    assert!(codec::encode(&restored).unwrap() == raw);
    for n in 0..raw.len() {
        assert!(codec::decode(&raw[..n]).is_none());
        let mut damaged = raw.clone();
        damaged[n] ^= 1;
        assert!(codec::decode(&damaged).is_none());
    }
    let duplicate = codec::encode(&[P::NwkFrameCounter(8), P::NwkFrameCounter(1)]).unwrap();
    assert!(codec::decode(&duplicate).is_none());
}

#[tokio::test]
async fn durable_updates_and_single_owner() {
    let fixture = Fixture::new();
    let dir = fixture.path();
    let mut store =
        Store::create(&dir, vec![P::NwkFrameCounter(200), P::ApsFrameCounter(100)]).unwrap();
    assert!(Store::open(&dir).is_err());
    assert!(Store::create(&dir, vec![]).is_err());
    fs::write(dir.join("pan.state.next"), b"incomplete").unwrap();
    store.commit(P::NwkFrameCounter(400)).await;
    store.write(P::Channel(25)).await;
    assert!(store.upsert(P::ApsFrameCounter(99)).is_err());
    assert!(store.upsert(P::NwkFrameCounter(399)).is_err());
    drop(store);
    let mut reopened = Store::open(&dir).unwrap();
    assert!(matches!(
        reopened.entries(),
        [
            P::NwkFrameCounter(400),
            P::ApsFrameCounter(100),
            P::Channel(25)
        ]
    ));
    reopened.erase(PersistedKey::Channel).await;
    assert_eq!(reopened.entries().len(), 2);
    reopened.erase_network().await;
    assert!(matches!(reopened.entries(), [P::NwkFrameCounter(400)]));
    reopened.erase_all().await;
    drop(reopened);
    assert!(Store::open(&dir).unwrap().entries().is_empty());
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
        let mut store = Store::open(Path::new(".")).unwrap();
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
    let mut reopened = Store::open(&dir).unwrap();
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
