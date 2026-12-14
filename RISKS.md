# Open risks

Use the [acceptance plan](POC_PLAN.md#path-1-acceptance-plan) to decide
when to expand beyond the isolated lab.

| Risk | Evidence | What to verify |
| --- | --- | --- |
| Sleepy devices | Accelerated tests intermittently missed downlinks after AP re-enrollment on Darwin and after a mixed-stack restart on both Linux and Darwin. Repeats passed. | Correlate polls, indirect queues, ACK deadlines and disk latency under load. Measure recovery time and loss on durable storage. |
| State rollback | A partial peer checkpoint can block startup. Restoring all files together can also roll back local counter checks. | Test interrupted writes and power loss. Require an independent rollback safeguard before migration. Never clone an active identity or restore a stale snapshot. |
| AP expansion | 64 simulated transport peers and two simulated Zigbee zones exercised different workloads. Address conflicts, airtime, tables and queue capacity limit growth. | Check allocations against ordinary devices, saturate one AP and verify healthy peers continue. Reject excess enrollment explicitly. |
| Lost AP | Revoking Ethernet access leaves shared Zigbee credentials on the radio. | Verify revocation and fresh enrollment. Treat a lost AP as a PAN key exposure. |
| RF fallback | Overlapping coverage still allowed wireless fallback. Disabling coordinator RF established Ethernet dependence in the mixed pilot. | Prove bidirectional RF isolation, exclude intermediate routers and repeat the Ethernet interruption with two active APs. |
| Diagnostics | A virtual LQI of 255 can describe a logical link. Polls can miss brief outages, and a readback can race a second command. | Track the reporting AP, observation time and parent separately. Compare physical behavior, reports and readbacks. Preserve unknown measurements. |
| Pilot safety | The hub shares production services. The pilot has no automatic startup after hub power loss. The managed socket is privileged. | Preserve Slot 1, isolate management access and verify current ownership, journal freshness and recovery prerequisites before approved work. |
| Release | Lab archives contain device identities, network details and historical commands. SDK and dependency terms vary. | Keep private archives out of releases. Check the staged files, author metadata and [redistribution terms](THIRD_PARTY.md) before publishing. |

See the [Linux trial](docs/evidence/path1.md), [regressions](docs/evidence/monorepo.md),
[physical findings](FEASIBILITY_REPORT.md) and [architecture decision](docs/adr/0009-coordinator-placement.md).
