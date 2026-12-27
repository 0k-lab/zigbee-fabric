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
