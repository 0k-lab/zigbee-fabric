// Modified for Zigbee Fabric by kricha in 2026.
//! SPIKE: secure ZLOE (QUIC) between two nodes over loopback, each with a fake radio.

use std::sync::Arc;
use std::time::Duration;

use ziggurat_ieee_802154::types::Eui64;
use ziggurat_phy::*;
use ziggurat_phy_zloe::{DenyList, ZloeConfig, ZloePhy};

mod common;
use common::*;

use ziggurat_phy_zloe::QuicConfig;

const NWK_KEY: [u8; 16] = [0x11; 16];

async fn secure_node(
    epan: Eui64,
    port: u16,
    eui: u8,
    nwk: u16,
    key: Option<[u8; 16]>,
) -> (ZloePhy<FakeRadio>, Arc<FakeState>) {
    let radio = Arc::new(FakeState::default());
    let phy = ZloePhy::new(
        FakeRadio(Arc::clone(&radio)),
        ZloeConfig {
            port,
            static_peers: vec![],
            mdns: true,
            interface: None,
            prefer_ipv4: false,
            mcast_port: 0,
            mcast_block_file: None,
            ipv4_only: false,
            psk_state: None,
            quic: Some(QuicConfig {
                port: port + 1,
                code_file: None,
            }),
            deny: DenyList::default(),
            backbone_link_cost: 1,
        },
    )
    .await
    .unwrap();
    phy.reconfigure(&config(eui, nwk)).await.unwrap();
    phy.set_extended_pan_id(epan);
    if let Some(key) = key {
        phy.set_network_key(&key, epan, Eui64([eui; 8]), nwk == 0)
            .unwrap();
    }
    (phy, radio)
}

/// Send until acked over QUIC (the link needs mDNS discovery plus a handshake first).
async fn send_until_acked(phy: &ZloePhy<FakeRadio>, radio: &FakeState, dst: u16) -> bool {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while tokio::time::Instant::now() < deadline {
        let before = radio.sent.lock().len();
        let result = phy.transmit(data_frame(dst, 0x0000, true)).await.unwrap();
        // Acked without touching the radio: it went over QUIC
        if result == TxResult::Acked && radio.sent.lock().len() == before {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    false
}

#[tokio::test(flavor = "multi_thread")]
async fn secure_peers_exchange_over_quic() {
    let epan = Eui64([0x51; 8]);
    let (a, radio_a) = secure_node(epan, 47301, 0xA1, 0x0000, Some(NWK_KEY)).await;
    let (b, _radio_b) = secure_node(epan, 47303, 0xB1, 0x2222, Some(NWK_KEY)).await;
    let mut rx_b = b.subscribe_rx();
    assert!(
        send_until_acked(&a, &radio_a, 0x2222).await,
        "peers: {:?}",
        a.peers()
    );
    let got = tokio::time::timeout(Duration::from_secs(1), rx_b.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&got.psdu[got.psdu.len() - 5..], b"hello");
}

#[tokio::test(flavor = "multi_thread")]
async fn other_network_key_is_refused() {
    let epan = Eui64([0x52; 8]);
    let (a, radio_a) = secure_node(epan, 47311, 0xA2, 0x0000, Some(NWK_KEY)).await;
    let (_b, _) = secure_node(epan, 47313, 0xB2, 0x3333, Some([0x22; 16])).await;
    // B is discovered as a secure peer (same epan), so only TLS can keep it out
    let found = tokio::time::Instant::now() + Duration::from_secs(10);
    while !a.peers().iter().any(|p| p.contains("b2:b2")) {
        assert!(tokio::time::Instant::now() < found, "B never discovered");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // Never acked over QUIC: TLS fails, every send falls back to the radio
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    while tokio::time::Instant::now() < deadline {
        let before = radio_a.sent.lock().len();
        a.transmit(data_frame(0x3333, 0x0000, true)).await.unwrap();
        assert_eq!(
            radio_a.sent.lock().len(),
            before + 1,
            "sent over the backbone"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

async fn coordinator_with_settings(epan: Eui64, port: u16, eui: u8) -> ZloePhy<FakeRadio> {
    let (coord, _) = secure_node(epan, port, eui, 0x0000, Some(NWK_KEY)).await;
    coord.set_netinfo_provider(Arc::new(|| Some(b"network settings".to_vec())));
    coord
}

#[tokio::test(flavor = "multi_thread")]
async fn enrollment_with_code() {
    let epan = Eui64([0x53; 8]);
    let dir = std::env::temp_dir().join(format!("zloe-enroll-{}", std::process::id()));
    let code_file = dir.with_extension("code");
    let coord = {
        let radio = Arc::new(FakeState::default());
        let phy = ZloePhy::new(
            FakeRadio(radio),
            ZloeConfig {
                port: 47321,
                static_peers: vec![],
                mdns: true,
                interface: None,
                prefer_ipv4: false,
                mcast_port: 0,
                mcast_block_file: None,
                ipv4_only: false,
                psk_state: None,
                quic: Some(QuicConfig {
                    port: 47322,
                    code_file: Some(code_file.clone()),
                }),
                deny: DenyList::default(),
                backbone_link_cost: 1,
            },
        )
        .await
        .unwrap();
        phy.reconfigure(&config(0xA3, 0x0000)).await.unwrap();
        phy.set_extended_pan_id(epan);
        phy.set_network_key(&NWK_KEY, epan, Eui64([0xA3; 8]), true)
            .unwrap();
        phy.set_netinfo_provider(Arc::new(|| Some(b"network settings".to_vec())));
        phy
    };
    let code = std::fs::read_to_string(&code_file).unwrap();
    // Satellite: no network key yet
    let (sat, _) = secure_node(epan, 47323, 0xB3, 0x4444, None).await;

    let wrong = sat
        .enroll(
            Some(epan),
            "AAAAAAAAAAAAAAAAAAAAAAAAAA",
            Duration::from_secs(10),
        )
        .await;
    assert!(wrong.is_err(), "wrong code accepted");
    let settings = sat
        .enroll(Some(epan), code.trim(), Duration::from_secs(10))
        .await
        .unwrap();
    assert_eq!(settings, b"network settings");
    // One use
    assert!(
        sat.enroll(Some(epan), code.trim(), Duration::from_secs(5))
            .await
            .is_err()
    );
    drop(coord);
}

#[tokio::test(flavor = "multi_thread")]
async fn auto_enrollment_only_while_pairing() {
    let epan = Eui64([0x54; 8]);
    let coord = coordinator_with_settings(epan, 47331, 0xA4).await;
    let pairing = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = Arc::clone(&pairing);
    coord.set_pairing_open(Arc::new(move || {
        flag.load(std::sync::atomic::Ordering::Relaxed)
    }));
    let (sat, _) = secure_node(epan, 47333, 0xB4, 0x5555, None).await;

    assert!(
        sat.enroll(Some(epan), "", Duration::from_secs(10))
            .await
            .is_err(),
        "closed"
    );
    pairing.store(true, std::sync::atomic::Ordering::Relaxed);
    let settings = sat
        .enroll(Some(epan), "", Duration::from_secs(10))
        .await
        .unwrap();
    assert_eq!(settings, b"network settings");
}
