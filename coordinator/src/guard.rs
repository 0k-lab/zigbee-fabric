//! The pinned driver allocates APS counters under its core lock. At the
//! encryption boundary use only already published limits, never wait on I/O.
use crate::Error;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Weak};
use ziggurat_driver::zigbee_stack::Persisted;
use ziggurat_driver::ziggurat_zigbee::{
    aps::frame::ApsAuxHeader,
    crypto::{self, CryptoBackend, SoftwareBackend},
    nwk::frame::{EncryptedNwkFrame, NwkSecurityHeaderKeyId as KeyId, NwkSecurityLevel},
};
use ziggurat_ieee_802154::types::{Eui64, Key};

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
    aps: Window,
    nwk: Window,
}

// Ziggurat installs one backend for the entire process. Only a stopped
// coordinator whose storage has been released may be replaced.
static ACTIVE: Mutex<Weak<Limits>> = Mutex::new(Weak::new());
static INSTALLED: AtomicBool = AtomicBool::new(false);
struct Backend;

impl Limits {
    pub(crate) fn new(rows: &[Persisted]) -> Result<Self, Error> {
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
            local: local.ok_or("missing coordinator identity")?,
            aps: aps.ok_or("missing APS counter")?,
            nwk: nwk.ok_or("missing NWK counter")?,
        })
    }

    pub(crate) fn install(rows: &[Persisted]) -> Result<Arc<Self>, Error> {
        let limits = Arc::new(Self::new(rows)?);
        let mut active = ACTIVE.lock().unwrap();
        if active.upgrade().is_some() {
            return Err("another coordinator owns the crypto backend".into());
        }
        // install silently ignores a second provider. Check dispatch before startup.
        crypto::install(&Backend);
        let _ = crypto::aes_mmo_hash(&[]);
        if !INSTALLED.load(Ordering::Acquire) {
            return Err("crypto backend unavailable".into());
        }
        *active = Arc::downgrade(&limits);
        Ok(limits)
    }

    pub(crate) fn committed(&self, row: &Persisted) {
        match row {
            Persisted::ApsFrameCounter(n) => self.aps.end.store(*n, Ordering::Release),
            Persisted::NwkFrameCounter(n) => self.nwk.end.store(*n, Ordering::Release),
            _ => {}
        }
    }

    pub(crate) fn close(&self) {
        self.aps.end.store(0, Ordering::Release);
        self.nwk.end.store(0, Ordering::Release);
    }

    fn permits(&self, nonce: &[u8; 13], aad: &[u8]) -> bool {
        if nonce[..8] != self.local.to_bytes() {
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

impl CryptoBackend for Backend {
    fn aes128_encrypt_block(&self, key: &[u8; 16], block: &mut [u8; 16]) {
        if !INSTALLED.load(Ordering::Relaxed) {
            INSTALLED.store(true, Ordering::Release);
        }
        SoftwareBackend.aes128_encrypt_block(key, block);
    }

    fn encrypt_ccm(&self, key: &Key, nonce: &[u8; 13], aad: &[u8], payload: &mut [u8]) -> [u8; 4] {
        // Test-only peers have their own counters and run through host restarts.
        #[cfg(test)]
        if crate::tests::simulated_peer(&nonce[..8]) {
            return SoftwareBackend.encrypt_ccm(key, nonce, aad, payload);
        }
        let owner = ACTIVE.lock().unwrap().upgrade();
        if !owner
            .as_ref()
            .is_some_and(|limits| limits.permits(nonce, aad))
        {
            // There is no error return. Unwinding one Tokio task is unsafe.
            use std::io::Write;
            let _ = writeln!(
                std::io::stderr(),
                "Coordinator stopped before CCM: unreserved counter or unexpected header"
            );
            std::process::exit(78);
        }
        SoftwareBackend.encrypt_ccm(key, nonce, aad, payload)
    }
}
