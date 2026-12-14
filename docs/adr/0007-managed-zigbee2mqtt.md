# ADR 0007 • Attach Zigbee2MQTT to the managed coordinator

**Accepted for the isolated experiment, 2026-12-13.**

The pilot uses Zigbee2MQTT. The mixed stack has a durable
coordinator, one Trust Center and a working remote router. Its baseline
API's network-info response includes secrets. Giving another application
permission to restore this state creates counter rollback risk.

Use a [pinned local herdsman adapter](../../integrations/zigbee2mqtt/README.md)
with the managed controller on an SSH-protected loopback path. Query a
key-free live network summary and the radio identity before returning
resumed. An inconsistent identity or channel aborts startup. Keep network
state and all counter reservations on their current owners. Device
interview metadata belongs in a separate Zigbee2MQTT database. Reuse
real ZDO requests to the local coordinator and remote devices.

ZHA is another client, but switching user integrations would change the
pilot workflow. Emulating EZSP would require translating a second
coordinator configuration and security model. Translating MQTT only
would bypass the herdsman device and converter ecosystem.

The prototype modifies pinned dependencies in a disposable cache.
Upgrades require another compatibility test. Client authentication,
device database migration, production lifetime and multi-AP admission
remain open. A functioning loopback client cannot establish RF behavior.

See [client tests](../../integrations/zigbee2mqtt/README.md) and [physical results](../../FEASIBILITY_REPORT.md).
