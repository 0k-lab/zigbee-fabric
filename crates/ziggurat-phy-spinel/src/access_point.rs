//! A pinned AP stays unavailable until the entire RCP configuration is
//! verified. The caller must fence other owners and lease counters first.
use super::*;
use SpinelPropertyId::*;
use probe::{set_verified, verify};

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Idle,
    Configuring,
    Ready,
    Failed,
    Stopping,
}

pub(super) struct AccessPoint {
    pub(super) pins: ApIdentity,
    // The public driver sets power after reconfigure. Program and verify
    // the enrolled value before enabling the raw stream, even on reset.
    #[cfg(public_phy)]
    pub(super) tx_power: i8,
    stage: Mutex<Stage>,
    stopped: Queue<SpinelStatus>,
}

impl AccessPoint {
    pub(super) fn accept(&self, event: &SpinelEvent) -> bool {
        match event {
            SpinelEvent::PropertyUpdate(StreamRaw) => *self.stage.lock() == Stage::Ready,
            SpinelEvent::Reset(status) => {
                let mut stage = self.stage.lock();
                match *stage {
                    Stage::Stopping => {
                        drop(stage);
                        self.stopped.push(*status);
                        return false;
                    }
                    Stage::Configuring | Stage::Failed => *stage = Stage::Failed,
                    _ => *stage = Stage::Idle,
                }
                true
            }
            _ => true,
        }
    }

    pub(super) fn check_ready(&self) -> Result<(), RadioError> {
        if *self.stage.lock() == Stage::Ready {
            Ok(())
        } else {
            Err(RadioError::Rejected("AP radio unavailable".into()))
        }
    }
}

impl<R: Runtime> SpinelPhy<R> {
    /// Use a separately provisioned short address and a distinct MAC on
    /// the former coordinator's RCP. Never run a second owner on this UART.
    pub fn access_point(pins: ApIdentity, #[cfg(public_phy)] tx_power: i8) -> Self {
        let ap = AccessPoint {
            pins,
            #[cfg(public_phy)]
            tx_power,
            stage: Mutex::new(Stage::Idle),
            stopped: Queue::new("AP stop reset", 2),
        };
        let phy = Self::build(false, Some(Arc::new(ap)));
        phy.client.set_close_when_unresponsive(true);
        phy
    }

    /// A failed configuration cannot be retried by the driver's recovery loop.
    pub fn access_point_failed(&self) -> bool {
        self.ap
            .as_ref()
            .is_some_and(|ap| *ap.stage.lock() == Stage::Failed)
    }

    pub(super) async fn reset_ap(&self, ap: &AccessPoint) -> Result<(), RadioError> {
        if *ap.stage.lock() != Stage::Idle {
            return Err(RadioError::Rejected("AP reset requires idle radio".into()));
        }
        verify(&self.client, Hwaddr, &ap.pins.factory.to_be_bytes()).await?;
        self.verify_idle().await?;
        self.client.send_reset(SpinelResetReason::Stack);
        Ok(())
    }

    async fn program_ap(&self, ap: &AccessPoint, config: &RadioConfig) -> Result<(), RadioError> {
        let c = &self.client;
        ap.pins
            .check(self.hw_address().await?, config.extended_address)?;
        if !(1..=0xfff7).contains(&config.short_address.0)
            || config.pan_id.0 == 0xffff
            || !(11..=26).contains(&config.channel)
            || config.promiscuous
            || !config.rx_on_when_idle
        {
            return Err(RadioError::Rejected(
                "invalid AP radio configuration".into(),
            ));
        }

        self.verify_idle().await?;
        verify(c, Mac154Laddr, &[0; 8]).await?;
        if *ap.stage.lock() != Stage::Configuring {
            return Err(RadioError::Rejected("reset during AP preflight".into()));
        }
        set_verified(c, PhyEnabled, &[1]).await?;
        set_verified(c, PhyChan, &[config.channel]).await?;
        #[cfg(public_phy)]
        let power = ap.tx_power;
        #[cfg(not(public_phy))]
        let power = config.tx_power;
        set_verified(c, PhyTxPower, &[power as u8]).await?;
        set_verified(c, MacPromiscuousMode, &[0]).await?;
        set_verified(c, Mac154Laddr, &config.extended_address.to_be_bytes()).await?;
        set_verified(c, Mac154Saddr, &config.short_address.to_bytes()).await?;
        set_verified(c, Mac154Panid, &config.pan_id.to_bytes()).await?;
        // This property is SET-only in the OpenThread RADIO dispatcher.
        let (id, value) = set_spinel_prop(c, MacRxOnWhenIdleMode, &[1]).await?;
        if !((id == LastStatus && value == [0]) || (id == MacRxOnWhenIdleMode && value == [1])) {
            return Err(RadioError::Rejected("RX-on-idle rejected".into()));
        }
        set_verified(c, MacSrcMatchEnabled, &[1]).await?;
        write_frame_pending(
            c,
            &config.frame_pending_short,
            &config.frame_pending_extended,
        )
        .await?;
        verify(c, Hwaddr, &ap.pins.factory.to_be_bytes()).await?;
        verify(c, MacRawStreamEnabled, &[0]).await?;
        if *ap.stage.lock() != Stage::Configuring {
            return Err(RadioError::Rejected("reset during AP configuration".into()));
        }
        // Until this last SET the raw radio is asleep. Host RX and TX
        // stay blocked through the separate GET.
        set_verified(c, MacRawStreamEnabled, &[1]).await?;
        let mut stage = ap.stage.lock();
        if *stage != Stage::Configuring {
            return Err(RadioError::Rejected("reset while enabling AP".into()));
        }
        *stage = Stage::Ready;
        Ok(())
    }

