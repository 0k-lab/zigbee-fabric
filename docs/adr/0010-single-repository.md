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

**2026-12-15.** Use an [in-place transfer](../evidence/lan.md#linux-rehearsal)
with one owner. The old service must [seal its final snapshot](../evidence/final-sync.md)
before conversion. The new host keeps the AP sessions and the existing
[managed client protocol](../evidence/upstream.md#managed-clients).
It cannot downgrade to the retired snapshot after spending counters.

**2026-12-15.** Replace fork components independently when both AP
targets build and the [compatibility checks](../evidence/upstream.md#ap-dependencies)
pass. Use the coordinator's pinned runtime and MAC codec. Keep AP key
redaction in [Fabric](../../crates/fabric-mac/src/lib.rs). Firmware
deployment requires separate approval.

**2026-12-15.** Build the [Linux router](../evidence/linux-ap.md)
as an optional role in the standalone workspace. Keep one role per
process because the crypto provider is global. Share the pilot snapshot
importer with the [ESP32-S3 firmware](../evidence/esp-port.md).
The [Slot 2 transfer](../evidence/linux-ap.md#physical-transfer) and
[signed SLZB update](../evidence/esp-port.md#physical-update) moved the
two enrolled APs in sequence. Keep each AP’s new state authoritative.
The earlier driver cannot resume it.

**2026-12-15.** The [enrolled ESP router](../evidence/esp-port.md)
uses the existing alternating NVS snapshots for network state and
one scalar per sender for frequent replay updates. Pin one network
key for the life of this record. This reduces bytes written per packet.
A different network key requires an explicit migration.

Shared tools must work in a fresh checkout with the documented dependencies.
Keep site automation and recovery helpers in ignored `.local/`. Store
sensitive records and retired prototypes privately. Record the next step
and open risks in [development status](../development.md).
