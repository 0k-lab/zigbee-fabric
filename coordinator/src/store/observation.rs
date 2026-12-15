//! The AP is the authenticated ZLS2 peer, independent of the NWK origin,
//! next hop and device parent. Observe packets, including APS retries.
use fabric_wire::IngressPayload;
use std::time::SystemTime;
use ziggurat_driver::ziggurat_zigbee::{
    aps::frame::{ApsFrame, parse_aps_frame},
    nwk::frame::NwkFrame,
    zcl::frame::{FrameType, ZclHeader},
};
use ziggurat_ieee_802154::types::Eui64;

pub(super) fn describe(ap: Eui64, frame: &NwkFrame) -> IngressPayload {
    let mut event = IngressPayload {
        ap,
        source: frame.nwk_header.source,
        source_ieee: frame.nwk_header.source_ieee.unwrap_or(Eui64([0; 8])),
        sequence: frame.nwk_header.sequence_number,
        kind: 0, // NWK only, including control frames and APS acknowledgements
        endpoint: 0,
        cluster: 0,
        observed_ms: SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64,
    };
    let Some(payload) = frame.payload.as_opaque() else {
        return event;
    };
    let (header, command) = match parse_aps_frame(payload) {
        Ok(ApsFrame::Data(data)) => {
            let command = if data.profile_id == 0x104 && data.source_endpoint != 0 {
                ZclHeader::parse(&data.asdu)
                    .ok()
                    .map(|(h, _)| h)
                    .filter(|h| h.frame_type == FrameType::Global && h.manufacturer_code.is_none())
                    .map(|h| h.command_id)
            } else {
                None
            };
            (data.header(), command)
        }
        Ok(ApsFrame::EncryptedData(data)) => (data.header, None),
        _ => return event,
    };
    event.endpoint = header.source_endpoint;
    event.cluster = header.cluster_id;
    event.kind = match command {
        Some(10) => 2, // Report Attributes header
        Some(1) => 3,  // Read Attributes Response header
        Some(11) => 4, // Default Response header
        _ => 1,        // other APS data, including encrypted or unknown payloads
    };
    event
}
