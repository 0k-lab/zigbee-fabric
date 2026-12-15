# Managed LAN transport

**Source-level verification, 2026-12-15.** Fabric `dd145a09b651` plus this
change, with the [public Ziggurat PHY at 86662bd](https://github.com/zigpy/ziggurat/tree/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-phy).
Only [new_managed_lan](../../crates/ziggurat-phy-zloe/src/lib.rs)
opts the standalone coordinator into LAN traffic. It binds one private
IPv4 address on UDP 19790. Discovery is disabled. Initial enrollment
and replacement enforce the same peer policy. APs need distinct private
addresses on that port. Both sides exclude last octets 0 and 255.

The [inventory reader](../../coordinator/src/lan.rs) checks the coordinator
EUI and IP, owner-only files, AP issuance records and unique transport keys.
Cold transfer also checks each present bundle's authenticated replay floor,
sender direction and remaining counter space. Active APs need prior traffic
in both directions. Pending writes block transfer. The caller must fence
the old process, hold ownership locks and verify PAN and key identity.
Ordinary restart leaves interrupted-write recovery to the
[locked transport session](../../crates/ziggurat-phy-zloe/src/psk.rs).
Rolling back an entire directory can still defeat local checks.

**Simulated runtime behavior.** macOS 27.2.1 arm64, Rust/Cargo 1.100.1,
Apple Clang 21.0.0, host Mbed TLS 3.6.7. From the repository root with
both Cargo lockfiles cached, `MBEDTLS_INCLUDE` and `MBEDCRYPTO_LIB` set
as in the [host checks](../../tools/README.md), run

```sh
mkdir -p build
cargo test --offline --locked --manifest-path coordinator/Cargo.toml -p fabric-transport
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --bin fabric-coordinator lan::
export ZIGGURAT_GIT_VERSION=path1 SOURCE_DATE_EPOCH=1797120000 ZLS2_PEER="$PWD/build/lan-zls2-peer"
sh firmware/esp32-slzb/tests/build-peer.sh "$ZLS2_PEER"
cargo test --offline --locked -p ziggurat-phy-zloe --lib -- --include-ignored
```

34 transport, 3 inventory and 33 pilot tests passed, including
`mixed_c_and_rust`. Tests selected the requested private bind address in
memory, opened a loopback socket, preserved the live binding on rejected
replacement and rejected stale, unspent and exhausted synthetic sessions.
No private LAN socket, physical AP or radio was exercised in this run.

## Linux rehearsal

**Simulated runtime behavior, 2026-12-15.** Same checkout and host as
above, cargo-zigbuild 0.24.1, Zig 0.17.1, Docker 29.8.2, emulated
linux/amd64. The [runner](../../tools/test-transfer.sh) pins Node
26.13.0 on Alpine. It uses an isolated network namespace with no external
interfaces. NET_ADMIN sets up three private IPv4 aliases on loopback.
The [fixture](../../tools/test-transfer.cjs) runs as the unprivileged
Node user with synthetic data in tmpfs.

From the repository root, cache both lockfiles, install the matching
musl target and stage the client with `sh tools/test-client.sh`. On the
Mac set `CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS` to
`--sysroot=<x86_64 Rust sysroot>` for the separately installed target.

```sh
sh tools/build-linux.sh --amd64
cargo-zigbuild build --manifest-path coordinator/Cargo.toml --offline --locked --release --target x86_64-unknown-linux-musl -p fabric-coordinator
sh tools/test-transfer.sh
```

- The updated pilot sealed on SIGTERM. Active, unsealed, corrupt and
  stale sources failed. A blocked first write after retirement stopped
  both owners. A stray snapshot could not reactivate the pilot. Retrying
  after removing the fault preserved both AP sessions byte for byte.
- Two independently keyed UDP peers exchanged authenticated ZLS2 traffic.
  The host rejected a wrong endpoint, a modified tag, a browser origin
  and an attempt to open pairing before Zigbee links existed. Closing
  still worked. Invalid inventory retained both peers. Removal and
  reinstatement changed the reported count from two to one and back.
- A group send completed at the host. After SIGKILL, both sessions
  advanced past their previous reservations. The reported NWK/APS
  counters advanced from 65538/65536 to 69634/69632. A repeated
  transfer and a second owner failed. See `build/fenced-transfer.log`.

These peers check transport and process behavior. The [mixed test](upstream.md#managed-clients)
covers actual Zigbee stacks in simulation. Physical Ethernet, RF, disk
power loss and the original pre-seal pilot were outside this first rehearsal.

## Physical transfer

**Hardware observation, 2026-12-15 UTC.** The [overlapping two-AP
pilot](stability.md) moved from `0990070` to the standalone host built
from the changes in `7ab84b7`. Same Debian 13.8 amd64 guest, channel 25,
Zigbee2MQTT 2.14.3, managed adapter, observer and AP firmware. The
[public driver](upstream.md) is pinned at `86662bd`. No AP or production
radio was reconfigured. A second disconnected rehearsal above added a
stop of the exact legacy executable before starting the sealing build.
It passed the interrupted conversion and forward restart checks.

| Linux binary | SHA-256 |
| --- | --- |
| Legacy | `ceb27484a7c1af55fdfa7de169110fc882cc70048800578922794ae3bfa31403` |
| Intermediate | `3cbcf87a1df7f912826f9f217d4aabb06f9e77df6993dba50fba2cb43f00edd1` |
| Standalone | `c4cf7fb27151ae30bace7d2e6cc0b4950308f7771963216c6da30970838c679a` |

With pairing closed, the operator stopped both clients at 15:52:07,
temporarily blocked only the two APs' UDP 19790 traffic and waited for
stable files across periodic writes. The snapshot, floors and transport
sessions were unchanged across the legacy stop. The intermediate server
started under the service user, reached readiness, then [sealed](final-sync.md)
on SIGTERM. Two cold archives passed AES-GCM round trips and tamper checks.
Both checkpoints are historical and cannot be replayed.

[Transfer](../../coordinator/README.md#lan-transfer-rehearsal) produced the
exact bytes of the in-memory conversion. The two session files matched
their pre-transfer contents. The temporary network rules were removed.
The new host bound the private IP and local WebSocket, retaining one
PAN, one TC, five device keys, eight address mappings, two replay floors
and all six device identities. NWK/APS reservations progressed from
184573952/184549396 to 184639489/184614932 to 184643585/184619028.
The legacy floor is frozen. Live counters reside in `pan.state`.

Zigbee2MQTT logged startup at 15:52:24, about 17 s after client shutdown.
The first survey completed for all six devices. ZCL OnOff reads took
95/142/216 ms for plug, Zbeacon and LED. MQTT GET returned both plugs,
both channels of the double switch, the single switch and LED in
88/164/1178/678/213/153 ms. These are reads, with no physical actuation.

The TS0201 sent temperature and humidity at 15:56:23.922 and
15:56:24.104. MQTT published both with matching timestamps. Its
observed parent was Zbeacon and its active next hop was the hub.
All six devices sent frames. Through 15:56:29 the observer recorded
no join, rejoin or leave. The three restarted services reported zero
automatic restarts. The rolling day still includes the previous build.

The same [20-round procedure](stability.md#coordinator-restart-and-normal-load)
returned [60/60 replies](standalone-reads.csv) with no duplicate matches.
SLZB, hub and SLZB remained the active next hops before and after.
Nearest-rank milliseconds for the two short runs are below.

| Read target | Previous p50 / p95 | Standalone p50 / p95 |
| --- | ---: | ---: |
| Plug | 100 / 127 | 89 / 105 |
| Zbeacon | 131 / 145 | 123 / 163 |
| LED | 151 / 200 | 216 / 288 |
| Combined | 131 / 191 | 123 / 249 |

The LED reads were slower in this sample. The trials ran a day apart
with overlapping coverage. They cannot isolate the effect of the driver.
Private run records under `public-7ab84b7` include the environment,
exact commands, guards, `result.log`, `probe.log`, `mqtt.log`, `parallel.log` and
`report.log`. Do not replay the site migration. Use the disconnected
rehearsal for reproduction.
