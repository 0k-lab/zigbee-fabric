# Linux AP on public Ziggurat

**Simulated runtime behavior and target build, 2026-12-15.** Base
`9db058b` plus this change. The optional [AP role](../../coordinator/src/ap.rs)
runs the same unmodified [driver and Zigbee stack](https://github.com/zigpy/ziggurat/tree/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates)
as the standalone coordinator, in a separate process. Fabric retains its
[Spinel checks](hub-source-match.md), Ethernet transport and durable state.
The [physical transfer](#physical-transfer) followed the simulation.

## What passed

The [restart test](../../coordinator/src/tests/router.rs) uses a radio-free
Trust Center, authenticated UDP on loopback and a simulated radio link
from one AP to a joining router. The router obtained a unique link key.
All eight payloads (80–87) arrived with APS acknowledgements in both
directions across a planned AP restart. One run advanced the AP's NWK/APS
counters from (2, 0) to (4098, 4096). A separate sleepy child remained
in the AP table. Three further runs repeated all eight deliveries
(`build/ap-restart-{1,2,3}.log`). Only the full-function router exchanged application data.

Initially the first device message after restart (85) hit
`ApsAckTimeout` even though AP traffic succeeded. On clean shutdown
Fabric initially saved direct routes to routers and the coordinator with a
measured outgoing cost of 1–7. The next load consumes the hints once.
The [current checkpoint](#measured-return-routes) also runs during service.
Sleepy children still use the indirect queue. See upstream
[neighbor selection](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-zigbee/src/nwk/neighbors.rs#L139)
and [child persistence](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-driver/src/zigbee_stack/nvram.rs#L293).

**Source review, 2026-12-15.** The [Spinel decoder](../../crates/ziggurat-spinel/src/client.rs)
now parses the separate PSDU, PHY and vendor lengths from
[PackRadioFrame](https://github.com/SiliconLabs/simplicity_sdk/blob/842ee761bef215971efedffca91a029e6fd164e6/util/third_party/openthread/src/ncp/ncp_base_radio.cpp#L69-L126).
It discards reception errors at the PHY and forwards
[ACK frame pending](https://github.com/SiliconLabs/simplicity_sdk/blob/842ee761bef215971efedffca91a029e6fd164e6/util/third_party/openthread/src/lib/spinel/spinel.h#L894)
to the public driver. Mock tests cover reset, separate factory and AP
identities and power verification before receive. The SMHUB pilot
retained its radio's factory identity for the remote coordinator.

## Missing coordinator route

**Host simulation, 2026-12-16.** Darwin 27.3.0 arm64, Rust 1.100.1,
Fabric `2429345` and the changes here, same pinned upstream and offline
caches as [below](#reproduce). The unmodified restart test passed once
and in 30 repetitions, five at a time. The cause of the
[intermittent timeout](monorepo.md#repository-cleanup) remains unknown.

In a separate copy of the base, removing only the saved route via
address zero before AP restart reproduced the symptom. The child route
was still present. Debug logs showed `Not relaying frame to Nwk(0x0000),
no route` twice, then `tag 85 Nwk(0xddbb) -> Nwk(0x0000) ApsAckTimeout`.
The [upstream relay](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-zigbee/src/nwk/next_hop.rs#L209-L237)
does not discover a route for a forwarding router (checked 2026-12-16).
The control had both hints and delivered tag 85.

The [Linux AP](../../coordinator/src/store/router.rs) now seeds a
missing route to its pinned Ethernet coordinator in memory at load.
An existing path takes precedence. The [test](../../coordinator/src/tests/router.rs)
starts without a coordinator hint and checks the next hop immediately on both
boots. This assertion failed on the base with `None`. All eight ACKs and
payloads passed with the fix, including six further runs in batches of
three. All 18 storage tests passed. The return path still depends on a
valid RF route. See the [cold test](#cold-ap-restart) for loss of both hints.

From the repository root run

```sh
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --features linux-ap --bin fabric-coordinator store::
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --features linux-ap --bin fabric-coordinator tests::router::durable_ap_restart -- --exact --nocapture
```

For repetitions, copy the test binary printed by Cargo to
`build/restart-green-bin` and run
`seq 1 6 | xargs -P 3 -n 1 sh -c 'build/restart-green-bin tests::router::durable_ap_restart --exact --nocapture >build/restart-green-$1.log 2>&1'`.
For the baseline use 30, 5 and `baseline` in place of 6, 3 and `green`.
To trace the fault on `2429345`, add only the test's `mut db` and
`filter_routes` edits, enable the locked `tracing-subscriber` 0.3.23
dev dependency with `env-filter` in the test copy (also list
`"tracing-subscriber"` under `fabric-coordinator` in its lockfile), call
`tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_ansi(false).init()`
in the AP subprocess and run the same test with `RUST_LOG=debug`.
Keep synthetic traces private. Local logs in `build/` are
`restart-{baseline,trace,no-tc,red,green,store}.log` and the numbered repeats.
The diagnostic edit is in `build/restart-trace.diff`.

## Cold AP restart

**Host simulation, 2026-12-16.** Same host, base, upstream and prerequisites
as [above](#missing-coordinator-route). After tag 86 the
[cold test](../../coordinator/src/tests/router.rs) drops the AP's dedicated
Tokio runtime without calling shutdown. The simulated joining router and
the TC stay up. After the normal nine-second duplicate window, the test
reopens the same AP storage and authenticated loopback session. It checks
that no saved route remains, replay entries and the sleepy child survive,
and both transmit counters advance. Only the pinned coordinator route is
seeded in memory.

Across seven runs, elapsed times start at the first post-boot send and
exclude downtime. The test polls the upstream
[direct-neighbor check](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-zigbee/src/nwk/next_hop.rs#L103-L112)
every 25 ms after receipt at the TC. It sends a distinct message when the
link qualifies. Both sends use ordinary stack routing and request APS ACKs.

| Observation | Runs | Elapsed |
| --- | ---: | ---: |
| TC received tag 85 | 7/7 | 40–159 ms |
| AP qualified the direct radio link | 7/7 | 558–977 ms |
| Tag 88 delivered and acknowledged | 7/7 | 1.218–1.891 s |
| Sender received an ACK for tag 85 | 0/7 | Timeout at 5.001–5.003 s |

The cold regression requires the first payload and subsequent recovery.
It allows `ApsAckTimeout` only for that first send if the direct link was
unavailable at submission. All later exchanges require delivery and ACK.
The planned-restart control passed all eight, including the first ACK.

A separate debug run showed `Sending back an APS ACK` followed by
`Not relaying frame to Nwk(0x0f9f), no route` and later
`Relaying frame to Nwk(0x0f9f) via Nwk(0x0f9f)`. See the
[relay decision](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-driver/src/zigbee_stack/nwk.rs#L1075-L1106)
(both upstream links checked 2026-12-16). A timeout can follow successful
delivery. Blindly repeating an action risks executing it twice. The AP
still waits for measured link costs. This test covers cancellation after
traffic, with blocking writes allowed to finish. Physical power loss,
asymmetric RF and Ethernet outages remain open.

From the repository root run the planned test above and

```sh
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --features linux-ap --bin fabric-coordinator tests::router::unmeasured_ap_restart -- --exact --nocapture
```

Repeat as above with `cold` replacing `green` and `unmeasured_ap_restart`
replacing `durable_ap_restart`. For the debug trace use just the
logging edits above on the candidate. Local logs in `build/` are
`restart-cold.log`, `restart-cold-{1,2,3,4,5,6,control,trace}.log`.
The initial strict ACK check failed (`restart-cold-raw.log`). An
intermediate probe waited for the timeout before testing tag 88
(`restart-cold-observe.log`).

## Measured return routes

**Host simulation, 2026-12-16.** Same base, host and offline caches as
[above](#missing-coordinator-route). The [Linux AP](../../coordinator/src/ap.rs)
checkpoints direct RF routes on its existing one-second health tick and
on clean shutdown. The [checkpoint](../../coordinator/src/store/router.rs)
uses the stack's current neighbor and address tables. It requires an awake
router, matching short and IEEE addresses, a nonzero reported cost and
replay evidence for that IEEE address under the current key. A
[symmetric estimate at attachment](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-zigbee/src/nwk/neighbors.rs#L150-L162)
is insufficient. See [link status updates](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-zigbee/src/nwk/neighbors.rs#L1021-L1048)
and [aging](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-driver/src/zigbee_stack/neighbor.rs#L135-L146)
at the pinned revision, checked 2026-12-16.

Only changes replace the file. A disappearing link removes the hint.
Tests cover unchanged file identity, conflicting addresses, sleepy
children, absent replay evidence, preserving indirect paths and a failed
write. The driver consumes hints on startup. Each is a short-address route,
so a move or address reuse during downtime can still invalidate it.

From the repository root run

```sh
cargo test --locked --offline --manifest-path coordinator/Cargo.toml --features linux-ap --bin fabric-coordinator router:: -- --nocapture
```

Seven passed in `build/restart-rf.log`. The planned and measured cold
tests both require delivery and an ACK for tag 85 immediately after
restart. The cold case waits for a checkpoint **before** cutting the
AP runtime. No shutdown, resend or post-boot warmup occurs beyond the
existing nine-second duplicate guard. Cutting before any checkpoint
still reproduced the [missing ACK](#cold-ap-restart). One earlier
two-worker control stopped at the CCM guard during cancellation
(`build/restart-measured-final.log`). The disposable AP runtime now has
one worker so cancellation cannot drop the storage owner concurrently
with a transmit. The guard is unchanged. These checks establish no
physical power-loss result.

Three more cold runs in parallel confirmed the first payload and ACK
in 92, 275 and 531 ms (`build/restart-rf-{1,2,3}.log`). Three controls
without a checkpoint delivered all three payloads but only two first
ACKs (`build/restart-negative-{1,2,3}.log`). Scheduling and link status
can allow recovery even without the hint. To repeat, copy the binary
printed by Cargo to `build/restart-rf-bin` and run

```sh
seq 1 3 | xargs -P 3 -n 1 sh -c 'build/restart-rf-bin tests::router::cold_ap_restart --exact --nocapture >build/restart-rf-$1.log 2>&1'
seq 1 3 | xargs -P 3 -n 1 sh -c 'build/restart-rf-bin tests::router::unmeasured_ap_restart --exact --nocapture >build/restart-negative-$1.log 2>&1'
```

**Final regression, 2026-12-16.** After [grouping NWK replay writes](load.md#grouped-replay-writes),
the commands in [Reproduce](#reproduce) on Darwin 27.3.0 arm64 passed
80 standalone workspace tests, 380 root tests (mDNS discovery excluded)
and the separate two-stack compatibility test. The measured cold and
planned tests again confirmed the first payload and ACK. The control
delivered tag 85 but its ACK timed out after 5.002 s. A fresh tag 88
was confirmed in 1.788 s. The SLZB codec verified 122 and 115 packets
and rejected bad tags. The offline RISC-V release built with SHA-256
`cc7c6df516feb564f9f33109ce5ce1b112a031dbb93c7caa60cdf90953afd6b9`.
No installation or physical trial. Logs in `build/recheck-{standalone,host,compat,riscv}.log`.

## Ownership

The [offline tests](../../coordinator/src/ap/tests.rs) use synthetic
stopped kits. `ap --check` locks and validates files without writing,
opening a socket or accessing a UART. `ap --adopt` is **one-way**.
After a verified clean stop with automatic restarts disabled, it creates
`router.upstream/pan.state` and retires `router.snapshot` as
`router.retired`. It retains the seal, peer session and replay floors.
An interrupted or ambiguous transfer blocks startup. Leave all records
in place for review. Never recreate the old snapshot. Rolling back an
entire directory still needs independent detection.

The new process requires the supervised Slot 2 UART and an explicit
private IPv4 address.

## Physical transfer

**Observed on SMHUB Essential, 2026-12-15 UTC.** Built Fabric
`0fbf263` with the RISC-V command below. SHA-256
`37a9945df7b2299ade434a8dfce93d1adcbbdffa70dc154e4a4786d5a7965b4a`.
On Linux 6.18.17 riscv64, two offline rehearsals in tmpfs passed
`ap --check`, `ap --adopt` and a second check. Neither started a router.

OpenRC confirmed a clean stop at 19:54:03. The migration checked the
stop ticket, retained the original snapshot bytes, seal and transport
files, and included the new database in the next startup check. The
supervised process reported `AP_STARTED` and `AP_HEALTH` by 19:56:25.
The authenticated receive high-water mark rose from 32100 to 32133.
The guest read the AP neighbor table in 234 ms at 19:57:23 while the
[SLZB](esp-port.md) still ran its earlier firmware. This establishes a
round trip to the AP. RF isolation, sleepy polling, a subsequent clean
restart and abrupt power loss need separate tests.

## Reproduce

Darwin 27.2 arm64, Rust 1.100.1, Node 24.13.0, cargo-zigbuild 0.24.1,
Zig 0.17.1 and the RISC-V musl target. Use the [host prerequisites](../../tools/README.md#integration-tests)
and populate the offline caches for both workspaces. From the root run

```sh
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --workspace --all-targets --features linux-ap
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --features linux-ap --bin fabric-coordinator tests::router::durable_ap_restart -- --exact --nocapture
cargo-zigbuild build --offline --locked --release --target riscv64gc-unknown-linux-musl --manifest-path coordinator/Cargo.toml -p fabric-coordinator --features linux-ap
sh tools/test-host.sh
sh tools/test-compat.sh
```

72 standalone and 373 pilot host tests passed, excluding mDNS.
The separate compatibility run used the existing APs in simulation
on fresh and migrated PANs. The SLZB codec verified 116 and 115 packets
and rejected bad tags. Logs under `build/` include `ap-suite.log`,
`ap-pilot.log`, `ap-compat.log` and `ap-riscv.log`. RISC-V
`fabric-coordinator` SHA-256
`4640df8956cc147531c4c7388195286d3fc6f3e369c5ed134de2981391d0fca2`.
