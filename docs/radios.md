# Preparing a lab radio

[Back to the host guide](quick-start.md) · [Hardware evidence](hardware.md)

**Experimental, for spare hardware.** Read the whole sequence before
writing anything. Docker installs the host software. Each AP needs two
compatible processors, its own durable state and an authenticated link.
The Linux archive contains no vendor radio images, USB loader or universal
installer. If you only want to explore the host, leave the AP unplugged.

**Recommended first setup.** Use one spare standalone SLZB-06Mg24U.
For a second zone, use another standalone unit. Each can be prepared
and recovered separately while the working SMHUB stays untouched.

## SLZB-06Mg24U

The reference board is a **U r1.73** with ESP32-S3R2, W5500, 16 MiB flash,
2 MiB PSRAM and EFR32MG24A020F1024IM48. Check the fitted part, pinout,
loader requirements and memory before selecting a profile. The non-U
board uses a different host, Ethernet controller and UART.

Have stable power, USB data access, a private serial console, an isolated
management segment and a recovery route for **each** processor. Record
the radio EUI, Ethernet MAC, versions, partition map and security settings.
Keep a matching, verified stock MG24 application and a private S3 backup.
Read back the full S3 twice with the board in its documented USB download
mode, using the verified port and esptool 4.14.0. Compare both reads
before proceeding. Keep originals offline. The S3 image excludes the MG24.
Respect vendor loader, signature and flash-encryption restrictions.
Stop if you cannot verify identity or recovery.

```sh
umask 077
python -m esptool --chip esp32s3 --port "$PORT" flash_id
python -m esptool --chip esp32s3 --port "$PORT" read_flash 0 0x1000000 "$PRIVATE/stock-a.bin"
python -m esptool --chip esp32s3 --port "$PORT" read_flash 0 0x1000000 "$PRIVATE/stock-b.bin"
cmp "$PRIVATE/stock-a.bin" "$PRIVATE/stock-b.bin"
```

### Download the S3 image

