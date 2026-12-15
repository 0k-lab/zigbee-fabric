// Modified for Zigbee Fabric by kricha in 2026.
//! [`RadioPhy`] implemented over an OpenThread RCP via Spinel.

#![no_std]

extern crate alloc;

use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::time::Duration;

use embedded_io_async::{Read, Write};
use ziggurat_ieee_802154::types::{Eui64, Nwk};
use ziggurat_ieee_802154::{FCS_LENGTH, Ieee802154Frame, Msdu};
use ziggurat_phy::{
    ExclusiveRadio, RadioConfig, RadioError, RadioPhy, Receiver, ResetEvent, RxFrame, TxFrame,
    TxResult,
};
use ziggurat_runtime::runtime::{RtInstant, Runtime};
use ziggurat_runtime::sync::{Mutex, Notify};
use ziggurat_spinel::client::{
    ExclusiveRadio as SpinelRadioGuard, SpinelClient, SpinelError, SpinelRxFrame, SpinelTxFrame,
};
use ziggurat_spinel::{
    packed_uint21_deserialize, SpinelEvent, SpinelFramePropValueIs, SpinelMacPromiscuousMode,
    SpinelMacScanState, SpinelPropertyId, SpinelResetReason, SpinelStatus,
};

const ENERGY_SCAN_RESULT_TIMEOUT: Duration = Duration::from_secs(2);
const SPINEL_PROTOCOL_VERSION: (u32, u32) = (4, 3);
const SPINEL_CAP_CONFIG_RADIO: u32 = 34;
const SPINEL_CAP_MAC_RAW: u32 = 513;
const REQUIRED_RADIO_CAPS: u32 = (1 << 0) | (1 << 1) | (1 << 3);

