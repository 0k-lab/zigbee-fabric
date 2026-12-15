//! Deterministic in-process IEEE 802.15.4 medium for full-stack integration tests.
//!
//! The medium models only the boundary owned by a radio: channel filtering, addressed
//! MAC acknowledgements, receive metadata, and source-match programming. Zigbee
//! association, security, routing, duplicate rejection, and indirect delivery remain
//! in the production Ziggurat stack and ZLOE implementation.

use parking_lot::Mutex;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio::sync::mpsc;
use ziggurat_ieee_802154::types::{Eui64, Nwk};
use ziggurat_ieee_802154::{Ieee802154Address, Ieee802154Frame};
use ziggurat_phy::{
    ExclusiveRadio, RadioConfig, RadioError, RadioPhy, Receiver, ResetEvent, RxFrame, TxFrame,
    TxResult,
};

#[derive(Default)]
struct MediumState {
    next_id: u64,
    nodes: BTreeMap<u64, Weak<Node>>,
    links: BTreeSet<(u64, u64)>,
}

/// A deterministic RF graph. Links are bidirectional and frames are never randomly
/// lost; partition and overlap are explicit graph changes made by the test.
#[derive(Clone, Default)]
pub struct SimMedium(Arc<Mutex<MediumState>>);

impl SimMedium {
    pub fn radio(&self) -> SimRadio {
        let node = {
            let mut state = self.0.lock();
            let id = state.next_id;
            state.next_id += 1;
            let node = Arc::new(Node::new(id));
            state.nodes.insert(id, Arc::downgrade(&node));
            node
        };
        SimRadio {
            medium: self.clone(),
            node,
            #[cfg(public_phy)]
            factory: None,
        }
    }

    /// Make two radios hear each other. Calling it again is idempotent.
    pub fn connect(&self, a: &SimRadio, b: &SimRadio) {
        let pair = ordered(a.node.id, b.node.id);
        self.0.lock().links.insert(pair);
    }

    /// Remove a radio link without disturbing either endpoint's state.
    pub fn disconnect(&self, a: &SimRadio, b: &SimRadio) {
        let pair = ordered(a.node.id, b.node.id);
        self.0.lock().links.remove(&pair);
    }

    fn recipients(&self, source: u64) -> Vec<Arc<Node>> {
        let mut state = self.0.lock();
        state.nodes.retain(|_, node| node.strong_count() != 0);
        state
            .links
            .iter()
            .filter_map(|&(a, b)| {
                let other = if a == source {
                    b
                } else if b == source {
                    a
                } else {
                    return None;
                };
                state.nodes.get(&other)?.upgrade()
            })
            .collect()
    }
}

const fn ordered(a: u64, b: u64) -> (u64, u64) {
    if a < b { (a, b) } else { (b, a) }
}

struct Node {
    id: u64,
    config: Mutex<Option<RadioConfig>>,
    rx: Mutex<Option<mpsc::Sender<RxFrame>>>,
    reset: Mutex<Option<mpsc::Sender<ResetEvent>>>,
    pending_short: Mutex<Vec<Nwk>>,
    pending_extended: Mutex<Vec<Eui64>>,
    transmitted: Mutex<Vec<Vec<u8>>>,
}

impl Node {
    fn new(id: u64) -> Self {
        Self {
            id,
            config: Mutex::new(None),
            rx: Mutex::new(None),
            reset: Mutex::new(None),
            pending_short: Mutex::new(Vec::new()),
            pending_extended: Mutex::new(Vec::new()),
            transmitted: Mutex::new(Vec::new()),
        }
    }

    fn addressed_by(&self, address: Option<Ieee802154Address>) -> bool {
        let config = self.config.lock();
        let Some(config) = config.as_ref() else {
            return false;
        };
        match address {
            Some(Ieee802154Address::Nwk(nwk)) => nwk == config.short_address,
            Some(Ieee802154Address::Eui64(eui64)) => eui64 == config.extended_address,
            None => false,
        }
    }
}

/// One radio attached to a [`SimMedium`]. Clones are the same hardware endpoint, which
/// lets a standards-speaking device actor hand the radio to a full stack after join.
#[derive(Clone)]
pub struct SimRadio {
    medium: SimMedium,
    node: Arc<Node>,
    #[cfg(public_phy)]
    factory: Option<Eui64>,
}

impl SimRadio {
    #[cfg(public_phy)]
    pub fn with_factory(mut self, factory: Eui64) -> Self {
        self.factory = Some(factory);
        self
    }

    pub fn id(&self) -> u64 {
        self.node.id
    }

    pub fn transmitted(&self) -> Vec<Vec<u8>> {
        self.node.transmitted.lock().clone()
    }

    pub fn frame_pending_for(&self, ieee: Eui64) -> bool {
        self.node.pending_extended.lock().contains(&ieee)
    }

