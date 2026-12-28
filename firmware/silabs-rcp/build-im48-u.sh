#!/bin/sh
# Run from the checkout root or the extracted U kit. No serial access.
set -eu
umask 077
here=$(cd "$(dirname "$0")" && pwd)
: "${SISDK:?Set SISDK to the absolute path of Simplicity SDK 2025.6.3}"
: "${ARM_GCC_DIR:?Set ARM_GCC_DIR to the absolute path of Arm GNU 12.2.Rel1}"
case "$SISDK" in /*) ;; *) exit 2 ;; esac
case "$ARM_GCC_DIR" in /*) ;; *) exit 2 ;; esac
grep -qx 'sdk_version: "2025.6.3"' "$SISDK/simplicity_sdk.slcs"
test "$("$ARM_GCC_DIR/bin/arm-none-eabi-gcc" -dumpfullversion)" = 12.2.1
for tool in python3 slc make commander; do
    command -v "$tool" >/dev/null || { echo "Missing $tool" >&2; exit 1; }
done
name=slzb-mg24u-rcp-im48
out=build/silabs-rcp/native-slzb-mg24u-im48
dest=build/slzb-mg24u-rcp
for dir in build/radio-u "$out" "$dest"; do
    if [ -e "$dir" ]; then echo "Use a clean build directory. Found $dir" >&2; exit 1; fi
done
python3 -IB "$here/stage-slzb-mg24-rcp.py" im48-u "$SISDK" build/radio-u
mkdir -p build/silabs-rcp
slc generate "build/radio-u/$name.slcp" -np -d "$out" -name "$name" \
  --with EFR32MG24A020F1024IM48 -o makefile --sdk "$SISDK" \
  --toolchain toolchain_gcc --toolchain-locations="gcc:$ARM_GCC_DIR" --copy-proj-sources
make -C "$out" -f "$name.Makefile" SDK_PATH="$SISDK" ARM_GCC_DIR="$ARM_GCC_DIR" release
mkdir "$dest"
commander gbl create "$dest/$name.gbl" --app "$out/build/release/$name.s37"
commander gbl parse "$dest/$name.gbl" --app "$dest/$name-roundtrip.s37"
python3 -IB "$here/verify-slzb-mg24-rcp.py" --profile im48-u
