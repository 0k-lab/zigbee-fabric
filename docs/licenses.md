# Attribution and licenses

Copyright 2026 kricha. Original Zigbee Fabric code and documentation use
[Apache 2.0](../LICENSE). When redistributing, include the license, retain
applicable notices and identify modified files. For derivative works,
preserve the relevant credits from [NOTICE](../NOTICE) as described in
section 4. A copy of NOTICE in the distribution is one way to do this.

## Sources

| Component | Origin and terms |
| --- | --- |
| Rust stack, ESP32 host and OpenThread glue | [Ziggurat contributors, revision c1cb525](https://github.com/t3hk0d3/ziggurat/tree/c1cb5255f66cc78a7696fbf418152bfaa251fe4a), [Apache 2.0](../LICENSE) |
| [radium 0.7.0](../third_party/radium-0.7.0/) | [MIT](../third_party/radium-0.7.0/LICENSE.txt). This copy disables unsupported 64-bit atomics on Xtensa. |
| [zigbee-herdsman 11.2.0](https://www.npmjs.com/package/zigbee-herdsman/v/11.2.0) | [MIT](../third_party/licenses/zigbee-herdsman.txt) |
| [Zigbee2MQTT 2.14.3](https://www.npmjs.com/package/zigbee2mqtt/v/2.14.3) | [GPL 3.0](../third_party/licenses/zigbee2mqtt.txt) |

The [2026-12-14 import](evidence/path1.md) modifies the workspace, dependency lock, radio
drivers, protocol, stack, server, simulator and firmware. Changes include
authenticated Ethernet transport, durable state, coordinator startup
without a local radio, AP provisioning and distributed tests.

The [integration script](../integrations/zigbee2mqtt/stage.cjs) patches
pinned npm dependencies in a local build directory. Upstream fragments
and packages retain their own licenses. If you distribute a modified
Zigbee2MQTT build, follow the GPL requirements for that distribution,
including corresponding source. Check SDK and dependency terms before
shipping firmware or combined packages.
