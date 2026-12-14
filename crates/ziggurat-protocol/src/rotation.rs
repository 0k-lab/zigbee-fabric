//! Cold network-key transition for a quiescent PAN. Never replace a live
//! stack's security state. Persist each updated checkpoint before publishing
//! a command or acknowledging it. The store must authenticate the complete
//! record, bind it to this PAN and node, and prevent rollback.
use crate::{encode_router_snapshot, parse, NodeRole, RouterSnapshot};
use alloc::vec::Vec;
use ziggurat_driver::zigbee_stack::WELL_KNOWN_LINK_KEY;
use ziggurat_ieee_802154::types::{Eui64, Key, Nwk};
use ziggurat_zigbee::aps::frame::{
    ApsCommandFrame, ApsCommandFrameCommand as Command, ApsDeliveryMode, ApsFrameControl,
    ApsFrameType, ApsNetworkKeyDescriptor, ApsStandardKeyType, ApsSwitchKeyCommandFrame,
    ApsTransportKeyCommandFrame, ApsTransportKeyDescriptor, EncryptedApsCommandFrame,
};
use ziggurat_zigbee::aps::security::{AppliedKey, ApsSecurity};
use ziggurat_zigbee::nwk::frame::{Nsdu, NwkSecurityHeaderKeyId as KeyId};

const RESET_THRESHOLD: u32 = 0x8000_0000;

/// Active state, observed counter and pending key share one commit boundary.
/// The pending sequence is always the successor of the active sequence.
pub struct Checkpoint {
    saved: RouterSnapshot,
    observed: u32,
    pending: Option<Key>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Phase {
    Prepared,
    Switched,
}

#[derive(Clone, Copy)]
enum Gate {
    Start,
    Resume,
    Finish,
}

impl Checkpoint {
    /// Use the last observed NWK counter from the stopped stack, never a
    /// reservation limit. If unknown use zero to retain the previous limit.
    pub fn new(saved: RouterSnapshot, observed: u32) -> Option<Self> {
        let n = &saved.config.state;
        if !saved.supported()
            || observed > n.network_key_tx_counter
            || (saved.config.role == NodeRole::Coordinator) != (n.nwk_address == Nwk(0))
        {
            return None;
        }
        Some(Self {
            saved,
            observed,
            pending: None,
        })
    }

    pub fn snapshot(&self) -> &RouterSnapshot {
        &self.saved
    }

