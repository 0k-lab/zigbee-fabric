# ADR 0010 — One repository for Zigbee Fabric

**Accepted 2026-12-14.** Keep the Rust stack, firmware, Zigbee2MQTT
adapter and shared tests together. A single revision captures compatible
versions and their [verification records](../evidence/monorepo.md).
Track [upstream changes and licenses](../licenses.md) explicitly.

Shared tools must work in a fresh checkout with the documented dependencies.
Keep site automation and recovery helpers in ignored `.local/`. Store
sensitive records and retired prototypes privately. Record the next step
and open risks in [development status](../development.md).
