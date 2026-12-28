# Public Ziggurat on the SLZB-06Mg24U

**Compiled and linked, host simulation, 2026-12-15.** Fabric `118e1a2`
plus this change. The [ESP32-S3 application](../../experiments/esp-public/src/entry.rs)
links ESP-IDF, the [public driver](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-driver/src/ziggurat.rs#L345),
Embassy, OtLink and Fabric's authenticated Ethernet transport. Firmware
`u-public` initially required an enrolled router. The [physical update](#physical-update)
tested that migration. For a new unit see [fresh SLZB U](#fresh-slzb-u).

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
  change. The December 15 build lacked provisioning. Source links checked 2026-12-15.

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

## Physical update

**Observed on SLZB-06Mg24U, 2026-12-15 UTC.** Built Fabric `0fbf263`
with the toolchain above and the enrolled owner's public pin. Used
[the signed maintenance procedure](../../firmware/esp32-slzb/README.md#optional-signed-maintenance-on-u-boards)
with `sh firmware/esp32-slzb/build.sh u-public`. The 1,241,056-byte app
had SHA-256 `8f98f2f2ea8a6f96b4b8d9200b238a774b405155493287dd4d96b7aafc835383`.
The largest free PSRAM block before shutdown was 2,064,384 bytes.

After the [hub AP](linux-ap.md#physical-transfer) answered a neighbor
query, the owner client verified the [previous ELF](update.md#physical-ethernet-update),
stopped the router and sent one signed PUT at 19:57:37. At 19:58:47
an independent authenticated status read matched the new ELF. Running
and selected partitions both indicated OTA0 (`0x20000`, previously OTA1).
The router had one live peer, no startup block and NWK/APS reservations
of 56120/21504. Minimum free internal heap was 56,372 bytes.

The PUT response was incomplete during reboot. The client did not retry.
It verified the active image independently and recorded success at
20:00:29. The first sample showed five dropped transmissions. The
[transport counter](../../firmware/esp32-slzb/main/secure_zloe.c)
combines queue, encryption and socket failures. The cause is unknown.
By 20:02:51 TX/RX had risen from 6/3 to 56/46. Drops stayed at five.
Authentication failures, replay and malformed counts stayed at zero.

At 20:02:23 the guest read both neighbor tables in one survey (136 ms
SLZB, 315 ms hub). Two of the six devices sent frames after 19:58:47.
No leaves were recorded. The survey identified a next hop for only one
device, via the hub. An unknown route does not prove a failed delivery.
No endpoint commands were sent. Verify individual reads and sleepy
polls separately. The OT lock spans synchronous writes. NVS latency,
flash wear, power loss, recovery from write failures and independent
detection of state rollback remain open.

## Fresh SLZB U

**Host simulation and target link, 2026-12-28.** Fabric `f628772` plus this
change. New lab APs can start on `u-public` with the existing four-file
[kit](../radios.md#commission-one-fresh-ap). This removes one S3 firmware
transition. The MG24 still needs the matching IM48 U RCP. No board was
flashed, and the earlier physical pilot used snapshot migration.

The [NVS backend](../../firmware/esp32-slzb/main/durable_state.c) creates
a pending marker only when both the state namespace and transport key
are absent. A pending marker and empty slots let an interrupted setup
resume. An existing key alone, a consumed marker, invalid slots or a
leave cannot re-enable setup. This cannot detect erasure or rollback
of the whole flash. Never reuse an issued kit after erasure.

The [OT worker](../../experiments/esp-public/src/entry.rs) owns the radio.
During setup it answers GetHwAddress, checks the canonical Configure
payload against the hardware EUI and the provisioned peer and stages it
in memory. StartNetwork consumes the marker before committing FAP,
reopens the record through normal restore and replies with success only
after driver start. A reset between marker consumption and the first
valid record blocks startup. Check status after any uncertain reply.
The public driver keeps the existing shutdown flow after enrollment.

**Reproduction.** Darwin 27.3.0 arm64, Rust 1.100.1, Node 24.13.0,
ESP-IDF 5.5.6, Xtensa Rust [1.100.0.0](https://github.com/esp-rs/rust-build/releases/tag/v1.100.0.0)
(`860c29730`), Xtensa GCC 14.2.0, esptool 4.14.0. Use a clean source
tree with the [build environment](../../firmware/esp32-slzb/README.md#reproducible-build),
host Mbed TLS 3 and populated Cargo caches. Run at the root.

```sh
cargo build --locked --offline -p ziggurat-server --bin zloe-provision
cargo build --locked --offline --manifest-path coordinator/Cargo.toml --features linux-ap --bin fabric-coordinator
sh tools/test-slzb-kit.sh
sh firmware/esp32-slzb/test-host.sh
unset FABRIC_OWNER_KEY
export ZIGGURAT_GIT_VERSION=f628772-lab SOURCE_DATE_EPOCH=1797120000
. "$IDF_PATH/export.sh"
node firmware/esp32-slzb/tests/test-owner.cjs --build-public
sh firmware/esp32-slzb/build.sh u-public
python firmware/esp32-slzb/fresh-image.py
sh firmware/esp32-slzb/build.sh u
```

The [kit test](../../tools/test-slzb-kit.sh) used a disposable standalone
PAN and an asymmetric EUI to check byte order. It fed Configure and
StartNetwork to the Rust handler, with the coordinator and extended PAN
from the generated peer. The C fixture tested NVS independently. All
14 AP and 19 transport tests passed with both generated and fixture
inputs. The [registry suite](../../tools/README.md#integration-tests)
passed all 17 cases including Slot 2 after SLZB. These tests do not
exercise HTTP on the target, scheduling, power interruption or RF.

The disposable owner app passed signature and slot checks at 1,248,160
bytes. Never install it. The subsequent build omitted the owner pin.
The merge checked all 16 MiB against the four inputs and erased padding.
Observed SHA-256 values depend on the build environment.

| Local image | Bytes | SHA-256 |
| --- | ---: | --- |
| Public S3 application without owner | 1,236,848 | `a4c70fe9c69a990b0b4d8ba9d669b79a077e420cb3f736f3ec7fbf3ceef6df95` |
| Complete blank-state S3 | 16,777,216 | `a62f09bbbe103587efc51f0be30330ef9e9a4ab7430bcfbfd66214b76bb18be3` |
| Original U application | 1,184,128 | `3711d6b135da5b90c40717bb2afa25f49eea98bda99a942e72d41a8829faa6b6` |

## Candidate third-party MG24 RCP

2026-12-29, offline file check only. Our [U stager](../../firmware/silabs-rcp/stage-slzb-mg24-rcp.py)
uses the SDK OpenThread RCP sample with board-specific EUSART, clock
and [volatile NVM3](../../firmware/silabs-rcp/smhub-volatile-nvm.c).
The [ESP host](../../firmware/glue/ziggurat_glue.cpp) uses LinkRaw,
including the local receive, transmit and source-match operations.
A compatible radio does not have to implement the Fabric Ethernet
transport or Zigbee routing.

[Nerivec pre2](https://github.com/Nerivec/silabs-firmware-builder/releases/tag/v2026.6.2-pre2)
lists `smlight_slzb06Mg24u_openthread_rcp_2026.6.2_3.1.2_460800_hw_flow.gbl`.
The [IM48-U manifest](https://github.com/Nerivec/silabs-firmware-builder/blob/68c3126c346a759089b0357a3f0d2a7c5954da6d/manifests/smlight/smlight_slzb06Mg24u_openthread_rcp.yaml)
matches TX PA5, RX PA6, CTS PB1, RTS PB0 and CTUNE 140. Pre1 had
the opposite flow-control pins. The publisher specifies SLZB-OS 3.4.6
or later. Our host replaces that software.

On Darwin arm64, in a private directory, checked the release asset
with `shasum -a 256 "$file"` and
`commander gbl parse "$file" --app app.s37 --metadata metadata.bin`.
SHA-256 `62fd71025e6c39ed687d295872d7888803bcc36cc0703f091f4c272d4429f014`
matched GitHub. The GBL was 125,908 bytes. Metadata identified RCP
3.1.2 on SDK 2026.6.2 at 460800 with hardware flow control. The
[GBL and S-record readers](../../firmware/silabs-rcp/verify-slzb-mg24-rcp.py)
agreed on 125,664 bytes from 0x08006000 to 0x08024af0 exclusive.
Erase ends at 0x08026000. The metadata tag is outside our paired OTA
format. This candidate is unqualified. Runtime NVM use, Spinel,
source match, sleeping children and cold restart still need hardware
evidence. Do not distribute the binary or use it as a pilot update.
