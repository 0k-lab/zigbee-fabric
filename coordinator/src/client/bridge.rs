// Adapted from zigpy/ziggurat's protocol bridge (Apache-2.0).
// Modified for Zigbee Fabric by kricha in 2026.
//! Managed pilot protocol on the public driver. The client attaches to a
//! running network and never loads, exports or persists coordinator secrets.

use super::{Stack, delivery::enqueue_error};
use fabric_wire::*;
use ziggurat_driver::zigbee_stack::{
    ApsAck, HostRoute, NwkDeviceType, PersistedKey, RouteDirective, SendHandle, TxPriority,
};
use ziggurat_driver::ziggurat_zigbee::{
    nwk::{frame::BROADCAST_ALL_ROUTERS_AND_COORDINATOR, next_hop::is_direct_neighbor, routing},
    zdp::{ZDP_PROFILE_ID, ZdpClusterId},
};
use ziggurat_ieee_802154::types::Nwk;

// The generic decoder accepts trailing fields. Require a canonical managed
// request, including the optional route fields and the exact ASDU length.
pub(super) fn parse(opcode: u8, body: &[u8], zcl: bool) -> Result<Request, Error> {
    use RequestCommand as C;
    let command = C::try_from(opcode).map_err(|_| Status::UnknownCommand)?;
    let request = match command {
        C::SendBroadcast if zcl => Request::parse(command, body)?,
        C::GetFirmwareInfo
        | C::GetHwAddress
        | C::GetManagedInfo
        | C::GetManagedAps
        | C::ScanChildren
        | C::ScanAddressCache
        | C::ScanRouteTable
        | C::SendUnicast
        | C::SendGroupcast
        | C::PermitJoins => Request::parse(command, body)?,
        _ => return Err(Status::InvalidRequest.into()),
    };
    let mut encoded = Vec::new();
    let valid = match &request {
        Request::SendUnicast(p) => append(&mut encoded, p),
        Request::SendGroupcast(p) => {
            if !(lighting_group(p) || zcl && valid_group(p)) {
                return Err(Status::InvalidRequest.into());
            }
            append(&mut encoded, p)
        }
        Request::SendBroadcast(p) => {
            if !valid_broadcast(p) {
                return Err(Status::InvalidRequest.into());
            }
            append(&mut encoded, p)
        }
        Request::PermitJoins(p) => append(&mut encoded, p),
        _ => true,
    };
    if !valid || encoded != body {
        return Err(Status::MalformedPayload.into());
    }
    Ok(request)
}

// Herdsman owns cluster payloads, including manufacturer extensions. Check
// the APS envelope and complete ZCL header before a one-to-many send.
fn application_frame(profile: u16, src: u8, data: &[u8]) -> bool {
    profile != ZDP_PROFILE_ID
        && (1..=240).contains(&src)
        && data
            .first()
            .is_some_and(|fc| fc & 3 <= 1 && data.len() >= if fc & 4 == 0 { 3 } else { 5 })
}

fn valid_group(p: &SendGroupcastPayload) -> bool {
    p._aps_seq == 0
        && p.radius == 30
        && p.priority == 0
        && (1..=0xfff7).contains(&p.group_id)
        && application_frame(p.profile_id, p.src_ep, &p.asdu)
}

fn valid_broadcast(p: &SendBroadcastPayload) -> bool {
    if p._aps_seq != 0 || p.radius != 30 || p.priority != 0 {
        return false;
    }
    if p.profile_id == ZDP_PROFILE_ID {
        // Device.requestNetworkAddress uses a single-device NWK_addr_req.
        return p.destination == Nwk(0xfffd)
            && p.src_ep == 0
            && p.dst_ep == 0
            && p.cluster_id == 0
            && p.asdu.len() == 11
            && p.asdu[9..] == [0, 0]
            && p.asdu[1..9] != [0; 8]
            && p.asdu[1..9] != [255; 8];
    }
    matches!(p.destination.0, 0xfffb..=0xfffd | 0xffff)
        && matches!(p.dst_ep, 1..=240 | 255)
        && application_frame(p.profile_id, p.src_ep, &p.asdu)
}

type Reply = (Response, Vec<Event>, Option<SendHandle>);

fn scan(rows: impl Iterator<Item = Event>) -> Result<Reply, Error> {
    let events: Vec<_> = rows.collect();
    let count = events
        .len()
        .try_into()
        .map_err(|_| Status::ResponseTooLarge)?;
    Ok((
        Response::ScanCount(ScanCountPayload { count }),
        events,
        None,
    ))
}

