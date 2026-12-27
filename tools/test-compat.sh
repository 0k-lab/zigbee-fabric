#!/bin/sh
# Run the two pinned stacks in separate processes with synthetic credentials.
set -eu
cd "$(dirname "$0")/.."
export ZIGGURAT_GIT_VERSION=path1 SOURCE_DATE_EPOCH=1797120000
client="$PWD/build/zigbee2mqtt"
cmp integrations/zigbee2mqtt/ziggurat.cjs "$client/node_modules/zigbee-herdsman/dist/adapter/ziggurat.cjs"
cmp integrations/zigbee2mqtt/observer/observe.cjs "$client/observe.cjs"
export FABRIC_MQTT="$client/mqtt.test.cjs"
cmp integrations/zigbee2mqtt/tests/mqtt.test.cjs "$FABRIC_MQTT"
cmp integrations/zigbee2mqtt/tests/fixture.cjs "$client/fixture.cjs"
export FABRIC_CLIENT="$client/fabric-client.cjs"
cp integrations/zigbee2mqtt/tests/fabric-client.cjs "$FABRIC_CLIENT"
mkdir -p build
out=$(mktemp -d "$PWD/build/compat.XXXXXX")
trap 'rm -rf "$out"' EXIT
export ZLS2_PEER="$out/zls2-peer"
sh firmware/esp32-slzb/tests/build-peer.sh "$ZLS2_PEER"
metadata="$out/artifacts.json"
cargo test --offline --locked -p ziggurat-sim --features loopback-test --test distributed --no-run --message-format=json-render-diagnostics > "$metadata"
FABRIC_PILOT_PEER=$(python3 -c 'import json, sys
print(next(m["executable"] for m in map(json.loads, sys.stdin) if m.get("executable") and m["target"]["name"] == "distributed"))' < "$metadata")
export FABRIC_PILOT_PEER
for trial in tests::compat::pilot_ap_compatibility tests::compat::plug::mqtt_plug_recovery; do
    cargo test --offline --locked --manifest-path coordinator/Cargo.toml --bin fabric-coordinator \
        "$trial" -- --ignored --exact --nocapture
done
