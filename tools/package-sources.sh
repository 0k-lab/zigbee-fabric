#!/bin/sh
# Attach the exact project tree, patch scripts and pinned upstream GPL sources.
set -eu
cd "$(dirname "$0")/.."
umask 077
out="$PWD/build/release"
mkdir -p "$out"
work=$(mktemp -d "$PWD/build/source.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
git archive --format=tar.gz --prefix=zigbee-fabric/ -o "$work/zigbee-fabric-source.tar.gz" "${1:-HEAD}"
source_archive() {
    filename="$work/$1-source.tar.gz"
    curl -fsSL --retry 3 "https://codeload.github.com/$2/tar.gz/$3" -o "$filename"
    echo "$4  $filename" | shasum -a 256 -c -
}
source_archive zigbee2mqtt-2.14.4 Koenkk/zigbee2mqtt 11eb3b11ecf942e1668ffefa250dc039734e30c6 \
    5489b0552e44ef8eda84255c107d9e6ca9a42089d2517645943472be139baeb4
source_archive zigbee2mqtt-windfront-2.15.5 Nerivec/zigbee2mqtt-windfront eedbc739829fa2eb2e9ce2a167081169c3d8f5f0 \
    bb4bb5233e9628fc6f9ce9b2f19eb40f6a9da569e7f597f71793fbdf600ff24d
mv "$work/"*-source.tar.gz "$out/"
