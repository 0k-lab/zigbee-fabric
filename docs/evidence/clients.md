# Stock client compatibility

2026-12-14, base `f727fa7`. The pilot [patches dependencies](../../integrations/zigbee2mqtt/stage.cjs)
in a disposable tree. The public [client boundary](../adr/0007-managed-zigbee2mqtt.md)
requires a stock client. A URL selects a transport endpoint. Both ends
must also implement the same protocol and agree on who owns the PAN.

## Zigbee2MQTT

Source review and local adapter selection on Darwin 27.2 arm64, Node
24.13.0. No network connection to a coordinator. The
[HA app v2.14.4-1](https://github.com/zigbee2mqtt/hassio-zigbee2mqtt/blob/v2.14.4-1/zigbee2mqtt/config.json)
restricts its `serial.adapter` option. [Zigbee2MQTT 2.14.4](https://registry.npmjs.org/zigbee2mqtt/2.14.4)
also has an enum and pins [herdsman 11.3.0](https://registry.npmjs.org/zigbee-herdsman/11.3.0).
`Adapter.create` selects compiled-in adapters. No external adapter loader
appeared there or in [11.4.1](https://registry.npmjs.org/zigbee-herdsman/11.4.1).
External device converters run above this layer.

From the repository root, use the [client fixture](../../integrations/zigbee2mqtt/README.md#local-replay)
for supporting dependencies. Extract the unmodified factory and schema
from the npm archives into a separate directory.

```sh
mkdir -p build/consumer-review/herdsman
cd build/consumer-review
for p in zigbee-herdsman-11.3.0 zigbee2mqtt-2.14.4; do
  curl -fsSLo "$p.tgz" "https://registry.npmjs.org/${p%-*}/-/$p.tgz"
done
shasum -a 256 *.tgz
tar -xzf zigbee-herdsman-11.3.0.tgz -C herdsman package/dist package/package.json
tar -xOf zigbee2mqtt-2.14.4.tgz package/dist/util/settings.schema.json > zigbee2mqtt-2.14.4-settings.schema.json
NODE_PATH="$PWD/../zigbee2mqtt/node_modules" node <<'JS'
const assert = require("node:assert/strict");
const {Adapter} = require("./herdsman/package/dist/adapter/adapter.js");
const {findTcpAdapter} = require("./herdsman/package/dist/adapter/adapterDiscovery.js");
const schema = require("./zigbee2mqtt-2.14.4-settings.schema.json");
const path = "tcp://127.0.0.1:19999";
(async () => {
    assert(!schema.properties.serial.properties.adapter.enum.includes("ziggurat"));
    assert.throws(() => findTcpAdapter(path), /Specify valid/);
    assert.equal(findTcpAdapter(path, "ember").adapter, "ember");
    await assert.rejects(Adapter.create({}, {path,adapter:"ziggurat"}, null, {}), /does not exist/);
    console.log("Stock schema + TCP adapter selection OK");
})();
JS
```

Observed `Stock schema + TCP adapter selection OK`. Archive SHA-256 values
were `46aa445e4cea3830fab38ddf967e50aa2069e9bb7fa2a470772f132d60a53ede`
for herdsman and `9f47b4c6d3c2164578260a5a34af4b6d3a7c13d566a3eec3be560936eaefc102`
for Zigbee2MQTT.

Protocol reuse needs a separate feasibility test. In 11.3.0
`ember/adapter/emberAdapter.js` compares an exported network key and can
leave or form a network. `z-stack/adapter/manager.js` checks stored keys
and can recommission. `zoh/adapter/zohAdapter.js` creates a host stack
driving an RCP. None is a transparent transport for a running Fabric PAN.

## ZHA

Source review only. [HA Core 2026.12.0](https://github.com/home-assistant/core/blob/2026.12.0/homeassistant/components/zha/manifest.json)
pins [ZHA 2.5.2](https://pypi.org/project/zha/2.5.2/). Its wheel lists
`RadioType.ziggurat` in `zha/application/const.py` and depends on
[zigpy-ziggurat 1.3.0](https://pypi.org/project/zigpy-ziggurat/1.3.0/).
In `zigpy_ziggurat/zigbee/application.py`, `connect` sends a soft reset.
`start_network` loads and writes network state. The [managed request
filter](../../crates/ziggurat-server/src/main.rs) rejects Reset,
GetNetworkInfo and Configure. Investigate an upstream attach mode that
preserves server ownership before testing against an isolated PAN.

## Staged adapter names

2026-12-14, base `d691eb4` with the adapter changes. On Darwin 27.2 arm64,
Node 24.13.0, run `sh tools/test-client.sh` from the repository root
with the [client prerequisites](../../integrations/zigbee2mqtt/README.md#local-replay).
The disposable patched Zigbee2MQTT 2.14.3 and herdsman 11.2.0 tree accepted
both `fabric` and `ziggurat`. The two names attached to the same synthetic
coordinator identity. Managed frontend fixtures used `fabric` and legacy
ones retained `ziggurat`. All 35 client and five frontend tests passed
(`build/fabric-adapter.log`). No stock package or live installation changed.
