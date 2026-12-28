#!/bin/sh
set -eu

here="$(cd "$(dirname "$0")" && pwd)"
out=$(mktemp -d "${TMPDIR:-/tmp}/slzb.XXXXXX")
trap 'rm -rf "$out"' EXIT
cc -std=c17 -Wall -Wextra -Werror -I "$here/main" \
    "$here/main/secure_zloe_codec.c" \
    "$here/tests/test_secure_zloe_codec.c" -o "$out/codec"
"$out/codec"
cc -std=c17 -Wall -Wextra -Werror -DZIGGURAT_ZLOE -I"$here/main" \
    -I"$here/../../crates/ziggurat-ot/include" "$here/main/peer_rebind.c" \
    "$here/tests/test_peer_rebind.c" -o "$out/rebind"
"$out/rebind"
cc -std=c17 -Wall -Wextra -Werror -DZIGGURAT_PUBLIC_PHY -I"$here/tests/mock" \
    "$here/main/durable_state.c" "$here/tests/test_durable_state.c" -o "$out/state"
"$out/state"

cc -std=c17 -Wall -Wextra -Werror -pthread -I"$here/main" \
    "$here/tests/test_restart_reply.c" -o "$out/reply"
"$out/reply"