pub(crate) async fn dispatch(
    stack: &Stack,
    request: Request,
    hint: Option<Nwk>,
) -> Result<Reply, Error> {
    use Request as R;
    let state = &stack.state;
    let mut send = None;
    let response = match request {
        R::GetFirmwareInfo => Response::FirmwareInfo(FirmwareInfoPayload {
            protocol_version: PROTOCOL_VERSION,
            version: concat!(
                "ziggurat/",
                env!("CARGO_PKG_VERSION"),
                "; POSIX-fabric; 86662bd97e0c"
            )
            .as_bytes()
            .to_vec(),
        }),
        R::GetHwAddress => Response::HwAddress(HwAddressPayload {
            ieee: state.ieee_address,
        }),
        R::GetManagedInfo => {
            let core = state.core.lock();
            let nib = &core.nib;
            if nib.device_type != NwkDeviceType::Coordinator || nib.network_address != Nwk(0) {
                return Err(Status::InvalidRequest.into());
            }
            Response::ManagedInfo(ManagedInfoPayload {
                version: 1,
                channel: nib.channel,
                pan_id: nib.pan_id,
                extended_pan_id: nib.extended_pan_id,
                nwk_update_id: nib.update_id,
                ieee_address: state.ieee_address,
            })
        }
        R::GetManagedAps => {
            Response::ManagedAps(stack.radio.managed_ap_ids().ok_or(Status::InvalidRequest)?)
        }
        R::ScanChildren => {
            let core = state.core.lock();
            return scan(
                core.nib
                    .neighbors
                    .entries()
                    .filter(|entry| {
                        entry.is_child() && entry.device_type == NwkDeviceType::EndDevice
                    })
                    .map(|entry| {
                        Event::Child(ChildEntry {
                            ieee: entry.extended_address,
                            nwk: entry.network_address,
                            flags: ChildFlags {
                                rx_on_when_idle: entry.rx_on_when_idle,
                                device_type: ChildDeviceType::EndDevice,
                            },
                        })
                    }),
            );
        }
        R::ScanAddressCache => {
            let core = state.core.lock();
            return scan(
                core.nib
                    .address_map
                    .entries(core.nib.network_address)
                    .map(|(ieee, nwk)| Event::Address(AddressEntry { ieee, nwk })),
            );
        }
        R::ScanRouteTable => {
            let core = state.core.lock();
            return scan(
                core.nib
                    .routing
                    .entries()
                    .filter(|entry| entry.status == routing::Status::Active)
                    .map(|entry| {
                        Event::Route(RouteEntry {
                            destination: entry.destination,
                            next_hop: entry.next_hop_address,
                            path_cost: entry.path_cost,
                        })
                    }),
            );
        }
        R::SendUnicast(p) => {
            let (handle, aps_seq) = unicast(stack, p, hint).await?;
            send = Some(handle);
            Response::SendUnicastResult(SendUnicastResultPayload { aps_seq })
        }
        R::SendBroadcast(p) => {
            send = Some(
                stack
                    .send_aps_broadcast(
                        p.destination,
                        p.profile_id,
                        p.cluster_id,
                        p.src_ep,
                        p.dst_ep,
                        p.radius,
                        p.asdu,
                        TxPriority::from_host(p.priority),
                    )
                    .map_err(enqueue_error)?,
            );
            Response::Empty
        }
        R::SendGroupcast(p) => {
            send = Some(
                stack
                    .send_aps_groupcast(
                        p.group_id,
                        p.profile_id,
                        p.cluster_id,
                        p.src_ep,
                        p.radius,
                        p.asdu,
                        TxPriority::from_host(p.priority),
                    )
                    .map_err(enqueue_error)?,
            );
            Response::Empty
        }
        R::PermitJoins(p) if !p.accept_direct_joins && p.duration <= 254 => {
            // At cold start the TC cannot reliably tunnel a key before
            // link status establishes a return path. One offline AP must
            // not block pairing elsewhere. Closing is always allowed.
            if p.duration != 0 {
                let aps = stack.radio.managed_ap_ids().ok_or(Status::InvalidRequest)?;
                let core = state.core.lock();
                if !aps.iter().any(|&(nwk, ieee)| {
                    core.nib.neighbors.link(nwk).is_some_and(|link| {
                        link.eui64 == ieee && link.outgoing_cost > 0 && link.incoming_cost > 0
                    })
                }) {
                    return Err(Status::NoRoute.into());
                }
            }
            // open_network also opens direct association. Broadcast the same
            // ZDP request to routers and only change the Trust Center window.
            let sent = stack.send_aps_broadcast(
                BROADCAST_ALL_ROUTERS_AND_COORDINATOR,
                ZDP_PROFILE_ID,
                ZdpClusterId::MgmtPermitJoiningReq as u16,
                0,
                0,
                0,
                vec![stack.next_aps_counter(), p.duration as u8, 1],
                TxPriority::UserNormal,
            );
            // Close locally even if the broadcast budget is exhausted.
            stack.permit_joins(if sent.is_ok() { p.duration.into() } else { 0 }, false);
            sent.map_err(enqueue_error)?;
            Response::Empty
        }
        _ => return Err(Status::InvalidRequest.into()),
    };
    Ok((response, Vec::new(), send))
}

