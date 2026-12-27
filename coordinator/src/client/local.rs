// Adapted from zigpy/ziggurat 86662bd, zigbee_stack/zdp.rs (Apache-2.0).
// Modified for Zigbee Fabric by kricha in 2026.
//! The public driver does not deliver NWK sends to itself. Answer only
//! local endpoint discovery and paged table reads from the live stack.
use super::Stack;
use fabric_wire::*;
use ziggurat_driver::zigbee_stack::NwkDeviceType;
use ziggurat_driver::ziggurat_zigbee::{
    nwk::{neighbors, routing},
    zdp::{
        ActiveEpReq, MgmtLqiRsp, MgmtRtgRsp, NeighborDescriptor, RoutingDescriptor, SimpleDescReq,
        ZdpAffinity, ZdpDeviceType, ZdpPermitJoining, ZdpRouteStatus, ZdpRxOnWhenIdle, ZdpStatus,
        mgmt_table_page,
    },
};
use ziggurat_ieee_802154::types::Nwk;

pub(super) fn reply(stack: &Stack, p: &SendUnicastPayload) -> Result<Notification, Error> {
    if p.profile_id != 0
        || p.src_ep != 0
        || p.dst_ep != 0
        || p.route != RouteControl::StackDecides
        || p.flags.has_eui64
        || p.flags.aps_ack
        || p.flags.aps_encryption
        || p.flags.force_aps_seq
        || p.flags.sleepy_destination
    {
        return Err(Status::InvalidRequest.into());
    }
    let Some((&tsn, body)) = p.asdu.split_first() else {
        return Err(Status::MalformedPayload.into());
    };
    let mut data = vec![tsn];
    let core = stack.state.core.lock();
    let nib = &core.nib;
    // Herdsman discovers the coordinator when its interview database is
    // empty. Never proxy discovery for another node through local ZDP.
    let fits = match (p.cluster_id, body) {
        (0x05, [0, 0]) => {
            let req = ActiveEpReq {
                nwk_addr_of_interest: Nwk(0),
            };
            let response = core
                .descriptors
                .active_ep_rsp(nib.network_address, nib.device_type, &req, false)
                .ok_or(Status::InvalidRequest)?;
            append(&mut data, &response)
        }
        (0x04, [0, 0, endpoint]) => {
            let req = SimpleDescReq {
                nwk_addr_of_interest: Nwk(0),
                endpoint: *endpoint,
            };
            let response = core
                .descriptors
                .simple_desc_rsp(
                    nib.network_address,
                    nib.device_type,
                    &req,
                    &nib.neighbors,
                    false,
                )
                .ok_or(Status::InvalidRequest)?;
            append(&mut data, &response)
        }
        (0x31, &[start_index]) => {
            let mut entries: Vec<&neighbors::TableEntry> = core.nib.neighbors.entries().collect();
            entries.sort_by_key(|entry| entry.network_address.as_u16());

            let (total, page) = mgmt_table_page(&entries, start_index);

            let descriptors: Vec<NeighborDescriptor> = page
                .iter()
                .take(2)
                .map(|entry| NeighborDescriptor {
                    extended_pan_id: core.nib.extended_pan_id,
                    extended_address: entry.extended_address,
                    network_address: entry.network_address,
                    device_type: match entry.device_type {
                        NwkDeviceType::Coordinator => ZdpDeviceType::Coordinator,
                        NwkDeviceType::Router => ZdpDeviceType::Router,
                        NwkDeviceType::EndDevice => ZdpDeviceType::EndDevice,
                    },
                    rx_on_when_idle: if entry.rx_on_when_idle {
                        ZdpRxOnWhenIdle::On
                    } else {
                        ZdpRxOnWhenIdle::Off
                    },
                    // Spec 2.4.4.3.2.1: relationships past Sibling are reported as
                    // NoneOfTheAbove
                    affinity: match entry.relationship {
                        neighbors::Relationship::Parent => ZdpAffinity::Parent,
                        neighbors::Relationship::Child => ZdpAffinity::Child,
                        neighbors::Relationship::Sibling => ZdpAffinity::Sibling,
                        _ => ZdpAffinity::NoneOfTheAbove,
                    },
                    permit_joining: ZdpPermitJoining::Unknown,
                    // The coordinator is at depth zero and has no parent.
                    depth: u8::from(entry.network_address != Nwk(0)),
                    lqa: entry.lqas.median().unwrap_or(0),
                })
                .collect();

            let response = MgmtLqiRsp {
                status: ZdpStatus::Success,
                neighbor_table_entries: total,
                start_index,
                neighbor_table_list: descriptors,
            };

            append(&mut data, &response)
        }
        (0x32, &[start_index]) => {
            let mut entries: Vec<&routing::TableEntry> = core.nib.routing.entries().collect();
            entries.sort_by_key(|entry| entry.destination.as_u16());

            let (total, page) = mgmt_table_page(&entries, start_index);

            let descriptors: Vec<RoutingDescriptor> = page
                .iter()
                .take(10) // Five bytes per route, plus the ZDP header.
                .map(|entry| RoutingDescriptor {
                    destination_address: entry.destination,
                    status: match entry.status {
                        routing::Status::Active => ZdpRouteStatus::Active,
                        routing::Status::DiscoveryUnderway => ZdpRouteStatus::DiscoveryUnderway,
                        routing::Status::DiscoveryFailed => ZdpRouteStatus::DiscoveryFailed,
                        routing::Status::Inactive => ZdpRouteStatus::Inactive,
                    },
                    memory_constrained: false,
                    many_to_one: entry.many_to_one,
                    route_record_required: entry.route_record_required(),
                    next_hop_address: entry.next_hop_address,
                })
                .collect();

            let response = MgmtRtgRsp {
                status: ZdpStatus::Success,
                routing_table_entries: total,
                start_index,
                routing_table_list: descriptors,
            };

            append(&mut data, &response)
        }
        (0x04 | 0x05 | 0x31 | 0x32, _) => return Err(Status::MalformedPayload.into()),
        _ => return Err(Status::InvalidRequest.into()),
    };
    if !fits {
        return Err(Status::ResponseTooLarge.into());
    }
    Ok(Notification::ReceivedAps(ReceivedApsPayload {
        source: Nwk(0),
        destination: Nwk(0),
        has_group: false,
        group: 0,
        aps_encrypted: false,
        profile_id: 0,
        cluster_id: p.cluster_id | 0x8000,
        src_ep: 0,
        dst_ep: 0,
        lqi: 0,
        rssi: 0,
        data,
    }))
}
