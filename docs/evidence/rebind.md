# Moving the SLZB coordinator endpoint

2026-12-14, source and host checks from base `5b46579`. The installed
pilot pins one peer. A U build with an owner public key adds
[`PUT /v1/rebind`](../../firmware/esp32-slzb/main/management.c).
The original provisioning endpoint remains write-once.

The running router must first complete Shutdown. Its success response
opens a 60 s window. A subsequent control command closes it. Rebind
requires a stopped stack, bearer authentication and a single-use
[owner signature](../../firmware/esp32-slzb/main/owner.c) for operation 2.
The body is the 64-byte signature, the exact 43-byte current peer record
and four new IPv4 bytes in network order. Verify the AP and firmware
identity independently before signing. The existing HTTP transport
exposes credentials to observers. Keep management isolated.

The [validator](../../firmware/esp32-slzb/main/peer_rebind.c) permits
only a coordinator at address zero. Both addresses must be private
RFC 1918 hosts excluding final octets 0 and 255. The destination must
differ from both the old address and the AP. Only bytes 31–34 change.
The handler replaces one `zig-peers/peer0` blob, commits, reads back
and restarts even after an uncertain write. The UDP worker never
switches endpoints in place. The update does not replace Zigbee state,
transport key, sender identity, counter leases or receive floor.

[ESP-IDF v5.5.6 Storage::writeItem](https://github.com/espressif/esp-idf/blob/v5.5.6/components/nvs_flash/src/nvs_storage.cpp#L490-L558)
writes the next blob version before erasing the previous one. This
source check cannot establish power-loss recovery on a physical board.
The operator must fence the former coordinator and preserve its latest
state. An HTTP reply alone cannot confirm handover. Require fresh
authenticated traffic on the new endpoint and a device read.

## Reproduction

Darwin 27.2 arm64, Apple Clang 21.0.0, repository root.

```sh
here=firmware/esp32-slzb
mkdir -p build
cc -std=c17 -Wall -Wextra -Werror -DZIGGURAT_ZLOE -I"$here/main" \
  -Icrates/ziggurat-ot/include "$here/main/peer_rebind.c" \
  "$here/tests/test_peer_rebind.c" -o build/test-peer-rebind
build/test-peer-rebind
```

Exit 0, also with `-fsanitize=undefined -fno-sanitize-recover=all`.
The [synthetic vectors](../../firmware/esp32-slzb/tests/test_peer_rebind.c)
cover a byte-exact update, stale and mismatched records, malformed
lengths, invalid targets and unchanged state on rejection.

## Physical endpoint change

During the [physical handover](handover.md#physical-handover) on
2026-12-14, the installed U build accepted a single owner-signed
request using the exact previous peer record. The HTTP response was
incomplete at reboot. The new destination received ZLS2 datagrams,
established authenticated traffic and served device reads without
re-pairing. No repeated PUT, new key or provisioning command was used.
Interruption during NVS commit remains untested.
