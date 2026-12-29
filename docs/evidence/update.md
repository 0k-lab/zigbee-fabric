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

## Physical Ethernet update

2026-12-14 UTC, Darwin arm64. Used the U build and offline signer
above with `a7974e4`. The descriptor includes `-dirty` from concurrent
host changes. The firmware and its Rust inputs matched the commit.
Application 1,194,752 bytes, SHA-256
`52acf9fb8171ef77a5faf8c439da59cc9d7a17ba68f066d0cd3184e9a1e415d1`.

At 14:35:04 the owner-approved client confirmed closed admission and
the previous ELF, stopped the router, verified its challenge and sent
one signed PUT. The HTTP reply was incomplete during reboot. No retry.
Authenticated status at 14:36:31 showed the expected new ELF,
running and boot offsets both `0x420000` and a live peer. TX / RX
rose from 20 / 14 to 47 / 41 with no authentication or replay errors.
Five fresh state requests succeeded before the subsequent handover.

This verified one successful OTA0 to OTA1 update. Interrupted writes,
rollback and long-term flash health remain untested. Keep USB recovery
access. Never reuse the original OTA0-only recovery procedure after a
selector change.

## MG24 maintenance

**2026-12-28, target build and host simulation.** Fabric `ec7f412` plus
this change. The [paired U build](../../firmware/esp32-slzb/README.md#mg24-updates-on-an-enrolled-u)
fits the existing signed S3 update limit. It stages the verified GBL
inside that application. A separate signature authorizes use of the
embedded file. The ordinary S3 update never requests radio installation.
No new flash partition, radio download server or copy of PAN state is needed.

[Operation 3](../../firmware/esp32-slzb/sign.cjs) signs the same domain
and challenge as operations 1 and 2. Its 41-byte payload is one action
byte (1 install, 2 check, 3 retry), the eight-byte radio EUI in display
order and the 32-byte GBL SHA-256. The [handler](../../firmware/esp32-slzb/main/management.c)
requires a bearer token, matching active and selected U slots, and a
fresh signature. Normal installation also requires a stopped router in
its maintenance window. Recovery registers only challenge and radio routes.

The [boot worker](../../firmware/esp32-slzb/main/mg24.c) reads one
`zig-mgmt/mg24-v1` NVS blob. Before entering the loader, it checks the
current S3 ELF and embedded GBL digest, consumes the request and reads
back the interrupted state. A cold boot with an armed request enters
recovery without touching the loader. Only a software restart can begin
a transfer. No block retries on silence or cancellation. Explicit NAK
permits up to three total attempts per block. Loader acceptance requires
EOT ACK, the complete message and a matching menu. A hardware reset
then selects normal boot. Before Zigbee startup, the original radio EUI
and the expected Spinel build string must match. A separate signed check
also accepts the recorded previous version. A different EUI locks the
job. Failure to finish a check allows a separately signed retry of the
same GBL. Radio application flash has no second slot in this procedure.

**Evidence and limits.** On December 13 the physical U r1.73 RAM bridge
reached the Gecko 2.05.03 menu and read the Spinel version and EUI using
TX18, RX17, RTS14 and CTS15. The stock Ethernet bridge separately
transferred an application. The new [UART owner](../../firmware/esp32-slzb/main/mg24_uart.c)
has not performed a hardware transfer. The following sources were checked
on December 28.

- [Simplicity SDK 2025.6.3 UART menu and transfer states](https://github.com/SiliconLabs/simplicity_sdk/blob/842ee761bef215971efedffca91a029e6fd164e6/platform/bootloader/communication/xmodem-uart/btl_comm_xmodem_common.c#L244-L489).
  This is reference source. Check the exact startup banner, menu, ACKs,
  reset timing and interruption behavior of the installed loader.
- [ESP-IDF 5.5.6 Spinel port](https://github.com/espressif/esp-idf/blob/880a203ae603d08a94d06aa01e0d6761958e5e9e/components/openthread/src/port/esp_openthread_radio_spinel.cpp)
  `otPlatRadioGetVersionString` and `otPlatRadioGetIeeeEui64`, with
  [NCP version retrieval](https://github.com/espressif/openthread/blob/43cc05a9bcf780bd758bad53d897e2d88cf8cb75/src/lib/spinel/spinel_driver.cpp#L402)
  and [hardware address](https://github.com/espressif/openthread/blob/43cc05a9bcf780bd758bad53d897e2d88cf8cb75/src/lib/spinel/radio_spinel.cpp#L154).
  A matching string identifies a build, without proving all radio flash
  bytes or a functional RF path.

**Reproduce locally.** Darwin 27.3.0 arm64, Node 24.13.0, Python 3.15.2
for the package tests, ESP-IDF 5.5.6 with Python 3.9, Xtensa Rust
1.100.0.0, GCC 14.2.0. Use the [host library environment](monorepo.md#environment),
the [S3 prerequisites](esp-port.md#fresh-slzb-u) and a clean source tree
with the [IM48-U build products](../radios.md#prepare-the-mg24-application).
Retain the generated project makefile and UART config. Set `reviewed_sha256`
from the independently checked build. Run at the root.

```sh
unset FABRIC_OWNER_KEY FABRIC_MG24_SHA256
export ZIGGURAT_GIT_VERSION=ec7f412-lab SOURCE_DATE_EPOCH=1797120000
ap=firmware/esp32-slzb
sh "$ap/test-host.sh"
node "$ap/tests/test-owner.cjs"
python3 -B "$ap/tests/test_mg24_package.py"
. "$IDF_PATH/export.sh"
FABRIC_MG24_SHA256="$reviewed_sha256" node "$ap/tests/test-owner.cjs" --build-public
sh "$ap/build.sh" u-public
python "$ap/fresh-image.py"
```

The [package test](../../firmware/esp32-slzb/tests/test_mg24_package.py)
accepted the reviewed GBL and rejected seven changes covering digest,
part, baud, flow control, UART pin, CRC and incomplete S-record.
The [C fixture](../../firmware/esp32-slzb/tests/test_mg24.c) exercised
signed commands, altered fields, replay, packet numbering across wrap,
CRC, padding, NAK, CAN, wrong loader, missing ACK, aborted upload,
failed reset, failed NVS operations, unexpected EUI and interrupted
Spinel start. Both a synthetic 32,901-byte payload and the 123,164-byte
IM48-U GBL passed. The latter required 963 blocks. The ordinary rebuild
excluded the GBL, its digest, the radio endpoint, job key and owner pin.

| Observed input or application | Bytes | SHA-256 |
| --- | ---: | --- |
| IM48-U GBL | 123,164 | `84767ee648f41df191803e403dc060c7be286fc49d1d741221ad46ce192b4c51` |
| Paired U with disposable owner, never install | 1,375,376 | `0f381ef361f323a88a73783ae465338821e981baf521b22fc30e047c12da6e2b` |
| Ordinary U public driver without owner | 1,236,880 | `9ddb0861fa0bab969b5d6813236017d62d75d9a7fc350c143f36db29e9acf1c0` |

The model replaces NVS, GPIO and UART and calls the verifier directly.
It does not establish HTTP accessibility after a cut, actual flash
recovery, post-update RF delivery or protection against whole-flash
rollback. No live credentials, AP or network participated.

## Paired S3 update on an enrolled U

**Physically validated on December 28, 2026, UTC.** On one enrolled
SLZB-06Mg24U r1.73, a signed ESP32-S3 update installed the paired build
and exposed authenticated `GET /v1/radio`. The MG24 kept running its
December 2 application. The operator never submitted a radio job.

**Build.** Fabric `2062ac7`, Darwin 27.3.0 arm64 and the toolchain
[above](#mg24-maintenance). From a clean source tree with the reviewed
123,164-byte IM48-U GBL and its build records, use the enrolled owner's
public pin and the GBL digest in the table above.

```sh
export ZIGGURAT_GIT_VERSION=2062ac7 SOURCE_DATE_EPOCH=1797120000
export FABRIC_OWNER_KEY="$(node firmware/esp32-slzb/sign.cjs pin "$key")"
FABRIC_MG24_SHA256="$reviewed_sha256" sh firmware/esp32-slzb/build.sh u-public
```

The 1,375,408-byte application passed the owner pin, image checksum,
ELF and embedded GBL checks. The operator retained the binaries,
hashes and command logs privately. The board reported 2,064,384 bytes
of contiguous PSRAM before the [signed update](../../firmware/esp32-slzb/README.md#optional-signed-maintenance-on-u-boards).
Joining was closed. Shutdown and one signed `PUT /v1/update` started at
21:16:35. The HTTP response was incomplete. An independent status read
at 21:17:13 matched the new ELF and both running and selected slots
at OTA0 (`0x20000`). The previous application used OTA1. No retry.

The router resumed with the same peer and UART settings. The NWK and APS
reservation limits each advanced by 4,096. Authenticated TX and RX
advanced, with five initial TX drops and zero authentication, replay
or malformed packet errors. The radio endpoint matched the expected
ELF and GBL digests and reported `recovery=false` and `available`.
Both version strings identified OpenThread `2.7.3.0_GitHub-fb0446f53`
on EFR32. Only the build timestamps differed. This comparison cannot
establish binary equivalence or a need to replace the radio application.

**Day two of the [alpha observation](stability.md#alpha-observation-baseline).**
The interval between SLZB ingress records was 40.391 seconds
(21:16:30.280–21:17:10.671). It includes quiet time. The observer
counted 38 ingress records via SMHUB before deduplication and 13 ZCL
frames separately during that interval. Keep this planned interruption
in the raw totals. At 21:17:33 all 34 device IDs, friendly names and
availability states matched the 15:42 snapshot. At 21:17:48–49 both
APs answered a read-only `Mgmt_Lqi_req` through their own paths.
Each returned the first two of 19 neighbors in 78 ms (SLZB) and
270 ms (SMHUB). The next scheduled survey refreshed both tables at
21:20:34–35 in 449 ms and 876 ms respectively.

The MG24 loader, transfer, interruption recovery and first installation
on a fresh board remain separate hardware tests.

## Restart reply

**2026-12-29, source and host evidence.** On ESP-IDF 5.5.6
(`880a203ae603d08a94d06aa01e0d6761958e5e9e`, inspected December 28),
[`httpd_resp_send`](https://github.com/espressif/esp-idf/blob/880a203ae603d08a94d06aa01e0d6761958e5e9e/components/esp_http_server/src/httpd_txrx.c)
sends the headers and body separately. The default socket send can
succeed with data still queued. [`esp_restart`](https://github.com/espressif/esp-idf/blob/880a203ae603d08a94d06aa01e0d6761958e5e9e/components/esp_system/esp_system.c)
suspends scheduling. The previous handler called it immediately, even
on send failure. This is a plausible explanation for the two incomplete
December 28 replies. No packet trace establishes the exact cause.

After a committed S3 update, radio request or peer change, the HTTP task
now sets TCP_NODELAY and Connection close, sends the reply, half-closes
the socket and waits up to one second for peer EOF. The same restart
rule applies to an uncertain peer commit with HTTP 500. A send error,
disconnect, extra input or timeout cannot cancel the restart. EOF alone
cannot prove that the client read the body or the new app booted.

On Darwin 27.3 arm64 from the repository root, Node 24, C17, Mbed TLS
and the [firmware toolchain](../../.github/workflows/firmware.yml), with
both owner and radio inputs unset, ran

```sh
sh firmware/esp32-slzb/test-host.sh
node firmware/esp32-slzb/tests/test-owner.cjs --build-public
sh firmware/esp32-slzb/build.sh u-public
python tools/package-slzb-u.py
```

The TCP loopback test read a complete example response after 100 ms,
observed EOF, and exercised a silent peer, extra input and an invalid
descriptor. The disposable signed app passed the host verifier. The
separate fresh image passed layout checks. Neither was installed.
At the next authorized update **from a build containing this change**,
capture the response status, body and connection close. Independently
verify ELF, both offsets, peer, advancing counters and traffic after
boot. The first upload *to* such a build still uses the old HTTP handler.
Never retry solely because the connection closed early.

## Project signature rehearsal

2026-12-29, Darwin 27.3 arm64, based on `c812dce`. Node 24.13.0,
ESP-IDF 5.5.6 (`880a203ae603d08a94d06aa01e0d6761958e5e9e`),
Xtensa Rust 1.100.0.0, esptool 4.14.0 and the IDF Mbed TLS library
for host tests. Ran from a separate source tree with
`ZIGGURAT_GIT_VERSION=c812dce-lab` and `SOURCE_DATE_EPOCH=1797120000`.
The [firmware job](../../.github/workflows/firmware.yml) uses the same
sequence with its own disposable keys.

```sh
unset FABRIC_RELEASE_KEY FABRIC_RELEASE_BUILD FABRIC_OWNER_KEY FABRIC_MG24_SHA256
sh firmware/esp32-slzb/test-host.sh
node firmware/esp32-slzb/tests/test-owner.cjs --build-public
node firmware/esp32-slzb/tests/test-release.cjs --build-public
sh firmware/esp32-slzb/build.sh u-public
python tools/package-slzb-u.py
```

After each of the two signed builds, the plain packager also ran and
refused the configured key. The [release test](../../firmware/esp32-slzb/tests/test-release.cjs)
used a private temporary directory for the signed kit. It verified the
application inside the merged image and the two separate signatures.
The [host C verifier](../../firmware/esp32-slzb/tests/test_release.c)
accepted the signed Xtensa application as an update from a simulated
earlier build and rejected replay, expiry, other secrets, altered
challenge, altered signatures and changed bytes. A synthetic identical
build number was refused with both proofs valid. A wrong project
signature was refused with a valid install approval. The previous
owner-pinned update and failure tests passed separately.

The wire body is a 32-byte HMAC-SHA256 tag, 64-byte P1363 ECDSA P-256
signature and raw U app. The project signs the raw app using SHA-256.
The approval input is ASCII `ZigbeeFabric-Install-U-v1` without a NUL,
the 70-byte challenge above and SHA-256 of the app. The version is
`zbf-u-` followed by eight decimal digits in the IDF app descriptor.
The USB signature covers the complete 16 MiB file. Its trust anchor
must be obtained independently. These tests establish host interoperability
and target compilation only. No permanent keys, eFuses or physical APs
were involved. Test the serial credentials, NVS persistence, HTTP path,
power loss and post-boot traffic on a fresh isolated board before deployment.

## Read-only update confirmation

2026-12-29, Darwin 27.3 arm64, base `17df956` plus the
[confirmation helper](../../firmware/esp32-slzb/check-update.cjs).
Used the [same toolchain](#project-signature-rehearsal), fresh source
tree, disposable test keys, `ZIGGURAT_GIT_VERSION=17df956-lab` and
`SOURCE_DATE_EPOCH=1797120000`. From the repository root ran

```sh
unset FABRIC_RELEASE_KEY FABRIC_RELEASE_BUILD FABRIC_OWNER_KEY FABRIC_MG24_SHA256
sh firmware/esp32-slzb/test-host.sh
node firmware/esp32-slzb/tests/test-owner.cjs
node firmware/esp32-slzb/tests/test-release.cjs --build-public
```

Owner preflight accepted the matching pin and exact memory boundary,
and rejected another pin, a short buffer and the running image. The
release case used both a synthetic app and the 1,242,672-byte Xtensa app.
The C verifier accepted the authorized candidate. The temporary signed
kit included the helper. The test USB image SHA-256 was
`49ddf0e67f3fbbea79398f061c9967a581de583f959d1269ead4eb3378cf62f6`.
Rebuilding with a new ephemeral key changes the digest.

The [loopback server](../../firmware/esp32-slzb/tests/check-update.cjs)
saw only status GETs. A reset yielded no sample and a redirect was refused.
Simulated polls confirmed a target after a missing sample, the old image,
restore and two healthy samples. Wrong build, ELF, boot slot, coordinator,
regressing counters and one-way traffic failed confirmation. See the
[operator steps](../../firmware/esp32-slzb/README.md#confirm-an-s3-update-after-a-lost-reply).
This tests how to assess an ambiguous result. The new HTTP close behavior,
physical restart, radio traffic and endpoint state still need hardware evidence.
