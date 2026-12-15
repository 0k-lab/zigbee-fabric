# Public Ziggurat on the SLZB-06Mg24U

**Compiled and linked, host simulation, 2026-12-15.** Fabric `118e1a2`
plus this change. The [ESP32-S3 application](../../experiments/esp-public/src/entry.rs)
links ESP-IDF, the [public driver](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-driver/src/ziggurat.rs#L345),
Embassy, OtLink and Fabric's authenticated Ethernet transport. Firmware
`u-public` targets an enrolled router. The pilot still uses `u`.

## Storage and radio

- The OT worker checks the hardware EUI, single provisioned Trust Center,
  extended PAN, router role, keys, channel, −10 dBm and counter headroom.
  It waits for APS duplicates to expire before network start.
- **First boot changes state permanently.** The [store](../../experiments/esp-public/src/storage.rs)
  imports the pilot v1 snapshot into a CRC-protected `FAP` record in the
  [existing alternating slots](esp-recovery.md). It preserves sleepy children,
  reservations and replay floors. The previous firmware rejects this format.
  Never restore an older slot or counter backup. A remote leave removes
  network credentials and retains the NWK floor. Blank or invalid state
  blocks startup and leaves authenticated diagnostics available.
- The [transmit guard](../../coordinator/src/guard/limits.rs) checks NWK
  and APS counters before encryption. A failed runtime commit closes the
  guard and triggers the platform panic. The [receive check](../../coordinator/src/store/ingress.rs)
  authenticates secured NWK frames before [OtLink fan-out](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-phy-otlink/src/lib.rs)
  or an Ethernet data ACK. A delivered Ethernet sequence can be acknowledged
  again without redelivering the payload. MAC ACKs stay local. The radio
  callback carries [frame pending](https://github.com/espressif/openthread/blob/43cc05a9bcf780bd758bad53d897e2d88cf8cb75/src/lib/spinel/radio_spinel.cpp#L720).
- The [NVS journal](../../firmware/esp32-slzb/main/durable_state.c) uses
  one [u32 per sender](https://github.com/espressif/esp-idf/blob/880a203ae603d08a94d06aa01e0d6761958e5e9e/components/nvs_flash/include/nvs.h)
  under a fixed network key. A new sender also requires a snapshot update.
  Missing or regressed journal entries block recovery. No in-place key
  change or provisioning. Source links checked 2026-12-15.

## Reproduce offline

Darwin 27.2 arm64, Rust 1.100.1, Xtensa Rust 1.100.0-nightly
(`860c29730`), ESP-IDF 5.5.6 (`880a203`), Xtensa GCC 14.2.0 and
Node 24.13.0. Use the [ESP toolchain](../../firmware/esp32-slzb/README.md#reproducible-build),
[host mbedTLS and client prerequisites](../../tools/README.md#integration-tests)
and populated offline Cargo caches. From the repository root run

```sh
unset FABRIC_OWNER_KEY
cargo test --offline --locked --manifest-path experiments/esp-public/Cargo.toml --workspace --lib
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --workspace --all-targets --features linux-ap
sh tools/test-host.sh
sh tools/test-compat.sh
node firmware/esp32-slzb/tests/test-owner.cjs --build-public
sh firmware/esp32-slzb/build.sh u-public
sh firmware/esp32-slzb/build.sh u
```

The owner test rebuilds `build-u-public` with a disposable pin. Never
install that image. The following build removes owner maintenance.
The [test](../../firmware/esp32-slzb/tests/test-owner.cjs) signed the
full app against a synthetic source challenge. The C verifier accepted
it once and rejected reuse. Size optimization, static library LTO and
disabling unused release tracing reduced the owner build from 1,567,184
to 1,241,056 bytes, leaving 331,808 bytes under the existing OTA limit.
Partition layout and verifier limits stayed unchanged.

31 ESP and core, 72 Linux and 373 pilot Rust tests passed, excluding
mDNS. The separate compatibility run verified 126 and 106 packets
on fresh and migrated PANs using simulated pilot APs. Both rejected bad
tags. [Storage tests](../../experiments/esp-public/src/storage/tests.rs)
covered interrupted migration, wrong peer, corrupt state, actual encrypted
NWK frames, failed commits, reopens and remote leave. The C fixture checked
each EUI bit and read and commit failures. Existing radium warnings and
a GNU stack note remain. Logs are in `build/s3-*.log`.

| U application | Bytes | Observed SHA-256 |
| --- | ---: | --- |
| Public, disposable pin | 1,241,056 | `0093593a97719cc4d7719465fec09fa500110200febc512da81c4d363fcb9684` |
| Public, no owner | 1,229,664 | `57c1d03f52d07957d08490bfd579c09e7b01bd7e7fb8a292d85e07a4295bcd88` |
| Pilot, no owner | 1,182,080 | `0a3b6bef72b1bf16091c017c11ef8d1f16858b0d1f562b5a0f33d43bd529e996` |

## Physical gate

No device was updated. The signed test used a synthetic sender and the
host verifier. It cannot prove a boot, a free contiguous OTA buffer or
delivery over RF. On an approved isolated board verify the owner pin,
forward recovery with the new format, available heap and task stacks,
sleepy polls, first traffic after restart, NVS latency and flash wear.
The OT lock spans synchronous writes. Check recovery from failed writes
and power loss without a restart loop. A full flash rollback or a journal
rollback newer than the last snapshot still needs independent detection.
