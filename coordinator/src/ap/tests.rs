//! Offline AP ownership checks. Only --check and --adopt run here.
use super::*;
use crate::{Row, tests::Fixture};
use ring::{
    digest::{SHA256, digest},
    hmac,
};
use std::{io::Write, os::unix::fs::OpenOptionsExt, path::Path};
use ziggurat_ieee_802154::types::Eui64;

const TC: Eui64 = Eui64([1; 8]);

fn stopped() -> proto::RouterSnapshot {
    let mut snapshot = store::router::fixture();
    snapshot.config.state.network_key_tx_counter = 8000;
    snapshot.config.state.aps_frame_counter = 5000;
    snapshot.keys.push(proto::KeyEntry {
        partner_ieee: TC,
        key: ziggurat_ieee_802154::types::Key([6; 16]),
        seq: 0,
        tx_counter: 100,
        rx_counter: 37,
    });
    snapshot.replay.push(proto::NwkReplayEntry {
        sender: TC,
        frame_counter: 41,
    });
    snapshot
}

fn kit(dir: &Path) -> impl Fn(&str) -> Vec<String> {
    kit_with_radio(dir, TC)
}

fn kit_with_radio(dir: &Path, factory: Eui64) -> impl Fn(&str) -> Vec<String> {
    let snapshot = stopped();
    let bytes = proto::encode_router_snapshot(&snapshot).unwrap();
    let mut peer = [0; 43];
    peer[..8].copy_from_slice(&TC.to_bytes());
    peer[8..16].copy_from_slice(&snapshot.config.state.extended_pan_id.to_bytes());
    peer[18] = 1;
    peer[19..35].copy_from_slice(&Ipv4Addr::new(10, 11, 12, 13).to_ipv6_mapped().octets());
    peer[35..37].copy_from_slice(&19790u16.to_le_bytes());

    // One spent AP sender lease with a pinned peer and a committed receive floor.
    let mut transport = [0; 64];
    transport[..32].fill(73);
    transport[32..40].copy_from_slice(&(1u64 << 63 | 7).to_be_bytes());
    transport[40..48].copy_from_slice(&4096u64.to_be_bytes());
    transport[48..56].copy_from_slice(&7u64.to_be_bytes());
    transport[56..].copy_from_slice(&19u64.to_be_bytes());
    let mut mac = hmac::Context::with_key(&hmac::Key::new(hmac::HMAC_SHA256, &transport[..32]));
    mac.update(b"ZLS2 floor v1");
    mac.update(&TC.0);
    mac.update(&transport[32..]);
    let radio = factory.to_be_bytes();
    for (name, data) in [
        ("router.snapshot", bytes.as_slice()),
        ("router.seal", digest(&SHA256, &bytes).as_ref()),
        ("peer.bin", &peer),
        ("radio.bin", &radio),
        ("router.state", &transport),
        ("router.state.floor", mac.sign().as_ref()),
    ] {
        File::options()
            .create_new(true)
            .mode(0o600)
            .write(true)
            .open(dir.join(name))
            .unwrap()
            .write_all(data)
            .unwrap();
    }
    let binding = enrollment::binding(&radio, &peer, &transport, &bytes);
    let path = dir.canonicalize().unwrap();
    move |flag| {
        [
            "ap",
            "--dir",
            path.to_str().unwrap(),
            "--factory-eui",
            &format!("{:016x}", u64::from_le_bytes(factory.0)),
            "--ap-eui",
            "0202020202020202",
            "--nwk",
            "0002",
            "--coordinator-ip",
            "10.11.12.13",
            "--local-ip",
            "10.11.12.14",
            "--binding",
            &binding,
            flag,
        ]
        .map(str::to_owned)
        .into()
    }
}

#[tokio::test]
async fn factory_and_coordinator_are_independent_pins() {
    let f = Fixture::new();
    let args = kit_with_radio(&f.0, Eui64([4; 8]));
    assert!(run(args("--check")).await.is_err());
    let explicit = |flag| {
        let mut a = args(flag);
        a.extend(["--coordinator-eui".into(), "0101010101010101".into()]);
        a
    };
    for option in ["--factory-eui", "--coordinator-eui"] {
        let mut bad = explicit("--adopt");
        let index = bad.iter().position(|s| s == option).unwrap() + 1;
        bad[index] = "0808080808080808".into();
        assert!(run(bad).await.is_err());
    }
    run(explicit("--check")).await.unwrap();
    run(explicit("--adopt")).await.unwrap();
    run(explicit("--check")).await.unwrap();
    let db = Store::open(&f.0.join("router.upstream")).unwrap();
    assert!(
        db.entries()
            .iter()
            .any(|row| matches!(row, Row::TrustCenterAddress(TC)))
    );
}

