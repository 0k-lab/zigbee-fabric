#!/bin/sh
# Host regression for the development host. Never connect to the home network.
set -eu
cd "$(dirname "$0")/.."
export ZIGGURAT_GIT_VERSION=path1 SOURCE_DATE_EPOCH=1797120000
client="$PWD/build/zigbee2mqtt"
: "${MBEDTLS_INCLUDE:?Set MBEDTLS_INCLUDE to the directory containing mbedtls headers}"
: "${MBEDCRYPTO_LIB:?Set MBEDCRYPTO_LIB to the compiled libmbedcrypto.a}"
export PHASE3_NODE="$(command -v node)" PHASE3_CLIENT="$client/managed-client.cjs"
cmp integrations/zigbee2mqtt/ziggurat.cjs "$client/node_modules/zigbee-herdsman/dist/adapter/ziggurat.cjs"
cmp integrations/zigbee2mqtt/tests/mqtt.test.cjs "$client/mqtt.test.cjs"
mkdir -p build
export ZLS2_PEER="$PWD/build/path1-zls2-peer"
ap=firmware/esp32-slzb
cc -std=c17 -Wall -Wextra -Werror -I"$ap/main" \
    -I"$MBEDTLS_INCLUDE" \
    "$ap/main/secure_zloe_crypto.c" "$ap/main/secure_zloe_codec.c" \
    "$ap/tests/zls2_peer.c" "$MBEDCRYPTO_LIB" -o "$ZLS2_PEER"
sh "$ap/test-host.sh"
node "$ap/tests/test-owner.cjs"
cargo build --offline --locked -p ziggurat-server --bin ziggurat --bin zloe-provision
cargo test --workspace --all-targets --locked --offline --no-fail-fast -- \
    --include-ignored --skip mdns_discovery --test-threads=1
