# ADR 0008 — Record pilot observations on the hub

**Accepted 2026-12-14.** Run the [observer](../../integrations/zigbee2mqtt/README.md#managed-ap-inventory)
on the hub over loopback so it can collect data while the laptop is offline.
Keep production Slot 1 separate. The coordinator alone owns security state.

Record announcements, joins, leaves, neighbors and routes. Short addresses
can change. A router next hop and a child's parent describe different links.
Keep identities private and report sampling gaps alongside device statistics.

The observer shares the hub's power supply and has no boot service. It can
miss outages. Check heartbeats, storage and resource use when interpreting
[the pilot results](../hardware.md#physical-results).
