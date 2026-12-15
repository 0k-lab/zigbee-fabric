//! Convert a sealed pilot AP snapshot. The caller verifies the hardware,
//! enrollment binding and canonical wire encoding before invoking this.
use super::{Replay, codec, invalid};
use crate::{Error, Row};
use fabric_wire as wire;
use ring::digest::{SHA256, digest};
use std::io;
#[cfg(test)]
use ziggurat_driver::zigbee_stack::{NwkDeviceType, WELL_KNOWN_LINK_KEY};
use ziggurat_ieee_802154::types::Eui64;
#[cfg(test)]
use ziggurat_ieee_802154::types::Nwk;

#[path = "router_rows.rs"]
mod rows;
#[cfg(test)]
pub(crate) use rows::fixture;

pub(crate) fn convert(
    snapshot: &wire::RouterSnapshot,
    tc: Eui64,
) -> Result<(Vec<Row>, Replay), Error> {
    let restored = rows::restore(snapshot, tc)?;
    let hash: [u8; 32] = digest(&SHA256, &snapshot.config.state.network_key.0)
        .as_ref()
        .try_into()
        .unwrap();
    let replay = restored
        .replay
        .into_iter()
        .map(|(sender, counter)| ((hash, sender.0), counter))
        .collect();
    Ok((restored.rows, replay))
}

