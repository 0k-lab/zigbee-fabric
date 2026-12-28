# Managing a test PAN

Use the directory owned by one coordinator. For a new lab start with
[initialization](#new-lab). For an existing LAN transfer use the
standalone tools below. Never put a retired snapshot back in service.

## Transferred PAN

Build [both workspaces](../tools/README.md#build-the-coordinator). Run
as the state owner. Set `dir` to the transferred directory and `host`
to a trusted standalone binary from this revision. It reads private keys
locally. Use the same binary for each command.

```sh
host="$PWD/coordinator/target/debug/fabric-coordinator"
python3 tools/ap-registry.py --fabric "$dir" counters --importer "$host"
python3 tools/ap-registry.py --fabric "$dir" list --importer "$host"
python3 tools/ap-registry.py --fabric "$dir" check --importer "$host"
```

For a live inventory comparison add `--client "$client" --port "$port"`
to `check` with the staged adapter directory and local WebSocket port.
For previously issued APs, use the revision from `list` and a private
IPv4 endpoint distinct from the coordinator and every other AP. Only
port 19790 is accepted. The live service picks up atomic replacements.
Check again after reload. Revocation keeps the identity reserved.

```sh
python3 tools/ap-registry.py --fabric "$dir" enroll "$id" "$ip:19790" --revision "$revision" --importer "$host"
# To revoke later, obtain a fresh revision first
python3 tools/ap-registry.py --fabric "$dir" revoke "$id" --revision "$revision" --importer "$host"
```

**Stop the clients and the coordinator** before a [cold backup](#cold-coordinator-backup)
or [issuing a new AP](evidence/issuance.md). Choose an unused EUI and
NWK address. Check offline devices separately. Use the existing
coordinator EUI and IP. Issuance reserves the identity and creates
private first-boot files. Enrollment is a separate step. The example
below issues an SLZB kit. For [SMHUB Slot 2](radios.md#smhub-essential-slot-2)
verify the radio first and include both hub flags in the same issuance.
The registry uses the logical AP EUI. Preserve each physical
`hub-radio-<factory-eui>` reservation even after revocation.

```sh
umask 077
python3 tools/ap-registry.py --fabric "$dir" backup --importer "$host" \
  --recipient "$certificate" --output "$archive"
target/debug/zloe-provision --fabric "$dir" --output "$dir/$id" --importer "$host" \
  --coordinator-eui "$tc" --coordinator-ip "$local_ip" --channel 25 \
  --router-eui "$id" --router-nwk "$nwk"
```

The archive includes the current `pan.state`, frozen handover files,
issuance records and AP sessions. Preserve all of them together.
[Verify the archive](#verify-a-transferred-backup) against independently
retained final state before considering recovery. The original
`coordinator.floor` only records the transfer boundary.
[Validation](evidence/counter-status.md#standalone-coordinator) cannot
detect rollback to a complete, internally consistent older copy.

## New lab

For a fresh Debian LAN deployment, follow the
[standalone package instructions](../integrations/systemd/README.md).
Its first issuance uses `--new-standalone` and `--importer` together
and requires an absent PAN directory. Later operations follow the
[standalone procedure](#transferred-pan) using `--importer` alone.

This example uses the [root binaries](../tools/README.md#build-the-coordinator).
`zloe-provision` creates a fresh PAN and the original `ziggurat` server
owns it. Use an empty directory and synthetic identities in isolation.
For a [transferred PAN](#transferred-pan), only `fabric-coordinator` can
resume service. Never restart the retired owner.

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

For a [pilot migration check](evidence/upstream.md#pilot-state-transfer),
add `--importer /trusted/path/to/fabric-coordinator` to `check`. The
executable receives the private v2 snapshot over stdin. Verify the
binary first. Only aggregate counts are printed. The active owner keeps
its leases.

## Coordinator counters

As the state owner, read the matched checkpoint without stopping the service.
For a Linux AP, use its own private state directory and logical EUI. Never
use a coordinator's first-boot kit as an AP reading.

```sh
python3 tools/ap-registry.py --fabric "$dir" counters
python3 tools/ap-registry.py --fabric "$ap_dir" counters --linux-ap "$id"
```

Check `assumed_reservation_size` against the installed build. The
[transferred host](#transferred-pan) reports `limit_exclusive` in
blocks of 4,096. The root workspace defaults to 65,536 for its
coordinator and 1,024 for a Linux AP. Specify
`counters --reservation-size 16777216` for a coordinator built with that
older size. The checkpoint cannot identify the running binary or prove
freshness.

Each NWK and APS line shows the saved limit, its distance to the 32-bit
maximum and how many full reservations still fit without traffic. The
smaller count constrains startup. Receivers reject the maximum itself.

| Status | Meaning |
| --- | --- |
| `normal` | Saved limit below half the range and at least two reservations fit. |
| `plan` | At least half the range reserved. Review the counter budget and prepare recovery. |
| `last` | Only one full reservation fits. Avoid routine restarts. |
| `blocked` | The next full reservation cannot fit. Preserve the state and investigate before maintenance. |

A blocked status means no *full* block fits. The public driver can still reserve a partial final block. Status describes the saved checkpoint only. Retry a
concurrent write. Investigate persistent mismatches without editing files.
A saved limit cannot authorize a counter reset. [NWK key rotation](evidence/rotation.md)
does not replenish APS. See [checks and limits](evidence/counter-status.md).

## Cold coordinator backup

For an offline Fabric directory, use OpenSSL 3 and a trusted RSA recovery
certificate. Keep its private key off the guest. Verify the certificate
fingerprint independently. Stop clients and the coordinator for the
maintenance window and run as the Fabric owner. Use a new output name in
a private directory outside the PAN.

```sh
umask 077
python3 tools/ap-registry.py --fabric "$dir" backup \
  --recipient "$certificate" --output "$archive"
```

The command locks the coordinator, provisioning directory and registry.
It checks identity, counters and peer floors, then encrypts a tar archive
with AES-256-GCM and RSA-OAEP. It includes coordinator state, reservations,
registry and Linux sessions. Back up the client database and settings
separately. AP first-boot kits, radio storage and the broker are outside
this archive.

For an original pilot snapshot only, with `backup --importer /trusted/path/to/fabric-coordinator`,
the command also locks the session directories and adds a converted
`pan.candidate` inside the encrypted archive. The candidate contains
keys. It does not activate another coordinator. The source must remain
fenced for a final handover. See the [cutover limits](evidence/upstream.md#pilot-state-transfer).

Keep the printed SHA-256 in an independent, trusted record. On an isolated
recovery machine verify that digest first. Use a private temporary directory
and inspect the plaintext only after decryption succeeds.

```sh
umask 077
work=$(mktemp -d)
openssl cms -decrypt -binary -inform DER -recip "$certificate" \
  -inkey "$private_key" -in "$archive" -out "$work/state.tar" &&
  tar -tf "$work/state.tar"
```

Protect or remove the plaintext afterwards, including partial output on
failure. Encryption cannot prove freshness. A copy becomes historical
once the coordinator resumes. Never boot a historical archive. Only a
verified final state from an exclusively fenced source is eligible for
recovery. If current counters cannot be proven, keep the network stopped.

## Verify a transferred backup

At the final trusted stop, record a digest of the complete cold export
even if no new encrypted archive is being made. Keep it in a protected
record outside the rollback domain of both the guest and its backups.
Invalidate that record before resuming the owner or editing the registry.

```sh
python3 tools/ap-registry.py --fabric "$dir" state-digest --importer "$host"
```

Run on an isolated recovery machine with OpenSSL, the trusted coordinator
binary and the **independently preserved stopped state** mounted as
`$dir`. Keep the source fenced. Keep the key off the guest. Use
owner-only files for the archive and private key. Take `$digest` from
the independent ciphertext record made at export and `$state_digest`
from the latest trusted stop. Never compute the latter from the candidate.

```sh
python3 tools/ap-registry.py --fabric "$dir" verify-backup --importer "$host" \
  --recipient "$certificate" --key "$private_key" --archive "$archive" --sha256 "$digest" \
  --state-sha256 "$state_digest"
```

The [check](evidence/recovery.md#transferred-backup-verification) takes
the cold export locks, validates the PAN and all sessions, verifies the
ciphertext digest and compares authenticated plaintext in memory with
the full export of that directory. It extracts no files and starts no
service. With `--state-sha256` the [independent digest](evidence/recovery.md#independent-stopped-state-digest)
also detects a matching older archive and directory. Omitting it retains
the original consistency check. Neither command tracks subsequent writes
or gates startup. If the trusted record may be stale, or the source resumed
after export, keep the network stopped.

## Restart and upgrade

For a fresh Linux guest, [install the boot services](../integrations/systemd/README.md).
One provisioned AP is sufficient. The coordinator can start before the AP.
To undo a completed package update use [rollback](../integrations/systemd/README.md#rollback-and-interrupted-updates).
For a pending switch use `recover` with the same coordinator EUI. Both
select installed code and preserve the current data directories.
Check the bridge identity and read a device before accepting recovery.

The WebSocket is privileged and loopback-only. Keep the host trusted.
For guests subject to image rollback, keep the complete current Fabric
directory on durable storage excluded from guest rollback. With a separate
mount at `/var/lib/ziggurat`, add `AssertPathIsMountPoint=/var/lib/ziggurat`
under `[Unit]` in a coordinator drop-in to fail startup if absent.
This checks mount presence only. Independently verify its identity and
freshness before recovering a guest.
Keep the whole private directory intact, including staged `.next` files.
The server finishes a pending AP checkpoint only when its authenticated
floor matches the forward update. On a mismatch stop and retain all files.

Root workspace binaries read v1 snapshots. The pilot writes **v2**, which
older binaries reject. Do not downgrade, restore old files, delete counter
floors or start a second host from the same state. If current state is
untrustworthy, use a new isolated PAN. The [handover procedure](evidence/handover.md) requires an independently
verified stop, source fencing and a recoverable AP endpoint change. Never
import the same state twice.
See [restart tests](evidence/recovery.md) and
[sequence limits](evidence/delivery.md).
