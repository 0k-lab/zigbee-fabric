# ADR 0007 — Attach Zigbee2MQTT to the managed coordinator

**Accepted 2026-12-13.** Use a [pinned herdsman adapter](../../integrations/zigbee2mqtt/README.md)
to retain Zigbee2MQTT device interviews and converters. The coordinator
owns the PAN and reserves security counters. A client restoring network
state from its own backup could reuse those counters.

Connect over a protected loopback path. Check the key-free network summary,
channel and coordinator identity before resuming. Abort on mismatch. Store
interviews separately and use ZDO requests for live device information.

The adapter patches pinned packages in a disposable directory. Repeat
compatibility tests on upgrades. See [physical results](../hardware.md#physical-results).
Client authentication and migration of existing databases remain open.
