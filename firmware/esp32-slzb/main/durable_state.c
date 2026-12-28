// Modified for Zigbee Fabric by kricha in 2026.
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#include "esp_log.h"
#include "nvs.h"

#define STATE_MAGIC 0x5a535431u /* ZST1 */
#define STATE_MAX (16u * 1024u)

typedef struct {
    uint32_t magic;
    uint32_t generation;
    uint32_t length;
    uint32_t crc32;
} state_header_t;

static const char *TAG = "zig-state";

static uint32_t crc32(const uint8_t *data, size_t len)
{
    uint32_t crc = UINT32_MAX;
    for (size_t i = 0; i < len; ++i) {
        crc ^= data[i];
        for (unsigned bit = 0; bit < 8; ++bit) {
            uint32_t mask = (uint32_t)-(int32_t)(crc & 1u);
            crc = (crc >> 1) ^ (0xedb88320u & mask);
        }
    }
    return ~crc;
}

static bool load_slot(nvs_handle_t nvs, const char *key, uint8_t *out,
                      size_t cap, state_header_t *header)
{
    size_t blob_len = 0;
    esp_err_t err = nvs_get_blob(nvs, key, NULL, &blob_len);
    if (err == ESP_ERR_NVS_NOT_FOUND && out == NULL) {
        *header = (state_header_t){0};
        return true; // No generation has been committed to this slot.
    }
    if (err != ESP_OK ||
        blob_len < sizeof(state_header_t) || blob_len > sizeof(state_header_t) + STATE_MAX) {
        return false;
    }
    uint8_t *blob = malloc(blob_len);
    if (blob == NULL) {
        return false;
    }
    bool valid = nvs_get_blob(nvs, key, blob, &blob_len) == ESP_OK;
    state_header_t h;
    if (valid) {
        memcpy(&h, blob, sizeof(h));
        valid = h.magic == STATE_MAGIC && h.generation != 0 &&
                h.length > 0 && h.length <= STATE_MAX &&
                blob_len == sizeof(h) + h.length &&
                h.crc32 == crc32(blob + sizeof(h), h.length);
    }
    if (valid && out != NULL) {
        valid = cap >= h.length;
        if (valid) {
            memcpy(out, blob + sizeof(h), h.length);
        }
    }
    if (valid) {
        *header = h;
    }
    free(blob);
    return valid;
}

static bool load_pair(nvs_handle_t nvs, state_header_t *a, state_header_t *b)
{
    if (!load_slot(nvs, "slot_a", NULL, 0, a) || !load_slot(nvs, "slot_b", NULL, 0, b)) {
        return false;
    }
    // Writes alternate from A1. Only a fresh store or the first commit may
    // have a missing slot. A lone later generation could be an old lease.
    uint32_t left = a->generation, right = b->generation;
    if (left == 0 || right == 0) {
        return right == 0 && left <= 1;
    }
    uint32_t distance = left > right ? left - right : right - left;
    return (left & 1u) && !(right & 1u) && distance == 1;
}

size_t ziggurat_platform_state_read(uint8_t *out, size_t cap)
{
    nvs_handle_t nvs;
    esp_err_t err = nvs_open("zig-state", NVS_READONLY, &nvs);
    if (err != ESP_OK) {
        return err == ESP_ERR_NVS_NOT_FOUND ? 0 : SIZE_MAX;
    }
    state_header_t a = {0}, b = {0};
    // An unreadable committed slot might contain the latest counter lease.
    // Never resume an older generation or advertise a blank node in that case.
    if (!load_pair(nvs, &a, &b)) {
        nvs_close(nvs);
        return SIZE_MAX;
    }
    const char *key = a.generation >= b.generation ? "slot_a" : "slot_b";
    state_header_t selected = a.generation >= b.generation ? a : b;
    bool ok = out == NULL || load_slot(nvs, key, out, cap, &selected);
    nvs_close(nvs);
    return ok ? selected.length : SIZE_MAX;
}

