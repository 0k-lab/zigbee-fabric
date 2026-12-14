// Modified for Zigbee Fabric by kricha in 2026.
//! SPIKE smoke test: two backbone nodes over loopback, each wrapping a fake radio.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use tokio::sync::mpsc;
use ziggurat_ieee_802154::types::{Eui64, Nwk, PanId};
use ziggurat_phy::*;
use ziggurat_phy_zloe::{DenyList, ZloeConfig, ZloePhy, ZloeRx, Zls2Peer};

#[derive(Default)]
struct FakeState {
    sent: Mutex<Vec<Vec<u8>>>,
    rx: Mutex<Option<mpsc::Sender<RxFrame>>>,
}

struct FakeRadio(Arc<FakeState>);

struct Rx<T>(mpsc::Receiver<T>);
impl<T: Send> Receiver<T> for Rx<T> {
    async fn recv(&mut self) -> Option<T> {
        self.0.recv().await
    }
}
struct NoExclusive;
impl ExclusiveRadio for NoExclusive {
    async fn set_channel(&self, _: u8) -> Result<(), RadioError> {
        Ok(())
    }
    async fn transmit(&self, _: TxFrame) -> Result<TxResult, RadioError> {
        Ok(TxResult::Acked)
    }
}

impl RadioPhy for FakeRadio {
    type Exclusive<'a> = NoExclusive;
    type RxStream = Rx<RxFrame>;
    type ResetStream = Rx<ResetEvent>;
    async fn reset(&self) -> Result<(), RadioError> {
        Ok(())
    }
    async fn reconfigure(&self, _: &RadioConfig) -> Result<(), RadioError> {
        Ok(())
    }
    async fn set_frame_pending_table(&self, _: &[Nwk], _: &[Eui64]) -> Result<(), RadioError> {
        Ok(())
    }
    async fn transmit(&self, frame: TxFrame) -> Result<TxResult, RadioError> {
        self.0.sent.lock().push(frame.psdu.to_vec());
        Ok(TxResult::NoAck)
    }
    async fn energy_detect(&self, _: u8, _: Duration) -> Result<i8, RadioError> {
        Ok(0)
    }
    async fn lock(&self) -> NoExclusive {
        NoExclusive
    }
    fn subscribe_rx(&self) -> Rx<RxFrame> {
        let (tx, rx) = mpsc::channel(8);
        *self.0.rx.lock() = Some(tx);
        Rx(rx)
    }
    fn subscribe_reset(&self) -> Rx<ResetEvent> {
        Rx(mpsc::channel(1).1)
    }
}

fn config(eui: u8, nwk: u16) -> RadioConfig {
    RadioConfig {
        channel: 15,
        tx_power: 0,
        short_address: Nwk(nwk),
        extended_address: Eui64([eui; 8]),
        pan_id: PanId(0x1234),
        promiscuous: false,
        rx_on_when_idle: true,
        frame_pending_short: vec![],
        frame_pending_extended: vec![],
    }
}

