#!/bin/sh
# Run after tools/test-client.sh. Use one clean checkout per concurrent build.
set -eu
cd "$(dirname "$0")/.."
umask 077
[ "$#" -le 2 ] || exit 2
# Keep absolute paths from panic messages out of distributable binaries.
remap="--remap-path-prefix=$PWD=/src --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
arch=${1:-}
case "$arch" in
    amd64)
        target=x86_64-unknown-linux-musl
        export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="${CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS:-} $remap"
        node_arch=x64
        sha=e18f625c59096773a08eabc889e41a9b44a265478ca3ad36441b66f8216dde17
        ;;
    arm64)
        target=aarch64-unknown-linux-musl
        export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="${CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUSTFLAGS:-} $remap"
        node_arch=arm64
        sha=1d72b6c0f94bed300f455af7a57c373b1b899cf6768c51176b336a200db5de31
        ;;
    *) echo 'usage: sh tools/package-linux.sh amd64|arm64 [NODE_TAR_XZ]' >&2; exit 2 ;;
esac
name=zigbee-fabric-linux-$arch
out="$PWD/build/release"
mkdir -p "$out"
work=$(mktemp -d "$PWD/build/package-$arch.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
runtime=node-v24.24.0-linux-$node_arch
archive=${2:-"$work/node.tar.xz"}
if [ "$#" = 1 ]; then
    curl -fsSL --retry 3 "https://nodejs.org/dist/v24.24.0/$runtime.tar.xz" -o "$archive"
fi
echo "$sha  $archive" | shasum -a 256 -c -
tar -xJf "$archive" -C "$work" "$runtime/bin/node" "$runtime/LICENSE"

builder=cargo
if [ "$(uname -s)-$(uname -m)" != "Linux-${target%%-*}" ]; then
    builder=cargo-zigbuild
fi
"$builder" build --locked --offline --release --target "$target" -p ziggurat-server --bin zloe-provision
"$builder" build --locked --offline --release --target "$target" --manifest-path coordinator/Cargo.toml --bin fabric-coordinator
bundle="$work/$name"
set -- --standalone
if [ "$arch" = arm64 ]; then
    export NODE_LINUX_ARM64="$work/$runtime/bin/node"
    set -- "$@" --arm64
else
    export NODE_LINUX_X64="$work/$runtime/bin/node"
fi
for binary in "target/$target/release/zloe-provision" "coordinator/target/$target/release/fabric-coordinator"; do
    if LC_ALL=C grep -aFq -e "$PWD/" -e "${CARGO_HOME:-$HOME/.cargo}/" "$binary"; then
        echo "Build path in $binary. Check Rust flag overrides." >&2
        exit 1
    fi
done
sh integrations/systemd/stage.sh "$@" "$bundle"
cp LICENSE NOTICE "$bundle/"
# Keep the getting-started guides together in the extracted package.
mkdir "$bundle/docs"
repo=https://github.com/0k-lab/zigbee-fabric/blob/main
sed -E -e 's@\(\.\./\.\./docs/(quick-start|radios)\.md@(docs/\1.md@g' \
    -e "s@\\(\\.\\./\\.\\./@($repo/@g" \
    -e "s@\\(\\.\\./zigbee2mqtt/@($repo/integrations/zigbee2mqtt/@g" \
    -e "s|\\(([^() ]+\\.service)\\)|($repo/integrations/systemd/\\1)|g" \
    integrations/systemd/README.md > "$bundle/README.md"
for guide in quick-start.md quick-start.uk.md radios.md; do
    sed -E -e 's@\(\.\./integrations/systemd/README\.md\)@(../README.md)@g' \
        -e "s@\\(\\.\\./(crates|firmware|tools)/@($repo/\\1/@g" \
        -e "s@\\((evidence/|operations\\.md|hardware\\.md)@($repo/docs/\\1@g" \
        "docs/$guide" > "$bundle/docs/$guide"
done
mkdir "$bundle/docker"
cp integrations/docker/Dockerfile* integrations/docker/compose.yaml integrations/docker/init.py integrations/docker/setup.sh "$bundle/docker/"
mkdir "$bundle/licenses"
cp third_party/licenses/*.txt "$bundle/licenses/"
# Ship the unmodified MPL source alongside its notice, even for offline users.
serial=serialport-4.10.1.crate
cp "${CARGO_HOME:-$HOME/.cargo}"/registry/cache/index.crates.io-*/"$serial" "$bundle/licenses/$serial"
echo "6ba5f8f29aa20853c4e3e85a33ec580eb66be1f057142e77a333834a318bacf2  $bundle/licenses/$serial" | shasum -a 256 -c -
cp "$work/$runtime/LICENSE" "$bundle/licenses/node.txt"
cp third_party/radium-0.7.0/LICENSE.txt "$bundle/licenses/radium.txt"
python3 -B tools/rust-notices.py "$target" > "$bundle/licenses/rust.txt"

# The broker lives only on the test mount. No route to an actual PAN.
docker run --rm --network none --platform "linux/$arch" --read-only \
    --tmpfs /tmp:exec,mode=1777,size=768m --sysctl net.ipv4.ip_nonlocal_bind=1 \
    -v "$bundle:/bundle:ro" -v "$PWD/build/zigbee2mqtt:/test-client:ro" \
    -v "$PWD/integrations/systemd:/check:ro" \
    python@sha256:168d3a5d10f2152f8e8d77b6843ac82c22a846cfefeef7afdf9aa630404e82a7 \
    python3 -IB /check/test-install.py /bundle
sh tools/release-tar.sh -czf "$work/$name.tar.gz" -C "$work" "$name"
mv "$work/$name.tar.gz" "$out/"
(cd "$out" && shasum -a 256 "$name.tar.gz")
