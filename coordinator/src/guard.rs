//! The pinned driver allocates APS counters under its core lock. At the
//! encryption boundary use only already published limits, never wait on I/O.
mod limits;
pub(crate) use limits::Limits;

use crate::Error;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use ziggurat_driver::zigbee_stack::Persisted;
use ziggurat_driver::ziggurat_zigbee::crypto::{self, CryptoBackend, SoftwareBackend};
use ziggurat_ieee_802154::types::Key;

// Ziggurat installs one backend for the entire process. Only a stopped
// coordinator whose storage has been released may be replaced.
static ACTIVE: Mutex<Weak<Limits>> = Mutex::new(Weak::new());
static INSTALLED: AtomicBool = AtomicBool::new(false);
struct Backend;

impl Limits {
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
