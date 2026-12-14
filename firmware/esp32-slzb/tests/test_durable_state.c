#include <assert.h>
#include <stdbool.h>
#include <stdio.h>
#include <string.h>
#include "nvs.h"

size_t ziggurat_platform_state_read(uint8_t *out, size_t cap);
bool ziggurat_platform_state_write(const uint8_t *data, size_t len);

typedef struct {
    uint8_t bytes[64];
    size_t len;
} slot_t;

static slot_t a, b;
static unsigned writes, commits;

static slot_t *slot(const char *key)
{
    if (!strcmp(key, "slot_a")) return &a;
    assert(!strcmp(key, "slot_b"));
    return &b;
}

esp_err_t nvs_open(const char *name, nvs_open_mode_t mode, nvs_handle_t *handle)
{
    assert(!strcmp(name, "zig-state"));
    *handle = mode == NVS_READONLY ? 1 : 2;
    return ESP_OK;
}

esp_err_t nvs_get_blob(nvs_handle_t handle, const char *key, void *value, size_t *length)
{
    assert(handle == 1 || handle == 2);
    const slot_t *s = slot(key);
    if (!s->len) return ESP_ERR_NVS_NOT_FOUND;
    if (value) {
        assert(*length >= s->len);
        memcpy(value, s->bytes, s->len);
    }
    *length = s->len;
    return ESP_OK;
}

esp_err_t nvs_set_blob(nvs_handle_t handle, const char *key, const void *value, size_t length)
{
    slot_t *s = slot(key);
    assert(handle == 2 && length <= sizeof(s->bytes));
    memcpy(s->bytes, value, length);
    s->len = length;
    ++writes;
    return ESP_OK;
}

esp_err_t nvs_commit(nvs_handle_t handle)
{
    assert(handle == 2);
    ++commits;
    return ESP_OK;
}

void nvs_close(nvs_handle_t handle) { assert(handle == 1 || handle == 2); }

static void reject(slot_t left, slot_t right)
{
    a = left;
    b = right;
    unsigned before = writes;
    uint8_t out = 0;
    assert(ziggurat_platform_state_read(NULL, 0) == SIZE_MAX);
    assert(ziggurat_platform_state_read(&out, 1) == SIZE_MAX && out == 0);
    assert(!ziggurat_platform_state_write(&out, 1));
    assert(writes == before && commits == before);
}

int main(void)
{
    slot_t gen[6] = {0};
    assert(ziggurat_platform_state_read(NULL, 0) == 0);
    for (uint8_t i = 1; i <= 5; ++i) {
        assert(ziggurat_platform_state_write(&i, 1));
        assert(writes == i && commits == i);
        gen[i] = i % 2 ? a : b;
        assert(gen[i].len);
        uint8_t out = 0;
        assert(ziggurat_platform_state_read(NULL, 0) == 1);
        assert(ziggurat_platform_state_read(&out, 1) == 1 && out == i);
    }
    // Loss of the newest record must not revive an older counter reservation.
    reject(gen[0], gen[4]);
    reject(gen[3], gen[0]);
    reject(gen[5], gen[2]);
    reject(gen[1], gen[4]);
    reject(gen[2], gen[3]);
    reject(gen[3], gen[3]);
    // ZST1 generation follows the magic. The last pair is readable, but
    // no subsequent write may wrap the generation back to zero.
    a = gen[5];
    b = gen[4];
    uint32_t last = UINT32_MAX, prev = UINT32_MAX - 1;
    memcpy(a.bytes + sizeof(uint32_t), &last, sizeof(last));
    memcpy(b.bytes + sizeof(uint32_t), &prev, sizeof(prev));
    uint8_t out;
    assert(ziggurat_platform_state_read(&out, 1) == 1 && out == 5);
    assert(!ziggurat_platform_state_write(&out, 1) && writes == 5 && commits == 5);
    reject(a, gen[0]);
    gen[5].bytes[gen[5].len - 1] ^= 1;
    reject(gen[5], gen[4]);
    --gen[4].len;
    reject(gen[3], gen[4]);
    puts("SLZB alternating snapshots and invalid generation pairs OK");
}
