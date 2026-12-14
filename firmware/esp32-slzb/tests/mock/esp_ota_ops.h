// Narrow in-memory ESP-IDF adapter for the inactive-slot tests.
#include <assert.h>
#define ESP_OK 0
#define ESP_PARTITION_TYPE_DATA 1
#define ESP_PARTITION_SUBTYPE_DATA_OTA 0
#define OTA_WITH_SEQUENTIAL_WRITES 0xfffffffe
typedef unsigned esp_ota_handle_t;
typedef struct { unsigned address, size; } esp_partition_t;
enum { OK, WRONG_LAYOUT, PENDING, BEGIN, WRITE, END, READ, CORRUPT, SELECT };
extern int fault, begins, aborts, selects;
#ifndef OTA_TEST_MAIN
static esp_partition_t a = {0x20000,0x400000}, b = {0x420000,0x400000};
static esp_partition_t meta = {0x820000,0x2000};
static uint8_t flash[16384];
static size_t offset;
static const esp_partition_t *esp_ota_get_running_partition(void) { return &a; }
static const esp_partition_t *esp_ota_get_boot_partition(void) { return fault == PENDING ? &b : &a; }
static const esp_partition_t *esp_ota_get_next_update_partition(const void *p)
{
    assert(!p);
    return fault == WRONG_LAYOUT ? &a : &b;
}
static const esp_partition_t *esp_partition_find_first(int type, int subtype, const char *label)
{
    assert(type == 1 && !subtype && !label);
    return &meta;
}
static int esp_ota_begin(const esp_partition_t *p, size_t n, esp_ota_handle_t *h)
{
    assert(p == &b && n == OTA_WITH_SEQUENTIAL_WRITES);
    ++begins;
    *h = 42;
    offset = 0;
    return fault == BEGIN;
}
static int esp_ota_write(esp_ota_handle_t h, const void *data, size_t n)
{
    assert(h == 42 && n <= 4096 && offset + n <= sizeof(flash));
    if (fault == WRITE && offset) return -1;
    memcpy(flash + offset, data, n);
    offset += n;
    return 0;
}
static int esp_ota_abort(esp_ota_handle_t h) { assert(h == 42); ++aborts; return 0; }
static int esp_ota_end(esp_ota_handle_t h) { assert(h == 42); return fault == END; }
static int esp_partition_read(const esp_partition_t *p, size_t at, void *data, size_t n)
{
    assert(p == &b && !at && n == offset);
    if (fault == CORRUPT) flash[n-1] ^= 1;
    memcpy(data, flash, n);
    return fault == READ;
}
static int esp_ota_set_boot_partition(const esp_partition_t *p)
{
    assert(p == &b);
    ++selects;
    return fault == SELECT;
}
#endif
