# Signed SLZB application updates

2026-12-14, sources in `4fe1ebc`. Darwin 27.2 arm64, Node 24.13.0,
ESP-IDF 5.5.6 and its mbedTLS. Host tests and cross-builds only.
Use the [U build prerequisites](../../firmware/esp32-slzb/README.md)
and [host crypto library](monorepo.md#environment) from the repo root.

```sh
sh firmware/esp32-slzb/test-host.sh
node firmware/esp32-slzb/tests/test-owner.cjs
sh tools/test-host.sh
```

The [signer](../../firmware/esp32-slzb/sign.cjs) signs the ASCII domain
`ZigbeeFabric-SLZB-U-v1`, operation byte, challenge and payload with
P-256/SHA-256. The challenge contains the Ethernet MAC, 32 random bytes
and running ELF SHA-256. Operation 1 signs the little-endian u32 length
and SHA-256 of the candidate app. The wire body is the 64-byte P1363
signature followed by the app. [Rebind](rebind.md) uses operation 2.
The server consumes the challenge on verification. It expires after
60 seconds or when the stopped-router window closes.

The C verifier accepted both operations and rejected expired, altered,
replayed and cross-operation inputs. A mocked [OTA backend](../../firmware/esp32-slzb/tests/mock/esp_ota_ops.h)
exercised slot conflicts, partial writes, failed validation, read errors,
readback corruption and selector failure. The selector was requested
only after successful validation and readback. Compare [ESP-IDF OTA
operations](https://github.com/espressif/esp-idf/blob/880a203ae603d08a94d06aa01e0d6761958e5e9e/components/app_update/esp_ota_ops.c)
(`esp_ota_begin`, `esp_ota_end`, `esp_ota_set_boot_partition`, reviewed
2026-12-14). The host suite passed 367 Rust tests with LAN discovery
excluded. See `build/maintenance-final.log`.

Following the [signed build procedure](../../firmware/esp32-slzb/README.md#optional-signed-maintenance-on-u-boards)
with a disposable key, the C verifier accepted the offline signer's
output for the actual 1,194,608-byte U binary against a synthetic source
challenge. SHA-256 `6ab670f73ce3ebc8ce41ea85dfef8bbd83dcbe8f531e78a05fc908bbdac0df81`.
Rebuilding with the pin unset removed all three routes. Local logs
`build/maintenance-{u,off}.log`. The temporary key was discarded.

**Hardware gate.** No USB installation, upload or flash change occurred.
Confirm contiguous PSRAM, watchdog behavior, NVS and counter retention,
recovery from interruption and actual boot selection. The owner signature
authorizes an image. It does not establish version ordering, secure boot
or automatic rollback. Preserve a USB recovery path.
