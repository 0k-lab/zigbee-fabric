//! Synthetic cold transition. File readback represents trusted peer evidence
//! in this isolated harness. No access to the live management plane.
use super::*;
use crate::Key;
use proto::rotation::{Checkpoint, Phase, Step};
use ring::rand::{SecureRandom, SystemRandom};

fn fresh() -> Key {
    let mut bytes = [0; 16];
    SystemRandom::new().fill(&mut bytes).unwrap();
    Key(bytes)
}

fn persist(dir: &Path, node: &Checkpoint) -> Checkpoint {
    let id = node.snapshot().config.state.ieee_address;
    let path = dir.join(format!("update-{}", crate::hex(&id.to_be_bytes())));
    let bytes = node.encode().unwrap();
    write_new(dir, "update.tmp", &bytes).unwrap();
    fs::rename(dir.join("update.tmp"), &path).unwrap();
    File::open(dir).unwrap().sync_all().unwrap();
    let data = fs::read(path).unwrap();
    assert!(data == bytes);
    assert!(Checkpoint::decode(&data[..data.len() - 1]).is_none());
    Checkpoint::decode(&data).unwrap()
}

pub(super) fn rotate(
    dir: &Path,
    mut records: [proto::RouterSnapshot; 3],
) -> [proto::RouterSnapshot; 3] {
    let [tc, a, b] = records.each_ref().map(|s| s.config.state.ieee_address);
    let old = records[0].config.state.network_key.clone();
    let [ka, kb] = [fresh(), fresh()];
    // Independent synthetic TCLK pins. The installed pilot lacks these.
    let entry = |partner_ieee, key: &Key| proto::KeyEntry {
        partner_ieee,
        key: key.clone(),
        tx_counter: 81,
        rx_counter: 1,
        seq: 0,
    };
    records[0].version = 2;
    records[0].aps_seq = Some(17);
    records[0].keys = vec![entry(a, &ka), entry(b, &kb)];
    records[1].keys = vec![entry(tc, &ka)];
    records[2].keys = vec![entry(tc, &kb)];
    let half = 0x8000_0000;
    for s in &mut records {
        s.config.state.network_key_seq = 255;
        s.config.state.network_key_tx_counter = half + 65536;
        s.config.state.aps_frame_counter = 200;
        s.replay.push(proto::NwkReplayEntry {
            sender: Eui64([0x12; 8]),
            frame_counter: 12,
        });
    }
    let [c, x, y] = records;
    let mut center = Checkpoint::new(c, half + 1).unwrap();
    let mut first = Checkpoint::new(x, half).unwrap();
    let mut second = Checkpoint::new(y, half + 1).unwrap();
    let mut low = Checkpoint::new(center.snapshot().clone(), half).unwrap();
    let low_peer = Checkpoint::new(second.snapshot().clone(), half).unwrap();
    assert_eq!(
        low.prepare_if_due(&[&first, &low_peer], || panic!("only the floor crossed")),
        Some(false)
    );
    assert_eq!(
        low.prepare_if_due(&[&first, &second], || Some(fresh())),
        Some(true)
    );
    let mut full = center.snapshot().clone();
    full.config.state.aps_frame_counter = u32::MAX - proto::COORDINATOR_COUNTER_RESERVATION;
    let mut blocked = Checkpoint::new(full, half + 1).unwrap();
    assert!(
        blocked
            .prepare_if_due(&[&first, &second], || panic!("APS exhausted"))
            .is_none()
    );
    assert!(
        center
            .prepare_if_due(&[&first], || panic!("missing AP"))
            .is_none()
    );
    assert!(
        center
            .prepare_if_due(&[&first, &second], || Some(old.clone()))
            .is_none()
    );
    assert!(first.prepare_if_due(&[], || Some(fresh())).is_none());
    assert_eq!(
        center.prepare_if_due(&[&first, &second], || Some(fresh())),
        Some(true)
    );
    center = persist(dir, &center);
    let pin = |id| {
        if id == a {
            Some(ka.clone())
        } else if id == b {
            Some(kb.clone())
        } else {
            None
        }
    };
    let mut failed = Checkpoint::decode(&center.encode().unwrap()).unwrap();
    assert!(failed.advance(&[&first, &second], pin, |_| None).is_none());
    assert!(
        center
            .advance(
                &[&first, &second],
                |_| Some(kb.clone()),
                |_| panic!("bad pin")
            )
            .is_none()
    );
    assert!(
        center
            .advance(&[&first], pin, |_| panic!("missing AP"))
            .is_none()
    );
    assert!(
        center
            .advance(&[&first, &first], pin, |_| panic!("duplicate AP"))
            .is_none()
    );

    // Drive from committed state, including one lost transport. Every
    // transition passes through disk before delivery or acknowledgement.
    for (i, expected) in [a, a, b, a, b, tc].into_iter().enumerate() {
        assert_eq!(
            center.prepare_if_due(&[&first, &second], || panic!("regenerated pending key")),
            Some(true)
        );
        let mut restored = None;
        let action = center
            .advance(&[&first, &second], pin, |state| {
                restored = Some(persist(dir, state));
                Some(())
            })
            .unwrap();
        center = restored.unwrap();
        let Step::Send { peer, wire } = action else {
            assert_eq!(expected, tc);
            continue;
        };
        assert_eq!(peer, expected);
        if i == 0 {
            let mut damaged = wire.clone();
            *damaged.last_mut().unwrap() ^= 1;
            assert!(first.receive(tc, &ka, &damaged).is_none());
            assert!(first.receive(b, &ka, &wire).is_none());
            assert!(second.receive(tc, &kb, &wire).is_none());
            continue;
        }
        let recipient = if peer == a { &mut first } else { &mut second };
        let link = pin(peer).unwrap();
        let phase = if i <= 2 {
            Phase::Prepared
        } else {
            Phase::Switched
        };
        if phase == Phase::Switched {
            let mut missing = Checkpoint::new(recipient.snapshot().clone(), half).unwrap();
            assert!(missing.receive(tc, &link, &wire).is_none());
        }
        assert_eq!(recipient.receive(tc, &link, &wire), Some(phase));
        *recipient = persist(dir, recipient);
        assert!(recipient.receive(tc, &link, &wire).is_none());
    }
    assert_eq!(
        center.prepare_if_due(&[&first, &second], || panic!("unexpected repeat")),
        Some(false)
    );
    let updated = [center, first, second].map(|p| p.snapshot().clone());
    for s in &updated {
        let n = &s.config.state;
        assert_ne!(n.network_key, old);
        assert_eq!(n.network_key, updated[0].config.state.network_key);
        assert_eq!(n.network_key_seq, 0);
        assert_eq!(
            n.network_key_tx_counter,
            if n.ieee_address == a { half + 65536 } else { 0 }
        );
        assert_eq!(
            n.aps_frame_counter,
            if n.ieee_address == tc { 205 } else { 200 }
        );
        assert!(s.replay.is_empty());
    }
    assert_eq!(updated[1].keys[0].rx_counter, 205);
    assert_eq!(updated[2].keys[0].rx_counter, 206);
    updated
}
