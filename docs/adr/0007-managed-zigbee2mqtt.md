# ADR 0007 — Attach Zigbee2MQTT to the managed coordinator

**Accepted 2026-12-13.** Use a [pinned herdsman adapter](../../integrations/zigbee2mqtt/README.md)
to retain Zigbee2MQTT device interviews and converters. The coordinator
owns the PAN and reserves security counters. A client restoring network
state from its own backup could reuse those counters.

Connect over a protected loopback path. Check the key-free network summary,
channel and coordinator identity before resuming. Abort on mismatch. Store
interviews separately and use ZDO requests for live device information.

## Public client boundary

**Updated 2026-12-14.** Keep the [patches](../../integrations/zigbee2mqtt/stage.cjs)
as a pilot fixture only. A public deployment must work without maintaining
a Zigbee2MQTT fork. An optional Home Assistant app could host the
coordinator alone. It must have no dependency on an MQTT broker or client.

Expose one logical coordinator to one active application controller, such
as Zigbee2MQTT or ZHA. Multiplex AP traffic behind that interface. Deliver
device events and replies, correlate outbound requests with confirmations,
and keep AP diagnostics separate. A client reconnect must never form a
PAN, restore counters, export keys or reset the coordinator. Authenticate
remote clients and protect the channel before allowing network access.
Keep the existing privileged WebSocket on loopback.

Use `fabric` as the proposed client identifier. Keep `ziggurat` for the
existing pilot. The [local Rust stack](../licenses.md) descends from a
pinned Ziggurat revision. Upstream changes require deliberate review,
integration and regression tests. The client targets the Fabric protocol,
including its managed identity and AP inventory, independently of the
stack's implementation.

Once the repository is ready to demonstrate, propose the adapter to
zigbee-herdsman and coordinate configuration support in Zigbee2MQTT and
its HA app. Follow with a separate proposal for an external adapter
interface. Keep the first proposal independent of the second.
[Stock client checks](../evidence/clients.md) identify the current blockers.
