//! Filter authenticated Ethernet and local router RF ingress. A global
//! CCM decrypt hook also sees APS frames and every node in the simulator.
use super::{Store, invalid};
use ring::digest::{SHA256, digest};
use std::io;
use ziggurat_driver::zigbee_stack::Persisted;
use ziggurat_driver::ziggurat_zigbee::nwk::frame::{
    EncryptedNwkFrame, NwkSecurityHeaderKeyId, NwkSecurityLevel,
};
use ziggurat_ieee_802154::types::Nwk;
use ziggurat_ieee_802154::{Ieee802154Address as Address, Ieee802154Frame};

impl Store {
    pub(super) fn receive(&mut self, psdu: &[u8]) -> io::Result<bool> {
        let mac = match Ieee802154Frame::from_bytes_without_fcs(psdu) {
            Ok(Ieee802154Frame::Data(frame)) => frame,
            Ok(_) => return Ok(true),
            Err(_) => return Ok(false),
        };
        let Ok(frame) = EncryptedNwkFrame::from_bytes(mac.payload) else {
            return Ok(false);
        };
        let Some(aux) = &frame.aux_header else {
            // Upstream owns the unsecured join policy.
            return Ok(true);
        };
        let Some(sender) = aux.extended_source else {
            return Ok(false);
        };
        if aux.security_control.key_id != NwkSecurityHeaderKeyId::NetworkKey
            || aux.security_control.security_level != NwkSecurityLevel::NoSecurity
            || aux.frame_counter == u32::MAX
            || frame.nwk_header.frame_control.reserved1 != 0
            || !matches!(mac.header.src_address, Some(Address::Nwk(_)))
        {
            return Ok(false);
        }
        let mut network = None;
        let mut local = None;
        let mut address = None;
        let mut pan = None;
        for row in &self.entries {
            match row {
                Persisted::NetworkKey { key, seq } => network = Some((key, *seq)),
                Persisted::IeeeAddress(e) => local = Some(*e),
                Persisted::NwkAddress(n) => address = Some(*n),
                Persisted::PanId(id) => pan = Some(*id),
                _ => {}
            }
        }
        let (key, seq) = network.ok_or_else(invalid)?;
        let local = local.ok_or_else(invalid)?;
        if mac.header.dest_pan_id != Some(pan.ok_or_else(invalid)?)
            || !(mac.header.dest_address == Some(Address::Nwk(address.ok_or_else(invalid)?))
                || mac.header.dest_address == Some(Address::Nwk(Nwk(0xffff)))
                || mac.header.dest_address == Some(Address::Eui64(local)))
            || sender == local
            || seq != aux.key_sequence_number
        {
            return Ok(false);
        }
        let id = (
            digest(&SHA256, &key.0).as_ref().try_into().unwrap(),
            sender.0,
        );
        if self
            .replay
            .get(&id)
            .is_some_and(|last| aux.frame_counter <= *last)
            || frame.decrypt(key).is_err()
        {
            return Ok(false);
        }
        self.replay.insert(id, aux.frame_counter);
        self.save()?;
        Ok(true)
    }
}
