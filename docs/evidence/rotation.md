# Network key rotation

2026-12-14. Base `c3703cc` plus the changes recorded here. **Live rotation remains disabled.**
See the later [cold rotation test](#cold-rotation). Never edit a live key, snapshot or counter floor.

## Documented behavior

Silicon Labs Zigbee Security 8.2.2, accessed 2026-12-14.

- [Network security frame counter](https://docs.silabs.com/zigbee/8.2.2/zigbee-security/02-concepts#the-network-security-frame-counter)
  forbids wrap. At a network key change a node may reset its NWK counter
  only above `0x80000000`. A reserved limit cannot establish that the
  actual counter crossed this threshold. The key sequence advances modulo
  256. Preserve APS link-key counters independently.
- [Network key updates](https://docs.silabs.com/zigbee/8.2.2/zigbee-security/03-standard-security#network-key-updates)
  and [SDK 2025.6.3 Trust Center API](https://github.com/SiliconLabs/simplicity_sdk/blob/842ee761bef215971efedffca91a029e6fd164e6/protocol/zigbee/stack/include/trust-center.h#L64-L117)
  distinguish distribution from Switch Key. Broadcast under the old key
  cannot exclude a lost AP. Unicast needs individual link keys. A sleeping
  child can miss distribution and need a Trust Center rejoin.

## Source and simulated runtime

The [driver](../../crates/ziggurat-driver/src/zigbee_stack/nwk.rs) now
allocates each transmit counter and reads its sequence and key under one
lock. [Joining](../../crates/ziggurat-driver/src/zigbee_stack/joining.rs)
still ignores incoming Transport Key and Switch Key. The
[snapshot](../../crates/ziggurat-protocol/src/wire.rs) holds one NWK key.
Managed provisioning still expects initial sequence zero.

From the repository root on Darwin 27.2 arm64, Rust 1.100.1 with locked
dependencies, Python 3.15.2, Node 24.13.0 and OpenSSL 4.1.1. Use synthetic
state and the [host fixtures](recovery.md#interrupted-state-updates).

```sh
python3 -B tools/test_ap_registry.py -v
cargo test --locked --offline -p ziggurat-zigbee --features counter-leases --lib
cargo test --locked --offline -p ziggurat-sim --test distributed -- --test-threads=1
export ZLS2_PEER="$PWD/build/path1-zls2-peer" PHASE3_NODE="$(command -v node)"
export PHASE3_CLIENT="$PWD/build/zigbee2mqtt/managed-client.cjs"
cargo test --locked --offline -p ziggurat-server --bins --test handover -- --include-ignored --test-threads=1
cargo build --locked --offline -p ziggurat-server --bin zloe-provision
```

- Four registry tests passed. The [counter reader](../operations.md#coordinator-counters)
  checked v1/v2 prefixes and refused mismatched floors, short headers and
  unsafe permissions. The server owns full snapshot validation.
- 235 stack tests passed. The [APS test](../../crates/ziggurat-zigbee/src/aps/security/tests.rs)
  encrypted and decoded separate unicast Transport Key and Switch Key
  commands for sequence zero with a synthetic device link key. A peer with
  only the global key could not decrypt the transport. Restoring the APS
  receive minimum rejected replay. This exercises the codec and link
  security only.
- Six [distributed tests](../../crates/ziggurat-sim/tests/distributed.rs)
  passed with sequence 255, including join, delivery, partition and restart.
  [Snapshot restore](../../crates/ziggurat-protocol/src/bridge.rs)
  refused a different sequence or a different key with the same sequence
  before changing the APS sequence. This check cannot detect rollback of
  the entire configuration and snapshot together.
- 22 server and handover tests passed. No test switched a running network
  or used physical radios.

For the export regression use a private temporary `work` directory. Run
the [provision command](../operations.md#managing-a-test-pan) with
`dir="$work/fabric"` and the example ID. Leave the server stopped.

```sh
python3 -B tools/ap-registry.py --fabric "$dir" counters
openssl req -x509 -newkey rsa:2048 -noenc -days 1 -subj /CN=test \
  -keyout "$work/key" -out "$work/cert"
python3 -B tools/ap-registry.py --fabric "$dir" backup \
  --recipient "$work/cert" --output "$work/archive"
openssl cms -decrypt -binary -inform DER -recip "$work/cert" -inkey "$work/key" \
  -in "$work/archive" | tar -xOf - coordinator.snapshot | cmp - "$dir/coordinator.snapshot"
```

Both limits were zero. The decrypted snapshot matched byte for byte.
Local logs are `build/rotation-{registry,zigbee,distributed,server,provision}.log`.

## Cold rotation

2026-12-14, base `d691eb4` with these changes, same host and prerequisites.
The [transition code](../../crates/ziggurat-protocol/src/rotation.rs) runs
on stopped snapshots. Only the [test harness](../../crates/ziggurat-server/src/rotation_test.rs)
drives it. It uses fresh random keys and independent, synthetic Trust
Center link keys for two APs. The private update record includes the
active snapshot, observed NWK counter and pending key. Treat all records
as secrets. A caller must authenticate each checkpoint and prevent rollback.

From the root run the distributed and server commands above and the
following stack checks.

```sh
cargo test --locked --offline -p ziggurat-ieee-802154 -p ziggurat-protocol -p ziggurat-driver -p ziggurat-zigbee --lib
cargo test --locked --offline -p ziggurat-server --bin zloe-provision cold_rotation_with_two_isolated_aps
```

Observed 246 library, 23 server and handover, and six distributed tests
passing. The targeted test is included in the 23. Logs in
`build/rotation-{stack,servers,distributed}.log`.

- A sender above the reset threshold triggered preparation. At equality
  a higher reservation alone did not. An exhausted APS budget, missing
  participant or repeated identity blocked progress.
- The fixture synced, renamed and reloaded each record. It dropped the
  first encrypted Transport Key, retried with a new APS counter and the
  same pending key, and reloaded between switches. A failed commit
  released no frame. Wrong keys, altered frames, replay and a switch
  without preparation were rejected.
- All nodes moved from key sequence 255 to 0. Two NWK counters reset.
  The AP at equality retained its saved limit. APS sender and receive
  counters continued forward. The new key started with empty NWK replay
  tables. Five application messages crossed the two simulated AP links
  in both directions over loopback ZLS2 after activation.

That fixture exchanged encrypted commands directly and inspected trusted
peer snapshots. The following test replaces the snapshot exchange.

## Authenticated AP reports

**Host simulation, 2026-12-15.** Fabric `3fbb165` plus this change.
Before each offline decision the Trust Center sends the same fresh,
unpredictable 16-byte challenge to every enrolled AP. Each AP reads
back its committed checkpoint and returns a [42-byte report](../../crates/ziggurat-protocol/src/rotation/report.rs).
It includes its identity, key sequence, staging flag, observed NWK
counter, both reservations, APS receive minimum and a 16-byte tag.
[HMAC AES-MMO](../../crates/ziggurat-zigbee/src/crypto.rs) binds the
fields to the challenge, TC, PAN, channel and exact active and pending
keys using each AP's individual link key. No keys travel in the report.
This is an offline Fabric exchange, separate from Zigbee commands.

The two-AP test passed sequence 255 → 0. An unsynced update remained
invisible to the report. The TC rejected all 336 single-bit mutations,
stale or mixed challenges, missing or duplicate peers, wrong PAN or
pending key, insufficient counter space and a missing independent pin
at final activation. A retry could not spend the APS budget required
for remaining commands and the next boot.

Darwin 27.2 arm64, Rust 1.100.1 and Xtensa Rust 1.100.0-nightly
(`860c29730`). From the root with populated offline caches and the
[ESP toolchain](../../firmware/esp32-slzb/README.md#reproducible-build) run

```sh
cargo test --locked --offline -p ziggurat-server --bin zloe-provision
cargo check --manifest-path crates/ziggurat-ncp-api/Cargo.toml --offline --locked --lib
export RUSTC="$ESP_RUST/bin/rustc" RUSTDOC="$ESP_RUST/bin/rustdoc"
"$ESP_RUST/bin/cargo" check -Zbuild-std=core,alloc --offline --locked --release \
  --manifest-path crates/ziggurat-ot/Cargo.toml --target xtensa-esp32s3-none-elf --features esp-idf,zloe
```

All six tests and both checks passed. A native Mac check of the OT
static library lacks its bare-metal panic handler. The Xtensa check
above targets the intended platform. Logs are in `build/rotation-report*.log`.

The caller must generate a fresh challenge, provide authentic independent
pins and protect AP storage against rollback. A compromised AP can lie
about a commit. The installed public driver and firmware have no live
rotation path. Verified enrollment, power-loss tests, a key-aware floor,
delivery to sleepy devices and rejoin remain open. Keep joining closed
during recovery. An Ethernet ACK alone proves no key installation.

## Counter floors and a missed update

**Host simulation, 2026-12-15.** Fabric `124be7d` plus these changes.
The [two-AP fixture](../../crates/ziggurat-server/src/rotation_test.rs)
kept an independent [counter floor](../../crates/ziggurat-protocol/src/rotation/floor.rs)
in memory for each stopped node. Each witness holds the latest secret
record and fingerprints of retired NWK keys. Only an authorized commit
can advance it. Reload and AP reporting require an exact match.

- Replacing **all three files** with their valid pre-rotation copies
  blocked TC restore and both AP reports, even with new challenges.
  The witnesses rejected reduced reservations, observed and replay
  counters, identity or key substitution, reuse of a retired key and
  a reset at exactly `0x80000000`. An NWK reset requires the previously
  staged key, successor sequence and an observed counter above that
  threshold. Link-key counters continue across the switch.
- A synthetic sleeping child missed the 255 → 0 change. Its old key
  failed both at sequence 255 and when claiming sequence 0. The
  [TC](../../crates/ziggurat-protocol/src/rotation.rs) reserved one
  recovery attempt per registered child through activation. It refused
  delivery during staging, to an AP, without an independent individual
  link key or after a failed commit. Losing the first Transport Key
  spent APS counter 206. The retry after reload used 207. The child
  rejected corruption and replay, then sent an encrypted NWK payload
  accepted once with the recovered key. Neither an AP's link key nor
  the well-known key decrypted that transport.

Repeat the three commands under [authenticated AP reports](#authenticated-ap-reports)
from the same environment. Six tests and both checks passed. Local logs
are `build/rotation-safety{,-ncp,-ot}.log`.

**Limits.** The experiment exchanges the inner encrypted APS command
directly. It does not test polls, an AP tunnel, physical rejoin, persistent
child state or real power failure. In the [research driver](../../crates/ziggurat-driver/src/zigbee_stack/joining.rs),
`handle_rejoin_request` checks local credentials and calls
`deliver_key_and_announce` for an unsecured rejoin. The TC can handle
`StandardDeviceTrustCenterRejoin` in `handle_update_device`, but this
router path does not send it. See the [public driver test](#public-driver-rejoin).
Before live use, establish verified role and link-key enrollment, protect
the witness and its history across power loss independently of snapshots,
and test the entire child recovery path. Losing both copies still defeats
rollback detection. Keep live rotation disabled.

## Public driver rejoin

**Host simulation, 2026-12-15.** Same host and Rust as above. Fabric
`124be7d` with the [AP restart fixture](../../coordinator/src/tests/router.rs)
and [sleepy actor](../../coordinator/src/tests/rejoin.rs). Inspected the
public Zigbee stack at `86662bd97e0c3bee7b78306281dbdbe928edd01b` on
the test date. Its [parent](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-driver/src/zigbee_stack/parent.rs#L398-L422)
reports a Trust Center rejoin to the remote coordinator. The [TC](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-driver/src/zigbee_stack/trust_center.rs#L498-L523)
tunnels the child's APS-encrypted Transport Key inside NWK security.
The [AP](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-driver/src/zigbee_stack/authorization.rs#L43-L156)
forwards the inner frame without holding the child's individual key.
The local authorization limitation above applies to the research driver.

Run from the root with the coordinator dependencies cached.

```sh
cargo test --manifest-path coordinator/Cargo.toml --locked --offline \
  --features linux-ap tests::router::durable_ap_restart -- --exact --nocapture
```

Passed. A known sleeping child could hear only the AP. The TC had no
local radio and used loopback ZLS2. Before opening joins, the actor
sent a stale sequence-255 report, requested rejoin and polled for a
successful response and Transport Key. Only its own link key decrypted
the transport. Both the global and AP keys failed. The first report
observed at the coordinator from that address was the new sequence-0
OnOff Report Attributes payload `18 08 0a 00 00 10 01`. The AP retained
the child's replay entry after restart. The focused test needed four
MAC polls (`build/rotation-public-report.log`) and the concurrent suite
needed seven (`build/ingress-final-host.log`). These counts establish
no timing or poll bound. An earlier fixed two-poll test timed out.
The actor now retries within a bounded window.

The TC and AP started with the replacement key already installed.
This verifies the recovery path with synthetic credentials. Live key
switching, physical devices and power loss remain untested.

## Restartable offline witnesses

**Host simulation, 2026-12-16.** Fabric `2429345` plus these changes.
The [floor codec](../../crates/ziggurat-protocol/src/rotation/floor.rs)
stores the canonical checkpoint and retired NWK key fingerprints together
in a private `ZKF1` record. The [offline fixture](../../crates/ziggurat-server/src/rotation_test.rs)
keeps one SHA-256 digest per enrolled node in a separate, locked witness
directory. The digest must come from trusted storage outside the rollback
domain of the node. Decoding a record alone cannot show it is current.

Each commit syncs a staged record, replaces and syncs its witness, then
promotes the matching record by rename and syncs the parent directory.
At both boundaries the test reconstructs the floor from disk. With the old
digest it reads the previous checkpoint. With the new digest it completes
promotion before reporting or releasing a command. No recovery path enrolls
a replacement witness from a candidate file.

The two-AP test rejected simultaneous rollback of all three node records,
missing or truncated witnesses and removal of a whole retired fingerprint.
The TC still rejected staging the retired key after reload. The sleeping
child missed the switch and lost the first recovery message. The retry
used APS counter 207 after a witnessed commit of 206.

From the repository root on Darwin 27.3 arm64 with cached locked dependencies,
Rust 1.100.1 and [Xtensa Rust](../../firmware/esp32-slzb/README.md#reproducible-build)
1.100.0-nightly (`860c29730`), run the three commands under
[authenticated AP reports](#authenticated-ap-reports) and
`cargo test --locked --offline -p ziggurat-protocol --lib`.
All six provisioning tests and both compile checks passed. The protocol
library target compiled with zero standalone tests. The provisioning suite
exercises the codec. Local logs are `build/rotation-witness-{server,ncp,xtensa,protocol}.log`.

The test reopens files within one process on one filesystem. Rolling back
the witnesses together with their node records still defeats this check.
Verify independent protected storage and real power interruption at both
boundaries before considering deployment. Physical key enrollment and live
rotation remain unverified and live rotation stays disabled.
