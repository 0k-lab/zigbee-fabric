// Modified for Zigbee Fabric by kricha in 2026.
#include "secure_zloe.h"
#include "secure_zloe_codec.h"

#include <errno.h>
#include <stdatomic.h>
#include <string.h>

#include "esp_log.h"
#include "esp_check.h"
#include "esp_random.h"
#include "esp_openthread_lock.h"
#include "freertos/FreeRTOS.h"
#include "freertos/queue.h"
#include "freertos/task.h"
#include "lwip/inet.h"
#include "lwip/sockets.h"
#include "nvs.h"

#define OVERHEAD (SECURE_ZLOE_WIRE_HEADER + SECURE_ZLOE_WIRE_TAG)
#define WIRE_MAX (OVERHEAD + SECURE_ZLOE_MAX_DATAGRAM)
#define COUNTER_RESERVATION 4096u

typedef struct {
    uint16_t len;
    uint8_t data[SECURE_ZLOE_MAX_DATAGRAM];
} tx_item_t;

static const char *TAG = "zloe-secure";
static QueueHandle_t s_tx_queue;
static nvs_handle_t s_nvs;
// The HTTP task publishes each value once, before any reader uses it.
static uint8_t s_key[32];
static atomic_bool s_key_ready;
static struct sockaddr_in s_peer;
static atomic_bool s_peer_ready;
static atomic_uint tx_ok, tx_dropped, rx_ok, rx_malformed, rx_auth_failed, rx_replay;

// Only the I/O task updates these after startup.
static uint64_t s_node_id, s_counter, s_limit;
static secure_zloe_replay_t s_replay;

static esp_err_t reserve_counters(void)
{
    if (UINT64_MAX - s_limit < COUNTER_RESERVATION) {
        return ESP_ERR_INVALID_STATE;
    }
    uint64_t next = s_limit + COUNTER_RESERVATION;
    ESP_RETURN_ON_ERROR(nvs_set_u64(s_nvs, "tx_limit", next), TAG, "lease write");
    ESP_RETURN_ON_ERROR(nvs_commit(s_nvs), TAG, "lease commit");
    s_counter = s_limit;
    s_limit = next;
    return ESP_OK;
}

static bool replay_accept(uint64_t sender, uint64_t counter)
{
    secure_zloe_replay_t next = s_replay;
    if (!secure_zloe_replay_update(&next, sender, counter)) {
        return false;
    }
    if (next.high > s_replay.high) {
        const uint64_t record[2] = {sender, next.high};
        // Fail closed even if a storage error leaves an ambiguous commit.
        ESP_ERROR_CHECK(nvs_set_blob(s_nvs, "rx", record, sizeof(record)));
        ESP_ERROR_CHECK(nvs_commit(s_nvs));
    }
    s_replay = next;
    return true;
}

static int open_socket(void)
{
    int fd = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
    if (fd < 0) {
        return -1;
    }
    struct sockaddr_in local = {
        .sin_family = AF_INET,
        .sin_port = htons(SECURE_ZLOE_PORT),
        .sin_addr.s_addr = INADDR_ANY,
    };
    struct timeval timeout = {.tv_sec = 0, .tv_usec = 5000};
    if (bind(fd, (struct sockaddr *)&local, sizeof(local)) != 0 ||
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &timeout, sizeof(timeout)) != 0) {
        close(fd);
        return -1;
    }
    return fd;
}

static bool matches(const ziggurat_zloe_addr_t *addr)
{
    static const uint8_t mapped[12] = {[10] = 0xff, [11] = 0xff};
    return addr && addr->scope == 0 && addr->port == SECURE_ZLOE_PORT &&
           memcmp(addr->addr, mapped, 12) == 0 &&
           memcmp(addr->addr + 12, &s_peer.sin_addr, 4) == 0;
}

bool secure_zloe_set_peer(const ziggurat_zloe_addr_t *addr)
{
    if (!s_key_ready || !addr) {
        return false;
    }
    if (!s_peer_ready) {
        s_peer.sin_family = AF_INET;
        s_peer.sin_port = htons(SECURE_ZLOE_PORT);
        memcpy(&s_peer.sin_addr, addr->addr + 12, 4);
        if (!matches(addr)) {
            return false;
        }
        s_peer_ready = true;
    }
    return matches(addr);
}

