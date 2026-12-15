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
