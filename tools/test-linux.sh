#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
bin="$PWD/target/aarch64-unknown-linux-musl/debug"
modules="$PWD/build/zigbee2mqtt/node_modules"
js="$PWD/integrations/zigbee2mqtt"
cmp "$js/ziggurat.cjs" "$modules/zigbee-herdsman/dist/adapter/ziggurat.cjs"
image=node@sha256:c6ad9e9c1d80f6eb607c26b4b0a132ff7a2344fad1c78ea3baa2a7d4c8de6d94
# Separate processes exercise all three accelerated PANs concurrently.
docker run --rm --network none --read-only --tmpfs /tmp:mode=1777 --user 1000:1000 \
    -v "$bin/distributed:/srv/distributed:ro" "$image" sh -ec '
    /srv/distributed --exact mixed_psk_isolated_router_join & a=$!
    /srv/distributed --exact mixed_psk_isolated_child_join_partition_and_recovery & b=$!
    /srv/distributed --exact managed_two_zones_join_and_exchange & c=$!
    wait "$a"
    wait "$b"
    wait "$c"'
docker run --rm --network none --read-only --tmpfs /tmp:mode=1777 --user 1000:1000 \
    -v "$bin/ziggurat:/srv/ziggurat:ro" -v "$bin/zloe-provision:/srv/zloe-provision:ro" \
    -v "$modules:/app/node_modules:ro" -v "$js/tests/mqtt.test.cjs:/app/mqtt.test.cjs:ro" \
    -v "$js/tests/fixture.cjs:/app/fixture.cjs:ro" -v "$PWD/tools/multi-ap.cjs:/app/multi-ap.cjs:ro" \
    -w /app "$image" \
    node multi-ap.cjs "${1:-12}" "${2:-0}"
