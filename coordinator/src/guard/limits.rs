//! Outgoing CCM policy shared by the host and embedded AP. The saved
//! reservation on boot is the floor. Only durable commits raise the ceiling.
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use ziggurat_driver::zigbee_stack::Persisted;
use ziggurat_driver::ziggurat_zigbee::{
    aps::frame::ApsAuxHeader,
    nwk::frame::{EncryptedNwkFrame, NwkSecurityHeaderKeyId as KeyId, NwkSecurityLevel},
};
use ziggurat_ieee_802154::types::Eui64;

struct Window {
    boot: u32,
    end: AtomicU32,
}

impl Window {
    fn new(boot: u32) -> Self {
        Self {
            boot,
            end: AtomicU32::new(boot),
        }
    }

    fn covers(&self, counter: u32) -> bool {
        self.boot < counter && counter < self.end.load(Ordering::Acquire)
    }
}

pub(crate) struct Limits {
    local: Eui64,
    closed: AtomicBool,
    aps: Window,
    nwk: Window,
}

impl Limits {
    pub(crate) fn new(rows: &[Persisted]) -> Result<Self, &'static str> {
        let (mut local, mut aps, mut nwk) = (None, None, None);
        for row in rows {
            match row {
                Persisted::IeeeAddress(e) => local = Some(*e),
                Persisted::ApsFrameCounter(n) => aps = Some(Window::new(*n)),
                Persisted::NwkFrameCounter(n) => nwk = Some(Window::new(*n)),
                _ => {}
            }
        }
        Ok(Self {
            local: local.ok_or("missing transmitter identity")?,
            closed: AtomicBool::new(false),
            aps: aps.ok_or("missing APS counter")?,
            nwk: nwk.ok_or("missing NWK counter")?,
        })
    }

    pub(crate) fn committed(&self, row: &Persisted) {
        match row {
            Persisted::ApsFrameCounter(n) => self.aps.end.store(*n, Ordering::Release),
            Persisted::NwkFrameCounter(n) => self.nwk.end.store(*n, Ordering::Release),
            _ => {}
        }
    }

    pub(crate) fn close(&self) {
        // A delayed commit must never reopen a retired owner.
        self.closed.store(true, Ordering::Release);
    }

    pub(super) fn permits(&self, nonce: &[u8; 13], aad: &[u8]) -> bool {
        if self.closed.load(Ordering::Acquire) || nonce[..8] != self.local.to_bytes() {
            return false;
        }
        // At this pin only NWK uses NetworkKey on transmit. Validate the
        // entire NWK header and its nonce, not just the key identifier.
        if (nonce[12] >> 3) & 3 == KeyId::NetworkKey as u8 {
            let Ok(frame) = EncryptedNwkFrame::from_bytes(aad) else {
                return false;
            };
            let Some(aux) = &frame.aux_header else {
                return false;
            };
            return frame.ciphertext.is_empty()
                && aux.extended_source == Some(self.local)
                && aux.security_control.security_level == NwkSecurityLevel::EncMic32
                && frame.get_nonce(aux) == *nonce
                && self.nwk.covers(aux.frame_counter);
        }
        // Link-key APS headers end with control, counter and EUI64.
        let Some((header, tail)) = aad.split_last_chunk::<13>() else {
            return false;
        };
        let Ok((aux, [])) = ApsAuxHeader::deserialize(tail) else {
            return false;
        };
        !header.is_empty()
            && aux.extended_source == Some(self.local)
            && aux.security_control.security_level == NwkSecurityLevel::EncMic32
            && aux.get_nonce(self.local) == *nonce
            && self.aps.covers(aux.frame_counter)
    }
}
