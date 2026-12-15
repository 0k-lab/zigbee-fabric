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

mod floor;
pub use floor::CounterFloor;
mod report;
use report::Position;
pub use report::{Report, Round};

/// Independently verified registry data. Never infer a role from a
/// missing report. A child cannot satisfy an AP's activation barrier.
pub enum Credential {
    AccessPoint(Key),
    SleepyChild(Key),
}

enum Delivery {
    Stage,
    Switch,
    Recover,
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
        round: Round,
        pin: impl Fn(Eui64) -> Option<Credential>,
        generate: impl FnOnce() -> Option<Key>,
    ) -> Option<bool> {
        if self.saved.config.role != NodeRole::Coordinator || self.saved.aps_seq.is_none() {
            return None;
        }
        let peers = self.verify(round, pin)?;
        if self.pending.is_some() {
            return Some(true);
        }
        if self.observed <= RESET_THRESHOLD && !peers.iter().any(|p| p.due) {
            return Some(false);
        }
        // One transport per node (including a recovery for every sleeping
        // child), one switch per AP and the next boot.
        let commands = self.saved.keys.len().checked_add(peers.len())?;
        self.check_budget(u32::try_from(commands).ok()?)?;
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
            || entry.tx_counter > n.aps_frame_counter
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
        round: Round,
        pin: impl Fn(Eui64) -> Option<Credential>,
        commit: impl FnOnce(&Self) -> Option<()>,
    ) -> Option<Step> {
        if self.saved.config.role != NodeRole::Coordinator || self.pending.is_none() {
            return None;
        }
        let peers = self.verify(round, pin)?;
        // Preserve at least one recovery attempt per child until activation.
        let children = self.saved.keys.len().checked_sub(peers.len())?;
        let transports = peers.iter().filter(|p| p.position == Position::Original);
        let switches = peers.iter().filter(|p| p.position != Position::Switched);
        let remaining = transports
            .clone()
            .count()
            .checked_add(switches.clone().count())?
            .checked_add(children)?;
        self.check_budget(u32::try_from(remaining).ok()?)?;
        let send = transports
            .map(|p| (p, Delivery::Stage))
            .next()
            .or_else(|| switches.map(|p| (p, Delivery::Switch)).next());
        let step = if let Some((peer, phase)) = send {
            let wire = self.command(peer.id, &peer.key, phase)?;
            Step::Send {
                peer: peer.id,
                wire,
            }
        } else {
            self.activate()?;
            Step::Complete
        };
        commit(self)?;
        Some(step)
    }

    /// Model only the encrypted inner Transport Key of a Trust Center
    /// rejoin. Use a verified registry entry, never a key from the request.
    /// Do not deliver stale material while a transition is in progress.
    pub fn recover_child(
        &mut self,
        child: Eui64,
        lookup: impl Fn(Eui64) -> Option<Credential>,
        commit: impl FnOnce(&Self) -> Option<()>,
    ) -> Option<Nsdu> {
        let Credential::SleepyChild(pin) = lookup(child)? else {
            return None;
        };
        if self.pending.is_some() || self.saved.config.role != NodeRole::Coordinator {
            return None;
        }
        self.check_budget(1)?;
        self.saved
            .config
            .state
            .network_key_tx_counter
            .checked_add(crate::COORDINATOR_COUNTER_RESERVATION)?;
        let wire = self.command(child, &pin, Delivery::Recover)?;
        commit(self)?;
        Some(wire)
    }

    /// Sender advances its APS floor even when delivery fails. A caller must
    /// commit it before releasing the ciphertext to the transport.
    fn command(&mut self, peer: Eui64, pin: &Key, phase: Delivery) -> Option<Nsdu> {
        if self.saved.config.role != NodeRole::Coordinator {
            return None;
        }
        let n = &self.saved.config.state;
        let (key, sequence_number) = match phase {
            Delivery::Recover => (&n.network_key, n.network_key_seq),
            _ => (self.pending.as_ref()?, n.network_key_seq.wrapping_add(1)),
        };
        let mut aps = self.security(peer, pin)?;
        if n.aps_frame_counter >= u32::MAX - 1 {
            return None;
        }
        let (id, command) = match phase {
            Delivery::Stage | Delivery::Recover => (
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
            Delivery::Switch => (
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
