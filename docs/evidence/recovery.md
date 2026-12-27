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

## Replay after process loss

**Host simulation, 2026-12-16.** Fabric `2429345` plus these changes,
Darwin 27.3.0 arm64, Rust 1.100.1, locked dependencies. The pinned
[driver](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-driver/src/zigbee_stack/nvram.rs#L284-L292)
writes the incoming APS counter in a link-key row indexed by peer
(checked 2026-12-16). The [store](../../coordinator/src/store.rs) checked
outgoing limits but accepted a lower receive floor for a retained key.
The new [test](../../coordinator/src/store/tests.rs) failed on that write
before the fix. After reopening with floor 12, writes of 11 and 0 now
fail without changing memory or disk. Equal values, another peer and
a replacement key pass. This covers adjacent writes for a retained key.
It cannot detect erasure followed by reinstallation of an old key.

Separately, four threads submitted four authenticated NWK frames each
for 64 synthetic senders through the storage ingress guard. The child
process killed itself with SIGKILL after all 256 positive decisions while
holding the owner lock. Concurrent arrivals can now share a
[durable write](load.md#grouped-replay-writes). A fresh process rejected all 256 replays and accepted
counter 5 from every sender. This exercises recovery after acknowledged
writes. It does not simulate a power cut during sync or measure AP capacity.

From the root with the [offline prerequisites](../../tools/README.md#integration-tests),
Node 24.13.0 and both Cargo caches populated, run

```sh
export ZIGGURAT_GIT_VERSION=path1 SOURCE_DATE_EPOCH=1797120000
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --features linux-ap --bin fabric-coordinator retained_link_key
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --features linux-ap --bin fabric-coordinator concurrent_replay_floors_survive_sigkill -- --nocapture
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --workspace --all-targets --features linux-ap
npm_config_offline=true sh tools/test-client.sh
sh tools/test-host.sh
sh tools/test-compat.sh
```

76 standalone workspace tests passed, with the ignored compatibility
test passing separately. The root suite passed 380 tests including six
distributed simulations. The client passed 43 Node and five TLS tests.
Both compatibility runs delivered reports and acknowledgements across
restart. Local logs are `build/recovery-{red,store,crash,standalone,client,host,compat}.log`.
Docker was unavailable during that run. The subsequent
[Linux load tests](load.md#standalone-coordinator-load) covered both hosts.

## Independent stopped state digest

**Host simulation, 2026-12-16.** Same revision and environment, Python
3.15.2 and OpenSSL 4.1.1. Repeat the [registry commands](#transferred-backup-verification)
above. All 15 tests passed (`build/recovery-registry-final.log`).

The [state-digest command](../operations.md#verify-a-transferred-backup)
hashes the same canonical tar bytes as the encrypted export under the
same locks, without writing an archive. A later stop can therefore
invalidate a previous backup even if no second export is made. A change
to the APS limit alone, a peer receive counter alone or revoking an AP
changed the digest. Pending writes and held locks prevented issuance.

Restoring both old directory and matching archive passed the original
comparison. Supplying either newer digest from the APS or revocation
trial rejected the same pair. This needs a trusted independent record
of the latest stop. It cannot detect rollback of that record too, or
activity after the stop. Neither the running coordinator nor its startup
path maintains this digest.

## Linux verification after the storage changes

**Host simulation, 2026-12-16.** Same source and [cross-builds](load.md#standalone-coordinator-load).
From the repository root run `sh tools/test-transfer.sh` and
`sh tools/test-linux.sh --amd64 1`. Both passed. The sealed transfer
kept two UDP peers, retained the inventory after an invalid reload and
advanced NWK/APS from 65538/65536 to 69634/69632 after SIGKILL. The
single-AP mixed handover also rejected replay and accepted a fresh
report. The updated macOS standalone suite passed 77 tests including
the [cold AP case](linux-ap.md#cold-ap-restart). Compatibility runs
separately as above.

All 15 registry checks passed on emulated Debian 13.8 amd64, Python
3.13.18 and OpenSSL 3.5.9. Set `image` to a Debian 13 image with Python
and OpenSSL. The cached test image ID was
`sha256:8ef65c52886998744e137335daac7b8c3be264654782b22b7d8aa59800537005`.

```sh
docker run --rm --platform linux/amd64 --network none --read-only --tmpfs /tmp:mode=1777 \
  --user 1000:1000 --cap-drop ALL --security-opt no-new-privileges \
  -v "$PWD/tools:/check:ro" \
  -v "$PWD/target/x86_64-unknown-linux-musl/release/zloe-provision:/bin/zloe-provision:ro" \
  -v "$PWD/coordinator/target/x86_64-unknown-linux-musl/release/fabric-coordinator:/bin/fabric-coordinator:ro" \
  -e FABRIC_IMPORTER=/bin/fabric-coordinator -e FABRIC_PROVISIONER=/bin/zloe-provision \
  "$image" python3 -IB /check/test_ap_registry.py -v
```

Local logs are `build/isolated-{transfer,old-handover,standalone,registry}.log`.
No guest, production PAN, live credentials or physical power switches participated.

## Directory lock lifetime

2026-12-16, Darwin 27.3.0 arm64, Rust 1.100.1, working tree on
`2429345`. A live [store](../../coordinator/src/store.rs) must exclude
other owners. On release, a copy of its file descriptor can keep an
advisory lock alive. The [regression](../../coordinator/src/store/tests.rs)
holds a duplicate across the first owner's drop. Reopening failed with
`WouldBlock` before the fix. Explicit unlock on drop permits the second
owner to open immediately. Contenders still fail while either owner is
live, even after closing the first owner's duplicate. No lock retry,
state format change or change to crash recovery.

From the root with the [cached toolchain](../../tools/README.md), use
the binary Cargo prints for the coordinator. Run the group before and
after the fix, retaining the output of each invocation.

```sh
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --features linux-ap \
  --bin fabric-coordinator store_releases_lock_even_with_a_duplicated_directory_handle
for trial in $(seq 1 50); do
  "$binary" store::tests --test-threads=10 >"$logs/$trial.log" 2>&1 || echo "failed $trial"
done
```

Before the fix, five of 50 runs failed on immediate reopen (3, 8, 17,
28, 38). Afterward all 50 runs of 16 tests passed. A temporary duplicate
during concurrent process creation could explain the intermittent
failures. The original descriptor lifetime was not traced. Local evidence
under `build/reliability-dec16/` includes `before-store`, `after-store`,
`{red,green}-lock.log` and `{store,green}-N.log`.
