# Signed SLZB application updates

2026-12-14, sources in `4fe1ebc`. Darwin 27.2 arm64, Node 24.13.0,
ESP-IDF 5.5.6 and its mbedTLS.

## Host checks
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

## USB installation

2026-12-14, Darwin 27.2 arm64. On the provisioned SLZB-06Mg24U,
the owner authorized one application replacement. Built `eb638ac` with
the owner's public pin following the U procedure above. The C verifier
accepted the signed app against a synthetic challenge. The ESP-IDF
partition table matched the installed layout.

| Application | Bytes | SHA-256 |
| --- | ---: | --- |
| Previous | 1,184,544 | `367f9e4d9581fae24c8b67e36008a77d080525daf58c93242315c6e4ef0bfe60` |
| Owner build | 1,194,592 | `83e1b89cae5bcef16971ef84581e80fc63ecbc6f04196ce3b696a65c66afc7e7` |

The private USB helper used Python 3.9 and [esptool 4.14.0](https://github.com/espressif/esptool/blob/v4.14.0/esptool/cmds.py)
(`write_flash`, checked 2026-12-14). It verified the backup and device
identity, existing slot, boot selector, management token and other regions.
Only the sector-padded OTA0 range `[0x20000, 0x144000)` was programmed.
Before reset, device MD5 matched the entire target slot and both untouched
ranges, including live NVS, the bootloader, OTA1 and selector.
An independent USB read matched every byte of the programmed range.

After reset the bootloader selected OTA0. A 60 s serial capture showed
one stack start, the expected ELF prefix `6df6d4ef8`, 16 MiB flash,
2 MiB PSRAM, UART1 at 460929 baud with RTS/CTS, management ready and
a durable snapshot commit. No new token or fatal reset was observed.
The MG24 application and coordinator were unchanged. This USB run
did not exercise Ethernet upload or peer replacement.

## Ethernet return

At 14:26 UTC the Ethernet MAC, running ELF hash and original bearer
token matched. Two authenticated `GET /v1/status` samples 10 seconds
apart showed one live peer, TX 26 → 27 and RX 12 → 13. The drop count
remained at four. Authentication, replay and malformed counts were zero.
The largest free PSRAM block was 2,064,384 bytes. An upload of this size
would need 1,194,656 bytes including its signature. No upload was attempted.

The observer recorded fresh switch and temperature/humidity reports.
At 14:28 UTC the AP and plug returned neighbor tables in 120 and
209 ms. The plug listed all four other devices. The ZB-DL01 failed to
return its own table within 10 s. The sweep was incomplete, so it
cannot establish current parents or full recovery. This request was
Mgmt_Lqi, distinct from the earlier OnOff configuration timeout.
At 14:28:56 UTC the observer received an OnOff cluster frame from
the LED controller, 36 seconds after the table timeout.

**Ethernet gate.** Verify allocation under load, watchdog behavior, NVS and
counter retention, inactive-slot boot and recovery from interruption.
Owner signatures do not establish version ordering, secure boot or
automatic rollback. Preserve a USB recovery path.
