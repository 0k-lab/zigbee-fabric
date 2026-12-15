//! Synthetic cold transition. Each AP reports from its own synced record.
//! The TC receives authenticated summaries. No live management plane.
use super::*;
use crate::Key;
use proto::rotation::{Checkpoint, Phase, Round, Step};
use ring::rand::{SecureRandom, SystemRandom};

fn fresh() -> Key {
    let mut bytes = [0; 16];
    SystemRandom::new().fill(&mut bytes).unwrap();
    Key(bytes)
}

fn record(dir: &Path, id: Eui64) -> std::path::PathBuf {
    dir.join(format!("update-{}", crate::hex(&id.to_be_bytes())))
}

fn persist(dir: &Path, node: &Checkpoint) -> Checkpoint {
    let path = record(dir, node.snapshot().config.state.ieee_address);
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
    let pin = |id| {
        if id == a {
            Some(ka.clone())
        } else if id == b {
            Some(kb.clone())
        } else {
            None
        }
    };
    let new = fresh();
    let poll = || {
        let challenge = fresh().0;
        let reports = [(a, &ka), (b, &kb)].map(|(id, key)| {
            let report =
                Checkpoint::report(tc, key, &challenge, || fs::read(record(dir, id)).ok()).unwrap();
            for secret in [&old, &new, &ka, &kb] {
                assert!(!report.windows(16).any(|w| w == secret.0));
            }
            report
        });
        Round {
            challenge,
            reports: reports.to_vec(),
        }
    };
    let missing = || {
        let mut r = poll();
        r.reports.pop();
        r
    };
    persist(dir, &first);
    // This second decision maker never sends. Give it enough APS history
    // that a rejected pending key cannot be explained by a low counter.
    let mut trial = center.snapshot().clone();
    trial.config.state.aps_frame_counter += 10;
    let mut low = Checkpoint::new(trial, half).unwrap();
    let low_peer = Checkpoint::new(second.snapshot().clone(), half).unwrap();
    persist(dir, &low_peer);
    assert_eq!(
        low.prepare_if_due(poll(), pin, || panic!("only the floor crossed")),
        Some(false)
    );
    persist(dir, &second);
    assert_eq!(
        low.prepare_if_due(poll(), pin, || Some(fresh())),
        Some(true)
    );
    // Valid AP credentials cannot authorize a different PAN, a low TC
    // transmit floor or an AP with no headroom for its next boot.
    for change in [
        |s: &mut proto::RouterSnapshot| s.config.state.pan_id.0 ^= 1,
        |s: &mut proto::RouterSnapshot| s.keys[0].rx_counter = 202,
        |s: &mut proto::RouterSnapshot| s.config.state.aps_frame_counter = u32::MAX - 1,
        |s: &mut proto::RouterSnapshot| s.config.state.network_key_tx_counter = u32::MAX,
    ] {
        let mut changed = first.snapshot().clone();
        change(&mut changed);
        let trial = Checkpoint::new(changed, half).unwrap();
        let mut round = poll();
        round.reports[0] =
            Checkpoint::report(tc, &ka, &round.challenge, || trial.encode()).unwrap();
        assert!(
            center
                .prepare_if_due(round, pin, || panic!("unsafe AP"))
                .is_none()
        );
    }
    let mut full = center.snapshot().clone();
    full.config.state.aps_frame_counter = u32::MAX - proto::COORDINATOR_COUNTER_RESERVATION;
    let mut blocked = Checkpoint::new(full, half + 1).unwrap();
    assert!(
        blocked
            .prepare_if_due(poll(), pin, || panic!("APS exhausted"))
            .is_none()
    );
    assert!(
        center
            .prepare_if_due(missing(), pin, || panic!("missing AP"))
            .is_none()
    );
    assert!(
        center
            .prepare_if_due(poll(), pin, || Some(old.clone()))
            .is_none()
    );
    assert!(
        first
            .prepare_if_due(poll(), pin, || Some(fresh()))
            .is_none()
    );
    assert_eq!(
        center.prepare_if_due(poll(), pin, || Some(new.clone())),
        Some(true)
    );
    center = persist(dir, &center);
    let mut failed = Checkpoint::decode(&center.encode().unwrap()).unwrap();
    assert!(failed.advance(poll(), pin, |_| None).is_none());
    assert!(
        center
            .advance(poll(), |_| Some(kb.clone()), |_| panic!("bad pin"))
            .is_none()
    );
    assert!(
        center
            .advance(missing(), pin, |_| panic!("missing AP"))
            .is_none()
    );
    let mut duplicate = poll();
    duplicate.reports[1] = duplicate.reports[0];
    assert!(
        center
            .advance(duplicate, pin, |_| panic!("duplicate AP"))
            .is_none()
    );
    let mut stale = poll();
    stale.challenge = fresh().0;
    assert!(
        center
            .advance(stale, pin, |_| panic!("stale round"))
            .is_none()
    );

    // Corrupt every field and tag bit without access to signing keys.
    let original = poll();
    for i in 0..original.reports[0].len() * 8 {
        let mut reports = original.reports.clone();
        reports[0][i / 8] ^= 1 << (i % 8);
        let altered = Round {
            challenge: original.challenge,
            reports,
        };
        assert!(
            center
                .advance(altered, pin, |_| panic!("tampered report"))
                .is_none()
        );
    }
    assert!(Checkpoint::report(tc, &ka, &fresh().0, || None).is_none());
    assert!(Checkpoint::report(tc, &kb, &fresh().0, || fs::read(record(dir, a)).ok()).is_none());

    // A lost transport must leave enough counters for all remaining
    // transports, switches and the coordinator's restart reservation.
    let mut tight = center.snapshot().clone();
    tight.config.state.aps_frame_counter = u32::MAX - proto::COORDINATOR_COUNTER_RESERVATION - 4;
    let mut tight = Checkpoint::new(tight, half + 1).unwrap();
    assert_eq!(
        tight.prepare_if_due(poll(), pin, || Some(fresh())),
        Some(true)
    );
    assert!(matches!(
        tight.advance(poll(), pin, |_| Some(())),
        Some(Step::Send { .. })
    ));
    assert!(
        tight
            .advance(poll(), pin, |_| panic!("spent switch budget"))
            .is_none()
    );

    // Drive from committed state, including one lost transport. Every
    // transition passes through disk before delivery or acknowledgement.
    for (i, expected) in [a, a, b, a, b, tc].into_iter().enumerate() {
        assert_eq!(
            center.prepare_if_due(poll(), pin, || panic!("regenerated pending key")),
            Some(true)
        );
        if expected == tc {
            // Final activation still requires both independently pinned
            // keys, even though no more commands need encryption.
            assert!(
                center
                    .advance(
                        poll(),
                        |id| (id == a).then(|| ka.clone()),
                        |_| panic!("unverified final AP")
                    )
                    .is_none()
            );
            let mut mixed = poll();
            mixed.reports[1] = poll().reports[1];
            assert!(
                center
                    .advance(mixed, pin, |_| panic!("stale final evidence"))
                    .is_none()
            );
        }
        let mut restored = None;
        let action = center
            .advance(poll(), pin, |state| {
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
        if i == 2 {
            // The second AP has accepted the key only in memory. Its
            // readback report still lacks the staged flag.
            assert_eq!(poll().reports[1][9], 0);
        }
        *recipient = persist(dir, recipient);
        if i == 2 {
            assert_eq!(poll().reports[1][9], 1);
            // A distinct pending key with the same sequence fails verification.
            assert!(low.advance(poll(), pin, |_| panic!("wrong key")).is_none());
        }
        assert!(recipient.receive(tc, &link, &wire).is_none());
    }
    assert_eq!(
        center.prepare_if_due(poll(), pin, || panic!("unexpected repeat")),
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
