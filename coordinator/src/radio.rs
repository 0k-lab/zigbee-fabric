//! Inner PHY for the software coordinator. Managed ZLOE owns all traffic.
//! The driver still requires a reset notification before it starts the PAN.

use std::time::Duration;
use tokio::sync::{Mutex, MutexGuard, watch};
use ziggurat_ieee_802154::types::{Eui64, Nwk};
use ziggurat_phy::{
    ExclusiveRadio, RadioConfig, RadioError, RadioPhy, Receiver, ResetEvent, RxFrame, TxFrame,
    TxResult,
};

pub(crate) struct EthernetOnly {
    eui: Eui64,
    resets: watch::Sender<u64>,
    exclusive: Mutex<()>,
}

impl EthernetOnly {
    pub(crate) fn new(eui: Eui64) -> Self {
        Self {
            eui,
            resets: watch::channel(0).0,
            exclusive: Mutex::new(()),
        }
    }
}

// A generation count preserves consecutive resets even when a listener is
// asleep. All reset reasons are identical and no event queue can grow.
pub(crate) struct Resets {
    generation: watch::Receiver<u64>,
    seen: u64,
}

impl Receiver<ResetEvent> for Resets {
    async fn recv(&mut self) -> Option<ResetEvent> {
        while *self.generation.borrow_and_update() == self.seen {
            self.generation.changed().await.ok()?;
        }
        self.seen = self.seen.wrapping_add(1);
        Some(ResetEvent {
            reason: "software coordinator reset".into(),
        })
    }
}

pub(crate) struct NoFrames(watch::Receiver<u64>);

impl Receiver<RxFrame> for NoFrames {
    async fn recv(&mut self) -> Option<RxFrame> {
        // No local frames. Close the stream only when the PHY goes away.
        while self.0.changed().await.is_ok() {}
        None
    }
}

fn no_radio() -> RadioError {
    RadioError::Rejected("no local radio".into())
}

pub(crate) struct Exclusive<'a> {
    _guard: MutexGuard<'a, ()>,
}

impl ExclusiveRadio for Exclusive<'_> {
    async fn set_channel(&self, _: u8) -> Result<(), RadioError> {
        Err(no_radio())
    }

    async fn set_promiscuous(&self, _: bool) -> Result<(), RadioError> {
        Err(no_radio())
    }

    async fn transmit(&self, _: TxFrame) -> Result<TxResult, RadioError> {
        Err(no_radio())
    }
}

impl RadioPhy for EthernetOnly {
    type Exclusive<'a> = Exclusive<'a>;
    type RxStream = NoFrames;
    type ResetStream = Resets;

    async fn reset(&self) -> Result<(), RadioError> {
        self.resets.send_modify(|n| *n = n.wrapping_add(1));
        Ok(())
    }

    async fn hw_eui64(&self) -> Result<Eui64, RadioError> {
        Ok(self.eui)
    }

    async fn reconfigure(&self, _: &RadioConfig) -> Result<(), RadioError> {
        Err(no_radio())
    }

    async fn set_tx_power(&self, _: i8) -> Result<(), RadioError> {
        Err(no_radio())
    }

    async fn set_frame_pending_table(&self, _: &[Nwk], _: &[Eui64]) -> Result<(), RadioError> {
        Err(no_radio())
    }

    async fn energy_detect(&self, _: u8, _: Duration) -> Result<i8, RadioError> {
        Err(no_radio())
    }

    async fn transmit(&self, frame: TxFrame) -> Result<TxResult, RadioError> {
        self.lock().await.transmit(frame).await
    }

    async fn lock(&self) -> Self::Exclusive<'_> {
        Exclusive {
            _guard: self.exclusive.lock().await,
        }
    }

    fn subscribe_rx(&self) -> Self::RxStream {
        NoFrames(self.resets.subscribe())
    }

    fn subscribe_reset(&self) -> Self::ResetStream {
        let generation = self.resets.subscribe();
        let seen = *generation.borrow();
        Resets { generation, seen }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn each_listener_gets_only_resets_since_subscription() {
        let radio = EthernetOnly::new(Eui64([1; 8]));
        let mut frames = radio.subscribe_rx();
        radio.reset().await.unwrap();
        let mut first = radio.subscribe_reset();
        radio.reset().await.unwrap();
        let mut second = radio.subscribe_reset();
        radio.reset().await.unwrap();
        assert!(second.recv().await.is_some());
        drop(radio);
        assert!(first.recv().await.is_some());
        assert!(first.recv().await.is_some());
        assert!(first.recv().await.is_none());
        assert!(second.recv().await.is_none());
        assert!(frames.recv().await.is_none());
    }

    #[tokio::test]
    async fn no_rf_fallback() {
        let eui = Eui64([1; 8]);
        let radio = EthernetOnly::new(eui);
        assert_eq!(radio.hw_eui64().await.unwrap(), eui);
        let frame = TxFrame {
            psdu: Default::default(),
            channel: None,
            csma_ca: false,
            max_frame_retries: 0,
            max_csma_backoffs: 0,
            security_processed: false,
            tx_at: None,
        };
        assert!(radio.transmit(frame.clone()).await.is_err());
        assert!(radio.energy_detect(15, Duration::ZERO).await.is_err());
        assert!(radio.set_tx_power(0).await.is_err());
        let exclusive = radio.lock().await;
        assert!(exclusive.set_channel(15).await.is_err());
        assert!(exclusive.set_promiscuous(true).await.is_err());
        assert!(exclusive.transmit(frame).await.is_err());
    }
}
