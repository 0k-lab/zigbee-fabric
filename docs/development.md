# Development status

Updated 2026-12-15. The [Linux coordinator](adr/0009-coordinator-placement.md)
is the active design. The [hardware pilot](hardware.md) runs on a Linux guest
with two Ethernet APs. The [rolling day](evidence/stability.md#rolling-day-ending-2026-12-15-151945-utc)
covered six devices. Keep production and lab identities separate.

## Roadmap

| When | Work and acceptance criteria |
| --- | --- |
| Now | [Counter monitoring](evidence/counter-status.md) and [ESP recovery diagnostics](evidence/esp-recovery.md#startup-diagnostics). Limit restart loops and plan APS exhaustion separately. Extend [offline rotation](evidence/rotation.md#cold-rotation) to authenticated peer reports and sleepy devices before enabling automatic changes on a running PAN. |
| In parallel | The [standalone host](../coordinator/) now runs the [two-AP pilot](evidence/lan.md#physical-transfer). Compare the next 24 hours with the previous window. Track [current counter limits](evidence/counter-status.md#standalone-coordinator). Verify offline [AP issuance](evidence/issuance.md) on new hardware when available. |
| In parallel | Walk through the [Fabric panel scenarios](#fabric-panel-scenarios) with pilot observations and simulated failures. Validate operator decisions before building controls. |
| Before publication | [Independent coordinator](adr/0007-managed-zigbee2mqtt.md). Demonstrate attach, join, command, report and reconnect without exposing keys or transferring PAN ownership. |
| Once the repository is ready to demonstrate | Propose `fabric` to zigbee-herdsman, then propose external adapters separately. Verify with a stock client once supported. |
| With approval | Prove isolated delivery and [power recovery](#next-test) one component at a time. |
| Next | Separate [board preparation](../firmware/README.md) from secure AP discovery and enrollment. Test duplicate identities, expired setup codes, interrupted setup and replacement while other APs carry traffic. |
| After client compatibility | Verify [Home Assistant options](../integrations/zigbee2mqtt/README.md#home-assistant-deployment-options). Keep packaging optional. Check stable entity IDs, commands, physical reports, availability and restart. |
| Maintenance | Allow brief downtime. Update one component at a time, check state compatibility, preserve PAN and counters and verify delivery without pairing again. Defer unattended, seamless updates. |
| After the first public build | [Benchmark](evidence/load.md#guest-resource-limits) the coordinator alone on native amd64 at 0.5, 1 and 2 CPU, with a separate traffic generator. |
| After the flows pass | Migrate one noncritical room first. Verify automations, coverage and recovery before moving further. Keep an explicit way back for each device. |

## Fabric panel scenarios

Proposed local workflows. Keep device controls in Zigbee2MQTT or Home
Assistant. Start with a read-only view of the network.

| Question | What the operator should see or do |
| --- | --- |
| Is the network healthy? | See coordinator, APs and affected rooms. Separate unavailable, stale and unknown data. Open the timeline for an outage. |
| Which AP served my sensor? | Follow a dated report through its observed parent and reporting AP. Show the last command route separately. Compare delivery gaps and parent changes over 24 hours. Never infer a path from LQI alone. |
| How do I add a room? | Discover a compatible AP on the LAN via mDNS or enter its IP. Verify possession with a one-time code or QR before issuing credentials over an authenticated channel. Name the AP and confirm bidirectional traffic. Discovery alone grants no access. |
| What if an AP disappears? | Show affected devices and alternate paths. Separate temporary loss from retirement. Revoke the lost peer, flag PAN key exposure and verify a replacement with fresh credentials. |
| Is maintenance safe? | Show version compatibility, [counter limits](operations.md#coordinator-counters), key update progress and backup age. Explain blocked recovery if freshness cannot be proven. Never display secrets. |

## Next test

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
| AP dependencies | The [Linux AP](evidence/linux-ap.md) passed a simulated planned restart on the public driver. Verify Slot 2 supervision and physical delivery with approval. The [ESP32-S3 firmware](evidence/esp-port.md) passed offline migration and signed image checks. Verify heap, NVS latency and fault recovery on a bench before changing the pilot. |
| Upstream compatibility | [First commands](evidence/upstream.md#pilot-ap-compatibility) passed with a temporary parent hint in simulation. Test [cold admission](evidence/upstream.md#managed-clients) with APs coming online at different times, guard latency and process loss under traffic. Verify a supervised restart of the new host on hardware. Use [transfer-aware tools](operations.md#transferred-pan). Keep the old owner fenced. |
| Recovery | [Coordinator restart and encrypted export](evidence/recovery.md#bounded-coordinator-restarts) and [SLZB slot checks](evidence/esp-recovery.md) passed in software. Verify real power failure and independent rollback protection. Restoring every file can defeat local checks. |
| Capacity | [64 simulated APs](evidence/load.md#guest-resource-limits) delivered 2,032 reports under a shared two-CPU quota. A one-CPU quota exhausted retry budgets. Measure on native hardware. |
| Key rotation | [Two simulated APs](evidence/rotation.md#cold-rotation) switched from sequence 255 to 0 offline. Live distribution, proof of durable acceptance, independent rollback protection and standard device recovery remain open. |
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
