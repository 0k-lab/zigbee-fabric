#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
export ZIGGURAT_GIT_VERSION=path1 SOURCE_DATE_EPOCH=1797120000
cargo-zigbuild build --offline --locked --target aarch64-unknown-linux-musl -p ziggurat-server --bin ziggurat --bin zloe-provision
cargo-zigbuild test --offline --locked --target aarch64-unknown-linux-musl -p ziggurat-sim --test distributed --no-run --message-format=json >target/path1-sim.json
python3 -B - <<'PY'
import json, shutil
with open("target/path1-sim.json") as log:
    executable, = (m["executable"] for m in map(json.loads, log)
                   if m.get("executable") and m["target"]["name"] == "distributed")
shutil.copy2(executable, "target/aarch64-unknown-linux-musl/debug/distributed")
PY
