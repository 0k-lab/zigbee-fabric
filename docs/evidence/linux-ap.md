# Linux AP on public Ziggurat

**Simulated runtime behavior and target build, 2026-12-15.** Base
`9db058b` plus this change. The optional [AP role](../../coordinator/src/ap.rs)
runs the same unmodified [driver and Zigbee stack](https://github.com/zigpy/ziggurat/tree/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates)
as the standalone coordinator, in a separate process. Fabric retains its
[Spinel checks](hub-source-match.md), Ethernet transport and durable state.
No hardware changed.

## What passed

The [restart test](../../coordinator/src/tests/router.rs) uses a radio-free
Trust Center, authenticated UDP on loopback and a simulated radio link
from one AP to a joining router. The router obtained a unique link key.
All eight payloads (80–87) arrived with APS acknowledgements in both
directions across a planned AP restart. One run advanced the AP's NWK/APS
counters from (2, 0) to (4098, 4096). A separate sleepy child remained
in the AP table. Three further runs repeated all eight deliveries
(`build/ap-restart-{1,2,3}.log`). Only the full-function router exchanged application data.

Initially the first device message after restart (85) hit
`ApsAckTimeout` even though AP traffic succeeded. On clean shutdown
Fabric now saves direct routes to routers and the coordinator with a
measured outgoing cost of 1–7. The next load consumes the hints once.
Sleepy children still use the indirect queue. See upstream
[neighbor selection](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-zigbee/src/nwk/neighbors.rs#L139)
and [child persistence](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-driver/src/zigbee_stack/nvram.rs#L293).

**Source review, 2026-12-15.** The [Spinel decoder](../../crates/ziggurat-spinel/src/client.rs)
now parses the separate PSDU, PHY and vendor lengths from
[PackRadioFrame](https://github.com/SiliconLabs/simplicity_sdk/blob/842ee761bef215971efedffca91a029e6fd164e6/util/third_party/openthread/src/ncp/ncp_base_radio.cpp#L69-L126).
It discards reception errors at the PHY and forwards
[ACK frame pending](https://github.com/SiliconLabs/simplicity_sdk/blob/842ee761bef215971efedffca91a029e6fd164e6/util/third_party/openthread/src/lib/spinel/spinel.h#L894)
to the public driver. Mock tests cover reset, separate factory and AP
identities and power verification before receive. The SMHUB pilot
retained its radio's factory identity for the remote coordinator.

## Ownership

The [offline tests](../../coordinator/src/ap/tests.rs) use synthetic
stopped kits. `ap --check` locks and validates files without writing,
opening a socket or accessing a UART. `ap --adopt` is **one-way**.
After a verified clean stop with automatic restarts disabled, it creates
`router.upstream/pan.state` and retires `router.snapshot` as
`router.retired`. It retains the seal, peer session and replay floors.
An interrupted or ambiguous transfer blocks startup. Leave all records
in place for review. Never recreate the old snapshot. Rolling back an
entire directory still needs independent detection.

The new process requires the supervised Slot 2 UART and an explicit
private IPv4 address. Before any deployment, verify the supervisor,
clean shutdown, hardware identity, RF delivery, sleepy polls, write
latency and abrupt power loss separately. The test did not exercise
either physical AP or the [ESP candidate](esp-port.md).

## Reproduce

Darwin 27.2 arm64, Rust 1.100.1, Node 24.13.0, cargo-zigbuild 0.24.1,
Zig 0.17.1 and the RISC-V musl target. Use the [host prerequisites](../../tools/README.md#integration-tests)
and populate the offline caches for both workspaces. From the root run

```sh
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --workspace --all-targets --features linux-ap
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --features linux-ap --bin fabric-coordinator tests::router::durable_ap_restart -- --exact --nocapture
cargo-zigbuild build --offline --locked --release --target riscv64gc-unknown-linux-musl --manifest-path coordinator/Cargo.toml -p fabric-coordinator --features linux-ap
sh tools/test-host.sh
sh tools/test-compat.sh
```

72 standalone and 373 pilot host tests passed, excluding mDNS.
The separate compatibility run used the existing APs in simulation
on fresh and migrated PANs. The SLZB codec verified 116 and 115 packets
and rejected bad tags. Logs under `build/` include `ap-suite.log`,
`ap-pilot.log`, `ap-compat.log` and `ap-riscv.log`. RISC-V
`fabric-coordinator` SHA-256
`4640df8956cc147531c4c7388195286d3fc6f3e369c5ed134de2981391d0fca2`.
