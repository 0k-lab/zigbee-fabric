# Attribution and licenses

Copyright 2026 kricha. Original Zigbee Fabric code and documentation use
[Apache 2.0](../LICENSE). When redistributing, include the license, retain
applicable notices and identify modified files. For derivative works,
preserve the relevant credits from [NOTICE](../NOTICE) as described in
section 4. A copy of NOTICE in the distribution is one way to do this.

## Sources

| Component | Origin and terms |
| --- | --- |
| Imported Rust stack and firmware base | [Ziggurat contributors, revision e961a37](https://github.com/t3hk0d3/ziggurat/tree/e961a37f30ef062154e1f77a2ac66375c1542887), [local adaptations](evidence/upstream.md#source-history), [Apache 2.0](../LICENSE) |
| Coordinator and AP dependencies, adapted test fixture | [Ziggurat driver, stack and simulator, revision 86662bd](https://github.com/zigpy/ziggurat/tree/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates), [Apache 2.0](../LICENSE) |
| [radium 0.7.0](../third_party/radium-0.7.0/) | [MIT](../third_party/radium-0.7.0/LICENSE.txt). This copy disables unsupported 64-bit atomics on Xtensa. |
| [zigbee-herdsman 11.3.0](https://www.npmjs.com/package/zigbee-herdsman/v/11.3.0) | [MIT](../third_party/licenses/zigbee-herdsman.txt) |
| [zigbee-herdsman-converters 26.139.0](https://www.npmjs.com/package/zigbee-herdsman-converters/v/26.139.0) | [MIT](../third_party/licenses/zigbee-herdsman-converters.txt) |
| [Zigbee2MQTT 2.14.4](https://www.npmjs.com/package/zigbee2mqtt/v/2.14.4) | [GPL 3.0](../third_party/licenses/zigbee2mqtt.txt) |
| [WindFront 2.15.5](https://www.npmjs.com/package/zigbee2mqtt-windfront/v/2.15.5) | [GPL 3.0 or later](../third_party/licenses/zigbee2mqtt-windfront.txt). The staged build modifies Home and device LQI badges and the activity filter. |

The [2026-12-14 import](evidence/path1.md) modifies the workspace, dependency lock, radio
drivers, protocol, stack, server, simulator and firmware. Changes include
authenticated Ethernet transport, durable state, coordinator startup
without a local radio, AP provisioning and distributed tests.

The [integration script](../integrations/zigbee2mqtt/stage.cjs) patches
pinned npm dependencies in a local build directory. Upstream fragments
and packages retain their own licenses. If you distribute a modified
Zigbee2MQTT or WindFront build, follow the GPL requirements for that distribution,
including corresponding source. Check SDK and dependency terms before
shipping firmware or combined packages.

The [source packager](../tools/package-sources.sh) accompanies the Linux
archives with the project tree and the upstream
[Zigbee2MQTT 2.14.4](https://github.com/Koenkk/zigbee2mqtt/tree/11eb3b11ecf942e1668ffefa250dc039734e30c6)
and [WindFront 2.15.5](https://github.com/Nerivec/zigbee2mqtt-windfront/tree/eedbc739829fa2eb2e9ce2a167081169c3d8f5f0)
sources. Revisions checked on 2026-12-27 against the packaged
`dist/.hash` and npm `gitHead` respectively. The project archive contains
the lockfile, adapter, patch scripts and build instructions. Keep the source
pins in step with dependency changes. Review the full corresponding source
and transitive notices before publication.
