//! A sleeping RCP can exercise the volatile address setter without a PAN.
use super::*;
use SpinelPropertyId::{Mac154Laddr, MacRawStreamEnabled, PhyEnabled};
use SpinelPropertyId::{
    MacSrcMatchEnabled, MacSrcMatchExtendedAddresses, MacSrcMatchShortAddresses,
};
use ziggurat_spinel::{SpinelCommandId, packed_uint21_into, packed_uint21_to_bytes};

/// Pin the physical radio and its volatile MAC address independently.
#[derive(Clone, Copy)]
pub struct ApIdentity {
    pub(super) factory: Eui64,
    pub(super) local: Eui64,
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

fn check_value(
    id: SpinelPropertyId,
    operation: &str,
    expected: &[u8],
    observed: &[u8],
) -> Result<(), RadioError> {
    if observed == expected {
        return Ok(());
    }
    if id == SpinelPropertyId::PhyTxPower
        && let ([wanted], [actual]) = (expected, observed)
    {
        return Err(RadioError::Rejected(format!(
            "PHY power {operation} returned {} dBm, requested {} dBm",
            *actual as i8, *wanted as i8
        )));
    }
    Err(RadioError::Rejected(format!(
        "unexpected {id:?} {operation} response"
    )))
}

pub(super) async fn verify<R: Runtime>(
    client: &SpinelClient<R>,
    id: SpinelPropertyId,
    value: &[u8],
) -> Result<(), RadioError> {
    let observed = client.prop_value_get(id).await.map_err(map_err)?;
    check_value(id, "GET", value, &observed)
}

pub(super) async fn set_verified<R: Runtime>(
    client: &SpinelClient<R>,
    id: SpinelPropertyId,
    value: &[u8],
) -> Result<(), RadioError> {
    let (response, echoed) = set_spinel_prop(client, id, value).await?;
    if response != id {
        return Err(RadioError::Rejected(format!(
            "unexpected {id:?} SET response"
        )));
    }
    // The Slot 2 MG21 reports -11 dBm for the pilot's -10 dBm request.
    // Only accept this downward step and require an exact independent GET.
    if !(id == SpinelPropertyId::PhyTxPower
        && value == [(-10i8) as u8]
        && echoed == [(-11i8) as u8])
    {
        check_value(id, "SET", value, &echoed)?;
    }
    verify(client, id, &echoed).await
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
        self.probe_sleeping(pins, false).await
    }

    /// As above, also exercise the volatile pending-address tables.
    /// Requires an idle bench radio whose tables can be discarded.
    pub async fn probe_source_match(&self, pins: ApIdentity) -> Result<(), RadioError> {
        self.probe_sleeping(pins, true).await
    }

    async fn probe_sleeping(&self, pins: ApIdentity, source_match: bool) -> Result<(), RadioError> {
        if self.diagnostics_only || self.ap.is_some() {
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
        if source_match {
            verify(&self.client, MacSrcMatchEnabled, &[0]).await?;
        }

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
                if source_match {
                    exercise_source_match(&self.client).await?;
                }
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
            if source_match {
                verify(&self.client, MacSrcMatchEnabled, &[0]).await?;
            }
            quiet()?;
            result?;
        }
        Ok(())
    }
}

// An INSERT/REMOVE can mutate a list before a response is lost. Never
// retry it. SpinelProtocol checks the TID, command and full item echo.
async fn change_item<R: Runtime>(
    client: &SpinelClient<R>,
    command: SpinelCommandId,
    property: SpinelPropertyId,
    item: &[u8],
) -> Result<bool, RadioError> {
    let reply = client
        .send_command(
            command,
            |out| {
                packed_uint21_into(property as u32, out);
                out.extend(item);
            },
            |bytes| bytes.to_vec(),
        )
        .await
        .map_err(map_err)?;
    // An RCP short on reply buffers may substitute LAST_STATUS(OK).
    if reply.first() != Some(&0) || reply == [0, 0] {
        return Ok(true);
    }
    // EFR32's software match table returns OT_ERROR_NO_ADDRESS (10),
    // mapped by OpenThread to SPINEL_STATUS_STACK_NATIVE__BEGIN + 10.
    if command == SpinelCommandId::PropValueRemove
        && (reply == [0, SpinelStatus::ItemNotFound as u8]
            || reply[1..] == packed_uint21_to_bytes(16384 + 10))
    {
        return Ok(false);
    }
    Err(RadioError::Rejected(format!(
        "{property:?} {command:?} failed"
    )))
}

async fn exercise_source_match<R: Runtime>(client: &SpinelClient<R>) -> Result<(), RadioError> {
    use SpinelCommandId::{PropValueInsert, PropValueRemove};
    let short = Nwk(0x315a);
    let long = Eui64::from_be_bytes([0x02, 0x13, 0x7e, 0x7d, 4, 5, 6, 0x8b]);
    let items = [
        (MacSrcMatchShortAddresses, &short.to_bytes()[..]),
        (MacSrcMatchExtendedAddresses, &long.to_be_bytes()[..]),
    ];
    let result = async {
        set_verified(client, MacSrcMatchEnabled, &[1]).await?;
        write_frame_pending(client, &[short], &[long]).await?;
        for (id, item) in items {
            if !change_item(client, PropValueRemove, id, item).await? {
                return Err(RadioError::Rejected(format!("{id:?} SET item missing")));
            }
            if change_item(client, PropValueRemove, id, item).await? {
                return Err(RadioError::Rejected(
                    "source match membership inconclusive".into(),
                ));
            }
            change_item(client, PropValueInsert, id, item).await?;
            if !change_item(client, PropValueRemove, id, item).await? {
                return Err(RadioError::Rejected(format!("{id:?} INSERT item missing")));
            }
            change_item(client, PropValueInsert, id, item).await?;
        }
        write_frame_pending(client, &[], &[]).await?;
        for (id, item) in items {
            if change_item(client, PropValueRemove, id, item).await? {
                return Err(RadioError::Rejected(format!("{id:?} clear unconfirmed")));
            }
        }
        Ok(())
    }
    .await;

    // A rejected list SET may have applied a prefix. Attempt both clears
    // and disable even if an earlier operation failed, before PHY shutdown.
    let clear_short = set_match_table(client, MacSrcMatchShortAddresses, |_| {}).await;
    let clear_long = set_match_table(client, MacSrcMatchExtendedAddresses, |_| {}).await;
    set_verified(client, MacSrcMatchEnabled, &[0]).await?;
    clear_short?;
    clear_long?;
    result
}

#[cfg(all(test, feature = "tokio"))]
mod tests;
