//! A known sleepy child wakes up without the new network key. Only the
//! remote TC has the child's individual link key. Joining remains closed.
use super::*;
use ziggurat_driver::ziggurat_zigbee::{
    aps::frame::{
        ApsCommandFrameCommand, ApsStandardKeyType, ApsTransportKeyDescriptor,
        EncryptedApsCommandFrame,
    },
    crypto::key_transport_key,
    nwk::frame::*,
};
use ziggurat_ieee_802154::{Ieee802154Frame, Psdu, types::Key};
use ziggurat_phy::{RadioConfig, TxFrame, TxResult};

pub(super) const CHILD: Eui64 = Eui64([0xa1; 8]);
pub(super) const AP_TCLK: Key = Key([0x82; 16]);
pub(super) const TCLK: Key = Key([0x47; 16]);
pub(super) const ADDRESS: Nwk = Nwk(0x4567);

pub(super) async fn recover(
    medium: &SimMedium,
    parent: &SimRadio,
    pan: &fabric_wire::NetworkState,
    tc: &Node<Host>,
) {
    let radio = medium.radio();
    medium.connect(parent, &radio);
    radio
        .reconfigure(&RadioConfig {
            channel: pan.channel,
            short_address: ADDRESS,
            extended_address: CHILD,
            pan_id: pan.pan_id,
            promiscuous: false,
            rx_on_when_idle: false,
            frame_pending_short: vec![],
            frame_pending_extended: vec![],
        })
        .await
        .unwrap();
    let mut rx = radio.subscribe_rx();
    // Short addresses with PAN compression and a MAC acknowledgement.
    let tx = |kind: u8, seq: u8, payload: &[u8]| {
        let mut psdu = vec![kind, 0x88, seq];
        psdu.extend_from_slice(&pan.pan_id.0.to_le_bytes());
        psdu.extend_from_slice(&pan.nwk_address.0.to_le_bytes());
        psdu.extend_from_slice(&ADDRESS.0.to_le_bytes());
        psdu.extend_from_slice(payload);
        TxFrame {
            psdu: Psdu::from_slice(&psdu).unwrap(),
            channel: None,
            csma_ca: true,
            max_frame_retries: 3,
            max_csma_backoffs: 4,
            security_processed: true,
            tx_at: None,
        }
    };
    let mut events = tc.notifications();
    let stale = report(&Key([0x99; 16]), pan.network_key_seq.wrapping_sub(1), 7);
    assert_eq!(
        radio.transmit(tx(0x61, 0, &stale)).await.unwrap(),
        TxResult::Acked
    );

    // Unsecured NWK command, extended source, radius 1. Rejoin Request
    // 0x06 with Allocate Address and receiver off while idle.
    let mut request = vec![0x09, 0x10];
    request.extend_from_slice(&pan.nwk_address.0.to_le_bytes());
    request.extend_from_slice(&ADDRESS.0.to_le_bytes());
    request.extend_from_slice(&[1, 1]);
    request.extend_from_slice(&CHILD.0);
    request.extend_from_slice(&[6, 0x80]);
    assert_eq!(
        radio.transmit(tx(0x61, 1, &request)).await.unwrap(),
        TxResult::Acked
    );

    let mut key = None;
    let mut polls = 0;
    let mut tick = tokio::time::interval(Duration::from_millis(50));
    for response in 0..2 {
        timeout(Duration::from_secs(3), async {
            loop {
                // A source-match update can still refer to the preceding
                // poll. Retry a lost response with a new MAC sequence.
                let raw = tokio::select! {
                    raw = rx.recv() => raw.unwrap(),
                    _ = tick.tick() => {
                        if parent.frame_pending_for(CHILD) {
                            polls += 1;
                            assert_eq!(
                                radio.transmit(tx(0x63, 1 + polls, &[4])).await.unwrap(),
                                TxResult::Acked
                            );
                        }
                        continue;
                    }
                };
                let Ieee802154Frame::Data(data) =
                    Ieee802154Frame::from_bytes_without_fcs(&raw.psdu).unwrap()
                else {
                    continue;
                };
                let packet = EncryptedNwkFrame::from_bytes(data.payload).unwrap();
                if packet.nwk_header.destination != ADDRESS {
                    continue;
                }
                assert_eq!(packet.nwk_header.source, pan.nwk_address);
                assert!(packet.aux_header.is_none());
                if response == 0 {
                    assert_eq!(packet.nwk_header.destination_ieee, Some(CHILD));
                    let [7, lo, hi, 0] = packet.ciphertext else {
                        panic!("expected successful rejoin response")
                    };
                    assert_eq!(Nwk(u16::from_le_bytes([*lo, *hi])), ADDRESS);
                } else {
                    let frame = EncryptedApsCommandFrame::from_bytes(packet.ciphertext).unwrap();
                    let source = tc.stack().unwrap().state.ieee_address;
                    assert_eq!(frame.aux_header.extended_source, Some(source));
                    for other in [WELL_KNOWN_LINK_KEY, AP_TCLK] {
                        assert!(frame.decrypt(&key_transport_key(&other)).is_err());
                    }
                    let cmd = frame.decrypt(&key_transport_key(&TCLK)).unwrap();
                    let ApsCommandFrameCommand::TransportKey(t) = cmd.command else {
                        panic!("missing transport key")
                    };
                    assert_eq!(t.standard_key_type, ApsStandardKeyType::StandardNetworkKey);
                    let ApsTransportKeyDescriptor::NetworkKey(d) = t.key_descriptor else {
                        panic!("missing network key")
                    };
                    assert_eq!(d.destination_address, CHILD);
                    assert_eq!(d.source_address, source);
                    assert_eq!(d.sequence_number, pan.network_key_seq);
                    assert!(d.key == pan.network_key);
                    key = Some(d.key);
                }
                break;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("missing frame {response} after {polls} polls"));
    }
    assert!(polls >= 2);
    let fresh = report(&key.unwrap(), pan.network_key_seq, 8);
    assert_eq!(
        radio.transmit(tx(0x61, polls + 2, &fresh)).await.unwrap(),
        TxResult::Acked
    );
    timeout(Duration::from_secs(3), async {
        loop {
            if let ZigbeeNotification::ReceivedApsCommand { source, data, .. } = events.recv().await
                && source == ADDRESS
            {
                assert_eq!(data, on_off_report(8), "stale report accepted");
                break;
            }
        }
    })
    .await
    .expect("no authenticated report after TC rejoin");
    eprintln!("sleepy TC rejoin recovered after {polls} polls and delivered a new-key report");
}

// Server-to-client Report Attributes, OnOff attribute 0, boolean true.
fn on_off_report(tag: u8) -> [u8; 7] {
    [0x18, tag, 0x0a, 0, 0, 0x10, 1]
}

// Secured NWK data to address zero. Extended source, end-device initiator,
// network-key auxiliary header with extended nonce, unicast APS payload.
fn report(key: &Key, seq: u8, tag: u8) -> Vec<u8> {
    let mut header = vec![0x08, 0x32, 0, 0];
    header.extend_from_slice(&ADDRESS.0.to_le_bytes());
    header.extend_from_slice(&[15, tag]);
    header.extend_from_slice(&CHILD.0);
    header.extend_from_slice(&[0x28, tag, 0, 0, 0]);
    header.extend_from_slice(&CHILD.0);
    header.push(seq);
    let parsed = EncryptedNwkFrame::from_bytes(&header).unwrap();
    let mut aps = vec![0, 1, 6, 0, 4, 1, 1, tag];
    aps.extend_from_slice(&on_off_report(tag));
    NwkFrame {
        nwk_header: parsed.nwk_header,
        aux_header: parsed.aux_header,
        payload: NwkPayload::Opaque(Nsdu::from_slice(&aps).unwrap()),
    }
    .encrypt(key)
    .to_vec()
}
