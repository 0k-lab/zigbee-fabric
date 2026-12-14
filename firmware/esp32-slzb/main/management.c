// Modified for Zigbee Fabric by kricha in 2026.
#include "management.h"

#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "esp_heap_caps.h"
#include "esp_check.h"
#include "esp_http_server.h"
#include "esp_log.h"
#include "esp_openthread_lock.h"
#include "esp_ot_config.h"
#include "esp_random.h"
#include "freertos/FreeRTOS.h"
#include "freertos/queue.h"
#include "freertos/semphr.h"
#include "nvs.h"

#include "secure_zloe.h"
#include "ziggurat.h"

#define CONTROL_FRAME_MAX 512

typedef struct {
    uint16_t len;
    uint8_t data[CONTROL_FRAME_MAX];
} control_frame_t;

typedef struct __attribute__((packed)) {
    uint8_t eui64[8];
    uint8_t epan[8];
    uint16_t nwk;
    uint8_t coordinator;
    ziggurat_zloe_addr_t addr;
} peer_record_t;

_Static_assert(sizeof(peer_record_t) == 43, "unexpected peer wire layout");

extern QueueHandle_t ziggurat_control_queue(void);

static const char *TAG = "zig-mgmt";
static uint8_t s_token[32];
static char s_token_hex[65];
static SemaphoreHandle_t s_control_lock;

static void to_hex(const uint8_t *data, size_t len, char *out)
{
    static const char alphabet[] = "0123456789abcdef";
    for (size_t i = 0; i < len; ++i) {
        out[i * 2] = alphabet[data[i] >> 4];
        out[i * 2 + 1] = alphabet[data[i] & 15];
    }
    out[len * 2] = 0;
}

static bool constant_time_equal(const char *a, const char *b, size_t len)
{
    uint8_t diff = 0;
    for (size_t i = 0; i < len; ++i) {
        diff |= (uint8_t)a[i] ^ (uint8_t)b[i];
    }
    return diff == 0;
}

static bool authorized(httpd_req_t *req)
{
    size_t len = httpd_req_get_hdr_value_len(req, "Authorization");
    char header[80];
    if (len != 7 + 64 || len >= sizeof(header) ||
        httpd_req_get_hdr_value_str(req, "Authorization", header, sizeof(header)) != ESP_OK ||
        memcmp(header, "Bearer ", 7) != 0 ||
        !constant_time_equal(header + 7, s_token_hex, 64)) {
        httpd_resp_set_status(req, "401 Unauthorized");
        httpd_resp_set_hdr(req, "WWW-Authenticate", "Bearer");
        httpd_resp_send(req, NULL, 0);
        return false;
    }
    return true;
}

static esp_err_t recv_exact(httpd_req_t *req, uint8_t *buf, size_t len)
{
    if ((size_t)req->content_len != len) {
        return ESP_ERR_INVALID_SIZE;
    }
    size_t done = 0;
    while (done < len) {
        int got = httpd_req_recv(req, (char *)buf + done, len - done);
        if (got <= 0) {
            return ESP_FAIL;
        }
        done += (size_t)got;
    }
    return ESP_OK;
}

