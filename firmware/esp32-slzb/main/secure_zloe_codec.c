// Modified for Zigbee Fabric by kricha in 2026.
#include "secure_zloe_codec.h"

#include <string.h>

bool secure_zloe_wire_payload_length(const uint8_t *wire, size_t len,
                                     size_t max_payload, size_t *payload_len)
{
    if (wire == NULL || payload_len == NULL ||
        len < SECURE_ZLOE_WIRE_HEADER + SECURE_ZLOE_WIRE_TAG ||
        memcmp(wire, SECURE_ZLOE_PREFIX, 5) != 0) {
        return false;
    }
    size_t payload = ((size_t)wire[21] << 8) | wire[22];
    if (!payload || payload > SECURE_ZLOE_MAX_DATAGRAM || payload > max_payload ||
        len != SECURE_ZLOE_WIRE_HEADER + payload + SECURE_ZLOE_WIRE_TAG) {
        return false;
    }
    *payload_len = payload;
    return true;
}

bool secure_zloe_replay_update(secure_zloe_replay_t *entry,
                               uint64_t sender, uint64_t counter)
{
    if (entry == NULL || sender == 0 || counter == 0) {
        return false;
    }
    if (!entry->used) {
        *entry = (secure_zloe_replay_t){
            .sender = sender, .high = counter, .bitmap = 1, .used = true,
        };
        return true;
    }
    if (entry->sender != sender) {
        return false;
    }
    if (counter > entry->high) {
        uint64_t shift = counter - entry->high;
        entry->bitmap = shift >= SECURE_ZLOE_REPLAY_WINDOW
                            ? 1
                            : (entry->bitmap << shift) | 1;
        entry->high = counter;
        return true;
    }
    uint64_t age = entry->high - counter;
    if (age >= SECURE_ZLOE_REPLAY_WINDOW ||
        (entry->bitmap & (UINT64_C(1) << age)) != 0) {
        return false;
    }
    entry->bitmap |= UINT64_C(1) << age;
    return true;
}

