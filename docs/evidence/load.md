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

## Guest resource limits

2026-12-14. Harness based on `ceb3342`, using the pilot's prebuilt
amd64 release coordinator (`0990070`, SHA-256
`ceb27484a7c1af55fdfa7de169110fc882cc70048800578922794ae3bfa31403`).
Docker 29.8.2, OrbStack Linux 7.2.12, amd64 emulation on Apple Silicon,
Node 26.13.0. Use the [guest prerequisites](guest.md) and run from
the repository root in disposable containers with networking disabled.

```sh
sh tools/test-linux.sh --amd64 32 8 4
sh tools/test-linux.sh --amd64 --pressure 1 32 8 4
sh tools/test-linux.sh --amd64 64 4 4
sh tools/test-linux.sh --amd64 --pressure 1 64 4 4
sh tools/test-linux.sh --amd64 --pressure 2 64 4 4
```

Each run requests four rounds on an anonymous volume. The load container
under `--pressure` shares the specified CPU quota and 384 MiB without swap among
the coordinator, simulated APs and clients. During report rounds the
harness repeatedly overwrites a separate 4 KiB page, calls fsync, samples
the UDP receive queue and waits 5 ms. Requires cgroup v2. Latencies
include emulation, scheduling and competing work. The combined test
cannot isolate a single bottleneck.

| APs | CPU quota | Reports seen | Retries | Retry budget exceeded | Per-pass adapter p95 ms | Restart checks ms |
| ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 32 | Control | 2016/2016 | 0 | 0 | 32.70–64.14 | 445 |
| 32 | 1 | 2016/2016 | 719 | 0 | 62.13–113.91 | 444 |
| 64 | Control | 2032/2032 | 348 | 0 | 52.01–71.55 | 596 |
| 64 | 1 | 256/256 | 425 | 100 | 275.62 | — |
| 64 | 1, repeat | 256/256 | 358 | 45 | 208.23 | — |
| 64 | 2 | 2032/2032 | 200 | 0 | 38.44–84.46 | 555 |

Both one-CPU runs at 64 APs **failed on the first pass**. Every report
and ACK eventually arrived, but 100 and 45 reports respectively exhausted
the three-attempt window. No coordinator UDP drops were recorded. At
32 APs on one CPU and 64 APs on two CPUs, all four rounds completed,
including recovery of the overloaded AP (187 and 195 of 512 burst probes
ACKed). Restart timing follows SIGKILL and includes startup, client checks,
a deliberate 200 ms replay check and all AP probes. The disk writer
stopped before restart. Stale PAN and AP checkpoints were rejected.

The extra writer's p95 write-plus-sync took 10.76 ms at 32 APs, 140.45
and 192.13 ms in the two failed runs, and 6.29 ms with two CPUs. The
corresponding sampled peak UDP queues were 48,384, 70,272, 10,368 and
10,368 bytes. These samples exclude application queues and can miss
short peaks. CPU throttling occurred in 32, 13, 13 and 1 quota periods
respectively. All four constrained runs stayed below 185 MiB of cgroup
peak memory through the report phase. Only the two-CPU run at 64 APs
completed under the tested limits. Repeat on native hardware before
sizing a guest or changing retry policy.

Local logs in `build/load-limited-{control,64control,64,repeat,2cpu}.log`
and `build/load-32-pressure.log`. The two-CPU run used copies of the same
binaries in `build/load-pinned-amd64` to isolate a concurrent rebuild.
An earlier uninstrumented 32-AP control also delivered 2016/2016 with
zero retries (`build/load-32-guest-control.log`).

## Standalone coordinator load

**Host simulation, 2026-12-16.** The earlier pressure tests ran the
original server. The [same traffic generator](../../tools/multi-ap.cjs)
now also drives `fabric-coordinator serve` with fresh synthetic state
and fixed loopback ZLS2 peers. It reads only the test PAN it created.
The [Linux runner](../../tools/test-linux.sh) disables external networking.
The coordinator, simulated APs, adapter and competing writer share the
quota. Each run uses its own disposable volume and 384 MiB under pressure.
Four rounds alternate normal traffic and the 128-probe burst above.
Only the other APs send reports in a burst pass. A failed pass ends the run.

