//! Convert a sealed pilot AP snapshot. The caller verifies the hardware,
//! enrollment binding and canonical wire encoding before invoking this.
use super::{Replay, codec, invalid};
use crate::{Error, Row};
use fabric_wire as wire;
use ring::digest::{SHA256, digest};
use std::io;
use std::sync::{Arc, Mutex as StoreMutex};
use ziggurat_driver::runtime::TokioRuntime;
#[cfg(test)]
use ziggurat_driver::zigbee_stack::WELL_KNOWN_LINK_KEY;
use ziggurat_driver::zigbee_stack::{NwkDeviceType, Tunables, ZigbeeStack};
use ziggurat_ieee_802154::types::{Eui64, Nwk};
use ziggurat_phy::RadioPhy;

#[path = "router_rows.rs"]
mod rows;
#[cfg(test)]
pub(crate) use rows::fixture;

// Only the Linux AP owns this handle. The upstream driver rebuilds routes
// after boot and never writes a Route row while it is running.
pub(crate) struct RouteCheckpoint(Arc<StoreMutex<super::Store>>);

impl super::Storage {
    pub(crate) fn ap_routes(&self) -> RouteCheckpoint {
        RouteCheckpoint(self.inner.clone())
    }
}

impl RouteCheckpoint {
    pub(crate) fn save<P: RadioPhy>(
        &self,
        stack: &ZigbeeStack<P, TokioRuntime>,
    ) -> io::Result<bool> {
        let policy = Tunables::default();
        let max_age = (u32::from(policy.router_age_limit()) + 1) * policy.link_status_period();
        let now = stack.core_now();
        let links = {
            let core = stack.state.core.lock();
            let nib = &core.nib;
            nib.neighbors
                .entries()
                .filter(|n| {
                    // An attachment alone seeds a symmetric estimate, not a report.
                    n.device_type == NwkDeviceType::Router
                        && n.rx_on_when_idle
                        && n.is_in_link_status()
                        && (1..=7).contains(&n.outgoing_cost)
                        && n.attached_at != Some(n.last_link_status_timestamp)
                        && now.saturating_duration_since(n.last_link_status_timestamp) < max_age
                        && (1..0xfff8).contains(&n.network_address.0)
                        && n.network_address != nib.network_address
                        && nib.address_map.nwk_for(n.extended_address) == Some(n.network_address)
                })
                .map(|n| (n.extended_address, n.network_address, n.outgoing_cost))
                .collect::<Vec<_>>()
        };
        // Never take the storage lock or sync files under the stack lock.
        self.0.lock().unwrap().save_rf_routes(links)
    }
}

impl super::Store {
    fn save_rf_routes(&mut self, links: Vec<(Eui64, Nwk, u8)>) -> io::Result<bool> {
        let key = self
            .entries
            .iter()
            .find_map(|row| match row {
                Row::NetworkKey { key, .. } => Some(key),
                _ => None,
            })
            .ok_or_else(invalid)?;
        let hash: [u8; 32] = digest(&SHA256, &key.0).as_ref().try_into().unwrap();
        let hints = links
            .into_iter()
            .filter(|(ieee, nwk, _)| {
                self.replay.contains_key(&(hash, ieee.0))
                    && !self.entries.iter().any(|row| match row {
                        Row::Child {
                            ieee: child,
                            nwk: address,
                            ..
                        } => ieee == child || nwk == address,
                        Row::Address {
                            ieee: owner,
                            nwk: address,
                        } => (ieee == owner) != (nwk == address),
                        Row::TrustCenterAddress(tc) => ieee == tc,
                        Row::Route {
                            destination,
                            next_hop,
                            ..
                        } => destination == nwk && next_hop != nwk,
                        _ => false,
                    })
            })
            .map(|(_, nwk, cost)| (nwk, cost))
            .collect::<Vec<_>>();
        let direct = |row: &Row| match row {
            Row::Route {
                destination,
                next_hop,
                path_cost,
            } if *destination != Nwk(0) && destination == next_hop => {
                Some((*destination, *path_cost))
            }
            _ => None,
        };
        if self
            .entries
            .iter()
            .filter_map(direct)
            .eq(hints.iter().copied())
        {
            return Ok(false);
        }
        let previous = self.entries.clone();
        self.entries.retain(|row| direct(row).is_none());
        self.entries
            .extend(hints.into_iter().map(|(nwk, path_cost)| Row::Route {
                destination: nwk,
                next_hop: nwk,
                path_cost,
            }));
        if let Err(error) = self.save() {
            self.entries = previous;
            return Err(error);
        }
        Ok(true)
    }
}

