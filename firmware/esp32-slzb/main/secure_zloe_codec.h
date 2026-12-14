// Modified for Zigbee Fabric by kricha in 2026.
#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define SECURE_ZLOE_PREFIX "ZLS2\x02"
#define SECURE_ZLOE_MAX_DATAGRAM 512
#define SECURE_ZLOE_WIRE_HEADER 23u
#define SECURE_ZLOE_WIRE_TAG 16u

bool secure_zloe_seal(const uint8_t key[32], uint64_t sender, uint64_t counter,
                      const uint8_t *plain, size_t len, uint8_t *wire, size_t cap);
bool secure_zloe_open(const uint8_t key[32], const uint8_t *wire, size_t len,
                      uint8_t *plain, size_t cap, size_t *size, uint64_t *sender,
                      uint64_t *counter);
bool secure_zloe_wire_payload_length(const uint8_t *wire, size_t len,
                                     size_t max_payload, size_t *payload_len);

#define SECURE_ZLOE_REPLAY_WINDOW 64u

typedef struct {
    uint64_t sender;
    uint64_t high;
    uint64_t bitmap;
    bool used;
} secure_zloe_replay_t;

bool secure_zloe_replay_update(secure_zloe_replay_t *entry,
                               uint64_t sender, uint64_t counter);