mod access_point;
mod probe;
use access_point::AccessPoint;
pub use probe::ApIdentity;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpinelDiagnostics {
    pub protocol_version: (u32, u32),
    pub ncp_version: String,
    pub capabilities: Vec<u32>,
    pub radio_capabilities: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpinelLatencyStats {
    pub samples: usize,
    pub min_us: u64,
    pub p50_us: u64,
    pub p95_us: u64,
    pub p99_us: u64,
    pub max_us: u64,
}

fn summarize_latencies(mut samples: Vec<Duration>) -> Option<SpinelLatencyStats> {
    if samples.is_empty() {
        return None;
    }
    samples.sort_unstable();
    let micros = |duration: Duration| duration.as_micros().min(u128::from(u64::MAX)) as u64;
    let percentile = |percent: usize| samples[(samples.len() * percent).div_ceil(100) - 1];
    Some(SpinelLatencyStats {
        samples: samples.len(),
        min_us: micros(samples[0]),
        p50_us: micros(percentile(50)),
        p95_us: micros(percentile(95)),
        p99_us: micros(percentile(99)),
        max_us: micros(samples[samples.len() - 1]),
    })
}

fn decode_packed_list(mut bytes: &[u8]) -> Result<Vec<u32>, RadioError> {
    let mut values = Vec::new();
    while !bytes.is_empty() {
        let (value, remaining) = packed_uint21_deserialize(bytes)
            .map_err(|error| RadioError::Other(error.to_string()))?;
        values.push(value);
        bytes = remaining;
    }
    Ok(values)
}

fn validate_diagnostics(
    protocol_version: Vec<u32>,
    ncp_version: String,
    capabilities: Vec<u32>,
    radio_capabilities: Vec<u32>,
) -> Result<SpinelDiagnostics, RadioError> {
    let [major, minor] = protocol_version[..] else {
        return Err(RadioError::Rejected(format!(
            "malformed Spinel protocol version: {protocol_version:?}"
        )));
    };
    if (major, minor) != SPINEL_PROTOCOL_VERSION {
        return Err(RadioError::Rejected(format!(
            "Spinel protocol mismatch: expected {}.{}, got {major}.{minor}",
            SPINEL_PROTOCOL_VERSION.0, SPINEL_PROTOCOL_VERSION.1
        )));
    }

    for required in [SPINEL_CAP_CONFIG_RADIO, SPINEL_CAP_MAC_RAW] {
        if !capabilities.contains(&required) {
            return Err(RadioError::Rejected(format!(
                "RCP is missing required Spinel capability {required}"
            )));
        }
    }

    let [radio_capabilities] = radio_capabilities[..] else {
        return Err(RadioError::Rejected(format!(
            "malformed Spinel radio capabilities: {radio_capabilities:?}"
        )));
    };
    let missing = REQUIRED_RADIO_CAPS & !radio_capabilities;
    if missing != 0 {
        return Err(RadioError::Rejected(format!(
            "RCP is missing required radio capabilities {missing:#x}"
        )));
    }

    Ok(SpinelDiagnostics {
        protocol_version: (major, minor),
        ncp_version,
        capabilities,
        radio_capabilities,
    })
}

/// A bounded queue with one consumer. A push onto a full queue drops the item.
struct Queue<T> {
    state: Mutex<QueueState<T>>,
    ready: Notify,
    capacity: usize,
    /// What the items are, for the log.
    name: &'static str,
}

struct QueueState<T> {
    items: VecDeque<T>,
    closed: bool,
    /// Items dropped since the consumer last took one.
    dropped: u32,
}

impl<T> Queue<T> {
    fn new(name: &'static str, capacity: usize) -> Self {
        Self {
            state: Mutex::new(QueueState {
                items: VecDeque::with_capacity(capacity),
                closed: false,
                dropped: 0,
            }),
            ready: Notify::new(),
            capacity,
            name,
        }
    }

    fn push(&self, item: T) {
        {
            let mut state = self.state.lock();
            if state.closed {
                return;
            }
            if state.items.len() == self.capacity {
                state.dropped += 1;
                return;
            }
            state.items.push_back(item);
        }
        self.ready.notify_one();
    }

    fn clear(&self) {
        let mut state = self.state.lock();
        state.items.clear();
        state.dropped = 0;
    }

    /// End the stream: `recv` returns `None` once the queued items are consumed.
    fn close(&self) {
        self.state.lock().closed = true;
        self.ready.notify_one();
    }

    async fn recv(&self) -> Option<T> {
        loop {
            let dropped = {
                let mut state = self.state.lock();
                if let Some(item) = state.items.pop_front() {
                    Some((item, core::mem::take(&mut state.dropped)))
                } else if state.closed {
                    return None;
                } else {
                    None
                }
            };

            // Logged once per burst, when the consumer catches up, not once per item
            if let Some((item, dropped)) = dropped {
                if dropped > 0 {
                    tracing::warn!(
                        "Dropped {dropped} {}: the queue of {} was full",
                        self.name,
                        self.capacity
                    );
                }
                return Some(item);
            }
            self.ready.notified().await;
        }
    }
}

/// A subscribed stream, returned by `subscribe_*` and pulled by the driver.
pub struct QueueRx<T>(Arc<Queue<T>>);

impl<T: Send> Receiver<T> for QueueRx<T> {
    async fn recv(&mut self) -> Option<T> {
        self.0.recv().await
    }
}

/// The public PHY fans out each event to every subscriber. The pilot PHY
/// replaces the previous subscription when a new driver takes over.
struct SlotState<T> {
    queues: Vec<Weak<Queue<T>>>,
    closed: bool,
}

type Slot<T> = Mutex<SlotState<T>>;

const fn new_slot<T>() -> Slot<T> {
    Mutex::new(SlotState {
        queues: Vec::new(),
        closed: false,
    })
}

fn subscribe<T>(slot: &Slot<T>, name: &'static str, capacity: usize) -> QueueRx<T> {
    let queue = Arc::new(Queue::new(name, capacity));
    let mut slot = slot.lock();
    if slot.closed {
        queue.close();
        return QueueRx(queue);
    }
    #[cfg(not(public_phy))]
    let previous = slot.queues.pop().and_then(|q| q.upgrade());
    slot.queues.retain(|q| q.strong_count() != 0);
    slot.queues.push(Arc::downgrade(&queue));
    drop(slot);
    #[cfg(not(public_phy))]
    if let Some(previous) = previous {
        previous.close();
    }
    QueueRx(queue)
}

fn publish<T: Clone>(slot: &Slot<T>, item: T) {
    // A notification may wake a subscriber. Release the slot lock first.
    let queues: Vec<_> = slot
        .lock()
        .queues
        .iter()
        .filter_map(Weak::upgrade)
        .collect();
    for queue in queues {
        queue.push(item.clone());
    }
}

fn close_slot<T>(slot: &Slot<T>) {
    let queues = {
        let mut slot = slot.lock();
        slot.closed = true;
        core::mem::take(&mut slot.queues)
    };
    for queue in queues.iter().filter_map(Weak::upgrade) {
        queue.close();
    }
}

/// Where the Spinel client's unsolicited events land.
struct Streams {
    rx: Slot<RxFrame>,
    reset: Slot<ResetEvent>,
    energy: Queue<SpinelFramePropValueIs>,
}

impl Streams {
    /// The link ended: every stream ends once its queued items are consumed.
    fn close(&self) {
        close_slot(&self.rx);
        close_slot(&self.reset);
        self.energy.close();
    }

    fn deliver(&self, event: SpinelEvent, value: &[u8]) {
        match event {
            SpinelEvent::PropertyUpdate(property_id) => match property_id {
                SpinelPropertyId::StreamRaw => self.deliver_rx(value),
                SpinelPropertyId::MacEnergyScanResult => {
                    self.energy.push(SpinelFramePropValueIs {
                        property_id,
                        value: value.to_vec(),
                    });
                }
                // Expected for e.g. the MacScanState=IDLE update at the end of each
                // scanned channel
                property_id => tracing::debug!("Ignoring property update: {property_id:?}"),
            },
            SpinelEvent::Reset(status) => publish(
                &self.reset,
                ResetEvent {
                    reason: format!("{status:?}"),
                },
            ),
            SpinelEvent::Response(_) | SpinelEvent::LateResponse(_) => {
                unreachable!("responses stay inside the client")
            }
        }
    }

    fn deliver_rx(&self, value: &[u8]) {
        let Ok(frame) = SpinelRxFrame::from_bytes(value) else {
            return;
        };
        if frame.psdu.len() < FCS_LENGTH || frame.receive_error != 0 {
            return;
        }
        #[cfg(public_phy)]
        let acked_frame_pending = frame.acked_frame_pending();
        let mut psdu = frame.psdu;
        psdu.truncate(psdu.len() - FCS_LENGTH);
        publish(
            &self.rx,
            RxFrame {
                psdu,
                channel: frame.channel,
                rssi: frame.rssi,
                lqi: frame.lqi,
                timestamp_us: frame.timestamp_us,
                #[cfg(public_phy)]
                acked_frame_pending,
            },
        );
    }
}

struct CloseStreamsOnDrop<'a>(&'a Streams);