// A Linux AP has one pinned Ethernet peer at address zero. Before the
// first link status, the stack drops relayed router traffic without a
// route. Seed only the in-memory table and keep any saved path instead.
pub(super) fn with_backbone_route(mut rows: Vec<Row>) -> Vec<Row> {
    let direct = Row::Route {
        destination: Nwk(0),
        next_hop: Nwk(0),
        path_cost: 1,
    };
    if rows
        .iter()
        .any(|row| matches!(row, Row::DeviceType(NwkDeviceType::Router)))
        && !rows.iter().any(|row| row.key() == direct.key())
    {
        rows.push(direct);
    }
    rows
}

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

    #[test]
    fn backbone_route_respects_role_and_saved_path() {
        let coordinator = vec![Row::DeviceType(NwkDeviceType::Coordinator)];
        assert_eq!(with_backbone_route(coordinator).len(), 1);
        let saved = vec![
            Row::DeviceType(NwkDeviceType::Router),
            Row::Route {
                destination: Nwk(0),
                next_hop: Nwk(7),
                path_cost: 2,
            },
        ];
        assert!(matches!(
            with_backbone_route(saved).as_slice(),
            [
                _,
                Row::Route {
                    next_hop: Nwk(7),
                    path_cost: 2,
                    ..
                }
            ]
        ));
    }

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

    #[test]
    fn rf_checkpoint_removes_stale_paths_and_rejects_conflicts() {
        let f = crate::tests::Fixture::new();
        let mut s = populated();
        s.routes.clear();
        let router = Eui64([4; 8]);
        let address = Nwk(4);
        s.addresses.push(wire::AddressEntry {
            ieee: router,
            nwk: address,
        });
        for sender in [router, CHILD, Eui64([5; 8])] {
            s.replay.push(wire::NwkReplayEntry {
                sender,
                frame_counter: 1,
            });
        }
        let (rows, replay) = convert(&s, TC).unwrap();
        let mut store = crate::Store::create_with_replay(&f.path(), rows, replay).unwrap();
        let good = (router, address, 1);
        assert!(store.save_rf_routes(vec![good]).unwrap());
        let current = std::fs::File::open(f.path().join("pan.state")).unwrap();
        assert!(!store.save_rf_routes(vec![good]).unwrap());
        super::super::check_path(&f.path().join("pan.state"), &current).unwrap();
        for rejected in [
            vec![],                            // No longer a measured neighbor.
            vec![(CHILD, Nwk(3), 1)],          // Sleepy child.
            vec![(Eui64([5; 8]), address, 1)], // Address reuse.
            vec![(router, Nwk(5), 1)],         // Changed binding.
            vec![(Eui64([6; 8]), Nwk(6), 1)],  // No authenticated ingress.
        ] {
            assert!(store.save_rf_routes(rejected).unwrap());
            assert!(
                !store
                    .entries()
                    .iter()
                    .any(|row| matches!(row, Row::Route { .. }))
            );
            assert!(store.save_rf_routes(vec![good]).unwrap());
        }
        // A failed rename must leave a retryable snapshot in memory.
        std::fs::create_dir(f.path().join("pan.state.next")).unwrap();
        assert!(store.save_rf_routes(vec![]).is_err());
        std::fs::remove_dir(f.path().join("pan.state.next")).unwrap();
        assert!(store.save_rf_routes(vec![]).unwrap());

        // Even a matching cost must not turn an indirect path into a
        // direct RF route or remove it when the link disappears.
        store
            .upsert(Row::Route {
                destination: address,
                next_hop: Nwk(9),
                path_cost: 1,
            })
            .unwrap();
        assert!(!store.save_rf_routes(vec![good]).unwrap());
        assert!(!store.save_rf_routes(vec![]).unwrap());
        assert!(matches!(
            store.entries().last(),
            Some(Row::Route {
                next_hop: Nwk(9),
                ..
            })
        ));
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
