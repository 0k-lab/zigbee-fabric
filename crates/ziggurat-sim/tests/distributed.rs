// Modified for Zigbee Fabric by kricha in 2026.
//! Phase 1 software-only acceptance harness: full Ziggurat stacks use the real ZLOE
//! UDP path while sleepy and full-function actors associate on local RF.
//! Phase 2.2 observes the encrypted datagrams at a loopback partition point.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write;
use std::net::{SocketAddr, UdpSocket};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio::time::{sleep, timeout};
use ziggurat_driver::runtime::{TokioRuntime, TokioSpawner};
use ziggurat_driver::zigbee_stack::{
    ApsAck, DeliveryError, HostRoute, NetworkConfig, NwkDeviceType, RouteDirective, SendHandle,
    Tunables, TxPriority, WELL_KNOWN_LINK_KEY, ZigbeeNotification, ZigbeeStack,
};
use ziggurat_ieee_802154::commands::{
    AssociationRequestDeviceType, AssociationRequestPowerSource,
    Ieee802154AssociationRequestCommand, Ieee802154DataRequestCommand,
};
use ziggurat_ieee_802154::types::{Eui64, Key, Nwk, PanId};
use ziggurat_ieee_802154::{
    Ieee802154Address, Ieee802154AddressingMode, Ieee802154AssociationStatus,
    Ieee802154CommandFrame, Ieee802154CommandPayload, Ieee802154Frame, Ieee802154FrameControl,
    Ieee802154FrameHeader, Ieee802154FrameType, Ieee802154FrameVersion,
};
use ziggurat_phy::{RadioConfig, RadioPhy, Receiver, TxFrame};
use ziggurat_phy_zloe::{DenyList, ZloeConfig, ZloePhy};
use ziggurat_protocol as protocol;
use ziggurat_sim::{SimMedium, SimRadio};
use ziggurat_zigbee::aps::frame::{
    ApsFrame, ApsStandardKeyType, ApsTransportKeyDescriptor, parse_aps_frame,
};
use ziggurat_zigbee::crypto::key_transport_key;
use ziggurat_zigbee::nwk::frame::EncryptedNwkFrame;
use ziggurat_zigbee::zcl::application::Application;

const CHANNEL: u8 = 25;
const PAN_ID: PanId = PanId(0x1234);
const EXTENDED_PAN_ID: Eui64 = Eui64([0xAA; 8]);
const NETWORK_KEY: Key = Key([0x55; 16]);
// Exercise the last sequence before rollover. A hardcoded zero must fail.
const KEY_SEQUENCE: u8 = u8::MAX;
const CHILD_EUI64: Eui64 = Eui64([0xC1; 8]);

type Child = ZigbeeStack<SimRadio, TokioRuntime>;
type Stack = ZigbeeStack<ZloePhy<SimRadio>, TokioRuntime>;

fn reserve_udp_port() -> u16 {
    UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn zloe_config(port: u16, peers: &[u16]) -> ZloeConfig {
    ZloeConfig {
        port,
        static_peers: peers
            .iter()
            .map(|peer| SocketAddr::from(([127, 0, 0, 1], *peer)))
            .collect(),
        mdns: false,
        interface: None,
        prefer_ipv4: true,
        mcast_port: 0,
        mcast_block_file: None,
        ipv4_only: true,
        psk_state: None,
        quic: None,
        deny: DenyList::default(),
        backbone_link_cost: 1,
    }
}

fn network_config(role: NwkDeviceType, nwk: Nwk, ieee: Eui64) -> NetworkConfig {
    NetworkConfig {
        role,
        channel: CHANNEL,
        update_id: 0,
        pan_id: PAN_ID,
        extended_pan_id: EXTENDED_PAN_ID,
        network_address: nwk,
        ieee_address: ieee,
        network_key: NETWORK_KEY.clone(),
        network_key_seq_number: KEY_SEQUENCE,
        network_key_tx_counter: 0x1000,
        tc_link_key: WELL_KNOWN_LINK_KEY.clone(),
        tclk_seed: None,
        tx_power: 0,
        concentrator: role == NwkDeviceType::Coordinator,
        depth: u8::from(role != NwkDeviceType::Coordinator),
    }
}

fn fast_tunables() -> Tunables {
    let tunables = Tunables::default();
    // A router is a new child for two link-status periods. Leave room for
    // the Update Device and Tunnel flights (up to 350 ms each over ZLS2).
    // This still accelerates the normal 15 s cadence by a factor of 37.5.
    tunables
        .set("link_status_period", 400_000)
        .expect("valid microsecond duration");
    // The default 1 s jitter exceeds the shortened 400 ms test period,
    // turning the periodic task into a stream of immediate broadcasts.
    tunables
        .set("link_status_jitter", 10_000)
        .expect("valid microsecond duration");
    tunables
}

async fn start_node(
    radio: SimRadio,
    port: u16,
    peers: &[u16],
    config: NetworkConfig,
) -> Arc<Stack> {
    let phy = Arc::new(ZloePhy::new(radio, zloe_config(port, peers)).await.unwrap());
    start_stack(phy, config).await
}

async fn start_stack(phy: Arc<ZloePhy<SimRadio>>, config: NetworkConfig) -> Arc<Stack> {
    start_with_tunables(phy, config, fast_tunables()).await
}

async fn start_with_tunables(
    phy: Arc<ZloePhy<SimRadio>>,
    config: NetworkConfig,
    tunables: Tunables,
) -> Arc<Stack> {
    phy.set_extended_pan_id(EXTENDED_PAN_ID);
    let stack = ZigbeeStack::new(
        phy,
        config,
        Application::default(),
        tunables,
        TokioSpawner::default(),
    );
    stack.start_network().await.unwrap();
    stack.spawn_tracked(|stack| async move { stack.run().await });
    stack
}

fn raw_tx(frame: Ieee802154Frame) -> TxFrame {
    TxFrame {
        psdu: frame.to_bytes_without_fcs(),
        channel: None,
        csma_ca: true,
        max_frame_retries: 3,
        max_csma_backoffs: 4,
        security_processed: true,
        tx_at: None,
    }
}

fn data_tx(destination: Nwk, source: Nwk, payload: &[u8]) -> TxFrame {
    let fcf: u16 = 0x0001 | (1 << 5) | (1 << 6) | (2 << 10) | (2 << 14);
    let mut psdu = fcf.to_le_bytes().to_vec();
    psdu.push(7);
    psdu.extend_from_slice(&PAN_ID.0.to_le_bytes());
    psdu.extend_from_slice(&destination.0.to_le_bytes());
    psdu.extend_from_slice(&source.0.to_le_bytes());
    psdu.extend_from_slice(payload);
    TxFrame {
        psdu: ziggurat_ieee_802154::Psdu::from_slice(&psdu).unwrap(),
        channel: None,
        csma_ca: true,
        max_frame_retries: 3,
        max_csma_backoffs: 4,
        security_processed: true,
        tx_at: None,
    }
}

fn command_header(
    sequence: u8,
    destination: Ieee802154Address,
    source: Ieee802154Address,
    source_pan: Option<PanId>,
) -> Ieee802154FrameHeader {
    Ieee802154FrameHeader {
        frame_control: Ieee802154FrameControl {
            frame_type: Ieee802154FrameType::Command,
            security_enabled: false,
            frame_pending: false,
            ack_request: true,
            pan_id_compression: source_pan.is_none(),
            reserved1: false,
            sequence_number_suppression: false,
            information_elements_present: false,
            dest_addr_mode: match destination {
                Ieee802154Address::Nwk(_) => Ieee802154AddressingMode::Short,
                Ieee802154Address::Eui64(_) => Ieee802154AddressingMode::Long,
            },
            frame_version: Ieee802154FrameVersion::Ieee2003,
            src_addr_mode: match source {
                Ieee802154Address::Nwk(_) => Ieee802154AddressingMode::Short,
                Ieee802154Address::Eui64(_) => Ieee802154AddressingMode::Long,
            },
        },
        sequence_number: Some(sequence),
        dest_pan_id: Some(PAN_ID),
        dest_address: Some(destination),
        src_pan_id: source_pan,
        src_address: Some(source),
    }
}

fn association_request(
    parent: Nwk,
    child_eui: Eui64,
    device_type: AssociationRequestDeviceType,
) -> TxFrame {
    let router = device_type == AssociationRequestDeviceType::FullFunctionDevice;
    raw_tx(Ieee802154Frame::Command(Ieee802154CommandFrame {
        header: command_header(
            1,
            Ieee802154Address::Nwk(parent),
            Ieee802154Address::Eui64(child_eui),
            Some(PanId(0xFFFF)),
        ),
        command_payload: Ieee802154CommandPayload::AssociationRequest(
            Ieee802154AssociationRequestCommand {
                alternate_pan_coordinator: false,
                device_type,
                power_source: if router {
                    AssociationRequestPowerSource::MainsPower
                } else {
                    AssociationRequestPowerSource::BatteryPower
                },
                receive_on_when_idle: router,
                reserved1: 0,
                security_capable: true,
                allocate_address: true,
            },
        ),
        fcs: 0,
    }))
}

fn poll(parent: Nwk, source: Ieee802154Address, sequence: u8) -> TxFrame {
    raw_tx(Ieee802154Frame::Command(Ieee802154CommandFrame {
        header: command_header(sequence, Ieee802154Address::Nwk(parent), source, None),
        command_payload: Ieee802154CommandPayload::DataRequest(Ieee802154DataRequestCommand),
        fcs: 0,
    }))
}

async fn next_frame(rx: &mut impl Receiver<ziggurat_phy::RxFrame>) -> ziggurat_phy::RxFrame {
    timeout(Duration::from_secs(2), rx.recv())
        .await
        .expect("simulated frame timeout")
        .expect("simulated radio closed")
}

async fn wait_for_join(stack: &Stack, expected_parent: Nwk, child_eui: Eui64) -> Nwk {
    timeout(Duration::from_secs(3), async {
        loop {
            for event in stack.next_notifications().await {
                if let ZigbeeNotification::DeviceJoined {
                    ieee, nwk, parent, ..
                } = event
                    && ieee == child_eui
                {
                    assert_eq!(parent, expected_parent);
                    return nwk;
                }
            }
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "node {:?} did not see {child_eui:?} via {expected_parent:?}",
            stack.state.network_address
        )
    })
}

async fn wait_for_payload<P: RadioPhy>(
    stack: &ZigbeeStack<P, TokioRuntime>,
    expected_source: Nwk,
    expected: &[u8],
) {
    timeout(Duration::from_secs(5), async {
        loop {
            for event in stack.next_notifications().await {
                if let ZigbeeNotification::ReceivedApsCommand { source, data, .. } = &event
                    && *source == expected_source
                    && data == expected
                {
                    return;
                }
            }
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "application payload did not arrive: {}",
            String::from_utf8_lossy(expected)
        )
    });
}

async fn count_payload<P: RadioPhy>(
    stack: &ZigbeeStack<P, TokioRuntime>,
    expected: &[u8],
) -> usize {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
    let mut count = 0;
    while tokio::time::Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let Ok(events) = timeout(remaining, stack.next_notifications()).await else {
            break;
        };
        count += events
            .iter()
            .filter(|event| {
                matches!(
                    event,
                    ZigbeeNotification::ReceivedApsCommand { data, .. } if data == expected
                )
            })
            .count();
    }
    count
}

