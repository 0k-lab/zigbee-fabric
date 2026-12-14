#!/bin/sh
set -eu
ap="$(dirname "$0")/.."
: "${MBEDTLS_INCLUDE:?Set MBEDTLS_INCLUDE to the directory containing mbedtls headers}"
: "${MBEDCRYPTO_LIB:?Set MBEDCRYPTO_LIB to the compiled libmbedcrypto.a}"
cc -std=c17 -Wall -Wextra -Werror -I"$ap/main" \
    -I"$MBEDTLS_INCLUDE" \
    "$ap/main/secure_zloe_crypto.c" "$ap/main/secure_zloe_codec.c" \
    "$ap/tests/zls2_peer.c" "$MBEDCRYPTO_LIB" -o "${1:?Supply the output executable path}"
