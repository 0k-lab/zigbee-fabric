// Modified for Zigbee Fabric by kricha in 2026.
//! The platform layer: everything Ziggurat needs from the surrounding firmware, as
//! directly-linked `ziggurat_platform_*` C functions. The glue defines them; a
//! missing implementation is a link error. `include/ziggurat.h` is generated from
//! this file and `lib.rs` by cbindgen.

/// Radio programming, mirrored from `ziggurat_phy::RadioConfig` plus the derived
/// PAN-coordinator flag.
#[repr(C)]
pub struct ZigguratRadioConfig {
    pub channel: u8,
    pub tx_power_dbm: i8,
    pub short_address: u16,
    pub pan_id: u16,
    /// In `otExtAddress` byte order, ready for `otLinkSetExtendedAddress`.
    pub extended_address: [u8; 8],
    pub promiscuous: bool,
    pub rx_on_when_idle: bool,
}

/// `ziggurat_radio_tx_done` status values.
#[repr(u8)]
pub enum ZigguratTxStatus {
    Acked = 0,
    NoAck = 1,
    ChannelAccessFailure = 2,
    Aborted = 3,
    Failed = 4,
}

unsafe extern "C" {
    /// Enter the ESP-IDF/FreeRTOS recursive cross-core critical section.
    #[cfg(feature = "esp-idf")]
    pub fn ziggurat_platform_critical_enter();

    /// Leave the matching ESP-IDF/FreeRTOS critical section.
    #[cfg(feature = "esp-idf")]
    pub fn ziggurat_platform_critical_exit();

    /// Monotonic microseconds (otPlatTimeGet).
    pub fn ziggurat_platform_time_now_us() -> u64;

    /// Arm the one-shot timer for an absolute deadline in the time_now_us domain;
    /// UINT64_MAX cancels. Expiry must call `ziggurat_timer_fired`.
    pub fn ziggurat_platform_timer_arm(deadline_us: u64);

    /// Request a `ziggurat_process` call from the main loop soon
    /// (otSysEventSignalPending). Must be safe to call from within any
    /// `ziggurat_*` call.
    pub fn ziggurat_platform_wake();

    /// Fill `buf` with `len` random bytes (otPlatEntropyGet).
    pub fn ziggurat_platform_entropy(buf: *mut u8, len: usize);

    /// AES-128 ECB one-block encrypt of the 16-byte `block` with the 16-byte
    /// `key`, in place.
    pub fn ziggurat_platform_aes128_encrypt_block(key: *const u8, block: *mut u8);

    /// CCM* with a 16-byte `key` and a 13-byte `nonce` (sli_ccm_zigbee on EFR32).
    /// Encrypt: read `len` plaintext bytes from `input`, write ciphertext to
    /// `output` and the MIC to `tag`. Decrypt: the reverse, verifying `tag`;
    /// return nonzero on mismatch. `input`/`output` may alias.
    pub fn ziggurat_platform_ccm_crypt(
        encrypt: bool,
        key: *const u8,
        nonce: *const u8,
        auth: *const u8,
        auth_len: usize,
        input: *const u8,
        output: *mut u8,
        len: usize,
        tag: *mut u8,
        tag_len: usize,
    ) -> i32;

    /// Queue one control-protocol frame to the host (unsolicited PROP_VALUE_IS on
    /// the ziggurat stream property). Return false when the NCP buffer is full;
    /// call `ziggurat_host_send_ready` once space frees up.
    pub fn ziggurat_platform_host_send(data: *const u8, len: usize) -> bool;

    /// Program the radio for ziggurat's interface (otLinkRaw*). Nonzero = failure.
    pub fn ziggurat_platform_radio_configure(config: *const ZigguratRadioConfig) -> i32;

    /// Set RF power after a reset. The public AP permits only its lab setting.
    #[cfg(public_phy)]
    pub fn ziggurat_platform_radio_set_tx_power(dbm: i8) -> i32;

    /// Change the receive channel. Nonzero = failure.
    pub fn ziggurat_platform_radio_set_channel(channel: u8) -> i32;

    /// Enable or disable promiscuous reception. Nonzero = failure.
    pub fn ziggurat_platform_radio_set_promiscuous(promiscuous: bool) -> i32;

    /// Clear the source-address match table (frame-pending for sleepy children).
    pub fn ziggurat_platform_radio_src_match_clear();

    /// Add a short address to the source-address match table. Nonzero = failure.
    pub fn ziggurat_platform_radio_src_match_add_short(address: u16) -> i32;

    /// Add an extended address to the source-address match table. `address` is
    /// 8 bytes in `otExtAddress` order, ready for `otLinkRawSrcMatchAddExtEntry`.
    /// Nonzero = failure.
    pub fn ziggurat_platform_radio_src_match_add_ext(address: *const u8) -> i32;

    /// Submit one frame; `psdu` excludes the FCS (account for it in mLength).
    /// Completion must call `ziggurat_radio_tx_done`. One in flight at a time.
    /// The receiver returns to `rx_channel` afterwards.
    pub fn ziggurat_platform_radio_transmit(
        psdu: *const u8,
        len: usize,
        channel: u8,
        rx_channel: u8,
        csma_ca: bool,
        max_frame_retries: u8,
        max_csma_backoffs: u8,
        tx_delay: u32,
        tx_delay_base_time: u32,
    ) -> i32;

    /// Start an energy scan; completion must call
    /// `ziggurat_radio_energy_scan_done`. Nonzero = failure.
    pub fn ziggurat_platform_radio_energy_scan(channel: u8, duration_ms: u16) -> i32;

    /// The factory EUI-64, written to the 8-byte `out` exactly as
    /// `otPlatRadioGetIeeeEui64` reports it.
    pub fn ziggurat_platform_hw_eui64(out: *mut u8);

    /// Reboot the MCU. Must not return.
    pub fn ziggurat_platform_hard_reset();

    /// Fatal error: `msg` is the panic message (not NUL-terminated). Must record
    /// the message and reset; on EFR32 this routes through the OpenThread crash
    /// handler's assert machinery so the reset classifies as a crash. Must not
    /// return.
    pub fn ziggurat_platform_panic(msg: *const u8, len: usize);

    /// Post-mortem: describe the previous reset if it was abnormal (a panic,
    /// assert, or fault dump), writing up to `cap` UTF-8 bytes into `buf` and
    /// returning the length. Zero when the previous reset was clean or already
    /// reported.
    pub fn ziggurat_platform_last_reset(buf: *mut u8, cap: usize) -> usize;

    /// Read the durable router snapshot. With a null buffer, return its size.
    /// With a buffer, return bytes copied. Zero means blank, SIZE_MAX means invalid.
    #[cfg(feature = "esp-idf")]
    pub fn ziggurat_platform_state_read(buf: *mut u8, cap: usize) -> usize;

    /// Atomically replace the durable router snapshot. False leaves the prior
    /// committed snapshot intact.
    #[cfg(feature = "esp-idf")]
    pub fn ziggurat_platform_state_write(data: *const u8, len: usize) -> bool;
}

