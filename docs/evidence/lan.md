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
power loss and the installed pre-seal pilot remain outside this rehearsal.