static void io_task(void *unused)
{
    (void)unused;
    // One extra byte detects oversized/truncated datagrams.
    uint8_t wire[WIRE_MAX + 1];
    uint8_t plain[SECURE_ZLOE_MAX_DATAGRAM];
    int fd = -1;
    for (;;) {
        if (!s_peer_ready || (fd < 0 && (fd = open_socket()) < 0)) {
            vTaskDelay(pdMS_TO_TICKS(100));
            continue;
        }
        tx_item_t item;
        for (int i = 0; i < SECURE_ZLOE_QUEUE_DEPTH && xQueueReceive(s_tx_queue, &item, 0); ++i) {
            if (s_counter == s_limit) {
                ESP_ERROR_CHECK(reserve_counters());
            }
            if (!secure_zloe_seal(s_key, s_node_id, ++s_counter, item.data, item.len, wire, sizeof(wire))) {
                ++tx_dropped;
                continue;
            }
            size_t len = OVERHEAD + item.len;
            if (sendto(fd, wire, len, 0, (struct sockaddr *)&s_peer, sizeof(s_peer)) == (ssize_t)len) {
                ++tx_ok;
            } else {
                ++tx_dropped;
                close(fd);
                fd = -1;
                break;
            }
        }
        if (fd < 0) {
            continue;
        }
        struct sockaddr_in from = {0};
        socklen_t from_len = sizeof(from);
        ssize_t got = recvfrom(fd, wire, sizeof(wire), 0, (struct sockaddr *)&from, &from_len);
        if (got < 0) {
            if (errno != EAGAIN && errno != EWOULDBLOCK) {
                close(fd);
                fd = -1;
            }
            continue;
        }
        size_t len;
        uint64_t sender, counter;
        if (!secure_zloe_wire_payload_length(wire, (size_t)got, sizeof(plain), &len)) {
            ++rx_malformed;
            continue;
        }
        if (from.sin_addr.s_addr != s_peer.sin_addr.s_addr || from.sin_port != s_peer.sin_port ||
            !secure_zloe_open(s_key, wire, (size_t)got, plain, sizeof(plain), &len, &sender, &counter) ||
            sender == s_node_id) {
            ++rx_auth_failed;
            continue;
        }
        if (!replay_accept(sender, counter)) {
            ++rx_replay;
            continue;
        }
        ziggurat_zloe_addr_t source = {.port = SECURE_ZLOE_PORT, .addr = {[10] = 0xff, [11] = 0xff}};
        memcpy(source.addr + 12, &from.sin_addr, 4);
        if (esp_openthread_lock_acquire(portMAX_DELAY)) {
            ziggurat_zloe_datagram(plain, len, &source);
            esp_openthread_lock_release();
            ++rx_ok;
        }
    }
}

esp_err_t secure_zloe_set_key(const uint8_t key[32])
{
    static const uint8_t zero[32] = {0};
    if (s_key_ready || !key || memcmp(key, zero, 32) == 0) {
        return ESP_ERR_INVALID_STATE;
    }
    ESP_RETURN_ON_ERROR(nvs_set_blob(s_nvs, "bb_key", key, 32), TAG, "key write");
    ESP_RETURN_ON_ERROR(nvs_commit(s_nvs), TAG, "key commit");
    memcpy(s_key, key, 32);
    s_key_ready = true;
    return ESP_OK;
}

esp_err_t secure_zloe_start(void)
{
    ESP_RETURN_ON_ERROR(nvs_open("zig-zls2", NVS_READWRITE, &s_nvs), TAG, "open");
    size_t len = sizeof(s_key);
    esp_err_t err = nvs_get_blob(s_nvs, "bb_key", s_key, &len);
    if (err == ESP_OK && len == sizeof(s_key) && memcmp(s_key, (uint8_t[32]){0}, 32)) {
        s_key_ready = true;
    } else if (err != ESP_ERR_NVS_NOT_FOUND) {
        return ESP_ERR_INVALID_STATE;
    }
    err = nvs_get_u64(s_nvs, "node_id", &s_node_id);
    if (err == ESP_ERR_NVS_NOT_FOUND && !s_key_ready) {
        esp_fill_random(&s_node_id, sizeof(s_node_id));
        s_node_id |= UINT64_C(1) << 63; // provisioner clears this bit on Linux
        ESP_RETURN_ON_ERROR(nvs_set_u64(s_nvs, "node_id", s_node_id), TAG, "identity");
    } else if (err != ESP_OK || !s_node_id) {
        return ESP_ERR_INVALID_STATE;
    }
    err = nvs_get_u64(s_nvs, "tx_limit", &s_limit);
    if (err != ESP_OK && (err != ESP_ERR_NVS_NOT_FOUND || s_key_ready)) {
        return err;
    }
    ESP_RETURN_ON_ERROR(reserve_counters(), TAG, "reserve");
    uint64_t record[2];
    len = sizeof(record);
    err = nvs_get_blob(s_nvs, "rx", record, &len);
    if (err == ESP_OK && len == sizeof(record) && record[0] && record[1]) {
        s_replay = (secure_zloe_replay_t){.sender = record[0], .high = record[1],
                                          .bitmap = UINT64_MAX, .used = true};
    } else if (err != ESP_ERR_NVS_NOT_FOUND) {
        return ESP_ERR_INVALID_STATE;
    }
    s_tx_queue = xQueueCreate(SECURE_ZLOE_QUEUE_DEPTH, sizeof(tx_item_t));
    if (!s_tx_queue || xTaskCreate(io_task, "zloe_io", 8192, NULL, 5, NULL) != pdPASS) {
        return ESP_ERR_NO_MEM;
    }
    return ESP_OK;
}

bool secure_zloe_send(const ziggurat_zloe_addr_t *to, const uint8_t *data, size_t len)
{
    if (!s_peer_ready || !matches(to) || !data || !len || len > SECURE_ZLOE_MAX_DATAGRAM) {
        return false;
    }
    tx_item_t item = {.len = (uint16_t)len};
    memcpy(item.data, data, len);
    if (xQueueSend(s_tx_queue, &item, 0) != pdTRUE) {
        ++tx_dropped;
        return false;
    }
    return true;
}

void secure_zloe_get_stats(secure_zloe_stats_t *out)
{
    *out = (secure_zloe_stats_t){.tx_ok = tx_ok, .tx_dropped = tx_dropped,
        .rx_ok = rx_ok, .rx_malformed = rx_malformed, .rx_replay = rx_replay,
        .rx_auth_failed = rx_auth_failed, .key_configured = s_key_ready};
}