impl Drop for CloseStreamsOnDrop<'_> {
    fn drop(&mut self) {
        self.0.close();
    }
}

pub struct SpinelPhy<R: Runtime> {
    diagnostics_only: bool,
    ap: Option<Arc<AccessPoint>>,
    client: SpinelClient<R>,
    home_channel: Mutex<u8>,
    streams: Arc<Streams>,
}

impl<R: Runtime> Default for SpinelPhy<R> {
    fn default() -> Self {
        Self::new()
    }
}

impl<R: Runtime> SpinelPhy<R> {
    pub fn new() -> Self {
        Self::build(false, None)
    }

    /// Freshly reset RCP. Never configure, transmit, scan or deliver raw RX.
    pub fn diagnostics_only() -> Self {
        Self::build(true, None)
    }

    pub async fn verify_idle(&self) -> Result<(), RadioError> {
        for id in [SpinelPropertyId::PhyEnabled, SpinelPropertyId::MacRawStreamEnabled] {
            if self.client.prop_value_get(id).await.map_err(map_err)? != [0] {
                return Err(RadioError::Rejected(format!("unexpected {id:?} readback")));
            }
        }
        tracing::info!("MG21 control: PHY_ENABLED=0 MAC_RAW_STREAM_ENABLED=0");
        Ok(())
    }

    fn build(diagnostics_only: bool, ap: Option<Arc<AccessPoint>>) -> Self {
        let streams = Arc::new(Streams {
            rx: new_slot(),
            reset: new_slot(),
            energy: Queue::new("energy scan results", 8),
        });
        let client_streams = Arc::clone(&streams);
        let client_ap = ap.clone();

        Self {
            diagnostics_only,
            ap,
            client: SpinelClient::new(Box::new(move |event, value| {
                if let Some(ap) = &client_ap && !ap.accept(&event) {
                    return;
                }
                if diagnostics_only && matches!(event, SpinelEvent::PropertyUpdate(SpinelPropertyId::StreamRaw)) {
                    tracing::error!("MG21 control: unexpected raw RX");
                    return;
                }
                client_streams.deliver(event, value);
            })),
            home_channel: Mutex::new(11),
            streams,
        }
    }

