#if SLZB_BOARD_U && defined(FABRIC_OWNER_KEY)
#include "owner.h"
#include <string.h>
#include "esp_ota_ops.h"
#include "mbedtls/sha256.h"

void owner_app_offsets(uint32_t *running, uint32_t *boot)
{
    const esp_partition_t *active = esp_ota_get_running_partition();
    const esp_partition_t *selected = esp_ota_get_boot_partition();
    *running = active ? active->address : 0;
    *boot = selected ? selected->address : 0;
}

// No factory partition in the U layout. Keep the current selector until
// ESP-IDF validation and a full readback of the signed bytes both succeed.
bool install_inactive_app(uint8_t *image, size_t len)
{
    const esp_partition_t *active = esp_ota_get_running_partition();
    const esp_partition_t *boot = esp_ota_get_boot_partition();
    const esp_partition_t *next = esp_ota_get_next_update_partition(NULL);
    const esp_partition_t *meta = esp_partition_find_first(ESP_PARTITION_TYPE_DATA,
        ESP_PARTITION_SUBTYPE_DATA_OTA, NULL);
    if (!active || !boot || !next || !meta || boot->address != active->address ||
        meta->address != 0x820000 || meta->size != 0x2000 ||
        active->size != 0x400000 || next->size != 0x400000 ||
        !((active->address == 0x20000 && next->address == 0x420000) ||
          (active->address == 0x420000 && next->address == 0x20000)) ||
        len < 320 || len > OWNER_IMAGE_MAX) {
        return false;
    }
    uint8_t expected[32], actual[32];
    esp_ota_handle_t handle;
    if (mbedtls_sha256(image, len, expected, 0) != 0 ||
        esp_ota_begin(next, OTA_WITH_SEQUENTIAL_WRITES, &handle) != ESP_OK) {
        return false;
    }
    for (size_t at = 0; at < len; at += 4096) {
        size_t chunk = len - at < 4096 ? len - at : 4096;
        if (esp_ota_write(handle, image + at, chunk) != ESP_OK) {
            esp_ota_abort(handle);
            return false;
        }
    }
    if (esp_ota_end(handle) != ESP_OK ||
        esp_partition_read(next, 0, image, len) != ESP_OK ||
        mbedtls_sha256(image, len, actual, 0) != 0 || memcmp(expected, actual, sizeof(actual))) {
        return false;
    }
    return esp_ota_set_boot_partition(next) == ESP_OK;
}
#endif
