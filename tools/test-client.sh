#!/bin/sh
# Disposable client install for the simulated adapter, broker and TLS tests.
set -eu
cd "$(dirname "$0")/.."
src="$PWD/integrations/zigbee2mqtt"
out="$PWD/build/zigbee2mqtt"
node -e 'if (process.versions.node.split(".")[0] !== "24") throw Error("Use Node 24 LTS")'
mkdir -p "$out"
cp "$src"/package*.json "$src"/tests/*.cjs "$src"/observer/*.cjs "$src"/observer/panel.html "$out/"
cd "$out"
npm ci --include=dev --ignore-scripts --no-audit --no-fund
node "$src/stage.cjs" --test
node --test adapter.test.cjs models.test.cjs mqtt.test.cjs observe.test.cjs panel.test.cjs
node --test frontend.test.cjs
