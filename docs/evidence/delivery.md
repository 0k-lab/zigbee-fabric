# Delivery during load and restart

2026-12-14. Host simulation on Darwin 27.2 arm64, Rust 1.100.1, locked
dependencies, real loopback UDP and synced files on local storage.
Starting revision `37cdd53`. No hardware or pilot state participated.

## Findings

- In one stressed two-zone run 133 complete timings of
  [Session::commit](../../crates/ziggurat-phy-zloe/src/psk.rs) had a
  46 ms median and 73 ms p95. Up to 24 datagrams waited behind the one
  being processed. Three 50 ms ACK waits could expire before a reply.
  [The managed reader](../../crates/ziggurat-phy-zloe/src/lib.rs) drains
  available frames per AP without waiting to fill the queue. It authenticates
  in order and commits the highest accepted counter before any delivery.
  ZLS2 retries now share one waiter with 50, 100 and 200 ms waits.
- A new router joined at 12:57:42.606 UTC. The Trust Center saw the update
  121 ms later. At +300 ms the parent rejected the key tunnel as too late.
  The [fixture](../../crates/ziggurat-sim/tests/distributed.rs) had reduced
  the two-period child window to 200 ms. A 400 ms link-status period gives
  both flights 800 ms. Production uses 15 s per period. The fixture also
  polls again when older indirect traffic precedes the expected payload.
- Two restart misses followed successful polls. The receiver logged
  `Dropping duplicate APS frame` from the coordinator with sequences 132
  and 225. Its nine-second duplicate cache outlived the random sender seed.
  Live coordinator [checkpoints](../../crates/ziggurat-protocol/src/bridge.rs)
  now store an 8-bit sequence with a 32-value margin. Security counters
  retain their independent 32-bit reservations.

Version 1 router and initial coordinator snapshots remain readable. Older
binaries reject live version 2 checkpoints. Never restore old files to
downgrade. More than 32 allocations after a checkpoint, rapid reboot loops
or 8-bit wrap inside a receiver's duplicate window can still cause drops.
This margin does not guarantee exactly-once delivery or prevent rollback.

## Reproduction

Run in the repository root with the [host prerequisites](../../tools/README.md).
Use separate processes to run the two independent PANs concurrently.

```sh
cargo test --offline --locked -p ziggurat-sim --test distributed -- --test-threads=1
cargo test --offline --locked -p ziggurat-server -p ziggurat-protocol --all-targets -- --test-threads=1
```

For stress runs, use the executable path printed by the first command.
Set `bin` to that path and choose the number of repetitions with `n`.

```sh
export TMPDIR="$(mktemp -d)"
for test in managed_two_zones_join_and_exchange mixed_psk_isolated_child_join_partition_and_recovery
do
  (for i in $(seq 1 "$n")
   do "$bin" "$test" --exact --nocapture >"$TMPDIR/$test.$i.log" 2>&1 || echo "$test $i failed"
   done) &
done
wait
```

| Paired workload | Two zones | Partition and restart |
| --- | ---: | ---: |
| Original with debug tracing | 0/12 | 10/12 |
| Batched managed writes and crash-safe state, original ACK timing | 2/3 | 2/3 |
| Plus retry and sequence changes, 100 ms link status | 4/6 | 6/6 |
| 400 ms link status | 8/8 | 8/8 |
| Including repeated child polls | 4/4 | 4/4 |

The original two-zone runs saw five ACK errors, five key timeouts and two
sleepy payload misses. Both failures at 4/6 were key timeouts. Early runs
used an isolated export with `tracing-subscriber` 0.3.23 at `RUST_LOG=debug`.
A separate instrumented run timed commits with `Instant` and sampled
`rx.len()` after each dequeue. Tracing, overlapping processes and host load
vary across runs. Counts describe observed outcomes, not a failure rate.
The six distributed tests passed including queue draining and forced
sequence wrap. Server and protocol tests passed 15 cases, with the Node
fixture excluded from this standalone run.

