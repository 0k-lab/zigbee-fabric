# ADR 0010 — One repository for Zigbee Fabric

**Accepted 2026-12-14.** Keep the Rust stack, firmware, Zigbee2MQTT
adapter and shared tests together. A single revision captures compatible
versions and their [verification records](../evidence/monorepo.md).
Track [upstream changes and licenses](../licenses.md) explicitly.

**Coordinator experiment.** The [nested workspace](../../coordinator/)
pins public Ziggurat by commit and has its own lockfile. Both host
builds share the Fabric transport source. The root workspace keeps
the pilot stack during migration.
Fabric owns Ethernet transport, peer enrollment, host storage, hardware
adapters and client integration. Test upgrades in the [isolated trial](../evidence/upstream.md)
before changing the shipped stack. Retain the current implementation until
recovery, security, firmware and client tests pass on the candidate.

**2026-12-15.** Enforce [counter safety](../evidence/upstream.md#local-counter-guards)
in Fabric. Check outgoing counters at Ziggurat’s public crypto interface
and keep incoming NWK replay history at managed Ethernet ingress. This
keeps the pinned source intact at the cost of an extra authentication
and disk sync per accepted secured frame.

Shared tools must work in a fresh checkout with the documented dependencies.
Keep site automation and recovery helpers in ignored `.local/`. Store
sensitive records and retired prototypes privately. Record the next step
and open risks in [development status](../development.md).
