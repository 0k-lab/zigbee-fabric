//! AP v1 import shared by Linux and Xtensa. The caller pins the radio,
//! network and Trust Center and must persist replay floors alongside the rows.
use alloc::{collections::BTreeMap, vec, vec::Vec};
use fabric_wire as wire;
use ziggurat_driver::zigbee_stack::{NwkDeviceType, Persisted as Row, WELL_KNOWN_LINK_KEY};
use ziggurat_ieee_802154::types::{Eui64, Nwk};

pub struct Restored {
    pub rows: Vec<Row>,
    pub replay: BTreeMap<Eui64, u32>,
}

pub(crate) fn restore(
    snapshot: &wire::RouterSnapshot,
    tc: Eui64,
) -> Result<Restored, &'static str> {
    let cfg = &snapshot.config;
    let state = &cfg.state;
    let valid = |id: Eui64| id.0 != [0; 8] && id.0 != [255; 8];
    let remote = |id| valid(id) && id != state.ieee_address;
    let unicast = |nwk: Nwk| nwk.0 < 0xfff8 && nwk != state.nwk_address;
    let nwk = state.network_key_tx_counter;
    let aps = state.aps_frame_counter;
    if snapshot.version != wire::ROUTER_SNAPSHOT_VERSION
        || !snapshot.supported()
        || cfg.role != wire::NodeRole::Router
        || cfg.depth != 1
        || cfg.source_routing
        || !valid(state.ieee_address)
        || !remote(tc)
        || !(1..0xfff8).contains(&state.nwk_address.0)
        || !valid(state.extended_pan_id)
        || !(11..=26).contains(&state.channel)
        || state.tx_power != -10
        || state.pan_id.0 == 0xffff
        || state.network_key.0 == [0; 16]
        || state.network_key == WELL_KNOWN_LINK_KEY
        || state.tc_link_key.0 == [0; 16]
        || state.has_tclk_seed
        || state.tclk_seed.0 != [0; 16]
        || nwk.checked_add(4096).is_none()
        || aps.checked_add(4096).is_none()
    {
        return Err("invalid router identity, key material or counter reservation");
    }

    // The saved high-water marks become the starting counters. The public
    // driver requests its next reservations through durable Nvram::commit.
    let mut rows = vec![
        Row::DeviceType(NwkDeviceType::Router),
        Row::Depth(cfg.depth),
        Row::PanId(state.pan_id),
        Row::ExtendedPanId(state.extended_pan_id),
        Row::NwkAddress(state.nwk_address),
        Row::IeeeAddress(state.ieee_address),
        Row::NetworkKey {
            key: state.network_key.clone(),
            seq: state.network_key_seq,
        },
        Row::TcLinkKey(state.tc_link_key.clone()),
        Row::TrustCenterAddress(tc),
        Row::Channel(state.channel),
        Row::UpdateId(state.nwk_update_id),
        Row::TxPower(state.tx_power),
        Row::Concentrator(false),
        Row::NwkFrameCounter(nwk),
        Row::ApsFrameCounter(aps),
    ];
    for k in &snapshot.keys {
        if !remote(k.partner_ieee)
            || k.seq != 0
            || k.key.0 == [0; 16]
            || k.tx_counter > aps
            || k.rx_counter == u32::MAX
        {
            return Err("invalid AP link key or counter");
        }
        rows.push(Row::LinkKey {
            ieee: k.partner_ieee,
            key: k.key.clone(),
            rx_counter: k.rx_counter,
        });
    }

    // A child can also appear in the address cache, with the same pair.
    // Reject collisions before upstream restore_mapping silently ignores one.
    let mut owners = BTreeMap::from([(Nwk(0), tc)]);
    let mut addresses = BTreeMap::from([(tc, Nwk(0))]);
    let mut check = |ieee, nwk| {
        remote(ieee)
            && unicast(nwk)
            && *owners.entry(nwk).or_insert(ieee) == ieee
            && *addresses.entry(ieee).or_insert(nwk) == nwk
    };
    for child in &snapshot.children {
        if child.ieee == tc || !check(child.ieee, child.nwk) {
            return Err("invalid AP child");
        }
        rows.push(Row::Child {
            ieee: child.ieee,
            nwk: child.nwk,
            device_type: match child.flags.device_type {
                wire::ChildDeviceType::Router => NwkDeviceType::Router,
                wire::ChildDeviceType::EndDevice | wire::ChildDeviceType::Unknown => {
                    NwkDeviceType::EndDevice
                }
            },
            rx_on_when_idle: child.flags.rx_on_when_idle,
            timeout: None,
        });
    }
    for a in &snapshot.addresses {
        if !check(a.ieee, a.nwk) {
            return Err("conflicting AP address");
        }
        rows.push(Row::Address {
            ieee: a.ieee,
            nwk: a.nwk,
        });
    }
    for route in &snapshot.routes {
        if !unicast(route.destination) || !unicast(route.next_hop) {
            return Err("invalid AP route");
        }
        rows.push(Row::Route {
            destination: route.destination,
            next_hop: route.next_hop,
            path_cost: route.path_cost,
        });
    }

    let mut replay = BTreeMap::new();
    for entry in &snapshot.replay {
        if !remote(entry.sender)
            || entry.frame_counter == u32::MAX
            || replay.insert(entry.sender, entry.frame_counter).is_some()
        {
            return Err("invalid AP replay entry");
        }
    }
    for (index, row) in rows.iter().enumerate() {
        if rows[..index].iter().any(|old| old.key() == row.key()) {
            return Err("duplicate AP record");
        }
    }
    Ok(Restored { rows, replay })
}

#[cfg(test)]
pub(crate) fn fixture() -> wire::RouterSnapshot {
    use ziggurat_ieee_802154::types::{Key, PanId};
    wire::RouterSnapshot {
        version: wire::ROUTER_SNAPSHOT_VERSION,
        config: wire::ConfigurePayload {
            role: wire::NodeRole::Router,
            source_routing: false,
            depth: 1,
            state: wire::NetworkState {
                channel: 25,
                nwk_update_id: 0,
                pan_id: PanId(0x1234),
                extended_pan_id: Eui64([0xaa; 8]),
                nwk_address: Nwk(2),
                ieee_address: Eui64([2; 8]),
                network_key: Key([0x55; 16]),
                network_key_seq: 0,
                network_key_tx_counter: 0,
                tc_link_key: WELL_KNOWN_LINK_KEY,
                has_tclk_seed: false,
                tclk_seed: Key([0; 16]),
                tclk_flavor: wire::TclkFlavorId::ZStack,
                tx_power: -10,
                aps_frame_counter: 0,
            },
        },
        keys: vec![],
        children: vec![],
        addresses: vec![],
        routes: vec![],
        replay: vec![],
        aps_seq: None,
    }
}
