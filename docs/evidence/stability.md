# Two physical APs with overlapping radio coverage

2026-12-14 UTC. One channel 25 PAN, six devices. Debian 13.8 amd64 LXC
on Linux 7.0.14-25-pve, [coordinator](handover.md#physical-handover)
`0990070`, [SLZB](update.md) `a7974e4`, [SMHUB Slot 2](hub-ap.md)
`a01af0c`. Node 24.24.0, Zigbee2MQTT 2.14.3. Client base `47e237d`
with the [reporting fixes](dimmer.md) from `2970221` before the final run.
No hub reboot, production radio change, new pairing or relay commands.

## Path interruptions

The guest blocked just the SLZB peer's UDP 19790 traffic in both
directions using expiring nftables elements. The AP remained powered.
The other experiment stopped only the [hub AP](hub-restart.md#live-handoff).
Each round read OnOff on the original plug, Zbeacon plug and dimmer
concurrently. Numbers are milliseconds in that order.

| UTC | Intervention | Observation |
| --- | --- | --- |
| 15:29 | Baseline | 86 / 152 / 224. SLZB / hub / SLZB next hops. |
| 15:29:58 | SLZB blocked for 15 s | Failed / 101 / failed on first round. 7 inbound and 11 outbound datagrams dropped. After expiry 257 / 289 / 409. |
| 15:32:50 | Hub AP idle | Zbeacon failed after 1682 ms. The other two replied. At 15:33:02 Zbeacon read via SLZB in 742 ms, then 242 ms. |
| 15:33:54 | Hub AP resumed | Both APs answered and Zbeacon returned to the hub route. |
| 15:34:18 | SLZB blocked for 20 s | All three failed in 194–227 ms. At 15:34:19 all three replied via the hub in 513 / 186 / 896. At 15:34:21 another round returned 204 / 238 / 330. |
| After expiry | 11 inbound and 24 outbound datagrams dropped | 267 / 233 / 507. Temporary tables removed. Original routes later observed. |

Repeated reads were separate requests. Recovery required no re-pairing.
Overlapping RF allowed alternate paths. A route survey cannot identify
every RF hop. These were neither isolated zones nor an outage-free switch.

## Coordinator restart and normal load

At 15:42:23 a planned stop froze 14 guest files including both authenticated
transport floors. AES-256-GCM round trip and tamper rejection passed.
The archive and separate key remain on the same workstation. This covers
neither AP storage nor disaster recovery. Never replay old counter state.
NWK/APS reservations advanced from 167781810/167772180 to
184559045/184549396. The coordinator logged one incomplete WebSocket
close during client shutdown. The new service bound IPv4 and Zigbee2MQTT was online by 15:42:25.
Admission stayed closed. Both AP tables responded. Three parallel reads
took 80 / 109 / 178 ms. Five MQTT reads (plug, two switch endpoints,
single switch, dimmer) yielded fresh state in 142 / 1450 / 709 / 275 / 131 ms.

At 15:50:15–15:51:08 all [20 rounds](parallel-reads.csv) completed.
Before and after, Zbeacon routed through the hub and the other two
through the SLZB. Percentiles use nearest ranks.

| Device | Responses | Median ms | p95 ms | Maximum ms |
| --- | ---: | ---: | ---: | ---: |
| Original plug | 20/20 | 100 | 127 | 131 |
| Zbeacon | 20/20 | 131 | 145 | 158 |
| Dimmer | 20/20 | 151 | 200 | 225 |
| Combined | 60/60 | 131 | 191 | 225 |

The read-only [adapter](../../integrations/zigbee2mqtt/ziggurat.cjs)
issued Read Attributes for cluster 6 attribute 0 on endpoint 1. Each
round waited for delivery and matching ZCL responses (unique transaction
numbers 130–189, success, Boolean value), then paused 2.5 seconds.
The client observed no duplicate matching replies. ZDO 0x32 supplied
active next hops. This measures read time, excluding physical actuation.
MAC retries and raw packet loss were outside the measurement.

## Observation limits

After relocation, the TS0201 was closer to the hub, with additional
obstructions toward the SLZB. Its parent remained the original plug.
That plug reported LQI 117 at 15:22 and 47 at 15:27. Temperature and humidity frames arrived
at 15:26:31 and a temperature frame at 15:31:31. The next temperature
and humidity frames arrived at 15:56:31–32 and reached MQTT. Two manual
ZDO 0x31 surveys of both APs and all three routers at 15:56:49 and
15:57:00 found a single child relationship with the original plug at
LQI **1**. The active route to that plug still used the SLZB. This is
the plug's estimate, not a direct sensor-to-AP measurement. The two
surveys may reflect the same cached sample. No parent change or leave
was observed through 15:57. No rejoin was forced during these probes.

### Sensor parent change

The old plug still reported LQI 1 at 16:24:44 UTC. At 16:29:44 the
[observer](../../integrations/zigbee2mqtt/observer/observe.cjs) recorded
a parent change to Zbeacon. At 17:44:44 both the sensor and Zbeacon had
the hub as their active next hop. Zbeacon reported LQI 155–176 across
16 samples, most recently 158. The sensor frame count rose from 120
to 127, with the latest frame at 17:26:30. The join or rejoin count
rose from one to two, with no recorded leave or sustained table absence.
Polling cannot establish the exact switch time, trigger or delivery gap.
Other RF paths were available.

Read-only follow-up at `5adcbab` on the lab Mac from the repository root
using the pinned guest summary. Private extract in the site records as
`ts0201-20261214-transition.json`.

```sh
(cd .local/observer && python3 -B -c 'from viewer import summary; print(summary()["devices"]["device_5"])')
```

The guest samples tables every five minutes. At 15:49:43 a planned
observer restart enabled separate next-hop and parent change events.
Short interruptions above were captured by dedicated probes. The 24-hour
pilot log also spans earlier software versions and planned work. Its
command timings and error counts cannot be attributed to this run alone.

The private operator record holds exact site commands and redacted probe
output (`outage.sh`, `failover.sh`, `checkpoint.py`, `sample60.sh`,
`sensor-final.sh`). At 15:57 all five guest units were active. The
coordinator and client logs had no warnings or errors from 15:42:25.
For the isolated software counterpart, Darwin 27.2 arm64 with Rust 1.100.1,
from the repository root, all six passed in `build/stability-sim.log`.

```sh
cargo test --locked --offline -p ziggurat-sim --test distributed -- --test-threads=1
```

### Rolling day ending 2026-12-15 15:19:45 UTC

**Physical pilot, read-only.** Same deployment as above. From the lab
Mac at Fabric `7ab84b7` run
`(cd .local/observer && python3 -B -c 'from viewer import summary; print(summary())')`
with the pinned guest certificate and private bearer. Preserve the original
window privately as `pilot-summary-20261215T151945Z.json`.

All six devices had 290 complete surveys each. The observer counted
1,779 ZCL frames, two joins or rejoins, two parent changes and no leaves,
missing periods, failed tables or late polls. The single switch moved
from the original plug to the SLZB at 15:59:44 UTC on December 14.
After the TS0201 moved to Zbeacon at 16:29:44, the observer recorded
275 samples there (LQI 125–178, latest 172). Its last report was at
15:13:19 UTC on December 15. The coordinator's next hop was the hub.

The 12 logged commands had a 131 ms median and 1,557 ms p95.
No publish failures or state mismatches were counted. The [setup fixes](dimmer.md)
and planned interruptions fall inside this window. Five-minute polls
missed short disruptions. This window covers the existing pilot only.

The guest journal resolved the five configuration lines into four
ZB-DL01 reporting failures and one MQTT copy of the 15:38:11 UTC error.
All preceded successful configuration at 15:42:33. No new Zigbee2MQTT
errors or warnings appeared from 15:43 UTC through the fresh reads.
Inspect locally on the guest with
`journalctl --utc -u zigpilot --since "2026-12-14 15:19:45 UTC" --until "2026-12-15 15:21:04 UTC" --all -o json --no-pager`.
Decode byte-array messages before matching. Keep raw output private.

The LED controller's last ZCL frame in the summary was on December 14.
At 15:21 UTC on December 15 the operator's
`stability-run.md` parallelread probe above verified all three OnOff
reads. The plug took 101 ms, Zbeacon 172 ms and LED 160 ms. Active
next hops before and after were SLZB, hub and SLZB respectively.

### Rolling day ending 2026-12-16 10:43:09 UTC

**Physical pilot, read-only.** On the same Mac at `2429345` with local
changes, use the [pinned summary reader](#rolling-day-ending-2026-12-15-151945-utc).
The original snapshot is private (`pilot-summary-20261216T104309Z.json`).
The first record was at 10:43:17 on December 15. The last heartbeat
was at 10:42:23 on December 16, 46 seconds before collection.

| Rolling summary | Previous sample | Current sample |
| --- | ---: | ---: |
| Devices | 6 | 6 |
| Complete surveys per device | 290 | 289 |
| ZCL frames | 1,779 | 1,918 |
| Joins or rejoins / parent changes | 2 / 2 | 2 / 2 |
| Leaves / missing periods | 0 / 0 | 0 / 0 |
| Table failures / late polls | 0 / 0 | 0 / 0 |
| Logged commands | 12 | 45 |
| Median / p95 command time (ms) | 131 / 1,557 | 133 / 1,260 |
| Publish errors | 0 | 1 |

The windows overlap by about 4 h 37 min. Both include maintenance.
The new sample also counted two route changes and three superseded
commands. Both AP tables answered on the last sweep (168 and 301 ms).
Only one current next hop was known. All six devices had sent frames
since the [AP update](esp-port.md#physical-update), but the LED controller's
last observed frame was on December 15. No device was
polled on demand. Idle devices, short outages and individual packet loss
cannot be distinguished from this aggregate.

The [earlier failed set](dimmer.md#missing-onoff-readback) lies inside
the window. The summary lacks timestamps for individual publish errors
and the guest journal was unavailable for this check. Do not assign the
error or a latency improvement to the new client. A full day on the
new APs ends at 19:58:47 UTC on December 16. A full day on the
[new client queue](dimmer.md#two-channel-queue) ends at 20:54:44 UTC.

A second read at 10:53:47 UTC (`pilot-summary-20261216T105347Z.json`)
showed a heartbeat at 10:52:23 and new frames on three devices. The
rolling total was 1,917 frames with 289 complete polls per device,
no leaves, missing periods or table failures, and the same last LED
timestamp. As the window slides, earlier frames age out of the count.

### Rolling day ending 2026-12-16 20:00:55 UTC

**Physical pilot, read-only.** Darwin 27.3.0 arm64, Fabric `2429345`
with local changes. From the repository root use the [pinned summary
reader](#rolling-day-ending-2026-12-15-151945-utc). Private snapshot
`pilot-summary-20261216T200055Z.json`. This 24-hour window starts
after the [second AP update](esp-port.md#physical-update). The first
record is at 20:02:23 UTC on December 15. The last heartbeat is at
19:57:23 on December 16 and the latest frame at 19:59:46.

All six devices had 288 complete five-minute surveys each. There were
1,693 ZCL frames, zero incomplete surveys, leaves, missing periods,
failed tables, late intervals, interruptions or gaps. Both APs answered
the last survey (SLZB 134 ms, hub 325 ms). The single switch accounted
for both joins or rejoins and both parent changes. Its last recorded
change was from the plug to SLZB at 21:02:24 UTC on December 15.
One route change was recorded. The LED controller sent 12 frames in
the window, most recently on December 16. No active
probe or command was sent. Surveys cannot exclude shorter outages.

The 11 logged commands had a 397 ms median and 2,574 ms p95. Two
commands were superseded. One publish error is still counted. The
[earlier readback failure](dimmer.md#missing-onoff-readback) remains
in this window and the aggregate does not date individual errors.
At 20:54:44 UTC the rolling window will exclude pre-update commands.
The AP stability assessment does not depend on that cutoff. Use the
[paired reads](dimmer.md#two-channel-queue) for the measured difference
in read latency. They do not establish relay actuation time.

The next sweep at 20:02:23 UTC confirmed both APs after the 24-hour
mark. The SLZB answered in 134 ms and the hub in 293 ms. The refreshed
window (`pilot-summary-20261216T200231Z.json`) contained 1,694 frames
and 288 complete surveys per device. No leaves or gaps were recorded.
One parent change and one route change aged out of the rolling window.

### RF isolation precheck

2026-12-16 20:05:43 UTC, same Mac and checkout. Read the [pinned
summary](#rolling-day-ending-2026-12-15-151945-utc) without transmitting
a device command. See private `pilot-summary-20261216T200543Z.json`.
For each router, compare the two APs in `radio_links` with the last
complete snapshot. All six AP and router combinations had 288 samples
each and current neighbor entries at 20:02:24 UTC.

| Router | SLZB last LQI | Hub last LQI |
| --- | ---: | ---: |
| Original plug | 255 | 255 |
| Zbeacon plug | 255 | 255 |
| LED controller | 255 | 16 |

Both APs listed the same three routers. Neighbor data can persist
between updates. These values cannot prove packet delivery over a
particular link. Combined with the [prior fallback](#path-interruptions)
they rule out accepting the current layout as verified separate RF
zones. A power interruption with this layout tests recovery under
overlapping coverage. To test isolated delivery, separate or shield
the lab zones including their routers and establish absence of a
cross-zone RF path in both directions before restoring Ethernet.

## December 25 recovery check

**Follow-up with guest and hub access.** The [retained journal](#december-24-power-loss)
and [supervisor log](hub-restart.md#december-24-blocked-start) confirm
that Slot 2 blocked startup after an unclean stop. The next section
preserves what the rolling summary alone showed.

**Physical observations, 2026-12-25 15:29:33 UTC.** A power outage
was reported on December 24. The observer was collecting frames, but
**none of 288 surveys obtained a usable Slot 2 neighbor table**. The
SLZB returned neighbor data in all 288. Two-AP operation remains
unverified after the outage. This was an uncontrolled event. The
summaries alone cannot date the failure or identify which hosts lost power.

The [device totals](pilot-20261225.csv) omit individual last-frame times
and compare the December 16 window with the latest completed sweep.
Each column below covers up to 24 hours. The first available record in the newer window
is December 24 at 15:30:41 UTC. Its last heartbeat is
December 25 at 15:25:41 UTC. The first 1 min 8 s of the rolling
window have no records. Neither summary covers the intervening week.

| Observer measure | Dec 16 20:07:51 UTC | Dec 25 15:29:33 UTC |
| --- | ---: | ---: |
| Heartbeats | 288 | 288 |
| Complete / incomplete surveys per device | 288 / 0 | 0 / 288 |
| Table failures, Slot 2 / SLZB / LED controller | 0 / 0 / 0 | 288 / 0 / 1 |
| Last successful Slot 2 / SLZB table time (ms) | 304 / 140 | — / 183 |
| ZCL frames / devices sending frames | 1,694 / 6 | 1,590 / 5 |
| Joins or rejoins / leaves | 2 / 0 | 2 / 0 |
| Logged commands | 11 | 0 |

The last Slot 2 success in the older summary was December 16 at 20:07:23 UTC.
On December 25 the latest failure came at 15:25:51 UTC, 10 seconds
after the SLZB result. A failed query
can indicate a timeout or an unusable table. It cannot establish
radio failure, the state of the AP process or packet loss.

- The last known next hops for both plugs, the LED controller and
  TS0201 were SLZB. Both switches had unknown next hops. The single
  switch accounted for both joins or rejoins. The [observer](../../integrations/zigbee2mqtt/observer/observe.cjs)
  requires complete tables for parent and absence checks. Zero recorded
  changes or absences have little diagnostic value here. Next hops do
  not identify the AP that carried a particular frame.
- The LED controller sent no observed ZCL frames. It still appeared
  in all 288 SLZB neighbor samples. The controller's own table failed
  once. Cached entries cannot confirm OnOff readback. No commands
  were timed, so there is no new latency or actuation result.
- Neither window reported a gap event, interruption or late interval.
  This only describes records inside each window. A stopped observer
  cannot record a power outage while offline.

**Reproduction.** Darwin 27.3.0 arm64, Python 3.15.2, Fabric
`2429345` with local changes. Last recorded deployment was the
[standalone host](lan.md#physical-transfer), [Slot 2](linux-ap.md#physical-transfer),
[SLZB](esp-port.md#physical-update) and [queue update](dimmer.md#two-channel-queue).
From the checkout root on the lab Mac with the pinned guest certificate
and bearer, run the private commands below. The comparison uses saved
inputs. A fresh GET advances the window.

```sh
rtk proxy python3 -B .local/pilot/check-dec16/survey.py
rtk proxy python3 -B .local/pilot/check-dec25/snapshot.py
rtk proxy python3 -B .local/pilot/check-dec25/test_slot2.py
```

Private inputs are `pilot-summary-20261216T200751Z.json` and
`pilot-summary-20261225T152933Z.json`. The earlier December 25 capture
at 15:15:41 had 286 heartbeats but only 285 finished surveys. The
15:16:13 refresh included the remaining result. Two further surveys
confirmed the failure. Do not sum these overlapping windows.
In the CSV a blank frame time means no observed frame, and a blank
failure count means the device was not queried as a router.

**Simulated supervisor behavior.** Three offline tests passed against
the December 15 controller copy (SHA-256
`138c89d20163c412d53d5a5803776cade94063ff7039e0420ef09de9623b3a12`).
Two orderly cycles succeeded with temporary records and a mock guard.
A changed PAN file after a clean stop blocked startup. With active
markers left behind and both locks released, startup required manual
review before invoking the guard. See the separate physical evidence below.

## December 24 power loss

**Observed on hardware, reviewed December 25.** A power outage
was reported. The [daily extract](pilot-daily-20261225.csv) covers
the December 15 client update at 20:54:44 UTC through the December 25
snapshot at 15:29:33 UTC. Both boundary dates are partial. December 24
spans two guest boots. Times below are UTC.

| Journal measure | Before the break | After the break |
| --- | ---: | ---: |
| SLZB table successes / attempts | 2,464 / 2,464 | 288 / 288 |
| Slot 2 table successes / attempts | 2,461 / 2,464 | 0 / 288 |
| Complete surveys of all six devices | 2,451 / 2,464 | 0 / 288 |
| ZCL frames | 13,606 | 1,590 |
| Recorded leaves | 0 | 0 |

The three early Slot 2 failures on December 19, 21 and 22 each cleared
by the next survey. Ten other incomplete surveys involved router tables.
Count a survey once across six device snapshots. Two extra heartbeats
on December 18–19 lacked a corresponding survey. The coordinator and
SLZB answered every recorded survey. These are table results, not a
packet delivery rate.

| December 24 UTC | Evidence |
| --- | --- |
| 10:12:23 | Last pre-outage observer heartbeat and successful Slot 2 table. |
| 15:30:31–40 | New guest boot journal, then coordinator, observer and Zigbee2MQTT active. |
| 15:30:41 | First new heartbeat and successful SLZB table. The 5 h 18 min 18 s between heartbeats bounds the observation gap. Exact power and radio downtime are unknown. |
| 15:30:51 | First failed Slot 2 table after boot. The [hub supervisor](hub-restart.md#december-24-blocked-start) refused startup. |
| 15:31:30–15:32:20 | First frames from the two-channel switch, Zbeacon and original plug, in that order. |
| 16:17:29–31 | Two join or rejoin events for the single switch, 32 ms apart, then a frame. These may describe the same transition. |
| 17:08:01 | First observed TS0201 frame after boot. Its last pre-outage frame was at 09:55:21. |

The **last LED frame in this extract was on December 16**, well before the
outage. Its own neighbor table answered 287 of 288 queries after boot.
[OnOff later responded](#december-25-bidirectional-lqi). No command timing samples were found in the
retained client journal for this period.

**State checks.** The [transfer](lan.md#physical-transfer) comparison
verified the PAN, coordinator and Trust Center, six device identities,
key records and replay floors against the transfer baseline. Guest
NWK / APS limits at 10:00 and 15:30:32 on December 24 were
184770561 / 184619028. By 16:00 they advanced to 184774657 / 184623124.
On December 25 the SLZB reported OTA0 selected and running, no startup
block, and TX / RX increasing from 23984 / 21310 to 23987 / 21312.
Drops stayed at 30 and authentication, replay and malformed counts
were zero. This establishes live traffic on one path. No controlled
power cut, isolated RF trial or active endpoint command was performed.

**Reproduce.** Same Mac and checkout as above, December 25 at
15:44–15:46 UTC. Guest Linux 7.0.14-33-pve x86_64, Python 3.13.5,
Node 24.24.0, verified coordinator `7ab84b7` and [client queue](dimmer.md#two-channel-queue).
With owner SSH sessions and the private lab environment, from the root run

```sh
rtk proxy python3 -B .local/pilot/check-dec25/review.py pve details
rtk proxy python3 -B .local/pilot/check-dec25/review.py check details
rtk proxy python3 -B .local/slzb/owner_status.py
rtk proxy python3 -B .local/pilot/check-dec25/daily.py
```

The last command renders the saved guest extract. It verifies six
snapshots per survey. The live review also checked distinct aliases,
consistent completeness and one result per AP in each sweep. Keep
the source logs and site identifiers private.

## December 25 bidirectional LQI

**Physical pilot, both links up.** After the [reviewed start](hub-restart.md#first-reviewed-start)
all five OnOff reads returned fresh Boolean values at 17:35:05–07 UTC.
The original plug, Zbeacon and LED controller took 117, 255 and 263 ms
in parallel. The two-channel switch took 1,505 and 675 ms on endpoints
1 and 2 in sequence. This confirms LED reachability after a long gap in
reports. The probe read state without switching loads or testing the MQTT queue.

Three [neighbor surveys](pilot-lqi-20261225.csv) ran at 17:35:41,
17:35:58 and 17:36:16 UTC. Each column names the receiver reporting
the LQI. A blank CSV field means no matching neighbor. Zero is a
reported value. The first round overlapped a scheduled observer sweep.

| Router | SLZB at router | SMHUB at router | Router at SLZB | Router at SMHUB |
| --- | ---: | ---: | ---: | ---: |
| Original plug | 111–117 | 47 | 255 | 255 |
| Zbeacon plug | absent | 141–159 | 255 | 255 |
| LED controller | 1 | 0 | 255 | 118–128 |

Use the **plug-side** readings to choose Zbeacon for SMHUB and the
original plug for SLZB. Both AP tables listed both plugs at 255.
Tables can be cached, and the [backbone](../../crates/ziggurat-phy-zloe/src/lib.rs)
can assign LQI 255 by default (`backbone_lqi`, AP revision `0fbf263`).
The entries cannot establish direct RF reception or physical distance.
The LED controller listed the original plug at 51–53 and reported it
as its active next hop toward the coordinator at 17:37:31. Both plugs
returned ZDO status 0x84 (NOT_SUPPORTED) for a routing table request.

At 17:37:58–17:38:04 UTC, the probe alternated between plugs for three
rounds. The coordinator's active next hop was SLZB for both plugs
before and after. The authenticated receive counters on the coordinator
showed a different pattern during the replies.

| Plug | Read times (ms) | SLZB counter increases | SMHUB counter increases |
| --- | --- | --- | --- |
| Original | 98, 98, 97 | 4, 4, 4 | 0, 0, 0 |
| Zbeacon | 138, 149, 133 | 0, 0, 0 | 4, 5, 3 |

Only one peer advanced in each interval. This supports replies via
SMHUB for Zbeacon and SLZB for the original plug. The [transport](../../crates/ziggurat-phy-zloe/src/psk.rs)
persists the highest authenticated counter before delivery (`open` and
`open_batch`, coordinator `7ab84b7`, inspected December 25). Deltas
can include unrelated traffic and skipped values. They cannot count
responses, identify [individual packets](ingress.md) or prove RF isolation.

**Method.** Same lab Mac and guest as the power-loss review, Zigbee2MQTT
2.14.3, zigbee-herdsman 11.2.0, SMHUB 1.0.3.beta1. Admission closed.
Use the read-only adapter with test writes disabled. Match cluster 6,
attribute 0, endpoint, transaction, success and Boolean type. Query
[paginated tables](../../integrations/zigbee2mqtt/observer/observe.cjs)
with ZDO 0x31 for neighbors and 0x32 for routes. Match the extended PAN,
IEEE and network address and exclude former children (relationship 4).
For each serial read, sample both verified peer counters immediately
before the request and after its response. Private site commands and
logs are indexed in `.local/pilot/delivery-dec25/record.md`.

## Alpha observation baseline

**Private pilot, 2026-12-27.** The 72-hour observation window starts
at 21:09:04 UTC on December 27 and ends at the same time on December 30.
The preceding 24 hours include migration, client changes and planned
maintenance. Keep this comparison day separate from the trial.

| Previous day or starting snapshot | Observation |
| --- | --- |
| Inventory at start | 34 devices across 18 model labels, 33 online and one intentionally unpowered |
| Observer coverage | 291 heartbeats, longest interval 300.003 s, three starts and three stops |
| Incoming traffic | 78,356 packets via SLZB and 57,253 via SMHUB before deduplication, 35,461 ZCL frames counted independently |
| Successful AP table reads | SLZB 291, SMHUB 290. Median / p95 elapsed times were 428 / 692 ms and 718 / 1,104 ms respectively |
| Unavailable data | 31 route table failures. The unplugged router accounted for 280 of 290 unavailable neighbor tables |
| Client errors | 18 configuration failures, including 15 across two SRTS-A01 thermostats. Three set timeouts across TS0001_power and JR-ZPM03 |
| Command latency | No instrumented command durations. Neither a success fraction nor latency percentiles can be derived from these errors |

**Method.** On Debian 13 amd64, Node 24.24.0, Zigbee2MQTT 2.14.4,
use the existing observer and service journals. Capture three adjacent
24-hour intervals, each including its start and excluding its end.
Record membership with its own sample timestamp. Count events within
each interval and retain the service start times, gaps and sample counts.
Report each percentile from its underlying observations. Never add
overlapping dashboard windows or average daily percentiles. A missing
interval remains unknown. Check for reboot or journal rotation before
assessing continuity. The private log holds the commands, digests and
per-device details. The publication decision remains open.

### Day one and a rolling checkpoint

**Physical pilot, December 29, 2026.** The first scheduled cut covers
December 27 21:09:04.573860 UTC through the next 24 hours. The observer
journal reached the start boundary. This interval includes planned
[interruptions](#slzb-cable-interruption-and-restart) and the
[routing update](#december-28-routing-update). It mixes firmware versions.

| Day one | Observed |
| --- | --- |
| Observer | 288 heartbeats, maximum interval including boundaries 300.004 s, two starts and two stops |
| Incoming packets before deduplication | 84,422 via SLZB and 85,069 via SMHUB. Independently counted 53,630 ZCL frames |
| AP neighbor table success, median / p95 | SLZB 286/288, 454 / 822 ms. SMHUB 287/288, 813 / 1,419 ms |
| Survey gaps | 418 first failures, 335 unavailable table records including 288 for the unpowered router |
| Client | No matched configuration or SET failures. No instrumented command durations. The scheduled parser omits GET and Time reply errors |

AP denominators count successful and unavailable records for each AP.
The journal also holds 289 neighbor coverage events. Use each event's
own timestamp at the cut boundaries.

**Separate rolling 24 hours ending December 29 14:33:25 UTC.** At
41 h 24 min into the trial, the read-only overview reported 33 of 34
devices online. The unpowered router was the only missing table (20/21).
One LED controller had two offline intervals of about 15 minutes each.
The observer recorded 98,231 ingress packets via SLZB, 92,401 via SMHUB,
287 heartbeats, five late intervals and zero reported interruptions.
The client summary counted ten failed SET log entries and no instrumented
command times. Attribution and physical delivery remain unknown. Reconcile
with the client journal and keep [Time replies](clients.md#aqara-e1-time-replies)
separate. This window overlaps day one and includes the
[paired S3 change](update.md#paired-s3-update-on-an-enrolled-u). Exclude it
from the sum of the three scheduled cuts.

## Isolated Ethernet interruption

**Host simulation, December 27, 2026.** The
[standalone coordinator trial](../../coordinator/src/tests.rs) now
forwards one AP's loopback UDP through a relay. Both APs stay enrolled
and powered. The simulated radio zones have no shared RF path. After
the existing restart and two-way checks, the relay drops both directions
for AP 2. The first downlink returns `NwkNoAck` for AP 2. A separate
exchange with the other zone succeeds in both directions while the
interruption continues. After restoring UDP, the affected device initiates
a fresh exchange, followed by a new downlink. Each successful message
requires both APS acknowledgement and receipt of the tagged payload.

| Run | Time to failed downlink | Datagrams dropped through failure | Time for both fresh messages after restoration |
| --- | ---: | ---: | ---: |
| 1 | 1,636 ms | 14 | 420 ms |
| 2 | 1,681 ms | 15 | 376 ms |
| 3 | 1,687 ms | 15 | 401 ms |

These durations include stack processing on the host. Recovery begins
with device traffic. The trial leaves idle recovery, one-way loss, radio
overlap and hardware timing open. The older simulator also passed both
partition tests. Its direct RF fallback uses two radio-equipped peers.
The standalone coordinator has no radio.

**Reproduce.** Darwin 27.3.0 arm64, Rust 1.100.1, checkout `2429345`
with working changes, public driver `86662bd`, offline Cargo cache and
the [host prerequisites](../../tools/README.md). Run from the repository root.

```sh
cargo test --offline --locked -p ziggurat-sim --features loopback-test --test distributed -- partition --test-threads=1
for n in 1 2 3; do
  cargo test --offline --locked --manifest-path coordinator/Cargo.toml --features linux-ap --bin fabric-coordinator -- tests::fabric_on_public_ziggurat radio::tests::no_rf_fallback --exact --nocapture
done
```

## SLZB cable interruption and restart

**Planned intervention, December 28, 2026, UTC.** Include this event
in day one of the [alpha trial](#alpha-observation-baseline) and label
it separately from spontaneous outages. Same pilot, overlapping coverage,
SLZB-06Mg24U running the [signed application](esp-port.md#physical-update).
The owner connected USB power, unplugged the PoE cable and reconnected it.
The owner found the power bank off. Neither rail voltage nor the instant
of power loss was recorded. No test commands were sent to end devices.

| Observation | Result |
| --- | --- |
| Workstation ICMP probe start times | First missed SLZB probe 12:40:57.094, first responding probe after 32 misses 12:41:50.381. The coordinator host answered every control probe. |
| Observer within those bounds | 83 ingress records on SMHUB, zero on SLZB. Independently, 50 ZCL frames from ten devices, including 44 reports. Four devices had SLZB as the last recorded next hop. |
| SLZB transport | At 12:40:12 the TX/RX counts were 323,644/314,865. At 12:41:58 they were 3/4 and at 12:43:32 they were 150/149. Both saved counter limits advanced by 4,096. |
| Recovery | First SLZB ingress 12:41:51.182, first report ingress 12:42:05.578. The next neighbor survey returned SLZB in 420 ms and SMHUB in 1,044 ms. No client, broker, observer or coordinator restart. |

The [volatile transport counters](../../firmware/esp32-slzb/main/secure_zloe.c)
and [startup state](../../crates/ziggurat-ot/src/lib.rs) show a restart
between status reads. Its precise timing and cause are unknown. The
53.287 s ICMP interval estimates loss of IP reachability. Probe spacing
varied and the time of cable insertion was not measured. The observer
[excludes AP identities from device attribution](../../integrations/zigbee2mqtt/observer/observe.cjs).
Sixteen SMHUB ingress records had no identified device. They cannot
prove that the disconnected SLZB was transmitting or forwarding over RF.
The remaining traffic establishes continued reception through SMHUB.
No conclusion about uninterrupted control or individual downlink paths
follows. A powered link-loss test still needs independent continuous
power, restart checks and identifiable radio traffic during the cut.

**Method.** Darwin 27.3 arm64, Python 3.15.2, checkout `cdd4a21` with
working changes. Compare the half-open ICMP interval against observer
UTC timestamps, keeping ingress separate from ZCL. Check authenticated
status before and after, then wait for the scheduled survey. The private
day-one record contains commands, digests and per-device evidence.

## Hub reboot and competing MQTT publishers

**December 28, 2026, UTC, alpha day one.** During the subsequent supply
changes the owner reported a brief power loss on SMHUB with Ethernet
connected. The last and next SMHUB ingress records were at 13:13:56.349
and 13:18:31.685. The [supervisor](hub-restart.md#recovery-after-a-new-boot)
reported active, ready for the current boot, advancing health and no fault.
Both APs returned neighbor tables at 13:28:36–37. This is one observed
automatic Slot 2 recovery. Power timing and storage durability remain open.

The hub also hosts the external MQTT broker. A retired Zigbee2MQTT service
started on boot using the same base topic as the pilot. The retained bridge
was online but advertised a different coordinator. Only 31 of its 33 device
addresses matched the pilot's 34. Device traffic continued even after the
retired service was stopped and left a retained offline status.

| UTC | Observation |
| --- | --- |
| 13:35:44–50 | Disabled autostart and stopped the retired client through the [hub API](https://github.com/smlight-smhub/smhub-services/blob/33c6ad7d96685087686b3233311b60db414cc7a0/api/openapi.yaml). OpenRC confirmed the service was stopped and absent from all runlevels. |
| 13:37:18 | Restarted only the pilot Zigbee2MQTT client after checking for retained commands. The coordinator and observer kept their process IDs. Count this planned restart in the trial. |
| 13:37:33–53 | A new subscription confirmed online status, the expected coordinator and all 34 addresses. All names matched and only the intentionally disconnected router was offline. HA discovery coverage remained at 31 current addresses. No HA registry or actuator test. |

**Method.** Same workstation and checkout as the cable test. Compare
observer ingress, current boot receipt, OpenRC state and fresh MQTT
subscriptions with the client database. Preserve all windows. SLZB also
restarted between 13:16:46 and 13:26:34. TX/RX fell from 754/747 to 122/105
and each reservation advanced by 4,096. The readings span two ingress gaps
and do not identify the cause or prove continuous USB power.

## Powered SLZB path interruption

**December 28, 2026, UTC, alpha day one.** One router's reports reached
the coordinator through SLZB before the interruption, through SMHUB
during it and through SLZB again after expiry. The observer recorded
seven, three and two [report arrivals](ingress.md) respectively in the
four minutes before, the blocked minute and the following minute.
The same router's neighbor table request failed during the interruption.
Two other routers whose last recorded next hop was SLZB returned their
tables in 1,058 and 1,572 ms while the path was blocked.

| Consecutive 60 s intervals | SLZB ingress | SMHUB ingress | ZCL frames | ZCL reports |
| --- | ---: | ---: | ---: | ---: |
| Before | 50 | 58 | 68 | 53 |
| Blocked | 0 | 215 | 55 | 47 |
| After | 48 | 77 | 63 | 53 |

The regular survey overlapped the interruption and generated traffic.
It obtained 15 of 21 neighbor tables compared with 19 of 21 in the prior
sweep. SMHUB replied in 777 ms. The SLZB request failed after 250 ms.
An independent MQTT subscriber saw 55 live device messages and no
availability changes during the block. These samples do not establish
a delivery rate, seamless control or the RF hops before the receiving AP.
There is no evidence here that SLZB itself forwarded a child's traffic
to SMHUB over RF.

**Method and recovery.** Same pilot as above, Linux 7.0.14-33-pve
x86_64, nftables 1.1.3. After a dry run, install two directional filters
as in [path interruptions](#path-interruptions) with one 60 s peer
element. Installation occurred between 13:53:26.631 and 13:53:26.634.
Use the latter as the start of the half-open interval. The guest dropped
112 incoming and 40 outgoing datagrams. Independent HTTP reads showed
[volatile TX](../../firmware/esp32-slzb/main/secure_zloe.c) advancing
from 5,676 to 5,697 within the block while RX held at 5,514. Peer status
went down and recovered. Both counters advanced after expiry and saved
reservations were unchanged. No restart was observed. Ethernet carrier
and PoE stayed connected.

The first SLZB ingress followed nominal expiry by 1.7 s and the first
report by 18.9 s. These are arrival times, dependent on offered traffic.
Verified expiry, deleted the temporary table and confirmed unchanged
service PIDs and the original 33 of 34 online. No manual device requests
or pairing changes. The private record holds scripts, timestamps and hashes.

## SLZB answered over Zigbee during a longer interruption

**Physical pilot with overlapping coverage, December 28, 2026, UTC.**
The standalone coordinator has no radio. With direct UDP to the powered
SLZB blocked in both directions, the coordinator still read the SLZB's
own routing table through SMHUB. A separate scheduled neighbor survey
had already reached the SLZB without a forced next hop.

| UTC | Evidence |
| --- | --- |
| 14:00:11.527–11.533 | Installed the same peer filter as in the [one-minute test](#powered-slzb-path-interruption) with a 900 s element lifetime. Management HTTP remained accessible. |
| 14:03:39.087 | The scheduled Zigbee neighbor table read of SLZB finished in 2,724 ms. |
| 14:04:54.425 | Sent one ZDO `Mgmt_Rtg_req` for page zero to SLZB. Selected SMHUB for this send only with [ForceNextHop](../../coordinator/src/client/bridge.rs). |
| 14:04:54.661–54.662 | [Secured ingress](ingress.md) through SMHUB showed the SLZB short address and cluster `0x8032`. The ZDO reply matched source address, cluster and transaction sequence. Status was success with all 11 entries in one page. Elapsed time was 237 ms. |

The isolation rule had over ten minutes left before and after the explicit
read. The incoming and outgoing drop counters stayed at 104 and 107
across that request. The response ingress had no optional source IEEE.
A separate NWK frame with the expected IEEE also arrived through SMHUB.
The two records have no shared packet identifier. The matching ZDO reply
and the isolated topology establish radio reachability of the SLZB itself.
They leave the intermediate RF hops, delivery for a child that stays
attached to SLZB and behavior after physical loss of Ethernet carrier open.
All six SLZB neighbor surveys starting from 13:58 through 14:23 UTC
returned tables. None listed a known end device as its child. In the
last sweep, other routers reported all 16 end devices as children.
No sweep covered every router, so the observer cannot establish unique
parentage from these records alone.

### Fifteen minutes blocked and five minutes of recovery

Compare three consecutive five-minute windows starting at 14:00:11.533
with the adjacent five minutes on each side. The comparison period
started about 45 s after the earlier one-minute interruption. Assign
each scheduled survey to its start window and include its normal retries.
The denominator includes the coordinator, two APs and 18 routers,
one intentionally unpowered. The explicit routing request above is
separate from these automatic neighbor reads.

During isolation the Linux guest dropped 265 incoming and 218 outgoing
UDP datagrams. All 2,257 secured ingress records used SMHUB. The observer
independently counted 1,045 ZCL frames including 868 reports. The AP's
volatile UDP RX counter stayed at 6,171 across isolation samples, its
TX counter advanced and its peer flag went down. One router whose
previous next hop was SLZB sent reports through both APs before the
block, through SMHUB during the block and through SLZB again afterward.

The kernel element expired automatically. The temporary table was
removed at 14:15:13.617. The first SLZB ingress arrived 8.023 s after
nominal expiry and the first SLZB report after 57.749 s. These timings
depend on device activity. The observer, coordinator and client kept
their process IDs. The SLZB counters continued without a reset.

| Survey | Tables | SLZB | SMHUB | Same 12 routers, median |
| --- | ---: | ---: | ---: | ---: |
| Before | 20/21 | 435 ms | 1,292 ms | 1,268.5 ms |
| Blocked 1 | 18/21 | 2,724 ms | 793 ms | 1,654.5 ms |
| Blocked 2 | 19/21 | 2,075 ms | 769 ms | 1,720 ms |
| Blocked 3 | 20/21 | 1,929 ms | 772 ms | 1,461.5 ms |
| Recovery | 20/21 | 455 ms | 744 ms | 1,110 ms |

The median uses only routers with a successful first attempt in all
five sweeps. This excludes slower failures and retries. Two routers in
the third blocked sweep needed a retry. The timings measure complete
neighbor table queries. No instrumented appliance commands were issued.

An independent subscriber saw 1,052 live device publications on 24 topics
during isolation and 374 on 20 topics during recovery. It saw no change
in bridge or device availability. The observer recorded no rejoin or gap.
In the recovery window 367 ingress records used SLZB and 431 used SMHUB.
The broker and client inventories still matched, with 33 of 34 online.

[Time response](clients.md#aqara-e1-time-replies) APS acknowledgement
timeouts numbered zero in the comparison window, nine during isolation
and five during recovery. One E1 accounted for eight of nine and all five
afterward. One router accounted for the remaining timeout. Earlier samples
show comparable bursts. A single interruption cannot establish causation.

**Reproduction.** Use the guest and firmware from the one-minute trial,
the regular five-minute [observer](../../integrations/zigbee2mqtt/observer/observe.cjs)
and a separate subscriber. Count ingress and ZCL independently, and
apply the [latency parser](../../integrations/zigbee2mqtt/observer/latency.py)
to the client journal over the same half-open intervals. The one explicit
read used the [unicast envelope](../../crates/ziggurat-protocol/src/wire.rs)
and the pinned [driver routing decision](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-zigbee/src/nwk/next_hop.rs#L250)
(reviewed December 28). Exact commands, private identifiers, timestamps
and hashes are in the day-one operator record.

## Commands during an SLZB interruption

**December 28, 2026, UTC, same pilot.** One dimmer completed an ON/OFF
cycle over SMHUB while direct SLZB UDP was blocked. The first round of
reads lost two requests both on interruption and on restoration. The
actuation followed a successful second round. This leaves the first
actuation immediately after loss untested.

| Round start UTC | Plug A | Plug B | Dimmer |
| --- | ---: | ---: | ---: |
| 14:39:59, before | 94 ms | 133 ms | 170 ms |
| 14:40:21, blocked | NWK no ACK | 198 ms | NWK no ACK |
| 14:40:52, blocked | 143 ms | 330 ms | 413 ms |
| 14:41:25, blocked | 173 ms | 289 ms | 263 ms |
| 14:42:25, restored | 602 ms | Reply timeout | Reply timeout |
| 14:43:01, restored | 234 ms | 237 ms | 716 ms |

All three baseline read responses arrived through SLZB. During the block
all observed responses arrived through SMHUB. The first failed requests
produced [NwkNoAck](../../crates/ziggurat-protocol/src/wire.rs) in the
client journal after about 193 and 366 ms. An unsolicited report from
plug A did not count as a read response. Following restoration, the two
client reply timeouts took 10 s each. The final round began 48.5 s after
nominal expiry. It bounds the next observed success for the three selected
devices. No continuous polling measured the precise recovery time.

With the dimmer confirmed OFF, a single MQTT ON at 14:40:53.613 and a
single OFF at 14:40:55.100 produced successful ZCL Default Responses in
335 and 254 ms. Separate reads confirmed ON in 237 ms and OFF in 211 ms.
The last post-recovery read also confirmed OFF. This verifies the device's
reported state, without an independent measurement of light output.

**Method.** Same hardware, client and expiring peer filter as above.
The guest installed the filter at 14:40:13.346–13.349 for 120 seconds.
It dropped 59 incoming and 40 outgoing datagrams. The element expired
and the table was removed by 14:42:15.419. Processes kept their PIDs.
Sent sequential, non-retained MQTT state reads to two TS011F plugs and
one ZB-DL01 dimmer. Only the dimmer received state changes. Timed from
publication until the test client saw both a fresh unicast OnOff attribute
read response for the endpoint and a matching live MQTT update. The
client waited up to 11.5 seconds per read. Count independent reads in
later rounds separately from the original failures. Keep pre-deduplication
ingress separate from ZCL replies. Two ingress records for plug A near
the first restored read produced one observed ZCL read response.

## Checking an AP before a command

**December 28, 2026. Coordinator-only change, host simulation.** With overlapping coverage
the first tagged command reached the device through the surviving AP.
An APS timeout remained possible even after the receiving application
observed the payload. The pilot continued running the baseline.

For a managed client unicast using `StackDecides`, the
[bridge](../../coordinator/src/client/bridge.rs) checks the likely direct,
source-route or table hop, falling back to the temporary join hint.
The [transport](../../crates/ziggurat-phy-zloe/src/lib.rs) reuses a
matched ACK less than one second old if no unicast went unanswered.
Otherwise it sends an empty authenticated `KIND_PROBE` to that AP, with
the usual 50, 100 and 200 ms ACK waits. Inbound reports alone cannot
satisfy this check. The [ESP receiver](../../crates/ziggurat-ot/src/zloe.rs)
already accepts this packet. Each new receive high-water mark incurs
an [NVS commit](../../firmware/esp32-slzb/main/secure_zloe.c), so the
coordinator sends no periodic heartbeat.

On failure the bridge invalidates active table routes through that hop,
discards the selected destination's matching source record and ignores a
matching join hint. The initial version withdrew the matching non-child
neighbor only for a direct AP destination. The [AP trial below](#ap-return-path-after-ethernet-loss)
exposed the need to do this for transit hops too. Peer enrollment and replay state remain intact.
The [pinned stack](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-zigbee/src/nwk/next_hop.rs#L239)
selects the route and handles discovery. No new client command is queued
after a timeout. Explicit client routes and stack-originated traffic
keep their previous behavior. Code reviewed December 28.

**Method.** Extend the [isolated trial](#isolated-ethernet-interruption)
with a second simulated RF link to the same router. Wait for reciprocal
Link Status and allow the ACK cache to expire. In the two-way cut, seed
both directions through AP 2, block its UDP, and require a new table hop
through AP 3. Check the unaffected zone and send a new tag immediately
after restoration. In the one-way cut, seed a healthy table route in
both directions via AP 3 and a higher-priority source route via AP 2.
Block only coordinator-to-AP 2 and observe authenticated ingress from
AP 2. Require receipt and APS ACK for the first command, the next one
and the first after restoration. Check that both APs remain enrolled
and that a second immediate check uses the previous ACK.

The [test](../../coordinator/src/tests.rs) observes successive tags on
one receiver. It measures dispatch to receiver observation separately
from dispatch to the APS verdict, using the normal five-second ACK
timeout. Herdsman uses an extended timeout for HA devices. Neither
timing is a physical ZCL readback. The one-way fixture supplies a
working reverse route and cannot establish automatic reverse repair.

**Results in the workspace suite.** The isolated control still failed
with `NwkNoAck` and the other zone kept working. With RF overlap the
coordinator switched the table hop from AP 2 to AP 3. Three probe
attempts preceded each first command under loss. The receiver reported
the expected tags in order.

| Condition | Tag | Receiver observation | APS verdict |
| --- | ---: | ---: | --- |
| Two-way cut, both routes initially through AP 2 | 77 | 531 ms | Timeout at 5,532 ms |
| Immediately after restoring UDP | 79 | 135 ms | Timeout at 5,070 ms |
| One-way cut, working return path via AP 3 | 81 | 398 ms | ACK at 428 ms |
| Same cut, subsequent command | 82 | 91 ms | ACK at 153 ms |
| Immediately after restoring UDP | 83 | 102 ms | ACK at 156 ms |

The standalone repeat gave the same five verdicts. Tags 77 and 79
arrived in 555 and 128 ms. Both timed out waiting for an ACK. Tags
81, 82 and 83 received ACKs in 427, 136 and 76 ms.

In development runs, restoration sometimes returned an ACK and sometimes
timed out. A trial adding a Node Descriptor read before the command
also timed out and delayed the command. That read was removed. The test
now explicitly seeds the initial route tables because periodic route
advertisements changed the starting state between runs. Discovery still
needs usable RF links in both directions.

The check cannot repair the remote device's return path. A cut just
after a matched ACK can also escape the one-second cache. Measure that
window, concurrent sends, queue delays and false withdrawals from storage
stalls before rollout. Trace the actual return hops on both APs and
verify readback before repeating an uncertain action.

**Reproduce.** The current test includes the AP changes below.
Darwin 27.3.0 arm64, Rust 1.100.1, checkout `cdd4a21`
with working changes, driver `86662bd`, offline [host prerequisites](../../tools/README.md).
Run from the repository root with synthetic PAN state.

```sh
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --features linux-ap --bin fabric-coordinator -- tests::fabric_on_public_ziggurat --exact --nocapture
cargo test --offline --locked --workspace --all-targets --features linux-ap --manifest-path coordinator/Cargo.toml -- --nocapture
cargo test --offline --locked -p ziggurat-phy-zloe --lib
cargo test --offline --locked -p ziggurat-sim --features loopback-test --test distributed -- partition --test-threads=1
```

## AP return path after Ethernet loss

**December 28, 2026. Host simulation and ESP build.** With AP 2's UDP
blocked in both directions, AP 2 reached the coordinator over an ordinary
Zigbee router and AP 3. The first command reached the router before the
return path recovered. Its APS confirmation still timed out. A new command
received confirmation while the cut remained in place. These simulations
preceded the [pilot update](#december-28-routing-update).

The [Linux](../../crates/ziggurat-phy-zloe/src/lib.rs) and
[ESP](../../crates/ziggurat-ot/src/zloe.rs) APs flag a failed direct
unicast that requested an ACK from the pinned coordinator. A successful
acknowledged send clears a pending failure. The coordinator has no radio,
so retransmitting the same MAC frame over the air cannot reach it.
On the next one-second health tick the [shared handler](../../coordinator/src/uplink.rs)
withdraws the matching non-child neighbor and invalidates active routes
through address zero. It preserves children, enrollment and routes via
other hops. There is no idle polling traffic.

The pinned driver's [relay decision](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-zigbee/src/nwk/next_hop.rs#L179)
cannot start discovery for traffic relayed from another router. If there
is a live router link but no route or discovery in progress, the AP
originates a background ZDO Node Descriptor request to the coordinator.
This triggers normal NWK discovery. A [route reply](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-zigbee/src/nwk/routing.rs#L902)
can update the intervening router too. The AP attempts at most one such
read per [discovery window](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-zigbee/src/constants.rs#L367)
(default 10 s), even if the queue is full. Sources reviewed December 28.

In an intermediate run the router received confirmation but AP 2's own
tag 84 timed out. The coordinator still preferred its direct neighbor
when sending APS ACKs. The [bridge](../../coordinator/src/client/bridge.rs)
now withdraws that neighbor on a failed check even when the AP was only
the first hop to another destination. Tag 84 then received an ACK.

**Method and results.** The [trial](../../coordinator/src/tests.rs) uses
two pinned APs with no direct RF link to each other. Establish reciprocal
Link Status, seed both directions via AP 2, then block its UDP. Sample
both return tables every 50 ms from dispatch of tag 77. In the workspace
run AP 2 selected the router and the router selected AP 3 at 3.585 s.
The unaffected zone also passed. Each command below has its own timer.

| Condition | Tag | Receiver observation | APS verdict |
| --- | ---: | ---: | --- |
| Two-way cut, first command | 77 | 594 ms | Timeout at 5,592 ms |
| Same cut, new command | 78 | 106 ms | ACK at 236 ms |
| Immediately after restoring UDP | 79 | 150 ms | ACK at 229 ms |
| Coordinator to AP 2 blocked, working reverse path | 81 | 395 ms | ACK at 419 ms |
| Same one-way cut | 82 | 122 ms | ACK at 164 ms |
| Immediately after restoring UDP | 83 | 98 ms | ACK at 152 ms |

Authenticated ingress identified AP 3 for AP 2's tag 84 during the cut
and AP 2 for tag 85 after restoration. Both received APS ACKs. The test
accelerates reciprocal Link Status before tag 85, so natural handback
time remains unknown. A standalone run observed the return hops at
3.584 s and the same verdicts. The isolated control still failed with
`NwkNoAck`. These runs do not establish physical recovery times, delivery
to sleepy children or behavior without an acknowledged uplink attempt.
No client command was replayed to repair the route.

**Reproduce.** Use the host commands and environment above, plus the
[ESP build prerequisites](esp-port.md#reproduce-offline) with Xtensa
Rust `860c29730` and ESP-IDF 5.5.6 (`880a203a`). Run from the repository
root, using a disposable build tree for the firmware.

```sh
cargo test --offline --locked -p ziggurat-zloe-core --lib
cargo test --offline --locked --manifest-path experiments/esp-public/Cargo.toml --workspace --lib
unset FABRIC_OWNER_KEY
sh firmware/esp32-slzb/build.sh u-public
```

The coordinator workspace passed 83 tests, the transport 32, the partition
filter 2, the core 19 and the ESP workspace 31 including the same 19 core
tests. Two compatibility tests and one C fixture were ignored by default.
The ownerless ESP32-S3 app linked at 1,231,872 bytes, SHA-256
`dcc3fa4cdf19402cc3fab7e2a1a842268c29bcf1d2b0a5c656399b2d928217d4`.
This was a build check only. No hardware was flashed.

## December 28 routing update

**Physical pilot, December 28, 2026, UTC.** Day one of the [alpha
observation](#alpha-observation-baseline) spans two software versions.
Retain all interruptions and the missed SMHUB survey at 15:41:04 in
the raw results. The update preserved the PAN and both AP identities.
The device IDs and friendly names in the 15:42 snapshot matched all
34 entries from 13:37. Only the intentionally unpowered router was
offline. Joining remained closed.

| Component | Observed interval | Evidence |
| --- | --- | --- |
| Coordinator | 15:35:23.997–15:35:33.893 | Observer stop to start, 9.896 s. The coordinator reserved another 4,096 NWK and APS counters each. |
| SLZB | 15:36:08.191–15:36:41.648 | Gap between ingress packets, 33.457 s. The observer recorded 70 packets via SMHUB and 14 ZCL frames. |
| SMHUB Slot 2 | 15:38:27.173–15:42:05.935 | Gap between ingress packets, 218.762 s. The observer recorded 399 packets via SLZB and 89 ZCL frames. |

Ingress counts precede deduplication. The observer counted ZCL frames
separately. Packet gaps include quiet time and maintenance. Neither
interval measures Ethernet failover latency.

The SLZB update request ended without a complete HTTP response. An
independent status read verified the new ELF, matching running and boot
slots, both counter reservations and authenticated traffic. There was
one upload. On SMHUB the old supervisor saw `AP_IDLE` and then required
the retired MQTT client to be running. The operator checks verified
the stop receipt, exclusive ownership, counter floors and unchanged
state before completing the stop. The revised supervisor keeps the
old client off and checks the broker and hub services. Slot 2 reported
`AP_BINDING_OK`, `AP_STARTED` and `AP_HEALTH`. Its radio firmware
and the other slot were unchanged.

At 15:42:19 a read-only client used the normal route for a ZDO
`Mgmt_Lqi_req` at index zero on each AP. SLZB returned the first two
of 19 entries in 72 ms and SMHUB the first two of 15 in 88 ms.
Both matching replies arrived through their respective APs. At 15:45:34
and 15:45:35 the scheduled survey refreshed both tables in 601 and
917 ms respectively. The dashboard feed reported a current inventory
of 34 devices. These are direct checks after recovery.
The [first command during a cut](../../README.md#known-issues)
still needs a separate physical test with the new software.

**Build and verification.** Same checkout and driver as the simulation.
Use the [Linux AP build](linux-ap.md#reproduce) for RISC-V and the
coordinator release build for x86-64 Linux musl without `linux-ap`.
Use the [owner-enabled ESP build](esp-port.md#physical-update) for
the ESP32-S3. The operator retained the exact artifacts, SHA-256 digests,
commands and private logs. Compare the running executables and ELF to
those artifacts, check counter advancement and compare authenticated
ingress against the service journal and the MQTT inventory.

## SLZB interruption after the routing update

**Physical pilot, December 28, 2026, UTC.** In one repeat of the
[120-second interruption](#commands-during-an-slzb-interruption),
all three devices returned fresh states in the first round under loss
and the first round after restoration. The earlier run returned one
of three in each round. The first read began 8.615 s after blocking
UDP, so this leaves the first seconds of the outage unmeasured.

Use the same plugs, dimmer, request order, 11.5 s observation limit
and [updated software](#december-28-routing-update). Measure each
sequential MQTT GET until both a unicast ZCL read response and a
matching live MQTT update arrive. Record client errors independently.
The AP column identifies where responses entered the coordinator.

| Round start UTC | Plug A | Plug B | Dimmer | AP |
| --- | ---: | ---: | ---: | --- |
| 15:53:03, before | 107 ms | 162 ms | 283 ms | SLZB |
| 15:53:26, blocked | 1,125 ms | 2,019 ms | 2,248 ms | SMHUB |
| 15:53:57, blocked | 336 ms | 492 ms | 354 ms | SMHUB |
| 15:54:30, blocked | 264 ms | 545 ms | 430 ms | SMHUB |
| 15:55:30, restored | 177 ms | 372 ms | 426 ms | SMHUB |
| 15:56:07, restored | 205 ms | 223 ms | 292 ms | SLZB |

After the second blocked round confirmed OFF, the dimmer returned
successful ZCL Default Responses to ON and OFF in 229 and 240 ms.
Two additional reads confirmed ON and OFF in 208 and 281 ms. The
dimmer ended OFF. The plugs received reads only.

**Two client timeouts despite 20 observed readbacks.** Zigbee2MQTT
logged `Ziggurat request timed out` for the baseline dimmer read and
the second blocked read of plug B, 10.005 and 10.003 s after publication.
Both responses had arrived within 500 ms. The [adapter](../../integrations/zigbee2mqtt/ziggurat.cjs)
waits for delivery confirmations and the ZCL response separately
(`request` and `unicast`). The timeout alone cannot identify the missing
confirmation. [Follow-up tracing](clients.md#delivery-after-a-zcl-reply)
covered nine more reads without a timeout. Neither first round at a transition logged a GET error.
Keep the [known issue](../../README.md#known-issues) open.

The guest installed the expiring two-way filter at 15:53:17.774–.777
and removed the empty table at 15:55:19.834. It dropped 59 incoming
and 48 outgoing UDP datagrams. The observer counted 204 ingress
records via SMHUB, zero via SLZB and 65 ZCL frames during the cut.
SLZB management remained reachable. It reported its peer unavailable
and later live again. Its counters showed no reset. The first subsequent
SLZB ingress was 5.310 s after nominal expiry. Both APs answered the
next scheduled survey. The guest services kept their PIDs.

This run shows continued service with overlapping coverage under UDP
loss. It cannot establish the exact RF path, behavior on physical link
loss, or a success rate across independent outages. Keep the intervention
and timeouts in day one. The operator record holds the timed commands,
filter counters, per-device observations and journal extracts.
