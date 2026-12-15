//! One owner per boot. The OpenThread task invokes these callbacks outside
//! interrupts. Never perform NVS operations while holding this lock.
#[path = "../../../coordinator/src/guard/limits.rs"]
mod limits;

use core::sync::atomic::{AtomicBool, Ordering};
use limits::Limits;
use ziggurat_driver::sync::Mutex;
use ziggurat_driver::zigbee_stack::Persisted;
use ziggurat_driver::ziggurat_zigbee::crypto::{self, CryptoBackend, SoftwareBackend};
use ziggurat_ieee_802154::types::Key;

static ACTIVE: Mutex<Option<Limits>> = Mutex::new(None);
static INSTALLED: AtomicBool = AtomicBool::new(false);
struct Backend;

pub(crate) fn install(rows: &[Persisted]) -> Result<(), &'static str> {
    let limits = Limits::new(rows)?;
    let mut active = ACTIVE.lock();
    if active.is_some() {
        return Err("transmitter already installed");
    }
    // install silently ignores a second provider. Verify actual dispatch.
    crypto::install(&Backend);
    let _ = crypto::aes_mmo_hash(&[]);
    if !INSTALLED.load(Ordering::Acquire) {
        return Err("crypto backend unavailable");
    }
    *active = Some(limits);
    Ok(())
}

pub(crate) fn committed(row: &Persisted) {
    if let Some(active) = ACTIVE.lock().as_ref() {
        active.committed(row);
    }
}

pub(crate) fn close() {
    if let Some(active) = ACTIVE.lock().as_ref() {
        active.close();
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
        let allowed = ACTIVE
            .lock()
            .as_ref()
            .is_some_and(|l| l.permits(nonce, aad));
        // CCM has no error return. The firmware panic handler must stop the MCU.
        assert!(allowed, "AP stopped before CCM");
        SoftwareBackend.encrypt_ccm(key, nonce, aad, payload)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use alloc::vec;
    use std::{env, panic, process::Command};
    use ziggurat_ieee_802154::types::Eui64;

    const LOCAL: Eui64 = Eui64([6; 8]);

    fn encrypt(nwk: bool, counter: u32, local: Eui64) -> bool {
        // Secured short-address NWK data or APS link-key command.
        let mut aad = if nwk {
            vec![8, 2, 0, 0, 2, 0, 15, 4, 0x2d]
        } else {
            vec![0x21, 1, 0x25]
        };
        let mut nonce = [0; 13];
        nonce[12] = *aad.last().unwrap();
        nonce[..8].copy_from_slice(&local.to_bytes());
        nonce[8..12].copy_from_slice(&counter.to_le_bytes());
        aad.extend_from_slice(&nonce[8..12]);
        aad.extend_from_slice(&nonce[..8]);
        if nwk {
            aad.push(0);
        }
        match panic::catch_unwind(|| {
            let mut payload = [2, 4, 6];
            let key = Key([7; 16]);
            let tag = crypto::encrypt_ccm(&key, &nonce, &aad, &mut payload);
            crypto::decrypt_ccm(&key, &nonce, &aad, &mut payload, &tag).unwrap();
            assert_eq!(payload, [2, 4, 6]);
        }) {
            Ok(()) => true,
            Err(reason) if reason.downcast_ref::<&str>() == Some(&"AP stopped before CCM") => false,
            Err(reason) => panic::resume_unwind(reason),
        }
    }

    #[test]
    fn guard_verifies_dispatch_and_leases() {
        // Ziggurat installs a global backend once. Isolate each boot.
        const MODE: &str = "FABRIC_ESP_GUARD_TEST";
        let Ok(mode) = env::var(MODE) else {
            for mode in ["occupied", "normal"] {
                let output = Command::new(env::current_exe().unwrap())
                    .args([
                        "--exact",
                        "guard::tests::guard_verifies_dispatch_and_leases",
                    ])
                    .env(MODE, mode)
                    .output()
                    .unwrap();
                let log = std::string::String::from_utf8_lossy(&output.stdout);
                assert!(output.status.success() && log.contains("1 passed"), "{log}");
            }
            return;
        };
        let rows = [
            Persisted::IeeeAddress(LOCAL),
            Persisted::NwkFrameCounter(8000),
            Persisted::ApsFrameCounter(4000),
        ];
        if mode == "occupied" {
            crypto::install(&SoftwareBackend);
            assert!(install(&rows).is_err());
            return;
        }
        assert!(install(&rows[..2]).is_err());
        install(&rows).unwrap();
        assert!(install(&rows).is_err());
        assert!(!encrypt(false, 4001, LOCAL));
        committed(&Persisted::NwkFrameCounter(12096));
        assert!(!encrypt(false, 4001, LOCAL));
        committed(&Persisted::ApsFrameCounter(8096));
        for (nwk, boot) in [(true, 8000), (false, 4000)] {
            assert!(!encrypt(nwk, boot, LOCAL));
            assert!(!encrypt(nwk, boot + 1, Eui64([7; 8])));
            assert!(encrypt(nwk, boot + 1, LOCAL));
            assert!(encrypt(nwk, boot + 4095, LOCAL));
            assert!(!encrypt(nwk, boot + 4096, LOCAL));
        }
        committed(&Persisted::ApsFrameCounter(12192));
        assert!(encrypt(false, 8096, LOCAL));
        close();
        committed(&Persisted::NwkFrameCounter(16192));
        assert!(!encrypt(true, 12096, LOCAL));
        assert!(!encrypt(false, 8097, LOCAL));
        assert!(install(&rows).is_err());
    }
}
