# Development status

Updated 2026-12-14. The [Linux coordinator](adr/0009-coordinator-placement.md)
is the active design. A separate [hardware pilot](hardware.md) uses a hub
and one remote radio. Keep production and lab identities separate.

## Next test

Check [guest startup](evidence/guest.md) under systemd in a dedicated
unprivileged LXC. Repeat the [load test](evidence/load.md) under CPU and
I/O contention. Record queue depth, disk latency and recovery time.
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
| Recovery | [Interrupted writes](evidence/recovery.md) are covered in software. Test real power cuts and an independent rollback safeguard. Restoring every file can defeat local checks. |
| Capacity | Bursts covered 64 simulated APs. Repeated reports covered eight on a Linux volume. Test overload, resource limits and address conflicts. Transport ACKs alone cannot establish application delivery. |
| Restart | Live v2 checkpoints require upgraded readers. Rapid restarts and bursts exceeding the 32-value APS margin can still collide with a receiver’s duplicate cache. |
| Lost AP | Ethernet revocation leaves PAN credentials on the device. Treat loss as a key exposure and verify secure replacement with fresh credentials. |
| Diagnostics | Virtual LQI 255 can describe a logical link. Preserve the reporting AP, observation time, parent and next hop. A readback can race a later command. |
| ZB-DL01 | [OnOff reporting setup](evidence/delivery.md#mixed-hardware-update) and one [post-maintenance neighbor query](evidence/update.md#ethernet-return) timed out. Compare a fresh state read with the next table query before diagnosing loss. |
| Radio coverage | Two active physical APs still need the [isolation and restart test](hardware.md#next-hardware-test). |
| Parent change | [64 simulated moves](evidence/scale.md) used a forced radio link. Verify independent scanning, former parent expiry and route convergence. |
| Guest handover | [Synthetic transfer](evidence/handover.md) succeeded. Fence the old owner, authenticate the final state and verify endpoint recovery before a live move. |
| AP maintenance | The [owner build](evidence/update.md#usb-installation) booted from OTA0. Test signed Ethernet upload, PSRAM headroom, counter retention and selector recovery after power loss. No automatic boot rollback. |
| Hub reuse | [Slot 2 rehearsal](evidence/hub-ap.md) needs physical proof of a distinct radio address before a second AP can start. |

## Pilot safety

The [mixed pilot](evidence/delivery.md#mixed-hardware-update) resumed on
`1a2a4c5` with a v2 checkpoint. The 24-hour observation started at
13:23 UTC on 2026-12-14. Planned AP removal for USB maintenance at
about 14:08 UTC interrupted it. The [Ethernet path](evidence/update.md#ethernet-return)
was live by 14:26 UTC. Count a new 24-hour window from that check and
keep incomplete samples visible.
Migration to a radio-free Linux coordinator remains untested.

Keep SMHUB Slot 1 untouched. Do not restart the shared hub, reflash the
pilot or reuse an old snapshot. Only the hub has current pilot state.
The observer has no automatic startup after power loss. Verify ownership
and journal freshness before separately approved hardware work.
Site procedures and archived records stay private.

## Release checks

Use a clean checkout. Review commit identity, secrets, dependency terms
and [distribution obligations](licenses.md). Keep lab archives out of releases.