    /// Drive the RCP link over its transport. Returns only when the transport fails;
    /// nothing else on this PHY makes progress unless this is running. Runs once per
    /// PHY: when it ends, returned or dropped, every stream ends too.
    pub async fn run<Rd: Read, Wr: Write>(&self, reader: Rd, writer: Wr) -> RadioError {
        let _closing = CloseStreamsOnDrop(&self.streams);
        self.run_link(reader, writer).await
    }

    /// Like [`Self::run`], but the streams stay open when it ends, so it can be called
    /// again with a new link. That run resets the radio, and the reset is delivered on
    /// the reset stream, so the radio gets reconfigured.
    pub async fn run_link<Rd: Read, Wr: Write>(&self, reader: Rd, writer: Wr) -> RadioError {
        map_err(self.client.run(reader, writer).await)
    }

    /// Make [`Self::run_link`] return once the radio stops answering, instead of
    /// reporting a reset. Off by default.
    pub fn set_close_when_unresponsive(&self, close: bool) {
        self.client.set_close_when_unresponsive(close);
    }

    /// Whether the radio sent anything over the current link, or the last one.
    pub fn rcp_answered(&self) -> bool {
        self.client.rcp_answered()
    }

    /// The radio's factory-programmed EUI64, readable before any network is configured.
    pub async fn hw_address(&self) -> Result<Eui64, RadioError> {
        self.client.get_hw_address().await.map_err(map_err)
    }

    /// Read and validate the RCP identity and the radio features this PHY relies on.
    pub async fn diagnostics(&self) -> Result<SpinelDiagnostics, RadioError> {
        let protocol_version = decode_packed_list(
            &self
                .client
                .prop_value_get(SpinelPropertyId::ProtocolVersion)
                .await
                .map_err(map_err)?,
        )?;
        let ncp_version = self.client.get_ncp_version().await.map_err(map_err)?;
        let capabilities = decode_packed_list(
            &self
                .client
                .prop_value_get(SpinelPropertyId::Caps)
                .await
                .map_err(map_err)?,
        )?;
        let radio_capabilities = decode_packed_list(
            &self
                .client
                .prop_value_get(SpinelPropertyId::RadioCaps)
                .await
                .map_err(map_err)?,
        )?;

        validate_diagnostics(
            protocol_version,
            ncp_version,
            capabilities,
            radio_capabilities,
        )
    }

    /// Measure read-only Spinel command round trips over the active RCP transport.
    pub async fn command_latency(&self, samples: usize) -> Result<SpinelLatencyStats, RadioError> {
        if samples == 0 {
            return Err(RadioError::Rejected("latency sample count is zero".into()));
        }
        let mut latencies = Vec::with_capacity(samples);
        for _ in 0..samples {
            let started = R::now();
            self.client
                .prop_value_get(SpinelPropertyId::ProtocolVersion)
                .await
                .map_err(map_err)?;
            latencies.push(R::now().saturating_duration_since(started));
        }
        summarize_latencies(latencies)
            .ok_or_else(|| RadioError::Other("latency sample set is empty".into()))
    }
}

/// Exclusive radio access over the Spinel client.
pub struct SpinelExclusive<'a, R: Runtime> {
    phy: &'a SpinelPhy<R>,
    guard: SpinelRadioGuard<'a, R>,
}

