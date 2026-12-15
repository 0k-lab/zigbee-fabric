//! Exercise the Rust side of the ESP-IDF radio boundary without an SDK or device.
use super::{link_ops::LINK_OPS, platform};
use core::sync::atomic::{AtomicI8, Ordering::Relaxed};
use ziggurat_ieee_802154::types::{Eui64, Nwk, PanId};
use ziggurat_phy::RadioConfig;
use ziggurat_phy_otlink::LinkOps;

static POWER: AtomicI8 = AtomicI8::new(0);
static CONFIGURED: AtomicI8 = AtomicI8::new(0);

#[unsafe(no_mangle)]
extern "C" fn ziggurat_platform_radio_set_tx_power(dbm: i8) -> i32 {
    POWER.store(dbm, Relaxed);
    0
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ziggurat_platform_radio_configure(
    config: *const platform::ZigguratRadioConfig,
) -> i32 {
    CONFIGURED.store(unsafe { (*config).tx_power_dbm }, Relaxed);
    0
}

#[test]
fn only_lab_power_reaches_the_platform() {
    // The public driver defaults to +8 dBm when the stored power is missing.
    for dbm in i8::MIN..=i8::MAX {
        if dbm != -10 {
            assert!(LINK_OPS.set_tx_power(dbm).is_err());
        }
    }
    assert_eq!(POWER.load(Relaxed), 0);
    LINK_OPS.set_tx_power(-10).unwrap();
    assert_eq!(POWER.load(Relaxed), -10);
    let mut config = RadioConfig {
        channel: 27,
        short_address: Nwk(2),
        pan_id: PanId(0x1234),
        extended_address: Eui64([1; 8]),
        promiscuous: false,
        rx_on_when_idle: true,
        frame_pending_short: Default::default(),
        frame_pending_extended: Default::default(),
    };
    assert!(LINK_OPS.configure(&config).is_err());
    assert_eq!(CONFIGURED.load(Relaxed), 0);
    config.channel = 20;
    LINK_OPS.configure(&config).unwrap();
    assert_eq!(CONFIGURED.load(Relaxed), -10);
}

#[test]
fn public_rx_stays_closed_before_enrollment() {
    // A well-formed MAC control frame normally goes to the driver. With
    // no storage owner, even that frame must stay out of the RX queues.
    let ack = [2, 0, 37];
    assert!(matches!(
        crate::ingress::check(&ack, &[], |_| {}),
        Some(crate::ingress::Frame::Pass)
    ));
    assert!(!crate::storage::receive(&ack));
    let before = ziggurat_phy_otlink::rx_total();
    let frame = [0u8; 126];
    unsafe {
        platform::ziggurat_public_radio_rx(frame.as_ptr(), 126, 20, -30, 255, 1, true);
        assert_eq!(ziggurat_phy_otlink::rx_total(), before);
        platform::ziggurat_public_radio_rx(frame.as_ptr(), 125, 20, -30, 255, 2, true);
        assert_eq!(ziggurat_phy_otlink::rx_total(), before);
    }
}

#[path = "control.rs"]
mod control;
