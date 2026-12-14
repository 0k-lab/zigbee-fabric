# SMHUB router transport

2026-12-14, base `0990070` plus these changes. **Host tests only.**

[`ZloePhy::new_router`](../../crates/ziggurat-phy-zloe/src/lib.rs) keeps
one local radio and pins a single coordinator EUI at NWK zero, private
IPv4 and UDP 19790. It rejects changing the peer, suppressing the radio,
or configuring another local EUI or short address. Direct coordinator
MAC traffic uses the authenticated link only. Other RF unicasts stay
local. Broadcast data uses both links.

The [AP kit](../../crates/ziggurat-server/src/hub_ap.rs) gives the router
the coordinator's transport sender ID with the high bit set. The
[session](../../crates/ziggurat-phy-zloe/src/psk.rs) checks the sender
pair even before the first receive. Its private directory lock, leased
transmit counter, durable receive high-water mark and authenticated
`router.state.floor` use the managed ZLS2 implementation. The floor
binds the coordinator EUI and transport state. The launcher must
independently verify the AP identity, IP, PAN, physical MAC and Zigbee
counter reservations. Whole-directory rollback still needs an external
guard.

## Reproduction

Darwin 27.2 arm64, Rust 1.100.1, root of this checkout. Prepare the
[C peer](../../tools/test-host.sh) with the [host prerequisites](../../tools/README.md).

```sh
export ZLS2_PEER="$PWD/build/path1-zls2-peer"
cargo test --offline --locked -p ziggurat-phy-zloe --all-targets -- \
  --include-ignored --skip mdns_discovery --test-threads=1
```

All 42 selected tests passed. See `build/hub-transport-all.log`.
The address gate rejected public,
loopback, IPv6 and wrong-port endpoints. The test then substituted
loopback sockets below that gate. A real managed coordinator transport
and a simulated AP exchanged authenticated frames with ACKs. Local
receive, pending-child lists and broadcast delivery reached the fake
radio. After revocation, a coordinator unicast returned NoAck without
an RF attempt. The sender test rejected a wrong first sender and a
replayed datagram after restart. The next TX counter advanced from
1 to 4097. A restored first-boot file failed against the current floor.

This run did not touch a physical interface or verify hardware timing.
See [Slot 2 checks](hub-ap.md) for the separate radio requirements.
