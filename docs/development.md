# Development status

Updated 2026-12-15. The [Linux coordinator](adr/0009-coordinator-placement.md)
is the active design. The [hardware pilot](hardware.md) runs on a Linux guest
with two Ethernet APs. The [rolling day](evidence/stability.md#rolling-day-ending-2026-12-15-151945-utc)
covered six devices. Keep production and lab identities separate.

## Source and deployment

The [standalone host](../coordinator/) and both pilot APs use public
Ziggurat at `86662bd`. The [root workspace](../crates/README.md) still
supports new labs and transfer tests. Never resume a retired snapshot.
The [cleanup checks](evidence/monorepo.md#repository-cleanup) cover source
changes since `2137834`. TLS enrollment, key rotation and packet observation
remain offline experiments. The guest observer is configured for regular surveys.

## Roadmap

| When | Work and acceptance criteria |
| --- | --- |
| Now | [Offline rotation](evidence/rotation.md#counter-floors-and-a-missed-update) covers rollback of all three node files. A [sleeping child rejoined](evidence/rotation.md#public-driver-rejoin) through a simulated AP with joins closed. Protect the independent records across power loss and verify individual Trust Center keys before enabling any live rotation. Track [NWK and APS limits](evidence/counter-status.md#standalone-coordinator) separately. |
| In parallel | Compare the [two-AP pilot](evidence/lan.md#physical-transfer) with the previous 24 hours. Separate client errors, gaps in observation and device leaves. Keep the pilot running during offline work. |
| In parallel | Validate the [packet observer](evidence/ingress.md) on hardware after the uninterrupted test. Measure overhead, journal retention and gaps. Keep [Fabric Panel](adr/0012-fabric-panel.md) read-only in the design. |
| Before publication | [Independent coordinator](adr/0007-managed-zigbee2mqtt.md). Demonstrate attach, join, command, report and reconnect without exposing keys or transferring PAN ownership. |
| Once the repository is ready to demonstrate | Propose `fabric` to zigbee-herdsman, then propose external adapters separately. Verify with a stock client once supported. |
| With approval | Prove isolated delivery and [power recovery](#next-test) one component at a time. |
| Next | [AP enrollment](evidence/enrollment.md) passed in-memory TLS and replacement tests. Check compatibility across vendors, durable reservations after power loss and replacement during real traffic. Verify [issuance](evidence/issuance.md) on new hardware when available. |
| After client compatibility | Verify [Home Assistant options](../integrations/zigbee2mqtt/README.md#home-assistant-deployment-options). Keep packaging optional. Check stable entity IDs, commands, physical reports, availability and restart. |
| Maintenance | Allow brief downtime. Update one component at a time, check state compatibility, preserve PAN and counters and verify delivery without pairing again. Defer unattended, seamless updates. |
| After the first public build | [Benchmark](evidence/load.md#guest-resource-limits) the coordinator alone on native amd64 at 0.5, 1 and 2 CPU, with a separate traffic generator. |
| After the flows pass | Migrate one noncritical room first. Verify automations, coverage and recovery before moving further. Keep an explicit way back for each device. |

## Next test

Preserve 24 hours of observations after the
[second AP update](evidence/esp-port.md#physical-update). For client latency
use a separate window after the [queue change](evidence/dimmer.md#two-channel-queue).
Record interruptions or missing coverage before comparing the windows.
Keep subsequent deployment and power tests separate.

Verify a device using [Slot 2](evidence/hub-ap.md#live-ap) as its only
radio path. For a separate power test, first verify the installed build
and recovery procedure. With approval, cut PoE only to the SLZB. Record
its last traffic, downtime, reconnect, first device report and command
readback through that AP. Check unchanged PAN and identities, forward
counters and no re-pairing. Track the unaffected zone throughout.
Test a guest restart separately. A shared host outage needs separate
approval. Keep the production hub powered.

The [delivery tests](evidence/delivery.md) cover cross-zone traffic,
sleepy polls, Ethernet faults and the v2 coordinator snapshot.

```sh
cargo test --locked -p ziggurat-sim --test distributed -- --test-threads=1
```

Use the [full test guide](../tools/README.md) for the C peer and Zigbee2MQTT.
Keep failed traces and report the exact revision and workload.

## Software acceptance checks

- Start Linux without a radio, client or broker. Verify one PAN and
  coordinator identity across client and host restarts. Reject stale counters.
- Add, replace and revoke APs during traffic. Check each replay window,
  reject wrong-peer acknowledgements and verify unaffected devices.
- Verify cross-zone unicast, broadcast deduplication and loop prevention.
  Measure loss and latency during a partition and under saturation.
  [Recorded results](evidence/path1.md) distinguish peer and zone tests.

## Open risks

| Area | What remains to verify |
| --- | --- |
| AP dependencies | Both [Slot 2](evidence/linux-ap.md#physical-transfer) and the [SLZB](evidence/esp-port.md#physical-update) now use the public driver. Migration is one-way. [One simulated AP restart](evidence/monorepo.md#repository-cleanup) timed out waiting for an APS acknowledgement. Check the first message on restart, sleepy polls, NVS latency, SLZB drops and heap under load. |
| Upstream compatibility | [First commands](evidence/upstream.md#pilot-ap-compatibility) passed with a temporary parent hint in simulation. Test [cold admission](evidence/upstream.md#managed-clients) with APs coming online at different times, guard latency and process loss under traffic. Verify a supervised restart of the new host on hardware. Use [transfer-aware tools](operations.md#transferred-pan). Keep the old owner fenced. |
| Recovery | [Backup verification](evidence/recovery.md#transferred-backup-verification) rejects stale archives against current stopped records. A simultaneous rollback defeats this check. Verify independent freshness and [SLZB power recovery](evidence/esp-recovery.md#startup-diagnostics). |
| Capacity | [64 simulated APs](evidence/load.md#guest-resource-limits) delivered 2,032 reports under a shared two-CPU quota. A one-CPU quota exhausted retry budgets. Measure on native hardware. |
| Key rotation | The [offline witnesses](evidence/rotation.md#counter-floors-and-a-missed-update) still live in memory. Verify secure storage, link-key enrollment and sleeping devices on hardware. The deployed firmware and host lack live rotation. |
| Restart | Live v2 checkpoints require upgraded readers. Rapid restarts and bursts exceeding the 32-value APS margin can still collide with a receiver’s duplicate cache. |
| Lost AP | Ethernet revocation leaves PAN credentials on the device. Treat loss as a key exposure and verify secure replacement with fresh credentials. |
| Diagnostics | [Authenticated ingress](evidence/ingress.md) names the Ethernet AP for a secured NWK packet in simulation. Short addresses can be reused. APS delivery lacks a shared packet ID. Older journals cannot recover this information. |
| ZB-DL01 | [Reporting configuration](evidence/dimmer.md) returned unsupported command for OnOff and Level. Verify state by reading. |
| Radio coverage | Two active physical APs still need the [isolation and restart test](hardware.md#next-hardware-test). |
| Parent change | [One physical sensor](evidence/stability.md#sensor-parent-change) changed parents after relocation. Check the reverse move, delivery gap and former parent expiry. [64 simulated moves](evidence/scale.md) forced the radio link. |
| Guest handover | [One physical move](evidence/handover.md#physical-handover) worked. Prevent rollback of the guest disk and keep DHCP reservations stable. |
| AP maintenance | The [latest signed update](evidence/esp-port.md#physical-update) booted OTA0. Verify running and selected slots independently after lost HTTP replies. No automatic rollback. |
| Hub reuse | [Slot 2 startup](evidence/hub-restart.md) is enabled after verified clean stops only. Verify full boot and local ACK timing without disrupting production. |
| Failover | [Both paths recovered](evidence/stability.md) with radio overlap. Initial requests failed. Measure convergence under sustained traffic and test isolated zones. |

## Pilot safety

Only the guest holds current coordinator state. The previous hub state
is retired. Never restart that instance or replay an old snapshot. Keep
SMHUB Slot 1 untouched. Monitor the guest's autonomous journal from
2026-12-14 14:52 UTC. Separate planned maintenance from connectivity
loss and keep incomplete samples visible. Site details stay private.

## Release checks

Use a clean checkout. Review commit identity, secrets, dependency terms
and [distribution obligations](licenses.md). Keep lab archives out of releases.
