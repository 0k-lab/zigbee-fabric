//! A sleeping RCP can exercise the volatile address setter without a PAN.
use super::*;
use SpinelPropertyId::{Mac154Laddr, MacRawStreamEnabled, PhyEnabled};

/// The coordinator keeps its original radio's EUI after handover.
#[derive(Clone, Copy)]
pub struct ApIdentity {
    factory: Eui64,
    local: Eui64,
}

impl ApIdentity {
    pub fn new(factory: Eui64, local: Eui64) -> Result<Self, RadioError> {
        if factory == local
            || factory.0 == [0; 8]
            || factory.0 == [0xff; 8]
            || local.to_be_bytes()[0] & 3 != 2
        {
            return Err(RadioError::Rejected(
                "expected a distinct locally administered AP EUI and a valid factory EUI".into(),
            ));
        }
        Ok(Self { factory, local })
    }

    /// Both pins come from outside the restored state.
    pub fn check(&self, radio: Eui64, router: Eui64) -> Result<(), RadioError> {
        if radio != self.factory || router != self.local {
            return Err(RadioError::Rejected("AP identity mismatch".into()));
        }
        Ok(())
    }
}

async fn verify<R: Runtime>(
    client: &SpinelClient<R>,
    id: SpinelPropertyId,
    value: &[u8],
) -> Result<(), RadioError> {
    if client.prop_value_get(id).await.map_err(map_err)? != value {
        return Err(RadioError::Rejected(format!("unexpected {id:?} readback")));
    }
    Ok(())
}

pub(super) async fn set_verified<R: Runtime>(
    client: &SpinelClient<R>,
    id: SpinelPropertyId,
    value: &[u8],
) -> Result<(), RadioError> {
    let (response, echoed) = set_spinel_prop(client, id, value).await?;
    if response != id || echoed != value {
        return Err(RadioError::Rejected(format!(
            "unexpected {id:?} SET response"
        )));
    }
    verify(client, id, value).await
}

impl<R: Runtime> SpinelPhy<R> {
    async fn check_probe_idle(&self, pins: ApIdentity) -> Result<(), RadioError> {
        self.verify_idle().await?;
        verify(
            &self.client,
            SpinelPropertyId::Hwaddr,
            &pins.factory.to_be_bytes(),
        )
        .await?;
        verify(&self.client, Mac154Laddr, &[0; 8]).await
    }

    /// Only on a dedicated, fenced, idle RCP with a fresh link. Uses the
    /// OpenThread RADIO stack reset contract. Never starts RX, TX or a scan.
    pub async fn probe_ap_address(&self, pins: ApIdentity) -> Result<(), RadioError> {
        if self.diagnostics_only {
            return Err(RadioError::Rejected("diagnostics-only PHY".into()));
        }
        let _guard = self.client.lock_radio().await;
        self.client.set_close_when_unresponsive(true);
        let resets = self.subscribe_reset();
        let rx = self.subscribe_rx();
        let quiet = || {
            if !resets.0.state.lock().items.is_empty() || !rx.0.state.lock().items.is_empty() {
                return Err(RadioError::Rejected("unsolicited reset or raw RX".into()));
            }
            Ok(())
        };
        self.check_probe_idle(pins).await?;

        for _ in 0..2 {
            // LinkRaw::SetExtAddress needs an enabled SubMac. Enabling puts
            // it in sleep. Do not enable the raw receive stream.
            quiet()?;
            let result = async {
                set_verified(&self.client, PhyEnabled, &[1]).await?;
                verify(&self.client, MacRawStreamEnabled, &[0]).await?;
                set_verified(&self.client, Mac154Laddr, &pins.local.to_be_bytes()).await?;
                verify(
                    &self.client,
                    SpinelPropertyId::Hwaddr,
                    &pins.factory.to_be_bytes(),
                )
                .await?;
                verify(&self.client, MacRawStreamEnabled, &[0]).await
            }
            .await;

            // Even a rejected SET or bad readback needs cleanup. Don't
            // presume a reset on timeout or continue after a fault.
            set_verified(&self.client, PhyEnabled, &[0]).await?;
            self.verify_idle().await?;
            quiet()?;
            self.reset().await?;
            let event = R::timeout(Duration::from_secs(3), resets.0.recv())
                .await
                .map_err(|_| RadioError::Timeout)?
                .ok_or(RadioError::TransportClosed)?;
            if event.reason != format!("{:?}", SpinelStatus::ResetPowerOn) {
                return Err(RadioError::Rejected("unexpected stack reset reason".into()));
            }
            self.check_probe_idle(pins).await?;
            quiet()?;
            result?;
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "tokio"))]
mod tests;
