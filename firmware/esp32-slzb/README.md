<!-- Modified for Zigbee Fabric by kricha in 2026. -->

# Autonomous SLZB-06Mg24U ESP32-S3 firmware

ESP-IDF 5.5.6 runs Zigbee, ZLOE, W5500 Ethernet, durable state and
management on the ESP32-S3. The EFR32MG24 runs an OpenThread RCP over
UART at 460800 8N1 with RTS/CTS. Choose a profile before building.

| Profile | Board | Use |
| --- | --- | --- |
| `u-public` | U | [Public driver](../../experiments/esp-public/) for a fresh lab router or one-way migration |
| `u` (default) | U | [Original stack](../../crates/ziggurat-ot/) for commissioning, coordinator or router |
| `non-u` | Classic ESP32, LAN8720, 115200 8N1 without flow control | Original stack, build checks only |

The [U release kit](../../docs/radios.md#download-the-s3-image) supplies the
full blank-state USB image. Check its signing profile before use. Install the
MG24 application first and use `u-public` directly on the S3. The
[first-boot tests](../../docs/evidence/esp-port.md#fresh-slzb-u) use
simulated storage.

**The [pilot migration](../../docs/evidence/esp-port.md#physical-update)
is one way.** On first boot `u-public` converts the enrolled snapshot to
`FAP`. The earlier `u` firmware cannot resume
the converted state. Never downgrade a migrated router.

## Reproducible build

Set `IDF_PATH` to ESP-IDF 5.5.6, `IDF_TOOLS_PATH` to its installed tools
and `ESP_RUST` to the Xtensa toolchain root. Use absolute paths.
Use the Python version used to install the IDF tools. The build uses the
offline Cargo cache in `CARGO_HOME` or `~/.cargo`. For a first build with
an empty cache use `CARGO_NET_OFFLINE=false sh firmware/esp32-slzb/build.sh u-public`
so Cargo can fetch the locked dependencies for the application and Rust
standard library. See the [Linux toolchain setup](../../.github/workflows/firmware.yml)
for pinned compiler downloads and checksums.

```sh
cargo fetch --locked --manifest-path crates/ziggurat-ot/Cargo.toml
cargo fetch --locked --manifest-path experiments/esp-public/Cargo.toml
sh firmware/esp32-slzb/test-host.sh
sh firmware/esp32-slzb/build.sh u-public
sh firmware/esp32-slzb/build.sh u
sh firmware/esp32-slzb/build.sh non-u
```

`build.sh` builds the Rust `no_std + alloc` static library for the selected
Xtensa target, stages the pinned ESP-IDF OpenThread component, links the
application, prints the IDF size report and hashes the flash inputs.

## U board and flash layout

- ESP32-S3R2: 16 MiB flash and 2 MiB quad PSRAM at 80 MHz.
- W5500: SPI2 MISO GPIO41, MOSI GPIO39, SCLK GPIO42, CS GPIO2, interrupt GPIO38
  and reset GPIO40.
- RCP: UART1 TX GPIO18, RX GPIO17, RTS GPIO14 and CTS GPIO15 at 460800 8N1. Measured on the delivered 06Mg24U r1.73. The published ESPHome TX and RX labels are reversed for this unit.
- Radio loader controls reserved by the board profile: active-low BSL GPIO16
  and reset GPIO21; normal firmware does not pulse them.
- 16 MiB candidate host layout: NVS at `0x9000`, OpenThread storage at
  `0x19000`, PHY init at `0x1f000`, app A at `0x20000`, app B at `0x420000`,
  OTA data at `0x820000`, and coredump at `0x822000`. Confirm fitted flash
  before writing.

The stock U firmware uses a different partition table, with no
`ot_storage`. Do not submit this image to the stock core OTA handler.
Retain a verified private whole-chip backup and a working USB recovery path.
The new data partitions must be initialized as part of an approved clean
installation. Writing only the split offsets can leave stock bytes in NVS.
Never restore old counter state under the same keys.

## Runtime invariants

- The public router checks its enrolled peer and counter reservations before
  starting. Its [replay journal](../../docs/evidence/esp-port.md#storage-and-radio)
  stores one counter per sender under a fixed network key.
- On the original stack, `StartNetwork` writes a snapshot with NWK and APS counters
  reserved 1,024 ahead. Runtime security/table changes trigger another two-slot
  NVS generation. A commit failure resets immediately. Restore never starts the
  radio until the next reservation is durable.
- Snapshot records carry magic, generation, length and CRC32. Restore and
  writes require [consistent alternating generations](../../docs/evidence/esp-recovery.md).
  This cannot detect rollback of both slots together.
- One static IPv4 peer on UDP 19790 uses the ZLS2 envelope with AES-256-GCM
  and the header as AAD. Each sender gets a separate derived key. The nonce
  is four zero bytes and a big-endian leased 64-bit counter. The receiver
  commits the high-water mark before delivery and treats every counter up
  to that mark as spent on reboot.
- There are at most 16 pending ACKs, 16 inbound backbone frames and 16
  outbound UDP or control frames per queue. Queue-full sends fail without
  blocking the radio owner.

## Management API

The HTTP service listens on port 80 after Ethernet start. Every endpoint needs
`Authorization: Bearer <64 lowercase hex characters>`. A random token is stored
in NVS and emitted once to the physical serial log as
`event=initial_management_token`; store it off-device. There is no default or
unauthenticated credential.

- `GET /v1/status`: role, start state, Spinel profile, heap metrics,
  authenticated-transport counters and peer health. Check `startup_block`
  first. A value other than JSON null blocks HTTP writes during restore
  or after a failure. See [startup diagnostics](../../docs/evidence/esp-recovery.md#startup-diagnostics)
  before interpreting `nwk_reserved_through` and `aps_reserved_through`.
- `POST /v1/control`: one existing Ziggurat binary request (maximum 512 bytes).
  The response is a stream of little-endian `u16 length` plus frame records,
  ending with the matching terminal response. A fresh public AP accepts
  [`GetHwAddress`, `Configure` and `StartNetwork`](../../experiments/esp-public/src/control.rs).
  After enrollment only `Shutdown` remains available on that endpoint.
  The original stack also supports diagnostics.

The following writes on `u-public` are available only during initial setup.
An existing key without a pending setup marker cannot open a new setup session.

- `PUT /v1/backbone-key`: a one-time 32-byte raw key. The key is committed to NVS
  before it becomes active.
- `PUT /v1/peer`: a 43-byte packed record: EUI-64[8], extended PAN[8], little
  endian NWK[2], coordinator byte, then the 24-byte C address record
  (IPv4-mapped IPv6[16], port 19790 u16 LE, two zero bytes, scope zero u32).
  Use `zloe-provision` to create fresh bench credentials. Configure the key
  before the peer and the peer before Configure and StartNetwork. On reboot
  allow durable restore to run without replaying these requests.

The API intentionally exposes no polished UI. NVS encryption, secure boot,
flash encryption, eFuse state, TLS termination and protected first-token
capture are hardware/provisioning acceptance items; bearer authentication does
not provide confidentiality on an untrusted management LAN.

## Project-signed U images

Experimental, fresh `u-public` only. See [ADR 0013](../../docs/adr/0013-release-signing.md).
Use one project P-256 key for the release line. Developers can substitute
their own pair. The private key stays outside the checkout, mode 0600,
on a trusted offline signing host. No permanent key ships in this tree.

### Maintainer

On the signing host derive the public pin once with
`node firmware/esp32-slzb/sign.cjs pin "$key"`. Publish it through a trusted
channel. In a clean checkout set `pin` to that public value. Choose the
next unused eight-digit build number for this key. Never reuse a number.
Run from the repository root in the build environment above.

```sh
unset FABRIC_OWNER_KEY FABRIC_MG24_SHA256
ap=firmware/esp32-slzb
dir="$ap/build-u-public"
FABRIC_RELEASE_KEY="$pin" FABRIC_RELEASE_BUILD=00000002 sh "$ap/build.sh" u-public
python "$ap/fresh-image.py"
```

Review the source, build provenance, board, flash layout and both binary
digests before signing. Transfer the exact application and fresh image to
the signing host. Use a new private output directory. Return only the
resulting OTA file and USB signature to the build machine.

```sh
node "$ap/release.cjs" sign "$key" "$dir/ziggurat_slzb_esp32s3_u.bin" "$dir/fresh-u-public.bin" "$out"
python tools/package-slzb-u.py --signed "$pin" "$out"
```

The second command runs on the build machine, re-merges the image,
verifies both signatures and the exact embedded app, then creates the
archive beside the signatures. Keep the key outside the output directory.
Only distribute the verified archive with an updated SHA256SUMS.
The normal CI draft still contains the unsigned lab kit. The production
signer is deliberately absent from CI.

### Operator

Obtain the trusted public pin and the verifier scripts from a separately
trusted source. From the extracted signed kit, use Node 24 with `verifier`
pointing to that trusted copy of `release.cjs` beside `sign.cjs`.

```sh
node "$verifier" verify "$pin" slzb-u.ota fresh-u-public.bin fresh-u-public.bin.sig
```

Record the printed target build and ELF. For a first USB install, follow
the [radio guide](../../docs/radios.md) and save the two first-boot console
values privately. Only the management token is an HTTP bearer. Save the
64 lowercase hex characters from `initial_update_secret` in a separate
file owned by the operator with mode 0600. Never send this file to the AP.

For an authorized OTA trial on a running **release-profile** AP, record
the known Ethernet MAC, current ELF and eight-digit build from
`GET /v1/status` under `release_update`. Verify the running and selected
offsets match, available PSRAM exceeds the OTA size plus 32 bytes and
USB recovery is available. Close admission. Follow the stopped-router
and challenge steps below. Use the current ELF, not the target ELF.

```sh
node "$verifier" approve "$pin" slzb-u.ota "$secret_file" "$challenge" "$mac" "$elf" "$build" "$request"
```

Submit only the resulting request to the authenticated `PUT /v1/update`
within the 60-second window. Check the new build, ELF, both slot offsets,
counter reservations and actual traffic after restart. Never retry an
ambiguous write blindly. The USB file erases the entire flash. Keep it
away from enrolled APs. This profile cannot update MG24 or rebind a peer.

### Confirm an S3 update after a lost reply

Use [check-update.cjs](check-update.cjs) from a trusted checkout with
`sign.cjs` and `release.cjs` alongside it. Signed kits also include these
scripts. The plain CI kit has no OTA route. This check targets one
enrolled U router and its single coordinator on a trusted, isolated
management LAN. HTTP exposes the bearer and cannot authenticate the AP.
Verify its private IPv4 address and MAC independently before use.

With Node 24, set `header` to an operator-owned mode 0600 file containing
the full management header shown [above](#management-api), and `record`
to a new private path. Use the trusted project pin and `image=slzb-u.ota`
for a release build. For an owner build use the owner public pin and raw
candidate application .bin. Owner checks cover the marker and image
checksum. The separate [owner signature](#optional-signed-maintenance-on-u-boards)
is still required.

Run this **before Shutdown** while the AP is healthy.

```sh
node "$ap/check-update.cjs" prepare "$pin" "$image" "$ip" "$header" "$record"
```

Keep the record private. It contains the AP status, address and image
digest. Compare the reported target with the intended build. Follow
the corresponding authorization procedure and attempt the approved
upload once. Even if the HTTP reply is lost, run the following with
the same files.

```sh
node "$ap/check-update.cjs" confirm "$pin" "$image" "$ip" "$header" "$record"
```

Both commands only read `GET /v1/status`. Confirmation polls for about
90 seconds. Exit 0 requires the target ELF and applicable build, both
offsets on the other slot, fresh NWK and APS reservations, the same live
coordinator and increasing authenticated traffic in both directions.
Check actual device state separately. A nonzero exit means the update
is unconfirmed. Inspect the AP and retain the record for another read.
The helper cannot upload, retry a write or roll back an AP.

## Optional signed maintenance on U boards

Boards running a build without the maintenance routes need a separately
approved USB installation first. Keep the private backup, recovery access
and the exact installed app file. The pilot bootloader does not
automatically revert an app that fails to start.

For an offline build, keep a dedicated P-256 private PEM outside the
checkout, mode 0600. From the repository root with Node 24 and the build
environment above, export only its **public** pin. This example targets
an enrolled U router using the public driver.

```sh
ap=firmware/esp32-slzb
export FABRIC_OWNER_KEY="$(node "$ap/sign.cjs" pin "$key")"
sh "$ap/build.sh" u-public
```

Omitting the pin excludes owner maintenance routes. Use a trusted
isolated Ethernet segment. The bearer token travels in clear text.
The [offline signer](sign.cjs) makes no network requests.

1. Before stopping a router, verify the Ethernet MAC, the running ELF
   digest in `owner_update` and enough contiguous PSRAM for the app plus
   64 bytes. Verify a recovery path. Keep admission closed.
2. Successful router Shutdown starts a 60-second window. An additional
   control command cancels it. Authenticated `GET /v1/challenge` returns
   70 binary bytes. Save them privately. Use the known 12 lowercase hex
   digits of the MAC and the original running app file for verification.
3. Sign **one** operation. Supply a new output path. For an update, use
   only the U application built with the same owner key. For a peer
   change, use the exact old 43-byte record and a new private IPv4.

```sh
node "$ap/sign.cjs" update "$key" "$challenge" "$mac" "$current" "$candidate" "$out"
node "$ap/sign.cjs" rebind "$key" "$challenge" "$mac" "$current" "$peer" "$out" "$ip"
```

4. In an approved hardware trial the signed binary is the body of
   authenticated `PUT /v1/update` or `PUT /v1/rebind`. Never retry a
   timed-out write blindly. The server requests connection close and
   [waits briefly for EOF](../../docs/evidence/update.md#restart-reply) before
   restart. A successful reply acknowledges only the request. Check the active slot, firmware, fresh
   authenticated traffic and device readback after restart. Under
   `owner_update`, `running_offset` and `boot_offset` must both match
   the intended partition address in bytes (zero means unknown). An aborted
   request can leave the router stopped. Keep the current NVS and
   network counters through recovery.

See [update evidence](../../docs/evidence/update.md) and
[peer change limits](../../docs/evidence/rebind.md).

## MG24 updates on an enrolled U

**Experimental.** The [paired S3 update and radio status](../../docs/evidence/update.md#paired-s3-update-on-an-enrolled-u)
worked on one enrolled U. MG24 transfer and recovery have only passed
host tests. Use an isolated U r1.73 with a known
IM48 radio, verified recovery access and stable power. Keep the existing
PAN, owner pin and counter state. Do not use a factory image for this.
Read [test limits](../../docs/evidence/update.md#mg24-maintenance)
and [distribution terms](../../docs/licenses.md#radio-distribution).

The normal S3 build carries no MG24 payload. For a private paired build,
prepare the [IM48-U GBL](../../docs/radios.md#build-the-radio-application-and-host)
and keep the generated project, release S-record and Commander round
trip in their documented locations. Review that build and its SHA-256
independently. Use the existing owner public pin and reviewed digest.

```sh
ap=firmware/esp32-slzb
export FABRIC_OWNER_KEY="$(node "$ap/sign.cjs" pin "$key")"
FABRIC_MG24_SHA256="$reviewed_sha256" sh "$ap/build.sh" u-public
```

1. Follow the [signed S3 procedure](#optional-signed-maintenance-on-u-boards)
   with just the resulting application. It includes the GBL. Confirm
   the new running ELF, selected slot and authenticated AP traffic.
   This step leaves the MG24 application untouched. Keep the new S3 app
   as `current` for subsequent signatures.
2. Read authenticated `GET /v1/radio`. Check `elf_sha256`, `gbl_sha256`,
   `running` and `target` against the build records. If `current` is
   reported as the state, stop. `available` means different build strings,
   which can differ by timestamp alone. Review compatibility and the
   reason for the update independently. Stop for `unsupported` or `locked`.
3. To authorize one radio installation, use the same Shutdown and fresh
   challenge flow as above. Use the physical radio EUI in display order
   (16 lowercase hex digits), the Ethernet MAC and the exact embedded GBL.
   Sign offline using a new output path.

```sh
gbl=build/slzb-mg24u-rcp/slzb-mg24u-rcp-im48.gbl
node "$ap/sign.cjs" radio "$key" "$challenge" "$mac" "$current" "$gbl" "$out" "$eui"
```

4. The resulting 105 bytes are the authenticated `PUT /v1/radio` body.
   Acceptance schedules a reboot. The boot worker owns UART1 exclusively
   during transfer. A lost HTTP reply leaves the result uncertain.
   Check `GET /v1/radio` after reboot. Require `current`, `recovery=false`,
   normal `/v1/status`, fresh authenticated traffic and actual device
   readback before declaring success.

### Interrupted radio update

On an interrupted transfer, Ethernet recovery serves only `GET /v1/radio`,
`GET /v1/challenge` and `PUT /v1/radio` with the existing bearer token.
There is no Zigbee stack in this mode. Each operation needs a new signed
challenge. Skip Shutdown only in this mode. Use the same command and
body format as above with the specified operation in place of `radio`.

| State | Action |
| --- | --- |
| `interrupted` | Use `radio-check` to reset the radio and try Spinel once without sending firmware. The exact previous or target version and original EUI allow normal startup. |
| `unconfirmed` | A check began but the AP could not confirm the radio. Diagnose power and serial logs. A new `radio-check` is safe for radio flash. Only after review can `radio-retry` authorize a complete transfer of the same GBL. |
| `locked` or no response | Stop. Inspect the serial console and recovery options. Do not erase NVS, restore old counters or blindly resend any request. |

A successful check of the previous version returns `available`. This is
recovery of the old application, not confirmation of the update. The
radio has no automatic rollback. USB recovery may still be necessary.

## Build evidence

The [verified U build](../../docs/evidence/monorepo.md) records the
toolchain and image hash. Check free heap, internal allocation limits
and task stack high-water marks under load before expanding a trial.
The status API exposes current and minimum free heap and the largest
internal block. The image size alone cannot establish runtime capacity.
