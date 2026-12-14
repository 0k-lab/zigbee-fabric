#include "peer_rebind.h"

#include <string.h>

static bool valid_id(const uint8_t id[8])
{
    static const uint8_t zero[8] = {0};
    static const uint8_t ones[8] = {255, 255, 255, 255, 255, 255, 255, 255};
    return memcmp(id, zero, 8) != 0 && memcmp(id, ones, 8) != 0;
}

bool valid_peer(const peer_record_t *peer)
{
    static const uint8_t mapped[12] = {[10] = 0xff, [11] = 0xff};
    const uint8_t *bytes = (const uint8_t *)peer + offsetof(peer_record_t, addr);
    return valid_id(peer->eui64) && valid_id(peer->epan) && peer->nwk < 0xfff8 &&
           peer->coordinator == (peer->nwk == 0) &&
           memcmp(bytes, mapped, 12) == 0 && bytes[12] != 0 &&
           bytes[12] != 127 && bytes[12] < 224 &&
           peer->addr.port == SECURE_ZLOE_PORT && bytes[18] == 0 &&
           bytes[19] == 0 && peer->addr.scope == 0;
}

static bool private_host(const uint8_t ip[4])
{
    return ip[3] != 0 && ip[3] != 255 &&
           (ip[0] == 10 || (ip[0] == 172 && ip[1] >= 16 && ip[1] <= 31) ||
            (ip[0] == 192 && ip[1] == 168));
}

// Called only after owner approval. Never accept a replacement peer record.
bool peer_rebind_prepare(peer_record_t *current, const uint8_t *payload, size_t len,
                         const uint8_t local_ip[4])
{
    if (len != REBIND_PAYLOAD_SIZE || !valid_peer(current) || !current->coordinator ||
        memcmp(current, payload, sizeof(*current)) != 0) {
        return false;
    }
    const uint8_t *next = payload + sizeof(*current);
    uint8_t *old = current->addr.addr + 12;
    if (!private_host(old) || !private_host(next) ||
        memcmp(old, next, 4) == 0 || memcmp(local_ip, next, 4) == 0) {
        return false;
    }
    memcpy(old, next, 4);
    return true;
}
