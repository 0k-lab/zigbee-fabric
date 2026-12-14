# Single-AP coordinator handover

2026-12-14. **Host simulation passed. Live transfer remains blocked.**
The [fixture](../../tools/multi-ap.cjs) creates a new mixed kit with
the real provisioning CLI and models a stopped coordinator with a v2
snapshot. All keys, the device and prior traffic are synthetic. The
fixture has no input for an existing PAN.

The stop seal covers the transport session, configuration, snapshot
and coordinator EUI. The test holds its expected digest separately.
Missing stop, active owner, changed state and second consumption all
failed. A local rename retired the source. The [managed loader](../../crates/ziggurat-phy-zloe/src/psk.rs)
rejected the spent session without its authenticated floor. The fixture
then derived that floor from the sealed session and pinned AP identity.
The [coordinator](../../crates/ziggurat-server/src/satellite.rs) reserved
new NWK, APS and sequence ranges. Its first ZLS2 replies exceeded the
previous lease. The device key and address survived a new checkpoint.

The old datagram earned no ACK. A fresh authenticated envelope around a
stale Zigbee frame earned a transport ACK but yielded no application
event. A fresh report reached the adapter once. Zigbee2MQTT reported
the expected coordinator, PAN, extended PAN and channel with joining
closed. No actual device interview or physical AP rebinding was tested.

## Reproduction

From the repository root with the [guest build](guest.md) and staged
client from `cc87ab0`, run the updated harness on Darwin 27.2 arm64
using the pinned Docker images, loopback only, Linux 7.2.12 and Node
26.13.0. The first command used x86-64 emulation. The second used
native Linux arm64.

```sh
sh tools/test-linux.sh --amd64 1
sh tools/test-linux.sh 64 4
```

Local logs are `build/handover.log` and `build/handover-arm-regression.log`.
The 64-AP regression delivered 256/256 reports and 252/252 from the
healthy APs during overload. The busy AP received 32/128 probe ACKs.
The final `sh tools/build-linux.sh --amd64` and
`sh tools/test-linux.sh --amd64 1` with the updated provisioner from
`251fb13` passed again (`build/maint-x86.log`).

## Before a physical move

Local locks and a hash cannot fence a second host or prevent full
rollback. Require a durable one-owner cutover, a trusted final checkpoint
after quiescing traffic, authenticated transfer, and a recoverable change
of the [pinned SLZB endpoint](rebind.md).
Verify the original client database and real device traffic afterward.
Never start a second coordinator from copied state or replay provisioning.
