// Modified for Zigbee Fabric by kricha in 2026.
#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "esp_err.h"
#include "ziggurat.h"

#define SECURE_ZLOE_PORT 19790
#define SECURE_ZLOE_QUEUE_DEPTH 16
bool secure_zloe_set_peer(const ziggurat_zloe_addr_t *addr);

typedef struct {
    uint32_t tx_ok;
    uint32_t tx_dropped;
    uint32_t rx_ok;
    uint32_t rx_auth_failed;
    uint32_t rx_replay;
    uint32_t rx_malformed;
    bool key_configured;
} secure_zloe_stats_t;

esp_err_t secure_zloe_start(void);
bool secure_zloe_send(const ziggurat_zloe_addr_t *to, const uint8_t *data, size_t len);
esp_err_t secure_zloe_set_key(const uint8_t key[32]);
void secure_zloe_get_stats(secure_zloe_stats_t *out);

