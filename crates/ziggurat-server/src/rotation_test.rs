//! Synthetic cold transition. Each AP reports from its own synced record.
//! The TC receives authenticated summaries. No live management plane.
use super::*;
use crate::Key;
use proto::rotation::{Checkpoint, CounterFloor, Credential, Phase, Round, Step};
use ring::rand::{SecureRandom, SystemRandom};
use std::cell::RefCell;

fn fresh() -> Key {
    let mut bytes = [0; 16];
    SystemRandom::new().fill(&mut bytes).unwrap();
    Key(bytes)
}

fn record(dir: &Path, id: Eui64) -> std::path::PathBuf {
    dir.join(format!("update-{}", crate::hex(&id.to_be_bytes())))
}

fn persist(dir: &Path, floor: &mut CounterFloor, node: &Checkpoint) -> Checkpoint {
    let path = record(dir, node.snapshot().config.state.ieee_address);
    let bytes = node.encode().unwrap();
    write_new(dir, "update.tmp", &bytes).unwrap();
    fs::rename(dir.join("update.tmp"), &path).unwrap();
    File::open(dir).unwrap().sync_all().unwrap();
    let data = fs::read(path).unwrap();
    assert!(data == bytes);
    assert!(Checkpoint::decode(&data[..data.len() - 1]).is_none());
    floor.record(node).unwrap();
    floor.restore(&data).unwrap()
}

