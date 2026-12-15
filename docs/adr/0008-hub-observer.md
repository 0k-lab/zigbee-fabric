# ADR 0008 — Record pilot observations on the hub

**Historical placement, 2026-12-14.** The [observer](../../integrations/zigbee2mqtt/README.md#managed-ap-inventory)
originally used loopback on the hub to collect data while the laptop was
offline. It now runs on the [Linux guest](0009-coordinator-placement.md)
with the coordinator. See [guest surveys](../evidence/stability.md).
Keep production Slot 1 separate. The coordinator alone owns security state.

Record announcements, joins, leaves, neighbors and routes. Short addresses
can change. A router next hop and a child's parent describe different links.
Keep identities private and report sampling gaps alongside device statistics.

The original observer shared the hub's power supply and had no boot
service. It could miss outages. Check heartbeats, storage and resource
use when interpreting [the pilot results](../hardware.md#physical-results).
