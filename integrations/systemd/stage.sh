#!/bin/sh
# Build a private transfer directory. No local credentials or PAN files.
set -eu
[ "$#" = 1 ] || { echo 'usage: sh integrations/systemd/stage.sh DEST' >&2; exit 2; }
out="$1"
umask 077
mkdir "$out"
out=$(cd "$out" && pwd)
cd "$(dirname "$0")/../.."
src=integrations/systemd
client=build/zigbee2mqtt
bin=target/x86_64-unknown-linux-musl/release
cmp integrations/zigbee2mqtt/package.json "$client/package.json"
cmp integrations/zigbee2mqtt/package-lock.json "$client/package-lock.json"
cmp integrations/zigbee2mqtt/ziggurat.cjs "$client/node_modules/zigbee-herdsman/dist/adapter/ziggurat.cjs"
cp "$src/install.py" "$out/"
printf '%s\n' '#!/bin/sh' 'exec python3 -IB "$(dirname "$0")/install.py" "$@"' > "$out/install.sh"
mkdir -p "$out/stage/bin"
cp "$bin/ziggurat" "$bin/zloe-provision" "$out/stage/bin/"
cp tools/ap-registry.py integrations/zigbee2mqtt/observer/latency.py "$out/stage/bin/"
cp "${NODE_LINUX_X64:?Set NODE_LINUX_X64 to Node 24.24.0 Linux x64}" "$out/stage/bin/node"
cp "$src"/ziggurat*.service "$out/stage/"
mkdir -p "$out/stage/$client"
for script in observe.cjs watch.cjs; do
    cp "integrations/zigbee2mqtt/observer/$script" "$out/stage/$client/"
done
# Keep the tested, patched runtime intact. Drop only dev-only packages and npm metadata.
node -e '
    const client = process.argv[1];
    const {packages} = require("./" + client + "/package-lock.json");
    for (const [path, pkg] of Object.entries(packages)) if (pkg.dev) console.log(client + "/" + path);
' "$client" > "$out/stage/dev-only"
COPYFILE_DISABLE=1 tar -X "$out/stage/dev-only" --exclude=.bin --exclude=.package-lock.json -cf "$out/payload.tar" -C "$out/stage" bin ziggurat@.service ziggurat-z2m@.service \
    ziggurat-observer@.service "$client/observe.cjs" "$client/watch.cjs" \
    -C "$PWD" "$client/node_modules" "$client/package.json" "$client/package-lock.json"
rm "$out/stage/dev-only" "$out/stage/bin/"* "$out/stage/"*.service
rm "$out/stage/$client/"*.cjs
rmdir "$out/stage/$client" "$out/stage/build" "$out/stage/bin" "$out/stage"
(cd "$out" && shasum -a 256 payload.tar > SHA256SUMS)
python3 -IB "$out/install.py" verify
