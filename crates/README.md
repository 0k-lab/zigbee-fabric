# Rust source map

Start at [server startup](ziggurat-server/src/main.rs) for the Linux
coordinator or [distributed tests](ziggurat-sim/tests/distributed.rs)
for a complete simulated exchange. The [workspace manifest](../Cargo.toml)
defines host builds. Run the [development checks](../tools/README.md)
from the repository root.

| Working on | Open first | Related code |
| --- | --- | --- |
| Experimental coordinator on public Ziggurat | [Separate workspace](../coordinator/) | [Loopback test](../coordinator/src/tests.rs) |
| AP membership and persistent state | [server fabric](ziggurat-server/src/fabric.rs) | [AP provisioning CLI](ziggurat-server/src/bin/zloe-provision.rs) |
| Ethernet transport | [ziggurat-phy-zloe](ziggurat-phy-zloe/src/) | [shared ZLOE logic](ziggurat-zloe-core/src/) |
| Linux AP | [headless router](ziggurat-server/src/bin/ziggurat-ap.rs) | [pinned RCP](ziggurat-phy-spinel/src/access_point.rs) |
| Client requests | [binary protocol](ziggurat-protocol/src/) | [WebSocket server](ziggurat-server/src/), [Zigbee2MQTT adapter](../integrations/zigbee2mqtt/ziggurat.cjs) |
| Joins, routing and sleepy devices | [Zigbee state machines](ziggurat-zigbee/src/) | [async driver](ziggurat-driver/src/zigbee_stack/), [runtime](ziggurat-runtime/src/) |
| Radio frames and hardware | [PHY interface](ziggurat-phy/src/) | [802.15.4 codec](ziggurat-ieee-802154/src/), [Spinel backend](ziggurat-phy-spinel/src/), [Spinel client](ziggurat-spinel/src/) |
| Simulations and diagnostics | [software radio](ziggurat-sim/) | [distributed tests](ziggurat-sim/tests/distributed.rs) |

The [ESP build](../firmware/esp32-slzb/build.sh) uses the
[embedded static library](ziggurat-ot/). That crate, the
[NCP API](ziggurat-ncp-api/) and [OpenThread radio backend](ziggurat-phy-otlink/)
are outside the default host workspace. See [firmware](../firmware/README.md)
for their target environment.
