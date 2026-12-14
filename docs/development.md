# Development status

Updated 2026-12-14. The [Linux coordinator](adr/0009-coordinator-placement.md)
is the active design. The [hardware pilot](hardware.md) runs on a Linux guest
with two Ethernet APs. Keep production and lab identities separate.

## Next test

Verify a device using [Slot 2](evidence/hub-ap.md#live-ap) as its only radio path and check the guest after a
full host restart under separate approval. Repeat the [constrained load test](evidence/load.md#guest-resource-limits)
on native amd64. Separate the simulator's CPU budget from the coordinator's.
The [delivery tests](evidence/delivery.md) cover cross-zone traffic,
sleepy polls, Ethernet faults and the v2 coordinator snapshot.

```sh
cargo test --locked -p ziggurat-sim --test distributed -- --test-threads=1
```

Use the [full test guide](../tools/README.md) for the C peer and Zigbee2MQTT.
Keep failed traces and report the exact revision and workload.

## Software acceptance checks

- Start Linux without a radio. Verify one PAN and coordinator identity
  through Zigbee2MQTT before and after restart. Reject stale counters.
- Add, replace and revoke APs during traffic. Check each replay window,
  reject wrong-peer acknowledgements and verify unaffected devices.
- Verify cross-zone unicast, broadcast deduplication and loop prevention.
  Measure loss and latency during a partition and under saturation.
  [Recorded results](evidence/path1.md) distinguish peer and zone tests.

## Open risks

| Area | What remains to verify |
| --- | --- |
| Recovery | [Coordinator restart and encrypted export](evidence/recovery.md#bounded-coordinator-restarts) and [SLZB slot checks](evidence/esp-recovery.md) passed in software. Verify real power failure and independent rollback protection. Restoring every file can defeat local checks. |
| Capacity | [64 simulated APs](evidence/load.md#guest-resource-limits) delivered 2,032 reports under a shared two-CPU quota. A one-CPU quota exhausted retry budgets. Measure on native hardware. |
| Restart | Live v2 checkpoints require upgraded readers. Rapid restarts and bursts exceeding the 32-value APS margin can still collide with a receiver’s duplicate cache. |
| Lost AP | Ethernet revocation leaves PAN credentials on the device. Treat loss as a key exposure and verify secure replacement with fresh credentials. |
| Diagnostics | Virtual LQI 255 can describe a logical link. Preserve the reporting AP, observation time, parent and next hop. A readback can race a later command. |
| ZB-DL01 | [Reporting configuration](evidence/dimmer.md) returned unsupported command for OnOff and Level. Verify state by reading. |
| Radio coverage | Two active physical APs still need the [isolation and restart test](hardware.md#next-hardware-test). |
| Parent change | [One physical sensor](evidence/stability.md#sensor-parent-change) changed parents after relocation. Check the reverse move, delivery gap and former parent expiry. [64 simulated moves](evidence/scale.md) forced the radio link. |
| Guest handover | [One physical move](evidence/handover.md#physical-handover) worked. Prevent rollback of the guest disk and keep DHCP reservations stable. |
| AP maintenance | [Signed OTA](evidence/update.md#physical-ethernet-update) booted OTA1. Lost HTTP replies require independent verification. No automatic rollback. |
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
