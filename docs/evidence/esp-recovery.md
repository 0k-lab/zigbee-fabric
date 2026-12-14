# SLZB snapshot recovery

2026-12-14. Base `ceb3342` with this patch, Darwin 27.2 arm64, Apple
Clang 21.0.0. Host fault injection and one Xtensa object build only.

The [NVS reader](../../firmware/esp32-slzb/main/durable_state.c) previously
accepted generation B4 after A5 disappeared. The regression test failed
on the first `SIZE_MAX` assertion. ESP-IDF 5.5.6
[`nvs_get_blob`](https://github.com/espressif/esp-idf/blob/880a203ae603d08a94d06aa01e0d6761958e5e9e/components/nvs_flash/include/nvs.h#L450-L501)
reports a missing key as `ESP_ERR_NVS_NOT_FOUND` (checked 2026-12-14).
The same result can mean the slot has never been used.

The writer alternates A1, B2, A3 and so on. Both operations now accept
only an empty pair, A1 alone, or adjacent generations with odd A and even
B. Invalid pairs block reads and writes. The [ESP restore path](../../crates/ziggurat-ot/src/lib.rs)
treats `SIZE_MAX` as unreadable and blocks fresh provisioning on ZLOE.
[Network start](../../crates/ziggurat-ncp-api/src/protocol.rs) requires a
new reservation, so an exhausted generation also blocks restart.

From the repository root run `sh firmware/esp32-slzb/test-host.sh`.
The [fixture](../../firmware/esp32-slzb/tests/test_durable_state.c) passed
five valid generations, missing records, gaps, swapped and equal generations,
CRC damage, truncation and exhaustion. Output was
`SLZB alternating snapshots and invalid generation pairs OK`.

For the isolated ESP32-S3 compile, reuse the [U build](../../firmware/esp32-slzb/README.md#reproducible-build)
compilation database and installed Xtensa GCC 14.2.0. This ran without
touching the linked firmware.

```sh
python3 -IB - <<'PY'
import json, shlex, subprocess, tempfile, pathlib
db=pathlib.Path("firmware/esp32-slzb/build-u/compile_commands.json")
entry=next(item for item in json.loads(db.read_text()) if item["file"].endswith("/durable_state.c"))
cmd=shlex.split(entry["command"])
assert "-c" in cmd and cmd.count("-o")==1
with tempfile.TemporaryDirectory() as d:
 obj=pathlib.Path(d)/"state.o"
 cmd[cmd.index("-o")+1]=str(obj)
 subprocess.run(cmd,cwd=entry["directory"],check=True)
 print("ESP32-S3 durable_state.c object OK",obj.stat().st_size)
PY
```

**Limits.** The in-memory fixture models visible records after a fault.
Physical power loss remains untested. Loss of B2 leaving A1, disappearance
of both records and rollback to an older consistent pair cannot be identified
without independent evidence. This check does not cover transport state or
enforce [runtime counter ceilings](hub-counters.md) on ESP. No hardware changed.

## Startup diagnostics

2026-12-14, base `d691eb4` plus this change. Source review and host
tests on Darwin 27.2 arm64, Rust 1.100.1 and Apple Clang 21.0.0. The
[Ethernet service](../../firmware/esp32-slzb/main/esp_ziggurat_host.c)
starts before the OT worker attempts [restore](../../crates/ziggurat-ot/src/lib.rs).
The existing authenticated [status endpoint](../../firmware/esp32-slzb/main/management.c)
reports `startup_block`. HTTP writes return 403 during restore and after
any startup failure. The worker discards a partially configured stack.

| Value | Meaning |
| --- | --- |
| `null` | Restore finished or no record exists. Check `started` separately. |
| `restoring` | The boot check is pending. |
| `invalid_snapshot` | Storage was unreadable or the snapshot format was invalid. |
| `nwk_exhausted`, `aps_exhausted`, `nwk_aps_exhausted` | The next reservation cannot fit. Restore stops before configuring the stack. |
| `reservation_failed` | Startup could not persist the next reservation. |
| `restore_failed` | Another configuration, validation or network startup failure occurred. |

`nwk_reserved_through` and `aps_reserved_through` show the last decoded
or committed limits. Zero can mean that no record was decoded. These
diagnostics cannot establish freshness, replace credentials or re-enable
Zigbee. Ethernet, management token storage, ZLS2 and OT initialization
must still succeed. No physical reachability or power-loss test was run.

From the repository root, use the [U prerequisites](../../firmware/esp32-slzb/README.md#reproducible-build)
with Xtensa Rust 1.100.0.0 (`860c29730`). Local logs in `build/ap-recovery/`.

```sh
mkdir -p build/ap-recovery
rustc --edition 2021 --test crates/ziggurat-ot/src/recovery.rs -o build/ap-recovery/restore-test
build/ap-recovery/restore-test
sh firmware/esp32-slzb/test-host.sh
export RUSTC="$ESP_RUST/bin/rustc" RUSTDOC="$ESP_RUST/bin/rustdoc"
export IDF_TARGET=esp32s3 SLZB_BOARD_U=1 ZIGGURAT_RUST_TARGET=xtensa-esp32s3-none-elf
"$ESP_RUST/bin/cargo" build -Zbuild-std=core,alloc --offline --locked --release \
  --manifest-path crates/ziggurat-ot/Cargo.toml --target xtensa-esp32s3-none-elf --features esp-idf,zloe
```

The [host test](../../crates/ziggurat-ot/src/recovery.rs) passed the pending,
last valid reservation, separate and combined overflow, limit readout and
clear cases. C storage fixtures passed. Final static library SHA-256 with the rotation changes (build/rotation-esp.log) was
`f02948d6a2a699ee75e705d2bf2f550f45a41ca8f91e4f47fa55ac33b4977ae3`.
For the isolated C check above, select `/main/management.c`, remove any
`-DFABRIC_OWNER_KEY` argument, compile, then compile again with
`-DFABRIC_OWNER_KEY="dummy"` for conditional route compilation only.
Both objects built (66,268 and 88,824 bytes). No app was linked or flashed.
