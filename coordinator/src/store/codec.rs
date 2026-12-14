//! The public driver exposes typed NVRAM rows without a storage encoding.
//! Fixed-width little endian fields, one-byte tags, SHA-256 over the complete body.
use super::Replay;
use ring::digest::{SHA256, digest};
use std::time::Duration;
use ziggurat_driver::zigbee_stack::{NwkDeviceType, Persisted as P, TclkFlavor, TclkSeed};
use ziggurat_driver::ziggurat_ieee_802154::types::{Eui64, Key, Nwk, PanId};

const MAGIC: &[u8] = b"FABN\x02";

pub(super) fn encode(rows: &[P], replay: &Replay) -> Option<Vec<u8>> {
    let mut out = MAGIC.to_vec();
    out.extend(u32::try_from(replay.len()).ok()?.to_le_bytes());
    for ((key_hash, sender), counter) in replay {
        out.extend(key_hash);
        out.extend(sender);
        out.extend(counter.to_le_bytes());
    }
    for row in rows {
        match row {
            P::DeviceType(t) => out.extend([1, *t as u8]),
            P::Depth(n) => out.extend([2, *n]),
            P::PanId(id) => {
                out.push(3);
                out.extend(id.0.to_le_bytes());
            }
            P::ExtendedPanId(id) => {
                out.push(4);
                out.extend(id.0);
            }
            P::NwkAddress(nwk) => {
                out.push(5);
                out.extend(nwk.0.to_le_bytes());
            }
            P::IeeeAddress(id) => {
                out.push(6);
                out.extend(id.0);
            }
            P::NetworkKey { key, seq } => {
                out.extend([7, *seq]);
                out.extend(key.0);
            }
            P::TcLinkKey(key) => {
                out.push(8);
                out.extend(key.0);
            }
            P::TclkSeed(v) => {
                let flavor = match v.flavor {
                    TclkFlavor::ZStack => 0,
                    TclkFlavor::Ezsp => 1,
                };
                out.extend([9, flavor]);
                out.extend(v.seed.0);
            }
            P::TrustCenterAddress(id) => {
                out.push(10);
                out.extend(id.0);
            }
            P::Channel(n) => out.extend([11, *n]),
            P::UpdateId(n) => out.extend([12, *n]),
            P::TxPower(n) => out.extend([13, *n as u8]),
            P::Concentrator(on) => out.extend([14, u8::from(*on)]),
            P::NetworkManager(nwk) => {
                out.push(15);
                out.extend(nwk.0.to_le_bytes());
            }
            P::ChannelMask(n) => {
                out.push(16);
                out.extend(n.to_le_bytes());
            }
            P::NwkFrameCounter(n) => {
                out.push(17);
                out.extend(n.to_le_bytes());
            }
            P::ApsFrameCounter(n) => {
                out.push(18);
                out.extend(n.to_le_bytes());
            }
            P::LinkKey {
                ieee,
                key,
                rx_counter,
            } => {
                out.push(19);
                out.extend(ieee.0);
                out.extend(key.0);
                out.extend(rx_counter.to_le_bytes());
            }
            P::Child {
                ieee,
                nwk,
                device_type,
                rx_on_when_idle,
                timeout,
            } => {
                out.push(20);
                out.extend(ieee.0);
                out.extend(nwk.0.to_le_bytes());
                out.extend([
                    *device_type as u8,
                    u8::from(*rx_on_when_idle),
                    u8::from(timeout.is_some()),
                ]);
                if let Some(t) = timeout {
                    out.extend(t.as_secs().to_le_bytes());
                    out.extend(t.subsec_nanos().to_le_bytes());
                }
            }
            P::Address { ieee, nwk } => {
                out.push(21);
                out.extend(ieee.0);
                out.extend(nwk.0.to_le_bytes());
            }
            P::Route {
                destination,
                next_hop,
                path_cost,
            } => {
                out.push(22);
                out.extend(destination.0.to_le_bytes());
                out.extend(next_hop.0.to_le_bytes());
                out.push(*path_cost);
            }
            P::SourceRoute {
                destination,
                relays,
            } => {
                out.push(23);
                out.extend(destination.0.to_le_bytes());
                out.push(u8::try_from(relays.len()).ok()?);
                for relay in relays {
                    out.extend(relay.0.to_le_bytes());
                }
            }
        }
    }
    out.extend_from_slice(digest(&SHA256, &out).as_ref());
    Some(out)
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(*head)
    }

    fn byte(&mut self) -> Option<u8> {
        Some(self.take::<1>()?[0])
    }

    fn boolean(&mut self) -> Option<bool> {
        match self.byte()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    fn role(&mut self) -> Option<NwkDeviceType> {
        match self.byte()? {
            0 => Some(NwkDeviceType::Coordinator),
            1 => Some(NwkDeviceType::Router),
            2 => Some(NwkDeviceType::EndDevice),
            _ => None,
        }
    }

    fn nwk(&mut self) -> Option<Nwk> {
        Some(Nwk(u16::from_le_bytes(self.take()?)))
    }

    fn row(&mut self) -> Option<P> {
        Some(match self.byte()? {
            1 => P::DeviceType(self.role()?),
            2 => P::Depth(self.byte()?),
            3 => P::PanId(PanId(u16::from_le_bytes(self.take()?))),
            4 => P::ExtendedPanId(Eui64(self.take()?)),
            5 => P::NwkAddress(self.nwk()?),
            6 => P::IeeeAddress(Eui64(self.take()?)),
            7 => P::NetworkKey {
                seq: self.byte()?,
                key: Key(self.take()?),
            },
            8 => P::TcLinkKey(Key(self.take()?)),
            9 => P::TclkSeed(TclkSeed {
                flavor: match self.byte()? {
                    0 => TclkFlavor::ZStack,
                    1 => TclkFlavor::Ezsp,
                    _ => return None,
                },
                seed: Key(self.take()?),
            }),
            10 => P::TrustCenterAddress(Eui64(self.take()?)),
            11 => P::Channel(self.byte()?),
            12 => P::UpdateId(self.byte()?),
            13 => P::TxPower(self.byte()? as i8),
            14 => P::Concentrator(self.boolean()?),
            15 => P::NetworkManager(self.nwk()?),
            16 => P::ChannelMask(u32::from_le_bytes(self.take()?)),
            17 => P::NwkFrameCounter(u32::from_le_bytes(self.take()?)),
            18 => P::ApsFrameCounter(u32::from_le_bytes(self.take()?)),
            19 => P::LinkKey {
                ieee: Eui64(self.take()?),
                key: Key(self.take()?),
                rx_counter: u32::from_le_bytes(self.take()?),
            },
            20 => P::Child {
                ieee: Eui64(self.take()?),
                nwk: self.nwk()?,
                device_type: self.role()?,
                rx_on_when_idle: self.boolean()?,
                timeout: if self.boolean()? {
                    let secs = u64::from_le_bytes(self.take()?);
                    let nanos = u32::from_le_bytes(self.take()?);
                    if nanos >= 1_000_000_000 {
                        return None;
                    }
                    Some(Duration::new(secs, nanos))
                } else {
                    None
                },
            },
            21 => P::Address {
                ieee: Eui64(self.take()?),
                nwk: self.nwk()?,
            },
            22 => P::Route {
                destination: self.nwk()?,
                next_hop: self.nwk()?,
                path_cost: self.byte()?,
            },
            23 => P::SourceRoute {
                destination: self.nwk()?,
                relays: (0..self.byte()?)
                    .map(|_| self.nwk())
                    .collect::<Option<_>>()?,
            },
            _ => return None,
        })
    }
}

pub(super) fn decode(bytes: &[u8]) -> Option<(Vec<P>, Replay)> {
    let (body, hash) = bytes.split_last_chunk::<32>()?;
    if digest(&SHA256, body).as_ref() != hash {
        return None;
    }
    let mut reader = Reader(body.strip_prefix(MAGIC)?);
    let mut replay = Replay::new();
    for _ in 0..u32::from_le_bytes(reader.take()?) {
        let id = (reader.take()?, reader.take()?);
        let counter = u32::from_le_bytes(reader.take()?);
        if counter == u32::MAX || replay.insert(id, counter).is_some() {
            return None;
        }
    }
    let mut rows = Vec::new();
    while !reader.0.is_empty() {
        let row = reader.row()?;
        if rows.iter().any(|old: &P| old.key() == row.key()) {
            return None;
        }
        rows.push(row);
    }
    Some((rows, replay))
}
