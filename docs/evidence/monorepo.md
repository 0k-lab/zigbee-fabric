# Repository verification

2026-12-14. The shared source was verified separately from
the private lab files. Run from the repository root. See
[provenance](../licenses.md), [architecture](../adr/0009-coordinator-placement.md)
and [host prerequisites](../../tools/README.md).

## Environment

Darwin arm64, Rust 1.100.1, Node 24.13.0, npm 11.19.0 and OpenSSL.
The Linux arm64 build used cargo-zigbuild 0.24.1, Zig 0.17.1,
aarch64-unknown-linux-musl and the pinned Docker image in
[test-linux.sh](../../tools/test-linux.sh). The C peer linked the
mbedTLS library from ESP-IDF 5.5.6. The ESP build used the Xtensa
Rust 1.100.0-nightly toolchain at 860c29730 and the IDF Python 3.9 environment.
Dependencies were already cached. The shared runners use standard tool
paths and environment variables.

## Reproduction

With the toolchains on PATH and Cargo and npm caches populated, set
`IDF_PATH`, `IDF_TOOLS_PATH` and `ESP_RUST` as in the
[firmware guide](../../firmware/esp32-slzb/README.md). To prepare an
equivalent host crypto library from the initialized IDF checkout, use

```sh
export MBEDTLS_INCLUDE="$IDF_PATH/components/mbedtls/mbedtls/include"
export MBEDCRYPTO_LIB="$PWD/build/mbed/library/libmbedcrypto.a"
cmake -S "$IDF_PATH/components/mbedtls/mbedtls" -B build/mbed \
  -DENABLE_PROGRAMS=OFF -DENABLE_TESTING=OFF -DMBEDTLS_FATAL_WARNINGS=OFF
cmake --build build/mbed --target mbedcrypto -j8
```

The recorded run reused that build from the earlier mixed trial.
The following checks used no hardware.

```sh
export npm_config_offline=true
sh tools/test-client.sh
sh tools/test-host.sh
sh tools/build-linux.sh
sh tools/test-linux.sh 64
```

A separate export of the staged source checked that site files and the
previous client install were unnecessary. The ESP wrapper requires the
Python version used to install ESP-IDF. The first attempt selected 3.15
and stopped before IDF configuration. Selecting the existing 3.9 environment
resolved this without installing anything.

```sh
out=$(mktemp -d "$PWD/build/export.XXXXXX")
git checkout-index -a --prefix="$out/"
cd "$out"
test ! -e .local
(PATH="$IDF_TOOLS_PATH/python_env/idf5.5_py3.9_env/bin:$PATH" sh firmware/esp32-slzb/build.sh u)
sh tools/test-client.sh
sh tools/test-host.sh
```

## Observations

| Check | Result |
| --- | --- |
| Native host | 358 Rust tests passed with one test thread including the Node and C peers. LAN mDNS discovery was excluded. |
| Client | 26 Node and four TLS frontend tests passed with synthetic state. |
| Linux | Three distributed simulations passed. The server grew to 64 authenticated UDP peers, served Zigbee2MQTT and restarted after SIGKILL. |
| ESP32-S3 | Compiled and linked the U board image, 1,183,520 bytes. Application SHA-256 `3e343ee21951970f44a26ac605bb837f7770b0adc2aba00b8291394d8751674c`. |
| Radio projects | Staged MG21 and U IM48 with Simplicity SDK 2025.6.3. Both copies of volatile NVM matched the shared source. Verified the preserved GBLs offline. |
| Private lab checks | 65 Python cases and ten simulated guest helper cases passed. Offline update packaging passed. These helpers are local to the lab. |

The ignored logs use the `build/portable-*.log` prefix. The firmware result
establishes build compatibility. No device was flashed or contacted.

The first host run in the separate export failed at
`crates/ziggurat-sim/tests/distributed.rs:284` with
`application payload did not arrive: sleepy-downlink-29` during
`mixed_psk_isolated_child_join_partition_and_recovery` on Darwin.
Repeating `sh tools/test-host.sh` unchanged in that export passed all
358 tests. Logs are `build/portable-clean-host.log` and
`build/portable-clean-host-repeat.log`.

