# Which AP forwarded a packet?

**Host simulation, 2026-12-15.** Two isolated simulated zones, two
registered ZLS2 peers, standalone coordinator and two loopback clients.
The [mixed trial](../../coordinator/src/tests/compat.rs) verified both
APs' reports after joining, after a coordinator restart and after transfer
from a previous owner. Both devices received replies and returned APS
acknowledgements. No claim about the deployed observer or physical RF.

## What the event proves

1. [Managed receive](../../crates/ziggurat-phy-zloe/src/lib.rs) holds the
   registry binding while authenticating the session and matching the
   header and MAC source to that AP. Local RF has no Ethernet peer.
2. The [replay guard](../../coordinator/src/store/replay.rs) takes a
   [header summary](../../coordinator/src/store/observation.rs) from the
   decrypted NWK packet. It publishes only after accepting the sender
   counter and syncing the record. Replays, failed authentication, an
   unsuccessful sync and unsecured MAC frames produced no events.
3. The [local client](../../coordinator/src/client.rs) negotiates
   `X-Fabric-Ingress: 1` during the WebSocket upgrade. Only subscribers
   get notification `0x15` with a [fixed 31-byte body](../../crates/ziggurat-protocol/src/wire.rs).
   A client that falls behind the 256-entry buffer loses its connection.
   Normal clients retain their original stream. The observer records a
   gap on disconnect.

This identifies the Ethernet AP for that secured packet. It may have
arrived at the AP through another router. A device can retry, and several
APs can relay copies. The [pinned driver's APS notification](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-driver/src/zigbee_stack.rs#L1393-L1441)
follows deduplication and lacks an ingress token (read 2026-12-15).
Keep the [two timelines](../../integrations/zigbee2mqtt/README.md#packet-ingress)
separate. Neither arrival order nor an eight-bit sequence uniquely
identifies a delivered command. The AP cannot prove which radio heard
the original transmission.

## Reproduce

Fabric `124be7d` plus these changes, Darwin arm64, Rust 1.100.1,
Node 24.13.0, cached lockfiles and [test prerequisites](../../tools/README.md#integration-tests).
From the repository root run

```sh
npm_config_offline=true sh tools/test-client.sh
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --workspace --all-targets --features linux-ap
cargo test --offline --locked --manifest-path experiments/esp-public/Cargo.toml --workspace --lib
sh tools/test-host.sh
sh tools/test-compat.sh
```

All 42 client and five frontend tests passed, including older servers,
invalid metadata and conflicting source addresses. The [integration client](../../integrations/zigbee2mqtt/tests/fabric-client.cjs)
logged `Authenticated ingress verified for reports on both APs` in all
three rounds. The C codec rejected modified tags. Local logs include
`build/ingress-{final-client,final-host,unit,esp,compat}.log` and
`build/next-suite-final.log`. Measure journal retention and cost under real
traffic before enabling this on a busy PAN.