static esp_err_t status_get(httpd_req_t *req)
{
    if (!authorized(req)) {
        return ESP_OK;
    }
    secure_zloe_stats_t transport;
    secure_zloe_get_stats(&transport);
    uint8_t role = UINT8_MAX;
    bool started = false;
    ziggurat_runtime_status(&role, &started);
    ziggurat_zloe_peer_t peers[1];
    if (!esp_openthread_lock_acquire(pdMS_TO_TICKS(1000))) {
        return httpd_resp_send_err(req, HTTPD_500_INTERNAL_SERVER_ERROR, "OT busy");
    }
    size_t peer_count = ziggurat_zloe_peers(peers, 1);
    esp_openthread_lock_release();
    uint32_t baud = 0;
    uart_hw_flowcontrol_t flow;
    if (uart_get_baudrate(SLZB_UART_PORT, &baud) != ESP_OK ||
        uart_get_hw_flow_ctrl(SLZB_UART_PORT, &flow) != ESP_OK) {
        return httpd_resp_send_err(req, HTTPD_500_INTERNAL_SERVER_ERROR, "UART unavailable");
    }
    char response[1024];
    int n = snprintf(response, sizeof(response),
        "{\"schema\":1,\"role\":\"%s\",\"started\":%s,"
        "\"spinel\":{\"uart\":%u,\"baud\":%lu,\"hardware_flow_control\":%s},"
        "\"heap\":{\"psram_heap_total\":%u,\"free\":%u,\"minimum_free\":%u,\"largest\":%u},"
        "\"backbone\":{\"authenticated\":%s,\"queue_depth\":%u,"
        "\"tx_ok\":%lu,\"tx_dropped\":%lu,\"rx_ok\":%lu,"
        "\"rx_auth_failed\":%lu,\"rx_replay\":%lu,\"rx_malformed\":%lu},"
        "\"peers\":[",
        role == 0 ? "coordinator" : role == 1 ? "router" : "unconfigured",
        started ? "true" : "false",
        (unsigned)SLZB_UART_PORT, (unsigned long)baud,
        flow == UART_HW_FLOWCTRL_CTS_RTS ? "true" : "false",
        (unsigned)heap_caps_get_total_size(MALLOC_CAP_SPIRAM),
        (unsigned)heap_caps_get_free_size(MALLOC_CAP_INTERNAL | MALLOC_CAP_8BIT),
        (unsigned)heap_caps_get_minimum_free_size(MALLOC_CAP_INTERNAL | MALLOC_CAP_8BIT),
        (unsigned)heap_caps_get_largest_free_block(MALLOC_CAP_INTERNAL | MALLOC_CAP_8BIT),
        transport.key_configured ? "true" : "false", SECURE_ZLOE_QUEUE_DEPTH,
        (unsigned long)transport.tx_ok, (unsigned long)transport.tx_dropped,
        (unsigned long)transport.rx_ok, (unsigned long)transport.rx_auth_failed,
        (unsigned long)transport.rx_replay, (unsigned long)transport.rx_malformed);
    for (size_t i = 0; i < peer_count && n > 0 && (size_t)n < sizeof(response); ++i) {
        char eui[17];
        to_hex(peers[i].eui64, 8, eui);
        n += snprintf(response + n, sizeof(response) - (size_t)n,
                      "%s{\"eui64\":\"%s\",\"nwk\":%u,\"live\":%s,"
                      "\"lqi\":%u,\"last_rx_age_ms\":%lu}",
                      i == 0 ? "" : ",", eui, peers[i].nwk,
                      peers[i].live ? "true" : "false", peers[i].lqi,
                      (unsigned long)peers[i].last_rx_age_ms);
    }
    if (n < 0 || (size_t)n >= sizeof(response) - 3) {
        return httpd_resp_send_err(req, HTTPD_500_INTERNAL_SERVER_ERROR, "status overflow");
    }
    memcpy(response + n, "]}", 3);
    httpd_resp_set_type(req, "application/json");
    return httpd_resp_send(req, response, n + 2);
}

static esp_err_t backbone_key_put(httpd_req_t *req)
{
    if (!authorized(req)) {
        return ESP_OK;
    }
    uint8_t key[32];
    if (recv_exact(req, key, sizeof(key)) != ESP_OK) {
        return httpd_resp_send_err(req, HTTPD_400_BAD_REQUEST, "expected 32 raw key bytes");
    }
    esp_err_t err = secure_zloe_set_key(key);
    memset(key, 0, sizeof(key));
    if (err != ESP_OK) {
        return httpd_resp_send_err(req, HTTPD_500_INTERNAL_SERVER_ERROR, esp_err_to_name(err));
    }
    return httpd_resp_sendstr(req, "{\"configured\":true}");
}

static bool valid_id(const uint8_t id[8])
{
    static const uint8_t zero[8] = {0};
    static const uint8_t ones[8] = {255, 255, 255, 255, 255, 255, 255, 255};
    return memcmp(id, zero, 8) != 0 && memcmp(id, ones, 8) != 0;
}

static bool valid_peer(const peer_record_t *peer)
{
    static const uint8_t mapped[12] = {[10] = 0xff, [11] = 0xff};
    const uint8_t *bytes = (const uint8_t *)&peer->addr;
    return valid_id(peer->eui64) && valid_id(peer->epan) && peer->nwk < 0xfff8 &&
           peer->coordinator == (peer->nwk == 0) &&
           memcmp(bytes, mapped, 12) == 0 && bytes[12] != 0 &&
           bytes[12] != 127 && bytes[12] < 224 &&
           peer->addr.port == SECURE_ZLOE_PORT && bytes[18] == 0 &&
           bytes[19] == 0 && peer->addr.scope == 0;
}

