//! Translate a pilot checkpoint without opening a socket or claiming any lease.
//! The owner of the pilot files verifies the configuration and ZLS2 floors.
use super::{Replay, codec, invalid};
use crate::{Error, Pan, Row};
use fabric_wire::{self as wire, RouterSnapshot, TclkFlavorId};
use ring::digest::{SHA256, digest};
use std::collections::HashSet;
use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::FileTypeExt;
use ziggurat_driver::zigbee_stack::{NwkDeviceType, TclkFlavor, TclkSeed};
use ziggurat_ieee_802154::types::{Eui64, Nwk};

fn valid(ieee: Eui64) -> bool {
    ieee.0 != [0; 8] && ieee.0 != [255; 8]
}

fn unicast(nwk: Nwk) -> bool {
    (1..0xfff8).contains(&nwk.0)
}

pub(crate) fn convert(
    bytes: &[u8],
    identity: Eui64,
    floor: (u32, u32),
    aps: &[(Nwk, Eui64)],
) -> Result<(Vec<Row>, Replay), Error> {
    if bytes.len() > wire::MAX_SNAPSHOT
        || bytes.first() != Some(&wire::COORDINATOR_SNAPSHOT_VERSION)
    {
        return Err("expected a bounded pilot v2 snapshot".into());
    }
    let snapshot: RouterSnapshot = wire::parse(bytes).ok_or_else(invalid)?;
    if wire::encode_router_snapshot(&snapshot).as_deref() != Some(bytes) {
        return Err("noncanonical pilot snapshot".into());
    }
    let cfg = snapshot.config;
    let state = cfg.state;
    // A radio-free coordinator has no direct children. Never silently discard
    // a child table from a coordinator with its own radio.
    if state.ieee_address != identity
        || cfg.depth != 0
        || state.nwk_address != Nwk(0)
        || !cfg.source_routing
        || !snapshot.children.is_empty()
        || floor != (state.network_key_tx_counter, state.aps_frame_counter)
        || [floor.0, floor.1]
            .iter()
            .any(|n| *n == 0 || n.checked_add(4096).is_none())
        || state.tc_link_key.0 == [0; 16]
    {
        return Err("wrong coordinator, topology or counter floors".into());
    }
    let mut ids = HashSet::from([identity]);
    let mut hops = HashSet::new();
    for &(nwk, ieee) in aps {
        if !unicast(nwk) || !valid(ieee) || !ids.insert(ieee) || !hops.insert(nwk) {
            return Err("invalid AP inventory".into());
        }
    }
    let key_hash: [u8; 32] = digest(&SHA256, &state.network_key.0)
        .as_ref()
        .try_into()
        .unwrap();
    let mut rows = vec![
        Row::DeviceType(NwkDeviceType::Coordinator),
        Row::Depth(cfg.depth),
        Row::PanId(state.pan_id),
        Row::ExtendedPanId(state.extended_pan_id),
        Row::NwkAddress(state.nwk_address),
        Row::IeeeAddress(identity),
        Row::NetworkKey {
            key: state.network_key,
            seq: state.network_key_seq,
        },
        Row::TcLinkKey(state.tc_link_key),
        Row::TrustCenterAddress(identity),
        Row::Channel(state.channel),
        Row::UpdateId(state.nwk_update_id),
        Row::TxPower(state.tx_power),
        Row::Concentrator(cfg.source_routing),
        Row::NwkFrameCounter(floor.0),
        Row::ApsFrameCounter(floor.1),
    ];
    if state.has_tclk_seed {
        rows.push(Row::TclkSeed(TclkSeed {
            seed: state.tclk_seed,
            flavor: match state.tclk_flavor {
                TclkFlavorId::ZStack => TclkFlavor::ZStack,
                TclkFlavorId::Ezsp => TclkFlavor::Ezsp,
            },
        }));
    }
    for entry in snapshot.keys {
        if !valid(entry.partner_ieee)
            || entry.partner_ieee == identity
            || entry.seq != 0
            || entry.key.0 == [0; 16]
            || entry.tx_counter > floor.1
            || entry.rx_counter == u32::MAX
        {
            return Err("invalid link key or counter".into());
        }
        rows.push(Row::LinkKey {
            ieee: entry.partner_ieee,
            key: entry.key,
            rx_counter: entry.rx_counter,
        });
    }
    let mut addresses = HashSet::new();
    for a in snapshot.addresses {
        if !valid(a.ieee)
            || a.ieee == identity
            || !unicast(a.nwk)
            || !addresses.insert(a.nwk)
            || ((ids.contains(&a.ieee) || hops.contains(&a.nwk)) && !aps.contains(&(a.nwk, a.ieee)))
        {
            return Err("conflicting pilot address".into());
        }
        rows.push(Row::Address {
            ieee: a.ieee,
            nwk: a.nwk,
        });
    }
    for r in snapshot.routes {
        if !unicast(r.destination) || !hops.contains(&r.next_hop) {
            return Err("invalid destination or unregistered next hop".into());
        }
        rows.push(Row::Route {
            destination: r.destination,
            next_hop: r.next_hop,
            path_cost: r.path_cost,
        });
    }
    let mut replay = Replay::new();
    for r in snapshot.replay {
        if !valid(r.sender)
            || r.sender == identity
            || r.frame_counter == u32::MAX
            || replay
                .insert((key_hash, r.sender.0), r.frame_counter)
                .is_some()
        {
            return Err("invalid replay entry".into());
        }
    }
    if aps
        .iter()
        .any(|(_, eui)| !replay.contains_key(&(key_hash, eui.0)))
    {
        return Err("missing active AP replay floor".into());
    }
    Pan::validate(&rows)?;
    // Decode before publishing. This also rejects duplicate persisted keys.
    let encoded = codec::encode(&rows, &replay).ok_or_else(invalid)?;
    let restored = codec::decode(&encoded).ok_or_else(invalid)?;
    if restored.1 != replay || codec::encode(&restored.0, &restored.1) != Some(encoded) {
        return Err("lossy checkpoint conversion".into());
    }
    Ok(restored)
}