    pub(super) async fn configure_ap(
        &self,
        ap: &AccessPoint,
        config: &RadioConfig,
    ) -> Result<(), RadioError> {
        {
            let mut stage = ap.stage.lock();
            if *stage != Stage::Idle {
                return Err(RadioError::Rejected(
                    "AP requires a fresh reset before configuration".into(),
                ));
            }
            *stage = Stage::Configuring;
        }
        if let Err(error) = self.program_ap(ap, config).await {
            self.fail_ap(ap).await;
            return Err(error);
        }
        Ok(())
    }

    pub(super) async fn fail_ap(&self, ap: &AccessPoint) {
        *ap.stage.lock() = Stage::Failed;
        if let Err(error) = self.disable_ap(ap).await {
            tracing::error!("AP shutdown unconfirmed: {error}");
        }
    }

    async fn disable_ap(&self, ap: &AccessPoint) -> Result<(), RadioError> {
        let c = &self.client;
        verify(c, Hwaddr, &ap.pins.factory.to_be_bytes()).await?;
        if self.verify_idle().await.is_err() {
            // Even a rejected clear must not prevent the PHY shutdown.
            let raw = set_verified(c, MacRawStreamEnabled, &[0]).await;
            let short = set_match_table(c, MacSrcMatchShortAddresses, |_| {}).await;
            let long = set_match_table(c, MacSrcMatchExtendedAddresses, |_| {}).await;
            let matching = set_verified(c, MacSrcMatchEnabled, &[0]).await;
            set_verified(c, PhyEnabled, &[0]).await?;
            raw?;
            short?;
            long?;
            matching?;
        }
        self.verify_idle().await
    }

    /// Terminal. Stop traffic first and keep the transport alive until
    /// this returns. The stack keeps its original reset subscription.
    pub async fn stop_access_point(&self) -> Result<(), RadioError> {
        let ap = self
            .ap
            .as_ref()
            .ok_or_else(|| RadioError::Rejected("not an AP".into()))?;
        let _guard = self.client.lock_radio().await;
        *ap.stage.lock() = Stage::Stopping;
        // A table clear may have failed. Still clear the working MAC by
        // reset, but never issue that reset on an unverified radio.
        let disabled = self.disable_ap(ap).await;
        if disabled.is_err() {
            verify(&self.client, Hwaddr, &ap.pins.factory.to_be_bytes()).await?;
        }
        ap.stopped.clear();
        self.client.send_reset(SpinelResetReason::Stack);
        let status = R::timeout(Duration::from_secs(3), ap.stopped.recv())
            .await
            .map_err(|_| RadioError::Timeout)?
            .ok_or(RadioError::TransportClosed)?;
        if status != SpinelStatus::ResetPowerOn {
            return Err(RadioError::Rejected("unexpected AP shutdown reset".into()));
        }
        self.verify_idle().await?;
        verify(&self.client, Hwaddr, &ap.pins.factory.to_be_bytes()).await?;
        verify(&self.client, Mac154Laddr, &[0; 8]).await?;
        verify(&self.client, MacSrcMatchEnabled, &[0]).await?;
        disabled
    }
}

#[cfg(all(test, feature = "tokio"))]
mod tests;