impl super::Store {
    // Keep the retired snapshot as the immutable enrollment and minimum
    // counters. Only child, address, link-key and routing tables may evolve.
    pub(crate) fn verify_router(&self, initial: &[Row], replay: &Replay) -> io::Result<()> {
        use Row as P;
        let fixed = |r: &P| {
            !matches!(
                r,
                P::Child { .. }
                    | P::Address { .. }
                    | P::LinkKey { .. }
                    | P::Route { .. }
                    | P::SourceRoute { .. }
                    | P::NwkFrameCounter(_)
                    | P::ApsFrameCounter(_)
            )
        };
        for row in initial {
            let current = self.entries.iter().find(|r| r.key() == row.key());
            match row {
                P::NwkFrameCounter(min) | P::ApsFrameCounter(min) => match current {
                    Some(P::NwkFrameCounter(n) | P::ApsFrameCounter(n))
                        if n >= min && n.checked_add(4096).is_some() =>
                    {
                        ()
                    }
                    _ => return Err(invalid()),
                },
                P::LinkKey {
                    key, rx_counter, ..
                } => {
                    // Peers may leave or rekey. A retained key must keep
                    // at least its imported receive counter.
                    if let Some(P::LinkKey {
                        key: now,
                        rx_counter: n,
                        ..
                    }) = current
                        && key == now
                        && n < rx_counter
                    {
                        return Err(invalid());
                    }
                }
                r if fixed(r) => {
                    let bytes = |r: &P| {
                        codec::encode(std::slice::from_ref(r), &Replay::new()).ok_or_else(invalid)
                    };
                    if bytes(r)? != bytes(current.ok_or_else(invalid)?)? {
                        return Err(invalid());
                    }
                }
                _ => (),
            }
        }
        if self.entries.iter().any(|r| matches!(r, P::TclkSeed(_)))
            || replay
                .iter()
                .any(|(k, v)| self.replay.get(k).is_none_or(|n| n < v))
        {
            return Err(invalid());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::radio::EthernetOnly;
    use std::sync::{Arc, atomic::AtomicU8};
    use ziggurat_driver::{
        runtime::{TokioRuntime, TokioSpawner},
        sync::Mutex,
        zigbee_stack::{Tunables, ZigbeeStack},
        ziggurat_zigbee::zcl::application::Application,
    };
    use ziggurat_ieee_802154::types::Key;

    const TC: Eui64 = Eui64([1; 8]);
    const CHILD: Eui64 = Eui64([3; 8]);

    fn populated() -> wire::RouterSnapshot {
        let mut s = fixture();
        s.config.state.network_key_tx_counter = 8000;
        s.config.state.aps_frame_counter = 5000;
        s.keys.push(wire::KeyEntry {
            key: Key([6; 16]),
            tx_counter: 3976,
            rx_counter: 123,
            seq: 0,
            partner_ieee: TC,
        });
        s.children.push(wire::ChildEntry {
            ieee: CHILD,
            nwk: Nwk(3),
            flags: wire::ChildFlags {
                device_type: wire::ChildDeviceType::EndDevice,
                rx_on_when_idle: false,
            },
        });
        s.addresses.push(wire::AddressEntry {
            ieee: CHILD,
            nwk: Nwk(3),
        });
        s.addresses.push(wire::AddressEntry {
            ieee: TC,
            nwk: Nwk(0),
        });
        s.routes.push(wire::RouteEntry {
            destination: Nwk(0),
            next_hop: Nwk(0),
            path_cost: 1,
        });
        s.replay.push(wire::NwkReplayEntry {
            sender: TC,
            frame_counter: 41,
        });
        s
    }

    #[tokio::test]
    async fn restored_router_keeps_sleepy_child_and_separate_tc() {
        let bytes = wire::encode_router_snapshot(&populated()).unwrap();
        let s = wire::parse(&bytes).unwrap();
        let (rows, replay) = convert(&s, TC).unwrap();
        let fingerprint: [u8; 32] = digest(&SHA256, &[0x55; 16]).as_ref().try_into().unwrap();
        assert_eq!(replay.get(&(fingerprint, TC.0)), Some(&41));
        let stack = ZigbeeStack::<_, TokioRuntime>::restored(
            Arc::new(EthernetOnly::new(s.config.state.ieee_address)),
            rows,
            Application::default(),
            Tunables::default(),
            TokioSpawner::default(),
            Arc::new(AtomicU8::new(0)),
            Arc::new(Mutex::new(-10)),
        )
        .unwrap();
        let core = stack.state.core.lock();
        assert!(core.trust_center.is_none());
        assert_eq!(core.aib.trust_center_address, TC);
        assert_eq!(core.nib.device_type, NwkDeviceType::Router);
        assert_eq!(core.nib.neighbors.sleepy_child_eui64(Nwk(3)), Some(CHILD));
        assert_eq!(core.nib.address_map.nwk_for(TC), Some(Nwk(0)));
        assert!(core.nib.routing.route_status(Nwk(0)).is_some());
        assert_eq!(core.nib.nwk_security.outgoing_frame_counter(), 8000);
        assert_eq!(core.aib.aps_security.outgoing_frame_counter(), 5000);
        assert_eq!(core.aib.aps_security.incoming_frame_counter(TC), Some(123));
    }

    #[test]
    fn accept_fresh_kit_and_reject_ambiguous_history() {
        let (rows, replay) = convert(&fixture(), TC).unwrap();
        assert!(replay.is_empty() && Row::hold_network(&rows));
        assert!(rows.iter().any(|r| matches!(r, Row::NwkFrameCounter(0))));
        assert!(rows.iter().any(|r| matches!(r, Row::ApsFrameCounter(0))));
        assert!(convert(&fixture(), Eui64([2; 8])).is_err());

        let invalid_cases: &[fn(&mut wire::RouterSnapshot)] = &[
            |s| s.config.role = wire::NodeRole::Coordinator,
            |s| s.config.state.network_key_tx_counter = u32::MAX,
            |s| s.config.state.aps_frame_counter = u32::MAX - 1,
            |s| s.config.state.network_key = WELL_KNOWN_LINK_KEY,
            |s| s.config.state.has_tclk_seed = true,
            |s| s.keys[0].tx_counter = 5001,
            |s| s.keys.push(s.keys[0].clone()),
            |s| s.children[0].nwk = Nwk(0),
            |s| s.children[0].ieee = TC,
            |s| s.addresses[0].nwk = Nwk(4),
            |s| s.addresses[0].ieee = Eui64([4; 8]),
            |s| s.addresses[1].ieee = Eui64([4; 8]),
            |s| s.routes[0].next_hop = Nwk(2),
            |s| s.routes[0].destination = Nwk(0xfff8),
            |s| s.replay[0].sender = Eui64([2; 8]),
            |s| s.replay[0].frame_counter = u32::MAX,
            |s| s.replay.push(s.replay[0].clone()),
        ];
        for (i, change) in invalid_cases.iter().enumerate() {
            let mut s = populated();
            change(&mut s);
            assert!(convert(&s, TC).is_err(), "accepted invalid snapshot {i}");
        }
    }
}