bool ziggurat_platform_state_write(const uint8_t *data, size_t len)
{
    if (data == NULL || len == 0 || len > STATE_MAX) {
        return false;
    }
    nvs_handle_t nvs;
    if (nvs_open("zig-state", NVS_READWRITE, &nvs) != ESP_OK) {
        return false;
    }
    state_header_t a = {0}, b = {0};
    if (!load_pair(nvs, &a, &b)) {
        nvs_close(nvs);
        return false;
    }
    uint32_t current = a.generation >= b.generation ? a.generation : b.generation;
    if (current == UINT32_MAX) {
        nvs_close(nvs);
        return false;
    }
    uint32_t generation = current + 1;
    const char *key = b.generation >= a.generation ? "slot_a" : "slot_b";
    size_t blob_len = sizeof(state_header_t) + len;
    uint8_t *blob = malloc(blob_len);
    if (blob == NULL) {
        nvs_close(nvs);
        return false;
    }
    state_header_t h = {
        .magic = STATE_MAGIC,
        .generation = generation,
        .length = (uint32_t)len,
        .crc32 = crc32(data, len),
    };
    memcpy(blob, &h, sizeof(h));
    memcpy(blob + sizeof(h), data, len);
    esp_err_t err = nvs_set_blob(nvs, key, blob, blob_len);
    if (err == ESP_OK) {
        err = nvs_commit(nvs);
    }
    free(blob);
    nvs_close(nvs);
    if (err != ESP_OK) {
        ESP_LOGE(TAG, "snapshot commit failed: %s", esp_err_to_name(err));
        return false;
    }
    ESP_LOGI(TAG, "snapshot generation %lu committed (%u bytes)",
             (unsigned long)generation, (unsigned)len);
    return true;
}

#ifdef ZIGGURAT_PUBLIC_PHY
// A missing snapshot alone cannot prove a blank device. Create a pending
// marker only before the first key on a board without a state namespace.
// Consume it before writing FAP so a lost slot cannot reopen commissioning.
bool fabric_setup_begin(bool keyed)
{
    nvs_handle_t nvs;
    esp_err_t err = nvs_open("zig-state", NVS_READONLY, &nvs);
    if (err == ESP_ERR_NVS_NOT_FOUND && !keyed) {
        if (nvs_open("zig-state", NVS_READWRITE, &nvs) != ESP_OK) {
            return false;
        }
        bool ok = nvs_set_u32(nvs, "setup", 1) == ESP_OK && nvs_commit(nvs) == ESP_OK;
        nvs_close(nvs);
        return ok;
    }
    if (err != ESP_OK) {
        return false;
    }
    uint32_t pending;
    bool ok = nvs_get_u32(nvs, "setup", &pending) == ESP_OK && pending == 1;
    nvs_close(nvs);
    return ok && ziggurat_platform_state_read(NULL, 0) == 0;
}

bool fabric_setup_consume(void)
{
    nvs_handle_t nvs;
    if (!fabric_setup_begin(true) || nvs_open("zig-state", NVS_READWRITE, &nvs) != ESP_OK) {
        return false;
    }
    bool ok = nvs_set_u32(nvs, "setup", 0) == ESP_OK && nvs_commit(nvs) == ESP_OK;
    nvs_close(nvs);
    return ok;
}

// The fixed-key AP never reuses a journal for a different PAN. Encode the
// complete sender EUI in 13 base32 digits under NVS's 15-character limit.
// A scalar update takes one NVS entry instead of replacing both tables.
static void replay_key(const uint8_t sender[8], char key[16])
{
    static const char alphabet[] = "0123456789abcdefghijklmnopqrstuv";
    uint64_t id = 0;
    for (unsigned i = 0; i < 8; i++) {
        id = (id << 8) | sender[i];
    }
    key[0] = 'r';
    key[1] = 'x';
    for (unsigned i = 2; i < 15; i++) {
        key[i] = alphabet[id & 31];
        id >>= 5;
    }
    key[15] = 0;
}

// A missing counter is only legitimate for a sender absent from the
// snapshot. A failed NVS read must never be treated as a first contact.
bool fabric_replay_read(const uint8_t sender[8], uint32_t *out, bool *found)
{
    nvs_handle_t nvs;
    if (nvs_open("zig-state", NVS_READONLY, &nvs) != ESP_OK) {
        return false;
    }
    char key[16];
    replay_key(sender, key);
    esp_err_t err = nvs_get_u32(nvs, key, out);
    nvs_close(nvs);
    *found = err == ESP_OK;
    return *found || err == ESP_ERR_NVS_NOT_FOUND;
}

// Serialized under the OpenThread lock. Rust has already checked the
// floor. Commit before exposing the frame to the stack.
bool fabric_replay_write(const uint8_t sender[8], uint32_t counter)
{
    nvs_handle_t nvs;
    if (counter == UINT32_MAX || nvs_open("zig-state", NVS_READWRITE, &nvs) != ESP_OK) {
        return false;
    }
    char key[16];
    replay_key(sender, key);
    bool ok = nvs_set_u32(nvs, key, counter) == ESP_OK && nvs_commit(nvs) == ESP_OK;
    nvs_close(nvs);
    return ok;
}
#endif
