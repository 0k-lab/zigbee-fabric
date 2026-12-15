// Adapted from Ziggurat's types.rs for Zigbee Fabric by kricha in 2026.
//! Keep the pilot's key redaction while using the public MAC codec unchanged.
#![no_std]

pub use ziggurat_ieee_802154::*;

pub mod types {
    use core::fmt;
    pub use ziggurat_ieee_802154::types::{Address, Eui64, FromHexError, Nwk, PanId, format_hex};
    use ziggurat_ieee_802154::{ParseError, types::Key as UpstreamKey};

    // The public Key's Debug prints all 16 bytes. Keep the same wire layout
    // so derived Debug implementations in the AP stack are safe by default.
    #[derive(Clone, Eq, PartialEq)]
    #[abstract_bits::abstract_bits]
    pub struct Key(pub [u8; 16]);

    impl Key {
        pub fn try_from_hex(text: &str) -> Result<Self, FromHexError> {
            UpstreamKey::try_from_hex(text).map(|key| Self(key.0))
        }

        pub fn from_hex(text: &str) -> Self {
            Self::try_from_hex(text).unwrap()
        }

        pub const fn from_string(text: &[u8; 16]) -> Self {
            Self(*text)
        }

        pub const fn from_bytes(bytes: &[u8]) -> Result<Self, ParseError> {
            match UpstreamKey::from_bytes(bytes) {
                Ok(key) => Ok(Self(key.0)),
                Err(err) => Err(err),
            }
        }

        pub const fn to_bytes(&self) -> [u8; 16] {
            self.0
        }
    }

    impl fmt::Debug for Key {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("Key([redacted])")
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;
    use super::types::Key;
    use super::{Ieee802154Frame, MAX_MAC_PAYLOAD_SIZE, ParseError};

    #[test]
    fn key_roundtrip_and_redaction() {
        let bytes = *b"0123456789abcdef";
        let key = Key::try_from_hex("30313233343536373839616263646566").unwrap();
        assert_eq!(key.to_bytes(), bytes);
        assert_eq!(Key::from_bytes(&bytes).unwrap(), key);
        assert!(Key::from_bytes(&bytes[..15]).is_err());
        assert_eq!(alloc::format!("{key:?}"), "Key([redacted])");
    }

    #[test]
    fn mac_payload_must_fit_after_decoding() {
        let mut frame = [0; 3 + MAX_MAC_PAYLOAD_SIZE + 1];
        frame[0] = 1; // Data frame with no addressing fields.
        assert!(Ieee802154Frame::from_bytes_without_fcs(&frame[..frame.len() - 1]).is_ok());
        assert!(matches!(
            Ieee802154Frame::from_bytes_without_fcs(&frame),
            Err(ParseError::InvalidLength { .. })
        ));
    }
}
