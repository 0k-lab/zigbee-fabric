# Zigbee Fabric checkpoint

Last verified 2026-12-14. [Path 1](docs/adr/0009-coordinator-placement.md)
runs the coordinator and sole Trust Center on Linux without a local radio.
Each Ethernet AP has its own identity, credentials and radio. The embedded
coordinator remains an alternative. [Migration is on hold](FEASIBILITY_REPORT.md).

## Resume here

1. Start with the [development checks](tools/README.md). Edit the
   [Rust workspace](crates/README.md), [firmware](firmware/README.md)
   and [Zigbee2MQTT adapter](integrations/zigbee2mqtt/README.md) directly.
2. Investigate intermittent sleepy-child delivery after AP re-enrollment
   and stack restart. The [clean export](docs/evidence/monorepo.md#observations)
   reproduced a timeout on Darwin before an unchanged rerun passed. Collect poll, queue, acknowledgement and storage
   timings under concurrent load on durable Linux storage. Preserve
   failing traces even when repeats pass.
3. Follow the [acceptance plan](POC_PLAN.md#path-1-acceptance-plan).
   The [software trial](docs/evidence/path1.md) reached 64 simulated
   transport peers. A separate two-zone Zigbee simulation passed.
   [Physical testing](HARDWARE_RECOMMENDATION.md) needs two dedicated APs.

The repository starts from a single source snapshot. Earlier lab history
is archived privately. See [research](research/README.md) for the retained findings.

## Existing pilot

At the last observation the SMHUB Essential hosted the coordinator with
Slot 2 in diagnostics mode. One SLZB provided RF. Proxmox hosted the
test client and broker. In the first 12 hours the observer recorded
696 complete snapshots, one parent change and no observed leave.
Brief outages can escape periodic sampling.

Keep production Slot 1 untouched. Do not restart the shared hub, reflash
the pilot or restore old state. Use only the advancing state on the hub.
Physical changes require separate approval. Site procedures live in the
ignored `.local/README.md` on the lab machine. See the [risk register](RISKS.md)
and [evidence index](docs/evidence/README.md) before proceeding.