Earlier accelerated runs missed `sleepy-downlink-8` after AP re-enrollment
on Darwin and `sleepy-downlink-29` after a mixed restart on Linux.
Repeats passed. The [timing risk](path1.md#failures-and-remaining-limits)
remains open. See [source provenance](../licenses.md)
for the upstream revision and license.

## Public documentation check

2026-12-14, same Darwin environment and locked dependencies. After updating
source notices, the [README test](../../README.md#try-it-without-hardware)
passed and both [coordinator binaries](../../tools/README.md#build-the-coordinator)
built. The host suite passed 358 tests. The client suite passed 26 Node and
four TLS tests. The U board build in a fresh export with `IDF_COMPONENT_MANAGER=0`
produced a 1,183,696-byte application, SHA-256
`1fdf8136bcca0dc0527adbc38479d6d8df86d6d07a7cd28c83b93a2ab4d6675c`.
The generated C header matched the tracked copy. No hardware was used.

```sh
cargo test --locked -p ziggurat-sim --test distributed managed_two_zones_join_and_exchange -- --exact
```

The first isolated run failed at `distributed.rs:1257` with
`NwkNoAck { next_hop: Nwk(Nwk(0x0000)) }`. It passed in the host suite
and on an unchanged isolated repeat. The cause is unknown. Local logs
are `build/public-quick.log` and `build/public-quick-repeat.log`.

## External rotation experiment

2026-12-14, Darwin 27.2 arm64, Rust 1.100.1. Comparing `git ls-tree -r`
paths and blob IDs under `crates/` at Fabric `f9ef9b4` and
the local Phase 2 checkpoint `c1cb525`
gave 71 identical, 32 modified, 18 new and zero removed Rust files.
Counts include tests and exclude manifests, glue and board firmware.
The [public base](upstream.md#source-history) already includes ZLOE and satellite routers. The radio-free host,
counter bounds and join handling touch the PHY, driver and security code.

An isolated Cargo project used six crates from that local checkpoint,
which already contained Fabric snapshot support. All 129 exported files
matched the local archive after the build. Directly re-exporting
the protocol failed on the coordinator reservation constant, snapshot
validation and APS sequence. A local wrapper extended the v1 codec with
the v2 sequence byte and supplied the constant and validation. The
[rotation module](../../crates/ziggurat-protocol/src/rotation.rs) and
[two-peer fixture](../../crates/ziggurat-server/src/rotation_test.rs)
ran unchanged. Both runs and a clean replay passed. This checks offline key transitions
only. The transmit allocators, network startup, radios and
Ethernet were outside the test.

Replay from the repository root with the private Phase 2 checkout, host
dependencies and local `build/overlay-fixture.tar.gz` (manifest, lock and
wrapper, SHA-256 `39b2dc27fd989ef12602b8d6a7fc77ca3b9f16aae5976e59d8820a0bb6987044`).
Logs are `build/overlay-check.LJK1bP/{baseline,test,repeat}.log`.

```sh
out=$(mktemp -d "$PWD/build/overlay.XXXXXX")
mkdir "$out/base"
tar -xzf build/overlay-fixture.tar.gz -C "$out"
git -C .cache/host-research/ziggurat-t3hk0d3 archive c1cb5255f66cc78a7696fbf418152bfaa251fe4a Cargo.toml Cargo.lock crates | tar -xf - -C "$out/base"
for path in crates/ziggurat-protocol/src/rotation.rs crates/ziggurat-server/src/rotation_test.rs crates/ziggurat-server/src/provision.rs; do
  git show "f9ef9b4:$path" > "$out/src/${path##*/}"
done
(cd "$out" && ZIGGURAT_GIT_VERSION=c1cb525 cargo test --offline --locked --lib)
```

## Offline integration checkpoint

2026-12-15, base `3fbb165` with the rotation, recovery, enrollment and
observer changes. Darwin arm64 with the versions above, pinned offline
caches and the [test prerequisites](../../tools/README.md#integration-tests).
From the repository root run

```sh
npm_config_offline=true sh tools/test-client.sh
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --workspace --all-targets --features linux-ap
sh tools/test-host.sh
sh tools/test-compat.sh
```

All four suites passed. The compatibility test ran the otherwise ignored
two-AP scenario. The observer completed both surveys and both simulated
children exchanged messages before and after the transfer. The C codec
rejected altered tags. Local logs are `build/panel-client.log` and
`build/combined-{standalone,host,compat}.log`. Client and compatibility
tests were repeated after the heartbeat gap fix. No radio or live PAN
participated. The [rotation fixture](rotation.md#authenticated-ap-reports)
runs separately from the handover scenario.

## Repository cleanup

2026-12-15, base `2137834`, changes `ee9edcf` and `922133d`. Tracked
files only, Darwin 27.2 arm64, [toolchains above](#environment) and
Python 3.15.2. Run the [offline suites](#offline-integration-checkpoint)
from the export root, then run

```sh
cargo test --offline --locked --manifest-path experiments/esp-public/Cargo.toml --workspace --lib
python3 -B -m unittest discover -s integrations/zigbee2mqtt/observer
FABRIC_IMPORTER="$PWD/coordinator/target/debug/fabric-coordinator" \
  FABRIC_PROVISIONER="$PWD/target/debug/zloe-provision" python3 -B tools/test_ap_registry.py -v
```

| Check | Result |
| --- | --- |
| Host and standalone | 380 root tests and 73 standalone workspace tests passed on the final runs. The host suite skips LAN mDNS discovery. |
| Interoperability | Both simulated APs delivered authenticated reports before and after transfer. Both unicasts got APS ACKs. The C codec rejected an altered tag. |
| Client and tools | 43 Node, 5 TLS, 2 observer and 14 registry tests passed. Pilot control refused a server without inventory support. |
| Embedded | 31 Rust tests passed. All three ESP profiles linked. The vendored radium and GNU stack warnings remain. |

**Intermittent failure.** The first standalone run hit `ApsAckTimeout`
on message 85 from a simulated router immediately after AP restart. The
unchanged suite passed on repeat. The following test passed three times
each on the base and candidate. The [cause remains open](linux-ap.md#what-passed).
Local logs are in `build/cleanup.iNZZ8I/` including `standalone{,-repeat}.log`
and `{baseline,candidate}-{1,2,3}.log`.

```sh
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --features linux-ap \
  --bin fabric-coordinator tests::router::durable_ap_restart -- --exact --nocapture
```

The [guest check](install.md) passed on isolated Linux amd64 using
prebuilt server binaries after the packaging change. Docker was stopped
for the subsequent inventory change. The final archive retained all 117
runtime packages and excluded all 27 development packages. With the
archive extracted, copy `{adapter.test,observe.test,fixture}.cjs` from
the client tests into its `build/zigbee2mqtt/` and run
`node --test adapter.test.cjs observe.test.cjs` there. All 42 passed on
Darwin. See `packaged-node.log`. No pilot services or radios were used.

For the [firmware builds](../../firmware/esp32-slzb/README.md#reproducible-build)
use ESP-IDF 5.5.6 at `880a203a` and Xtensa GCC 14.2.0 in separate exports.
The images predate the final comment edits. The regenerated C header
changed only in comments. Local logs use `build/fw-clean.{Mxkfjz,2JqsDz}/`.

```sh
unset FABRIC_OWNER_KEY CARGO_TARGET_DIR
export IDF_COMPONENT_MANAGER=0 CARGO_NET_OFFLINE=true
export ZIGGURAT_GIT_VERSION=path1 SOURCE_DATE_EPOCH=1797120000
sh firmware/esp32-slzb/build.sh "$profile"
```

| Profile | App bytes | SHA-256 |
| --- | ---: | --- |
| u-public | 1,229,744 | `5268c9a7b606f2cf0ef453dcb9e4d8f46932bd58f957ba23bdeebd0faf215520` |
| u | 1,183,472 | `3c03946eb57319fd92e087b2df32ad01bf541424f098739ccb53a1cc10dad393` |
| non-u | 1,140,528 | `7abb25c8e0d7dc35d2e8b9412f0e9b5c7a21f313ce8053ac15454413453eff38` |
