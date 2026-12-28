//! Return-path repair shared by the Linux and ESP access points.
use alloc::vec;
use ziggurat_driver::runtime::Runtime;
use ziggurat_driver::zigbee_stack::{
    ApsAck, NwkDeviceType, RouteDirective, TxPriority, ZigbeeStack,
};
use ziggurat_driver::ziggurat_zigbee::{
    Instant,
    zdp::{ZDP_PROFILE_ID, ZdpClusterId},
};
use ziggurat_ieee_802154::types::Nwk;
use ziggurat_phy::RadioPhy;

#[derive(Default)]
pub(crate) struct Uplink {
    next_discovery: Option<Instant>,
}

impl Uplink {
    // Called from the existing AP health tick after the transport exhausted
    // its ACK attempts. No driver locks are held across radio or storage I/O.
    pub(crate) fn failed<P: RadioPhy, R: Runtime>(&mut self, stack: &ZigbeeStack<P, R>) {
        let now = stack.core_now();
        let mut core = stack.state.core.lock();
        let tc = core.aib.trust_center_address;
        let nib = &mut core.nib;
        let zero = Nwk(0);
        if nib.device_type != NwkDeviceType::Router || nib.network_address == zero {
            return;
        }
        // Direct neighbors outrank the route table. Keep enrollment, address
        // mappings, children and routes already using another first hop.
        if nib
            .neighbors
            .entry(tc)
            .is_some_and(|n| n.network_address == zero && !n.is_child())
        {
            nib.neighbors.remove(tc);
        }
        nib.routing.invalidate_via(zero);
        if nib.routing.next_hop(zero).is_some()
            || nib
                .routing
                .own_discovery_underway(nib.network_address, zero, now)
            || !nib.neighbors.any_live_router_link()
            || self.next_discovery.is_some_and(|at| now < at)
        {
            return;
        }
        drop(core);

        // A router cannot discover on behalf of relayed router traffic.
        // A best-effort TC descriptor read starts normal NWK discovery.
        // Even a full queue consumes this window. Never replay the lost frame.
        self.next_discovery = Some(now + stack.tunables.route_discovery_time());
        let _ = stack.send_aps_unicast(
            zero,
            ZDP_PROFILE_ID,
            ZdpClusterId::NodeDescReq as u16,
            0,
            0,
            ApsAck::None,
            None,
            0,
            vec![stack.next_aps_counter(), 0, 0],
            None,
            false,
            TxPriority::Background,
            RouteDirective::StackDecides,
        );
    }
}