pub(super) fn rotate(
    dir: &Path,
    mut records: [proto::RouterSnapshot; 3],
) -> [proto::RouterSnapshot; 3] {
    let [tc, a, b] = records.each_ref().map(|s| s.config.state.ieee_address);
    let old = records[0].config.state.network_key.clone();
    let child = Eui64([0x12; 8]);
    let [ka, kb, kc] = [fresh(), fresh(), fresh()];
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
    records[0].keys = vec![entry(a, &ka), entry(b, &kb), entry(child, &kc)];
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
    let ap_pin = |id| {
        if id == a {
            Some(ka.clone())
        } else if id == b {
            Some(kb.clone())
        } else {
            None
        }
    };
    let pin = |id| {
        if id == child {
            Some(Credential::SleepyChild(kc.clone()))
        } else {
            ap_pin(id).map(Credential::AccessPoint)
        }
    };
    let initial = [&center, &first, &second].map(|n| n.encode().unwrap());
    let low_peer = Checkpoint::new(second.snapshot().clone(), half).unwrap();
    let mut tc_floor = CounterFloor::enroll(&center).unwrap();
    let floors = [&first, &low_peer].map(|ap| RefCell::new(CounterFloor::enroll(ap).unwrap()));
    // A valid checkpoint encoding is not permission to lower any floor.
    check_floors(&mut tc_floor, &center, half + 1);
    check_floors(&mut floors[0].borrow_mut(), &first, half);
    check_floors(&mut floors[1].borrow_mut(), &low_peer, half);
    let new = fresh();
    let poll = || {
        let challenge = fresh().0;
        let reports = [(a, &ka, &floors[0]), (b, &kb, &floors[1])].map(|(id, key, floor)| {
            let report = floor
                .borrow()
                .report(tc, key, &challenge, || fs::read(record(dir, id)).ok())
                .unwrap();
            for secret in [&old, &new, &ka, &kb, &kc] {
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
    persist(dir, &mut floors[0].borrow_mut(), &first);
    // This second decision maker never sends. Give it enough APS history
    // that a rejected pending key cannot be explained by a low counter.
    let mut trial = center.snapshot().clone();
    trial.config.state.aps_frame_counter += 10;
    let mut low = Checkpoint::new(trial, half).unwrap();
    persist(dir, &mut floors[1].borrow_mut(), &low_peer);
    assert_eq!(
        low.prepare_if_due(poll(), pin, || panic!("only the floor crossed")),
        Some(false)
    );
    persist(dir, &mut floors[1].borrow_mut(), &second);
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
        round.reports[0] = CounterFloor::enroll(&trial)
            .unwrap()
            .report(tc, &ka, &round.challenge, || trial.encode())
            .unwrap();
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
    center = persist(dir, &mut tc_floor, &center);
    assert!(tc_floor.restore(&initial[0]).is_none());
    assert!(
        center
            .recover_child(child, pin, |_| panic!("pending key"))
            .is_none()
    );
    let mut failed = Checkpoint::decode(&center.encode().unwrap()).unwrap();
    assert!(failed.advance(poll(), pin, |_| None).is_none());
    assert!(
        center
            .advance(
                poll(),
                |_| Some(Credential::AccessPoint(kb.clone())),
                |_| panic!("bad pin")
            )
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
    assert!(
        floors[0]
            .borrow()
            .report(tc, &ka, &fresh().0, || None)
            .is_none()
    );
    assert!(
        floors[0]
            .borrow()
            .report(tc, &kb, &fresh().0, || fs::read(record(dir, a)).ok())
            .is_none()
    );

    // A lost transport must leave enough counters for all remaining
    // transports, switches, one child recovery and the next boot.
    let mut tight = center.snapshot().clone();
    tight.config.state.aps_frame_counter = u32::MAX - proto::COORDINATOR_COUNTER_RESERVATION - 5;
    let mut short = tight.clone();
    short.config.state.aps_frame_counter += 1;
    let mut short = Checkpoint::new(short, half + 1).unwrap();
    assert!(
        short
            .prepare_if_due(poll(), pin, || panic!("no child budget"))
            .is_none()
    );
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
                        |id| (id != b).then(|| pin(id)).flatten(),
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
                restored = Some(persist(dir, &mut tc_floor, state));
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
        assert!(tc_floor.record(&center).is_none(), "spent APS counter");
        let recipient = if peer == a { &mut first } else { &mut second };
        let link = ap_pin(peer).unwrap();
        let phase = if i <= 2 {
            Phase::Prepared
        } else {
            Phase::Switched
        };
        if phase == Phase::Switched {
            let mut missing = Checkpoint::new(recipient.snapshot().clone(), half).unwrap();
            assert!(missing.receive(tc, &link, &wire).is_none());
        }
        assert_eq!(recipient.receive(tc, &link, &wire).as_ref(), Some(&phase));
        if i == 2 {
            // The second AP has accepted the key only in memory. Its
            // readback report still lacks the staged flag.
            assert_eq!(poll().reports[1][9], 0);
        }
        let index = usize::from(peer != a);
        let mut floor = floors[index].borrow_mut();
        if phase == Phase::Switched {
            let mut lowered = recipient.snapshot().clone();
            lowered.keys[0].rx_counter = 0;
            let seen = if peer == a { half } else { 0 };
            assert!(
                floor
                    .record(&Checkpoint::new(lowered, seen).unwrap())
                    .is_none()
            );
            if peer == a {
                let mut illegal = recipient.snapshot().clone();
                illegal.config.state.network_key_tx_counter = 0;
                assert!(
                    floor
                        .record(&Checkpoint::new(illegal, 0).unwrap())
                        .is_none()
                );
            }
        }
        *recipient = persist(dir, &mut floor, recipient);
        assert!(
            floor
                .report(tc, &link, &fresh().0, || Some(initial[index + 1].clone()))
                .is_none()
        );
        drop(floor);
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
    let mut updated = [&center, &first, &second].map(|p| p.snapshot().clone());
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
    // Restore candidates have the old actual key but can carry *higher*
    // counters than the post-switch records. Even full disk rewind fails.
    for (index, node) in [&center, &first, &second].into_iter().enumerate() {
        let path = record(dir, node.snapshot().config.state.ieee_address);
        fs::write(path, &initial[index]).unwrap();
    }
    assert!(
        tc_floor
            .restore(&fs::read(record(dir, tc)).unwrap())
            .is_none()
    );
    for (index, (id, key)) in [(a, &ka), (b, &kb)].into_iter().enumerate() {
        assert!(
            floors[index]
                .borrow()
                .report(tc, key, &fresh().0, || fs::read(record(dir, id)).ok())
                .is_none()
        );
    }
    for node in [&center, &first, &second] {
        fs::write(
            record(dir, node.snapshot().config.state.ieee_address),
            node.encode().unwrap(),
        )
        .unwrap();
    }
    // A retired key cannot be staged again, even under a new sequence.
    let mut later = center.snapshot().clone();
    later.config.state.network_key_tx_counter = half + 1;
    let mut reused = Checkpoint::new(later, half + 1).unwrap();
    assert_eq!(
        reused.prepare_if_due(poll(), pin, || Some(old.clone())),
        Some(true)
    );
    assert!(tc_floor.record(&reused).is_none());
    wake_child(dir, &mut center, &mut tc_floor, child, &kc, &old, pin);
    updated[0] = center.snapshot().clone();
    updated
}

fn check_floors(floor: &mut CounterFloor, node: &Checkpoint, seen: u32) {
    for change in [
        |s: &mut proto::RouterSnapshot| s.config.state.network_key_tx_counter -= 1,
        |s: &mut proto::RouterSnapshot| s.config.state.aps_frame_counter -= 1,
        |s: &mut proto::RouterSnapshot| s.keys[0].rx_counter -= 1,
        |s: &mut proto::RouterSnapshot| s.keys[0].tx_counter -= 1,
        |s: &mut proto::RouterSnapshot| s.replay[0].frame_counter -= 1,
        |s: &mut proto::RouterSnapshot| s.replay.clear(),
        |s: &mut proto::RouterSnapshot| s.config.state.network_key = fresh(),
        |s: &mut proto::RouterSnapshot| s.config.state.network_key_seq = 0,
        |s: &mut proto::RouterSnapshot| s.config.state.ieee_address.0[0] ^= 1,
    ] {
        let mut trial = node.snapshot().clone();
        change(&mut trial);
        let candidate = Checkpoint::new(trial, seen).unwrap();
        assert!(floor.record(&candidate).is_none());
        assert!(floor.restore(&candidate.encode().unwrap()).is_none());
    }
    let lowered = Checkpoint::new(node.snapshot().clone(), seen - 1).unwrap();
    assert!(floor.record(&lowered).is_none());
    assert!(floor.restore(&node.encode().unwrap()).is_some());
}

// A single device missed the whole update. Model the inner APS command
// extracted on wake, without pretending to implement a radio or TC tunnel.
fn wake_child(
    dir: &Path,
    center: &mut Checkpoint,
    floor: &mut CounterFloor,
    child: Eui64,
    key: &Key,
    old: &Key,
    pin: impl Fn(Eui64) -> Option<Credential> + Copy,
) {
    use ziggurat_driver::zigbee_stack::WELL_KNOWN_LINK_KEY;
    use ziggurat_zigbee::aps::frame::{
        ApsCommandFrameCommand::TransportKey, ApsStandardKeyType, ApsTransportKeyDescriptor,
        EncryptedApsCommandFrame,
    };
    use ziggurat_zigbee::aps::security::{AppliedKey, ApsSecurity};
    use ziggurat_zigbee::crypto::key_transport_key;
    use ziggurat_zigbee::nwk::frame::NwkSecurityHeaderKeyId;

    let tc = center.snapshot().config.state.ieee_address;
    let ap = center.snapshot().keys[0].partner_ieee;
    let current = center.snapshot().config.state.network_key.clone();
    assert!(!deliver_report(child, old, 255, 13, &current));
    // Matching the new sequence alone must not allow stale traffic.
    assert!(!deliver_report(child, old, 0, 14, &current));

    let reject = |_: &Checkpoint| panic!("unverified child");
    assert!(center.recover_child(ap, pin, reject).is_none());
    assert!(center.recover_child(child, |_| None, reject).is_none());
    for wrong in [WELL_KNOWN_LINK_KEY, fresh()] {
        assert!(
            center
                .recover_child(
                    child,
                    |_| Some(Credential::SleepyChild(wrong.clone())),
                    reject
                )
                .is_none()
        );
    }
    let before = center.encode().unwrap();
    let mut interrupted = floor.restore(&before).unwrap();
    assert!(interrupted.recover_child(child, pin, |_| None).is_none());
    let mut issue = || {
        let mut restored = None;
        let message = center
            .recover_child(child, pin, |s| {
                restored = Some(persist(dir, floor, s));
                Some(())
            })
            .unwrap();
        *center = restored.unwrap();
        message
    };
    // Lost delivery, then a retry after reloading the committed TC.
    let lost = issue();
    let wire = issue();
    assert!(floor.restore(&before).is_none());
    assert_eq!(center.snapshot().config.state.aps_frame_counter, 207);

    let mut aps = ApsSecurity::new(WELL_KNOWN_LINK_KEY, child, None, 100);
    aps.restore_device_key(tc, key.clone());
    aps.restore_incoming_frame_counter(tc, 190);
    let frame = EncryptedApsCommandFrame::from_bytes(&wire).unwrap();
    assert_eq!(frame.aux_header.extended_source, Some(tc));
    assert_eq!(
        frame.aux_header.security_control.key_id,
        NwkSecurityHeaderKeyId::KeyTransportKey
    );
    for wrong in [WELL_KNOWN_LINK_KEY, center.snapshot().keys[0].key.clone()] {
        assert!(frame.decrypt(&key_transport_key(&wrong)).is_err());
    }
    let mut bad = wire.clone();
    *bad.last_mut().unwrap() ^= 1;
    let bad = EncryptedApsCommandFrame::from_bytes(&bad).unwrap();
    assert!(aps.decrypt_command(tc, &bad, old).is_none());
    assert_eq!(aps.incoming_frame_counter(tc), Some(190));
    let (plain, applied) = aps.decrypt_command(tc, &frame, old).unwrap();
    assert_eq!(applied, AppliedKey::Device);
    let TransportKey(transport) = plain.command else {
        panic!("missing Transport Key")
    };
    assert_eq!(
        transport.standard_key_type,
        ApsStandardKeyType::StandardNetworkKey
    );
    let ApsTransportKeyDescriptor::NetworkKey(d) = transport.key_descriptor else {
        panic!("missing network key")
    };
    assert_eq!(d.source_address, tc);
    assert_eq!(d.destination_address, child);
    assert_eq!(d.sequence_number, 0);
    assert!(d.key == current);
    assert_eq!(aps.incoming_frame_counter(tc), Some(208));
    for replay in [&lost, &wire] {
        let frame = EncryptedApsCommandFrame::from_bytes(replay).unwrap();
        assert!(aps.decrypt_command(tc, &frame, &d.key).is_none());
    }
    assert!(deliver_report(
        child,
        &d.key,
        d.sequence_number,
        15,
        &current
    ));
}

// Exercise NWK key selection, MIC and duplicate rejection on a real frame.
fn deliver_report(child: Eui64, key: &Key, seq: u8, counter: u32, current: &Key) -> bool {
    use ziggurat_zigbee::nwk::frame::*;
    use ziggurat_zigbee::nwk::security::NwkSecurity;
    let frame = NwkFrame {
        nwk_header: NwkHeader {
            frame_control: NwkFrameControl {
                frame_type: NwkFrameType::Data,
                protocol_version: 2,
                discover_route: NwkRouteDiscovery::Suppress,
                multicast: false,
                security: true,
                source_route: false,
                destination: false,
                extended_source: false,
                end_device_initiator: true,
                reserved1: 0,
            },
            destination: Nwk(0),
            source: Nwk(0x1234),
            radius: 15,
            sequence_number: 17,
            destination_ieee: None,
            source_ieee: None,
            multicast_control: None,
            source_route: None,
        },
        aux_header: Some(NwkAuxHeader {
            security_control: NwkSecurityHeaderControlField {
                security_level: NwkSecurityLevel::NoSecurity,
                key_id: NwkSecurityHeaderKeyId::NetworkKey,
                extended_nonce: true,
                require_verified_frame_counter: false,
            },
            frame_counter: counter,
            extended_source: Some(child),
            key_sequence_number: seq,
        }),
        payload: NwkPayload::Opaque(Nsdu::from_slice(b"sensor").unwrap()),
    };
    let wire = frame.encrypt(key);
    let packet = EncryptedNwkFrame::from_bytes(&wire).unwrap();
    let aux = packet.aux_header.as_ref().unwrap();
    let mut receiver = NwkSecurity::new(current.clone(), 0, 0, 100);
    let Some(active) =
        receiver.inbound_network_key(child, aux.key_sequence_number, aux.frame_counter)
    else {
        return false;
    };
    let Ok(decoded) = packet.decrypt(&active) else {
        return false;
    };
    assert_eq!(decoded.payload, frame.payload);
    receiver.note_inbound_frame_counter(child, aux.frame_counter);
    assert!(
        receiver
            .inbound_network_key(child, seq, aux.frame_counter)
            .is_none()
    );
    true
}