#[tokio::test]
async fn offline_adoption_fences_the_old_ap_once() {
    let f = Fixture::new();
    let args = kit(&f.0);
    let read = |name| fs::read(f.0.join(name)).unwrap();
    let original = read("router.snapshot");
    let session = read("router.state");
    let floor = read("router.state.floor");
    run(args("--check")).await.unwrap();
    assert!(!f.0.join("router.upstream").exists());
    run(args("--adopt")).await.unwrap();
    assert!(!f.0.join("router.snapshot").exists());
    assert!(original == read("router.retired"));
    assert!(run(args("--adopt")).await.is_err());
    run(args("--check")).await.unwrap();
    assert!(session == read("router.state") && floor == read("router.state.floor"));
    let db = Store::open(&f.0.join("router.upstream")).unwrap();
    assert!(db.saw_relayer(TC.0));
    assert!(
        db.entries()
            .iter()
            .any(|r| matches!(r, Row::NwkFrameCounter(8000)))
    );
    assert!(
        db.entries()
            .iter()
            .any(|r| matches!(r, Row::ApsFrameCounter(5000)))
    );
    drop(db);
    let old = Options::try_parse_from(args("--check")).unwrap();
    assert!(enrollment::open(&old.kit, false).is_err());
    fs::copy(f.0.join("router.retired"), f.0.join("router.snapshot")).unwrap();
    assert!(run(args("--check")).await.is_err());
    assert!(enrollment::open(&old.kit, false).is_err());
}

#[tokio::test]
async fn failed_validation_never_retires_the_pilot() {
    let f = Fixture::new();
    let args = kit(&f.0);
    let lock = File::open(f.0.join("radio.bin")).unwrap();
    lock.try_lock().unwrap();
    assert!(run(args("--adopt")).await.is_err());
    drop(lock);
    let mut wrong = args("--adopt");
    let pin = wrong.iter().position(|s| s == "--binding").unwrap() + 1;
    wrong[pin] = "0".repeat(64);
    assert!(run(wrong).await.is_err());
    for ip in ["10.11.12.13", "127.0.0.1", "10.11.12.255"] {
        let mut invalid = args("--adopt");
        let local = invalid.iter().position(|s| s == "--local-ip").unwrap() + 1;
        invalid[local] = ip.into();
        assert!(run(invalid).await.is_err());
    }
    for name in ["router.state.floor", "router.seal", "router.state"] {
        let path = f.0.join(name);
        let original = fs::read(&path).unwrap();
        let mut changed = original.clone();
        *changed.last_mut().unwrap() ^= 1;
        fs::write(&path, changed).unwrap();
        assert!(run(args("--check")).await.is_err(), "{name}");
        assert!(run(args("--adopt")).await.is_err(), "{name}");
        fs::write(path, original).unwrap();
    }
    assert!(!f.0.join("router.upstream").exists());
    run(args("--check")).await.unwrap();
    fs::create_dir(f.0.join("router.upstream")).unwrap();
    assert!(run(args("--adopt")).await.is_err());
    assert!(f.0.join("router.snapshot").is_file());
    assert!(!f.0.join("router.retired").exists());
}

#[tokio::test]
async fn adopted_state_must_cover_the_original_floors() {
    let f = Fixture::new();
    let args = kit(&f.0);
    run(args("--adopt")).await.unwrap();
    // Valid checksums on an older or unrelated state must not authorize it.
    let changes: &[fn(&mut proto::RouterSnapshot)] = &[
        |s| s.config.state.network_key_tx_counter -= 1,
        |s| s.config.state.aps_frame_counter -= 1,
        |s| s.config.state.network_key.0[0] ^= 1,
        |s| s.config.state.nwk_update_id += 1,
        |s| s.replay[0].frame_counter -= 1,
        |s| s.replay.clear(),
        |s| s.keys[0].rx_counter -= 1,
    ];
    for (i, change) in changes.iter().enumerate() {
        let mut s = stopped();
        change(&mut s);
        let (rows, replay) = store::router::convert(&s, TC).unwrap();
        let alternate = f.0.join(format!("alternate-{i}"));
        Store::create_with_replay(&alternate, rows, replay).unwrap();
        fs::rename(
            alternate.join("pan.state"),
            f.0.join("router.upstream/pan.state"),
        )
        .unwrap();
        assert!(run(args("--check")).await.is_err(), "accepted variant {i}");
    }
}