## Firmware compatibility

Built the [U profile](../../firmware/esp32-slzb/README.md) in a clean
export of tracked working files using ESP-IDF 5.5.6, Python 3.9.6,
Xtensa Rust 1.100.0-nightly `860c29730` and the offline cache.

```sh
IDF_COMPONENT_MANAGER=0 CARGO_NET_OFFLINE=true sh firmware/esp32-slzb/build.sh u
```

The generated C header matched the tracked file. The application linked
at 1,184,736 bytes, SHA-256
`fc4f2f7344a7625aeae7aea5a509f02f27dc78b1f5fc185b86d29c5a892884eb`.
No board was flashed. Raw trial logs are local under `build/delivery.*/`.

## Ethernet fault injection

With the same host prerequisites, run from the repository root.

```sh
cargo test --locked -p ziggurat-phy-zloe --test loopback managed_zls2_ethernet_faults_and_recovery -- --exact
```

The [UDP relay](../../crates/ziggurat-phy-zloe/tests/loopback.rs) drops
the first data frame or ACK, delays a reply 65 ms, reorders a retry,
cuts both directions or blocks replies only. Before backoff, a cold
delayed ACK arrived too late for the 150 ms budget. All six cases passed
five consecutive reruns. The healthy AP delivered throughout. The affected
AP recovered bidirectionally without re-enrollment or duplicate delivery.
When replies alone were blocked, the AP received the command and the
sender reported `NoAck`. Blindly retrying a toggle is unsafe.

The two-zone test also queued ZCL On and Off together and verified both
payloads at the simulated children on Darwin and Linux. No physical relay
was operated. See `build/ethernet-{probe,backoff,repeat-*}.log`,
`build/concurrent-onoff.log` and `build/reliability-final-64-4-d.log`.

The final `sh tools/test-host.sh` run passed 364 Rust tests including
the C and Node peers. LAN discovery was excluded. The local log is
`build/reliability-host.log`.

## Mixed hardware update

On 2026-12-14 the SMHUB Slot 2 pilot resumed on `1a2a4c5` with the
same PAN and a v2 checkpoint. The coordinator ran on Linux 6.18.17
riscv64 with the MG21 in diagnostics mode. Zigbee2MQTT 2.14.3 and
zigbee-herdsman 11.2.0 ran on Linux x86_64 with the updated adapter.
The adapter identified one authenticated SLZB. No firmware changed.

The first post-update heartbeat was at 13:23:09 UTC. Five MQTT reads
produced fresh events in 98–728 ms across the plug, two switch channels,
single rocker and LED controller. The passive sensor reported at 13:26:32.
These times measure MQTT visibility. No relay timing was measured.
The preceding 15 h 13 min and the new observation are separate intervals.

The physical ZB-DL01 had an OnOff binding but all three
`genOnOff.configReport` attempts ended in `Ziggurat reply timeout`.
The simulated fixture passes this step. The physical journal lacks ZCL
response headers, so the cause and reporting state remain unknown.
The SLZB transmit drop counter stayed at four over two checks, with no
authentication, replay or malformed packet errors.

Build from the repository root on Darwin arm64 with Rust 1.100.1 and
the RISC-V target installed. The hardware run required the existing
sealed pilot state. Never clone it to reproduce this check.

```sh
sh tools/test-host.sh
export ZIGGURAT_GIT_VERSION="$(git rev-parse --short HEAD)" SOURCE_DATE_EPOCH="$(git show -s --format=%ct HEAD)"
cargo-zigbuild build --offline --locked --release --target riscv64gc-unknown-linux-musl -p ziggurat-server --bin ziggurat
```

All 364 host tests passed (`build/rolling-host.log`). The deployed binary
SHA-256 was `b81165a96c926740d517303fd38c1e88993c8563bf09ef04ae11734b829c4925`.
The observer journal and deployment logs remain private.