    /// This envelope is deliberately distinct from a bootable snapshot.
    pub fn encode(&self) -> Option<Vec<u8>> {
        let mut bytes = b"ZKR1".to_vec();
        bytes.extend_from_slice(&self.observed.to_le_bytes());
        bytes.push(u8::from(self.pending.is_some()));
        if let Some(key) = &self.pending {
            bytes.extend_from_slice(&key.0);
        }
        bytes.extend_from_slice(&encode_router_snapshot(&self.saved)?);
        Some(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let data = bytes.strip_prefix(b"ZKR1")?;
        let observed = u32::from_le_bytes(data.get(..4)?.try_into().ok()?);
        let (pending, raw) = match data.get(4)? {
            0 => (None, &data[5..]),
            1 => (Some(Key::from_bytes(data.get(5..21)?).ok()?), &data[21..]),
            _ => return None,
        };
        let mut node = Self::new(parse(raw)?, observed)?;
        if let Some(key) = pending {
            node.stage(key)?;
        }
        (node.encode()?.as_slice() == bytes).then_some(node)
    }

    fn stage(&mut self, key: Key) -> Option<()> {
        let n = &self.saved.config.state;
        if key == n.network_key
            || key == Key([0; 16])
            || key == WELL_KNOWN_LINK_KEY
            || key == n.tc_link_key
            || self.saved.keys.iter().any(|entry| entry.key == key)
            || self.pending.as_ref().is_some_and(|old| old != &key)
        {
            return None;
        }
        self.pending = Some(key);
        Some(())
    }

    /// Begin only if a sender's observed NWK counter qualifies for reset.
    /// Some(false) means not due. None means unsafe or incomplete inputs.
    /// Resume an interrupted transaction without generating a second key.
    pub fn prepare_if_due(
        &mut self,
        peers: &[&Self],
        generate: impl FnOnce() -> Option<Key>,
    ) -> Option<bool> {
        if self.saved.config.role != NodeRole::Coordinator || self.saved.aps_seq.is_none() {
            return None;
        }
        if self.pending.is_some() {
            return self.complete(peers, Gate::Resume).then_some(true);
        }
        if !self.complete(peers, Gate::Start) {
            return None;
        }
        if self.observed <= RESET_THRESHOLD && peers.iter().all(|p| p.observed <= RESET_THRESHOLD) {
            return Some(false);
        }
        // Budget a transport and switch per participant, plus the next boot.
        let commands = u32::try_from(peers.len()).ok()?.checked_mul(2)?;
        self.check_budget(commands)?;
        self.stage(generate()?)?;
        Some(true)
    }

    fn check_budget(&self, commands: u32) -> Option<()> {
        let n = &self.saved.config.state;
        n.aps_frame_counter
            .checked_add(commands)?
            .checked_add(crate::COORDINATOR_COUNTER_RESERVATION)?;
        if self.observed <= RESET_THRESHOLD {
            n.network_key_tx_counter
                .checked_add(crate::COORDINATOR_COUNTER_RESERVATION)?;
        }
        Some(())
    }

    // The snapshot alone does not prove that an entry was verified. Require
    // an independently pinned unique TCLK, never the global key or a ZLS2 PSK.
    fn link(&self, peer: Eui64, pin: &Key) -> Option<&crate::KeyEntry> {
        let n = &self.saved.config.state;
        let entry = self.saved.keys.iter().find(|e| e.partner_ieee == peer)?;
        if peer == n.ieee_address
            || entry.key != *pin
            || *pin == n.tc_link_key
            || *pin == WELL_KNOWN_LINK_KEY
            || *pin == Key([0; 16])
            || *pin == n.network_key
            || self
                .saved
                .keys
                .iter()
                .filter(|e| e.partner_ieee == peer || e.key == *pin)
                .count()
                != 1
        {
            return None;
        }
        Some(entry)
    }

    fn security(&self, peer: Eui64, pin: &Key) -> Option<ApsSecurity> {
        let entry = self.link(peer, pin)?;
        let n = &self.saved.config.state;
        let mut aps = ApsSecurity::new(n.tc_link_key.clone(), n.ieee_address, None, 100);
        aps.restore_device_key(peer, pin.clone());
        aps.restore_incoming_frame_counter(peer, entry.rx_counter);
        aps.restore_outgoing_frame_counter(n.aps_frame_counter);
        Some(aps)
    }

    /// Advance a prepared transaction by one command. Re-read the peers'
    /// durable states after every delivery or timeout. A lost command is
    /// reissued with a fresh APS counter. Persist before exposing ciphertext.
    /// On a storage error, stop and reload the last trustworthy records.
    pub fn advance(
        &mut self,
        peers: &[&Self],
        pin: impl FnOnce(Eui64) -> Option<Key>,
        commit: impl FnOnce(&Self) -> Option<()>,
    ) -> Option<Step> {
        if self.saved.config.role != NodeRole::Coordinator
            || self.pending.is_none()
            || !self.complete(peers, Gate::Resume)
        {
            return None;
        }
        let send = if let Some(p) = peers
            .iter()
            .find(|p| p.pending.is_none() && !self.matches(p, Gate::Finish))
        {
            self.check_budget(1)?;
            Some((p.saved.config.state.ieee_address, Phase::Prepared))
        } else if let Some(p) = peers.iter().find(|p| p.pending.is_some()) {
            let left = u32::try_from(peers.iter().filter(|p| p.pending.is_some()).count()).ok()?;
            self.check_budget(left)?;
            Some((p.saved.config.state.ieee_address, Phase::Switched))
        } else {
            None
        };
        let step = if let Some((peer, phase)) = send {
            let wire = self.command(peer, &pin(peer)?, phase)?;
            Step::Send { peer, wire }
        } else {
            self.activate()?;
            Step::Complete
        };
        commit(self)?;
        Some(step)
    }

    /// This cold profile requires a complete roster of independently pinned
    /// peers, with one key entry and one trusted checkpoint per participant.
    /// Switched peers are allowed when resuming a partially completed switch.
    fn complete(&self, peers: &[&Self], gate: Gate) -> bool {
        let roster = &self.saved.keys;
        !roster.is_empty()
            && roster.len() == peers.len()
            && roster.iter().all(|entry| {
                self.link(entry.partner_ieee, &entry.key).is_some()
                    && peers.iter().any(|p| {
                        let n = &p.saved.config.state;
                        n.ieee_address == entry.partner_ieee
                            && p.link(self.saved.config.state.ieee_address, &entry.key)
                                .is_some()
                            && self.matches(p, gate)
                            && n.aps_frame_counter
                                .checked_add(crate::ROUTER_COUNTER_RESERVATION)
                                .is_some()
                            && (p.observed > RESET_THRESHOLD
                                || n.network_key_tx_counter
                                    .checked_add(crate::ROUTER_COUNTER_RESERVATION)
                                    .is_some())
                    })
            })
    }

    /// Sender advances its APS floor even when delivery fails. A caller must
    /// commit it before releasing the ciphertext to the transport.
    fn command(&mut self, peer: Eui64, pin: &Key, phase: Phase) -> Option<Nsdu> {
        if self.saved.config.role != NodeRole::Coordinator {
            return None;
        }
        let n = &self.saved.config.state;
        let key = self.pending.as_ref()?;
        let sequence_number = n.network_key_seq.wrapping_add(1);
        let mut aps = self.security(peer, pin)?;
        if n.aps_frame_counter >= u32::MAX - 1 {
            return None;
        }
        let (id, command) = match phase {
            Phase::Prepared => (
                KeyId::KeyTransportKey,
                Command::TransportKey(ApsTransportKeyCommandFrame {
                    standard_key_type: ApsStandardKeyType::StandardNetworkKey,
                    key_descriptor: ApsTransportKeyDescriptor::NetworkKey(
                        ApsNetworkKeyDescriptor {
                            key: key.clone(),
                            sequence_number,
                            source_address: n.ieee_address,
                            destination_address: peer,
                        },
                    ),
                }),
            ),
            Phase::Switched => (
                KeyId::DataKey,
                Command::SwitchKey(ApsSwitchKeyCommandFrame { sequence_number }),
            ),
        };
        let counter = self.saved.aps_seq?.wrapping_add(1);
        let frame = ApsCommandFrame {
            frame_control: control(),
            counter,
            command,
        };
        let bytes = aps.encrypt_command(peer, id, &frame).to_bytes();
        self.saved.aps_seq = Some(counter);
        self.saved.config.state.aps_frame_counter = aps.outgoing_frame_counter();
        for entry in &mut self.saved.keys {
            entry.tx_counter = aps.outgoing_frame_counter();
        }
        Some(bytes)
    }

    /// Only a pinned TC may stage and then activate the next key. Decrypt
    /// into temporary state so a rejected command changes no replay floor.
    pub fn receive(&mut self, tc: Eui64, pin: &Key, wire: &[u8]) -> Option<Phase> {
        let frame = EncryptedApsCommandFrame::from_bytes(wire).ok()?;
        if self.saved.config.role != NodeRole::Router
            || frame.frame_control != control()
            || frame.aux_header.extended_source != Some(tc)
        {
            return None;
        }
        let mut aps = self.security(tc, pin)?;
        let n = &self.saved.config.state;
        let seq = n.network_key_seq.wrapping_add(1);
        let id = frame.aux_header.security_control.key_id;
        if !matches!(id, KeyId::KeyTransportKey | KeyId::DataKey) {
            return None;
        }
        let (plain, AppliedKey::Device) = aps.decrypt_command(tc, &frame, &n.network_key)? else {
            return None;
        };
        let minimum = aps.incoming_frame_counter(tc)?;
        let phase = match (id, plain.command) {
            (
                KeyId::KeyTransportKey,
                Command::TransportKey(ApsTransportKeyCommandFrame {
                    standard_key_type: ApsStandardKeyType::StandardNetworkKey,
                    key_descriptor: ApsTransportKeyDescriptor::NetworkKey(d),
                }),
            ) if d.source_address == tc
                && d.destination_address == n.ieee_address
                && d.sequence_number == seq =>
            {
                self.stage(d.key)?;
                Phase::Prepared
            }
            (KeyId::DataKey, Command::SwitchKey(s)) if s.sequence_number == seq => {
                self.activate()?;
                Phase::Switched
            }
            _ => return None,
        };
        self.saved
            .keys
            .iter_mut()
            .find(|e| e.partner_ieee == tc)?
            .rx_counter = minimum;
        Some(phase)
    }

    /// Check a trusted durable participant record, never a transport ACK.
    fn matches(&self, peer: &Self, gate: Gate) -> bool {
        let a = &self.saved.config.state;
        let b = &peer.saved.config.state;
        if peer.saved.config.role != NodeRole::Router
            || a.extended_pan_id != b.extended_pan_id
            || a.pan_id != b.pan_id
            || a.channel != b.channel
        {
            return false;
        }
        let current = a.network_key == b.network_key && a.network_key_seq == b.network_key_seq;
        let Some(key) = self.pending.as_ref() else {
            return matches!(gate, Gate::Start) && current && peer.pending.is_none();
        };
        let switched = peer.pending.is_none()
            && b.network_key == *key
            && b.network_key_seq == a.network_key_seq.wrapping_add(1);
        switched
            || (matches!(gate, Gate::Resume)
                && current
                && peer.pending.as_ref().is_none_or(|staged| staged == key))
    }

    fn activate(&mut self) -> Option<()> {
        let key = self.pending.take()?;
        let n = &mut self.saved.config.state;
        n.network_key = key;
        n.network_key_seq = n.network_key_seq.wrapping_add(1);
        if self.observed > RESET_THRESHOLD {
            n.network_key_tx_counter = 0;
            self.observed = 0;
        }
        // NWK replay entries are scoped to the old key. APS counters, keys,
        // duplicate sequence and PAN identity must survive the transition.
        self.saved.replay.clear();
        Some(())
    }
}

/// One step of a stopped-PAN rotation. No keys or frames in Debug logs.
pub enum Step {
    Send { peer: Eui64, wire: Nsdu },
    Complete,
}

fn control() -> ApsFrameControl {
    ApsFrameControl {
        frame_type: ApsFrameType::Command,
        delivery_mode: ApsDeliveryMode::Unicast,
        reserved1: 0,
        security: true,
        ack_request: false,
        extended_header: false,
    }
}
