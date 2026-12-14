# Fabric coordinator on public Ziggurat

Experimental Unix binary for synthetic networks on IPv4 loopback.
The [pilot](../tools/README.md#build-the-coordinator) still uses the root
workspace. Never start this binary with live pilot state. The [v2 check](../docs/evidence/upstream.md#pilot-state-transfer) converts in memory without starting the stack.

The [manifest](Cargo.toml) pins the public driver and its Zigbee stack.
Fabric supplies the [host](src/main.rs), [virtual radio](src/radio.rs),
[disk state](src/store.rs) and [Ethernet transport](transport/Cargo.toml).
The two workspaces compile the same Fabric transport, wire codec and test radio
against their respective PHY interfaces. Only this workspace sets
`public_phy`. The separate lockfile keeps upgrades out of pilot builds.

From the repository root with Git and Rust 1.98+ run the [two-zone
test](src/tests.rs) and [process restart test](tests/restart.rs).

```sh
cargo fetch --locked --manifest-path coordinator/Cargo.toml
cargo test --offline --locked --workspace --all-targets --manifest-path coordinator/Cargo.toml -- --nocapture
```

For the [pilot AP compatibility check](../docs/evidence/upstream.md#pilot-ap-compatibility),
also fetch the root dependencies with `cargo fetch --locked`, set the
[mbedTLS paths](../tools/README.md#integration-tests) and run
`sh tools/test-compat.sh`. It starts the pilot simulator as a separate process.

To start an empty PAN on channel 20, use a fresh private directory.
Stop with Ctrl-C. Repeat only the last command to restart.

```sh
lab=$(mktemp -d)
cargo run --locked --manifest-path coordinator/Cargo.toml -- init "$lab/pan" 20
cargo run --locked --manifest-path coordinator/Cargo.toml -- run "$lab/pan" 19790
```

The PAN directory contains cleartext test keys. Use fresh state for this
build. Older trial snapshots lack the [replay history](../docs/evidence/upstream.md#local-counter-guards)
and will be refused. One coordinator owns the process. Exit 78 means the
transmit guard stopped before encryption. Check storage and the driver
revision before restarting. Never reset counters to recover.

The first start needs no AP or client. Recovery waits nine seconds for
duplicate entries to expire. The tests provision synthetic APs internally. Real AP enrollment,
client access and safe migration remain [open](../docs/evidence/upstream.md).