impl<R: Runtime> ExclusiveRadio for SpinelExclusive<'_, R> {
    async fn set_channel(&self, channel: u8) -> Result<(), RadioError> {
        if self.phy.diagnostics_only || self.phy.ap.is_some() {
            tracing::info!("MG21 control: blocked exclusive retune");
            return Err(RadioError::Rejected(format!("RF disabled")));
        }
        let (response, value) =
            set_spinel_prop(&self.phy.client, SpinelPropertyId::PhyChan, &[channel]).await?;
        if response != SpinelPropertyId::PhyChan {
            return Err(RadioError::Rejected(format!(
                "channel change to {channel} rejected: {response:?}={value:02X?}"
            )));
        }
        *self.phy.home_channel.lock() = channel;
        Ok(())
    }

    async fn transmit(&self, frame: TxFrame) -> Result<TxResult, RadioError> {
        if self.phy.diagnostics_only {
            tracing::info!("MG21 control: blocked exclusive TX");
            return Ok(TxResult::NoAck);
        }
        let home = *self.phy.home_channel.lock();
        if let Some(ap) = &self.phy.ap {
            ap.check_ready()?;
            if frame.channel.is_some_and(|c| c != home) {
                return Err(RadioError::Rejected("off-channel AP transmit".into()));
            }
        }
        let spinel_frame = tx_frame_to_spinel(frame, home);
        let status = self
            .guard
            .transmit_frame(&spinel_frame)
            .await
            .map_err(map_err)?;
        Ok(map_status(status))
    }
}

fn map_err(err: SpinelError) -> RadioError {
    match err {
        SpinelError::Timeout => RadioError::Timeout,
        SpinelError::TransportClosed | SpinelError::CancelledByReset => RadioError::TransportClosed,
        other => RadioError::Other(other.to_string()),
    }
}

const fn map_status(status: SpinelStatus) -> TxResult {
    match status {
        SpinelStatus::Ok => TxResult::Acked,
        SpinelStatus::NoAck => TxResult::NoAck,
        SpinelStatus::CcaFailure => TxResult::ChannelAccessFailure,
        SpinelStatus::StackNativeAbort => TxResult::Aborted,
        _ => TxResult::Failed,
    }
}

async fn set_spinel_prop<R: Runtime>(
    client: &SpinelClient<R>,
    id: SpinelPropertyId,
    value: &[u8],
) -> Result<(SpinelPropertyId, Vec<u8>), RadioError> {
    client.prop_value_set(id, value).await.map_err(map_err)
}

async fn set_match_table<R: Runtime>(
    client: &SpinelClient<R>,
    id: SpinelPropertyId,
    encode: impl Fn(&mut Vec<u8>) + Sync,
) -> Result<(), RadioError> {
    let (property, value) = client
        .prop_value_set_with(id, &encode)
        .await
        .map_err(map_err)?;
    // Write-only OpenThread tables return LAST_STATUS(OK). A readable
    // implementation may instead echo the property and its entire value.
    if property == SpinelPropertyId::LastStatus && value == [0] {
        return Ok(());
    }
    if property == id {
        let mut expected = Vec::new();
        encode(&mut expected);
        if value == expected {
            return Ok(());
        }
    }
    Err(RadioError::Rejected(format!(
        "unexpected {id:?} SET response"
    )))
}

async fn write_frame_pending<R: Runtime>(
    client: &SpinelClient<R>,
    short: &[Nwk],
    extended: &[Eui64],
) -> Result<(), RadioError> {
    set_match_table(
        client,
        SpinelPropertyId::MacSrcMatchShortAddresses,
        |value| {
            for nwk in short {
                value.extend(nwk.to_bytes());
            }
        },
    )
    .await?;
    set_match_table(
        client,
        SpinelPropertyId::MacSrcMatchExtendedAddresses,
        |value| {
            for eui64 in extended {
                value.extend(eui64.to_be_bytes());
            }
        },
    )
    .await
}

