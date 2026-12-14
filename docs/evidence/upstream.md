# Fabric on public Ziggurat

**Simulated runtime behavior, 2026-12-14.** One software coordinator
ran two isolated zones using the public [zigpy/ziggurat driver at
86662bd](https://github.com/zigpy/ziggurat/tree/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates).
The [standalone coordinator](../../coordinator/) takes all eight Ziggurat
packages, including test dependencies, from that Git revision. Cargo
compiles Fabric's transport and test medium against the public PHY.
There is no patch step. The root workspace still builds the pilot.

## Source history

The shipped tree descends from [t3hk0d3's ZLOE branch at e961a37](https://github.com/t3hk0d3/ziggurat/tree/e961a37f30ef062154e1f77a2ac66375c1542887).
Its common ancestor with the public driver tested here is `7dbd47e`.
The old [rotation experiment](monorepo.md#external-rotation-experiment)
used local `c1cb525`, ten Fabric commits after `e961a37`. They already
included the snapshot codec, router commissioning and ESP work.
Rotation against public Ziggurat remains unverified.

Comparing paths and Git blob IDs from `git ls-tree -r REV crates` for
`*.rs` including tests, Fabric `a895bf7` has 65 identical, 33 changed,
23 added and zero deleted files relative to `e961a37`. The public driver
has since separated joining, the Trust Center, storage and simulation.
ZLOE remains a dependency to supply on the Fabric side.

## What ran

One PAN, one Trust Center, two pre-provisioned APs, one freshly joining
router per AP. Each router could hear only its own AP. The coordinator
uses a [virtual PHY](../../coordinator/src/radio.rs) that rejects RF transmission.
The real ZLS2 code used independent synthetic keys, temporary replay
state and UDP loopback. APs used single-peer mode. Linux AP pinning,
ESP firmware, real Ethernet, sleepy children and clients were outside
this trial.

- The Trust Center reported the expected parent for each join. Each
  joiner negotiated a unique Trust Center link key.
- The trial checks both APS acknowledgement and actual payload receipt.
  Tags 10–41 cover bidirectional AP and child traffic with the coordinator.
  Tags 48 and 49 cross zones. Removing AP 2 from the registry left AP 3
  delivering. Re-enrolling AP 2 restored traffic through it (50 and 51).
- A planned restart dropped the host, reopened its UDP socket and ZLS2
  sessions, and reloaded the PAN and both link keys from disk. Both
  zones exchanged messages again (60–71). The [test](../../coordinator/src/tests.rs)
  verified 16 payloads in total. Simulated APs and routers stayed alive.
- In a separate [process test](../../coordinator/tests/restart.rs) the
  parent killed a ready coordinator with no APs and started another
  on the same directory. PAN ID and channel matched. NWK and APS counters
  advanced from (1, 0) to (4097, 4096). Crash recovery during traffic
  and loss of power remain unverified.

The [store](../../coordinator/src/store.rs) encodes 23 kinds of public
`Persisted` rows. It locks the directory, syncs a new file, renames it and
syncs the directory. Failed writes terminate the process. Keys are
cleartext in a private directory. SHA-256 detects accidental damage.
An attacker could still replace or roll back the file. There is no
import path for pilot snapshots.

## Failures and limits

1. The default no-op reset timed out after five attempts. The test backend
   emits the event required by `ZigbeeStack::reset_radio`. A host without
   hardware needs a virtual reset source. The managed coordinator also
   delivered frames to a second listener while the driver ran. Simulated
   APs still use a single receiver.
2. With no local application endpoint, key exchange failed with
   `NoNodeDescriptor`. Registering an endpoint lets Ziggurat serve ZDP
   without an attached client.
3. In the earlier in-memory probe (Fabric `9402428`), after rapid restart, an APS acknowledgement waited for a missing
   route and route discovery hit duplicate requests. Waiting for both
   AP links alone also failed. The public driver accepts `Persisted::Route`
   but `zigbee_stack/nvram.rs::row_value` excludes routes from automatic
   storage. Saving active routes in Fabric and restoring them before
   start passed four of five immediate restarts. One timed out before
   receipt of tag 71. The cause remains open. The planned test waits
   the upstream nine-second APS duplicate interval while stopped. All five
   planned runs passed, including a fresh GitHub fetch. The disk trial
   keeps that delay and consumes route hints once, filtering by registered
   next hop. Peer address reuse and stale source routes remain open.
4. A joining router issued a 180-second permit broadcast. In
   `zigbee_stack/zdp.rs::handle_mgmt_permit_joining_req` non-TC routers
   can reopen local association. Verify that Fabric can restrict these
   windows and that a closed Trust Center rejects new admissions.

## Security before migration

**Source-level verified capability.** At the public pin, `Ziggurat::new`
accepts a storage factory. NWK allocation waits for a committed block.
The APS allocator in `ziggurat-zigbee/src/aps/security.rs` calls
`take_unreserved` on exhaustion. Upstream's own
`test_exhausted_reservation_is_overrun` exercises this path.
A stalled writer followed by a crash could therefore invalidate the
[existing counter guarantee](recovery.md#bounded-coordinator-restarts).
Fabric now checks this boundary before encryption.

`NwkSecurity::note_inbound_frame_counter` can record a sender, but the
incoming table is private and has no iterator or corresponding
`Persisted` row. Fabric keeps a separate replay table. The eight-bit
APS duplicate sequence still starts randomly.

### Local counter guards

**Simulated runtime behavior, 2026-12-15.** The [transmit guard](../../coordinator/src/guard.rs)
uses the pinned [CryptoBackend](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-zigbee/src/crypto.rs)
and delegates to `SoftwareBackend`. One coordinator owns the process.
It verifies backend installation and checks the local sender, header and
nonce against separate NWK and APS windows. The upper limit changes only
after durable storage. This relies on this revision's outbound APS
link-key classes and NWK network-key frames. Recheck on driver updates.

The [ingress guard](../../coordinator/src/store/replay.rs) verifies secured
NWK frames after ZLS2 authentication and queue reservation, before driver
delivery, observer delivery or transport acknowledgement. A global
decrypt hook would also see APS and other simulated nodes. Each sender's
highest counter is stored under the network key fingerprint in the same
snapshot as the PAN. The key sequence alone can wrap. Pre-guard test
snapshots lack this evidence and are refused without modification.

[Fault tests](../../coordinator/src/store/tests.rs) used synthetic keys and
isolated child processes.

- With the next reservation held back, APS 4095 encrypted and 4096
  stopped the process before CCM (exit 78). The same 4096 succeeded
  with a committed extension. A fresh process resumed at 4097.
- NWK 17 was rejected after restart and 18 passed. Eight concurrent
  copies yielded one acceptance. Invalid authentication, PAN or key
  sequence left state unchanged. An injected write failure exited
  before delivery. Switching test key material isolated histories even
  when sequences matched. Reusing a key retained its earlier history.
- An initial immediate restart hit a busy PAN directory during a pending
  write. Shutdown now drains the authenticated receive workers. Both
  AP senders were present on disk in the two-zone test.

**Limits.** CCM encryption cannot return an error, so exhaustion causes
downtime. Each accepted secured NWK frame requires an extra authentication
and a synchronous snapshot write under the shared transport lock. Measure
latency and contention before deployment. A crash after persistence but
before delivery can lose that frame. Disk rollback, power loss, crashes
during live multi-AP traffic, live key rotation and real APs remain open.

## Native Linux guest

**Simulated radios, native x86-64 host, 2026-12-15.** Fabric `9bd8920`
ran on Debian 13.8 in a Proxmox LXC (Linux 7.0.14-25-pve, systemd 257).
The unprivileged transient service had only loopback, private temporary
storage and a 128 MiB memory limit. The pilot state was inaccessible.
The four pilot services retained their PIDs and start times.

All 14 host tests passed in 13.02 s. The two-zone trial confirmed 16
payloads and 16 acknowledgements, including four after the planned
restart. NWK/APS advanced from (57, 10) to (4097, 4096). Separately, the
release binary restarted an empty channel-20 PAN after SIGKILL with
the same PAN ID and counters advancing from (1, 0) to (4097, 4096).
SIGTERM exited cleanly. No physical AP or Zigbee2MQTT client participated.

Cross-build from the repository root on the Mac described below with
cargo-zigbuild 0.24.1, Zig 0.17.1 and the matching Rust target installed.

```sh
set -- --offline --locked --manifest-path coordinator/Cargo.toml --release --target x86_64-unknown-linux-musl
cargo-zigbuild build "$@"
cargo-zigbuild test --no-run "$@" --bin fabric-coordinator --message-format=json
```

On a disposable amd64 guest, run the test executable listed in the JSON
with `--test-threads=1 --nocapture`. For the separate CLI check use
[the empty PAN procedure](../../coordinator/README.md) with the release
binary and signal only the child started for the test. Local logs are
`build/guard-ct-verified.log` and `build/guard-linux-record.md`.

## Pilot AP compatibility

**Simulated runtime behavior, 2026-12-15.** From the Fabric root on
Darwin 27.2 arm64, Rust 1.100.1, Apple Clang 21 and mbedTLS 3.6.7,
run `sh tools/test-compat.sh` with [both dependency caches and the
C library](../../tools/README.md#integration-tests). The [coordinator](../../coordinator/src/tests/compat.rs)
uses the unmodified public pin above. A [separate process](../../crates/ziggurat-sim/tests/distributed.rs)
runs the pilot driver from Fabric `c3be4fb` with simulated radios. All
addresses, keys and counters are synthetic. Traffic stays on loopback.

- [ZigbeeStack::open_network](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-driver/src/zigbee_stack/zdp.rs#L824)
  opened both APs for 60 seconds. A sleepy child joined through the Linux
  AP with a pinned coordinator. A router joined through a single-peer AP.
  Both checked the transported key and sequence 255. The TC observed the
  expected parents. A zero-duration broadcast closed both APs.
- Both children exchanged tagged payloads with the coordinator before
  and after a planned stop and disk reload. Only the coordinator restarted.
  The test checks receipt at each end, unchanged child addresses and no
  second join. Each child uses its own AP as first hop. The coordinator
  chooses its own routes.
- The second AP uses a host Rust transport. For both directions the
  [SLZB host fixture](../../firmware/esp32-slzb/tests/zls2_peer.c) opened
  and re-sealed captured datagrams byte for byte with the firmware C codec.
  The test rejects repeated sender/counter pairs and a modified tag.

Two fresh runs each delivered 8/8 payloads. The C codec verified 81 and
75 packets. Local logs are `build/mixed-final-{1,2}.log`. The commands below
also passed 46 coordinator and 383 root tests (`build/mixed-coordinator.log`,
`build/mixed-root.log`). The mixed test runs separately. mDNS was excluded.

**Timing limits.** A single poll missed the key. The sleepy actor now
polls again while data is pending within the original two-second deadline.
An accelerated AP run lost the router exchange after restart. An early
downlink with default AP timing hit `RouteDiscoveryTimeout`. The final
test uses normal timers on all nodes and waits one link-status period
plus one second before the first exchange. Immediate delivery after
joining remains open. This test excludes real RF, the ESP runtime,
unique link key negotiation, pilot state import and Zigbee2MQTT.

## Reproduce

Darwin 27.2 arm64, Rust 1.100.1, Git and the cached dependencies
from [the coordinator guide](../../coordinator/) and [host checks](../../tools/README.md).
Run from the Fabric root. All inputs are synthetic.

```sh
cargo tree --offline --locked --manifest-path coordinator/Cargo.toml -p fabric-coordinator --prefix none
cargo test --offline --locked --workspace --all-targets --manifest-path coordinator/Cargo.toml -- --nocapture
cargo test --offline --locked --manifest-path coordinator/Cargo.toml fabric_on_public_ziggurat -- --nocapture
sh tools/test-host.sh
```

With the guards enabled, the workspace passed 46 tests (14 host, one
process, 31 transport). Two runs verified all 16 deliveries each.
Root checks passed 383 Rust tests with mDNS discovery excluded.
See `build/guard-verified.log`, `build/guard-repeat.log` and
`build/guard-root.log`.

The earlier unguarded two-zone
test passed four consecutive runs including three repeats. Each verified
16 payloads. The first run logged `NWK/APS before (57, 10), after (4097, 4096)`.
The root host suite passed 383 Rust tests with mDNS discovery excluded.
Local logs are `build/coord-verified.log`, `build/coord-verified-{1,2,3}.log`
and `build/coord-root-ports.log`.

One early repeat failed during cleanup after tag 71. The fixture now
outlives Tokio's blocking file writes. The pilot regression also exposed
`AddrInUse` in the sleepy-device simulation. The tests now hold distinct
UDP reservations during setup.

The earlier in-memory probe and its reproduction instructions are in
Fabric `9402428` under `research/upstream/` and `docs/evidence/upstream.md`.
It kept the transport and MemoryNvram alive. At the pinned upstream
checkout, `cargo test --offline --locked -p ziggurat-sim --test joins`
and `cargo test --offline --locked -p ziggurat-zigbee --lib reservation`
passed one 30-router test and eight reservation tests. Local records
include `build/compat.9X72Nx/`, `build/upstream.eoV78Z/route*.log`
and `build/upstream.jqKesy/planned*.log`.