// Check the cached first hop before enqueueing anything that can actuate a
// device. Leave discovery and final route selection to the public driver.
fn cached_hop(stack: &Stack, dst: Nwk) -> Option<Nwk> {
    let core = stack.state.core.lock();
    let nib = &core.nib;
    if is_direct_neighbor(&nib.neighbors, dst, stack.tunables.direct_max_link_cost()) {
        return Some(dst);
    }
    match nib
        .routing
        .route_to(dst, stack.tunables.max_source_route(), |hop| {
            nib.neighbors.link(hop).is_some_and(|link| {
                (1..=stack.tunables.source_route_max_first_hop_cost()).contains(&link.outgoing_cost)
            })
        })? {
        routing::Route::NextHop(hop) => Some(hop),
        routing::Route::SourceRouted(relays) => relays.last().copied(),
    }
}

async fn automatic_route(stack: &Stack, dst: Nwk, mut hint: Option<Nwk>) -> RouteDirective {
    if let Some(hop) = cached_hop(stack, dst).or(hint)
        && let Some(eui) = stack.radio.unresponsive_ap(hop).await
    {
        let mut core = stack.state.core.lock();
        let nib = &mut core.nib;
        nib.routing.invalidate_via(hop);
        // A source route can override a healthy table route. Discard it
        // only if it still uses the failed first hop after the await.
        let stale_record = nib
            .routing
            .route_record(dst)
            .is_some_and(|path| path.last().copied().unwrap_or(dst) == hop);
        if stale_record {
            nib.routing.remove_route_record(dst);
        }
        // The stack's own replies to this AP (including APS ACKs) prefer
        // its direct link even when discovery already found an RF route.
        if nib
            .neighbors
            .entry(eui)
            .is_some_and(|n| n.network_address == hop && !n.is_child())
        {
            nib.neighbors.remove(eui);
        }
        drop(core);
        if stale_record {
            stack.mark_dirty(PersistedKey::SourceRoute(dst));
        }
        if hint == Some(hop) {
            hint = None;
        }
    }
    hint.map_or(RouteDirective::StackDecides, |n| {
        RouteDirective::Hint(HostRoute::NextHop(n))
    })
}

async fn unicast(
    stack: &Stack,
    p: SendUnicastPayload,
    hint: Option<Nwk>,
) -> Result<(SendHandle, u8), Error> {
    if !(1..0xfff8).contains(&p.destination.0)
        || p.flags.aps_encryption && !p.flags.has_eui64
        || p.profile_id == ZDP_PROFILE_ID
            && matches!(
                ZdpClusterId::try_from(p.cluster_id),
                Ok(ZdpClusterId::MgmtPermitJoiningReq | ZdpClusterId::MgmtNwkUpdateReq)
            )
    {
        return Err(Status::InvalidRequest.into());
    }
    use RouteControl::*;
    let route = match p.route {
        StackDecides => automatic_route(stack, p.destination, hint).await,
        control => {
            let host = match control {
                HintNextHop | ForceNextHop => {
                    HostRoute::NextHop(p.next_hop.ok_or(Status::InvalidRequest)?)
                }
                _ => HostRoute::SourceRoute(
                    p.relays
                        .filter(|r| !r.relays.is_empty())
                        .ok_or(Status::InvalidRequest)?
                        .relays,
                ),
            };
            match control {
                HintNextHop | HintSourceRoute => RouteDirective::Hint(host),
                _ => RouteDirective::Force(host),
            }
        }
    };
    stack
        .send_aps_unicast(
            p.destination,
            p.profile_id,
            p.cluster_id,
            p.src_ep,
            p.dst_ep,
            if p.flags.aps_ack {
                ApsAck::Request
            } else {
                ApsAck::None
            },
            p.flags.force_aps_seq.then_some(p.aps_seq),
            p.radius,
            p.asdu,
            p.flags.aps_encryption.then_some(p.destination_eui64),
            p.flags.sleepy_destination,
            TxPriority::from_host(p.priority),
            route,
        )
        .map_err(enqueue_error)
}

#[cfg(test)]
mod tests {
    use super::super::delivery::notification_frame;
    use super::*;
    use ziggurat_driver::zigbee_stack::ZigbeeNotification;
    use ziggurat_ieee_802154::types::{Eui64, Key};

    fn parse(opcode: u8, body: &[u8]) -> Result<Request, Error> {
        super::parse(opcode, body, false)
    }