**Results on emulated amd64.** An exhausted budget means the AP had no
transport ACK after three 50 ms attempts. The harness also observes late
arrivals for 500 ms and checks payloads at the adapter. Each column lists
results per run. Counts include only passes reached.

| Host | APs × addresses per AP | CPUs | Reports observed / sent | Exhausted budgets | Outcome |
| --- | ---: | ---: | --- | --- | --- |
| Standalone | 2 × 3 | 1 | 36/36 twice | 0, 0 | Both passed |
| Standalone | 2 × 3 | 2 | 36/36 twice | 0, 0 | Both passed |
| Standalone | 8 × 4 | 2 | 240/240 | 0 | Passed with 25 retries |
| Standalone | 16 × 16 | 1, 2 | 752/752 each | 1, 35 | Both stopped on pass 3 |
| Standalone | 32 × 8 | 1, 2 | 213/256, 256/256 | 218, 167 | Both stopped on pass 1 |
| Standalone | 64 × 4 | 1 | 256/256 twice | 126, 149 | 15 and 4 ACKs still missing |
| Standalone | 64 × 4 | 2 | 256/256 three times | 57, 73, 44 | All ACKs eventually arrived |
| Original | 64 × 4 | 1 | 256/256 | 67 | Stopped on pass 1 |
| Original | 64 × 4 | 2 | 2032/2032, 508/508 | 0, 32 | Passed once, repeat stopped on pass 2 |

The four two-AP runs needed no report retries. Per-pass adapter p95
ranged from 14.09 to 38.38 ms. Recovery through the last AP probe
took 9.413–9.445 s, including the nine-second duplicate guard, client
attachment and a 200 ms replay rejection check. The overloaded AP's
burst probes are separate from report delivery. It answered a fresh
probe after each completed burst. No links used physical radios.

**Controls.** The 32-AP one-CPU run recorded 199 UDP drops. Both
64-AP two-CPU and unrestricted volume runs exhausted retries even
with zero observed UDP drops. The unrestricted run had 46 timeouts.
With tmpfs and no pressure, amd64 saw 247/256 then 256/256 with 33 and
12 timeouts. Linux arm64 on the Apple Silicon VM passed one tmpfs
round (508/508, 62 retries), then failed both volume pressure cases
(256/256 each, 57 and 110 timeouts at one and two CPUs).

