# Interrupted state updates

2026-12-14. Host tests on Darwin 27.2.0 arm64, Rust 1.100.1, Node 24.13.0.
Working tree based on `37cdd53` with the recovery and delivery changes.
Run from the repository root with the C and Node fixtures prepared by
[the host checks](../../tools/README.md#integration-tests).

```sh
export ZLS2_PEER="$PWD/build/path1-zls2-peer"
export PHASE3_NODE="$(command -v node)" PHASE3_CLIENT="$PWD/build/zigbee2mqtt/managed-client.cjs"
cargo test --locked --offline -p ziggurat-phy-zloe --lib psk:: -- --include-ignored --test-threads=1
cargo test --locked --offline -p ziggurat-server --bins -- --include-ignored --test-threads=1
```

All seven transport and 16 server tests passed. Local logs are
`build/recovery-psk.log` and `build/recovery-server.log`.

| Interruption or fault | Observed result |
| --- | --- |
| [Peer](../../crates/ziggurat-phy-zloe/src/psk.rs) write before replacing the HMAC floor | The old state remained usable after restart. A failed batch commit released no frames and disabled that session. |
| New floor with the previous state | Restart finished the authenticated `.next` update. The next transmission skipped the reserved range and the receiver rejected replay of a committed batch. |
| Missing state, truncated pending update, stale lease, changed sender, invalid tag or wrong AP | Restart refused the inconsistent pair. The single-peer loader also rejected a managed checkpoint. |
| [Coordinator](../../crates/ziggurat-server/src/satellite.rs) snapshot written before its floor | Restart reserved the next range. A stale temporary file from the same PID remained untouched. |
| Lower NWK or APS counter, or any truncated prefix of the [coordinator floor](../../crates/ziggurat-server/src/fabric.rs) | Startup validation and checkpoint writes both rejected the state. |

The previous peer write order left a mismatched pair after a failed floor
write. The new order syncs the staged state and directory first, then
publishes the floor and finally the state. This adds one directory sync
per managed commit. Queued receipts share a commit.

Tests reconstructed crash boundaries with private synthetic files. Power
loss on real storage remains unverified. Restoring the entire directory
can defeat local rollback checks. Preserve the directory intact, including
pending files, and follow [test PAN operations](../operations.md).

## Bounded coordinator restarts

2026-12-14, base `ceb3342` with these changes, same Darwin host. The
[server](../../crates/ziggurat-server/src/satellite.rs) now arms both
[allocator ceilings](hub-counters.md) before network startup. Periodic
renewals advance them only after the snapshot and managed floor are
durable. At the limit, allocation fails before encryption. The release
profile aborts on panic. Retain the current state and diagnose storage
failures instead of resetting counters.

The [coordinator reservation](../../crates/ziggurat-protocol/src/bridge.rs)
is 65,536 per 32-bit counter, down from 16,777,216. Starting from zero
with no traffic these permit 65,535 and 255 full reservations respectively.
The change preserves previously reserved values. The size of each counter
on disk remains four bytes in the snapshot. The separate text floor
contains the latest limits. Neither file stores a row per transmission.
The 8-bit APS duplicate sequence still has its own 32-value margin.

Each coordinator resume reserves a full range on **both** counters before
transmission. Periodic checkpoints slide those limits forward by actual
counter use. For example, starting from zero, after 100 NWK increments
and no APS increments a completed checkpoint holds 65,636 and 65,536.
On restart the next limits are 131,172 and 131,072. A service restart
uses a range even after a clean stop. Restarting only an AP or Zigbee2MQTT
does not restart the coordinator.

If either addition would overflow, startup refuses to transmit. The
65,535 figure is a theoretical number of allocations including initial
startup. [Changing the NWK key](rotation.md) cannot extend the APS
budget. Investigate smaller independent reservations with durable renewal
before exhaustion. Never reclaim an issued range under the same key.

While holding the owner lock, the managed server discards abandoned
snapshot and floor drafts only after a successful new checkpoint.
Tests covered the exact numeric PID and timestamp suffix, a lookalike,
a symlink and a pending transport file. An interrupted transport commit
may still require `.next`.

From the root, with the host exports above and [amd64 build tools](guest.md),
run the following commands.

```sh
cargo test --locked --offline -p ziggurat-server --bins --test handover -- --include-ignored --test-threads=1
cargo test --locked --offline -p ziggurat-zigbee --features counter-leases --lib frame_counter_lease
python3 -B tools/test_ap_registry.py
sh tools/build-linux.sh --amd64
sh tools/test-linux.sh --amd64 --pressure 2 64 4 4
sh integrations/systemd/stage.sh build/guest-recovery
```

22 server and handover tests, the allocator exhaustion test and three
registry tests passed. The rebuilt amd64 coordinator SHA-256 was
`fa755a83dfc749705294584211ac70dc8b99778f4bb80fbedb7ec4d706c21e74`.
The [two-CPU workload](load.md#guest-resource-limits) delivered 2,032/2,032
reports, 76 retries, zero exhausted budgets. Per-pass p95 was 22.44–62.41 ms.
Crash recovery through the final probe took 600 ms, including replay checks.

Run the [isolated package test](install.md) with `build/guest-recovery`
as the bundle. Payload SHA-256 was
`bc9a310ac04deccea8c3eaef8e3a82b8742bcef02fbaab75933154a5d8a1eabd`.
With OpenSSL 3.5.9, the [export](../operations.md#cold-coordinator-backup)
refused an active coordinator, mismatched floor, pending session and
existing destination. The test decrypted the final stopped state,
compared every archived file, rejected a damaged tag, fenced the original
test tree and started its replacement on loopback. Both counters advanced
by at least one reservation. No live guest or radio state participated.
This does not establish freshness of a historical backup.

Logs under `build/` are `recovery-{bounds,alloc,amd64,pressure}.log` and
`cold-{stage,smoke}.log`. See also [ESP storage](esp-recovery.md) and
[hub shutdown](hub-restart.md#interrupted-cleanup).

## AP restart limits

2026-12-14, base `f727fa7` with the extended test, Darwin 27.2 arm64,
Rust 1.100.1, locked dependencies, temporary synthetic state. Run from
the repository root.

```sh
cargo test --locked --offline -p ziggurat-server --bin ziggurat-ap -- --test-threads=1
```

The [Linux AP test](../../crates/ziggurat-server/src/bin/ziggurat-ap.rs)
passed normal restart and separate NWK and APS exhaustion cases. At
`2^32 - 1024` either counter blocked the next reservation before startup.
Both sealed limits survived unchanged. Log in `build/consumer-review/ap.log`.
The [shared router snapshot](../../crates/ziggurat-protocol/src/bridge.rs)
reserves 1,024 on each router, independent of the coordinator. That permits
4,194,303 full reservations from zero with no traffic. This is arithmetic,
not a measured lifetime.

The [embedded startup](../../crates/ziggurat-ncp-api/src/protocol.rs)
also requires a durable reservation. The [ESP periodic writer](../../crates/ziggurat-ot/src/lib.rs)
previously skipped a failed snapshot calculation. It now takes the same
reset path as a failed write. A reboot with exhausted counters cannot
resume Zigbee. The ESP still lacks the [Tokio allocator limits](hub-counters.md).
Test delayed writes, notify the operator early and retain a separate
recovery channel when Zigbee transmission is blocked.

Compile check on the same host with [ESP prerequisites](../../firmware/esp32-slzb/README.md#reproducible-build),
Xtensa Rust 1.100.0.0 (`860c29730`) and Apple Clang 21.0.0.

```sh
export RUSTC="$ESP_RUST/bin/rustc" RUSTDOC="$ESP_RUST/bin/rustdoc"
export IDF_TARGET=esp32s3 SLZB_BOARD_U=1 ZIGGURAT_RUST_TARGET=xtensa-esp32s3-none-elf
"$ESP_RUST/bin/cargo" build -Zbuild-std=core,alloc --offline --locked --release \
  --manifest-path crates/ziggurat-ot/Cargo.toml --target xtensa-esp32s3-none-elf --features esp-idf,zloe
sh firmware/esp32-slzb/test-host.sh
```

The static library built with SHA-256
`c1f0489f70831f1c8a95b00750d36ed709fa3a12ad6886a0ccd2e5bdc1c61ef9`.
The C storage fixture passed. Logs in `build/consumer-review/esp{,-state}.log`.
Neither check exercised a physical reset or installed firmware.

## Transferred backup verification

**Host simulation, 2026-12-15.** Fabric `3fbb165` plus these changes.
The [registry](../../tools/ap-registry.py) now shares one cold export
path with [verify-backup](../operations.md#verify-a-transferred-backup).
It holds the owner, configuration, inventory and existing AP directory
locks. The [Rust inspector](../../coordinator/src/store/transfer/inspect.rs)
checks the transfer, PAN, replay and session records. The verifier hashes
the same ciphertext it supplies to OpenSSL. It compares the complete tar
bytes only after successful decryption, without interpreting archive paths.

Darwin 27.2.0 arm64, Rust 1.100.1, Python 3.15.2, OpenSSL 4.1.1.
From the root with [both workspaces cached](../../tools/README.md#build-the-coordinator)
and OpenSSL on PATH, run

```sh
export ZIGGURAT_GIT_VERSION=path1 SOURCE_DATE_EPOCH=1797120000
cargo build --offline --locked -p ziggurat-server --bin zloe-provision
cargo build --offline --locked --manifest-path coordinator/Cargo.toml -p fabric-coordinator
export FABRIC_IMPORTER="$PWD/coordinator/target/debug/fabric-coordinator"
export FABRIC_PROVISIONER="$PWD/target/debug/zloe-provision"
python3 -B tools/test_ap_registry.py -v
```

All 14 [registry tests](../../tools/test_ap_registry.py) passed.
A synthetic drill verified the archive, fenced the source, restored
its records to another private temporary directory and repeated the
comparison. One AP remained enrolled, the revoked AP stayed reserved
and the NWK limit remained 69632. Separate tests rejected a changed
digest, damaged GCM tag even with a recomputed digest, exposed private
key, held peer lock and legacy candidate. A valid older archive failed
after a PAN lease change, AP revocation or peer receive-counter advance
alone. The first run compared a moved synthetic seal at its former
path. The corrected test compares its original bytes. Logs are
`build/current-recovery-initial.log` and `build/current-recovery.log`.

The drill used no sockets or real credentials. It did not start a
replacement coordinator. A trusted current reference and exclusive
ownership remain external requirements. A common rollback of the archive
and reference can still defeat this comparison.