    async fn send(&self, frame: TxFrame) -> Result<TxResult, RadioError> {
        let channel = frame
            .channel
            .or_else(|| self.node.config.lock().as_ref().map(|c| c.channel))
            .ok_or_else(|| RadioError::Rejected("radio is not configured".into()))?;
        self.node.transmitted.lock().push(frame.psdu.to_vec());

        let parsed = Ieee802154Frame::from_bytes_without_fcs(&frame.psdu)
            .map_err(|_| RadioError::Rejected("invalid 802.15.4 frame".into()))?;
        let header = parsed.header();
        let ack_requested = header.frame_control.ack_request;
        let destination = header.dest_address;
        let recipients: Vec<_> = self
            .medium
            .recipients(self.node.id)
            .into_iter()
            .filter(|node| {
                node.config
                    .lock()
                    .as_ref()
                    .is_some_and(|config| config.channel == channel)
            })
            .collect();

        let mut acked = false;
        for node in recipients {
            let addressed = node.addressed_by(destination);
            if ack_requested && !addressed {
                continue;
            }
            let sink = node.rx.lock().clone();
            if let Some(sink) = sink {
                let _ = sink
                    .send(RxFrame {
                        psdu: frame.psdu.clone(),
                        channel,
                        rssi: -40,
                        lqi: 255,
                        timestamp_us: 0,
                        #[cfg(public_phy)]
                        acked_frame_pending: addressed
                            && match header.src_address {
                                Some(Ieee802154Address::Eui64(id)) => {
                                    node.pending_extended.lock().contains(&id)
                                }
                                Some(Ieee802154Address::Nwk(id)) => {
                                    node.pending_short.lock().contains(&id)
                                }
                                None => false,
                            },
                    })
                    .await;
                acked |= addressed;
            }
        }

        Ok(if !ack_requested || acked {
            TxResult::Acked
        } else {
            TxResult::NoAck
        })
    }
}

pub struct SimReceiver<T>(mpsc::Receiver<T>);

impl<T: Send> Receiver<T> for SimReceiver<T> {
    async fn recv(&mut self) -> Option<T> {
        self.0.recv().await
    }
}

pub struct SimExclusive(SimRadio);

impl ExclusiveRadio for SimExclusive {
    async fn set_channel(&self, channel: u8) -> Result<(), RadioError> {
        let mut config = self.0.node.config.lock();
        let config = config
            .as_mut()
            .ok_or_else(|| RadioError::Rejected("radio is not configured".into()))?;
        config.channel = channel;
        Ok(())
    }

    async fn transmit(&self, frame: TxFrame) -> Result<TxResult, RadioError> {
        self.0.send(frame).await
    }
}

impl RadioPhy for SimRadio {
    type Exclusive<'a> = SimExclusive;
    type RxStream = SimReceiver<RxFrame>;
    type ResetStream = SimReceiver<ResetEvent>;

    #[cfg(public_phy)]
    async fn hw_eui64(&self) -> Result<Eui64, RadioError> {
        self.factory
            .ok_or_else(|| RadioError::Rejected("simulated radio".into()))
    }

    #[cfg(public_phy)]
    async fn set_tx_power(&self, _: i8) -> Result<(), RadioError> {
        Ok(())
    }

    async fn reset(&self) -> Result<(), RadioError> {
        let sink = { self.node.reset.lock().clone() };
        if let Some(sink) = sink {
            let _ = sink
                .send(ResetEvent {
                    reason: "simulated reset".into(),
                })
                .await;
        }
        Ok(())
    }

    async fn reconfigure(&self, config: &RadioConfig) -> Result<(), RadioError> {
        *self.node.config.lock() = Some(config.clone());
        *self.node.pending_short.lock() = config.frame_pending_short.clone();
        *self.node.pending_extended.lock() = config.frame_pending_extended.clone();
        Ok(())
    }

    async fn set_frame_pending_table(
        &self,
        short: &[Nwk],
        extended: &[Eui64],
    ) -> Result<(), RadioError> {
        *self.node.pending_short.lock() = short.to_vec();
        *self.node.pending_extended.lock() = extended.to_vec();
        Ok(())
    }

    async fn transmit(&self, frame: TxFrame) -> Result<TxResult, RadioError> {
        self.send(frame).await
    }

    async fn energy_detect(&self, _: u8, _: Duration) -> Result<i8, RadioError> {
        Ok(-100)
    }

    async fn lock(&self) -> Self::Exclusive<'_> {
        SimExclusive(self.clone())
    }

    fn subscribe_rx(&self) -> Self::RxStream {
        let (tx, rx) = mpsc::channel(256);
        *self.node.rx.lock() = Some(tx);
        SimReceiver(rx)
    }

    fn subscribe_reset(&self) -> Self::ResetStream {
        let (tx, rx) = mpsc::channel(8);
        *self.node.reset.lock() = Some(tx);
        SimReceiver(rx)
    }
}
