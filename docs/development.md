# Development status

Updated 2026-12-29. The [Linux coordinator](adr/0009-coordinator-placement.md)
remains the active design. **Both [pilot APs](hardware.md) are responding.**
After the [December 24 power outage](evidence/stability.md#december-24-power-loss),
the coordinator and SLZB resumed traffic. The [Slot 2 supervisor](evidence/hub-restart.md#december-24-blocked-start)
blocked startup after an unclean stop. The [SMHUB update](evidence/hub-restart.md#december-25-smhub-update)
preserved the service and the block. Slot 2 returned 2,461 of 2,464
tables before the outage and none of 288 in the following window.
After the [reviewed start](evidence/hub-restart.md#first-reviewed-start),
both APs returned tables at 17:25:41 and 17:30:41 UTC. Slot 2 advanced
both security reservations and exchanged authenticated traffic with
the coordinator. [Five endpoint reads](evidence/stability.md#december-25-bidirectional-lqi)
passed, including the LED controller and both switch channels. In three
alternating pairs of reads, only the SMHUB receive counter advanced for
Zbeacon and only the SLZB counter advanced for the original plug.

## Source and deployment

The [alpha installer](../integrations/systemd/README.md) ships the pinned
Zigbee2MQTT client and Fabric adapter together pending upstream support.
The operator provides the MQTT broker. Only Zigbee2MQTT receives its credentials.

The [standalone host](../coordinator/) and both pilot APs use public
Ziggurat at `86662bd`. The [root workspace](../crates/README.md) still
supports new labs and transfer tests. Never resume a retired snapshot.
The [cleanup checks](evidence/monorepo.md#repository-cleanup) cover source
changes since `2137834`. TLS enrollment and key rotation remain offline
experiments. The guest observer records authenticated packet ingress.
The [general ZCL mode](../integrations/zigbee2mqtt/README.md#general-zcl-commands)
uses Herdsman's encoders for device, group and broadcast commands.
[Host simulations](evidence/clients.md#general-zcl-transport) passed.
The [December 26 pilot deployment](evidence/clients.md#december-26-pilot-deployment)
enabled general ZCL and Zigbee2MQTT 2.14.4. Six state reads passed across
five devices. The [MQTT cutover](evidence/clients.md#december-26-mqtt-cutover)
also passed three reads. Admission is closed. New HA discovery publication
is off while the broker retains earlier entries.
The [migration checkpoint](evidence/clients.md#partial-migration-during-mqtt-cutover)
matched 23 interviewed devices. Two unpowered routers still showed
online at the first check. One answered a fresh read after power returned.
The other remained unpowered.
[WindFront LQI](evidence/clients.md#directional-lqi-in-windfront) now
shows how each router hears the APs, with peer and parent information
from the same observer sweeps. [One retry per neighbor timeout](evidence/clients.md#neighbor-table-retry)
preserves first-failure statistics. Cards mark old samples for one
extra cycle and exclude them from Low LQI.
The [overnight checkpoint](evidence/clients.md#december-27-overnight-checkpoint)
recorded 1,354 of 1,356 powered-router tables after retries. The
[follow-up](evidence/clients.md#december-27-client-and-observer-fixes)
fixed an OTA cancellation crash on loopback and recovered two live
route reads after page counts changed. Both partial surveys identified
all ten children.
The [December 28 E1 sample](evidence/clients.md#aqara-e1-time-replies)
linked 780 of 812 incoming Time events to an APS timeout across three
thermostats and two parents. The next Time event typically arrived one
minute later. The [firmware review](evidence/clients.md#e1-firmware-and-clock-behavior)
found the same Time query on build 1030 with EmberZNet. The retry cadence
looks device-driven. The reason for missed ACKs remains open.
The pilot's scheduled client totals omit these errors.
The [WindFront map](../integrations/zigbee2mqtt/README.md#windfront-network-map)
separates Ethernet membership, reported neighbors and active next
hops. Route scans are optional and some routers decline them.
The pilot serves the [corrected AP links](evidence/clients.md#windfront-ap-link-order).
Replaying the same snapshot in both AP orders preserved the router readings.
The [versioned map import](evidence/clients.md#windfront-map-updates)
selects the current renderer on page reload. Open tabs keep their loaded code.
Safari screenshots confirm both states of the offline link filter and
active next hops from both APs. Routing table coverage remains partial.
A private offline [inventory replay](adr/0012-fabric-panel.md#inventory-over-time)
covered eight snapshots and synthetic device replacement in Chromium
and WebKit. A [private live overview](evidence/clients.md#pilot-network-overview)
now offers [Ukrainian and English](evidence/clients.md#bilingual-overview-and-live-events).
It streams observed events and falls back to polling the summary.
Inventory and LQI still follow their own collection schedules.
The [packaged lab panel](quick-start.md#4-start-the-local-panel) runs
independently on loopback. The [Compose rehearsal](evidence/install.md#compose-and-the-lab-panel)
covered an empty PAN with a missing AP and an isolated broker. A stable
public API and physical checks of the packaged panel remain open.

For new labs start with [standalone SLZB radios](quick-start.md).
The [public S3 build](evidence/esp-port.md#fresh-slzb-u) now consumes the
standard kit on a fresh AP. The MG24 still needs its own RCP image. An [optional signed S3 build](evidence/update.md#mg24-maintenance) can carry that image for a separate owner-approved MG24 update on an enrolled U.
The [Slot 2 checks](evidence/hub-ap.md#independent-slot-2-identities)
now cover independent factory, router and Trust Center identities for
the first AP and for adding a hub after an SLZB. Existing handover
kits retain their identity and launch arguments.

## Alpha 0.1 readiness

The [72-hour observation](evidence/stability.md#alpha-observation-baseline)
runs December 27–30, 2026. Record a verdict for each item before tagging
a public build. The private pilot currently depends on local client patches.
The [first 24 hours](evidence/stability.md#day-one-and-a-rolling-checkpoint)
recorded 288 heartbeats. A later overlapping summary flagged ten failed
SET log entries and two temporary offline periods for one LED controller.
Check the journal before assigning causes or counting delivery failures.
Day one includes a [planned SLZB cable interruption](evidence/stability.md#slzb-cable-interruption-and-restart).
SMHUB continued receiving traffic and SLZB restarted and recovered.
A [60-second UDP interruption](evidence/stability.md#powered-slzb-path-interruption)
kept SLZB powered. One router's reports moved to SMHUB and back.
In a [15-minute follow-up](evidence/stability.md#slzb-answered-over-zigbee-during-a-longer-interruption),
SLZB answered all three scheduled neighbor surveys over Zigbee.
The first survey after recovery returned 20 of 21 tables, matching the
pre-test survey.
Physical link loss with uninterrupted power remains unverified.
After a [hub reboot](evidence/stability.md#hub-reboot-and-competing-mqtt-publishers),
Slot 2 recovered automatically. A retired client also started. Disabling
it and restarting the pilot client restored the retained MQTT inventory.
The [December 28 routing update](evidence/stability.md#december-28-routing-update)
changed the coordinator and both APs during day one. On day two the
[paired S3 update](evidence/update.md#paired-s3-update-on-an-enrolled-u)
left a 40.391 s gap between SLZB ingress records. SMHUB continued
receiving packets. Include both maintenance windows in the trial and
separate firmware versions in comparisons.

| Check | Evidence still needed |
| --- | --- |
| Continuous operation | Reconcile three daily windows, restarts, incomplete surveys, unexpected device loss and client failures. Separate the intentionally unpowered router and planned work. |
| Device support | [Selected cases for 18 models](evidence/clients.md#alpha-model-compatibility) passed on loopback. Confirm real state and reporting per feature, especially the two models with set timeouts. |
| Sleepy device compatibility | [E1 Time cadence](evidence/clients.md#e1-timer-cross-check) matched 21 of 21 measurable intervals in a separate sample. Repeat on day three. Track APS timeouts separately from configuration and set failures. Verify delivery, clock accuracy and heating control independently. |
| Link loss | [Host simulation](evidence/stability.md#ap-return-path-after-ethernet-loss) recovered the return route via a router and the surviving AP. The first payload arrived but its APS ACK timed out. Verify APS ACK, ZCL response and device state separately on isolated hardware. |
| Restart | Demonstrate automatic recovery from power loss on isolated hardware, including the guest and each AP, without re-pairing. |
| Installation | [Clean arm64 LXC and VM](evidence/install.md#debian-13-guest-lifecycle) passed installation, two restarts and a package switch with unchanged binaries. [Rollback and recovery](evidence/install.md#interrupted-update-and-rollback) passed with an observer change and the same state reader. [Compose and the bilingual overview](evidence/install.md#compose-and-the-lab-panel) passed isolated checks. Verify native host networking, compatible coordinator changes and physical delivery. |
| Publication | Review the release diff, third-party licenses, build instructions and published limitations. Exclude private site files and credentials. |

## Roadmap

| When | Work and acceptance criteria |
| --- | --- |
| Now | Check the [general ZCL mode](evidence/clients.md#general-zcl-transport) against real device converters and the features needed by the first room. Preserve reporting and verify state changes on lab hardware. |
| Lab setup | Keep [AP installation manual](radios.md) while the Fabric adapter and required Ziggurat changes are pending upstream. Revisit automated onboarding after both land. |
| In parallel | [Offline rotation](evidence/rotation.md#restartable-offline-witnesses) reloads each node's record and retired key history after interrupted writes. A [sleeping child rejoined](evidence/rotation.md#public-driver-rejoin) through a simulated AP with joins closed. Protect the independent records across power loss and verify individual Trust Center keys before enabling any live rotation. Track [NWK and APS limits](evidence/counter-status.md#standalone-coordinator) separately. |
| In parallel | Measure [packet observer](evidence/ingress.md) overhead, journal retention and gaps. Include [per-AP diagnostics](#per-ap-diagnostics) in the read-only Fabric Panel design. |
| Before public alpha | Validate the [single-page Fabric overview](adr/0012-fabric-panel.md#alpha-overview) in **Ukrainian and English** on phone and desktop. Check the browser default, saved language choice and unchanged device names. Replay healthy operation, one offline device, AP loss, recovery and stale monitoring. Within ten seconds, a reader should identify data freshness, the affected area and devices, and the latest relevant change without opening another view. |
| Before public alpha | Establish an [Ethernet failover baseline](#ethernet-failover) with overlapping and isolated coverage. Publish first-request failures and recovery times alongside the test conditions. |
| After the baseline | Compare faster failure detection, selective route discovery and AP radio fallback independently. Retain only changes that improve delivery without destabilizing healthy paths. |
| Before publication | [Independent coordinator](adr/0007-managed-zigbee2mqtt.md). The [staged client](evidence/clients.md#managed-plug-and-client-recovery) joined and interviewed a simulated plug, exchanged commands and reports and recovered after process loss. Repeat on isolated hardware with a supported client before publication. |
| Once the repository is ready to demonstrate | Propose `fabric` to zigbee-herdsman, then propose external adapters separately. Verify with a stock client once supported. |
| With approval | Prove isolated delivery and [power recovery](#next-test) one component at a time. |
| Next | [AP enrollment](evidence/enrollment.md) passed in-memory TLS and replacement tests. Check compatibility across vendors, durable reservations after power loss and replacement during real traffic. Verify [issuance](evidence/issuance.md) on new hardware when available. |
| After client compatibility | Verify [Home Assistant options](../integrations/zigbee2mqtt/README.md#home-assistant-deployment-options). Keep packaging optional. Check stable entity IDs, commands, physical reports, availability and restart. |
| Maintenance | Allow brief downtime. Update one component at a time, check state compatibility, preserve PAN and counters and verify delivery without pairing again. Defer unattended, seamless updates. |
| After the first public build | [Benchmark](evidence/load.md#grouped-replay-writes) the coordinator alone on native amd64 at 0.5, 1 and 2 CPU, with a separate traffic generator. Measure time waiting on replay storage and the receive lock. |
| After the flows pass | Migrate one noncritical room first. Verify automations, coverage and recovery before moving further. Keep an explicit way back for each device. |

### Per-AP diagnostics

Use [existing observations](adr/0012-fabric-panel.md#inventory-over-time)
to show the last authenticated exchange, last successful neighbor survey
and incoming packet counts per AP over the selected period. Flag gaps
and explain that counts include retries. Keep the receiving AP, observed
parent and outbound next hop separate. Opening the panel must generate
no radio traffic.

Compare direct children reported by each AP with the actual child table
limit for that firmware. Show free slots only if the AP reports reliable
occupancy and capacity. Check partial surveys, conflicting parent reports
and [stale entries after a move](evidence/scale.md#readiness-and-return-path).

Start with recorded ingress, route and parent observations. After alpha,
evaluate [extended diagnostics](adr/0012-fabric-panel.md#monitoring-views)
including transport and stack counters. Compare monitoring overhead with
collection enabled and disabled under the same workload. Evaluate optional
Prometheus export for long-term trends after the metrics are defined.

### Ethernet failover

The [isolated simulation](evidence/stability.md#isolated-ethernet-interruption)
checks continued service to the second zone during a two-way outage.
The [overlap trial](evidence/stability.md#path-interruptions) recovered
on later requests after initial failures. During a [powered UDP interruption](evidence/stability.md#powered-slzb-path-interruption),
reports continued via the second AP while some neighbor queries failed.
The [longer interruption](evidence/stability.md#slzb-answered-over-zigbee-during-a-longer-interruption)
confirmed that SLZB itself could answer Zigbee requests through SMHUB.
A [dimmer completed an ON/OFF cycle](evidence/stability.md#commands-during-an-slzb-interruption)
after routing recovered. Two of three initial reads failed on both loss
and restoration. Test first-request delivery in both directions and
avoid replaying unconfirmed actuation. Delivery for a child that stays
on the disconnected AP remains open.

The standalone coordinator [checks the cached Ethernet hop on demand](evidence/stability.md#checking-an-ap-before-a-command)
for automatic client unicasts. Both AP implementations now [request a
return route](evidence/stability.md#ap-return-path-after-ethernet-loss)
after a failed transmission to the coordinator. In simulation, the AP
and the intervening router learned usable return hops during the outage.
The next command received an APS ACK. In the [updated pilot trial](evidence/stability.md#slzb-interruption-after-the-routing-update)
both first rounds returned three of three states, previously one of three.
The first read started 8.6 s into the outage. Two other reads produced
client timeouts despite observed state responses. [Nine follow-up reads](evidence/clients.md#delivery-after-a-zcl-reply)
completed all stages. The adapter now waits for a late APS verdict after a
matched reply on loopback. The pilot still runs the previous client.
Check the new diagnostics during an outage and test earlier requests
before closing the [known issue](../README.md#known-issues).
Measure natural handback time and check sleepy children on isolated hardware.

1. **Measure the current behavior.** Simulate one-way and two-way loss,
   delay and brief interruptions. Repeat on isolated lab hardware with
   each AP powered and its Ethernet path interrupted in turn. Timestamp
   the fault, detection, next-hop change, first confirmed device response
   and stable recovery after reconnection. Report failed requests, p50
   and p95 recovery times, and delivery in the unaffected zone. Without
   an alternate RF path, measure the outage through link restoration.
2. **Test faster detection.** Compare current ACK retries with authenticated
   UDP heartbeats during idle periods. Tune missed replies and recovery
   thresholds against jitter, storage stalls and repeated link changes.
   Measure false alarms and probe overhead. On confirmed loss, invalidate
   only paths using that failed Ethernet hop. Preserve AP enrollment.
3. **Test proactive route discovery.** Compare on-demand discovery with
   rate-limited discovery for recently active destinations behind the
   failed hop. Track first-request success, extra RF broadcasts and
   route churn. Never replay an unconfirmed actuator command as a probe.
4. **Test forwarding for a sleepy child.** With RF overlap, distinguish
   queries to the AP itself from traffic it forwards. Confirm the child
   stays on its original parent throughout the interruption. Verify both
   directions and record whether the AP withdraws its Ethernet route. Check for
   loops, duplicates and repeated route changes when Ethernet returns.

## Next test

1. Use the [plug-side LQI measurements](evidence/stability.md#december-25-bidirectional-lqi)
   to select Zbeacon for SMHUB and the original plug for SLZB. Keep both
   links up and the retired coordinator fenced.
2. Repeat the [first ingress observations](evidence/clients.md#december-26-pilot-deployment)
   over multiple alternating read pairs. Compare secured packet sources
   and ingress APs with the separate read results. Keep aggregate
   counter changes distinct from packet attribution.
3. Validate automatic startup after an unclean stop on isolated hardware.
   An activation from reviewed state cannot establish unattended recovery.

The [sensor changed parents](evidence/stability.md#sensor-parent-change)
after relocation. The [RF precheck](evidence/stability.md#rf-isolation-precheck)
found three shared router entries. Separate the zones to verify a device
using [Slot 2](evidence/hub-ap.md#live-ap) as its only radio path.
For a separate power test, first verify the installed build and recovery
procedure. With approval, cut PoE only to the SLZB. Record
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

The [Compose lab](quick-start.md) shares a dedicated host network and
requires an explicit coordinator start after a reboot. The panel trusts
local users and depends on retained MQTT inventory and independent
availability settings. Verify real AP enrollment and recovery separately.
Independent Slot 2 enrollment still needs an exclusive UART supervisor
and a physical trial on a spare hub. A working handover on the pilot
does not verify first boot with a separate Trust Center EUI.

| Area | What remains to verify |
| --- | --- |
| Dependencies | The [updated client](evidence/clients.md#december-26-dependency-upgrade) uses herdsman 11.3.0. Keep the adapter and converter dependency tree aligned. Pilot reads and selected converter replays passed. Confirm physical actuation and reporting per model. |
| Device commands | The [general adapter](../integrations/zigbee2mqtt/README.md#general-zcl-commands) accepts manufacturer commands. Check converter behavior, sleepy devices, report support and payload sizes per model. Group and broadcast confirmations cannot establish member state. |
| First boot | Verify a new SLZB U with the IM48 RCP and `u-public` on spare hardware. Check radio EUI, authenticated traffic and restart without replaying the kit. Host checks cannot establish RF behavior or power-loss recovery. |
| AP dependencies | Both [Slot 2](evidence/linux-ap.md#physical-transfer) and the [SLZB](evidence/esp-port.md#physical-update) use the public driver. Migration is one-way. The Linux AP [recovered the first ACK](evidence/linux-ap.md#measured-return-routes) in simulation with a measured RF route. Missing measurements and address reuse during downtime can still break the return path. Check state before repeating an action. Verify hardware recovery, sleepy polls, NVS latency, SLZB drops and heap under load. |
| Upstream compatibility | [First commands](evidence/upstream.md#pilot-ap-compatibility) passed with a temporary parent hint in simulation. Test [cold admission](evidence/upstream.md#managed-clients) with APs coming online at different times, guard latency and process loss under traffic. The previous standalone build rejects endpoint discovery by a fresh client. The [store regression](evidence/recovery.md#directory-lock-lifetime) and [delayed startup](evidence/scale.md#readiness-and-return-path) passed locally. The supervised service restart passed. A [clean guest reboot](evidence/install.md#debian-13-guest-lifecycle) passed without radios. Verify delivery after reboot with a physical AP. Use [transfer-aware tools](operations.md#transferred-pan). Keep the old owner fenced. |
| Package recovery | An interrupted switch can leave services disabled until [recovery](../integrations/systemd/README.md#rollback-and-interrupted-updates). The startup check covers early service failure. Confirm MQTT and device operation separately. Verify state compatibility before changing binaries. |
| Recovery | [Replay floors survived SIGKILL](evidence/recovery.md#replay-after-process-loss) on the host. A [separate digest](evidence/recovery.md#independent-stopped-state-digest) can detect rollback of both cold copies. It requires a trusted final stop and does not guard live startup. Verify independent storage and [SLZB power recovery](evidence/esp-recovery.md#startup-diagnostics). |
| Capacity | The [grouped writes](evidence/load.md#grouped-replay-writes) passed the two-AP simulation alone. [Competing storage activity](evidence/load.md#overlapping-storage-activity) exhausted retries even with six addresses. At 64 APs all four emulated amd64 runs on [separate virtual CPUs](evidence/load.md#separate-virtual-cpus) passed with little margin. Shared quotas and arm64 repeats still exceeded the transport retry budget. Verify on native amd64 with a separate generator. |
| Key rotation | The [offline witnesses](evidence/rotation.md#restartable-offline-witnesses) share a test filesystem with the node records. Verify separate protected storage, link-key enrollment and sleeping devices on hardware. The deployed firmware and host lack live rotation. |
| Restart | Live v2 checkpoints require upgraded readers. Rapid restarts and bursts exceeding the 32-value APS margin can still collide with a receiver’s duplicate cache. |
| Lost AP | Ethernet revocation leaves PAN credentials on the device. Treat loss as a key exposure and verify secure replacement with fresh credentials. |
| Ethernet failover | [Return-route repair](evidence/stability.md#ap-return-path-after-ethernet-loss) depends on traffic and a usable RF path. The first command can arrive without confirmation. The [two GET timeouts](evidence/clients.md#delivery-after-a-zcl-reply) lack per-stage evidence. Check the one-second ACK cache, AP-to-host loss alone, storage stalls and repeated outages. Avoid automatic replay of uncertain actuator commands. |
| Diagnostics | [Authenticated ingress](evidence/ingress.md) identified both Ethernet APs on the pilot. Short addresses can be reused. APS delivery lacks a shared packet ID. Older journals cannot recover this information. |
| ZB-DL01 | [Reporting configuration](evidence/dimmer.md) returned unsupported command for OnOff and Level. Verify state by reading. |
| Client and monitoring reliability | [Client and observer fixes](evidence/clients.md#december-27-client-and-observer-fixes). Track recurrence of OTA failures and route retry exhaustion over a comparable run. Compare [E1 Time delivery](evidence/clients.md#aqara-e1-time-replies) and parent polling with a stock coordinator on isolated hardware. Firmware behavior and ACK handling remain open. Verify battery configuration separately. |
| Radio coverage | [Both APs listed both plugs at 255](evidence/stability.md#december-25-bidirectional-lqi). Compare router-side LQI per AP. The strongest neighbor may differ from the active next hop. The [isolation and restart test](hardware.md#next-hardware-test) remains open. |
| Parent change | [One physical sensor](evidence/stability.md#sensor-parent-change) changed parents after relocation. Check the [return trip](hardware.md#sleepy-device-return-trip), delivery gap and former parent expiry. The former AP still listed the child immediately after [all 64 forced moves](evidence/scale.md#readiness-and-return-path). |
| Guest handover | [One physical move](evidence/handover.md#physical-handover) worked. Prevent rollback of the guest disk and keep DHCP reservations stable. |
| Release signing | [Project signatures and local approval](adr/0013-release-signing.md) passed [host checks](evidence/update.md#project-signature-rehearsal). Establish signing custody, an independent pin channel and fresh-board evidence before shipping a signed kit. The hosted draft still uses the plain kit. The [alternative MG24 image](evidence/esp-port.md#candidate-third-party-mg24-rcp) has offline checks only. |
| MG24 distribution | [Two ot-efr32 builds](evidence/ot-efr32.md) still include MSLA code. Keep the tested SDK recipe. Confirm delivery terms for free users with third-party hardware before distributing a GBL. The experimental image also has a different OTA version prefix. |
| AP maintenance | Both December 28 S3 uploads lost their HTTP replies. The [bounded close](evidence/update.md#restart-reply) passed loopback and awaits a hardware update from the new handler. Use the [read-only S3 check](evidence/update.md#read-only-update-confirmation) to verify the running ELF, boot slot and traffic before considering a retry. [Radio status](evidence/update.md#paired-s3-update-on-an-enrolled-u) worked on hardware. MG24 transfer and interruption recovery still need an isolated hardware trial. No automatic rollback. |
| Hub reuse | The [new supervisor](evidence/hub-restart.md#recovery-after-a-new-boot) recovered on one [physical reboot](evidence/stability.md#hub-reboot-and-competing-mqtt-publishers). Verify storage durability and a single MQTT publisher per base topic across reboots. A restored disk can contain stale leases. |
| Failover | [Faster detection](#ethernet-failover) may mistake congestion for a failed AP. The [AP itself replied over Zigbee](evidence/stability.md#slzb-answered-over-zigbee-during-a-longer-interruption). Verify child delivery and the limits of isolated coverage. A host outage still takes the sole coordinator offline. |

## Pilot safety

Only the guest holds current coordinator state. The previous hub state
is retired. Never restart that instance or replay an old snapshot. Keep
SMHUB Slot 1 untouched. Monitor the guest's autonomous journal from
2026-12-14 14:52 UTC. Separate planned maintenance from connectivity
loss and keep incomplete samples visible. Site details stay private.

## Release checks

The [Linux jobs and kit tests](https://github.com/0k-lab/zigbee-fabric/actions/runs/52391784850)
and [S3 builds](https://github.com/0k-lab/zigbee-fabric/actions/runs/52391784806)
passed at `19a46e7`. The [Linux](https://github.com/0k-lab/zigbee-fabric/actions/runs/52396160396) and [ESP32-S3](https://github.com/0k-lab/zigbee-fabric/actions/runs/52396160277) jobs also passed at `c812dce`. The [manual draft rehearsal](evidence/install.md#hosted-draft-and-packaged-docker-setup)
passed at `17df956`. Both Linux packages ran the extracted Docker installer.
All nine GitHub downloads matched their digests. The preview remains
unpublished. Verify the [version-tag trigger](../tools/README.md#linux-alpha-archives)
and review the exact assets again for the release candidate.
Keep the [MG24 application](licenses.md#radio-distribution) local until
the distribution channel and end-user terms are resolved.

Use a clean checkout. Review commit identity, secrets, dependency terms
and [distribution obligations](licenses.md). Keep lab archives out of releases.
