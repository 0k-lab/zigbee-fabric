#!/bin/sh
set -eu

here="$(cd "$(dirname "$0")" && pwd)"
out="${TMPDIR:-/tmp}/ziggurat-secure-zloe-test"
cc -std=c17 -Wall -Wextra -Werror -I "$here/main" \
    "$here/main/secure_zloe_codec.c" \
    "$here/tests/test_secure_zloe_codec.c" -o "$out"
"$out"

