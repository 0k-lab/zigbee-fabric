# Rust source map

The [Linux coordinator](../coordinator/) uses public Ziggurat. The
[root workspace](../Cargo.toml) builds the Linux AP, provisioning tools
and [original server](ziggurat-server/src/main.rs) used in transfer tests.
Both APs use the [public runtime and MAC codec](../docs/evidence/upstream.md#ap-dependencies).
Run [development checks](../tools/README.md) from the repository root.

| Working on | Open first | Related code |
| --- | --- | --- |
| Standalone coordinator | [Separate workspace](../coordinator/) | [Loopback test](../coordinator/src/tests.rs) |
| AP membership and persistent state | [server fabric](ziggurat-server/src/fabric.rs) | [AP provisioning CLI](ziggurat-server/src/bin/zloe-provision.rs) |
| Ethernet transport | [ziggurat-phy-zloe](ziggurat-phy-zloe/src/) | [shared ZLOE logic](ziggurat-zloe-core/src/) |
| Linux AP | [Public driver](../coordinator/src/ap.rs) · [pilot](ziggurat-server/src/bin/ziggurat-ap.rs) | [Pinned RCP](ziggurat-phy-spinel/src/access_point.rs) · [state import](../coordinator/src/store/router_rows.rs) |
| ESP32-S3 AP | [Pilot](ziggurat-ot/) · [public driver probe](../experiments/esp-public/src/lib.rs) | [Radio checks](../docs/evidence/esp-port.md) |
| Client requests | [binary protocol](ziggurat-protocol/src/) | [WebSocket server](ziggurat-server/src/), [Zigbee2MQTT adapter](../integrations/zigbee2mqtt/ziggurat.cjs) |
| Joins, routing and sleepy devices | [Zigbee state machines](ziggurat-zigbee/src/) | [async driver](ziggurat-driver/src/zigbee_stack/) |
| Radio frames and hardware | [PHY interface](ziggurat-phy/src/) | [MAC and key redaction](fabric-mac/src/lib.rs), [Spinel backend](ziggurat-phy-spinel/src/), [Spinel client](ziggurat-spinel/src/) |
| Simulations and diagnostics | [software radio](ziggurat-sim/) | [distributed tests](ziggurat-sim/tests/distributed.rs) |

The [ESP build](../firmware/esp32-slzb/build.sh) uses the
[embedded static library](ziggurat-ot/). That crate, the
[NCP API](ziggurat-ncp-api/) and [OpenThread radio backend](ziggurat-phy-otlink/)
are outside the default host workspace. See [firmware](../firmware/README.md)
for their target environment.
