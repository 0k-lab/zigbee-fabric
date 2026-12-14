# Managing a test PAN

For a new private lab only. Build both binaries with the [host instructions](../tools/README.md#build-the-coordinator). The following CLI examples show the format
used by the harness inside an isolated environment. The identities are
synthetic. Use an empty directory tree and one unique coordinator EUI.
Never start another coordinator with the identity or state of the live PAN.

```sh
umask 077
dir="$(mktemp -d)/fabric"
id=0200000000010001
target/debug/zloe-provision --fabric "$dir" --output "$dir/$id" \
  --coordinator-eui 0200000000000abc --coordinator-ip 127.0.0.1 \
  --channel 25 --router-eui "$id" --router-nwk 3141
target/debug/ziggurat --fabric "$dir" --coordinator-eui 0200000000000abc \
  --zloe-security psk --zloe-port 19790 --listen 127.0.0.1:9999
```

1. The first provisioning call creates the PAN, private network settings,
   coordinator snapshot and counter floor. Provision each subsequent AP
   with the same directory, IP and coordinator EUI. Supply a **new** router
   EUI in lowercase display order and an unused Zigbee unicast address.
   Confirm the address is free across the PAN, including ordinary devices.
   The registry checks conflicts among infrastructure peers. It cannot
   discover every sleeping or offline device.
2. Every AP directory contains its own transport secret, Linux session
   state and one-time router inputs. Preserve the permanent issuance
   marker even after removal. Never reuse first-boot configuration under
   the same key. No transfer to physical equipment is part of this kit.
3. Publish the full desired AP set by writing a new mode 0600 file beside
   `aps.txt`, syncing it, renaming it over `aps.txt` and syncing the parent
   directory. Use one local writer. Each line is a lowercase EUI, a space
   and a private IPv4 endpoint or loopback endpoint. End with a newline.

```text
v1
0200000000010001 127.0.0.1:20001
0200000000010002 127.0.0.1:20002
```

4. The server polls for atomic replacement every second. Omit a row to
   revoke that transport session. A header alone clears all APs. An invalid
   replacement preserves the active set and logs an error. Correct the
   on-disk file before restarting. In-place edits are unsupported. Check
   both the server log and the public inventory via opcode `0x7d`.
5. Enroll a replacement radio with fresh credentials. Removing an AP
   blocks its Ethernet access. It does not rotate the shared Zigbee PAN
   key or erase the removed device. Treat a lost AP as a separate Zigbee
   security incident.

## AP registry

Run as the fabric owner. Use one writer and provision first. `list` shows
every issued identity. A reserved address stays reserved after revocation.
Use the revision printed by the latest list for each change.

```sh
python3 tools/ap-registry.py --fabric "$dir" list
python3 tools/ap-registry.py --fabric "$dir" enroll "$id" 127.0.0.1:20001 --revision "$revision"
python3 tools/ap-registry.py --fabric "$dir" check
# After server reload, with a trusted staged Zigbee2MQTT client
python3 tools/ap-registry.py --fabric "$dir" check --client build/zigbee2mqtt --port 9999
# To remove this AP, list again and supply the new revision
python3 tools/ap-registry.py --fabric "$dir" revoke "$id" --revision "$revision"
```

The tool replaces only `aps.txt`. It validates the proposed set against
issuance, session and checkpoint files. Retry during a checkpoint change.
Persistent mismatches require investigation. The optional live check uses
the existing adapter to compare AP EUIs and NWKs over loopback (0x7d).
It cannot establish endpoint reachability, radio coverage or full disk
freshness. Run offline tests with `python3 -B tools/test_ap_registry.py`.

## Restart and upgrade

For a fresh Linux guest, [install the boot services](../integrations/systemd/README.md).
One provisioned AP is sufficient. The coordinator can start before the AP.
Check the bridge identity and read a device before accepting recovery.

The WebSocket is privileged and loopback-only. Keep the host trusted.
Keep the whole private directory intact, including staged `.next` files.
The server finishes a pending AP checkpoint only when its authenticated
floor matches the forward update. On a mismatch stop and retain all files.

New binaries read v1 snapshots. Live coordinators now write **v2**, which
older binaries reject. Do not downgrade, restore old files, delete counter
floors or start a second host from the same state. If current state is
untrustworthy, use a new isolated PAN. The [handover procedure](evidence/handover.md) requires an independently
verified stop, source fencing and a recoverable AP endpoint change. Never
import the same state twice.
See [restart tests](evidence/recovery.md) and
[sequence limits](evidence/delivery.md).