For a fresh U r1.73, download `zigbee-fabric-slzb-06mg24u.tar.gz` and
`SHA256SUMS` from the same [alpha release](https://github.com/0k-lab/zigbee-fabric/releases).
Check the trusted manifest before extracting into a new private directory.

```sh
umask 077
kit=zigbee-fabric-slzb-06mg24u
grep "  $kit.tar.gz$" SHA256SUMS | sha256sum -c -
tar -xzf "$kit.tar.gz"
cd "$kit"
```

**Full erase.** The included `fresh-u-public.bin` replaces all 16 MiB
of the S3. Use it only for first installation over USB. Choose the
signing profile before commissioning. No kit includes MG24 firmware.

- Standard lab kit from the draft workflow. No signed maintenance.
- Experimental [project-signed kit](../firmware/esp32-slzb/README.md#project-signed-u-images).
  Verify the USB signature and `slzb-u.ota` with a separately trusted
  public pin and verifier before use. If a signed kit was expected,
  stop on missing files or failed verification.
- For private pilot OTA and peer changes, [build with your own public pin](../firmware/esp32-slzb/README.md#optional-signed-maintenance-on-u-boards).
  Never put a private key in a release.

### Prepare the MG24 application

The kit includes the recipe. The [Silicon Labs terms](https://www.silabs.com/about-us/legal/master-software-license-agreement)
restrict distribution of part of the linked application. Obtain Simplicity
SDK 2025.6.3, SLC with the SDK configured, Python 3, Make, Arm GNU
Toolchain 12.2.Rel1 and Simplicity Commander from their providers.
Set `SISDK` and `ARM_GCC_DIR` to absolute paths and put `slc` and
`commander` on PATH. In a clean extracted kit run

```sh
sh mg24/build-im48-u.sh
```

From a source checkout use `sh firmware/silabs-rcp/build-im48-u.sh` instead.
The script never opens a serial port. Use
`build/slzb-mg24u-rcp/slzb-mg24u-rcp-im48.gbl` only after a successful
exit and the final `im48-u` verification line with a SHA-256 digest.
The verifier checks EUSART0 pin assignments, 460800 baud, RTS/CTS, GBL
CRC, application tags, decoded bytes and erase range. SLC may warn
about an unconfigured EUSART in the generic header. The board settings
must be present in the generated Makefile definitions.

Check the application-only GBL against the target loader. Verify identical
decoded S-record bytes and ensure the application starts at 0x08006000,
with erase blocks ending at or below 0x080F4000. Preserve bootloader and
radio NVM. See the [GBL checks](../firmware/silabs-rcp/verify-slzb-mg24-rcp.py).
Generation requires a configured SLC environment including the SDK tools
and Python. Stop if any board setting or linker check fails.

### Optional S3 source build

Skip this section when using the supplied USB image. Otherwise set up [ESP-IDF 5.5.6 and Xtensa Rust](../firmware/esp32-slzb/README.md#reproducible-build),
including the matching IDF Python environment, Rust sources and offline
Cargo dependencies. To enable signed updates later, generate a private
owner key outside the checkout and [set its public pin](../firmware/esp32-slzb/README.md#optional-signed-maintenance-on-u-boards)
**before** building the first image. Omitting the pin excludes owner OTA.

```sh
. "$IDF_PATH/export.sh"
# The first build may download locked Rust dependencies.
CARGO_NET_OFFLINE=false sh firmware/esp32-slzb/build.sh u-public
python firmware/esp32-slzb/fresh-image.py
```

The [merge tool](../firmware/esp32-slzb/fresh-image.py) compares the full
16 MiB against the four inputs and erased space and prints SHA-256.
Use only the output from a successful run. It never connects to the board.
Verify the generated layout against the [board profile](../firmware/esp32-slzb/README.md#u-board-and-flash-layout).
The fresh image has bootloader at 0, partition table at 0x8000, blank
0x9000–0x1ffff, application at 0x20000 and OTA selector at 0x820000.
Writing just the application on a stock S3 leaves incompatible data.

### Install in this order

1. **MG24 first.** With the stock S3 still providing the radio transport,
   use its supported Gecko loader path for the application-only U GBL.
   The lab transfer used the Gecko serial loader with XMODEM CRC at
   115200 8N1 without flow control. Validate the target and loader response.
   On rejection stop and check the stock radio. The new application uses
   Spinel at 460800 8N1 with RTS/CTS. The old host may no longer see it.
2. **S3 over USB.** Only on a verified, backed-up, uncommissioned spare,
   select the ESP32-S3 USB download port. In esptool 4.14.0 write the
   complete `fresh-u-public.bin` from the kit (or your own
   `firmware/esp32-slzb/build-u-public/` output) at offset 0 and verify by readback
   before allowing normal boot. This replaces the entire host flash.
   Keep the chip in loader mode until the console is ready. Never send
   the merged file to stock OTA or use it on an enrolled AP.
3. **First boot.** Start a private 115200 serial capture before reset.
   Store `event=initial_management_token` securely. For project-signed
   kits also save `event=initial_update_secret` privately. Keep this
   secret separate from the HTTP bearer. Verify W5500 DHCP
   and the reserved IP against the MAC. Check UART1 TX18, RX17, RTS14,
   CTS15 and the [status endpoint](../firmware/esp32-slzb/README.md#management-api).
   On a Spinel timeout, failed storage check or missing token, stop here.

### Identify the radio

Only use the isolated management LAN. HTTP on port 80 sends credentials
in clear text. Store a single `Authorization: Bearer <token>` header
in a private file with mode 0600. Use the reserved AP IP as `AP_IP`.
The following queries do not configure the AP.

```sh
url="http://$AP_IP/v1"
curl -fsS --noproxy '*' -H "@$PRIVATE/header" "$url/status"
printf '\002\014\000' | curl -fsS --noproxy '*' -H "@$PRIVATE/header" \
  -H 'Content-Type: application/octet-stream' --data-binary @- "$url/control" |
  python3 -c 'import sys; b=sys.stdin.buffer.read(); assert len(b)==14 and b[:6]==bytes.fromhex("0c00020d0000"); print(b[6:][::-1].hex())'
```

Expect unconfigured, stopped, no startup block, no peers and hardware
flow control. Compare the returned EUI with the original radio inventory.
Use it as `--router-eui` when [creating the PAN](quick-start.md#3-create-the-pan-once).
The Ethernet MAC identifies a different chip.

### Commission one fresh AP

The first host initialization issues a private kit under
`docker/state/pan/<router-eui>/` or `/var/lib/ziggurat/<router-eui>/`
on Debian. Verify the Linux coordinator is ready, and check that the kit
matches the intended EUI, channel, short address and coordinator IP.
Keep `linux.state` on Linux. Send the four raw files **one at a time**
to `u-public` over the isolated link. Use the same protected
header and `Content-Type: application/octet-stream`. Require HTTP 200
and the indicated body at each step. Record each attempt privately.
Stop on any mismatch or uncertain response. Never automate a retry.

| Order | Method and path | Raw request body | Required reply |
| --- | --- | --- | --- |
| 1 | PUT /v1/backbone-key | `backbone.key`, 32 bytes | JSON `configured` true |
| 2 | PUT /v1/peer | `peer.bin`, 43 bytes | JSON `configured` true |
| 3 | POST /v1/control | `configure.bin` | Terminal success for Configure, hex `04 00 10 05 00 00` |
| 4 | POST /v1/control | `start.bin` | Terminal success for StartNetwork, hex `04 00 16 09 00 00` |

The control endpoint returns length-prefixed binary records. Inspect
the terminal response even if HTTP succeeds. See the [wire format](../crates/ziggurat-protocol/src/wire.rs)
and [management handler](../firmware/esp32-slzb/main/management.c).
Afterward expect `role=router`, `started=true`, no startup block and
`backbone.authenticated=true`. Confirm actual traffic in the Linux
observer before [opening admission](quick-start.md#5-connect-the-ap-and-first-device).
On reboot let the AP restore its own state. Never replay the kit.

**First boot on a spare.** The [host tests](evidence/esp-port.md#fresh-slzb-u)
cover direct setup. Physical first boot is still unverified. The key and
peer persist. Configure is held in RAM until StartNetwork. A reset before
StartNetwork discards Configure. Check the recorded steps and status
before continuing with the same kit. StartNetwork closes setup before
the first persistent network write. A timeout or power cut may leave the
AP enrolled or blocked. Inspect the status and serial log. Never clear
the state, reload a backup or resend StartNetwork to resolve uncertainty.

**Migrating an enrolled `u` router is one way.** Preserve the valid
snapshot and use only the `u-public` application for the update. Build it
with the same owner pin and follow the [signed maintenance procedure](../firmware/esp32-slzb/README.md#optional-signed-maintenance-on-u-boards).
It converts the snapshot to FAP. Do not downgrade or restore older flash.
[What was measured](evidence/esp-port.md#physical-update).

## SMHUB Essential Slot 2

**Advanced lab setup.** A separate Slot 2 radio can be the first AP
or join a stopped standalone PAN as an additional AP. The independent
identities have passed [offline checks and simulation](evidence/hub-ap.md#independent-slot-2-identities).
The physical pilot used the older handover path.

Use Slot 2 MG21 only. Slot 1 and any existing production radios stay
untouched. Stage the MG21 project with
`python3 -B firmware/silabs-rcp/stage-smhub-mg21.py "$SISDK" build/radio-hub`.
It targets EFR32MG21A020F768IM32 with 115200 and hardware flow control.
The hub runs its own RISC-V Linux AP process and needs an exclusive
supervisor for the Slot 2 UART. A stock serial bridge or another Zigbee
client on the same radio would conflict. The Debian package has no hub
supervisor or general fresh-hub installer.

### Keep the three identities separate

| Variable | Meaning |
| --- | --- |
| `TC` | Linux coordinator and Trust Center EUI. Keep the existing value when adding an AP. |
| `FACTORY` | Factory EUI of the physical MG21. It stays unchanged. |
| `AP` | Unused locally administered unicast EUI for the router, e.g. starting with `02`. The supervisor sets it at runtime. |

Use three distinct 16-digit lowercase hex values for a new installation.
Choose a free four-digit short address `NWK` and reserve separate private
addresses `TC_IP` and `AP_IP`. Only the historical handover kept
`TC=FACTORY`. Its existing launcher can omit `--coordinator-eui`.
Never change a working PAN's identity or reissue its kits.

Before issuance verify the radio with the [volatile probe](evidence/hub-ap.md#volatile-address-probe)
under an exclusive UART supervisor. It must supply the idle, nonblocking
115200 RTS/CTS port on stdin to
`rcp-mac-probe --factory-eui "$FACTORY" --ap-eui "$AP"`.
Require `MAC_PROBE_OK cycles=2 idle=1`. The repeated AP argument below
is the operator's confirmation of this result. The installer cannot
probe a remote UART. Stop here if the supervisor or verified radio is missing.

**First AP.** In the [Compose init command](quick-start.md#3-create-the-pan-once)
or the Debian installer use `TC` as the coordinator EUI, use the
following router flags in place of the SLZB flags, and retain the
broker settings. This step issues and registers the AP once.

```sh
--router-ip "$AP_IP" --router-nwk "$NWK" --router-eui "$AP" \
  --hub-radio-eui "$FACTORY" --probed-ap-eui "$AP"
```

**Additional AP.** Stop the coordinator and clients and follow the
[offline issuance and enrollment procedure](operations.md#transferred-pan).
Use `AP` as the router EUI. Add both `--hub-radio-eui "$FACTORY"` and
`--probed-ap-eui "$AP"` to `zloe-provision`. Enroll the new logical AP
at `$AP_IP:19790` with the registry revision. Keep every `hub-radio-*`
and `issued-*` reservation, including those for retired radios.

### Check the Slot 2 kit

Keep `linux.state` on Linux. Set `KIT` to the issued `<AP>/hub` directory.
Compute the [binding](../crates/ziggurat-server/src/ap_enrollment.rs)
on the trusted issuing host before transfer. Keep the result as `PIN`
in the supervisor configuration, separate from the transferred files.

```sh
python3 - "$KIT" <<'PYTHON'
import hashlib, pathlib, sys
read = lambda name: (pathlib.Path(sys.argv[1]) / name).read_bytes()
snapshot = read("router.snapshot")
print(hashlib.sha256(read("radio.bin") + read("peer.bin") +
                     read("router.state")[:40] + snapshot[:42] + snapshot[46:81]).hexdigest())
PYTHON
```

Transfer only those five private kit files once to an empty private
directory on the hub over an authenticated channel. Set `LIVE` to its
absolute canonical path, directory mode 0700 and files 0600, all owned
by the AP user. Build the [RISC-V binary with linux-ap](evidence/linux-ap.md#reproduce)
and set `BIN` to that executable on the hub. The host-only Docker image
does not run this role. With the supervisor stopped, check the kit
offline. Adoption changes the storage format once.

```sh
set -- ap --dir "$LIVE" --factory-eui "$FACTORY" --coordinator-eui "$TC" \
  --ap-eui "$AP" --nwk "$NWK" --local-ip "$AP_IP" --coordinator-ip "$TC_IP" --binding "$PIN"
"$BIN" "$@" --check && "$BIN" "$@" --adopt && "$BIN" "$@" --check
```

Require `AP_BINDING_OK`, `AP_ADOPTED`, then `AP_BINDING_OK`. Stop on
any failure. Start the AP through the exclusive supervisor with the same
arguments and no action flag. On subsequent starts use the original
adopted state. Confirm authenticated traffic and a fresh table response
before pairing. See [physical transfer](evidence/linux-ap.md#physical-transfer)
and [recovery limits](evidence/hub-restart.md). Never restore retired state.
