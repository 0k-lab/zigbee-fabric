// Modified for Zigbee Fabric by kricha in 2026.
#include <assert.h>
#include <stdint.h>
#include <string.h>

#include "secure_zloe_codec.h"

int main(void)
{
    uint8_t wire[SECURE_ZLOE_WIRE_HEADER + 3 + SECURE_ZLOE_WIRE_TAG] = {0};
    memcpy(wire, "ZLS2", 4);
    wire[4] = 2;
    wire[22] = 3;
    size_t payload = 0;
    assert(secure_zloe_wire_payload_length(wire, sizeof(wire), 512, &payload));
    assert(payload == 3);
    wire[0] = 'X';
    assert(!secure_zloe_wire_payload_length(wire, sizeof(wire), 512, &payload));
    wire[0] = 'Z';
    assert(!secure_zloe_wire_payload_length(wire, sizeof(wire) - 1, 512, &payload));

    secure_zloe_replay_t replay = {0};
    assert(secure_zloe_replay_update(&replay, 7, 100));
    assert(!secure_zloe_replay_update(&replay, 7, 100));
    assert(secure_zloe_replay_update(&replay, 7, 102));
    assert(secure_zloe_replay_update(&replay, 7, 101));
    assert(!secure_zloe_replay_update(&replay, 7, 101));
    assert(!secure_zloe_replay_update(&replay, 7, 1));
    assert(!secure_zloe_replay_update(&replay, 8, 103));
    replay.bitmap = UINT64_MAX; /* reboot: committed high excludes all older packets */
    assert(!secure_zloe_replay_update(&replay, 7, 99));
    assert(secure_zloe_replay_update(&replay, 7, 103));
    assert(!secure_zloe_replay_update(&replay, 7, 0));
    return 0;
}

