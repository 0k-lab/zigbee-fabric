#!/bin/sh
# Exercise the public router with disposable files from the actual provisioner.
set -eu
cd "$(dirname "$0")/.."
umask 077
work=$(mktemp -d "${TMPDIR:-/tmp}/slzb-kit.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
eui=02000000000000ab
export FABRIC_TEST_KIT="$work/pan/$eui"
"${FABRIC_PROVISIONER:-target/debug/zloe-provision}" --new-standalone \
    --importer "${FABRIC_IMPORTER:-$PWD/coordinator/target/debug/fabric-coordinator}" \
    --fabric "$work/pan" --output "$FABRIC_TEST_KIT" --router-eui "$eui" \
    --router-nwk 3141 --coordinator-eui 0200000000000001 --coordinator-ip 10.2.3.4 --channel 25
cargo test --locked --offline --manifest-path experiments/esp-public/Cargo.toml --workspace --lib
