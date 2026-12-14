//! A short-lived fallback for client commands before the first link status.
//! Never publish a speculative path into the stack's route table.
use super::Stack;
use std::time::Instant;
use ziggurat_driver::zigbee_stack::{Tunables, ZigbeeNotification};
use ziggurat_driver::ziggurat_ieee_802154::types::{Eui64, Nwk};

struct Join {
    child: (Nwk, Eui64),
    ap: (Nwk, Eui64),
    expires: Instant,
}

#[derive(Default)]
pub(crate) struct JoinRoutes(Vec<Join>);

impl JoinRoutes {
    pub fn observe(&mut self, stack: &Stack, event: &ZigbeeNotification) {
        match *event {
            ZigbeeNotification::DeviceLeft { nwk, ieee, .. } => {
                self.0
                    .retain(|j| j.child.0 != nwk && Some(j.child.1) != ieee);
            }
            ZigbeeNotification::DeviceJoined {
                nwk, ieee, parent, ..
            } => {
                let now = Instant::now();
                self.0
                    .retain(|j| j.expires > now && j.child.0 != nwk && j.child.1 != ieee);
                let Some(aps) = stack.radio.managed_ap_ids() else {
                    return;
                };
                if !(1..0xfff8).contains(&nwk.0) || aps.iter().any(|a| a.0 == nwk || a.1 == ieee) {
                    return;
                }
                if let Some(ap) = aps.into_iter().find(|a| a.0 == parent) {
                    self.0.push(Join {
                        child: (nwk, ieee),
                        ap,
                        expires: now + Tunables::default().link_status_period(),
                    });
                }
            }
            _ => {}
        }
    }

    pub fn hint(&self, stack: &Stack, nwk: Nwk) -> Option<Nwk> {
        let j = self
            .0
            .iter()
            .find(|j| j.child.0 == nwk && Instant::now() < j.expires)?;
        let mapped = stack.state.core.lock().nib.address_map.eui64_for(nwk);
        (mapped == Some(j.child.1) && stack.radio.managed_ap_ids()?.contains(&j.ap))
            .then_some(j.ap.0)
    }
}
