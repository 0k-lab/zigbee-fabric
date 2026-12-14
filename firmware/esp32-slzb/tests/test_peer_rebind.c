#include <assert.h>
#include <string.h>

#include "peer_rebind.h"

// Synthetic peer.bin in the exact zloe-provision wire order.
static const uint8_t old[43] = {
    0xbc, 0x0a, 0, 0, 0, 0, 0, 2, 1, 2, 3, 4, 5, 6, 7, 8,
    0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff,
    10, 1, 2, 3, 0x4e, 0x4d, 0, 0, 0, 0, 0, 0
};
static const uint8_t local[4] = {10, 1, 2, 4};

static void rejected(peer_record_t *peer, const uint8_t *message, size_t len)
{
    peer_record_t before = *peer;
    assert(!peer_rebind_prepare(peer, message, len, local));
    assert(memcmp(&before, peer, sizeof(before)) == 0);
}

int main(void)
{
    peer_record_t peer;
    memcpy(&peer, old, sizeof(old));
    assert(valid_peer(&peer));
    uint8_t body[REBIND_PAYLOAD_SIZE + 1] = {0};
    memcpy(body, old, sizeof(old));
    const uint8_t next[4] = {192, 168, 1, 23};
    memcpy(body + sizeof(old), next, 4);
    for (size_t i = 0; i < REBIND_PAYLOAD_SIZE; ++i) {
        rejected(&peer, body, i);
    }
    rejected(&peer, body, sizeof(body));
    for (size_t i = 0; i < sizeof(old); ++i) {
        body[i] ^= 1;
        rejected(&peer, body, REBIND_PAYLOAD_SIZE);
        body[i] ^= 1;
    }
    assert(peer_rebind_prepare(&peer, body, REBIND_PAYLOAD_SIZE, local));
    uint8_t expected[sizeof(old)];
    memcpy(expected, old, sizeof(old));
    memcpy(expected + 31, next, 4);
    assert(memcmp(&peer, expected, sizeof(expected)) == 0);
    rejected(&peer, body, REBIND_PAYLOAD_SIZE); // stale operator package

    memcpy(&peer, old, sizeof(old));
    peer.nwk = 1;
    peer.coordinator = 0;
    assert(valid_peer(&peer)); // ordinary peer but not a coordinator
    memcpy(body, &peer, sizeof(peer));
    rejected(&peer, body, REBIND_PAYLOAD_SIZE);
    memcpy(&peer, old, sizeof(old));
    memcpy(body, old, sizeof(old));
    for (size_t i = 35; i < sizeof(old); ++i) {
        body[i] ^= 1;
        memcpy(&peer, body, sizeof(peer));
        rejected(&peer, body, REBIND_PAYLOAD_SIZE); // invalid port, padding or scope
        body[i] ^= 1;
    }
    memcpy(&peer, old, sizeof(old));
    const uint8_t invalid[][4] = {
        {10, 1, 2, 3}, {10, 1, 2, 4}, {10, 0, 0, 0}, {192, 168, 0, 255},
        {127, 0, 0, 1}, {172, 15, 1, 1}, {172, 32, 1, 1}, {224, 1, 2, 3},
        {169, 254, 0, 1}, {203, 0, 113, 8},
    };
    for (size_t i = 0; i < sizeof(invalid) / sizeof(invalid[0]); ++i) {
        memcpy(body + sizeof(old), invalid[i], 4);
        rejected(&peer, body, REBIND_PAYLOAD_SIZE);
    }
    return 0;
}