// The lab has one peer. Neither an HTTP retry nor a reboot can replace it.
static esp_err_t configure_peer(const peer_record_t *requested)
{
    nvs_handle_t nvs;
    esp_err_t err = nvs_open("zig-peers", NVS_READWRITE, &nvs);
    if (err != ESP_OK) {
        return err;
    }
    peer_record_t peer;
    size_t len = sizeof(peer);
    err = nvs_get_blob(nvs, "peer0", &peer, &len);
    if (err == ESP_ERR_NVS_NOT_FOUND && requested == NULL) {
        nvs_close(nvs);
        return ESP_OK;
    }
    secure_zloe_stats_t transport;
    secure_zloe_get_stats(&transport);
    if (!transport.key_configured) {
        nvs_close(nvs);
        return ESP_ERR_INVALID_STATE;
    }
    if (err == ESP_ERR_NVS_NOT_FOUND && requested != NULL) {
        memcpy(&peer, requested, sizeof(peer));
        err = nvs_set_blob(nvs, "peer0", &peer, sizeof(peer));
        if (err == ESP_OK) {
            err = nvs_commit(nvs);
        }
    } else if (err == ESP_OK && (len != sizeof(peer) || !valid_peer(&peer) ||
               (requested && memcmp(requested, &peer, sizeof(peer)) != 0))) {
        err = ESP_ERR_INVALID_STATE;
    }
    nvs_close(nvs);
    if (err != ESP_OK) {
        return err;
    }

    ziggurat_zloe_addr_t addr;
    memcpy(&addr, &peer.addr, sizeof(addr));
    if (!esp_openthread_lock_acquire(pdMS_TO_TICKS(1000))) {
        return ESP_ERR_TIMEOUT;
    }
    if (secure_zloe_set_peer(&addr)) {
        ziggurat_zloe_peer_resolved(peer.eui64, peer.epan, peer.nwk,
                                    peer.coordinator != 0, &addr, 1);
    } else {
        err = ESP_ERR_INVALID_STATE;
    }
    esp_openthread_lock_release();
    return err;
}

static esp_err_t peer_put(httpd_req_t *req)
{
    if (!authorized(req)) {
        return ESP_OK;
    }
    peer_record_t peer;
    if (recv_exact(req, (uint8_t *)&peer, sizeof(peer)) != ESP_OK || !valid_peer(&peer)) {
        return httpd_resp_send_err(req, HTTPD_400_BAD_REQUEST, "invalid peer record");
    }
    esp_err_t err = configure_peer(&peer);
    if (err != ESP_OK) {
        return httpd_resp_send_err(req, HTTPD_500_INTERNAL_SERVER_ERROR, esp_err_to_name(err));
    }
    return httpd_resp_sendstr(req, "{\"configured\":true}");
}

