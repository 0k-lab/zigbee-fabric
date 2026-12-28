#pragma once

#include "ziggurat.h"

#define SECURE_ZLOE_PORT 19790

// The original peer0 NVS blob and PUT /v1/peer wire format.
typedef struct __attribute__((packed)) {
    uint8_t eui64[8];
    uint8_t epan[8];
    uint16_t nwk;
    uint8_t coordinator;
    ziggurat_zloe_addr_t addr;
} peer_record_t;

_Static_assert(sizeof(peer_record_t) == 43, "unexpected peer wire layout");
#define REBIND_PAYLOAD_SIZE (sizeof(peer_record_t) + 4)

bool private_host(const uint8_t ip[4]);
bool valid_peer(const peer_record_t *peer);
bool peer_rebind_prepare(peer_record_t *current, const uint8_t *payload, size_t len,
                         const uint8_t local_ip[4]);