pub(crate) fn run(args: &[String], archive: bool) -> Result<(), Error> {
    let [id, nwk, aps, peers @ ..] = args else {
        return Err("missing pilot floors".into());
    };
    if peers.len() % 2 != 0 {
        return Err("expected AP identity pairs".into());
    }
    let mut registry = Vec::new();
    for pair in peers.chunks_exact(2) {
        registry.push((Nwk::try_from_hex(&pair[1])?, Eui64::try_from_hex(&pair[0])?));
    }
    let mut bytes = Vec::new();
    io::stdin()
        .take(wire::MAX_SNAPSHOT as u64 + 1)
        .read_to_end(&mut bytes)?;
    let (rows, replay) = convert(
        &bytes,
        Eui64::try_from_hex(id)?,
        (nwk.parse()?, aps.parse()?),
        &registry,
    )?;
    if archive {
        // Only the cold backup tool consumes raw key material through a pipe.
        // Reject accidental writes to a terminal or a regular file.
        let out = std::fs::File::from(io::stdout().as_fd().try_clone_to_owned()?);
        if !out.metadata()?.file_type().is_fifo() {
            return Err("archive conversion requires a private pipe".into());
        }
        io::stdout().write_all(&codec::encode(&rows, &replay).ok_or_else(invalid)?)?;
        return Ok(());
    }
    println!(
        "RAM conversion verified: APs={} keys={} addresses={} routes={} replay={}",
        registry.len(),
        rows.iter()
            .filter(|r| matches!(r, Row::LinkKey { .. }))
            .count(),
        rows.iter()
            .filter(|r| matches!(r, Row::Address { .. }))
            .count(),
        rows.iter()
            .filter(|r| matches!(r, Row::Route { .. }))
            .count(),
        replay.len()
    );
    Ok(())
}
