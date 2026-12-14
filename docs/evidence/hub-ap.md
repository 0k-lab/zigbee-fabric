# Reusing SMHUB Slot 2 after handover

2026-12-14. **Simulated runtime behavior. Physical reuse remains blocked.**
After [handover](handover.md) the coordinator keeps the MG21 factory
EUI. Reusing it on the AP would duplicate a Zigbee identity and risk
reusing security counters under the same network key.

The [provisioner](../../crates/ziggurat-server/src/bin/zloe-provision.rs)
accepts `--hub-radio-eui` only for an existing loopback fabric. The radio
must match the coordinator's original EUI. The router needs a distinct,
locally administered unicast EUI and a free short address. The
[fixture](../../crates/ziggurat-server/src/hub_ap.rs) checks the counter
floor, saved network tables and prior issuance. It reserves the new EUI,
writes private router and transport state with a fresh per-AP key and
leaves the coordinator snapshot and active registry unchanged. Use only
synthetic data and one provisioner at a time.

## Reproduction

Darwin 27.2 arm64, Rust 1.100.1, base `5b46579` plus these changes.
From the repository root with locked dependencies cached, run ten times.

```sh
cargo test --offline --locked -p ziggurat-server --bin zloe-provision
```

An immediate send timed out at five seconds (`build/hub-ap-auto.log`).
The final test accelerates link-status broadcasts until both APs and
the radio-free coordinator see the expected peer addresses and positive
link costs in both directions. The stack chooses routes. All ten runs
passed 3/3 (`build/hub-ap-{1..10}.log`). Each verified five APS payloads
over authenticated loopback UDP, one in each direction per AP and an
extra send to Slot 2. Both routers use isolated simulated radios. The test models
the SLZB from its generated configuration. It does not exercise ESP
firmware, physical joins or natural discovery time.

## Volatile address probe

2026-12-14, base `26c9e2a` plus the probe. Darwin 27.2 arm64,
Rust 1.100.1, cargo-zigbuild 0.24.1 and Zig 0.17.1. Run from the root
with the offline toolchain and RISC-V musl target installed.

```sh
cargo test --offline --locked -p ziggurat-phy-spinel
cargo test --offline --locked -p ziggurat-server --bin zloe-provision
export ZIGGURAT_GIT_VERSION=26c9e2a SOURCE_DATE_EPOCH="$(git log -1 --format=%ct 26c9e2a)"
cargo-zigbuild build --offline --locked --release --target riscv64gc-unknown-linux-musl -p ziggurat-server --bin rcp-mac-probe
```

Seven Spinel tests and three provisioner tests passed. The loopback
restore checks both EUI pins, the short address and the coordinator
record before using the router snapshot. The [HDLC test](../../crates/ziggurat-phy-spinel/src/probe/tests.rs)
allowed only the expected GET, SET and stack reset commands. Two
cycles passed. A different radio, active RX, rejected or ignored SET,
reversed bytes, watchdog, uncleared address and a failed second SET
were rejected. Static RISC-V binary SHA-256
`01b5efca87aec0a12ef5b6a2d0cda93117a86337d77b35edabb54ade1a07c438`.
See `build/rcp-{mac-probe-tests,hub-identity,mac-probe-cross}.log`.

The [helper](../../crates/ziggurat-server/src/bin/rcp-mac-probe.rs)
accepts only an inherited nonblocking read/write Linux Slot 2 UART.
After separate approval, the site guard must first stop and fence the
previous owner, hold the exclusive lock, verify the RCP and configure
115200 RTS/CTS. Pin the original factory EUI and a distinct, unused
locally administered AP EUI separately. The [probe](../../crates/ziggurat-phy-spinel/src/probe.rs)
requires idle PHY, raw stream off and a cleared MAC. Each cycle enables
the sleeping PHY, verifies the volatile address by SET response and GET,
checks factory identity, disables the PHY, requests a stack reset and
requires the initial idle state again. Any uncertain result needs an
independent idle check before reuse. No physical probe was run here.

## Hardware gate

Reviewed [Simplicity SDK 2025.6.3](https://github.com/SiliconLabs/simplicity_sdk/tree/842ee761bef215971efedffca91a029e6fd164e6/util/third_party/openthread/src)
on 2026-12-14. In the RADIO build, `LinkRaw::SetExtAddress` requires an
enabled PHY. `SubMac::Enable` enters sleep. `NcpBase::CommandHandler_RESET`
reports RESET_POWER_ON and `SubMac::Init` clears the RAM address.
`otLinkGetExtendedAddress` reads the SubMac cache. Verify the actual
on-air address, local ACKs and source matching for sleepy polls separately.

The [mixed server](../../crates/ziggurat-server/src/main.rs) still
disables RF. [Satellite restore](../../crates/ziggurat-server/src/satellite.rs)
still requires a factory match. A dedicated AP process must fence TX/RX
until both identities and the full radio configuration pass on every
reset. Reserve NWK and APS counters durably before use and stop at lease
exhaustion. A periodic snapshot alone cannot enforce that bound.
Bind the coordinator and protect the AP's [transport floor](../../crates/ziggurat-phy-zloe/src/psk.rs)
against rollback. The current single-peer loader rejects managed floors.
