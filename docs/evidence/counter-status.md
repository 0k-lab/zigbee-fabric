# Reading saved counter limits

2026-12-14. Source review and host tests on Darwin 27.2.0 arm64,
Python 3.15.2, Rust 1.100.1. Base `d691eb4` with the
[counter reader](../../tools/ap-registry.py) changes.

The [shared stack](../../crates/ziggurat-protocol/src/bridge.rs) defines
reservations of 65,536 for the coordinator and 1,024 for a router.
Older host builds such as `0990070` used 16,777,216 for the coordinator.
The [reader](../operations.md#coordinator-counters) divides
`u32::MAX - reserved_through` by the assumed size, rounding down.
The halfway warning is a planning threshold. It provides no evidence of
actual frame counts or eligibility for a key change.

The coordinator reader compares the snapshot prefix with configuration
and both checkpoint limits. The [Linux AP](../../crates/ziggurat-server/src/bin/ziggurat-ap.rs)
reader checks the v1 router prefix, expected logical EUI, nonzero limits,
SHA-256 seal, presence of a private 32-byte transport floor and absence
of pending snapshot or seal files. It does not authenticate transport
state, decode the full tables or detect rollback of a matched pair.
No AP is queried remotely. An ESP's NVS is outside this file format.

From the repository root with [host dependencies](../../tools/README.md)
and an isolated disposable directory, run the following commands.

```sh
python3 -B tools/test_ap_registry.py -v
cargo build --locked --offline -p ziggurat-server --bin zloe-provision
umask 077
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
dir=$tmp/fabric
coord=0200000000000abc
id=0200000000010001
target/debug/zloe-provision --fabric "$dir" --output "$dir/0200000000010002" \
  --coordinator-eui "$coord" --coordinator-ip 127.0.0.1 --channel 25 \
  --router-eui 0200000000010002 --router-nwk 3142
target/debug/zloe-provision --fabric "$dir" --output "$dir/$id" \
  --coordinator-eui "$coord" --coordinator-ip 127.0.0.1 --channel 25 \
  --router-eui "$id" --router-nwk 3141 --hub-radio-eui "$coord"
python3 -B tools/ap-registry.py --fabric "$dir" counters
if python3 -B tools/ap-registry.py --fabric "$dir/$id/hub" counters --linux-ap "$id"; then exit 1; fi
```

Five registry tests passed. The synthetic AP test covered the exact
one-reservation boundary and one value beyond, independent NWK and APS
warnings, invalid identity, incomplete writes and a corrupted seal.
Provisioning Slot 2 first failed because it requires an existing fabric.
With the initial AP above, both coordinator lines showed
`full_reservations=65535 status=normal`. The unstarted AP kit was rejected.
Local logs are `build/counter-status.log` and `build/counter-status-provision.log`.

## Standalone coordinator

**Source verification, 2026-12-15.** Fabric `8bcfe6656a10` plus these
changes. At the public [Ziggurat pin](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-zigbee/src/nwk/security.rs#L44)
`OutgoingFrameCounter::request_reservation` adds 4,096 with saturation.
The saved limit is exclusive and the last block may be partial.
The [inspector](../../coordinator/src/store/transfer/inspect.rs) checks
the transferred identity and digest, current PAN checksum, both limits
and original NWK replay floors. The frozen pilot limits remain lower
bounds. A whole-directory rollback or an older checkpoint newer than
the handover can pass. No counter reading authorizes a reset.

**Synthetic tests.** Run the [registry suite](../../tools/README.md#integration-tests)
with both executables as in [issuance](issuance.md). All 12 tests passed
on the Mac and on the native Debian 13 amd64 guest (Python 3.13.5,
OpenSSL 3.5.10) under an unprivileged UID with private networking and
live state inaccessible. The suite rejects a reset AP session with
prior replay history, mixed ownership, lock conflicts, incomplete writes
and wrong bindings. It decrypted the stopped archive, compared its files
byte for byte and repeated the disk checks. The host suites passed
385 root and 55 standalone tests. The [Linux rehearsal](lan.md#linux-rehearsal)
also passed. Logs are `build/registry-final.log`, `build/ops-host.log`,
`build/standalone-tools.log` and `build/standalone-transfer.log`.

A separate disconnected amd64 run used the same synthetic two-AP
`Registry.transfer()` fixture and `Registry.decrypted()` helper. After
extracting into a private tmpfs, two successive `serve-lan` starts and
SIGTERM stops advanced limits from 69632/135168 to 73728/139264 and
77824/143360. No real PAN archive was booted. Reproduction and output
are in the private operator record under `recover.py` and `recover.log`.

**Read-only pilot check.** Using the [transferred commands](../operations.md#transferred-pan)
as the guest service user, `check --client` matched two active APs.
The saved limits were 184643585 NWK and 184619028 APS. Both reported
normal. An hourly read-only systemd timer logs these limits in the
guest journal. Its initial run passed without network access. All four
service PIDs stayed unchanged. The running coordinator, device registry,
radio firmware and backup state were untouched. See `guest.log` and
`timer.log` in the private record.
