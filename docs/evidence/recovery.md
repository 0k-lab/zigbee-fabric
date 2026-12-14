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
