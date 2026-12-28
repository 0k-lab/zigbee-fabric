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
source_archive zigbee-on-host-0.3.4 Nerivec/zigbee-on-host 1321b316600df2776f5d86055b406576abc0d3be \
    93fd8399e0345bca4e0005c8ff94e3bb832387305e9d29986a4730c4b30516d8

# The frontend tag marks every path export-ignore. GitHub's tarball is empty.
# Override only the archive filter in a disposable bare repo. Never execute the frontend bundle.
rev=4a21fb2780a3a26847ee96a98c49dc3f793c2998
repo="$work/frontend.git"
git init -q --bare "$repo"
git -C "$repo" fetch -q --depth=1 https://github.com/nurikk/zigbee2mqtt-frontend.git "$rev"
test "$(git -C "$repo" rev-parse FETCH_HEAD)" = "$rev"
mkdir -p "$repo/info"
echo '* -export-ignore' > "$repo/info/attributes"
frontend=zigbee2mqtt-frontend-0.9.21
git -C "$repo" archive --format=tar --prefix="$frontend/" -o "$work/frontend.tar" "$rev"
tar -xf "$work/frontend.tar" -C "$work"
node tools/frontend-locales.cjs "$work/$frontend"
cat > "$work/$frontend/FABRIC-SOURCE.txt" <<EOF
Upstream revision $rev. Zigbee Fabric restored the 23 editable
locale files on 2026-12-29 from the locked 0.9.21 npm release using
tools/frontend-locales.cjs. Keep them in place of the POEditor download
and trim steps. Use the pinned pnpm lockfile and run pnpm build.
EOF
sh tools/release-tar.sh -czf "$work/$frontend-source.tar.gz" -C "$work" "$frontend"
# A changed GPL dependency must have a matching source archive before upload.
python3 - "$work" <<'PYTHON'
import json, pathlib, sys
packages = json.loads(pathlib.Path("integrations/zigbee2mqtt/package-lock.json").read_text())["packages"]
for path, pkg in packages.items():
    if path and not pkg.get("dev") and pkg.get("license", "").startswith("GPL-"):
        name = path.split("node_modules/")[-1]
        archive = pathlib.Path(sys.argv[1]) / f"{name}-{pkg['version']}-source.tar.gz"
        if not archive.is_file():
            sys.exit(f"Missing source archive for {path} {pkg['version']}")
PYTHON
for archive in "$work/"*-source.tar.gz; do
    tar -tzf "$archive" > "$work/paths"
    grep -Eq '/(src|lib)/.+[.](ts|tsx|rs)$' "$work/paths" || { echo "Missing sources in $archive" >&2; exit 1; }
done
mv "$work/"*-source.tar.gz "$out/"