    #[test]
    fn accepts_only_canonical_managed_requests() {
        for cmd in [0x01, 0x02, 0x22, 0x23, 0x24, 0x7d, 0x7e] {
            assert!(parse(cmd, &[]).is_ok());
            assert!(parse(cmd, &[0]).is_err());
        }
        for cmd in [0x00, 0x03, 0x10, 0x20, 0x21, 0x31, 0x35] {
            assert!(matches!(
                parse(cmd, &[]),
                Err(Error::Status(Status::InvalidRequest))
            ));
        }
        // Herdsman's HA unicast, lighting groupcast and bounded permit.
        let mut unicast = vec![10, 2, 0];
        unicast.extend([0; 8]);
        unicast.extend([4, 1, 6, 0, 1, 1, 0, 30, 0, 0, 3, 0, 17, 42, 1]);
        let group = vec![0, 1, 0, 4, 1, 6, 0, 1, 0, 30, 0, 3, 0, 17, 42, 1];
        let Ok(Request::SendGroupcast(mut p)) = parse(0x32, &group) else {
            panic!()
        };
        assert!(lighting_group(&p));
        p.asdu[2] = 2; // A toggle is unsafe on retries.
        assert!(!lighting_group(&p));
        for (cmd, mut body) in [(0x30, unicast), (0x32, group), (0x34, vec![60, 0, 0])] {
            assert!(parse(cmd, &body).is_ok());
            for len in 0..body.len() {
                assert!(parse(cmd, &body[..len]).is_err());
            }
            body.push(0);
            assert!(parse(cmd, &body).is_err());
        }
        assert!(parse(0x34, &[60, 0, 2]).is_err()); // reserved bit
    }

    #[test]
    fn extended_zcl_requires_negotiation_and_valid_envelopes() {
        let group = [0, 1, 0, 4, 1, 6, 0, 1, 0, 30, 0, 3, 0, 17, 42, 2];
        let broadcast = [
            0, 253, 255, 4, 1, 1, 252, 1, 255, 0, 30, 0, 5, 0, 21, 1, 2, 42, 8,
        ];
        for (cmd, data) in [(0x31, &broadcast[..]), (0x32, &group[..])] {
            assert!(parse(cmd, data).is_err());
            assert!(super::parse(cmd, data, true).is_ok());
            for end in 0..data.len() {
                assert!(super::parse(cmd, &data[..end], true).is_err());
            }
            for (offset, value) in [
                (0, 1),
                (7, 0),
                (7, 241),
                (data.len() - (if cmd == 0x31 { 5 } else { 3 }), 3),
            ] {
                let mut invalid = data.to_vec();
                invalid[offset] = value;
                assert!(super::parse(cmd, &invalid, true).is_err());
            }
            let mut invalid = data.to_vec();
            invalid.push(0);
            assert!(super::parse(cmd, &invalid, true).is_err());
        }
        let mut request = [
            0, 253, 255, 0, 0, 0, 0, 0, 0, 0, 30, 0, 11, 0, 42, 1, 2, 3, 4, 5, 6, 7, 8, 0, 0,
        ];
        assert!(super::parse(0x31, &request, true).is_ok());
        for cluster in [0x34, 0x36, 0x38, 0x39] {
            request[5] = cluster;
            assert!(super::parse(0x31, &request, true).is_err());
        }
        let mut bad = broadcast;
        bad[1] = 254;
        assert!(super::parse(0x31, &bad, true).is_err());
        let mut bad = group;
        bad[13] |= 4;
        assert!(super::parse(0x32, &bad, true).is_err());
        bad[13] = 17;
        bad[1] = 0;
        assert!(super::parse(0x32, &bad, true).is_err());
    }

    #[test]
    fn private_events_never_reach_clients() {
        let ieee = Eui64([0x22; 8]);
        for event in [
            ZigbeeNotification::LinkKeyUpdate {
                ieee,
                key: Key([0x33; 16]),
            },
            ZigbeeNotification::NetworkKeyChanged {
                key: Key([0x44; 16]),
                seq: 1,
            },
        ] {
            assert!(notification_frame(&event).is_none());
        }
        let frame = notification_frame(&ZigbeeNotification::DeviceJoined {
            nwk: Nwk(0x1234),
            ieee,
            parent: Nwk(2),
            device_type: None,
            rx_on_when_idle: false,
        })
        .unwrap();
        let (header, offset) = Header::parse(&frame).unwrap();
        assert_eq!(header.command, NotificationCommand::DeviceJoined as u8);
        assert_eq!(header.request_id, 0);
        let child: DeviceJoinedPayload = fabric_wire::parse(&frame[offset..]).unwrap();
        assert_eq!(child.ieee, ieee);
        assert_eq!(child.parent, Nwk(2));
        assert_eq!(child.flags.device_type, ChildDeviceType::Unknown);
    }
}
