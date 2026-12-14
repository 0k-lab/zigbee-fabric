// Adapted from zigpy/ziggurat's protocol bridge (Apache-2.0).
// Modified for Zigbee Fabric by kricha in 2026.
//! Send results and public events shared by the pilot and standalone host.
use super::wire::*;
use alloc::vec::Vec;
use ziggurat_driver::zigbee_stack::{
    DeliveryError, DeviceLeaveReason, EnqueueError, NwkDeviceType, ZigbeeNotification,
};
use ziggurat_driver::ziggurat_zigbee::nwk::frame::NwkSecurityHeaderKeyId;
use ziggurat_ieee_802154::types::{Eui64, Nwk};

pub(super) fn enqueue_error(e: EnqueueError) -> Error {
    match e {
        EnqueueError::RateLimited { retry_in } => Error::rate_limited(retry_in),
        EnqueueError::NotStarted => Status::NotStarted.into(),
        EnqueueError::PayloadTooLong => Status::PayloadTooLong.into(),
        EnqueueError::SecurityUnavailable => Status::SecurityUnavailable.into(),
        EnqueueError::RouteDiscoverySuppressed => Status::NoRoute.into(),
    }
}

pub(super) const fn send_status(result: &Result<(), DeliveryError>) -> SendStatus {
    match result {
        Ok(()) => SendStatus::Success,
        Err(err) => match err {
            DeliveryError::RouteDiscoveryTimeout => SendStatus::RouteDiscoveryTimeout,
            DeliveryError::NwkNoAck { .. } => SendStatus::NwkNoAck,
            DeliveryError::CcaFailure => SendStatus::CcaFailure,
            DeliveryError::TransmitFailed(_) => SendStatus::TransmitFailed,
            DeliveryError::FrameTooLong => SendStatus::FrameTooLong,
            DeliveryError::ApsAckTimeout => SendStatus::ApsAckTimeout,
            DeliveryError::HandoffTimeout => SendStatus::HandoffTimeout,
            DeliveryError::IndirectExpired { .. } => SendStatus::IndirectExpired,
            DeliveryError::Cancelled => SendStatus::Cancelled,
            DeliveryError::Radio(_) => SendStatus::RadioError,
            DeliveryError::GpdfExpired => SendStatus::GpdfExpired,
            DeliveryError::GpdfReplaced => SendStatus::GpdfReplaced,
            // A missed window is retried until the GPDF expires, so it is only ever
            // the verdict of an expired GPDF
            DeliveryError::GpdfWindowMissed => SendStatus::GpdfExpired,
        },
    }
}

/// Only observer-safe events are projected. Both kinds of key changes stay local.
pub(super) fn notification_frame(update: &ZigbeeNotification) -> Option<Vec<u8>> {
    let notification = match update {
        ZigbeeNotification::ReceivedApsCommand {
            source,
            destination,
            group,
            profile_id,
            cluster_id,
            src_ep,
            dst_ep,
            lqi,
            rssi,
            aps_encrypted,
            data,
        } => Notification::ReceivedAps(ReceivedApsPayload {
            source: *source,
            destination: *destination,
            has_group: group.is_some(),
            aps_encrypted: *aps_encrypted,
            group: group.unwrap_or(0),
            profile_id: *profile_id,
            cluster_id: *cluster_id,
            src_ep: *src_ep,
            dst_ep: *dst_ep,
            lqi: *lqi,
            rssi: *rssi,
            data: data.clone(),
        }),
        ZigbeeNotification::DeviceJoined {
            nwk,
            ieee,
            parent,
            device_type,
            rx_on_when_idle,
        } => {
            let device_type = match device_type {
                Some(NwkDeviceType::Router) => ChildDeviceType::Router,
                Some(NwkDeviceType::EndDevice) => ChildDeviceType::EndDevice,
                // `None` (learned via a router's Update-Device) or the nonsensical
                // Coordinator both map to Unknown
                _ => ChildDeviceType::Unknown,
            };
            Notification::DeviceJoined(DeviceJoinedPayload {
                nwk: *nwk,
                ieee: *ieee,
                parent: *parent,
                flags: ChildFlags {
                    rx_on_when_idle: *rx_on_when_idle,
                    device_type,
                },
            })
        }
        ZigbeeNotification::DeviceLeft { nwk, ieee, reason } => {
            let (reason_code, rejoin, router, router_ieee) = match reason {
                DeviceLeaveReason::Announced { rejoin } => {
                    (LeaveReason::Announced, *rejoin, None, None)
                }
                DeviceLeaveReason::RouterReported {
                    router,
                    router_ieee,
                } => (
                    LeaveReason::RouterReported,
                    false,
                    Some(*router),
                    *router_ieee,
                ),
                DeviceLeaveReason::KeepaliveTimeout => {
                    (LeaveReason::KeepaliveTimeout, false, None, None)
                }
            };
            Notification::DeviceLeft(DeviceLeftPayload {
                nwk: *nwk,
                has_ieee: ieee.is_some(),
                rejoin,
                has_router_ieee: router_ieee.is_some(),
                ieee: ieee.unwrap_or(Eui64([0; 8])),
                reason: reason_code,
                router: router.unwrap_or(Nwk(0xFFFF)),
                router_ieee: router_ieee.unwrap_or(Eui64([0; 8])),
            })
        }
        ZigbeeNotification::ReceivedGpdf {
            mac_sequence_number,
            source_ieee,
            lqi,
            rssi,
            data,
        } => Notification::ReceivedGpdf(ReceivedGpdfPayload {
            mac_sequence_number: *mac_sequence_number,
            has_source_ieee: source_ieee.is_some(),
            source_ieee: source_ieee.unwrap_or(Eui64([0; 8])),
            lqi: *lqi,
            rssi: *rssi,
            data: data.clone(),
        }),
        ZigbeeNotification::FrameCounterUpdate { frame_counter } => {
            Notification::FrameCounter(FrameCounterPayload {
                frame_counter: *frame_counter,
            })
        }
        ZigbeeNotification::RouteRecord {
            destination,
            relays,
        } => Notification::RouteRecord(RouteRecordPayload {
            destination: *destination,
            relays: relays.clone(),
        }),
        ZigbeeNotification::ApsFrameCounterUpdate { frame_counter } => {
            Notification::ApsFrameCounter(ApsFrameCounterPayload {
                frame_counter: *frame_counter,
            })
        }
        ZigbeeNotification::ApsDecryptionFailure {
            source,
            source_ieee,
            frame_counter,
            key_id,
        } => {
            let key_id = match key_id {
                NwkSecurityHeaderKeyId::DataKey => KeyId::Data,
                NwkSecurityHeaderKeyId::NetworkKey => KeyId::Network,
                NwkSecurityHeaderKeyId::KeyTransportKey => KeyId::KeyTransport,
                NwkSecurityHeaderKeyId::KeyLoadKey => KeyId::KeyLoad,
            };
            Notification::ApsDecryptFailure(ApsDecryptFailPayload {
                source: *source,
                source_ieee: *source_ieee,
                frame_counter: *frame_counter,
                key_id,
            })
        }
        _ => return None,
    };
    notification.frame()
}
