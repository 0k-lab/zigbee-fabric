#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
bin="$PWD/target/aarch64-unknown-linux-musl/debug"
modules="$PWD/build/zigbee2mqtt/node_modules"
js="$PWD/integrations/zigbee2mqtt"
cmp "$js/ziggurat.cjs" "$modules/zigbee-herdsman/dist/adapter/ziggurat.cjs"
image=node@sha256:c6ad9e9c1d80f6eb607c26b4b0a132ff7a2344fad1c78ea3baa2a7d4c8de6d94
platform=linux/arm64
target=aarch64-unknown-linux-musl
if [ "${1:-}" = "--amd64" ]; then
    shift
    platform=linux/amd64
    target=x86_64-unknown-linux-musl
    bin="$PWD/target/$target/release"
fi
mode=
if [ "${1:-}" = "--standalone" ]; then
    shift
    mode=--standalone
    host="$PWD/coordinator/target/$target/release/fabric-coordinator"
    test -x "$host" || { echo "Build fabric-coordinator for $target first" >&2; exit 1; }
elif [ "$platform" = linux/amd64 ]; then
    docker run --rm --platform "$platform" --network none --read-only --tmpfs /tmp:mode=1777 --user 1000:1000 \
        -v "$bin/ziggurat:/usr/local/bin/ziggurat:ro" -v "$bin/zloe-provision:/usr/local/bin/zloe-provision:ro" \
        -v "$PWD/integrations/systemd:/check:ro" \
        python@sha256:168d3a5d10f2152f8e8d77b6843ac82c22a846cfefeef7afdf9aa630404e82a7 python3 -IB /check/test-service.py
else
    # Separate processes exercise all three accelerated PANs concurrently.
    docker run --rm --platform "$platform" --network none --read-only --tmpfs /tmp:mode=1777 --user 1000:1000 \
        -v "$bin/distributed:/srv/distributed:ro" "$image" sh -ec '
        /srv/distributed --exact mixed_psk_isolated_router_join & a=$!
        /srv/distributed --exact mixed_psk_isolated_child_join_partition_and_recovery & b=$!
        /srv/distributed --exact managed_two_zones_join_and_exchange & c=$!
        wait "$a"
        wait "$b"
        wait "$c"'
fi
cpus=
if [ "${1:-}" = "--pressure" ]; then
    cpus=${2:-0}
    if ! [ "$cpus" -gt 0 ] || ! [ "${5:-0}" -gt 1 ]; then
        echo 'usage: --pressure CPUS APS DEVICES_PER_AP ROUNDS (at least two rounds)' >&2
        exit 2
    fi
    shift 2
fi
aps=${1:-12}
devices=${2:-0}
rounds=${3:-1}
if [ -n "$mode" ] && { ! [ "$aps" -ge 2 ] || ! [ "$devices" -gt 0 ]; }; then
    echo 'usage: [--amd64] --standalone [--pressure CPUS] APS DEVICES_PER_AP [ROUNDS]' >&2
    exit 2
fi
storage=--tmpfs=/tmp:mode=1777
# Repeated runs use an anonymous Linux volume. Docker removes it with the container.
if [ "$rounds" -gt 1 ]; then storage=--volume=/tmp; fi
set --
if [ -n "$cpus" ]; then
    set -- --cpus="$cpus" --memory=384m --memory-swap=384m -e ZIGGURAT_TEST_PRESSURE=1
fi
if [ -n "$mode" ]; then
    set -- "$@" -v "$host:/srv/fabric-coordinator:ro"
else
    set -- "$@" -v "$bin/ziggurat:/srv/ziggurat:ro" -v "$bin/zloe-provision:/srv/zloe-provision:ro" \
        -v "$bin/zloe-handover:/srv/zloe-handover:ro"
fi
docker run --rm --platform "$platform" --network none --read-only "$storage" --user 1000:1000 "$@" \
    -v "$modules:/app/node_modules:ro" -v "$js/tests/mqtt.test.cjs:/app/mqtt.test.cjs:ro" \
    -v "$js/tests/fixture.cjs:/app/fixture.cjs:ro" -v "$PWD/tools/multi-ap.cjs:/app/multi-ap.cjs:ro" \
    -w /app "$image" \
    node multi-ap.cjs "$aps" "$devices" "$rounds" "$mode"
