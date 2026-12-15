# Rust source map

Start with the [standalone coordinator](../coordinator/). It and both
pilot APs use [public Ziggurat](../docs/evidence/upstream.md#ap-dependencies).
Run [checks](../tools/README.md) from the repository root.

| Task | Entry points |
| --- | --- |
| Coordinator, Trust Center and persistence | [Host](../coordinator/src/main.rs) · [Counter guards](../coordinator/src/guard.rs) · [State](../coordinator/src/store.rs) |
| Ethernet APs | [Linux AP](../coordinator/src/ap.rs) · [Spinel RCP](ziggurat-phy-spinel/src/) · [ESP32-S3 AP](../experiments/esp-public/src/lib.rs) · [Firmware](../firmware/README.md) |
| Transport | [Linux ZLOE](ziggurat-phy-zloe/src/) · [Broadcast delivery](ziggurat-phy-zloe/BROADCAST.md) · [Embedded ZLOE](ziggurat-zloe-core/src/) · [C codec](../firmware/esp32-slzb/main/) |
| Application clients | [WebSocket server](../coordinator/src/client.rs) · [Shared wire format](ziggurat-protocol/src/wire.rs) · [Zigbee2MQTT](../integrations/zigbee2mqtt/ziggurat.cjs) |
| Provisioning and migration | [AP provisioning CLI](ziggurat-server/src/bin/zloe-provision.rs) · [Original state](ziggurat-server/src/fabric.rs) · [Transfer](../coordinator/src/store/transfer.rs) |
| Tests | [Standalone host](../coordinator/src/tests.rs) · [Simulated radio](ziggurat-sim/) · [Distributed tests](ziggurat-sim/tests/distributed.rs) |

The [root workspace](../Cargo.toml) builds the [original server](ziggurat-server/src/main.rs)
and [Linux AP](ziggurat-server/src/bin/ziggurat-ap.rs) for fresh labs
and compatibility tests. The [original embedded build](ziggurat-ot/)
still uses the [NCP API](ziggurat-ncp-api/) and [OpenThread backend](ziggurat-phy-otlink/).
Follow the [ownership rules](../docs/operations.md) before using any saved state.