/// The public PHY needs the ACK's frame-pending bit for sleepy children.
/// Use a distinct symbol so a pilot object cannot silently drop the flag.
///
/// # Safety
/// `psdu` must point to `len` readable bytes without the FCS.
#[cfg(public_phy)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ziggurat_public_radio_rx(
    psdu: *const u8,
    len: usize,
    channel: u8,
    rssi: i8,
    lqi: u8,
    timestamp_us: u64,
    acked_frame_pending: bool,
) {
    use ziggurat_ieee_802154::{FCS_LENGTH, MAX_PHY_PACKET_SIZE};
    if psdu.is_null() || len > MAX_PHY_PACKET_SIZE - FCS_LENGTH {
        return;
    }
    let psdu = unsafe { core::slice::from_raw_parts(psdu, len) };
    if crate::zloe::receive_air(psdu) {
        ziggurat_phy_otlink::deliver_rx(
            psdu,
            channel,
            rssi,
            lqi,
            timestamp_us,
            acked_frame_pending,
        );
    }
}

/// The in-flight transmit finished.
#[unsafe(no_mangle)]
pub extern "C" fn ziggurat_radio_tx_done(status: ZigguratTxStatus) {
    use ziggurat_phy::TxResult;
    let result = match status {
        ZigguratTxStatus::Acked => TxResult::Acked,
        ZigguratTxStatus::NoAck => TxResult::NoAck,
        ZigguratTxStatus::ChannelAccessFailure => TxResult::ChannelAccessFailure,
        ZigguratTxStatus::Aborted => TxResult::Aborted,
        ZigguratTxStatus::Failed => TxResult::Failed,
    };
    ziggurat_phy_otlink::deliver_tx_result(result);
}

/// The energy scan finished with this peak RSSI.
#[unsafe(no_mangle)]
pub extern "C" fn ziggurat_radio_energy_scan_done(max_rssi_dbm: i8) {
    ziggurat_phy_otlink::deliver_energy_result(max_rssi_dbm);
}
