//! Experimental ESP32-S3 AP for an already enrolled SLZB U.
#![no_std]

#[cfg(not(all(feature = "esp-idf", feature = "zloe")))]
compile_error!("the ESP probe requires ESP-IDF peer, frame and radio checks");

extern crate alloc;
#[cfg(not(target_os = "none"))]
extern crate std;

#[cfg(target_os = "none")]
mod entry;
mod guard;
#[path = "../../../coordinator/src/store/ingress.rs"]
mod ingress;
#[path = "../../../crates/ziggurat-ot/src/recovery.rs"]
mod recovery;
#[path = "../../../coordinator/src/store/row_codec.rs"]
mod row_codec;
mod storage;

use alloc::sync::Arc;
use ziggurat_driver::runtime::{EmbassyRuntime, EmbassySpawner};
use ziggurat_driver::zigbee_stack::Nvram;
use ziggurat_driver::ziggurat::Ziggurat;
use ziggurat_driver::ziggurat_zigbee::zcl::application::Application;
use ziggurat_phy_otlink::OtLinkPhy;

#[path = "../../../crates/ziggurat-ot/src/link_ops.rs"]
mod link_ops;
#[allow(dead_code)]
#[path = "../../../crates/ziggurat-ot/src/platform.rs"]
mod platform;
#[path = "../../../coordinator/src/store/router_rows.rs"]
mod router_rows;
#[path = "../../../crates/ziggurat-ot/src/zloe.rs"]
pub mod zloe;

pub fn radio() -> zloe::ZloePhy<OtLinkPhy> {
    zloe::ZloePhy::new(OtLinkPhy::new(&link_ops::LINK_OPS))
}

// The caller must supply durable storage. VirtualNvram forgets the network at reset.
pub fn router<N: Nvram + 'static>(
    spawner: EmbassySpawner,
    storage: N,
) -> Ziggurat<zloe::ZloePhy<OtLinkPhy>, EmbassyRuntime, N> {
    Ziggurat::new(Arc::new(radio()), spawner, Application::default, |_| {
        storage
    })
}

#[cfg(test)]
mod tests;

use ziggurat_ieee_802154::types::Eui64;

/// Decode a stopped AP's private NVS payload. Both identities must come
/// from outside the snapshot. No state is committed or radio started.
pub fn import_v1(
    bytes: &[u8],
    hardware: Eui64,
    coordinator: Eui64,
) -> Result<router_rows::Restored, &'static str> {
    if bytes.len() > fabric_wire::MAX_SNAPSHOT {
        return Err("oversized AP snapshot");
    }
    let snapshot: fabric_wire::RouterSnapshot =
        fabric_wire::parse(bytes).ok_or("invalid AP snapshot")?;
    if snapshot.config.state.ieee_address != hardware
        || fabric_wire::encode_router_snapshot(&snapshot).as_deref() != Some(bytes)
    {
        return Err("wrong radio or noncanonical AP snapshot");
    }
    router_rows::restore(&snapshot, coordinator)
}

#[cfg(test)]
mod import_tests {
    use super::*;
    use ziggurat_driver::zigbee_stack::Persisted;

    #[test]
    fn imports_counter_floors_without_starting_the_radio() {
        let mut s = router_rows::fixture();
        let tc = Eui64([1; 8]);
        let radio = s.config.state.ieee_address;
        s.config.state.network_key_tx_counter = 8000;
        s.config.state.aps_frame_counter = 4000;
        s.replay.push(fabric_wire::NwkReplayEntry {
            sender: tc,
            frame_counter: 123,
        });
        let mut bytes = fabric_wire::encode_router_snapshot(&s).unwrap();
        let saved = import_v1(&bytes, radio, tc).unwrap();
        assert_eq!(saved.replay.get(&tc), Some(&123));
        assert!(saved
            .rows
            .iter()
            .any(|r| matches!(r, Persisted::NwkFrameCounter(8000))));
        assert!(saved
            .rows
            .iter()
            .any(|r| matches!(r, Persisted::ApsFrameCounter(4000))));
        assert!(import_v1(&bytes, tc, radio).is_err());
        assert!(import_v1(&bytes, radio, radio).is_err());
        bytes.push(0);
        assert!(import_v1(&bytes, radio, tc).is_err());
    }
}
