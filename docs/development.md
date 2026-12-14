# Development status

Updated 2026-12-14. The [Linux coordinator](adr/0009-coordinator-placement.md)
is the active design. A separate [hardware pilot](hardware.md) uses a hub
and one remote radio. Keep production and lab identities separate.

## Next test

Investigate intermittent delivery to sleepy devices after AP re-enrollment
and stack restart. Also trace a missed network acknowledgement during
the two-zone simulation. The [regression record](evidence/monorepo.md#observations)
contains failed and passing runs. Collect poll, queue, acknowledgement and
disk timings under concurrent load on durable Linux storage.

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
| Recovery | A partial state write can prevent startup. A full rollback can bypass local counter checks. Test interrupted writes, power loss and an independent rollback safeguard. |
| Capacity | The [64-peer trial](evidence/path1.md) measured transport sessions. Saturate one AP and measure delivery through others. Record latency, queue depth, address conflicts, memory and admission failures. |
| Lost AP | Ethernet revocation leaves PAN credentials on the device. Treat loss as a key exposure and verify secure replacement with fresh credentials. |
| Diagnostics | Virtual LQI 255 can describe a logical link. Preserve the reporting AP, observation time, parent and next hop. A readback can race a later command. |
| Radio coverage | Two active physical APs still need the [isolation and restart test](hardware.md#next-hardware-test). |

## Pilot safety

Keep SMHUB Slot 1 untouched. Do not restart the shared hub, reflash the
pilot or reuse an old snapshot. Only the hub has current pilot state.
The observer has no automatic startup after power loss. Verify ownership
and journal freshness before separately approved hardware work.
Site procedures and archived records stay private.

## Release checks

Use a clean checkout. Review commit identity, secrets, dependency terms
and [distribution obligations](licenses.md). Keep lab archives out of releases.