async fn apply_config<R: Runtime>(
    client: &SpinelClient<R>,
    config: &RadioConfig,
) -> Result<(), RadioError> {
    set_spinel_prop(client, SpinelPropertyId::PhyEnabled, &[1]).await?;
    set_spinel_prop(client, SpinelPropertyId::PhyChan, &[config.channel]).await?;
    #[cfg(not(public_phy))]
    set_spinel_prop(
        client,
        SpinelPropertyId::PhyTxPower,
        &[config.tx_power as u8],
    )
    .await?;

    let promiscuous = if config.promiscuous {
        SpinelMacPromiscuousMode::Full
    } else {
        SpinelMacPromiscuousMode::Off
    };
    set_spinel_prop(
        client,
        SpinelPropertyId::MacPromiscuousMode,
        &[promiscuous as u8],
    )
    .await?;

    // A SET can succeed at the transport layer while returning LAST_STATUS.
    // Require the configured address before enabling the raw stream.
    probe::set_verified(
        client,
        SpinelPropertyId::Mac154Laddr,
        &config.extended_address.to_be_bytes(),
    )
    .await?;
    set_spinel_prop(
        client,
        SpinelPropertyId::Mac154Saddr,
        &config.short_address.to_bytes(),
    )
    .await?;
    set_spinel_prop(
        client,
        SpinelPropertyId::Mac154Panid,
        &config.pan_id.to_bytes(),
    )
    .await?;
    set_spinel_prop(
        client,
        SpinelPropertyId::MacRxOnWhenIdleMode,
        &[config.rx_on_when_idle as u8],
    )
    .await?;
    set_spinel_prop(client, SpinelPropertyId::MacRawStreamEnabled, &[1]).await?;
    set_spinel_prop(client, SpinelPropertyId::MacSrcMatchEnabled, &[1]).await?;
    write_frame_pending(
        client,
        &config.frame_pending_short,
        &config.frame_pending_extended,
    )
    .await
}

fn tx_frame_to_spinel(frame: TxFrame, channel: u8) -> SpinelTxFrame {
    // The RCP's frame length must include the FCS.
    let mut psdu = frame.psdu;
    let fcs = Ieee802154Frame::<Msdu>::compute_fcs(&psdu).to_le_bytes();
    psdu.extend_from_slice(&fcs)
        .expect("the driver leaves room for the FCS");

    let tx_channel = frame.channel.unwrap_or(channel);

    // The fields are positional, so the receive channel needs the delay fields before
    // it. OT receives on the transmit channel after an off-channel frame unless told
    // otherwise; zero delay fields mean an untimed transmit.
    let (tx_delay, tx_delay_base_time, rx_channel_after_tx) = match frame.tx_at {
        Some(tx_at) => (
            Some(tx_at.delay_us),
            Some(tx_at.base_us as u32),
            Some(channel),
        ),
        None if tx_channel != channel => (Some(0), Some(0), Some(channel)),
        None => (None, None, None),
    };

    SpinelTxFrame {
        psdu,
        channel: Some(tx_channel),
        max_csma_backoffs: Some(frame.max_csma_backoffs),
        max_frame_retries: Some(frame.max_frame_retries),
        enable_csma_ca: Some(frame.csma_ca),
        is_header_updated: Some(true),
        is_a_retransmit: Some(false),
        is_security_processed: Some(frame.security_processed),
        tx_delay,
        tx_delay_base_time,
        rx_channel_after_tx,
        tx_power: None,
    }
}

impl<R: Runtime> RadioPhy for SpinelPhy<R> {
    type Exclusive<'a> = SpinelExclusive<'a, R>;
    type RxStream = QueueRx<RxFrame>;
    type ResetStream = QueueRx<ResetEvent>;

    #[cfg(public_phy)]
    async fn hw_eui64(&self) -> Result<Eui64, RadioError> {
        let factory = self.hw_address().await?;
        if self
            .ap
            .as_ref()
            .is_some_and(|ap| ap.pins.factory != factory)
        {
            return Err(RadioError::Rejected("AP factory identity mismatch".into()));
        }
        Ok(factory)
    }

    #[cfg(public_phy)]
    async fn set_tx_power(&self, dbm: i8) -> Result<(), RadioError> {
        let _radio = self.client.lock_radio().await;
        if self.diagnostics_only {
            return Err(RadioError::Rejected("diagnostics-only PHY".into()));
        }
        if let Some(ap) = &self.ap {
            ap.check_ready()?;
            // The verified value is pinned across every AP reset.
            if dbm != ap.tx_power {
                return Err(RadioError::Rejected("AP transmit power is pinned".into()));
            }
            return Ok(());
        }
        probe::set_verified(&self.client, SpinelPropertyId::PhyTxPower, &[dbm as u8]).await
    }

    async fn reset(&self) -> Result<(), RadioError> {
        if let Some(ap) = &self.ap {
            let _guard = self.client.lock_radio().await;
            return self.reset_ap(ap).await;
        }
        self.client.send_reset(SpinelResetReason::Stack);
        Ok(())
    }

