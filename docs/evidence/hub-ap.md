# Reusing SMHUB Slot 2 after handover

2026-12-14. **Two physical APs answered on one PAN.**
After [handover](handover.md) the coordinator keeps the MG21 factory
EUI. Reusing it on the AP would duplicate a Zigbee identity and risk
reusing security counters under the same network key.

The [provisioner](../../crates/ziggurat-server/src/bin/zloe-provision.rs)
at the time accepted `--hub-radio-eui` for an existing fabric. A private LAN also
requires `--probed-ap-eui` matching the verified logical address. The radio
had to match the coordinator's original EUI in this trial. For new labs see
[independent identities](#independent-slot-2-identities). The router needs a distinct,
locally administered unicast EUI and a free short address. The
[fixture](../../crates/ziggurat-server/src/hub_ap.rs) checks the counter
floor, saved network tables and prior issuance. It reserves the new EUI,
writes private router and transport state with a fresh per-AP key and
leaves the coordinator snapshot and active registry unchanged. Use one
provisioner at a time. The first-boot kit must never be replayed.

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
independent idle check before reuse. The first physical call stopped before UART access due to
a temporary observer listener. With that listener stopped, the owner-
approved wrapper ran the pinned RISC-V helper on the fenced MG21.
The 115200 RTS/CTS probe returned `MAC_PROBE_OK cycles=2 idle=1`.
The follow-up [source matching check](hub-source-match.md) also
completed two cycles in sleep. Neither test establishes RF behavior.

## Hardware gate

Reviewed [Simplicity SDK 2025.6.3](https://github.com/SiliconLabs/simplicity_sdk/tree/842ee761bef215971efedffca91a029e6fd164e6/util/third_party/openthread/src)
on 2026-12-14. In the RADIO build, `LinkRaw::SetExtAddress` requires an
enabled PHY. `SubMac::Enable` enters sleep. `NcpBase::CommandHandler_RESET`
reports RESET_POWER_ON and `SubMac::Init` clears the RAM address.
`otLinkGetExtendedAddress` reads the SubMac cache. Verify the actual
on-air address, local ACKs and source matching for sleepy polls separately.

## Live AP

2026-12-14 UTC, same Mac and cross-toolchain. The guest continued
running `0990070` on Debian 13 amd64. The supervised
[AP](../../crates/ziggurat-server/src/bin/ziggurat-ap.rs) ran on the
hub's Linux RISC-V CPU with the existing MG21 RCP. Serial Bridge stayed
off. Neither radio firmware nor the production slot was changed.

From the root, set `ZIGGURAT_GIT_VERSION` to the short revision and
`SOURCE_DATE_EPOCH` to its commit time as above. Install target std
for both Linux musl targets. The Mac used a cached amd64 sysroot.

```sh
cargo-zigbuild build --offline --locked --release --target x86_64-unknown-linux-musl -p ziggurat-server --bin zloe-provision
cargo-zigbuild build --offline --locked --release --target riscv64gc-unknown-linux-musl -p ziggurat-server --bin ziggurat-ap
```

| Binary | Revision | SHA-256 |
| --- | --- | --- |
| Guest provisioner | `fd090c7` | `fc25418ff582f686e03e487556014d84fec94a06c8a9c40f7ea5bf9b2e19a0b5` |
| AP, power mismatch | `fd090c7` | `aff78a81e5ed2419ba8ae7a129825c2b7b0d48c9f0e20007b362f8de4e89bad5` |
| AP, counter guard | `50e0030` | `a1f0315e915ee208bd5967c165ea35a199850f29ab15bebf591f20405f29e877` |
| AP, running | `a01af0c` | `2ef169c12bd7a3ba33305edebc4b12fab236fde0008f29773a21f491ba75f9cd` |

One authorized private run used the following argument patterns.
Substitute independent identity pins and **unused** addresses on an
isolated lab only. The guest retains `linux.state`. Transfer only the
five files in `hub/` once over an authenticated private channel.
Pin the [immutable binding](../../crates/ziggurat-server/src/bin/ziggurat-ap.rs)
from the issued kit before launch. The site guard holds an exclusive
lock and supplies the verified nonblocking UART on stdin.

```sh
zloe-provision --fabric "$DIR" --output "$DIR/$AP" --hub-radio-eui "$FACTORY" \
  --coordinator-eui "$FACTORY" --router-eui "$AP" --probed-ap-eui "$AP" \
  --router-nwk "$NWK" --coordinator-ip "$IP" --channel 25
ziggurat-ap --dir "$LIVE" --factory-eui "$FACTORY" --ap-eui "$AP" \
  --nwk "$NWK" --coordinator-ip "$IP" --binding "$PIN"
```

- The first launch returned `AP_IDLE` after the MG21 reported −11 dBm
  for a −10 dBm request. The gate now accepts that specific lower
  setting only if GET agrees with SET. This measures a reported setting,
  not radiated power.
- The second stopped before network startup. Only the NWK counter
  had been restored. The new [restart test](../../crates/ziggurat-server/src/bin/ziggurat-ap.rs)
  checks both [counter leases](hub-counters.md). All attempts used the
  same advancing state and [transport floor](hub-transport.md).
- At 15:08 the guard observed `AP_BINDING_OK`, `AP_STARTED` and
  `AP_HEALTH`. At 15:08:14 atomic [registry replacement](../operations.md)
  added the hub without restarting the coordinator. Inventory opcode
  `0x7d` returned two APs. [Neighbor queries](../../integrations/zigbee2mqtt/observer/observe.cjs)
  (ZDO `0x31`) returned matching extended PAN IDs in 43 ms for the
  coordinator, 157 ms for the hub and 92 ms for the SLZB. A repeat
  advanced each peer's authenticated receive counter during its query.
- Fresh MQTT publications followed five reads in 103, 802, 705, 292
  and 131 ms for the plug, two wall switch channels, single switch and
  dimmer respectively. The dimmer's OnOff reporting configuration still
  timed out, as it had before enrollment. No join window was opened.
- Both APs saw the plug. ZDO `0x32` still showed the SLZB as next hop
  for all four queried devices. At 15:12:12–13 the autonomous observer
  completed all five snapshots. The hub replied in 125 ms and the SLZB
  in 84 ms. The plug was parent to both switches and the sensor.

### First device seen through Slot 2

At 15:16 UTC the same observer reported one join or rejoin through the
hub and 40 incoming ZCL frames for a sixth device. The latest frame was
at 15:14:56 UTC. The [Trust Center](../../crates/ziggurat-driver/src/zigbee_stack/joining.rs)
records the router sending Update Device as the joining parent.
The [observer](../../integrations/zigbee2mqtt/observer/observe.cjs)
maps that address to the AP inventory. Its `join_or_rejoin` event does
not distinguish first admission from a rejoin or pin the path of later
frames. Compare `via` with the next complete snapshot's `hop` for routers.

The 15:17:13 UTC snapshot classified the new device as a router and
reported the hub as its active next hop. Both APs reported LQI 255
for that device. The plug and dimmer still routed through the SLZB.
This establishes simultaneous routes, without attributing every frame
to one radio.

Isolated zones, sleepy device delivery through the hub, on-air ACK timing
and full hub reboot remain unverified. Use the [enrolled supervisor](hub-restart.md)
for planned shutdowns. A foreign stop invalidates restart permission.
Never relaunch the retired coordinator or replay a kit.

Host checks with the C peer from [test-host.sh](../../tools/test-host.sh),
`ZLS2_PEER` set to its absolute path and the offline cache:

```sh
cargo test --locked --offline -p ziggurat-server --bin ziggurat-ap --bin zloe-provision --bin rcp-mac-probe
cargo test --locked --offline -p ziggurat-driver -p ziggurat-zigbee -p ziggurat-phy-spinel -p ziggurat-spinel --lib
cargo test --offline --locked -p ziggurat-phy-zloe --all-targets -- --include-ignored --skip mdns_discovery --test-threads=1
```

324 tests passed (`build/two-ap-verified.log`). A prior loopback test hit
`AddrInUse`. The test now checks a wildcard UDP port like the transport.
Another process could still claim it before binding. mDNS was excluded.

## Independent Slot 2 identities

**2026-12-28, host and simulation evidence.** Working tree based on
`cdd4a21` with the Slot 2 changes, public Ziggurat `86662bd`, Darwin
27.3 arm64, Rust 1.100.1, Python 3.15.2, OpenSSL 4.1.1. Linux tools
and containers as in the [Compose rehearsal](install.md#compose-and-the-lab-panel).

The [provisioner](../../crates/ziggurat-server/src/bin/zloe-provision.rs)
binds the physical MG21 in `radio.bin`, the logical router in the
snapshot and the Linux Trust Center in `peer.bin`. The
[shared reader](../../crates/ziggurat-server/src/ap_enrollment.rs)
checks all three against independent arguments and the original binding.
Omitting the coordinator EUI retains the earlier handover convention.
[Spinel](../../crates/ziggurat-phy-spinel/src/access_point.rs) checks
the physical and logical addresses before enabling RX. The
[AP runtime](../../coordinator/src/ap.rs) now uses the Trust Center EUI
for restored network state, the UDP peer and the session floor.

From the repository root with the [offline caches](../../tools/README.md#integration-tests)
and matching native toolchains run

```sh
cargo test --offline --locked -p ziggurat-server --bin ziggurat-ap --bin zloe-provision
cargo test --offline --locked -p ziggurat-phy-spinel
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --workspace --all-targets --features linux-ap
cargo build --offline --locked -p ziggurat-server --bin zloe-provision --bin ziggurat-ap
cargo build --offline --locked --manifest-path coordinator/Cargo.toml --features linux-ap --bin fabric-coordinator
export FABRIC_IMPORTER="$PWD/coordinator/target/debug/fabric-coordinator"
export FABRIC_LINUX_AP="$FABRIC_IMPORTER"
export FABRIC_PROVISIONER="$PWD/target/debug/zloe-provision"
python3 -B tools/test_ap_registry.py -v
python3 -IB integrations/systemd/test_update.py -v
npm_config_offline=true sh tools/test-client.sh
sh tools/test-compat.sh
```

- 18 pilot and Spinel tests passed. The standalone workspace passed 85
  tests. Two separate compatibility cases passed via the script, including
  both pilot APs and a managed plug. The planned restart simulation used
  different factory, router and TC addresses. It resumed with NWK / APS
  reservations 4,098 / 4,096. The separate unmeasured-route scenario
  still observed an APS ACK timeout. Its recovery test passed.
- All 17 registry cases and nine installer update cases passed. The
  [additional AP test](../../tools/test_ap_registry.py) created a PAN with
  a synthetic SLZB, issued a second kit for a different factory EUI,
  enrolled it, and verified and adopted its actual files offline.
  The PAN state bytes stayed unchanged. Mismatched probe addresses,
  reusing a radio, and assigning its factory address to another AP were
  refused. An encrypted backup retained both legacy and independent
  radio reservations. Separate tests rejected incorrect factory or
  coordinator pins before adoption.
- Built the [RISC-V AP binary](linux-ap.md#reproduce) with cargo-zigbuild
  0.24.1 and Zig 0.17.1. The static PIE SHA-256 was
  `4337800a949296222986bf85b8a60b95efa369e11548e0482a6e7a6ebe7da75d`.
  This was a cross-build only.

**First AP.** From the [arm64 package](../quick-start.md#2-prepare-the-matching-package)
use the example host settings with an empty private directory, a unique
local image tag and `network_mode: none`. Build the image and run only
the offline initialization with synthetic values in the extracted
`docker/` directory.

```sh
docker compose run -T --rm --no-deps init \
  --router-eui 0200000000000002 --router-ip 10.2.3.5 --router-nwk 3141 \
  --hub-radio-eui 0011223344556677 --probed-ap-eui 0200000000000002 \
  --mqtt-server mqtt://127.0.0.1:1883 --base-topic lab
```

The empty registry gained one AP. Using the native test binary and
[offline adoption commands](../radios.md#check-the-slot-2-kit) on the
synthetic kit produced `AP_BINDING_OK`, `AP_ADOPTED`, `AP_BINDING_OK`.
The probe result was supplied by the fixture. No UART was opened,
no existing PAN changed and no firmware installed. The pilot's original
[hardware result](#live-ap) covers only the handover. A fresh independent
MG21 still requires physical verification under an exclusive supervisor.

**Package checks.** With 79 client and 11 frontend tests passing,
repeated both [Linux package builds](install.md#compose-and-the-lab-panel).
Each isolated installer test printed `Fresh Slot 2 first AP with independent
factory, coordinator and logical EUIs OK`. SHA-256 of these local builds
was `f26a41696a0a7d43dfda9bc3a52073c7a15513c5997303acc52d255bbe884661`
for arm64 and
`8dc264caa61abf2defd41b837673d0781dd7fb853d3089ee6745d3da85d3b6d7`
for amd64. Use a matched set of coordinator, registry, provisioner and AP
tools. Earlier builds can reject the new radio reservations.
