#!/bin/sh
# Build a private transfer directory. No local credentials or PAN files.
set -eu
host=ziggurat
if [ "${1:-}" = --standalone ]; then host=fabric-coordinator; shift; fi
target=x86_64-unknown-linux-musl
if [ "${1:-}" = --arm64 ]; then
    target=aarch64-unknown-linux-musl
    node_linux=${NODE_LINUX_ARM64:?Set NODE_LINUX_ARM64 to Node 24.24.0 Linux arm64}
    shift
else
    node_linux=${NODE_LINUX_X64:?Set NODE_LINUX_X64 to Node 24.24.0 Linux x64}
fi
[ "$#" = 1 ] || { echo 'usage: sh integrations/systemd/stage.sh [--standalone] [--arm64] DEST' >&2; exit 2; }
out="$1"
umask 077
mkdir "$out"
out=$(cd "$out" && pwd)
cd "$(dirname "$0")/../.."
src=integrations/systemd
client=build/zigbee2mqtt
bin=target/$target/release
cmp integrations/zigbee2mqtt/package.json "$client/package.json"
cmp integrations/zigbee2mqtt/package-lock.json "$client/package-lock.json"
cmp integrations/zigbee2mqtt/ziggurat.cjs "$client/node_modules/zigbee-herdsman/dist/adapter/ziggurat.cjs"
cp "$src/install.py" "$out/"
printf '%s\n' '#!/bin/sh' 'exec python3 -IB "$(dirname "$0")/install.py" "$@"' > "$out/install.sh"
mkdir -p "$out/stage/bin"
if [ "$host" = fabric-coordinator ]; then
    cp "coordinator/$bin/$host" "$out/stage/bin/"
    sed 's/ZIGGURAT_LIGHTING=1/ZIGGURAT_ZCL=1/' "$src/ziggurat-z2m@.service" > "$out/stage/ziggurat-z2m@.service"
else
    cp "$bin/$host" "$out/stage/bin/"
    cp "$src/ziggurat-z2m@.service" "$out/stage/"
fi
cp "$src/$host@.service" "$out/stage/ziggurat@.service"
cp "$src/ziggurat-observer@.service" "$out/stage/"
cp "$bin/zloe-provision" "$out/stage/bin/"
cp tools/ap-registry.py integrations/zigbee2mqtt/observer/latency.py "$out/stage/bin/"
cp "$node_linux" "$out/stage/bin/node"
mkdir -p "$out/stage/$client"
for script in observe.cjs watch.cjs panel.cjs panel.html; do
    cp "integrations/zigbee2mqtt/observer/$script" "$out/stage/$client/"
done
# Keep the tested, patched runtime intact. Drop only dev-only packages and npm metadata.
node -e '
    const client = process.argv[1];
    const {packages} = require("./" + client + "/package-lock.json");
    for (const [path, pkg] of Object.entries(packages)) if (pkg.dev) console.log(client + "/" + path);
' "$client" > "$out/stage/dev-only"
sh tools/release-tar.sh -X "$out/stage/dev-only" --exclude=.bin --exclude=.package-lock.json -cf "$out/payload.tar" -C "$out/stage" bin ziggurat@.service ziggurat-z2m@.service \
    ziggurat-observer@.service "$client/observe.cjs" "$client/watch.cjs" "$client/panel.cjs" "$client/panel.html" \
    -C "$PWD" "$client/node_modules" "$client/package.json" "$client/package-lock.json"
rm "$out/stage/dev-only" "$out/stage/bin/"* "$out/stage/"*.service
rm "$out/stage/$client/"*.cjs "$out/stage/$client/panel.html"
rmdir "$out/stage/$client" "$out/stage/build" "$out/stage/bin" "$out/stage"
(cd "$out" && shasum -a 256 payload.tar > SHA256SUMS)
python3 -IB "$out/install.py" verify