async fn poll_pending(
    parent: &Stack,
    child: &SimRadio,
    child_eui: Eui64,
    source: Ieee802154Address,
    sequence: u8,
    step: &str,
) {
    timeout(Duration::from_secs(2), async {
        while !parent.radio.inner().frame_pending_for(child_eui) {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("missing source match for {step}"));
    assert_eq!(
        child
            .transmit(poll(parent.state.network_address, source, sequence))
            .await
            .unwrap(),
        ziggurat_phy::TxResult::Acked
    );
}

async fn wait_for_permit(ap: &Stack) {
    timeout(Duration::from_secs(4), async {
        while ap.state.core.lock().permitting_joins_until.is_none() {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("missing coordinator permit-join broadcast");
}

async fn join_child(
    coordinator: &Stack,
    satellite_a: &Stack,
    child_radio: SimRadio,
    child_eui: Eui64,
    device_type: AssociationRequestDeviceType,
) -> Arc<Child> {
    // Update Device and the key tunnel need a path in both directions.
    // One timer tick cannot guarantee both routers have exchanged costs.
    let ready = |a: &Stack, b: &Stack| {
        a.state
            .core
            .lock()
            .nib
            .neighbors
            .link(b.state.network_address)
            .is_some_and(|link| {
                link.eui64 == b.state.ieee_address
                    && link.incoming_cost > 0
                    && link.outgoing_cost > 0
            })
    };
    timeout(3 * coordinator.tunables.link_status_period(), async {
        while !ready(coordinator, satellite_a) || !ready(satellite_a, coordinator) {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("no bidirectional link before permitting joins");
    coordinator.permit_joins(30, false);
    wait_for_permit(satellite_a).await;
    let child = associate(
        satellite_a,
        child_radio,
        child_eui,
        device_type,
        fast_tunables(),
    )
    .await;
    assert_eq!(
        wait_for_join(coordinator, satellite_a.state.network_address, child_eui).await,
        child.state.network_address
    );
    child
}

async fn associate(
    satellite_a: &Stack,
    child_radio: SimRadio,
    child_eui: Eui64,
    device_type: AssociationRequestDeviceType,
    tunables: Tunables,
) -> Arc<Child> {
    let router = device_type == AssociationRequestDeviceType::FullFunctionDevice;

    child_radio
        .reconfigure(&RadioConfig {
            channel: CHANNEL,
            tx_power: 0,
            short_address: Nwk(0xFFFF),
            extended_address: child_eui,
            pan_id: PAN_ID,
            promiscuous: false,
            rx_on_when_idle: router,
            frame_pending_short: Vec::new(),
            frame_pending_extended: Vec::new(),
        })
        .await
        .unwrap();
    let mut child_rx = child_radio.subscribe_rx();

    assert_eq!(
        child_radio
            .transmit(association_request(
                satellite_a.state.network_address,
                child_eui,
                device_type
            ))
            .await
            .unwrap(),
        ziggurat_phy::TxResult::Acked
    );
    poll_pending(
        satellite_a,
        &child_radio,
        child_eui,
        Ieee802154Address::Eui64(child_eui),
        2,
        "association response",
    )
    .await;

    let response = timeout(Duration::from_secs(2), async {
        loop {
            let raw = next_frame(&mut child_rx).await;
            let frame = Ieee802154Frame::from_bytes_without_fcs(&raw.psdu).unwrap();
            if let Ieee802154Frame::Command(command) = frame
                && let Ieee802154CommandPayload::AssociationResponse(response) =
                    command.command_payload
            {
                return response;
            }
        }
    })
    .await
    .expect("association response timeout");
    assert_eq!(
        response.association_status,
        Ieee802154AssociationStatus::AssociationSuccessful
    );
    let child_nwk = response.short_address;
    child_radio
        .reconfigure(&RadioConfig {
            channel: CHANNEL,
            tx_power: 0,
            short_address: child_nwk,
            extended_address: child_eui,
            pan_id: PAN_ID,
            promiscuous: false,
            rx_on_when_idle: router,
            frame_pending_short: Vec::new(),
            frame_pending_extended: Vec::new(),
        })
        .await
        .unwrap();

    // A sleepy child may have to poll more than once before the key arrives.
    let key_raw = timeout(Duration::from_secs(2), async {
        let polling = poll_while_pending(satellite_a, &child_radio, child_eui, child_nwk, 2);
        tokio::pin!(polling);
        loop {
            let raw = tokio::select! {
                raw = next_frame(&mut child_rx) => raw,
                () = &mut polling, if !router => unreachable!(),
            };
            let frame = Ieee802154Frame::from_bytes_without_fcs(&raw.psdu).unwrap();
            if let Ieee802154Frame::Data(data) = frame
                && let Ok(nwk) = EncryptedNwkFrame::from_bytes(data.payload)
                && nwk.nwk_header.destination == child_nwk
            {
                return raw;
            }
        }
    })
    .await
    .expect("tunneled key timeout");
    let key_frame = Ieee802154Frame::from_bytes_without_fcs(&key_raw.psdu).unwrap();
    let Ieee802154Frame::Data(data) = key_frame else {
        unreachable!();
    };
    let nwk = EncryptedNwkFrame::from_bytes(data.payload).unwrap();
    assert!(
        nwk.aux_header.is_none(),
        "network key transport is NWK-unsecured"
    );
    let ApsFrame::EncryptedCommand(encrypted) = parse_aps_frame(nwk.ciphertext).unwrap() else {
        panic!("expected APS-encrypted Transport-Key");
    };
    let command = encrypted
        .decrypt(&key_transport_key(&WELL_KNOWN_LINK_KEY))
        .unwrap();
    let ziggurat_zigbee::aps::frame::ApsCommandFrameCommand::TransportKey(transport) =
        command.command
    else {
        panic!("expected Transport-Key command");
    };
    assert_eq!(
        transport.standard_key_type,
        ApsStandardKeyType::StandardNetworkKey
    );
    let ApsTransportKeyDescriptor::NetworkKey(descriptor) = transport.key_descriptor else {
        panic!("expected network key descriptor");
    };
    assert_eq!(descriptor.key, NETWORK_KEY);
    assert_eq!(descriptor.sequence_number, KEY_SEQUENCE);
    assert_eq!(descriptor.destination_address, child_eui);

    // Hand the joined identity to a complete stack. Association and key
    // transport above were performed by the standards-speaking actor; all
    // subsequent NWK/APS security and routing use production stack paths.
    let child = ZigbeeStack::new(
        Arc::new(child_radio),
        network_config(
            if router {
                NwkDeviceType::Router
            } else {
                NwkDeviceType::EndDevice
            },
            child_nwk,
            child_eui,
        ),
        Application::default(),
        // Router children advertise at the cadence the AP uses for aging.
        tunables,
        TokioSpawner::default(),
    );
    child.start_network().await.unwrap();
    child.spawn_tracked(|stack| async move { stack.run().await });
    sleep(Duration::from_millis(500)).await;

    if !router {
        assert!(
            protocol::child_entries(satellite_a)
                .iter()
                .any(|e| e.ieee == child_eui && e.nwk == child_nwk && !e.flags.rx_on_when_idle)
        );
    }
    child
}

fn send_downlink(coordinator: &Stack, child: &Child, downlink: &[u8]) -> SendHandle {
    let (sent, _) = coordinator
        .send_aps_unicast(
            child.state.network_address,
            0x0104,
            0x0006,
            1,
            1,
            ApsAck::None,
            None,
            0,
            downlink.to_vec(),
            None,
            child.state.role == NwkDeviceType::EndDevice,
            TxPriority::UserNormal,
            RouteDirective::StackDecides,
        )
        .unwrap();
    sent
}

async fn send_uplink(satellite_a: &Stack, child: &Child, sequence: u8) -> Vec<u8> {
    // HA On/Off attribute report, usable by the real adapter.
    let uplink = vec![0x18, sequence, 10, 0, 0, 16, 1];
    let (sent, _) = child
        .send_aps_unicast(
            Nwk(0x0000),
            0x0104,
            0x0006,
            1,
            1,
            ApsAck::None,
            None,
            0,
            uplink.clone(),
            None,
            false,
            TxPriority::UserNormal,
            RouteDirective::Force(HostRoute::NextHop(satellite_a.state.network_address)),
        )
        .unwrap();
    sent.delivered().await.unwrap();
    uplink
}

async fn exchange(coordinator: &Stack, satellite_a: &Stack, child: &Child, sequence: u8) {
    let child_nwk = child.state.network_address;
    let uplink = send_uplink(satellite_a, child, sequence).await;
    wait_for_payload(coordinator, child_nwk, &uplink).await;

    if child.state.role == NwkDeviceType::Router {
        let downlink = format!("router-downlink-{sequence}").into_bytes();
        send_downlink(coordinator, child, &downlink)
            .delivered()
            .await
            .unwrap();
        wait_for_payload(child, Nwk(0x0000), &downlink).await;
        return;
    }

    let downlink = format!("sleepy-downlink-{sequence}").into_bytes();
    let sent = send_downlink(coordinator, child, &downlink);
    sent.handed_off().await.unwrap();

    poll_pending(
        satellite_a,
        &child.radio,
        child.state.ieee_address,
        Ieee802154Address::Nwk(child_nwk),
        sequence,
        "application downlink",
    )
    .await;
    sent.delivered().await.unwrap();
    wait_for_sleepy_payload(satellite_a, child, sequence, &downlink).await;
}

// A poll releases the oldest queued frame, which can be a late retry of
// an earlier command. Keep polling while the parent advertises pending
// data. The original payload deadline and duplicate filter still apply.
async fn poll_while_pending(
    parent: &Stack,
    radio: &SimRadio,
    ieee: Eui64,
    nwk: Nwk,
    mut sequence: u8,
) {
    loop {
        sleep(Duration::from_millis(50)).await;
        if parent.radio.inner().frame_pending_for(ieee) {
            sequence = sequence.wrapping_add(1);
            let request = poll(
                parent.state.network_address,
                Ieee802154Address::Nwk(nwk),
                sequence,
            );
            assert_eq!(
                radio.transmit(request).await.unwrap(),
                ziggurat_phy::TxResult::Acked
            );
        }
    }
}

async fn wait_for_sleepy_payload(parent: &Stack, child: &Child, sequence: u8, expected: &[u8]) {
    tokio::select! {
        () = wait_for_payload(child, Nwk(0), expected) => {}
        () = poll_while_pending(parent, &child.radio, child.state.ieee_address, child.state.network_address, sequence) => unreachable!(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sleepy_device_joins_through_satellite_and_receives_trust_center_key() {
    let medium = SimMedium::default();
    let coordinator_radio = medium.radio();
    let satellite_a_radio = medium.radio();
    let satellite_b_radio = medium.radio();
    let child_radio = medium.radio();
    medium.connect(&satellite_a_radio, &child_radio);

    // Keep both satellite ports distinct until their radios take them over.
    let a = UdpSocket::bind("127.0.0.1:0").unwrap();
    let b = UdpSocket::bind("127.0.0.1:0").unwrap();
    let ports = [
        reserve_udp_port(),
        a.local_addr().unwrap().port(),
        b.local_addr().unwrap().port(),
    ];
    let coordinator = start_node(
        coordinator_radio.clone(),
        ports[0],
        &[ports[1], ports[2]],
        network_config(NwkDeviceType::Coordinator, Nwk(0x0000), Eui64([1; 8])),
    )
    .await;
    drop(a);
    let satellite_a = start_node(
        satellite_a_radio.clone(),
        ports[1],
        &[ports[0], ports[2]],
        network_config(NwkDeviceType::Router, Nwk(0x1111), Eui64([2; 8])),
    )
    .await;
    drop(b);
    let _satellite_b = start_node(
        satellite_b_radio.clone(),
        ports[2],
        &[ports[0], ports[1]],
        network_config(NwkDeviceType::Router, Nwk(0x2222), Eui64([3; 8])),
    )
    .await;

    let child = join_child(
        &coordinator,
        &satellite_a,
        child_radio,
        CHILD_EUI64,
        AssociationRequestDeviceType::ReducedFunctionDevice,
    )
    .await;
    let child_nwk = child.state.network_address;
    exchange(&coordinator, &satellite_a, &child, 4).await;

    // Two queued messages require two polls. Check both payloads independently.
    for payload in [b"queued-a", b"queued-b"] {
        send_downlink(&coordinator, &child, payload)
            .delivered()
            .await
            .unwrap();
    }
    for (sequence, payload) in [(5, b"queued-a"), (6, b"queued-b")] {
        wait_for_sleepy_payload(&satellite_a, &child, sequence, payload).await;
    }

    // Open overlapping RF coverage after the isolated-cell exchange. Each broadcast
    // now reaches both satellites over Ethernet and over RF; ZLOE and NWK duplicate
    // suppression must still deliver the APS payload exactly once per router.
    medium.connect(&coordinator_radio, &satellite_a_radio);
    medium.connect(&coordinator_radio, &satellite_b_radio);
    medium.connect(&satellite_a_radio, &satellite_b_radio);
    let overlap = b"overlap-once".to_vec();
    let sent = coordinator
        .send_aps_broadcast(
            Nwk(0xFFFD),
            0x0104,
            0x0006,
            1,
            1,
            5,
            overlap.clone(),
            TxPriority::UserNormal,
        )
        .unwrap();
    sent.delivered().await.unwrap();
    let (seen_a, seen_b) = tokio::join!(
        count_payload(&satellite_a, &overlap),
        count_payload(&_satellite_b, &overlap)
    );
    assert_eq!(seen_a, 1, "satellite A delivered an overlap duplicate");
    assert_eq!(seen_b, 1, "satellite B delivered an overlap duplicate");

    // Snapshot the live satellite after secured child traffic. The snapshot carries
    // local parent state and reserves both outgoing counter domains ahead of any value
    // this process has used.
    let live_nwk_counter = satellite_a
        .state
        .core
        .lock()
        .nib
        .nwk_security
        .outgoing_frame_counter();
    let snapshot = protocol::router_snapshot(&satellite_a).expect("counter reservation overflow");
    assert!(snapshot.config.state.network_key_tx_counter > live_nwk_counter);
    assert_eq!(snapshot.config.state.network_key_seq, KEY_SEQUENCE);
    assert!(snapshot.children.iter().any(|entry| {
        entry.ieee == CHILD_EUI64 && entry.nwk == child_nwk && !entry.flags.rx_on_when_idle
    }));
    assert!(
        snapshot
            .replay
            .iter()
            .any(|entry| entry.sender == CHILD_EUI64)
    );

    let mut bytes = Vec::new();
    assert!(protocol::append(&mut bytes, &snapshot));
    let restored_snapshot: protocol::RouterSnapshot =
        protocol::parse(&bytes).expect("snapshot round trip");

    let restored: Arc<ZigbeeStack<SimRadio, TokioRuntime>> = ZigbeeStack::new(
        Arc::new(medium.radio()),
        protocol::network_config(&restored_snapshot.config),
        Application::default(),
        fast_tunables(),
        TokioSpawner::default(),
    );
    restored
        .state
        .core
        .lock()
        .aib
        .aps_security
        .restore_outgoing_frame_counter(restored_snapshot.config.state.aps_frame_counter);
    assert!(protocol::apply_router_snapshot(
        &restored,
        &restored_snapshot
    ));
    assert!(
        protocol::child_entries(&restored)
            .iter()
            .any(|entry| entry.ieee == CHILD_EUI64 && entry.nwk == child_nwk)
    );
    let replay = restored
        .state
        .core
        .lock()
        .nib
        .nwk_security
        .incoming_frame_counters()
        .collect::<Vec<_>>();
    assert!(replay.iter().any(|(sender, _)| *sender == CHILD_EUI64));
    let child_replay = replay
        .iter()
        .find_map(|(sender, counter)| (*sender == CHILD_EUI64).then_some(*counter))
        .unwrap();
    assert!(
        restored
            .state
            .core
            .lock()
            .nib
            .nwk_security
            .inbound_network_key(CHILD_EUI64, KEY_SEQUENCE, child_replay)
            .is_none(),
        "restart accepted a replay at the persisted counter"
    );
    assert_eq!(
        restored.next_nwk_frame_counter(),
        restored_snapshot.config.state.network_key_tx_counter + 1
    );
    assert_eq!(
        restored
            .state
            .core
            .lock()
            .aib
            .aps_security
            .outgoing_frame_counter(),
        restored_snapshot.config.state.aps_frame_counter
    );
    let mut wrong_identity = restored_snapshot.clone();
    wrong_identity.config.state.ieee_address = Eui64([0xEE; 8]);
    assert!(
        !protocol::apply_router_snapshot(&restored, &wrong_identity),
        "snapshot for another router identity was accepted"
    );
}

fn psk_config(dir: &Path, sender: u64, port: u16, peer: u16) -> ZloeConfig {
    keyed_config(dir, sender, port, peer, 0x91)
}

fn keyed_config(dir: &Path, sender: u64, port: u16, peer: u16, fixture_key: u8) -> ZloeConfig {
    DirBuilder::new().mode(0o700).create(dir).unwrap();
    let path = dir.join("linux.state");
    let mut state = [0u8; 64];
    state[..32].fill(fixture_key); // Independent, deterministic test PSK.
    state[32..40].copy_from_slice(&sender.to_be_bytes());
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&path)
        .unwrap();
    file.write_all(&state).unwrap();
    ZloeConfig {
        psk_state: Some(path),
        ..zloe_config(port, &[peer])
    }
}

// These timing fixtures share the host's synchronous storage. Running
// multiple accelerated PANs (100 ms link status, durable writes per frame)
// at once can exhaust the 50 ms ACK deadline even for the old one-AP
// fixture. Isolate independent PANs, keeping concurrent nodes within each.
static DURABLE_PAN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const COORDINATOR_ID: u64 = 1;
const ROUTER_ID: u64 = (1u64 << 63) | 2;

async fn lock_after_shutdown(node: &Path) -> fs::File {
    // The datagram reader owns a session reference until its cancellation
    // runs. Reacquire the lock before inspecting and removing its files.
    let guard = fs::File::open(node).unwrap();
    timeout(Duration::from_secs(2), async {
        while guard.try_lock().is_err() {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("session did not release state directory");
    guard
}

async fn check_files(dir: &Path) {
    for (name, peer) in [("coordinator", ROUTER_ID), ("router", COORDINATOR_ID)] {
        let node = dir.join(name);
        let _guard = lock_after_shutdown(&node).await;
        let saved = fs::read(node.join("linux.state")).unwrap();
        assert_eq!(&saved[48..56], &peer.to_be_bytes());
        assert_ne!(&saved[56..64], &[0; 8]);
    }
}

async fn start_pair(
    phy_a: ZloePhy<SimRadio>,
    phy_b: ZloePhy<SimRadio>,
) -> (Arc<Stack>, Arc<Stack>) {
    let coordinator = start_stack(
        Arc::new(phy_a.ethernet_only().unwrap()),
        network_config(NwkDeviceType::Coordinator, Nwk(0), Eui64([1; 8])),
    )
    .await;
    let router = start_stack(
        Arc::new(phy_b),
        network_config(NwkDeviceType::Router, Nwk(0x1111), Eui64([2; 8])),
    )
    .await;
    (coordinator, router)
}

// A mains-powered router joins over local RF and receives its encrypted
// Transport Key through the PSK backbone, without a post-association poll.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mixed_psk_isolated_router_join() {
    let _bench = DURABLE_PAN.lock().await;
    let dir = std::env::temp_dir().join(format!("zloe-router-{}", std::process::id()));
    DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let medium = SimMedium::default();
    let router_radio = medium.radio();
    let child_radio = medium.radio();
    medium.connect(&router_radio, &child_radio);
    // Keep the second port bound until the first peer has opened its socket.
    let reserved = UdpSocket::bind("127.0.0.1:0").unwrap();
    let a = reserve_udp_port();
    let b = reserved.local_addr().unwrap().port();
    let phy_a = ZloePhy::new(
        medium.radio(),
        psk_config(&dir.join("coordinator"), COORDINATOR_ID, a, b),
    )
    .await
    .unwrap();
    drop(reserved);
    assert_eq!(phy_a.managed_ap_ids(), Some(vec![]));
    let phy_b = ZloePhy::new(
        router_radio,
        psk_config(&dir.join("router"), ROUTER_ID, b, a),
    )
    .await
    .unwrap();
    let (coordinator, router) = start_pair(phy_a, phy_b).await;
    let child = join_child(
        &coordinator,
        &router,
        child_radio,
        CHILD_EUI64,
        AssociationRequestDeviceType::FullFunctionDevice,
    )
    .await;
    coordinator.permit_joins(0, false);
    exchange(&coordinator, &router, &child, 4).await;
    assert_eq!(
        coordinator.radio.managed_ap_ids(),
        Some(vec![(Nwk(0x1111), Eui64([2; 8]))])
    );

    child.shutdown().await;
    router.shutdown().await;
    coordinator.shutdown().await;
    drop((child, router, coordinator));
    check_files(&dir).await;
    fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn coordinator_restart_skips_recent_aps_sequences() {
    let medium = SimMedium::default();
    let stack = || {
        ZigbeeStack::<_, TokioRuntime>::new(
            Arc::new(medium.radio()),
            network_config(NwkDeviceType::Coordinator, Nwk(0), Eui64([1; 8])),
            Application::default(),
            Tunables::default(),
            TokioSpawner::default(),
        )
    };
    let old = stack();
    old.state.core.lock().aib.aps_counter = 250;
    let saved = protocol::router_snapshot(&old).unwrap();
    let bytes = protocol::encode_router_snapshot(&saved).unwrap();
    assert_eq!(bytes[0], 2);
    assert!(protocol::parse::<protocol::RouterSnapshot>(&bytes[..bytes.len() - 1]).is_none());
    let mut saved = protocol::parse::<protocol::RouterSnapshot>(&bytes).unwrap();
    // Simulate traffic between the last checkpoint and a crash, including wrap.
    let recent: Vec<_> = (0..32).map(|_| old.next_aps_counter()).collect();
    let restored = stack();
    restored.state.core.lock().aib.aps_counter = 250; // force an unlucky seed
    let mut mismatch = saved.clone();
    mismatch.config.state.network_key_seq = KEY_SEQUENCE.wrapping_add(1);
    assert!(!protocol::apply_router_snapshot(&restored, &mismatch));
    mismatch.config.state.network_key_seq = KEY_SEQUENCE;
    mismatch.config.state.network_key = Key([0xab; 16]);
    assert!(!protocol::apply_router_snapshot(&restored, &mismatch));
    assert_eq!(restored.state.core.lock().aib.aps_counter, 250);
    assert!(protocol::apply_router_snapshot(&restored, &saved));
    let next = restored.next_aps_counter();
    assert_eq!(next, 27);
    assert!(!recent.contains(&next));
    saved.reserve_aps_sequence();
    assert!(protocol::apply_router_snapshot(&restored, &saved));
    assert_eq!(restored.next_aps_counter(), 59);

    // A v1 snapshot ends before the new byte and leaves the old seed intact.
    let mut legacy = bytes[..bytes.len() - 1].to_vec();
    legacy[0] = 1;
    let mut v1 = protocol::parse::<protocol::RouterSnapshot>(&legacy).unwrap();
    assert_eq!(protocol::encode_router_snapshot(&v1).unwrap(), legacy);
    assert!(protocol::apply_router_snapshot(&restored, &v1));
    assert_eq!(restored.next_aps_counter(), 60);
    v1.version = 3;
    assert!(!protocol::apply_router_snapshot(&restored, &v1));
    assert!(protocol::encode_router_snapshot(&v1).is_none());
}

// Only the parent and sleepy child can hear one another on simulated RF. The
// two infrastructure nodes run the host implementation of ZLS2. This exercises
// UDP stack integration without claiming an ESP32 or real RF timing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mixed_psk_isolated_child_join_partition_and_recovery() {
    let _bench = DURABLE_PAN.lock().await;
    let dir = std::env::temp_dir().join(format!("zloe-isolated-{}", std::process::id()));
    DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let a = dir.join("coordinator");
    let b = dir.join("router");
    let medium = SimMedium::default();
    let router_radio = medium.radio();
    let child_radio = medium.radio();
    medium.connect(&router_radio, &child_radio);

    let proxy = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let proxy_port = proxy.local_addr().unwrap().port();
    let port_a = reserve_udp_port();
    let phy_a = ZloePhy::new(
        medium.radio(),
        psk_config(&a, COORDINATOR_ID, port_a, proxy_port),
    )
    .await
    .unwrap();
    let port_b = reserve_udp_port();
    let phy_b = ZloePhy::new(router_radio, psk_config(&b, ROUTER_ID, port_b, proxy_port))
        .await
        .unwrap();
    let forwarding = Arc::new(AtomicBool::new(true));
    let connected = forwarding.clone();
    let (stop, mut stopped) = tokio::sync::oneshot::channel();
    let bridge = tokio::spawn(async move {
        let mut dropped = 0;
        let mut nonces = std::collections::HashSet::new();
        let mut buffer = [0u8; 2048];
        loop {
            let (len, source) = tokio::select! {
                _ = &mut stopped => return (dropped, nonces),
                result = proxy.recv_from(&mut buffer) => result.unwrap(),
            };
            let (destination, sender) = match source.port() {
                p if p == port_a => (port_b, COORDINATOR_ID),
                p if p == port_b => (port_a, ROUTER_ID),
                _ => continue,
            };
            let frame = &buffer[..len];
            assert!(frame.starts_with(b"ZLS2\x02"));
            assert_eq!(&frame[5..13], &sender.to_be_bytes());
            let counter = u64::from_be_bytes(frame[13..21].try_into().unwrap());
            assert!(
                counter > 0 && nonces.insert((sender, counter)),
                "nonce reuse"
            );
            let payload_len = u16::from_be_bytes([frame[21], frame[22]]) as usize;
            assert_eq!(len, 23 + payload_len + 16);
            if connected.load(Ordering::SeqCst) {
                let peer = SocketAddr::from(([127, 0, 0, 1], destination));
                proxy.send_to(frame, peer).await.unwrap();
            } else {
                dropped += 1;
            }
        }
    });
    let (coordinator, router) = start_pair(phy_a, phy_b).await;
    let child = join_child(
        &coordinator,
        &router,
        child_radio,
        CHILD_EUI64,
        AssociationRequestDeviceType::ReducedFunctionDevice,
    )
    .await;
    for sequence in 4..=23 {
        exchange(&coordinator, &router, &child, sequence).await;
    }

    forwarding.store(false, Ordering::SeqCst);
    let interrupted = send_downlink(&coordinator, &child, b"interrupted");
    let result = timeout(Duration::from_secs(5), interrupted.delivered())
        .await
        .unwrap();
    assert!(
        matches!(
            result,
            Err(DeliveryError::NwkNoAck {
                next_hop: Ieee802154Address::Nwk(Nwk(0x1111))
            })
        ),
        "isolated router unexpectedly reachable: {result:?}"
    );
    assert_eq!(count_payload(&child, b"interrupted").await, 0);
    forwarding.store(true, Ordering::SeqCst);
    sleep(Duration::from_millis(500)).await;
    for sequence in 24..=28 {
        exchange(&coordinator, &router, &child, sequence).await;
    }
    let snapshots = [&coordinator, &router].map(|stack| {
        let snapshot = protocol::router_snapshot(stack).unwrap();
        let encoded = protocol::encode_router_snapshot(&snapshot).unwrap();
        protocol::parse::<protocol::RouterSnapshot>(&encoded).unwrap()
    });
    router.shutdown().await;
    coordinator.shutdown().await;
    drop((router, coordinator));
    check_files(&dir).await;
    // Drop both infrastructure stacks and re-open their actual transport
    // state. The child stays up and must not need another association.
    let router_radio = medium.radio();
    medium.connect(&router_radio, &child.radio);
    let restore = |node: &Path, port, radio, snapshot: protocol::RouterSnapshot| {
        let config = ZloeConfig {
            psk_state: Some(node.join("linux.state")),
            ..zloe_config(port, &[proxy_port])
        };
        async move {
            let phy = Arc::new(ZloePhy::new(radio, config).await.unwrap());
            phy.set_extended_pan_id(snapshot.config.state.extended_pan_id);
            let stack: Arc<Stack> = ZigbeeStack::new(
                phy,
                protocol::network_config(&snapshot.config),
                Application::default(),
                fast_tunables(),
                TokioSpawner::default(),
            );
            stack
                .state
                .core
                .lock()
                .aib
                .aps_security
                .restore_outgoing_frame_counter(snapshot.config.state.aps_frame_counter);
            assert!(protocol::apply_router_snapshot(&stack, &snapshot));
            stack.start_network().await.unwrap();
            stack.spawn_tracked(|stack| async move { stack.run().await });
            stack
        }
    };
    let [ca, rb] = snapshots;
    let coordinator = restore(&a, port_a, medium.radio(), ca).await;
    let router = restore(&b, port_b, router_radio, rb).await;
    assert!(
        protocol::child_entries(&router)
            .iter()
            .any(|c| c.ieee == CHILD_EUI64)
    );
    sleep(Duration::from_millis(500)).await;
    for sequence in 29..=33 {
        exchange(&coordinator, &router, &child, sequence).await;
    }
    child.shutdown().await;
    router.shutdown().await;
    coordinator.shutdown().await;
    drop((child, router, coordinator));
    check_files(&dir).await;
    stop.send(()).unwrap();
    let (dropped, nonces) = bridge.await.unwrap();
    assert!(dropped > 0);
    for sender in [COORDINATOR_ID, ROUTER_ID] {
        assert!(nonces.contains(&(sender, 1)));
        assert!(
            nonces.contains(&(sender, 4097)),
            "did not skip reserved lease"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ethernet_partition_falls_back_to_rf_and_recovers() {
    let medium = SimMedium::default();
    let radio_a = medium.radio();
    let radio_b = medium.radio();
    medium.connect(&radio_a, &radio_b);

    let proxy = Arc::new(tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let proxy_port = proxy.local_addr().unwrap().port();
    let port_a = reserve_udp_port();
    let phy_a = ZloePhy::new(radio_a.clone(), zloe_config(port_a, &[proxy_port]))
        .await
        .unwrap();
    let port_b = reserve_udp_port();
    let phy_b = ZloePhy::new(radio_b.clone(), zloe_config(port_b, &[proxy_port]))
        .await
        .unwrap();
    let forwarding = Arc::new(AtomicBool::new(true));
    let proxy_task = {
        let proxy = proxy.clone();
        let forwarding = forwarding.clone();
        tokio::spawn(async move {
            let mut buffer = [0u8; 512];
            loop {
                let (length, source) = proxy.recv_from(&mut buffer).await.unwrap();
                if !forwarding.load(Ordering::SeqCst) {
                    continue;
                }
                let destination = if source.port() == port_a {
                    SocketAddr::from(([127, 0, 0, 1], port_b))
                } else if source.port() == port_b {
                    SocketAddr::from(([127, 0, 0, 1], port_a))
                } else {
                    continue;
                };
                proxy.send_to(&buffer[..length], destination).await.unwrap();
            }
        })
    };

    let config_a = RadioConfig {
        channel: CHANNEL,
        tx_power: 0,
        short_address: Nwk(0x1111),
        extended_address: Eui64([0x11; 8]),
        pan_id: PAN_ID,
        promiscuous: false,
        rx_on_when_idle: true,
        frame_pending_short: Vec::new(),
        frame_pending_extended: Vec::new(),
    };
    let config_b = RadioConfig {
        short_address: Nwk(0x2222),
        extended_address: Eui64([0x22; 8]),
        ..config_a.clone()
    };
    phy_a.reconfigure(&config_a).await.unwrap();
    phy_b.reconfigure(&config_b).await.unwrap();
    phy_a.set_extended_pan_id(EXTENDED_PAN_ID);
    phy_b.set_extended_pan_id(EXTENDED_PAN_ID);
    let mut rx_b = phy_b.subscribe_rx();

    // The first broadcast teaches each static endpoint the peer's Zigbee identity.
    phy_b
        .transmit(data_tx(Nwk(0xFFFF), Nwk(0x2222), b"discover"))
        .await
        .unwrap();
    sleep(Duration::from_millis(100)).await;

    let before = radio_a.transmitted().len();
    assert_eq!(
        phy_a
            .transmit(data_tx(Nwk(0x2222), Nwk(0x1111), b"ethernet"))
            .await
            .unwrap(),
        ziggurat_phy::TxResult::Acked
    );
    assert_eq!(
        radio_a.transmitted().len(),
        before,
        "preferred path used RF"
    );
    let ethernet = timeout(Duration::from_secs(1), rx_b.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(ethernet.psdu.ends_with(b"ethernet"));

    forwarding.store(false, Ordering::SeqCst);
    let before = radio_a.transmitted().len();
    assert_eq!(
        phy_a
            .transmit(data_tx(Nwk(0x2222), Nwk(0x1111), b"fallback"))
            .await
            .unwrap(),
        ziggurat_phy::TxResult::Acked
    );
    assert_eq!(
        radio_a.transmitted().len(),
        before + 1,
        "partition did not fall back to RF"
    );
    let fallback = timeout(Duration::from_secs(1), rx_b.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(fallback.psdu.ends_with(b"fallback"));

    forwarding.store(true, Ordering::SeqCst);
    let before = radio_a.transmitted().len();
    assert_eq!(
        phy_a
            .transmit(data_tx(Nwk(0x2222), Nwk(0x1111), b"reconnected"))
            .await
            .unwrap(),
        ziggurat_phy::TxResult::Acked
    );
    assert_eq!(
        radio_a.transmitted().len(),
        before,
        "reconnected peer stayed on RF"
    );
    let reconnected = timeout(Duration::from_secs(1), rx_b.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(reconnected.psdu.ends_with(b"reconnected"));
    proxy_task.abort();
}

// A sleepy device that has retained its network key initiates a secure
// rejoin. Only the RF graph changes. Neither parent table is edited here.
async fn move_child(
    medium: &SimMedium,
    coordinator: &Stack,
    old: &Stack,
    new: &Stack,
    child: &Child,
) {
    use ziggurat_zigbee::nwk::commands::NwkCommand;
    use ziggurat_zigbee::nwk::frame::{
        NwkAuxHeader, NwkFrame, NwkFrameControl, NwkFrameType, NwkHeader, NwkPayload,
        NwkRouteDiscovery, NwkSecurityHeaderControlField, NwkSecurityHeaderKeyId, NwkSecurityLevel,
    };
    medium.disconnect(old.radio.inner(), &child.radio);
    medium.connect(new.radio.inner(), &child.radio);
    assert!(!coordinator.trust_center_permitting_joins());
    let source = child.state.network_address;
    let ieee = child.state.ieee_address;
    let destination = new.state.network_address;
    let seq = child.state.core.lock().nib.next_sequence_number();
    let request = NwkFrame {
        nwk_header: NwkHeader {
            frame_control: NwkFrameControl {
                frame_type: NwkFrameType::Command,
                protocol_version: 2,
                discover_route: NwkRouteDiscovery::Suppress,
                multicast: false,
                security: true,
                source_route: false,
                destination: false,
                extended_source: true,
                end_device_initiator: false,
                reserved1: 0,
            },
            destination,
            source,
            radius: 1,
            sequence_number: seq,
            destination_ieee: None,
            source_ieee: Some(ieee),
            multicast_control: None,
            source_route: None,
        },
        aux_header: Some(NwkAuxHeader {
            security_control: NwkSecurityHeaderControlField {
                security_level: NwkSecurityLevel::NoSecurity,
                key_id: NwkSecurityHeaderKeyId::NetworkKey,
                extended_nonce: true,
                require_verified_frame_counter: false,
            },
            frame_counter: child.next_nwk_frame_counter(),
            extended_source: Some(ieee),
            key_sequence_number: KEY_SEQUENCE,
        }),
        // Rejoin Request with allocate-address set and receiver-off-when-idle.
        payload: NwkPayload::Command(NwkCommand::from_bytes(&[0x06, 0x80])),
    };
    let tx = data_tx(destination, source, &request.encrypt(&NETWORK_KEY));
    assert_eq!(
        child.radio.transmit(tx).await.unwrap(),
        ziggurat_phy::TxResult::Acked
    );
    assert_eq!(wait_for_join(new, destination, ieee).await, source);
    assert!(
        protocol::child_entries(new)
            .iter()
            .any(|e| e.ieee == ieee && e.nwk == source && !e.flags.rx_on_when_idle)
    );
    assert_eq!(wait_for_join(coordinator, destination, ieee).await, source);
}

async fn concurrent_downlinks(
    coordinator: &Stack,
    parent: &Stack,
    sleepy: &Child,
    awake: &Child,
    sequence: u8,
) {
    // Queue both ZCL commands before waiting for either completion. Check
    // application delivery on each child, including the indirect poll path.
    let on = [0x11, sequence, 0x01];
    let off = [0x11, sequence + 1, 0x00];
    let first = send_downlink(coordinator, sleepy, &on);
    let second = send_downlink(coordinator, awake, &off);
    tokio::try_join!(first.delivered(), second.delivered()).unwrap();
    tokio::join!(
        wait_for_sleepy_payload(parent, sleepy, sequence, &on),
        wait_for_payload(awake, Nwk(0), &off)
    );
}

// Each AP can only reach the coordinator over real ZLS2 UDP. Its local
// simulated radio hears just its own child. No pairwise AP provisioning.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn managed_two_zones_join_and_exchange() {
    let cycles = if std::env::var_os("ZIGGURAT_STRESS_MOVEMENT").is_some() {
        32
    } else {
        1
    };
    let _bench = DURABLE_PAN.lock().await;
    use ziggurat_phy_zloe::Zls2Peer;
    let dir = std::env::temp_dir().join(format!("zloe-zones-{}", std::process::id()));
    DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let medium = SimMedium::default();
    let port = reserve_udp_port();
    let phy = ZloePhy::new_managed(medium.radio(), zloe_config(port, &[]), vec![])
        .await
        .unwrap();
    assert!(!phy.has_local_radio());
    let coordinator = start_stack(
        Arc::new(phy),
        network_config(NwkDeviceType::Coordinator, Nwk(0), Eui64([1; 8])),
    )
    .await;
    let mut zones = Vec::new();
    let mut registry = Vec::new();
    for (i, device_type) in [
        (2u8, AssociationRequestDeviceType::ReducedFunctionDevice),
        (3u8, AssociationRequestDeviceType::FullFunctionDevice),
    ] {
        let ap_port = reserve_udp_port();
        let ap_eui = Eui64([i; 8]);
        let nwk = Nwk(0x3210 + u16::from(i));
        let config = keyed_config(&dir.join(format!("ap{i}")), ROUTER_ID, ap_port, port, i);
        let radio = medium.radio();
        let child_radio = medium.radio();
        medium.connect(&radio, &child_radio);
        let ap_phy = ZloePhy::new(radio, config).await.unwrap();
        let state = keyed_config(
            &dir.join(format!("host{i}")),
            COORDINATOR_ID,
            port,
            ap_port,
            i,
        );
        registry.push(Zls2Peer {
            addr: ([127, 0, 0, 1], ap_port).into(),
            eui64: ap_eui,
            nwk,
            state: state.psk_state.unwrap(),
        });
        coordinator.radio.replace_peers(registry.clone()).unwrap();
        let ap = start_stack(
            Arc::new(ap_phy),
            network_config(NwkDeviceType::Router, nwk, ap_eui),
        )
        .await;
        let child = join_child(
            &coordinator,
            &ap,
            child_radio,
            Eui64([0xd0 + i; 8]),
            device_type,
        )
        .await;
        exchange(&coordinator, &ap, &child, 5).await;
        zones.push((ap, child));
    }
    coordinator.permit_joins(0, false);
    assert_ne!(
        zones[0].1.state.network_address,
        zones[1].1.state.network_address
    );
    for (ap, child) in &zones {
        exchange(&coordinator, ap, child, 6).await;
    }
    // Zone B is unreachable from zone A except via the coordinator.
    let (a, sleepy) = &zones[0];
    let (b, awake) = &zones[1];
    send_downlink(a, awake, b"cross-zone")
        .delivered()
        .await
        .unwrap();
    wait_for_payload(&**awake, a.state.network_address, b"cross-zone").await;
    concurrent_downlinks(&coordinator, a, sleepy, awake, 1).await;
    for cycle in 0..cycles {
        let seq = 10 + cycle * 4;
        coordinator
            .radio
            .replace_peers(registry[1..].to_vec())
            .unwrap();
        exchange(&coordinator, b, awake, seq).await;
        for (offset, old, new) in [(0, a, b), (2, b, a)] {
            if offset == 2 {
                coordinator.radio.replace_peers(registry.clone()).unwrap();
            }
            let before = sleepy
                .state
                .core
                .lock()
                .nib
                .nwk_security
                .outgoing_frame_counter();
            let started = std::time::Instant::now();
            move_child(&medium, &coordinator, old, new, sleepy).await;
            exchange(&coordinator, new, sleepy, seq + offset).await;
            let recovery = started.elapsed();
            concurrent_downlinks(&coordinator, new, sleepy, awake, seq + offset).await;
            assert!(!coordinator.trust_center_permitting_joins());
            {
                let core = sleepy.state.core.lock();
                assert!(core.nib.nwk_security.network_key() == NETWORK_KEY);
                assert!(core.nib.nwk_security.outgoing_frame_counter() > before);
            }
            let old_claim = protocol::child_entries(old)
                .iter()
                .any(|entry| entry.ieee == sleepy.state.ieee_address);
            eprintln!(
                "cycle={cycle} destination={:?} recovery_ms={} old_claim={old_claim}",
                new.state.network_address,
                recovery.as_millis()
            );
        }
    }
    for (ap, child) in zones {
        child.shutdown().await;
        ap.shutdown().await;
    }
    coordinator.shutdown().await;
    drop(coordinator);
    for entry in fs::read_dir(&dir).unwrap() {
        let _guard = lock_after_shutdown(&entry.unwrap().path()).await;
    }
    fs::remove_dir_all(dir).unwrap();
}

// The coordinator test launches this binary separately so neither process
// links a second Zigbee stack. Only synthetic peers on localhost are used.
#[cfg(feature = "loopback-test")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "launched by tools/test-compat.sh"]
async fn pilot_ap_peer() {
    use AssociationRequestDeviceType::{FullFunctionDevice, ReducedFunctionDevice};
    let port = |name| std::env::var(name).unwrap().parse::<u16>().unwrap();
    let medium = SimMedium::default();
    let mut aps = Vec::new();
    for (id, local, remote, key, sender, kind) in [
        (2u8, "HUB", "HOST", 2, (1 << 63) | 1, ReducedFunctionDevice),
        (3, "ESP", "PROXY", 0x42, 1 << 63, FullFunctionDevice),
    ] {
        let config = keyed_config(Path::new(local), sender, port(local), port(remote), key);
        let radio = medium.radio();
        let child_radio = medium.radio();
        medium.connect(&radio, &child_radio);
        let nwk = Nwk(id.into());
        let eui = Eui64([id; 8]);
        let phy = if id == 2 {
            let tc = ziggurat_phy_zloe::Zls2Peer {
                addr: config.static_peers[0],
                eui64: Eui64([1; 8]),
                nwk: Nwk(0),
                state: config.psk_state.unwrap(),
            };
            ZloePhy::loopback_router(radio, config.port, tc, eui, nwk)
                .await
                .unwrap()
        } else {
            ZloePhy::new(radio, config).await.unwrap()
        };
        let ap = start_with_tunables(
            Arc::new(phy),
            network_config(NwkDeviceType::Router, nwk, eui),
            Tunables::default(),
        )
        .await;
        assert!(ap.state.core.lock().permitting_joins_until.is_none());
        aps.push((ap, child_radio, kind));
    }
    fs::write("listening", []).unwrap();
    while !Path::new("opening").exists() {
        sleep(Duration::from_millis(20)).await;
    }
    let mut zones = Vec::new();
    for (index, (ap, radio, kind)) in aps.into_iter().enumerate() {
        wait_for_permit(&ap).await;
        let child = associate(
            &ap,
            radio,
            Eui64([0xa0 + index as u8; 8]),
            kind,
            Tunables::default(),
        )
        .await;
        // The synthetic child's stack starts after association. Give it
        // the parent learned by the actor so stack-generated APS ACKs can
        // take the same path as its reports. Never seed the TC's route.
        protocol::apply_route_table(
            &child,
            protocol::LoadRouteTablePayload {
                entries: vec![protocol::RouteEntry {
                    destination: Nwk(0),
                    next_hop: ap.state.network_address,
                    path_cost: 2,
                }],
            },
        );
        zones.push((ap, child));
    }
    for round in [0, 1] {
        if round == 1 {
            fs::write("ready", []).unwrap();
            let mut line = String::new();
            std::io::stdin().read_line(&mut line).unwrap();
            assert_eq!(line, "resume\n");
            for (ap, _) in &zones {
                assert!(
                    ap.state.core.lock().permitting_joins_until.is_none(),
                    "AP still permits joins"
                );
            }
        }
        for (i, (ap, child)) in zones.iter().enumerate() {
            let tag = 10 + 2 * round + i as u8;
            send_uplink(ap, child, tag).await;
            let reply = [17, tag, 1];
            if child.state.role == NwkDeviceType::Router {
                wait_for_payload(child, Nwk(0), &reply).await;
            } else {
                wait_for_sleepy_payload(ap, child, tag, &reply).await;
            }
            eprintln!(
                "pilot child via {:?} received {reply:?}",
                ap.state.network_address
            );
        }
    }
    // Keep the simulated radios up until their final APS ACK is delivered.
    sleep(Duration::from_millis(600)).await;
}

#[cfg(feature = "loopback-test")]
#[path = "../../ziggurat-server/src/join_routes.rs"]
mod join_routes;

// Separate process so the old coordinator has released its UDP socket,
// crypto backend and both ZLS2 directory locks before the new owner starts.
#[cfg(feature = "loopback-test")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "launched by tools/test-compat.sh"]
async fn pilot_previous_owner() {
    let port = |name| std::env::var(name).unwrap().parse::<u16>().unwrap();
    let peers = [(2u8, "HUB", "HUB_STATE"), (3, "PROXY", "ESP_STATE")].map(|(id, addr, state)| {
        ziggurat_phy_zloe::Zls2Peer {
            addr: ([127, 0, 0, 1], port(addr)).into(),
            eui64: Eui64([id; 8]),
            nwk: Nwk(id.into()),
            state: std::env::var_os(state).unwrap().into(),
        }
    });
    let phy = ZloePhy::new_managed(
        SimMedium::default().radio(),
        zloe_config(port("HOST"), &[]),
        peers.to_vec(),
    )
    .await
    .unwrap();
    let tc = start_with_tunables(
        Arc::new(phy),
        network_config(NwkDeviceType::Coordinator, Nwk(0), Eui64([1; 8])),
        Tunables::default(),
    )
    .await;
    while !Path::new("listening").exists() {
        sleep(Duration::from_millis(20)).await;
    }
    // The migration source models an already running pilot. Let both APs
    // announce their links before the old TC opens the network.
    timeout(2 * Tunables::default().link_status_period(), async {
        loop {
            let ready = {
                let core = tc.state.core.lock();
                peers.iter().all(|ap| {
                    core.nib.neighbors.link(ap.nwk).is_some_and(|link| {
                        link.eui64 == ap.eui64 && link.incoming_cost > 0 && link.outgoing_cost > 0
                    })
                })
            };
            if ready {
                break;
            }
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("missing AP link status at pilot");
    fs::write("opening", []).unwrap();
    tc.permit_joins(60, false);
    let mut joins = join_routes::JoinRoutes::default();
    let mut children = [None; 2];
    let mut received = 0;
    while received < 2 {
        for event in tc.next_notifications().await {
            joins.observe(&tc, &event);
            match event {
                ZigbeeNotification::DeviceJoined {
                    nwk, ieee, parent, ..
                } => {
                    let index = [Eui64([0xa0; 8]), Eui64([0xa1; 8])]
                        .iter()
                        .position(|&id| id == ieee)
                        .unwrap();
                    assert_eq!(parent, peers[index].nwk);
                    children[index] = Some(nwk);
                }
                ZigbeeNotification::ReceivedApsCommand { source, data, .. }
                    if data.starts_with(&[0x18]) =>
                {
                    let tag = 10 + received;
                    assert_eq!(Some(source), children[received]);
                    assert_eq!(data, [0x18, tag as u8, 10, 0, 0, 16, 1]);
                    let hop = joins.hint(&tc, source).expect("no pilot join hint");
                    assert_eq!(hop, peers[received].nwk);
                    let (sent, _) = tc
                        .send_aps_unicast(
                            source,
                            0x0104,
                            6,
                            1,
                            1,
                            ApsAck::None,
                            None,
                            30,
                            vec![17, tag as u8, 1],
                            None,
                            received == 0,
                            TxPriority::UserNormal,
                            RouteDirective::Hint(HostRoute::NextHop(hop)),
                        )
                        .unwrap();
                    sent.delivered().await.unwrap();
                    received += 1;
                }
                _ => {}
            }
        }
    }
    while !Path::new("ready").exists() {
        sleep(Duration::from_millis(20)).await;
    }
    tc.permit_joins(0, false);
    sleep(Duration::from_millis(400)).await;
    // The simulated joiners don't negotiate individual TCLKs. Seed an
    // independent device key to verify both the key and its RX counter.
    protocol::apply_key_table(
        &tc,
        protocol::LoadKeyTablePayload {
            entries: vec![protocol::KeyEntry {
                key: Key([0x29; 16]),
                tx_counter: 0,
                rx_counter: 1234,
                seq: 0,
                partner_ieee: Eui64([0x59; 8]),
            }],
        },
    );
    tc.shutdown().await;
    tc.radio.replace_peers(Vec::new()).unwrap();
    let snapshot = protocol::router_snapshot(&tc).unwrap();
    let state = &snapshot.config.state;
    fs::write(
        "pilot.floor",
        format!(
            "{} {}",
            state.network_key_tx_counter, state.aps_frame_counter
        ),
    )
    .unwrap();
    fs::write(
        "pilot.snapshot",
        protocol::encode_router_snapshot(&snapshot).unwrap(),
    )
    .unwrap();
}
