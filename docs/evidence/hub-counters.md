# Router security counter limits

2026-12-14, base `0990070` with this change. A periodic snapshot can
stall while the radio continues transmitting. A timer alone cannot
guarantee that outgoing security counters stay within the saved range.

On a Tokio stack, call [`commit_frame_counter_lease`](../../crates/ziggurat-driver/src/zigbee_stack.rs)
with the synced checkpoint's `network_key_tx_counter` and
`aps_frame_counter` before starting the network and after each durable
renewal. Both ceilings are inclusive. A stale pair returns false and
leaves both previous limits intact. Stop on failure. A stack without
the initial commit retains the existing overflow checks only.

The [NWK](../../crates/ziggurat-zigbee/src/nwk/security.rs) and
[APS](../../crates/ziggurat-zigbee/src/aps/security.rs) allocators check
the ceiling before incrementing, under the same core lock as renewal.
Exhaustion triggers a panic before encryption. The workspace release
profile aborts the process. Recovery requires the latest durable state.
This covers the 32-bit CCM counters. APS duplicate detection uses a
separate 8-bit sequence. Protection against checkpoint rollback and
duplicate owners still requires external controls.

## Host check

Darwin arm64, Rust 1.100.1, [cached dependencies](../../tools/README.md),
repository root. No live state or radio.

```sh
cargo test --offline --locked -p ziggurat-zigbee -p ziggurat-driver --lib
cargo check --offline --locked -p ziggurat-zigbee --no-default-features
cargo tree --offline --locked --manifest-path crates/ziggurat-ot/Cargo.toml \
  --target xtensa-esp32s3-none-elf --features esp-idf,zloe -e features -i ziggurat-zigbee
```

234 tests passed. The [lease test](../../crates/ziggurat-zigbee/src/aps/security/tests.rs)
caught both exhaustion panics and a restore beyond the limit, verified
unchanged counters and resumed allocation after renewal. The minimal
build passed. The ESP dependency tree excludes `counter-leases`.
Local logs are `build/hub-counter-{tests,min}.log`.
