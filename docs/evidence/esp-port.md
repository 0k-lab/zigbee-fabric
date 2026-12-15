# Public Ziggurat on the SLZB host

**Target compilation and host tests, 2026-12-15.** Fabric `9db058b` with
this change. The [ESP32-S3 probe](../../experiments/esp-public/src/lib.rs)
builds Fabric's ZLOE wrapper with the unmodified [public driver, Embassy
runtime and OtLink PHY at 86662bd](https://github.com/zigpy/ziggurat/tree/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates).
The [radio check](../../experiments/esp-public/check-glue.py) links the
Rust library and ESP32-S3 C++ glue into a relocatable object. SDK and
startup references stay unresolved. The installed firmware is unchanged.

[Public RX](../../crates/ziggurat-ot/src/zloe/public_rx.rs) gives each
subscriber a copy. With no readers or a full queue, reject data before
deduplication and acknowledgement. Ethernet frames carry no RF ACK.
The existing firmware retains its single-reader queue.

[LinkOps](../../crates/ziggurat-ot/src/link_ops.rs) uses the hardware
EUI. The [C++ glue](../../firmware/glue/ziggurat_glue.cpp) compiled with
`ZIGGURAT_PUBLIC_PHY` calls a distinct RX symbol carrying
`mAckedWithFramePending` from [ESP-IDF's OpenThread Spinel decoder](https://github.com/espressif/openthread/blob/43cc05a9bcf780bd758bad53d897e2d88cf8cb75/src/lib/spinel/radio_spinel.cpp#L720).
Both sides reject power settings other than −10 dBm. Configuration sets
this before receive. The [shared importer](../../coordinator/src/store/router_rows.rs)
requires and restores `TxPower(-10)`. The driver’s default of +8 dBm
would be rejected.

`import_v1` checks a bounded, canonical AP payload against the expected
radio identity. It takes the Trust Center identity from the caller and
returns driver rows and separate per-sender NWK replay counters. The
host test preserved NWK/APS reservations of 8000/4000 and receive
counter 123. It rejected a wrong radio, a colliding Trust Center and
trailing data. This operates in memory with synthetic inputs.

## What still blocks deployment

Source review on 2026-12-15 at the revision above.

- The upstream `ziggurat-ot` ESP target uses RISC-V critical sections.
  Keep the [S3 FreeRTOS critical section](../../crates/ziggurat-ot/src/lib.rs)
  and the existing [Xtensa radium fix](../licenses.md). Link the complete
  S3 runtime and verify frame-pending on the MG24 with sleepy clients.
- Upstream `ziggurat_main` uses `VirtualNvram`, which relies on a client
  to supply state on each start. Supply a durable `Nvram` instead. Verify
  [alternating NVS generations](esp-recovery.md), peer binding and v1
  router import including children and both counter reservations. The
  public `PersistedKey` set lacks per-sender NWK replay floors. Preserve
  them separately and reject stale frames across restarts. Never start
  transmission after a failed commit. Recovery and RF behavior remain
  untested with the public ESP stack.

## Reproduce

Darwin 27.2 arm64, Rust 1.100.1, Xtensa Rust 1.100.0-nightly
(`860c29730`) with Rust sources, ESP-IDF 5.5.6 (`880a203`), Xtensa GCC
14.2.0. Use the [ESP build environment](../../firmware/esp32-slzb/README.md#reproducible-build)
and a populated offline Cargo cache. From the repository root run

```sh
manifest=experiments/esp-public/Cargo.toml
cargo test --offline --locked --manifest-path "$manifest" --workspace --lib
RUSTC="$ESP_RUST/bin/rustc" RUSTDOC="$ESP_RUST/bin/rustdoc" \
  "$ESP_RUST/bin/cargo" build -Zbuild-std=core,alloc --locked --offline --release \
  --manifest-path "$manifest" --target xtensa-esp32s3-none-elf
unset FABRIC_OWNER_KEY
sh firmware/esp32-slzb/build.sh u
python3 -IB experiments/esp-public/check-glue.py
```

19 core tests plus four fan-out, power, RX size and import tests passed. The public
object resolved the radio callbacks, configuration, power and hardware EUI
symbols. Only the legacy U application linked as firmware. Builds reported
existing radium warnings and missing GNU stack notes for `glue.o` and
`libc_a-wctomb_r.o`. Local logs include `build/ap-esp-tests.log`,
`build/ap-esp-cross.log` and `build/esp-port/pilot.log`.
Observed SHA-256

- `libesp_public.rlib` — `9c0192a70b3505c11207b74fb35bf058211f1146ba58bd7545ade7ecae7da0fe`
- `ziggurat_slzb_esp32s3_u.bin` — `69d1e933ab3ad1b35e08e85bd6f72f397c8271d4830aa586631ff70437e2144f`
