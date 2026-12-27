# Fabric coordinator on public Ziggurat

Experimental Unix host used by the [two-AP pilot](../docs/evidence/lan.md#physical-transfer).
The root workspace still builds the original coordinator and AP tooling.
Never start a second copy of an existing PAN. The [v2 check](../docs/evidence/upstream.md#pilot-state-transfer)
converts in memory without starting the stack.

The [manifest](Cargo.toml) pins the public driver and its Zigbee stack.
Fabric supplies the [host](src/main.rs), [virtual radio](src/radio.rs),
[disk state](src/store.rs) and [Ethernet transport](transport/Cargo.toml).
The two workspaces compile the same Fabric transport, wire codec and test radio
against their respective PHY interfaces. This workspace and the
[ESP32-S3 firmware](../docs/evidence/esp-port.md) set `public_phy`.
Separate lockfiles allow independent upgrades.

The optional `linux-ap` feature adds a separate [AP process](src/ap.rs)
on the same public driver. See the [restart test and ownership rules](../docs/evidence/linux-ap.md)
before using `fabric-coordinator ap`. Adoption permanently retires the
pilot AP snapshot. Both pilot APs now run the pinned public driver.

From the repository root with Git and Rust 1.98+ run the [two-zone
test](src/tests.rs) and [process restart test](tests/restart.rs).

```sh
cargo fetch --locked --manifest-path coordinator/Cargo.toml
cargo test --offline --locked --workspace --all-targets --manifest-path coordinator/Cargo.toml -- --nocapture
```

For the [pilot AP compatibility check](../docs/evidence/upstream.md#pilot-ap-compatibility),
run `sh tools/test-client.sh`, fetch the root dependencies with `cargo fetch --locked`, set the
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
duplicate entries to expire. To expose the privileged client interface on
loopback, use `serve DIR UDP_PORT WS_PORT` in place of `run DIR UDP_PORT`.
The [pilot adapter](../integrations/zigbee2mqtt/) expects channel 25.
For [general ZCL commands](../integrations/zigbee2mqtt/README.md#general-zcl-commands)
set `ZIGGURAT_ZCL=1` on both processes and pin the actual PAN channel.
Only clients negotiating this capability get general groupcast and
broadcast support. Keep the raw interface restricted to trusted processes.
Wait for the intended AP to exchange link status before pairing.
Opening returns NoRoute (0x24) while all APs lack a bidirectional
link. Closing and normal startup remain available.

## LAN transfer rehearsal

Run [the disconnected Linux test](../docs/evidence/lan.md#linux-rehearsal)
with synthetic files. The following commands describe the ownership
transition. **Transfer fences the old owner permanently.** Use the current
private directory in place. Never restore an earlier copy.

| Command after `fabric-coordinator` | Effect |
| --- | --- |
| `check-lan DIR EUI IP` | Check a pilot v2 checkpoint, configuration, inventory and authenticated session floors in memory. No lock or socket. Retry if files changed. |
| `transfer DIR EUI IP` | After a [verified final stop](../docs/evidence/final-sync.md), lock the directory, configuration, inventory and AP sessions. Retire the source and publish the new state. Both services stay down. |
| `serve-lan DIR EUI IP WS_PORT` | Resume the transferred PAN. Bind UDP 19790 only to the pinned private IPv4 address and the privileged WebSocket only to 127.0.0.1. |

EUI is the pinned 16-digit coordinator IEEE address. Stop pairing and
client writes, prevent automatic restarts and require a successful sealed
exit before transfer. Legacy builds including `0990070` lack this stop contract.
A valid read-only check alone never authorizes transfer.

If interrupted after `coordinator.snapshot` became `coordinator.retired`,
leave all files in place. With `coordinator.final` still present, resolve
the storage fault and repeat the same transfer. A differing `pan.state`
blocks recovery. Once `coordinator.transferred` exists, only the new owner
may resume. Use the entire directory for recovery and independently check
freshness. The original floor and retired snapshot describe the handover.
Use the [standalone tools](../docs/operations.md#transferred-pan) for
counter monitoring, AP changes and encrypted backups. They invoke
`inspect-lan` or `check-issue` without starting the stack.
