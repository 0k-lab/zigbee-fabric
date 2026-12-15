//! Fabric-only evidence for an offline decision. Never sent as a Zigbee
//! command. Each AP reports from a trusted readback of durable state.
use super::{Checkpoint, CounterFloor, Credential, Eui64, Key, NodeRole, RESET_THRESHOLD};
use crate::{NetworkState, ROUTER_COUNTER_RESERVATION};
use alloc::vec::Vec;
use subtle::ConstantTimeEq;
use ziggurat_zigbee::crypto::keyed_hash;

/// EUI, active sequence, staged flag, observed NWK counter, NWK and APS
/// limits, TC receive minimum (all little-endian), then a 16-byte tag.
pub type Report = [u8; 42];

/// The TC supplies a new unpredictable challenge for *each* decision,
/// including retries and restarts. Poll all APs with that challenge.
/// Never take the expected challenge from a report or restore a past round.
pub struct Round {
    pub challenge: [u8; 16],
    pub reports: Vec<Report>,
}

#[derive(PartialEq, Eq)]
pub(super) enum Position {
    Original,
    Staged,
    Switched,
}

pub(super) struct Peer {
    pub id: Eui64,
    pub key: Key,
    pub position: Position,
    pub due: bool,
}

// Both parties supply the actual key material locally. Including it in
// the MAC binds the exact transaction even when the 8-bit sequence wraps.
fn tag(
    pin: &Key,
    challenge: &[u8; 16],
    tc: Eui64,
    pan: &NetworkState,
    active: &Key,
    pending: Option<&Key>,
    fields: &[u8],
) -> [u8; 16] {
    let mut input = b"Fabric cold rotation report v1".to_vec();
    input.extend_from_slice(challenge);
    input.extend_from_slice(&tc.to_bytes());
    input.extend_from_slice(&pan.extended_pan_id.to_bytes());
    input.extend_from_slice(&pan.pan_id.to_bytes());
    input.push(pan.channel);
    input.extend_from_slice(fields);
    input.extend_from_slice(&active.0);
    if let Some(key) = pending {
        input.extend_from_slice(&key.0);
    }
    keyed_hash(pin, &input)
}

impl CounterFloor {
    /// The caller must read the latest authenticated record from durable
    /// storage after sync and reject rollback. No checkpoint leaves the AP.
    pub fn report(
        &self,
        tc: Eui64,
        pin: &Key,
        challenge: &[u8; 16],
        read: impl FnOnce() -> Option<Vec<u8>>,
    ) -> Option<Report> {
        let ap = self.restore(&read()?)?;
        if ap.saved.config.role != NodeRole::Router {
            return None;
        }
        let link = ap.link(tc, pin)?;
        let n = &ap.saved.config.state;
        let mut out = [0; 42];
        out[..8].copy_from_slice(&n.ieee_address.to_bytes());
        out[8] = n.network_key_seq;
        out[9] = u8::from(ap.pending.is_some());
        out[10..14].copy_from_slice(&ap.observed.to_le_bytes());
        out[14..18].copy_from_slice(&n.network_key_tx_counter.to_le_bytes());
        out[18..22].copy_from_slice(&n.aps_frame_counter.to_le_bytes());
        out[22..26].copy_from_slice(&link.rx_counter.to_le_bytes());
        let mac = tag(
            pin,
            challenge,
            tc,
            n,
            &n.network_key,
            ap.pending.as_ref(),
            &out[..26],
        );
        out[26..].copy_from_slice(&mac);
        Some(out)
    }
}

impl Checkpoint {
    pub(super) fn verify(
        &self,
        round: Round,
        lookup: impl Fn(Eui64) -> Option<Credential>,
    ) -> Option<Vec<Peer>> {
        let roster = &self.saved.keys;
        if round.reports.is_empty()
            || round.reports.len() > roster.len()
            || round.challenge == [0; 16]
        {
            return None;
        }
        let n = &self.saved.config.state;
        let mut peers = Vec::new();
        for entry in roster {
            let id = entry.partner_ieee;
            let pin = match lookup(id)? {
                Credential::AccessPoint(key) => key,
                Credential::SleepyChild(key) => {
                    self.link(id, &key)?;
                    continue;
                }
            };
            let link = self.link(id, &pin)?;
            let r = round.reports.iter().find(|r| r[..8] == id.to_bytes())?;
            let (position, active, pending) = match (r[8], r[9]) {
                (seq, 0) if seq == n.network_key_seq => (Position::Original, &n.network_key, None),
                (seq, 1) if seq == n.network_key_seq => (
                    Position::Staged,
                    &n.network_key,
                    Some(self.pending.as_ref()?),
                ),
                (seq, 0) if seq == n.network_key_seq.wrapping_add(1) => {
                    (Position::Switched, self.pending.as_ref()?, None)
                }
                _ => return None,
            };
            let mac = tag(
                &pin,
                &round.challenge,
                n.ieee_address,
                n,
                active,
                pending,
                &r[..26],
            );
            if !bool::from(mac.ct_eq(&r[26..])) {
                return None;
            }
            let observed = u32::from_le_bytes(r[10..14].try_into().ok()?);
            let nwk = u32::from_le_bytes(r[14..18].try_into().ok()?);
            let aps = u32::from_le_bytes(r[18..22].try_into().ok()?);
            let rx = u32::from_le_bytes(r[22..26].try_into().ok()?);
            if observed > nwk
                || rx > n.aps_frame_counter.checked_add(1)?
                || link.rx_counter > aps.checked_add(1)?
            {
                return None;
            }
            aps.checked_add(ROUTER_COUNTER_RESERVATION)?;
            let due = observed > RESET_THRESHOLD;
            if !due {
                nwk.checked_add(ROUTER_COUNTER_RESERVATION)?;
            }
            peers.push(Peer {
                id,
                key: pin,
                position,
                due,
            });
        }
        if peers.len() != round.reports.len() {
            return None;
        }
        // No TC can legitimately start switching while an AP still lacks
        // the pending key. Require manual review of inconsistent storage.
        if peers.iter().any(|p| p.position == Position::Original)
            && peers.iter().any(|p| p.position == Position::Switched)
        {
            return None;
        }
        Some(peers)
    }
}