/// Data frame, short dst/src, PAN compression, ack request as given.
fn data_frame(dst: u16, src: u16, ack: bool) -> TxFrame {
    let fcf: u16 = 0x0001 | (u16::from(ack) << 5) | (1 << 6) | (2 << 10) | (2 << 14);
    let mut psdu = fcf.to_le_bytes().to_vec();
    psdu.push(7);
    psdu.extend_from_slice(&0x1234u16.to_le_bytes());
    psdu.extend_from_slice(&dst.to_le_bytes());
    psdu.extend_from_slice(&src.to_le_bytes());
    psdu.extend_from_slice(b"hello");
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

async fn node(
    port: u16,
    peer: u16,
    eui: u8,
    nwk: u16,
    mdns: bool,
) -> (ZloePhy<FakeRadio>, Arc<FakeState>) {
    node_with_cost(port, peer, eui, nwk, mdns, 1).await
}

fn zloe_config(port: u16, peer: u16, mdns: bool, backbone_link_cost: u8) -> ZloeConfig {
    ZloeConfig {
        port,
        static_peers: if mdns {
            vec![]
        } else {
            vec![([127, 0, 0, 1], peer).into()]
        },
        mdns,
        interface: None,
        prefer_ipv4: false,
        mcast_port: 0,
        mcast_block_file: None,
        ipv4_only: false,
        psk_state: None,
        quic: None,
        deny: DenyList::default(),
        backbone_link_cost,
    }
}

async fn node_with_cost(
    port: u16,
    peer: u16,
    eui: u8,
    nwk: u16,
    mdns: bool,
    backbone_link_cost: u8,
) -> (ZloePhy<FakeRadio>, Arc<FakeState>) {
    let radio = Arc::new(FakeState::default());
    let phy = ZloePhy::new(
        FakeRadio(Arc::clone(&radio)),
        zloe_config(port, peer, mdns, backbone_link_cost),
    )
    .await
    .unwrap();
    phy.reconfigure(&config(eui, nwk)).await.unwrap();
    phy.set_extended_pan_id(Eui64([0x5A; 8]));
    (phy, radio)
}

#[tokio::test(flavor = "multi_thread")]
async fn backbone_frames_report_the_lqi_of_the_configured_link_cost() {
    let (a, _radio_a) = node_with_cost(47111, 47112, 0xAA, 0x0000, false, 2).await;
    assert!(a.managed_ap_ids().is_none());
    let (b, _radio_b) = node(47112, 47111, 0xBB, 0x1111, false).await;
    let mut rx_a = a.subscribe_rx();

    b.transmit(data_frame(0xFFFF, 0x1111, false)).await.unwrap();
    let got = tokio::time::timeout(Duration::from_secs(1), rx_a.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got.lqi, 192);
}

#[tokio::test(flavor = "multi_thread")]
async fn backbone_link_cost_outside_1_to_7_fails_startup() {
    for cost in [0, 8] {
        let result = ZloePhy::new(
            FakeRadio(Arc::new(FakeState::default())),
            zloe_config(47113, 47114, false, cost),
        )
        .await;
        assert_eq!(
            result.err().map(|e| e.kind()),
            Some(std::io::ErrorKind::InvalidInput)
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn static_peers_broadcast_then_unicast() {
    let (a, radio_a) = node(47101, 47102, 0xAA, 0x0000, false).await;
    let (b, radio_b) = node(47102, 47101, 0xBB, 0x1111, false).await;
    let mut rx_a = a.subscribe_rx();
    let mut rx_b = b.subscribe_rx();

    // Broadcast from B: over the air and to A; A learns B
    b.transmit(data_frame(0xFFFF, 0x1111, false)).await.unwrap();
    assert_eq!(
        radio_b.sent.lock().len(),
        1,
        "broadcast also goes over the air"
    );
    let got = tokio::time::timeout(Duration::from_secs(1), rx_a.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got.lqi, 255);

    // A unicasts to B: backbone only, acked
    let result = a.transmit(data_frame(0x1111, 0x0000, true)).await.unwrap();
    assert_eq!(result, TxResult::Acked);
    assert!(
        radio_a.sent.lock().is_empty(),
        "unicast to a peer stays off the air"
    );
    let got = tokio::time::timeout(Duration::from_secs(1), rx_b.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&got.psdu[got.psdu.len() - 5..], b"hello");

    // Unknown destination: falls through to the radio
    let result = a.transmit(data_frame(0x2222, 0x0000, true)).await.unwrap();
    assert_eq!(result, TxResult::NoAck);
    assert_eq!(radio_a.sent.lock().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn mdns_discovery() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_test_writer()
        .try_init();
    let (a, _) = node(47201, 0, 0xA1, 0x0000, true).await;
    let (b, _) = node(47202, 0, 0xB1, 0x2222, true).await;
    let mut rx_b = b.subscribe_rx();

    // Wait for A to resolve B over mDNS, then unicast by NWK address
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        if a.peers()
            .iter()
            .any(|p| p.contains("0x2222") || p.contains("2222"))
        {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "no mDNS peer: {:?}",
            a.peers()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // The first address mDNS offers may be a link-local one with the wrong scope; an
    // unanswered send rotates to the next advertised address, as NWK retries would
    let mut result = TxResult::NoAck;
    for _ in 0..5 {
        result = a.transmit(data_frame(0x2222, 0x0000, true)).await.unwrap();
        if result == TxResult::Acked {
            break;
        }
    }
    assert_eq!(result, TxResult::Acked, "peers: {:?}", a.peers());
    tokio::time::timeout(Duration::from_secs(1), rx_b.recv())
        .await
        .unwrap()
        .unwrap();
}

fn port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

struct Lab(PathBuf);

impl Lab {
    fn new() -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "zls2-lab-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        DirBuilder::new().mode(0o700).create(&dir).unwrap();
        Self(dir)
    }
    fn state(&self, id: u8, sender: u8) -> PathBuf {
        let dir = self.0.join(format!("{id}-{sender}"));
        DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let path = dir.join("state");
        let mut data = [0; 64];
        data[..32].fill(id);
        data[39] = sender;
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .unwrap()
            .write_all(&data)
            .unwrap();
        path
    }

    async fn ap(
        &self,
        id: u8,
        ap_port: u16,
        remote: u16,
    ) -> (ZloePhy<FakeRadio>, ZloeRx, Zls2Peer) {
        let mut cfg = zloe_config(ap_port, remote, false, 1);
        cfg.psk_state = Some(self.state(id, id));
        let ap = ZloePhy::new(FakeRadio(Arc::default()), cfg)
            .await
            .unwrap()
            .ethernet_only()
            .unwrap();
        let nwk = u16::from(id) * 31;
        ap.reconfigure(&config(id, nwk)).await.unwrap();
        ap.set_extended_pan_id(Eui64([0x5a; 8]));
        let rx = ap.subscribe_rx();

        let peer = Zls2Peer {
            addr: ([127, 0, 0, 1], ap_port).into(),
            nwk: Nwk(nwk),
            eui64: Eui64([id; 8]),
            state: self.state(id, 1),
        };
        (ap, rx, peer)
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

async fn managed(coordinator_port: u16) -> (ZloePhy<FakeRadio>, Arc<FakeState>) {
    let radio = Arc::new(FakeState::default());
    let mut cfg = zloe_config(coordinator_port, 0, false, 1);
    assert!(
        ZloePhy::new_managed(FakeRadio(radio.clone()), cfg.clone(), vec![])
            .await
            .is_err()
    );
    cfg.static_peers.clear();
    let coord = ZloePhy::new_managed(FakeRadio(radio.clone()), cfg, vec![])
        .await
        .unwrap();
    assert!(!coord.has_local_radio());
    coord.reconfigure(&config(1, 0)).await.unwrap();
    coord.set_extended_pan_id(Eui64([0x5a; 8]));
    (coord, radio)
}

/// The coordinator runs the managed registry. Each simulated AP uses the
/// existing one-session profile, with its own independent pair of state files.
#[tokio::test(flavor = "multi_thread")]
async fn managed_zls2_live_membership_and_fanout() {
    let lab = Lab::new();
    let coordinator_port = port();
    let (coord, radio) = managed(coordinator_port).await;
    let mut uplink = coord.subscribe_rx();
    assert!(
        coord
            .fetch_network(None, Duration::from_secs(1))
            .await
            .is_err()
    );
    assert_eq!(
        coord.transmit(data_frame(0xffff, 0, false)).await.unwrap(),
        TxResult::NoAck
    );
    let mut aps = Vec::new();
    let mut enrolled = Vec::new();
    for id in 2..=10 {
        let (ap, rx, peer) = lab.ap(id, port(), coordinator_port).await;
        let nwk = peer.nwk.0;
        aps.push((ap, rx));
        enrolled.push(peer);
        coord.replace_peers(enrolled.clone()).unwrap();
        assert_eq!(
            coord.managed_ap_ids().unwrap(),
            enrolled
                .iter()
                .map(|p| (p.nwk, p.eui64))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            coord.transmit(data_frame(nwk, 0, true)).await.unwrap(),
            TxResult::Acked
        );
        let (_, rx) = aps.last_mut().unwrap();
        assert_eq!(rx.recv().await.unwrap().psdu, data_frame(nwk, 0, true).psdu);
    }

    // Failed updates must leave all destination bindings and sessions intact.
    for index in 0..4 {
        let mut bad = enrolled.clone();
        match index {
            0 => bad[0].addr = bad[1].addr,
            1 => bad[0].nwk = bad[1].nwk,
            2 => bad[0].eui64 = bad[1].eui64,
            _ => bad[0].eui64 = Eui64([1; 8]),
        }
        assert!(coord.replace_peers(bad).is_err());
    }
    assert_eq!(
        coord.transmit(data_frame(0xffff, 0, false)).await.unwrap(),
        TxResult::Acked
    );
    for ((ap, rx), peer) in aps.iter_mut().zip(&enrolled) {
        let copy = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(copy.psdu, data_frame(0xffff, 0, false).psdu);
        let data = data_frame(0, peer.nwk.0, true);
        assert_eq!(ap.transmit(data).await.unwrap(), TxResult::Acked);
        assert_eq!(
            uplink.recv().await.unwrap().psdu,
            data_frame(0, peer.nwk.0, true).psdu
        );
    }
    let removed = enrolled.remove(0);
    coord.replace_peers(enrolled.clone()).unwrap();
    assert_eq!(
        coord
            .transmit(data_frame(removed.nwk.0, 0, true))
            .await
            .unwrap(),
        TxResult::NoAck
    );
    let (stale, healthy) = tokio::join!(
        aps[0].0.transmit(data_frame(0, removed.nwk.0, true)),
        coord.transmit(data_frame(enrolled[0].nwk.0, 0, true))
    );
    assert_eq!(stale.unwrap(), TxResult::NoAck);
    assert_eq!(healthy.unwrap(), TxResult::Acked);
    assert!(
        tokio::time::timeout(Duration::from_millis(20), uplink.recv())
            .await
            .is_err()
    );
    assert!(radio.sent.lock().is_empty());
    assert!(radio.rx.lock().is_none());
    coord.replace_peers(vec![]).unwrap();
    assert!(coord.managed_ap_ids().unwrap().is_empty());
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Fault {
    DropData,
    DropAck,
    DelayAck,
    Reorder,
    Partition,
    NoReturnPath,
}

// One opaque UDP relay on AP A's path. AP B remains directly connected.
// Only one acknowledged unicast is in flight on A, so direction identifies
// data vs ACK without decoding or forging any authenticated packets.
async fn exercise_fault(fault: Fault) {
    use tokio::net::UdpSocket;
    let lab = Lab::new();
    let relay = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let via = relay.local_addr().unwrap();
    let server = port();
    let (coord, radio) = managed(server).await;
    let mut uplink = coord.subscribe_rx();
    let edge = port();
    let (a, mut rx_a, mut peer_a) = lab.ap(2, edge, via.port()).await;
    peer_a.addr = via;
    let (_b, mut rx_b, peer_b) = lab.ap(3, port(), server).await;
    let (dest_a, dest_b) = (peer_a.nwk.0, peer_b.nwk.0);
    coord.replace_peers(vec![peer_a, peer_b]).unwrap();
    let mut buf = [0; 1024];
    let mut held = None;
    let (mut data, mut acks) = (0, 0);
    let original = data_frame(dest_a, 0, true);
    let healthy = data_frame(dest_b, 0, true);
    let traffic = async {
        tokio::join!(
            coord.transmit(original.clone()),
            coord.transmit(healthy.clone())
        )
    };
    let impaired = async {
        loop {
            let (n, from) = relay.recv_from(&mut buf).await.unwrap();
            let packet = &buf[..n];
            let to = if from.port() == server {
                data += 1;
                match fault {
                    Fault::Partition => continue,
                    Fault::DropData if data == 1 => continue,
                    Fault::Reorder if data == 1 => {
                        held = Some(packet.to_vec());
                        continue;
                    }
                    _ => edge,
                }
            } else {
                assert_eq!(from.port(), edge);
                acks += 1;
                match fault {
                    Fault::NoReturnPath => continue,
                    Fault::DropAck if acks == 1 => continue,
                    Fault::DelayAck if acks > 1 => continue,
                    Fault::DelayAck => {
                        tokio::time::sleep(Duration::from_millis(65)).await;
                    }
                    _ => {}
                }
                server
            };
            relay.send_to(packet, ("127.0.0.1", to)).await.unwrap();
            if let Some(stale) = held.take() {
                relay.send_to(&stale, ("127.0.0.1", edge)).await.unwrap();
            }
        }
    };
    let (result, other) = tokio::select! {
        done = traffic => done,
        () = impaired => unreachable!(),
    };
    assert_eq!(other.unwrap(), TxResult::Acked);
    assert_eq!(rx_b.recv().await.unwrap().psdu, healthy.psdu);
    let partitioned = matches!(fault, Fault::Partition | Fault::NoReturnPath);
    assert_eq!(
        result.unwrap(),
        if partitioned {
            TxResult::NoAck
        } else {
            TxResult::Acked
        },
        "{fault:?}"
    );
    assert!(data >= 2, "{fault:?}: no retransmission");
    if partitioned {
        assert_eq!(data, 3, "retry budget");
    }
    if fault == Fault::NoReturnPath {
        assert!(acks > 0);
    }
    if fault == Fault::DropAck {
        assert!(acks >= 2);
    }
    if fault != Fault::Partition {
        assert_eq!(rx_a.recv().await.unwrap().psdu, original.psdu);
    }

    // Restore forwarding in both directions without replacing either session.
    // A distinct marker detects any duplicate or previously blocked delivery.
    let mut marker = original.clone();
    marker.psdu[2] += 1;
    let recover = async {
        assert_eq!(
            coord.transmit(marker.clone()).await.unwrap(),
            TxResult::Acked
        );
        assert_eq!(rx_a.recv().await.unwrap().psdu, marker.psdu);
        let reply = data_frame(0, dest_a, true);
        assert_eq!(a.transmit(reply.clone()).await.unwrap(), TxResult::Acked);
        assert_eq!(uplink.recv().await.unwrap().psdu, reply.psdu);
    };
    tokio::pin!(recover);
    loop {
        tokio::select! {
            () = &mut recover => break,
            received = relay.recv_from(&mut buf) => {
                let (n, from) = received.unwrap();
                let to = if from.port() == server { edge } else { server };
                relay.send_to(&buf[..n], ("127.0.0.1", to)).await.unwrap();
            }
        }
    }
    assert!(radio.sent.lock().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn managed_zls2_ethernet_faults_and_recovery() {
    for fault in [
        Fault::DropData,
        Fault::DropAck,
        Fault::DelayAck,
        Fault::Reorder,
        Fault::Partition,
        Fault::NoReturnPath,
    ] {
        tokio::time::timeout(Duration::from_secs(5), exercise_fault(fault))
            .await
            .unwrap_or_else(|_| panic!("{fault:?} timed out"));
    }
}
