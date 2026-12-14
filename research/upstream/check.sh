#!/bin/sh
# From the Fabric root, pass a Git checkout containing the pinned zigpy/ziggurat commit.
set -eu
umask 077
rev=86662bd97e0c3bee7b78306281dbdbe928edd01b
src=${1:?Usage: sh research/upstream/check.sh PATH_TO_ZIGGURAT}
mkdir -p build
out=$(mktemp -d build/upstream.XXXXXX)
echo "Isolated workspace: $out"
mkdir -p "$out/dev" "$out/probe/src" "$out/probe/tests" "$out/state"
git -C "$src" archive "$rev" Cargo.toml Cargo.lock crates > "$out/source.tar"
tar -xf "$out/source.tar" -C "$out/dev"

# Only the disposable copies of Fabric code receive the RadioPhy port.
cp crates/ziggurat-phy-zloe/src/*.rs "$out/probe/src/"
cp crates/ziggurat-sim/src/lib.rs "$out/probe/tests/medium.rs"
cp research/upstream/public.rs "$out/probe/tests/"
git apply --directory="$out/probe" research/upstream/fabric.patch
cp Cargo.lock "$out/probe/"
{
    cat <<'TOML'
[workspace]
[package]
name = "fabric-probe"
version = "0.0.0"
edition = "2024"
publish = false

[dependencies]
ziggurat-ieee-802154 = { path = "../dev/crates/ziggurat-ieee-802154" }
ziggurat-phy = { path = "../dev/crates/ziggurat-phy" }
TOML
    sed -n '/^\[dependencies\]/,/^\[dev-dependencies\]/{
        /^\[dependencies\]/d
        /^ziggurat-/d
        p
    }' crates/ziggurat-phy-zloe/Cargo.toml
    cat <<'TOML'
ziggurat-sim = { path = "../dev/crates/ziggurat-sim" }
ziggurat-driver = { path = "../dev/crates/ziggurat-driver" }
tokio = { version = "1", features = ["rt-multi-thread"] }
TOML
} > "$out/probe/Cargo.toml"

# Reuse cached dependencies. Resolve the different set of local crates only in the copy.
export TMPDIR="$PWD/$out/state"
(
    cd "$out/probe"
    cargo test --offline --test public --no-run
    cargo test --offline --locked --test public -- --nocapture
)
mkdir "$out/reference"
tar -xf "$out/source.tar" -C "$out/reference"
diff -qr "$out/reference" "$out/dev"
echo "Verified unchanged zigpy/ziggurat $rev"
