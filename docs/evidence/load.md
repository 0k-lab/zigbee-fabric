# Concurrent AP and device reports

2026-12-14. Host simulation on Linux 7.2.12 arm64 (OrbStack on Apple
Silicon), Node 26.13.0, loopback UDP and tmpfs. From the repository root
with the [Linux build and client dependencies](monorepo.md#reproduction),
run either workload in the [pinned container](../../tools/test-linux.sh).

```sh
sh tools/test-linux.sh 16 16
sh tools/test-linux.sh 64 4
```

The second argument sets synthetic device addresses per AP. Omit it for
the original transport trial. [The harness](../../tools/multi-ap.cjs)
sends one encrypted OnOff report per address through the real coordinator
and checks the exact payload and endpoints at the Herdsman adapter.
APs send concurrently and wait for each ACK before the next report.
[Unicast](../../crates/ziggurat-zloe-core/src/lib.rs) allows three attempts
at 50 ms each. Retries keep the inner frame and use fresh transport nonces.

A second pass replaces one AP's reports with 128 simultaneous probes.
The test checks every remaining report, rejects duplicates, fails on
exhausted retries and probes the busy AP again after the burst. It
observes late arrivals for another 500 ms. Timings include Node scheduling.
The devices have distinct NWK addresses without joining, RF or child queues.

## Baseline

The load container alone ran with `--pull=never` and the cached
[Path 1](path1.md) debug server, SHA-256
`4f9a825bd57c156efb101eaeffc310108316554fba2cc02449004fd27049aba1`,
before the concurrent Rust changes. Local logs are `build/load-path1-{1,2,3}.log`.
The rate covers the burst through the last observed report. Latency is
from the first send to the adapter for delivered reports.

| Run | Reporting APs | Burst probes ACKed | Reports seen | Retries | p95 ms | Reports/s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 16 | — | 256/256 | 0 | 38.19 | 2256 |
| 1 | 15 | 33/128 | 240/240 | 29 | 63.99 | 1418 |
| 2 | 64 | — | 256/256 | 12 | 87.46 | 1689 |
| 2 | 63 | 33/128 | 242/252 | 133 | 136.09 | 1079 |
| 3 | 64 | — | 232/256 | 1 | 71.64 | 1730 |

Run 2 exhausted retries for ten reports. Run 3 received every transport
ACK yet missed 24 reports before the adapter check. Both failed. The
coordinator socket recorded zero UDP drops. Peak coordinator RSS across
these runs was 18,420 KiB. A fourth run lost its mounted provisioning
binary during a concurrent build and was excluded.

An earlier unpaced control sent all 256 frames without retries and saw
89 and 84 reports in two runs, each matching the ACK count. Preserve
the distinction between transport acceptance and application delivery.
These short bursts cannot establish sustained throughput, durable disk
performance or physical AP capacity.

## Queue diagnosis and retest

With transport batching alone, two runs lost 25 and seven reports despite
all ACKs. A [driver](../../crates/ziggurat-driver/src/zigbee_stack.rs)
warning on each notification eviction showed 11 and one distinct evictions
in two more runs, matching the missing reports in each. The Linux coordinator
now buffers up to 1,024 events, matching the server hub. Two of three
overload runs still missed four and two reports respectively, each without
a transport ACK. The [merged receive queue](../../crates/ziggurat-phy-zloe/src/lib.rs)
now holds 256 frames. Individual AP inboxes remain at 32. Standalone radios
retain the original queue limits.

The rebuilt debug server had SHA-256
`46cadfba8f52c37a3a0780968819262773ef5e423ba56846ba29067a6820be65`.
After `sh tools/build-linux.sh`, both commands above passed, including
SIGKILL, resume and rejection of stale files. Ranges cover per-run p95s.

| Reporting APs | Runs | Reports per run | Busy AP probes ACKed | Adapter p95 ms |
| --- | ---: | ---: | ---: | ---: |
| 16 | 1 | 256/256 | — | 57.56 |
| 15 | 1 | 240/240 | 50/128 | 135.17 |
| 64 | 4 | 256/256 | — | 86.22–91.56 |
| 63 | 4 | 252/252 | 32–44/128 | 119.64–203.19 |

All reporting APs finished within their retry budgets. One 64-AP run
needed 21 retries. The busy AP recovered after each burst. Peak RSS was
19,268 KiB. A separate run during a concurrent build delivered every report
but one ACK exceeded the AP retry budget. This remains a load limit.
Local logs use `build/load-{queue,cap,rx}-*.log` and
`build/reliability-final-*.log`.