static esp_err_t control_post(httpd_req_t *req)
{
    if (!authorized(req)) {
        return ESP_OK;
    }
    if (req->content_len < 3 || req->content_len > CONTROL_FRAME_MAX) {
        return httpd_resp_send_err(req, HTTPD_400_BAD_REQUEST, "invalid control frame size");
    }
    uint8_t input[CONTROL_FRAME_MAX];
    if (recv_exact(req, input, req->content_len) != ESP_OK) {
        return httpd_resp_send_err(req, HTTPD_400_BAD_REQUEST, "short control frame");
    }
    uint16_t input_header = (uint16_t)input[1] | ((uint16_t)input[2] << 8);
    uint16_t request_id = input_header >> 2;
    if ((input_header & 3u) != 0) {
        return httpd_resp_send_err(req, HTTPD_400_BAD_REQUEST, "frame is not a request");
    }
    // Keep the approved lab channel fixed. The shared NCP API also has
    // SetChannel (0x35), SendGpdf (0x39), scans and capture (0x40..43).
    if (input[0] == 0x35 || input[0] == 0x39 || (input[0] >= 0x40 && input[0] <= 0x43)) {
        return httpd_resp_send_err(req, HTTPD_400_BAD_REQUEST, "fixed lab channel");
    }
    if (xSemaphoreTake(s_control_lock, pdMS_TO_TICKS(5000)) != pdTRUE) {
        return httpd_resp_send_err(req, HTTPD_500_INTERNAL_SERVER_ERROR, "control busy");
    }
    if (!esp_openthread_lock_acquire(pdMS_TO_TICKS(1000))) {
        xSemaphoreGive(s_control_lock);
        return httpd_resp_send_err(req, HTTPD_500_INTERNAL_SERVER_ERROR, "OT busy");
    }
    ziggurat_host_frame(input, req->content_len);
    esp_openthread_lock_release();
    httpd_resp_set_type(req, "application/octet-stream");
    QueueHandle_t queue = ziggurat_control_queue();
    control_frame_t frame;
    esp_err_t result = ESP_FAIL;
    for (unsigned i = 0; i < 128; ++i) {
        if (xQueueReceive(queue, &frame, pdMS_TO_TICKS(2000)) != pdTRUE) {
            httpd_resp_send_err(req, HTTPD_500_INTERNAL_SERVER_ERROR, "control timeout");
            result = ESP_OK;
            break;
        }
        if (!esp_openthread_lock_acquire(pdMS_TO_TICKS(1000))) {
            break;
        }
        ziggurat_host_send_ready();
        esp_openthread_lock_release();
        if (frame.len < 3) {
            continue;
        }
        uint16_t h = (uint16_t)frame.data[1] | ((uint16_t)frame.data[2] << 8);
        uint8_t type = h & 3u;
        uint16_t id = h >> 2;
        if (type == 3 || id != request_id || frame.data[0] != input[0]) {
            continue;
        }
        uint8_t prefix[2] = {(uint8_t)frame.len, (uint8_t)(frame.len >> 8)};
        if (httpd_resp_send_chunk(req, (char *)prefix, sizeof(prefix)) != ESP_OK ||
            httpd_resp_send_chunk(req, (char *)frame.data, frame.len) != ESP_OK) {
            break;
        }
        if (type == 1) {
            result = httpd_resp_send_chunk(req, NULL, 0);
            break;
        }
    }
    xSemaphoreGive(s_control_lock);
    return result;
}

static esp_err_t load_token(void)
{
    nvs_handle_t nvs = 0;
    esp_err_t err = nvs_open("zig-mgmt", NVS_READWRITE, &nvs);
    size_t len = sizeof(s_token);
    bool created = false;
    if (err == ESP_OK) {
        err = nvs_get_blob(nvs, "token", s_token, &len);
        if (err == ESP_OK && len != sizeof(s_token)) {
            err = ESP_ERR_INVALID_SIZE;
        }
    }
    if (err == ESP_ERR_NVS_NOT_FOUND && nvs != 0) {
        esp_fill_random(s_token, sizeof(s_token));
        err = nvs_set_blob(nvs, "token", s_token, sizeof(s_token));
        if (err == ESP_OK) {
            err = nvs_commit(nvs);
            created = err == ESP_OK;
        }
    }
    if (nvs != 0) {
        nvs_close(nvs);
    }
    to_hex(s_token, sizeof(s_token), s_token_hex);
    if (created) {
        ESP_LOGW(TAG, "event=initial_management_token token=%s store_off_device=true", s_token_hex);
    }
    return err;
}

esp_err_t management_start(void)
{
    ESP_RETURN_ON_ERROR(load_token(), TAG, "management token");
    ESP_RETURN_ON_ERROR(configure_peer(NULL), TAG, "pinned peer");
    s_control_lock = xSemaphoreCreateMutex();
    if (s_control_lock == NULL) {
        return ESP_ERR_NO_MEM;
    }
    httpd_config_t config = HTTPD_DEFAULT_CONFIG();
    config.stack_size = 6144;
    config.max_uri_handlers = 8;
    httpd_handle_t server = NULL;
    ESP_RETURN_ON_ERROR(httpd_start(&server, &config), TAG, "HTTP server");
    const httpd_uri_t routes[] = {
        {.uri = "/v1/status", .method = HTTP_GET, .handler = status_get},
        {.uri = "/v1/control", .method = HTTP_POST, .handler = control_post},
        {.uri = "/v1/backbone-key", .method = HTTP_PUT, .handler = backbone_key_put},
        {.uri = "/v1/peer", .method = HTTP_PUT, .handler = peer_put},
    };
    for (size_t i = 0; i < sizeof(routes) / sizeof(routes[0]); ++i) {
        ESP_RETURN_ON_ERROR(httpd_register_uri_handler(server, &routes[i]), TAG, "HTTP route");
    }
    ESP_LOGI(TAG, "event=management_ready port=%u auth=bearer", config.server_port);
    return ESP_OK;
}
