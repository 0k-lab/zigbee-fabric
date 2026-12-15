//! Shared validation for startup and offline tools. The tools take their
//! own locks around publication. Inspection alone never grants ownership.
use super::{
    Error, Eui64, Ipv4Addr, Nwk, Path, Replay, Row, STATE, codec, floor, invalid, lan, present,
    private, read, source, validate,
};
use crate::WELL_KNOWN_LINK_KEY;
use ring::digest::{SHA256, digest};
use std::collections::HashSet;
use std::io::{self, Read};

pub(super) struct Checkpoint {
    pub rows: Vec<Row>,
    pub replay: Replay,
    nwk: u32,
    aps: u32,
    hash: [u8; 32],
}

pub(super) fn read_transferred(
    root: &Path,
    eui: Eui64,
    local: Ipv4Addr,
) -> Result<Checkpoint, Error> {
    private(root, true)?;
    if present(&root.join("coordinator.snapshot"))? || present(&root.join("coordinator.final"))? {
        return Err("pilot is not fenced".into());
    }
    let retired = source(root, true, "coordinator.transferred")?;
    let original: fabric_wire::RouterSnapshot = fabric_wire::parse(&retired).ok_or_else(invalid)?;
    let state = &original.config.state;
    let min = floor(root, eui)?;
    if original.version != fabric_wire::COORDINATOR_SNAPSHOT_VERSION
        || fabric_wire::encode_router_snapshot(&original).as_deref() != Some(&retired)
        || state.ieee_address != eui
        || (state.network_key_tx_counter, state.aps_frame_counter) != min
    {
        return Err("invalid handover identity or counter floor".into());
    }
    let data = read(&root.join(STATE), super::super::MAX_BYTES as usize)?;
    let (rows, replay) = codec::decode(&data).ok_or_else(invalid)?;
    let pan = validate(root, &rows, eui, local)?;
    let mut nwk = 0;
    let mut aps = 0;
    for row in &rows {
        match row {
            Row::NwkFrameCounter(limit) => nwk = *limit,
            Row::ApsFrameCounter(limit) => aps = *limit,
            Row::NetworkKey { key, seq }
                if *key != state.network_key || *seq != state.network_key_seq =>
            {
                return Err(invalid().into());
            }
            Row::TcLinkKey(key) if *key != state.tc_link_key => return Err(invalid().into()),
            Row::LinkKey {
                ieee,
                key,
                rx_counter,
            } if original.keys.iter().any(|k| {
                k.partner_ieee == *ieee && *key == k.key && *rx_counter < k.rx_counter
            }) =>
            {
                return Err("APS replay floor predates transfer".into());
            }
            _ => {}
        }
    }
    let hash: [u8; 32] = digest(&SHA256, &state.network_key.0)
        .as_ref()
        .try_into()
        .unwrap();
    if pan.id != state.pan_id
        || pan.extended != state.extended_pan_id
        || pan.channel != state.channel
        || nwk < min.0
        || aps < min.1
        || original.replay.iter().any(|r| {
            replay
                .get(&(hash, r.sender.0))
                .is_none_or(|v| *v < r.frame_counter)
        })
    {
        return Err("PAN or replay history predates transfer".into());
    }
    Ok(Checkpoint {
        rows,
        replay,
        nwk,
        aps,
        hash: digest(&SHA256, &data).as_ref().try_into().unwrap(),
    })
}

impl Checkpoint {
    fn senders(&self) -> HashSet<Eui64> {
        self.replay
            .keys()
            .map(|(_, sender)| Eui64(*sender))
            .collect()
    }
}

fn check_pending(root: &Path) -> Result<(), Error> {
    if present(&root.join("pan.state.next"))? {
        return Err("pending coordinator write, verify owner recovery".into());
    }
    Ok(())
}

pub(crate) fn inspect(root: &Path, eui: Eui64, local: Ipv4Addr, mode: &str) -> Result<(), Error> {
    let state = read_transferred(root, eui, local)?;
    let senders = state.senders();
    let mut inventory = String::new();
    let view = match mode {
        "counters" => None,
        "registry" => {
            // At most one canonical line per unicast address.
            let max = 3 + 39 * 0xfff7;
            io::stdin().take(max + 1).read_to_string(&mut inventory)?;
            if inventory.len() as u64 > max {
                return Err(invalid().into());
            }
            Some(lan::Mode::Registry(&inventory, &senders))
        }
        "backup" => {
            check_pending(root)?;
            Some(lan::Mode::Archive(&senders))
        }
        _ => return Err("unknown inspection mode".into()),
    };
    if let Some(view) = view {
        let peers = lan::load(root, eui, local, view)?;
        for ap in peers {
            if state
                .rows
                .iter()
                .any(|r| matches!(r, Row::Address { ieee, nwk } if (*ieee == ap.eui64) != (*nwk == ap.nwk)))
            {
                return Err("AP conflicts with the PAN address map".into());
            }
        }
    }
    let hash: String = state.hash.iter().map(|b| format!("{b:02x}")).collect();
    println!("FABN2 {} {} {hash}", state.nwk, state.aps);
    Ok(())
}

/// The provisioner owns the directory, configuration and inventory locks.
/// No network keys or addresses are included in the reply.
pub(crate) fn check_issue(
    root: &Path,
    eui: Eui64,
    local: Ipv4Addr,
    ap: Eui64,
    nwk: Nwk,
) -> Result<(), Error> {
    check_pending(root)?;
    let state = read_transferred(root, eui, local)?;
    crate::Pan::validate(&state.rows)?;
    let senders = state.senders();
    lan::load(root, eui, local, lan::Mode::Archive(&senders))?;
    if !(1..0xfff8).contains(&nwk.0)
        || ap == eui
        || [[0; 8], [255; 8]].contains(&ap.0)
        || senders.contains(&ap)
    {
        return Err("unsafe AP identity".into());
    }
    let mut update = None;
    let mut power = None;
    for row in &state.rows {
        let reject = match row {
            Row::UpdateId(value) => {
                update = Some(*value);
                continue;
            }
            Row::TxPower(value) => {
                power = Some(*value);
                continue;
            }
            Row::NetworkKey { seq, .. } => *seq != 0,
            Row::TclkSeed(_) => true,
            Row::TcLinkKey(key) => *key != WELL_KNOWN_LINK_KEY,
            Row::LinkKey { ieee, .. } => *ieee == ap,
            Row::Address { ieee, nwk: addr }
            | Row::Child {
                ieee, nwk: addr, ..
            } => *ieee == ap || *addr == nwk,
            Row::Route {
                destination,
                next_hop,
                ..
            } => *destination == nwk || *next_hop == nwk,
            Row::SourceRoute {
                destination,
                relays,
            } => *destination == nwk || relays.contains(&nwk),
            _ => false,
        };
        if reject {
            return Err("AP identity conflict or unsupported commissioning policy".into());
        }
    }
    println!(
        "issue-v1 {} {}",
        update.ok_or_else(invalid)?,
        power.ok_or_else(invalid)?
    );
    Ok(())
}
