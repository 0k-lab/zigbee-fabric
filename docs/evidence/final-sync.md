# Managed pilot stop before transfer

**Source-level verification, 2026-12-15.** Root workspace at `dd145a09b651`
plus this change. In [serve_fabric](../../crates/ziggurat-server/src/satellite.rs)
the task holding the exclusive `coordinator.conf` lock serializes periodic and
final writes. Each managed startup unlinks `coordinator.final` and syncs the
directory before opening APs. On SIGTERM or SIGINT it drops the listener,
[closes admission](../../crates/ziggurat-server/src/fabric.rs) for outstanding
unicast, groupcast, permit-join and AP reload work, then waits for
[ZigbeeStack::shutdown](../../crates/ziggurat-driver/src/zigbee_stack.rs).
[replace_peers](../../crates/ziggurat-phy-zloe/src/lib.rs) takes the registry
write lock, draining ZLS2 writes in `receive_managed` and `send_bound` and
revoking all in-memory bindings. The on-disk inventory remains unchanged.

The final [router_snapshot](../../crates/ziggurat-protocol/src/bridge.rs)
therefore reads stationary tables. After checking snapshot and floor durability,
the owner publishes the 32 raw SHA-256 bytes of `coordinator.snapshot` as
`coordinator.final` (0600, atomic rename, directory sync), logs
`Fabric final checkpoint durable` at info level and releases the owner lock.
Require a normal zero exit, fence restarts and verify the digest, identity,
counter floors and AP state under exclusive locks before transfer. A digest
alone cannot detect whole-directory rollback, authenticate a writer or prove
delivery of queued application traffic. Quiesce clients and pairing first.
A crash or failed stop requires recovery. Earlier pilot binaries including
`0990070` lack this contract and cannot certify a final checkpoint.

**Simulated runtime behavior.** macOS 27.2.1 arm64, Rust/Cargo 1.100.1,
Tokio 1.53.1, Node 24.13.0, offline dependencies from both lockfiles for
the root workspace and the [test client](../../tools/README.md). From the
repository root with the test client built and UDP 19790 free, run

```sh
export ZIGGURAT_GIT_VERSION=path1 SOURCE_DATE_EPOCH=1797120000
cargo test --offline --locked -p ziggurat-server --features ziggurat-phy-zloe/loopback-test
export PHASE3_NODE="$(command -v node)" PHASE3_CLIENT="$PWD/build/zigbee2mqtt/managed-client.cjs"
cargo test --offline --locked -p ziggurat-server --features ziggurat-phy-zloe/loopback-test --bin ziggurat -- --ignored satellite::tests::managed_node_client
```

23 passed and the separately enabled Node test passed. The
[process test](../../crates/ziggurat-server/tests/final_sync.rs) held a WebSocket
open across SIGTERM after a synthetic group command. The saved APS sequence
advanced by one. Both graceful signals produced matching floors and digests.
A subsequent startup removed the marker. SIGKILL and an invalid floor both
left no marker. The deliberate floor corruption produced
`coordinator identity mismatch or stale counter lease`. The test checks PAN
and AP lock availability before and after each stop. No physical AP, delivery
confirmation or power-loss durability test was involved.
