//! Shared policy for authenticated ZLOE and local radio
//! ingress. The owner must reject old counters and persist the new floor
//! before delivering a secured frame.
use ziggurat_driver::zigbee_stack::Persisted;
use ziggurat_driver::ziggurat_zigbee::nwk::frame::{
    EncryptedNwkFrame, NwkFrame, NwkSecurityHeaderKeyId, NwkSecurityLevel,
};
use ziggurat_ieee_802154::types::{Eui64, Key, Nwk};
use ziggurat_ieee_802154::{Ieee802154Address as Address, Ieee802154Frame};

pub(crate) enum Frame<'a> {
    Drop,
    // The driver owns the MAC control and unsecured join policies.
    Pass,
    Authenticated {
        sender: Eui64,
        counter: u32,
        key: &'a Key,
    },
}

/// None means that the local PAN is incomplete. A malformed peer packet
/// is always a drop and never a storage fault.
pub(crate) fn check<'a>(
    psdu: &[u8],
    rows: &'a [Persisted],
    inspect: impl FnOnce(&NwkFrame),
) -> Option<Frame<'a>> {
    let mac = match Ieee802154Frame::from_bytes_without_fcs(psdu) {
        Ok(Ieee802154Frame::Data(frame)) => frame,
        Ok(_) => return Some(Frame::Pass),
        Err(_) => return Some(Frame::Drop),
    };
    let Ok(frame) = EncryptedNwkFrame::from_bytes(mac.payload) else {
        return Some(Frame::Drop);
    };
    let Some(aux) = &frame.aux_header else {
        return Some(Frame::Pass);
    };
    let Some(sender) = aux.extended_source else {
        return Some(Frame::Drop);
    };
    if aux.security_control.key_id != NwkSecurityHeaderKeyId::NetworkKey
        || aux.security_control.security_level != NwkSecurityLevel::NoSecurity
        || aux.frame_counter == u32::MAX
        || frame.nwk_header.frame_control.reserved1 != 0
        || !matches!(mac.header.src_address, Some(Address::Nwk(_)))
    {
        return Some(Frame::Drop);
    }
    let mut network = None;
    let mut local = None;
    let mut address = None;
    let mut pan = None;
    for row in rows {
        match row {
            Persisted::NetworkKey { key, seq } => network = Some((key, *seq)),
            Persisted::IeeeAddress(e) => local = Some(*e),
            Persisted::NwkAddress(n) => address = Some(*n),
            Persisted::PanId(id) => pan = Some(*id),
            _ => {}
        }
    }
    let (key, seq) = network?;
    let local = local?;
    let dest = mac.header.dest_address;
    if mac.header.dest_pan_id != Some(pan?)
        || !(dest == Some(Address::Nwk(address?))
            || dest == Some(Address::Nwk(Nwk(0xffff)))
            || dest == Some(Address::Eui64(local)))
        || sender == local
        || seq != aux.key_sequence_number
    {
        return Some(Frame::Drop);
    }
    let Ok((plain, _)) = frame.decrypt(key) else {
        return Some(Frame::Drop);
    };
    // Extract metadata only. Replay checks and durable commit still follow.
    inspect(&plain);
    Some(Frame::Authenticated {
        sender,
        counter: aux.frame_counter,
        key,
    })
}
