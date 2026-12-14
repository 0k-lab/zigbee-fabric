# ADR 0009 — Where the coordinator runs

**Accepted 2026-12-14.** Use a Linux coordinator for the next trials.
The [hardware pilot](../hardware.md) moved from the hub to a Linux guest
on 2026-12-14. The guest now talks directly to the SLZB and
[SMHUB Slot 2](../evidence/hub-ap.md#live-ap) access points (APs).

## Path 1 — Linux coordinator (active)

An always-on Linux host runs the coordinator and Trust Center without a
local radio. The first AP provides radio coverage. More APs extend it over
Ethernet. The host starts and maintains the PAN independently of any
automation client, MQTT broker or Home Assistant installation.

1. [Build the service](../../tools/README.md#build-the-coordinator) and
   [initialize a fresh test network](../operations.md) on durable storage.
2. Authorize each AP separately and verify its identity and reachability.
3. Attach one [application client](0007-managed-zigbee2mqtt.md). The pilot
   uses Zigbee2MQTT. Open a short join window and pair devices near an AP.

Linux keeps the network identity independent of any AP. Losing one AP
can disconnect its children until another parent is available. Losing
the host takes the coordinator offline. Recovery must preserve the PAN
and advance security counters. A [supervised handover](../evidence/handover.md#physical-handover)
retained one PAN. Automatic adoption remains open. See [software trials](../evidence/path1.md) and the
[next physical test](../hardware.md#next-hardware-test).

## Path 2 — Embedded coordinator (deferred)

One primary SLZB would host the coordinator and Trust Center on its ESP32-S3
and provide local coverage through its MG24. Provision other units as
routers as needed. A common image would select the role at setup.
Only Zigbee2MQTT and automation would need an application host.

Losing the primary also removes local coverage. Before adopting this path,
verify memory under load, secure client access, power-loss recovery and
primary replacement on the actual board. The [router build](../../firmware/esp32-slzb/README.md)
does not establish embedded coordinator capability.

## Rules for both paths

- Support Ethernet APs by capability. Each board needs a supported runtime,
  compatible radio firmware, durable storage and the authenticated Fabric
  transport. Keep installation and recovery board-specific. Discovery and
  enrollment share one protocol across vendors. Ethernet is the supported
  path. Community Wi-Fi contributions are welcome under the same security
  and delivery checks. No Wi-Fi implementation or testing is planned here.
- One PAN has one coordinator at address zero and one Trust Center.
  No AP promotes itself on failure. The client owns device interviews.
  The coordinator owns network keys, admission policy and durable state.
- The radio handles time-critical MAC acknowledgements locally. The AP
  handles association, child queues and polls from sleeping devices.
- The registry has no fixed AP count. Enroll, revoke or replace one AP
  without restarting the PAN or updating other APs. Bind each radio to a
  unique identity, transport key, counter and replay state. Track its
  current Zigbee address and Ethernet endpoint separately.
- Route through the coordinator. Bound retries and queues per AP, prevent
  loops and suppress duplicate broadcasts. Keep the reporting AP, parent,
  next hop, link quality and observation time distinct in diagnostics.
- Address space, tables, airtime, CPU, memory and bandwidth limit capacity.
  Reject excess enrollment without disrupting existing devices. The
  64-peer software trial measured transport sessions only.
