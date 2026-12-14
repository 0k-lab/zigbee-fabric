# ADR 0009 — Run the coordinator on Linux without a local radio

**Accepted for the next development work on 2026-12-14.** The owner
selected path 1. Path 2 remains a documented alternative. This supersedes the earlier
plan to prioritize the embedded coordinator.
The [mixed pilot](0006-mixed-zloe.md) continues unchanged.

## What the two paths share

One Zigbee PAN has one active coordinator at network address zero, one
Trust Center and one authoritative network state. Each infrastructure
radio has its own identity. Standard devices can join through an eligible
router. The local radio handles time-critical MAC acknowledgements. Its
local stack handles association, child queues and sleepy-device polls.
Ethernet carries authenticated Zigbee traffic between infrastructure nodes.

The reference access point (AP) is an SLZB-06Mg24U with an ESP32-S3 host
and an MG24 radio coprocessor (RCP). Each AP has its own credentials
and persistent counters. Identical firmware never implies cloned identity.
Zigbee2MQTT owns device interviews and application integration. Its database
cannot restore the Trust Center or the routers' security state.

## Expansion rule for both paths

**There is no fixed architectural limit on the number of additional APs.**
The coordinator keeps a registry of N enrolled routers at runtime.
Path 1 needs at least one AP for RF coverage. Path 2 can start with the
primary's own radio and zero additional APs. Both grow one AP at a time.
The first cross-zone test needs two radios. No AP count, slot number,
room name or router short address is built into the topology.

* Enroll, revoke or replace one AP without rebuilding firmware, reflashing
  other APs, renumbering the fleet, restarting the coordinator or recreating
  the PAN. Preserve existing pairings. A child can still need to find a
  reachable parent after its own AP disappears.
* Bind a stable AP identity to its authorized radio identity. Track its
  current network address and Ethernet endpoint separately. Reject
  conflicting identities. Authenticate each AP independently and persist
  its own transport counter and replay state. Adding an AP must never
  require installing a shared transport secret across the fleet.
* Each AP can reach the coordinator without provisioning links to every
  other AP. Forward unicasts by destination. Bound queues and retries per
  peer, suppress duplicate broadcasts and prevent forwarding loops. A
  stalled AP must not block healthy peers.
* Derive monitoring, neighbor queries and map nodes from the same registry.
  Keep the reporting AP, observed parent, next hop and observation time
  distinct. Never assign one AP's LQI to a different AP.

Every real deployment has finite Zigbee address space, table sizes, radio
airtime, CPU, memory and Ethernet capacity. Measure these limits per
platform and workload. If enrollment would exhaust a resource, report
which resource is full and leave the running PAN intact. Keep per-node
memory bounded. No unlimited physical capacity or tested AP count is implied.

## Path 1 — Linux coordinator with N autonomous Ethernet routers

```text
Linux host, e.g. a Proxmox guest
  Zigbee2MQTT ── managed API ── Fabric coordinator + Trust Center
                                  ├── authenticated Ethernet ── AP 1 ── RF zone 1
                                  ├── authenticated Ethernet ── AP 2 ── RF zone 2
                                  └── … ─────────────────────── AP N ── RF zone N
```

Run the coordinator as a service on an always-on Linux machine. It owns a
stable EUI-64, PAN, keys, admission policy and durable counter reservations.
It starts without a local serial port, a USB dongle or a Spinel connection.
All N SLZBs run the same router image. Any AP can join or leave the set of
infrastructure peers without changing the coordinator identity.

**Target onboarding.** Install the Linux service once, initialize one new
network, then authorize each router separately and verify its identity and
reachability. Attach one Zigbee2MQTT client to the managed API. Open a
bounded join window and pair ordinary devices near any eligible AP. Adding
coverage to this PAN should preserve existing pairings. Moving an existing
production PAN into Fabric is a separate, unverified migration problem.
Proxmox is the first intended host. A Home Assistant add-on is a possible
later package. Automatic adoption and packaging remain future work.

**Failure behavior to verify.** Losing one SLZB leaves the coordinator on
Linux. Devices relying solely on that radio may be unreachable until coverage
returns. Router replacement requires its own enrollment and child recovery.
Losing the Linux host takes the coordinator and Trust Center offline. No
router should promote itself or form another PAN. A restart must recover
the same identity and advance security counters before transmitting.

## Path 2 — Embedded coordinator with local RF and N additional routers

```text
Zigbee2MQTT on an application host
  └── protected managed API ── Primary SLZB (ESP32-S3 coordinator + Trust Center)
                                 ├── local MG24 ── local RF zone
                                 ├── authenticated Ethernet ── AP 1 ── RF zone 1
                                 └── … ─────────────────────── AP N ── RF zone N
```

Select one primary unit during provisioning, initialize its persistent
network state and enroll additional APs as routers. The intended common
image selects one role per board. The primary also provides local RF
coverage. Fabric itself requires no separate Linux host in this design.
Zigbee2MQTT and any automation platform still need an application host.

Losing the primary removes both its local coverage and the coordinator.
All other APs remain routers. Before pursuing this path, verify the full
Trust Center workload on the exact S3 board, protected application access,
memory under load, power-loss recovery and safe replacement of the primary.
The [U-board build](../../firmware/esp32-slzb/README.md)
and [physical router trial](../../FEASIBILITY_REPORT.md) establish
different capabilities. Embedded coordinator operation on two U units
remains unverified.

## Why start with path 1

The trial assumes an always-on Proxmox host. Linux already runs the
working coordinator and [managed client protocol](0007-managed-zigbee2mqtt.md).
Keeping this state independent of any one access point simplifies radio
replacement and lets us test startup and AP enrollment in software.
The cost is an always-on service and dependence on its durable storage.
Neither path provides automatic coordinator failover.

**Today's deployment differs from both targets.** The SMHUB runs the
coordinator with Slot 2 MG21 attached in diagnostics mode. A single SLZB
provides infrastructure RF. Proxmox hosts Zigbee2MQTT and MQTT. The
[mixed trial decision](0006-mixed-zloe.md) identifies the pilot
dependencies. The [Path 1 lab build](../evidence/path1.md) removes them
for isolated software trials. Follow the [path 1 acceptance plan](../../POC_PLAN.md#path-1-acceptance-plan).
Keep the current pilot and production Slot 1 separate from this work.
