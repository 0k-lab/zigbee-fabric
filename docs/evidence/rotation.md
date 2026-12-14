# Network key rotation

2026-12-14. Base `c3703cc` plus the changes recorded here. **Automatic
rotation is pending.** Never edit a live key, snapshot or counter floor.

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

## Next acceptance test

Persist active and pending keys with distinct replay state. Authenticate
the Trust Center and bind each update to its intended recipient. Retry
with the same pending key. Test interruption before and after distribution
and activation, a missing AP, a sleeping child, wrong or repeated switches
and sequence 255 → 0. Reject stale snapshots across key changes. Verify
APS continuity, NWK reset boundaries, both traffic directions and recovery
without reopening joins. Keep this separate from Ethernet credential
replacement. Only then test scheduling and alerts on a disposable PAN.
