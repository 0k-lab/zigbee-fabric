# Path 1 Linux coordinator and multi-AP trial

For the current source tree use the [monorepo build and checks](monorepo.md).
This record preserves the original patch-based trial.

2026-12-14. Software-only implementation of
[ADR 0009](../adr/0009-coordinator-placement.md). No guest, SMHUB, SLZB,
production service or real Zigbee endpoint participated.

## Source and implementation

Base `c1cb525` was a local checkpoint ten commits after the
[public ZLOE branch](upstream.md#source-history). The [local modifications](../licenses.md)
were reviewed 2026-12-14.
The historical Path 1 patch
has SHA-256 `1910d929d5b2f3ff4f4069bf05ee191ab2ae2b739a049e380ae530f1ed7d6393`.
A temporary Git index replay gave tree `1109a7b361711a01672469d4e9447840a3527170`
and an empty diff against the tested sources.

**Source-level verified capability.** In ziggurat-server, Fabric::from_args
requires explicit software identity and private state. Fabric::start opens
ZLS2 without starting any serial or Spinel transport. The dormant inner
type supplies the existing synchronization interfaces. RadioPhy::has_local_radio
keeps reset and RCP background tasks on hardware only. GetHwAddress
reports the pinned software identity checked against the running stack.
GetManagedAps exports only NWK/EUI pairs. Managed command restrictions
and suppression of link-key notifications apply to both PSK modes.

In ziggurat-phy-zloe, Registry::replace checks identities, addresses,
credentials and lockable state before publishing a membership change.
Each binding has a bounded receive queue of 32 datagrams. Authentication
and persisted replay updates run in order per AP on blocking workers.
A full queue drops without ACK. Generation checks reject queued packets
or delayed ACKs from obsolete bindings. Broadcast copies use independent
sessions. See the [operator contract](../operations.md)
and [client tests](../../integrations/zigbee2mqtt/README.md#managed-ap-inventory).

## Observed results

| Evidence level and workload | Observed outcome |
| --- | --- |
| Host runtime, Linux aarch64, actual server, managed adapter, Zigbee2MQTT and local MQTT | Started with no serial argument or RCP. Verified coordinator identity, PAN and bridge info. Rejected simultaneous ownership, wrong identity, non-loopback API, malformed inventory request and restricted commands. |
| Simulated APs, Linux, real UDP and ZLS2 cryptography | Grew from 0 to 1, 2 and 64 entries without restarting. Probed the first AP during expansion and all peers at each size. Rejected duplicate publication, impersonation, replay and revoked traffic. Re-enrollment, SIGKILL restart, fresh probes, counter advancement and rejection of restored AP and coordinator files passed. |
| Simulated Zigbee, managed_two_zones_join_and_exchange | Started an RF-free coordinator. Two autonomous router stacks shared only the coordinator over ZLS2. A sleepy child and a mains-powered router joined through distinct simulated radios. Checked parent and transported network key for each, encrypted APS delivery in both directions, a message from AP A to B's child, continued service through B after removing A and recovery through A after re-enrollment. |
| Simulated transport, managed_zls2_live_membership_and_fanout | Nine APs with independent UDP sessions exchanged frames. Broadcast reached each AP. Invalid replacement, concurrent healthy and revoked sends and empty registry checks passed. |
| Regression | 358 Rust tests passed including C interoperability and the Node fixture. One mDNS discovery test excluded to avoid LAN discovery. 81 repository Python tests ran with one skip. Client tests passed 26 Node, 4 TLS frontend and 10 Proxmox helper cases. |

The simulated child uses the known parent for uplink. The test restores
the sleepy capability after the simulated stack announces RX-on. These
are the same limitations as in the earlier mixed simulation.
The Linux AP probe count measures transport sessions. It does not
establish 64 simultaneous physical Zigbee routers or certify capacity.

## Failures and remaining limits

* The first real Linux start timed out waiting for a reset notification.
  Moving the decision to the PHY capability fixed that dependency. A
  later 64-peer run evicted the readiness log line. The harness now checks
  the listening socket and completes the managed handshake.
* Concurrent accelerated PANs on the Mac produced key and payload timeouts
  and a NWK NoAck. The old mixed fixtures also showed a timeout together.
  The workload uses 100 ms link status periods, 50 ms transport ACK
  deadlines and synchronous durable writes per received packet.
  Per-AP queues alone did not eliminate the failures. The final Darwin
  suite serializes these independent durable PAN fixtures while preserving
  simultaneous nodes inside each. All three also passed concurrently in
  separate Linux processes on tmpfs. Filesystem contention is a plausible
  contributor. Root cause and sustained capacity on real disks remain open.
* The coordinator reserves counters before transmission. Peer state and
  its authenticated floor must agree on restart. An interrupted two-file
  update can fail closed. Restoring all files together cannot be detected
  without a separate trusted anchor. The tests cover process termination
  between operations, not a physical power cut. Test actual durable storage,
  queue saturation, address conflicts, RF isolation and hardware restart
  before considering production use.
