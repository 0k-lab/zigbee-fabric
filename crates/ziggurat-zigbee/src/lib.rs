// Modified for Zigbee Fabric by kricha in 2026.
#![no_std]

extern crate alloc;

pub mod aps;
pub mod beacon;
pub mod constants;
pub mod crypto;
pub mod debouncer;
pub mod flat_map;
pub mod gp;
pub mod nwk;
pub mod ring_buffer;
pub mod sends;
pub mod time;
pub mod zcl;
pub mod zdp;

pub use time::Instant;

/// Publish both inclusive ceilings only after their checkpoint is durable.
/// The first commit opts into enforcement. Subsequent commits cannot lower
/// either ceiling or disable enforcement for this network.
#[cfg(feature = "counter-leases")]
#[must_use]
pub fn commit_frame_counter_lease(
    nwk: &mut nwk::security::NwkSecurity,
    aps: &mut aps::security::ApsSecurity,
    nwk_limit: u32,
    aps_limit: u32,
) -> bool {
    if nwk_limit < nwk.outgoing_frame_counter()
        || aps_limit < aps.outgoing_frame_counter()
        || nwk.reserved_through.is_some_and(|old| nwk_limit < old)
        || aps.reserved_through.is_some_and(|old| aps_limit < old)
    {
        return false;
    }
    nwk.reserved_through = Some(nwk_limit);
    aps.reserved_through = Some(aps_limit);
    true
}

/// Failure to parse an NWK or APS frame (or one of its fields) off the wire.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ParseError {
    #[error("not enough data to parse {ty}")]
    UnexpectedEnd { ty: &'static str },
    #[error("{ty} is too long for its frame bound")]
    TooLong { ty: &'static str },
    #[error("invalid discriminant {got} for {ty}")]
    InvalidDiscriminant { ty: &'static str, got: u8 },
    #[error("{0} is not supported")]
    Unsupported(&'static str),
    #[error(transparent)]
    Bits(#[from] abstract_bits::FromBytesError),
    #[error(transparent)]
    Address(#[from] ziggurat_ieee_802154::ParseError),
    #[error(transparent)]
    Decrypt(#[from] crypto::DecryptionError),
}
