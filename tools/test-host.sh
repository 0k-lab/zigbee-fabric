#!/bin/sh
# Host regression for the development host. Never connect to the home network.
set -eu
cd "$(dirname "$0")/.."
export ZIGGURAT_GIT_VERSION=path1 SOURCE_DATE_EPOCH=1797120000
client="$PWD/build/zigbee2mqtt"
export PHASE3_NODE="$(command -v node)" PHASE3_CLIENT="$client/managed-client.cjs"
cmp integrations/zigbee2mqtt/ziggurat.cjs "$client/node_modules/zigbee-herdsman/dist/adapter/ziggurat.cjs"
cmp integrations/zigbee2mqtt/tests/mqtt.test.cjs "$client/mqtt.test.cjs"
mkdir -p build
export ZLS2_PEER="$PWD/build/path1-zls2-peer"
ap=firmware/esp32-slzb
sh "$ap/tests/build-peer.sh" "$ZLS2_PEER"
sh "$ap/test-host.sh"
node "$ap/tests/test-owner.cjs"
node "$ap/tests/test-release.cjs"
cargo build --offline --locked -p ziggurat-server --bin ziggurat --bin zloe-provision
cargo test --workspace --all-targets --locked --offline --no-fail-fast -- \
    --include-ignored --skip mdns_discovery --test-threads=1