This comparison cannot identify one bottleneck or size a production
guest. The [receive path](../../crates/ziggurat-phy-zloe/src/lib.rs)
held the shared lock through `Shared::accept` in this baseline. The standalone
[replay check](../../coordinator/src/store/replay.rs) synced the PAN
for each secured arrival. See [grouped writes](#grouped-replay-writes) below.
Measure lock wait, durable write time and ACK scheduling
separately on native amd64 with a separate generator. Preserve durable
replay protection and the existing retry budget.

### Reproduce the standalone comparison

Fabric `2429345` with the changes here, Ziggurat `86662bd`, Darwin
27.3.0 arm64, Rust 1.100.1, cargo-zigbuild 0.24.1, Zig 0.17.1.
Docker 29.8.2, OrbStack Linux 7.2.12, pinned Node 26.13.0 image.
From the root, stage the [client](../../tools/README.md#integration-tests)
with Node 24.13.0, cache both lockfiles and install both musl targets.
With separate Rust sysroots set the corresponding target flags as in
the [Linux rehearsal](lan.md#linux-rehearsal). The first amd64 build
without the sysroot stopped with E0463 before any tests ran.

```sh
sh tools/build-linux.sh --amd64
for target in x86_64-unknown-linux-musl aarch64-unknown-linux-musl; do
  cargo-zigbuild build --offline --locked --release --target "$target" \
    --manifest-path coordinator/Cargo.toml -p fabric-coordinator --features linux-ap
done
# Run each workload separately. Nonzero exit means a failed check.
for cpu in 1 2; do
  sh tools/test-linux.sh --amd64 --pressure "$cpu" 64 4 4
  sh tools/test-linux.sh --standalone --pressure "$cpu" 64 4 4
  sh tools/test-linux.sh --amd64 --standalone --pressure "$cpu" 2 3 4
  sh tools/test-linux.sh --amd64 --standalone --pressure "$cpu" 16 16 4
  sh tools/test-linux.sh --amd64 --standalone --pressure "$cpu" 32 8 4
  sh tools/test-linux.sh --amd64 --standalone --pressure "$cpu" 64 4 4
done
sh tools/test-linux.sh --amd64 --standalone --pressure 2 8 4 4
sh tools/test-linux.sh --amd64 --standalone 64 4 4
sh tools/test-linux.sh --amd64 --standalone 64 4
sh tools/test-linux.sh --standalone 64 4
```

The first runs used an earlier spelling of the amd64 standalone option.
Final repeats used the commands above. All ran sequentially on a shared
development machine. Host scheduling and concurrent work were uncontrolled.

| Release executable | SHA-256 |
| --- | --- |
| amd64 fabric-coordinator | `25c6a47c4dadedff1fdf48d58f18490e777c7844df395b93321307e02a5b1a28` |
| arm64 fabric-coordinator | `b82420208513d514d596eda447bf7bcb237a18396e4618ef3202c1301a2f1720` |
| amd64 ziggurat | `cc2b6a42184e9fe12f1a798ec5e163c5b15069042a6c147fef65591713a34c21` |

Local logs use `build/isolated-*.log`. The original server uses `old-{1,2}`
and `final-old`. The standalone runs use `pilot-{1,2}`, `final-pilot-{1,2}`,
`eight-2`, `new-{16,32}-{1,2}`, `new-{1,2}`, `repeat-{1,2}`, `final-64`,
`new-control`, `tmp`, `repeat-tmp` and `arm-{1,2,tmp}`. See also
[Linux transfer and registry tests](recovery.md#linux-verification-after-the-storage-changes).

## Grouped replay writes

**Host simulation, 2026-12-16.** Same environment, versions, pins and
[build commands](#standalone-coordinator-load) as above, base `2429345`
with the local changes. The [managed transport](../../crates/ziggurat-phy-zloe/src/lib.rs)
limits concurrent receive batches to 12 per socket. A peer keeps its FIFO
and registry binding. After reserving a driver queue slot, the worker
releases the PHY lock while the [standalone store](../../coordinator/src/store/replay.rs)
authenticates frames and updates NWK replay floors. The next writer
drains requests that arrived while the store was busy, without a timer.
A duplicate in the same batch sees the new floor. No positive decision
or observation leaves the batch before the file and directory syncs.
The transport rechecks local identity and the driver queue before
delivery. The ZLS2 session and floor commit protocol is unchanged.

**Release runs.** Run each pressure command from the preceding section
independently. Use `--standalone`, one or two CPUs, 64 × 4 or 2 × 3 and
four rounds. The two-AP runs used amd64. The generator, adapter and
competing writer still share the coordinator's CPU quota. One expired
budget fails a run. The new `acks_over_150_ms` also counts ACKs observed
after 150 ms when a late timer callback did not exhaust the three
50 ms attempts. Missing ACKs are separate. These are end-to-end times
observed by Node, including any stall in its own event loop.

| Platform | APs × addresses | CPUs | Reports seen / sent | Retries | Expired | ACKs over 150 ms | Missing ACKs |
| --- | ---: | ---: | --- | ---: | ---: | ---: | ---: |
| arm64 | 64 × 4 | 2 | 1780/1780, 2032/2032 | 1318, 1779 | 1, 0 | 1, 0 | 0, 0 |
| arm64 | 64 × 4 | 1 | 256/256, 1780/1780 | 274, 1783 | 4, 1 | 47, 31 | 0, 0 |
| emulated amd64 | 64 × 4 | 1 | 256/256 twice | 372, 392 | 92, 90 | 188, 189 | 15, 22 |
| emulated amd64 | 64 × 4 | 2 | 508/508 twice | 149, 204 | 37, 21 | 63, 63 | 0, 0 |
| emulated amd64 | 2 × 3 | 1, 2 | 36/36 each | 0, 0 | 0, 0 | 0, 0 | 0, 0 |

All successful runs passed SIGKILL, replay rejection and all AP probes.
No coordinator UDP drops were recorded in this table. The one successful
64-AP run in this comparison peaked at 149.48 ms for transport ACKs. A repeatable 64-AP
capacity claim would be premature. The two-AP runs reached the last
post-restart probe in 9.400 and 9.406 s including the duplicate guard.

| Standalone binary | SHA-256 |
| --- | --- |
| arm64 | `b14eb7b018522f5715a73bc8052b778e31c2501d38102413c433866de490341d` |
| amd64 | `8dea598cdd7bc360b0a50371d8bdaf21876bb2a6a803e56374989ebdc52223c4` |

Local logs in `build/` use `replay-final{arm,x}-{1,2}.log`,
`isolated-again-{arm,x}{1,2}.log`, `isolated-proof-repeatx2.log` and
`isolated-checked-pilot{1,2}.log`.
The first amd64 two-CPU launch stopped before initialization with
`spawnSync /srv/fabric-coordinator ENOENT`. Only completed passes count.

**Related checks.** With the same offline environment, the rebuilt
original amd64 server (SHA-256
`02c7fdccb11cc37c87eae39a092a0be50b86ee89cc57d9037081fff118a623b2`)
passed `sh tools/test-linux.sh --amd64 --pressure 2 8 4 4`
(240/240, zero retries) and `sh tools/test-transfer.sh`. The latter
verified two authenticated peers and advanced NWK/APS from 65538/65536
to 69634/69632 across SIGKILL. Logs in
`build/recheck-{server,managed,transfer}.log`. See [host regressions](linux-ap.md#measured-return-routes).

**Exploratory runs.** With the same 64 × 4 pressure commands and
grouped replay writes, leaving receive concurrency uncapped still
exhausted 28 and 59 budgets in two emulated two-CPU runs. A cap of 20
exhausted 19, and 12 exhausted 52. Both native workloads completed in
the initial 12-worker trial. At 20, the one-CPU arm64 trial missed 13
budgets. The 12-worker limit bounds simultaneous writes without a
thread per active AP. These samples cannot establish an optimal limit.

Local `build/replay-*.log` prefixes are `v1` and `wide` (unbounded),
`w12`, `w20` and their `arm` variants. An arm64 launch with prefix
`armwide-2` failed before the workload with ENOENT. For controls use
a copy of `tools/test-linux.sh` in `build/` and change only the following
options, keeping the same workload arguments. On emulated amd64,
`node --v8-pool-size=1` passed at two CPUs and failed at one. With
`node --jitless` both failed (prefixes `pool1`, `jitless`, 12 workers).
Using the arm64 Node image with an amd64 host gave mixed results
(`mixedw12`, `mixedwide`, `mixedw20`, replace `platform=linux/amd64`
with `platform=linux/arm64`). Adding `--cpuset-cpus="0-$((cpus-1))"`
at 20 workers failed on both emulated runs and the two-CPU arm64 run
(`pin20`, `armpin20`). These diagnostics vary scheduling or the generator
and do not replace the release runs.

### Separate virtual CPUs

To distinguish shared CPU pressure from coordinator capacity, use the
same release files, volume, memory and test assertions. Give the native
arm64 Node process, including the adapter and competing writer, two
additional vCPUs. Launch the coordinator on a disjoint set of one or
two vCPUs. Verify both process masks via `/proc`. This remains one
OrbStack VM and one filesystem. The amd64 coordinator is still emulated.

| Coordinator | vCPUs | Reports seen / sent | Retries | Expired | ACKs over 150 ms | Worst ACK (ms) |
| --- | ---: | --- | ---: | ---: | ---: | ---: |
| arm64 | 1 | 2032/2032 twice | 1271, 1652 | 0, 14 | 0, 16 | 132.74, 182.30 |
| arm64 | 2 | 2032/2032, 764/764 | 1211, 300 | 0, 1 | 2, 1 | 151.46, 153.27 |
| emulated amd64 | 1 | 2032/2032 twice | 1464, 1518 | 0, 0 | 0, 0 | 138.85, 141.19 |
| emulated amd64 | 2 | 2032/2032 twice | 1643, 1197 | 0, 0 | 0, 0 | 145.47, 149.02 |

Both amd64 pairs completed all four rounds, SIGKILL, replay rejection
and all probes. All 8,128 reports arrived with zero exhausted budgets.
The four runs still required 5,822 retries and the slowest ACK had
less than 1 ms to spare. Both arm64 repeats exhausted retry budgets.
All runs had zero missing ACKs after the observation period and zero
recorded coordinator UDP drops. Moving the generator also changed the
Node architecture for the amd64 comparison. The results cannot isolate
the cost of emulation or predict capacity on a physical amd64 guest.
Local logs use `build/isolated-proof-split-{a,x}{1,2}.log` and a second
pass with suffix `b` before `.log`.

Reproduce on an arm64 Docker host with vCPUs 4–7 available. The pinned
Node image lacks `taskset`. This temporary launcher sets affinity then
replaces itself with the original command, preserving the server PID
for SIGKILL. Run from the repository root on macOS after the release
builds. The two `sed` edits to the generator select the launcher and
print CPU masks.

```sh
cat >build/affinity.c <<'EOF'
#define _GNU_SOURCE
#include <sched.h>
#include <unistd.h>
#include <stdlib.h>
#include <stdio.h>
int main(int argc, char **argv) {
    if (argc < 2 || !getenv("HOST_CPUS")) return 2;
    cpu_set_t set;
    CPU_ZERO(&set);
    if (argv[1][0] == '/') {
        CPU_SET(4, &set);
        if (atoi(getenv("HOST_CPUS")) == 2) CPU_SET(5, &set);
    } else {
        CPU_SET(6, &set);
        CPU_SET(7, &set);
    }
    if (sched_setaffinity(0, sizeof(set), &set)) {
        perror("affinity");
        return 1;
    }
    execvp(argv[1], argv + 1);
    perror("exec");
    return 1;
}
EOF
zig cc -target aarch64-linux-musl -O2 -static -o build/affinity build/affinity.c
sed 's/server = spawn(bin,args);/server = spawn("\/srv\/affinity",[bin,...args]);/' tools/multi-ap.cjs >build/split.cjs
sed -e 's|platform=linux/amd64|platform=linux/arm64|' \
    -e 's|--cpus="$cpus"|--cpus="$((cpus+2))" -e HOST_CPUS="$cpus" -v "$PWD/build/affinity:/srv/affinity:ro"|' \
    -e 's|tools/multi-ap.cjs|build/split.cjs|' -e 's|node multi-ap.cjs|/srv/affinity node multi-ap.cjs|' tools/test-linux.sh >build/test-split.sh
file build/affinity
sed -i '' '/    client = new Adapter(network/i\
    for (const pid of [process.pid,server.pid]) console.log("affinity",pid,fs.readFileSync("/proc/"+pid+"/status","utf8").match(/^Cpus_allowed_list:.*$/m)[0]);
' build/split.cjs
node --check build/split.cjs
for cpu in 2 1; do
  sh build/test-split.sh --standalone --pressure "$cpu" 64 4 4
  sh build/test-split.sh --amd64 --standalone --pressure "$cpu" 64 4 4
done
```

## Overlapping storage activity

2026-12-16, Darwin 27.3.0 arm64, Docker 29.8.2, emulated Linux amd64,
Node 24.24.0, two CPUs, 384 MiB, isolated networking. Working tree on
`2429345`, Rust 1.100.1. Coordinator release SHA-256
`2cb02d3582ebe6570018aa8f0c6086ae3895a0ac5b1c8c024897f91d9c8cf0ca`.
Use the [Node 24 wrapper and amd64 build](clients.md#reproduce-the-client-recovery-trials)
from the root. The pressure harness measures the competing writer's
elapsed wait for `file.sync()` separately from the write and monitors
Node event loop delay at 5 ms resolution. These include scheduling.
Neither measures the coordinator's own fsync duration.

Run the volume case alone, then repeat during the host's
[parallel store tests](recovery.md#directory-lock-lifetime). For a
diagnostic control remove only the anonymous volume override. This
leaves the script's disposable tmpfs selected. Preserve failed runs.

```sh
sed '/then storage=--volume=/d' build/test-resume-node24.sh >build/reliability-dec16-tmpfs.sh
sh build/test-resume-node24.sh --amd64 --standalone --pressure 2 2 3 4
# During 20 consecutive runs of "$binary" store::tests --test-threads=10
sh build/test-resume-node24.sh --amd64 --standalone --pressure 2 2 3 4
sh build/reliability-dec16-tmpfs.sh --amd64 --standalone --pressure 2 2 3 4
sh build/test-resume-node24.sh --amd64 --standalone --pressure 2 2 3 4
```

| Run | Reports received / attempted | Retries | Expired | Worst ACK ms | Writer sync p95 ms | Loop max ms |
| --- | --- | --- | --- | --- | --- | --- |
| Volume alone | 36/36 | 0 | 0 | 38.97 | 4.62 | 37.03 |
| Volume during store tests | 9/9 | 3 | 1 | 493.77 | 36.42 | 42.89 |
| tmpfs during store tests | 36/36 | 0 | 0 | 11.95 | 0.82 | 50.95 |
| Volume during store tests again | 6/6 | 7 | 2 | 248.62 | 35.49 | 16.74 |

Both overlapping volume runs failed before Zigbee2MQTT started. They
stopped at the first failing batch. All attempted reports and ACKs
arrived within the observation window. There were no measured UDP
drops or throttled periods. Slower storage under contention is a
plausible contributor. The [earlier missing report](clients.md#reproduce-the-client-recovery-trials)
did not recur. No conclusion about permanent loss or a Node version
effect follows. Keep durable writes and the three 50 ms attempts.
Measure coordinator lock and sync durations on native hardware.
Local logs in `build/reliability-dec16/` are `cross.log`, `separate.log`
and `overlap-{volume,tmpfs,repeat}.log`. An earlier isolated baseline
(`solo.log`) passed 36/36 before the separate sync timer was added.

### Late arrivals

After a missing report or ACK at the normal cutoff, the harness now
counts arrivals for two more seconds without changing the failed
result. To check this branch, a disposable copy of `tools/multi-ap.cjs`
inserted the following line immediately before `await exerciseLoad(key)`
inside `standaloneLoad`. Only the synthetic child in the isolated
Docker container was paused.

```js
server.kill("SIGSTOP"); setTimeout(()=>server.kill("SIGCONT"),1200);
```

Mount the copy as `/app/multi-ap.cjs:ro` in the Node 24 wrapper and
run the same volume command. The test correctly failed 0/6. All six
reports and six ACKs were counted separately as late (`paused.log`).
This injected delay is a diagnostic check. It cannot identify what
happened to the earlier unobserved packet. A normal run overlapping
`test-compat.sh` exhausted four retry budgets with all six reports
received and a worst ACK of 445.58 ms (`final-volume.log`).
Once the other checks finished, the same command passed 36/36 with
zero retries, a worst ACK of 41.25 ms, and successful host and bridge
recovery (`final-alone.log`).
