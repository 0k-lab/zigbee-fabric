//! Trusted witness for a stopped node. It must survive independently of
//! the node's volume. Loss or rollback of both copies is out of scope.
use super::{Checkpoint, Key, NodeRole, RESET_THRESHOLD};
use alloc::vec::Vec;
use subtle::ConstantTimeEq;
use ziggurat_zigbee::crypto::keyed_hash;

/// The latest canonical record contains secrets. Keep it confidential and
/// authenticate writes. Only fingerprints of older NWK keys are retained.
pub struct CounterFloor {
    latest: Vec<u8>,
    retired: Vec<[u8; 16]>,
}

fn fingerprint(key: &Key) -> [u8; 16] {
    keyed_hash(key, b"Fabric retired NWK key v1")
}

impl CounterFloor {
    /// Once, at trusted enrollment. Never bootstrap from a restore candidate.
    pub fn enroll(node: &Checkpoint) -> Option<Self> {
        let latest = node.encode()?;
        let saved = Checkpoint::decode(&latest)?.saved;
        for (i, link) in saved.keys.iter().enumerate() {
            if link.tx_counter > saved.config.state.aps_frame_counter
                || saved.keys[..i]
                    .iter()
                    .any(|e| e.partner_ieee == link.partner_ieee)
            {
                return None;
            }
        }
        for (i, entry) in saved.replay.iter().enumerate() {
            if saved.replay[..i].iter().any(|e| e.sender == entry.sender) {
                return None;
            }
        }
        Some(Self {
            latest,
            retired: Vec::new(),
        })
    }

    /// Store the checkpoint and all retired fingerprints as one secret.
    /// Commit a digest of the entire record to independent trusted storage.
    pub fn encode(&self) -> Option<Vec<u8>> {
        let mut bytes = b"ZKF1".to_vec();
        bytes.extend_from_slice(&u32::try_from(self.latest.len()).ok()?.to_le_bytes());
        bytes.extend_from_slice(&self.latest);
        bytes.extend_from_slice(self.retired.as_flattened());
        Some(bytes)
    }

    /// Only after verifying the entire record against this node's current
    /// independent commitment. Decoding alone cannot establish freshness.
    pub fn decode_authenticated(bytes: &[u8]) -> Option<(Self, Checkpoint)> {
        let data = bytes.strip_prefix(b"ZKF1")?;
        let len = u32::from_le_bytes(data.get(..4)?.try_into().ok()?);
        let (latest, history) = data[4..].split_at_checked(usize::try_from(len).ok()?)?;
        let (retired, tail) = history.as_chunks::<16>();
        let node = Checkpoint::decode(latest)?;
        if !tail.is_empty()
            || retired.contains(&fingerprint(&node.saved.config.state.network_key))
            || node
                .pending
                .as_ref()
                .is_some_and(|key| retired.contains(&fingerprint(key)))
        {
            return None;
        }
        let mut floor = Self::enroll(&node)?;
        floor.retired.extend_from_slice(retired);
        Some((floor, node))
    }

    /// Recovery may only read the witnessed commit. Even an apparently
    /// higher reservation cannot authorize a new key, pending state or PAN.
    pub fn restore(&self, data: &[u8]) -> Option<Checkpoint> {
        if !bool::from(self.latest.ct_eq(data)) {
            return None;
        }
        Checkpoint::decode(data)
    }

    /// Prepare an authorized commit in memory. Sync the record and its
    /// independent commitment before any acknowledgement or transmission.
    /// If a write is interrupted, reload the witnessed commit or stop.
    pub fn record(&mut self, next: &Checkpoint) -> Option<()> {
        let prev = Checkpoint::decode(&self.latest)?;
        let a = &prev.saved;
        let b = &next.saved;
        let old = &a.config.state;
        let new = &b.config.state;
        if a.version != b.version
            || a.config.role != b.config.role
            || old.ieee_address != new.ieee_address
            || old.nwk_address != new.nwk_address
            || old.extended_pan_id != new.extended_pan_id
            || old.pan_id != new.pan_id
            || old.channel != new.channel
            || old.tc_link_key != new.tc_link_key
            || old.has_tclk_seed != new.has_tclk_seed
            || old.tclk_seed != new.tclk_seed
            || old.tclk_flavor != new.tclk_flavor
            || old.aps_frame_counter > new.aps_frame_counter
            || a.keys.len() != b.keys.len()
        {
            return None;
        }
        let sent = new.aps_frame_counter - old.aps_frame_counter;
        if b.aps_seq != a.aps_seq.map(|s| s.wrapping_add(sent as u8)) {
            return None;
        }
        for link in &a.keys {
            let next = b
                .keys
                .iter()
                .find(|e| e.partner_ieee == link.partner_ieee)?;
            if next.key != link.key
                || next.seq != link.seq
                || next.tx_counter < link.tx_counter
                || next.rx_counter < link.rx_counter
                || next.tx_counter > new.aps_frame_counter
            {
                return None;
            }
        }
        let switched = old.network_key != new.network_key;
        if switched {
            // A sequence change alone is never reset authority, even at wrap.
            if prev.pending.as_ref() != Some(&new.network_key)
                || new.network_key_seq != old.network_key_seq.wrapping_add(1)
                || next.pending.is_some()
                || !b.replay.is_empty()
            {
                return None;
            }
        } else {
            if new.network_key_seq != old.network_key_seq
                || (prev.pending.is_some() && prev.pending != next.pending)
                || next
                    .pending
                    .as_ref()
                    .is_some_and(|k| self.retired.contains(&fingerprint(k)))
                || a.replay.len() != b.replay.len()
            {
                return None;
            }
            for entry in &a.replay {
                let next = b.replay.iter().find(|e| e.sender == entry.sender)?;
                if next.frame_counter < entry.frame_counter {
                    return None;
                }
            }
        }
        if switched && prev.observed > RESET_THRESHOLD {
            if next.observed != 0 || new.network_key_tx_counter != 0 {
                return None;
            }
        } else if next.observed < prev.observed
            || new.network_key_tx_counter < old.network_key_tx_counter
        {
            return None;
        }
        // A stale TC cannot spend a previously witnessed APS counter
        // by regenerating the same post-send checkpoint from an old disk.
        let preparing = prev.pending.is_none() && next.pending.is_some();
        if a.config.role == NodeRole::Coordinator && !switched && !preparing && sent != 1 {
            return None;
        }
        let latest = next.encode()?;
        if switched {
            self.retired.push(fingerprint(&old.network_key));
        }
        self.latest = latest;
        Some(())
    }
}
