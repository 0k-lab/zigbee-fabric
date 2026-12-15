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
obstructions toward the SLZB. Its parent remained the original plug. That plug reported
LQI 117 at 15:22 and 47 at 15:27. Temperature and humidity frames arrived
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

The LED controller's last ZCL frame in the summary was on December 14. At 15:21 UTC on December 15 the operator's
`stability-run.md` parallelread probe above verified all three OnOff
reads. The plug took 101 ms, Zbeacon 172 ms and LED 160 ms. Active
next hops before and after were SLZB, hub and SLZB respectively.
