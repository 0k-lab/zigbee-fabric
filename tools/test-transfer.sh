#!/bin/sh
# Disposable, disconnected network namespace. Only the fixture has NET_ADMIN.
set -eu
cd "$(dirname "$0")/.."
bin="$PWD/target/x86_64-unknown-linux-musl/release"
new="$PWD/coordinator/target/x86_64-unknown-linux-musl/release/fabric-coordinator"
image=node@sha256:c6ad9e9c1d80f6eb607c26b4b0a132ff7a2344fad1c78ea3baa2a7d4c8de6d94
docker run --rm --platform linux/amd64 --network none --read-only --tmpfs /tmp:mode=1777 \
    --cap-add NET_ADMIN -v "$bin/ziggurat:/bin/ziggurat:ro" -v "$bin/zloe-provision:/bin/zloe-provision:ro" \
    -v "$new:/bin/fabric-coordinator:ro" -v "$PWD/tools/test-transfer.cjs:/test.cjs:ro" \
    -v "$PWD/build/zigbee2mqtt/node_modules/ws:/node_modules/ws:ro" "$image" sh -ec '
    for n in 3 4 5; do ip addr add 10.1.2.$n/32 dev lo; done
    exec su node -s /bin/sh -c "cd /tmp && timeout 70 node /test.cjs"'
