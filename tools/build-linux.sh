#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if [ "${1:-}" = "--amd64" ]; then
    # Release binaries for an x86-64 guest. Keep the real source revision.
    exec cargo-zigbuild build --offline --locked --release --target x86_64-unknown-linux-musl \
        -p ziggurat-server --bin ziggurat --bin zloe-provision --bin zloe-handover
fi
[ "$#" = 0 ] || { echo 'usage: sh tools/build-linux.sh [--amd64]' >&2; exit 2; }
export ZIGGURAT_GIT_VERSION=path1 SOURCE_DATE_EPOCH=1797120000
cargo-zigbuild build --offline --locked --target aarch64-unknown-linux-musl -p ziggurat-server --bin ziggurat --bin zloe-provision --bin zloe-handover
cargo-zigbuild test --offline --locked --target aarch64-unknown-linux-musl -p ziggurat-sim --test distributed --no-run --message-format=json >target/path1-sim.json
python3 -B - <<'PY'
import json, shutil
with open("target/path1-sim.json") as log:
    executable, = (m["executable"] for m in map(json.loads, log)
                   if m.get("executable") and m["target"]["name"] == "distributed")
shutil.copy2(executable, "target/aarch64-unknown-linux-musl/debug/distributed")
PY