    async fn reconfigure(&self, config: &RadioConfig) -> Result<(), RadioError> {
        let _radio = self.client.lock_radio().await;
        if self.diagnostics_only {
            return self.verify_idle().await;
        }
        if let Some(ap) = &self.ap {
            self.configure_ap(ap, config).await?;
        } else {
            apply_config(&self.client, config).await?;
        }
        *self.home_channel.lock() = config.channel;
        Ok(())
    }

    async fn lock(&self) -> SpinelExclusive<'_, R> {
        let guard = self.client.lock_radio().await;
        SpinelExclusive { phy: self, guard }
    }

    async fn set_frame_pending_table(
        &self,
        short: &[Nwk],
        extended: &[Eui64],
    ) -> Result<(), RadioError> {
        if self.diagnostics_only {
            return Ok(());
        }
        if let Some(ap) = &self.ap {
            let _guard = self.client.lock_radio().await;
            ap.check_ready()?;
            if let Err(error) = write_frame_pending(&self.client, short, extended).await {
                self.fail_ap(ap).await;
                return Err(error);
            }
            return ap.check_ready();
        }
        write_frame_pending(&self.client, short, extended).await
    }

    async fn transmit(&self, frame: TxFrame) -> Result<TxResult, RadioError> {
        if self.ap.is_some() {
            return self.lock().await.transmit(frame).await;
        }
        if self.diagnostics_only {
            tracing::info!("MG21 control: blocked TX");
            return Ok(TxResult::NoAck);
        }
        let home = *self.home_channel.lock();
        let spinel_frame = tx_frame_to_spinel(frame, home);
        let status = self
            .client
            .transmit_frame(&spinel_frame)
            .await
            .map_err(map_err)?;
        Ok(map_status(status))
    }

    async fn energy_detect(&self, channel: u8, duration: Duration) -> Result<i8, RadioError> {
        if self.diagnostics_only || self.ap.is_some() {
            tracing::info!("MG21 control: blocked scan");
            return Err(RadioError::Rejected(format!("RF disabled")));
        }
        let scan_period_ms = u16::try_from(duration.as_millis()).unwrap_or(u16::MAX);

        let max_rssi = {
            // Lock the radio for the duration of the energy detect scan
            let _radio = self.client.lock_radio().await;
            self.streams.energy.clear();

            set_spinel_prop(&self.client, SpinelPropertyId::MacScanMask, &[channel]).await?;
            set_spinel_prop(
                &self.client,
                SpinelPropertyId::MacScanPeriod,
                &scan_period_ms.to_le_bytes(),
            )
            .await?;

            let (response, value) = set_spinel_prop(
                &self.client,
                SpinelPropertyId::MacScanState,
                &[SpinelMacScanState::Energy as u8],
            )
            .await?;
            if response != SpinelPropertyId::MacScanState {
                return Err(RadioError::Rejected(format!(
                    "energy scan of channel {channel} rejected: {response:?}={value:02X?}"
                )));
            }

            let update = R::timeout(
                duration + ENERGY_SCAN_RESULT_TIMEOUT,
                self.streams.energy.recv(),
            )
            .await
            .map_err(|_| RadioError::Timeout)?
            .ok_or(RadioError::TransportClosed)?;

            let [scanned_channel, max_rssi] = update.value[..] else {
                return Err(RadioError::Other(format!(
                    "malformed energy scan result: {:02X?}",
                    update.value
                )));
            };

            if scanned_channel != channel {
                return Err(RadioError::Other(format!(
                    "energy scan result for wrong channel: {scanned_channel} != {channel}"
                )));
            }

            max_rssi as i8
        };

        let home = *self.home_channel.lock();
        set_spinel_prop(&self.client, SpinelPropertyId::PhyChan, &[home]).await?;
        Ok(max_rssi)
    }

    fn subscribe_rx(&self) -> QueueRx<RxFrame> {
        subscribe(&self.streams.rx, "received frames", 32)
    }

    fn subscribe_reset(&self) -> QueueRx<ResetEvent> {
        subscribe(&self.streams.reset, "reset events", 8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[cfg(feature = "tokio")]
    #[tokio::test]
    async fn raw_stream_delivers_valid_polls_and_reset_events_to_active_subscriptions() {
        let phy = SpinelPhy::<ziggurat_runtime::runtime::TokioRuntime>::new();
        let mut first = phy.subscribe_rx();
        let mut first_reset = phy.subscribe_reset();
        let mut second = phy.subscribe_rx();
        let mut second_reset = phy.subscribe_reset();
        // Data poll with FCS, ACKed frame pending, extended PHY and vendor structs.
        let mut raw = [
            12, 0, 0x63, 0x88, 0x66, 0x4b, 0x86, 0, 0, 0xe7, 0x4d, 4, 0x48, 0x65, // PSDU
            195, 128, 0x10, 0, // RSSI, noise and flags
            11, 0, 25, 211, 1, 0, 0, 0, 0, 0, 0, 0, 0xff, // PHY
            2, 0, 0, 0xff, // vendor
        ];
        for n in 0..raw.len() {
            phy.streams.deliver_rx(&raw[..n]);
        }
        raw[33] = 1; // Receive error, even though a PSDU was supplied.
        phy.streams.deliver_rx(&raw);
        raw[33] = 0;
        phy.streams.deliver_rx(&raw);
        raw[16] = 0;
        phy.streams.deliver_rx(&raw);
        phy.streams
            .deliver(SpinelEvent::Reset(SpinelStatus::ResetPowerOn), &[]);
        phy.streams.close();

        for (index, (rx, reset)) in [
            (&mut first, &mut first_reset),
            (&mut second, &mut second_reset),
        ]
        .into_iter()
        .enumerate()
        {
            if index != 0 || cfg!(public_phy) {
                for _pending in [true, false] {
                    let frame = rx.recv().await.unwrap();
                    assert_eq!(frame.psdu.as_slice(), &raw[2..12]);
                    assert_eq!((frame.channel, frame.lqi, frame.rssi), (25, 211, -61));
                    assert_eq!(frame.timestamp_us, 1);
                    #[cfg(public_phy)]
                    assert_eq!(frame.acked_frame_pending, _pending);
                }
                assert!(reset.recv().await.is_some());
            }
            assert!(rx.recv().await.is_none());
            assert!(reset.recv().await.is_none());
        }
        assert!(phy.subscribe_rx().recv().await.is_none());
    }

    #[test]
    fn test_full_queue_counts_what_it_drops() {
        let queue = Queue::new("items", 2);
        for item in 0..5 {
            queue.push(item);
        }

        let state = queue.state.lock();
        assert_eq!(state.items, [0, 1]);
        assert_eq!(state.dropped, 3);
    }

    #[test]
    fn test_validate_required_rcp_capabilities() {
        let diagnostics = validate_diagnostics(
            vec![4, 3],
            "test RCP".into(),
            vec![5, SPINEL_CAP_CONFIG_RADIO, SPINEL_CAP_MAC_RAW],
            vec![REQUIRED_RADIO_CAPS | (1 << 5)],
        )
        .unwrap();

        assert_eq!(diagnostics.protocol_version, (4, 3));
        assert_eq!(
            diagnostics.radio_capabilities,
            REQUIRED_RADIO_CAPS | (1 << 5)
        );
    }

    #[test]
    fn test_reject_missing_rcp_capability() {
        let error = validate_diagnostics(
            vec![4, 3],
            "test RCP".into(),
            vec![SPINEL_CAP_CONFIG_RADIO],
            vec![REQUIRED_RADIO_CAPS],
        )
        .unwrap_err();

        assert!(error.to_string().contains("513"));
    }

    #[test]
    fn test_reject_missing_radio_capability() {
        let error = validate_diagnostics(
            vec![4, 3],
            "test RCP".into(),
            vec![SPINEL_CAP_CONFIG_RADIO, SPINEL_CAP_MAC_RAW],
            vec![REQUIRED_RADIO_CAPS & !(1 << 0)],
        )
        .unwrap_err();

        assert!(error.to_string().contains("0x1"));
    }

    #[test]
    fn test_summarize_command_latency() {
        let stats = summarize_latencies(
            (1..=100)
                .rev()
                .map(Duration::from_micros)
                .collect(),
        )
        .unwrap();

        assert_eq!(stats.samples, 100);
        assert_eq!(stats.min_us, 1);
        assert_eq!(stats.p50_us, 50);
        assert_eq!(stats.p95_us, 95);
        assert_eq!(stats.p99_us, 99);
        assert_eq!(stats.max_us, 100);
        assert!(summarize_latencies(Vec::new()).is_none());
    }
}
