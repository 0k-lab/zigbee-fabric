# Single-AP coordinator handover

2026-12-14. **One physical handover passed after synthetic tests.** The procedure
requires exclusive ownership and an authenticated transfer between hosts.

## Offline staging

[`zloe-handover`](../../crates/ziggurat-server/src/bin/zloe-handover.rs)
consumes one retired mixed export into a new private staging directory.
It has no network, UART or service controls. The stop and retirement
markers must both match an independently authenticated final digest.
They cannot establish that another machine has actually stopped.

- The seal is SHA-256 over the concatenated binary SHA-256 digests of
  `linux.state`, `coordinator.conf`, `coordinator.snapshot` and `coord.eui`
  in that order. The export contains these files and the 32-byte
  `pilot.stopped` and `pilot.retired` markers only.
- Pin the coordinator EUI separately. The seal omits the router identity.
  Pin the original AP with SHA-256 over its EUI and short address in
  wire order, then the first 40 bytes of the original transport state
  (PSK and Linux sender). Use the independently retained enrollment data.
- The CLI checks the canonical v2 snapshot, network configuration,
  counter headroom and [ZLS2 binding](../../crates/ziggurat-phy-zloe/src/psk.rs).
  The export and output parent must have mode 0700, one owner and one
  filesystem. Each input must be a single-link regular file with mode 0600.
- It persists the coordinator floor, authenticated AP floor, issuance
  record and AP registry. It then renames the retirement marker to
  `pilot.consumed`, moves the session and snapshot, verifies their bytes
  and writes the managed configuration last. On interruption, keep both
  directories for inspection. Never reimport an archived copy.

## Reproduction

Base `26c9e2a` plus the staging changes. Darwin 27.2 arm64, Rust 1.100.1,
cargo-zigbuild 0.24.1, Zig 0.17.1. From the root with the
[prepared host and pinned Linux containers](../../tools/README.md),
offline Cargo cache and the C peer from `sh tools/test-host.sh`:

```sh
export ZLS2_PEER="$PWD/build/path1-zls2-peer"
cargo test --offline --locked -p ziggurat-phy-zloe --lib psk::tests:: -- --include-ignored
cargo test --offline --locked -p ziggurat-server --bin zloe-provision
cargo test --offline --locked -p ziggurat-server --test handover
sh tools/build-linux.sh --amd64
sh tools/test-linux.sh --amd64 1
sh tools/build-linux.sh
sh tools/test-linux.sh 1
sh tools/test-linux.sh 4 2
```

Eight transport tests, three provisioner tests and the
[CLI test](../../crates/ziggurat-server/tests/handover.rs) passed. Active,
locked, tampered, incorrectly pinned, fresh and consumed exports failed.
Local logs in `build/handover-{psk-all,provision,cli}.log`.

The [Linux fixture](../../tools/multi-ap.cjs) used both offline binaries,
a synthetic device key, a saved address and a spent transport session.
The staged IPs were private IPv4. The harness replaced only the AP
destination with a loopback socket before launch inside an isolated
container. Both emulated amd64 and native arm64 runs passed. Missing AP
floor prevented startup. With the original floor restored, the server
advanced NWK, APS, sequence and ZLS2 reservations. A replayed datagram
received no ACK. A stale Zigbee frame inside a fresh datagram received
a transport ACK but produced no application event. A fresh report arrived
once. Zigbee2MQTT confirmed the original network identity and closed
admission. The saved key and address survived another checkpoint.
Four simulated APs delivered 8/8 reports and the unaffected three
delivered 6/6 under overload. Logs in `build/handover-guest-e2e.log`
and `build/handover-arm-e2e.log`.

## Physical handover

2026-12-14 UTC. Source `0990070`, Darwin arm64 to Debian 13.8 amd64
on Proxmox, unprivileged LXC, one vCPU and 512 MiB RAM. The amd64
commands above used `ZIGGURAT_GIT_VERSION=0990070` and its commit
timestamp. Coordinator SHA-256
`ceb27484a7c1af55fdfa7de169110fc882cc70048800578922794ae3bfa31403`.
The [systemd service](../../integrations/systemd/README.md) first ran
twice inside a private network namespace with synthetic identities.
Both starts reached readiness. The NWK and APS reservations advanced
from 16777217 / 16777216 to 33554434 / 33554432.

With joining closed, the owner authorized the lab cutover. Private
helpers stopped the client, observer and AP, then the hub owner at
14:44:51. An exclusive lock protected the sealed files while they
were moved outside the old launch paths. The previous launcher
requires the now absent identity and state. This operational fence
cannot prevent an administrator from restoring the entire host.

The AP [changed its endpoint](rebind.md) and rebooted. The guest
received its ZLS2 traffic at 14:45:28. Authenticated SSH carried the
final private export. Independent identity, session and seal checks
preceded `zloe-handover`. The import completed at 14:46:05. The guest
started with NWK / APS leases 167780837 / 167772177. The AP reported
a live authenticated peer. The client validated the original PAN,
extended PAN, channel, coordinator identity and AP inventory using
the existing database. Admission remained closed.

With the SSH tunnel stopped, five MQTT `/get` requests yielded fresh
state publications. Observed request-to-publication times were 202 ms
for the plug, 1464 / 707 ms for the two switch channels, 200 ms for
the single switch and 415 ms for the LED controller. These include
application processing. The sensor appeared in the plug's child
table. All five snapshots were complete at 14:47:44. At 14:52 the
observer and journal moved into the guest and the temporary tunnel
was retired. Keep the current guest disk and counters together.
