<!-- Modified for Zigbee Fabric by kricha in 2026. -->

# Broadcast delivery

The [managed Linux coordinator](../../docs/adr/0009-coordinator-placement.md)
uses [ZLS2 with independent AP credentials](src/psk.rs). Each broadcast
is copied to enrolled peers using their individual sessions. The
[transport tests](../../docs/evidence/path1.md) cover replacement,
revocation and fanout. Membership alone says nothing about RF reachability.

## Secure ZLOE over QUIC

The separate host-only [QUIC backend](src/quic.rs) sends a datagram per
connected peer. It uses [network-derived credentials](src/security.rs).
The [loopback tests](tests/quic.rs) cover authenticated exchange and
enrollment. Code-free enrollment during an open pairing window can expose
the network key to other LAN hosts and cannot authenticate the coordinator
to a new satellite. Keep that mode confined to isolated testing.

For current transport limits see the [risk register](../../docs/development.md#open-risks).
