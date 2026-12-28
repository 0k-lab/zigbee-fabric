#!/bin/sh
# Modified for Zigbee Fabric by kricha in 2026.
set -eu

HERE="$(cd "$(dirname "$0")" && pwd)"
ZIGGURAT="$(cd "$HERE/../.." && pwd)"
: "${IDF_PATH:?Set IDF_PATH to ESP-IDF 5.5.6}"
: "${IDF_TOOLS_PATH:?Set IDF_TOOLS_PATH to the installed ESP-IDF tools}"
: "${ESP_RUST:?Set ESP_RUST to the Xtensa Rust toolchain}"
CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
profile="${1:-u}"
manifest="$ZIGGURAT/crates/ziggurat-ot/Cargo.toml"
public=OFF
case "$profile" in
    u|u-public)
        rust_target=xtensa-esp32s3-none-elf
        idf_target=esp32s3
        sdkconfig_defaults=sdkconfig.u.defaults
        sdkconfig="$HERE/sdkconfig.u"
        build_dir="$HERE/build-u"
        board_define=1
        if [ "$profile" = u-public ]; then
            public=ON
            remap="--remap-path-prefix=$ZIGGURAT=/fabric --remap-path-prefix=$CARGO_HOME=/cargo --remap-path-prefix=$ESP_RUST=/rust"
            export CARGO_TARGET_XTENSA_ESP32S3_NONE_ELF_RUSTFLAGS="${CARGO_TARGET_XTENSA_ESP32S3_NONE_ELF_RUSTFLAGS:-} $remap"
            manifest="$ZIGGURAT/experiments/esp-public/Cargo.toml"
            build_dir="$HERE/build-u-public"
        fi
        ;;
    non-u)
        rust_target=xtensa-esp32-none-elf
        idf_target=esp32
        sdkconfig_defaults=sdkconfig.defaults
        sdkconfig="$HERE/sdkconfig.non-u"
        build_dir="$HERE/build-non-u"
        board_define=0
        ;;
    *)
        echo "usage: $0 [u|u-public|non-u]" >&2
        exit 2
        ;;
esac

radio=OFF
if [ -n "${FABRIC_MG24_SHA256:-}" ]; then
    if [ "$public" != ON ] || [ -z "${FABRIC_OWNER_KEY:-}" ]; then
        echo "MG24 maintenance requires u-public and an owner pin" >&2
        exit 2
    fi
    mkdir -p "$build_dir"
    (cd "$ZIGGURAT" && python3 -B firmware/silabs-rcp/verify-slzb-mg24-rcp.py \
        --profile im48-u --sha256 "$FABRIC_MG24_SHA256" --ota-header "$build_dir/mg24_image.h")
    radio=ON
fi

export IDF_PATH IDF_TOOLS_PATH CARGO_HOME
export RUSTC="$ESP_RUST/bin/rustc"
export RUSTDOC="$ESP_RUST/bin/rustdoc"
export IDF_TARGET="$idf_target"
export SLZB_BOARD_U="$board_define"
export ZIGGURAT_RUST_TARGET="$rust_target"

export CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}"
"$ESP_RUST/bin/cargo" build -Zbuild-std=core,alloc --locked --release \
    --manifest-path "$manifest" \
    --target "$rust_target" --features esp-idf,zloe

OT_SRC="$IDF_PATH/components/openthread"
OT_DST="$HERE/components/openthread"
rm -rf "$OT_DST"
mkdir -p "$OT_DST"
for entry in "$OT_SRC"/*; do
    name="$(basename "$entry")"
    case "$name" in
        openthread|lib) ln -s "$entry" "$OT_DST/$name" ;;
        *) cp -R "$entry" "$OT_DST/$name" ;;
    esac
done
cp "$ZIGGURAT/firmware/glue/ziggurat_glue.cpp" "$OT_DST/src/ziggurat_glue.cpp"

export IDF_PATH_FORCE=1  # Ubuntu sh cannot derive the path from BASH_SOURCE.
. "$IDF_PATH/export.sh" >/dev/null
cd "$HERE"
idf.py -B "$build_dir" -D FABRIC_PUBLIC_AP="$public" -D FABRIC_MG24_OTA="$radio" -D FABRIC_OWNER_KEY="${FABRIC_OWNER_KEY:-}" -D FABRIC_RELEASE_KEY="${FABRIC_RELEASE_KEY:-}" \
    -D FABRIC_RELEASE_BUILD="${FABRIC_RELEASE_BUILD:-}" -D SDKCONFIG_DEFAULTS="$sdkconfig_defaults" \
    -D SDKCONFIG="$sdkconfig" build
idf.py -B "$build_dir" size
shasum -a 256 "$build_dir"/ziggurat_*.bin "$build_dir"/ota_data_initial.bin "$build_dir"/bootloader/bootloader.bin \
    "$build_dir"/partition_table/partition-table.bin
