// Modified for Zigbee Fabric by kricha in 2026.
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use ziggurat_ieee_802154::types::{Eui64, Nwk, PanId};
use ziggurat_phy::*;

#[derive(Default)]
pub struct FakeState {
    pub configured: Mutex<Option<RadioConfig>>,
    pub sent: Mutex<Vec<Vec<u8>>>,
    pub rx: Mutex<Option<mpsc::Sender<RxFrame>>>,
}

pub struct FakeRadio(pub Arc<FakeState>);

pub struct Rx<T>(mpsc::Receiver<T>);
impl<T: Send> Receiver<T> for Rx<T> {
    async fn recv(&mut self) -> Option<T> {
        self.0.recv().await
    }
}
pub struct NoExclusive;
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
    async fn reconfigure(&self, config: &RadioConfig) -> Result<(), RadioError> {
        *self.0.configured.lock() = Some(config.clone());
        Ok(())
    }
    async fn set_frame_pending_table(
        &self,
        short: &[Nwk],
        extended: &[Eui64],
    ) -> Result<(), RadioError> {
        if let Some(config) = self.0.configured.lock().as_mut() {
            config.frame_pending_short = short.to_vec();
            config.frame_pending_extended = extended.to_vec();
        }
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

pub fn config(eui: u8, nwk: u16) -> RadioConfig {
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
pub fn data_frame(dst: u16, src: u16, ack: bool) -> TxFrame {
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
