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
#include "owner.h"
#ifdef FABRIC_SIGNED_MAINTENANCE
#include "esp_app_desc.h"
#include "esp_mac.h"
#include "esp_netif.h"
#include "esp_system.h"
#include "esp_timer.h"
#include "lwip/sockets.h"
#include "restart_reply.h"
#ifdef FABRIC_RELEASE_KEY
#include "mbedtls/platform_util.h"
#endif
#ifdef FABRIC_MG24_OTA
#include "mg24.h"
#endif
#endif

#define CONTROL_FRAME_MAX 512

typedef struct {
    uint16_t len;
    uint8_t data[CONTROL_FRAME_MAX];
} control_frame_t;

extern QueueHandle_t ziggurat_control_queue(void);

static const char *TAG = "zig-mgmt";
#ifdef FABRIC_RELEASE_KEY
// Store both credentials atomically. Only the first half is ever a bearer.
static uint8_t s_token[32 + 32];
#define UPDATE_STATUS "release_update"
#else
static uint8_t s_token[32];
#define UPDATE_STATUS "owner_update"
#endif
static char s_token_hex[65];
static SemaphoreHandle_t s_control_lock;
static bool s_recovery;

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
    // A failed restore is not a new device. Retain authenticated diagnostics
    // while denying all writes, including first-boot provisioning requests.
    if (!s_recovery && req->method != HTTP_GET && ziggurat_restore_status(NULL, NULL)) {
        httpd_resp_send_err(req, HTTPD_403_FORBIDDEN, "Zigbee startup blocked");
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
    ziggurat_zloe_peer_t peers[1];
    if (!esp_openthread_lock_acquire(pdMS_TO_TICKS(1000))) {
        return httpd_resp_send_err(req, HTTPD_500_INTERNAL_SERVER_ERROR, "OT busy");
    }
    ziggurat_runtime_status(&role, &started);
    uint32_t nwk, aps;
    const char *blocked = ziggurat_restore_status(&nwk, &aps);
    size_t peer_count = ziggurat_zloe_peers(peers, 1);
    esp_openthread_lock_release();
    uint32_t baud = 0;
    uart_hw_flowcontrol_t flow;
    if (uart_get_baudrate(SLZB_UART_PORT, &baud) != ESP_OK ||
        uart_get_hw_flow_ctrl(SLZB_UART_PORT, &flow) != ESP_OK) {
        return httpd_resp_send_err(req, HTTPD_500_INTERNAL_SERVER_ERROR, "UART unavailable");
    }
    char response[1024];
#ifdef FABRIC_SIGNED_MAINTENANCE
    char elf[65];
    uint32_t running_offset, boot_offset;
    owner_app_offsets(&running_offset, &boot_offset);
    to_hex(esp_app_get_description()->app_elf_sha256, 32, elf);
#endif
    int n = snprintf(response, sizeof(response),
        "{\"schema\":1,\"role\":\"%s\",\"started\":%s,"
        "\"startup_block\":%s%s%s,\"nwk_reserved_through\":%lu,\"aps_reserved_through\":%lu,"
#ifdef FABRIC_SIGNED_MAINTENANCE
        "\"" UPDATE_STATUS "\":{"
#ifdef FABRIC_RELEASE_KEY
        "\"build\":\"" FABRIC_RELEASE_BUILD "\","
#endif
        "\"elf_sha256\":\"%s\",\"largest_psram\":%u,"
        "\"running_offset\":%lu,\"boot_offset\":%lu},"
#endif
        "\"spinel\":{\"uart\":%u,\"baud\":%lu,\"hardware_flow_control\":%s},"
        "\"heap\":{\"psram_heap_total\":%u,\"free\":%u,\"minimum_free\":%u,\"largest\":%u},"
        "\"backbone\":{\"authenticated\":%s,\"queue_depth\":%u,"
        "\"tx_ok\":%lu,\"tx_dropped\":%lu,\"rx_ok\":%lu,"
        "\"rx_auth_failed\":%lu,\"rx_replay\":%lu,\"rx_malformed\":%lu},"
        "\"peers\":[",
        role == 0 ? "coordinator" : role == 1 ? "router" : "unconfigured",
        started ? "true" : "false",
        blocked ? "\"" : "", blocked ? blocked : "null", blocked ? "\"" : "",
        (unsigned long)nwk, (unsigned long)aps,
#ifdef FABRIC_SIGNED_MAINTENANCE
        elf, (unsigned)heap_caps_get_largest_free_block(MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT),
        (unsigned long)running_offset, (unsigned long)boot_offset,
#endif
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

#ifdef ZIGGURAT_PUBLIC_PHY
// Called once by the OT worker while writes are still blocked.
bool fabric_setup_begin(bool keyed);
bool fabric_setup_active(void);
bool fabric_setup_allowed(void)
{
    secure_zloe_stats_t transport;
    secure_zloe_get_stats(&transport);
    return fabric_setup_begin(transport.key_configured);
}
#endif

static esp_err_t backbone_key_put(httpd_req_t *req)
{
    if (!authorized(req)) {
        return ESP_OK;
    }
#ifdef ZIGGURAT_PUBLIC_PHY
    if (!fabric_setup_active()) {
        return httpd_resp_send_err(req, HTTPD_403_FORBIDDEN, "commissioning closed");
    }
#endif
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

// Normal provisioning is still write-once, including after an owner rebind.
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
#ifdef ZIGGURAT_PUBLIC_PHY
    if (!fabric_setup_active()) {
        return httpd_resp_send_err(req, HTTPD_403_FORBIDDEN, "commissioning closed");
    }
#endif
    peer_record_t peer;
    if (recv_exact(req, (uint8_t *)&peer, sizeof(peer)) != ESP_OK || !valid_peer(&peer)) {
        return httpd_resp_send_err(req, HTTPD_400_BAD_REQUEST, "invalid peer record");
    }
#ifdef ZIGGURAT_PUBLIC_PHY
    if (!peer.coordinator || peer.nwk != 0 || !private_host(peer.addr.addr + 12)) {
        return httpd_resp_send_err(req, HTTPD_400_BAD_REQUEST, "expected private coordinator");
    }
#endif
    esp_err_t err = configure_peer(&peer);
    if (err != ESP_OK) {
        return httpd_resp_send_err(req, HTTPD_500_INTERNAL_SERVER_ERROR, esp_err_to_name(err));
    }
    return httpd_resp_sendstr(req, "{\"configured\":true}");
}

#ifdef FABRIC_SIGNED_MAINTENANCE
// Synchronous handlers execute serially on the HTTP server task. A blank
// board and an unsuccessful shutdown must never open a maintenance window.
static int64_t s_maintenance_until;

static bool maintenance_ready(void)
{
    if (s_recovery) return true; // Only radio and challenge handlers are registered.
    uint8_t role;
    bool started;
    ziggurat_runtime_status(&role, &started);
    return role == UINT8_MAX && !started && esp_timer_get_time() < s_maintenance_until;
}

static esp_err_t challenge_get(httpd_req_t *req)
{
    if (!authorized(req)) {
        return ESP_OK;
    }
    uint8_t challenge[OWNER_CHALLENGE_SIZE];
    if (!maintenance_ready() || esp_read_mac(challenge, ESP_MAC_ETH) != ESP_OK) {
        return httpd_resp_send_err(req, HTTPD_400_BAD_REQUEST, "maintenance unavailable");
    }
    esp_fill_random(challenge + 6, 32);
    memcpy(challenge + 38, esp_app_get_description()->app_elf_sha256, 32);
    owner_issue(challenge);
    httpd_resp_set_hdr(req, "Cache-Control", "no-store");
    httpd_resp_set_type(req, "application/octet-stream");
    return httpd_resp_send(req, (const char *)challenge, sizeof(challenge));
}

static esp_err_t respond_and_restart(httpd_req_t *req, bool committed)
{
    int fd = httpd_req_to_sockfd(req);
    int enabled = 1;
    if (fd >= 0) setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &enabled, sizeof(enabled));
    httpd_resp_set_hdr(req, "Connection", "close");
    if (committed) {
        httpd_resp_set_type(req, "application/json");
    } else {
        httpd_resp_set_status(req, "500 Internal Server Error");
        httpd_resp_set_type(req, "text/plain");
    }
    esp_err_t sent = httpd_resp_sendstr(req, committed ? "{\"restarting\":true}" : "peer commit uncertain");
    if (sent != ESP_OK || !finish_restart_reply(fd)) {
        ESP_LOGW(TAG, "Restart reply unconfirmed, check state after boot");
    }
    // A lost connection must never cancel a committed change or retry a write.
    esp_restart();
}

#ifdef FABRIC_MG24_OTA
static esp_err_t radio_get(httpd_req_t *req)
{
    if (!authorized(req)) return ESP_OK;
    char digest[65], elf[65], response[576];
    to_hex(mg24_digest, 32, digest);
    to_hex(esp_app_get_description()->app_elf_sha256, 32, elf);
    int n = snprintf(response, sizeof(response),
        "{\"state\":\"%s\",\"recovery\":%s,\"elf_sha256\":\"%s\","
        "\"gbl_sha256\":\"%s\",\"target\":\"%s\",\"running\":\"%s\"}",
        mg24_status(), s_recovery ? "true" : "false", elf, digest, mg24_version, mg24_running());
    if (n < 0 || (size_t)n >= sizeof(response))
        return httpd_resp_send_err(req, HTTPD_500_INTERNAL_SERVER_ERROR, "radio status overflow");
    httpd_resp_set_type(req, "application/json");
    return httpd_resp_send(req, response, n);
}

static esp_err_t radio_put(httpd_req_t *req)
{
    if (!authorized(req)) return ESP_OK;
    uint8_t body[64 + 41];
    uint32_t running, boot;
    owner_app_offsets(&running, &boot);
    if ((running != 0x20000 && running != 0x420000) || running != boot || !maintenance_ready() ||
        recv_exact(req, body, sizeof(body)) != ESP_OK || !maintenance_ready() ||
        !owner_approve(OWNER_RADIO, body + 64, 41, body)) {
        owner_cancel();
        return httpd_resp_send_err(req, HTTPD_400_BAD_REQUEST, "radio operation rejected");
    }
    s_maintenance_until = 0;
    if (!mg24_request(body + 64)) {
        return httpd_resp_send_err(req, HTTPD_400_BAD_REQUEST, "check radio state");
    }
    return respond_and_restart(req, true);
}
#endif

static esp_err_t update_put(httpd_req_t *req)
{
    if (!authorized(req)) {
        return ESP_FAIL;
    }
    size_t total = req->content_len;
    if (!maintenance_ready() || total < UPDATE_PREFIX + 320 || total > UPDATE_PREFIX + OWNER_IMAGE_MAX) {
        httpd_resp_send_err(req, HTTPD_400_BAD_REQUEST, "update unavailable");
        return ESP_FAIL;
    }
    uint8_t *body = heap_caps_malloc(total, MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT);
    if (!body) {
        httpd_resp_send_err(req, HTTPD_500_INTERNAL_SERVER_ERROR, "update buffer unavailable");
        return ESP_FAIL;
    }
    size_t received = 0;
    while (received < total && maintenance_ready()) {
        int n = httpd_req_recv(req, (char *)body + received, total - received);
        if (n <= 0) {
            break;
        }
        received += (size_t)n;
    }
    uint8_t *image = body + UPDATE_PREFIX;
    size_t len = total - UPDATE_PREFIX;
    if (received != total || !maintenance_ready() ||
#ifdef FABRIC_RELEASE_KEY
        !release_approve_image(image, len, body, s_token + 32) ||
#else
        !owner_approve_image(image, len, body) ||
#endif
        !maintenance_ready()) {
        owner_cancel();
        free(body);
        httpd_resp_send_err(req, HTTPD_400_BAD_REQUEST, "update rejected");
        return ESP_FAIL;
    }
    s_maintenance_until = 0;
    bool installed = install_inactive_app(image, len);
    free(body);
    if (!installed) {
        return httpd_resp_send_err(req, HTTPD_500_INTERNAL_SERVER_ERROR, "check boot selector");
    }
    return respond_and_restart(req, true);
}

#ifdef FABRIC_OWNER_KEY
static esp_err_t rebind_put(httpd_req_t *req)
{
    if (!authorized(req)) {
        return ESP_OK;
    }
    uint8_t body[64 + REBIND_PAYLOAD_SIZE];
    const uint8_t *payload = body + 64;
    if (recv_exact(req, body, sizeof(body)) != ESP_OK || !maintenance_ready() ||
        !owner_approve(OWNER_REBIND, payload, REBIND_PAYLOAD_SIZE, body)) {
        return httpd_resp_send_err(req, HTTPD_400_BAD_REQUEST, "rebind rejected");
    }
    esp_netif_ip_info_t local;
    esp_netif_t *eth = esp_netif_get_handle_from_ifkey("ETH_DEF");
    nvs_handle_t nvs;
    if (!eth || esp_netif_get_ip_info(eth, &local) != ESP_OK || !local.ip.addr ||
        nvs_open("zig-peers", NVS_READWRITE, &nvs) != ESP_OK) {
        return httpd_resp_send_err(req, HTTPD_500_INTERNAL_SERVER_ERROR, "peer unavailable");
    }
    peer_record_t peer;
    size_t len = sizeof(peer);
    if (nvs_get_blob(nvs, "peer0", &peer, &len) != ESP_OK || len != sizeof(peer) ||
        !peer_rebind_prepare(&peer, payload, REBIND_PAYLOAD_SIZE, (const uint8_t *)&local.ip.addr) ||
        !maintenance_ready()) {
        nvs_close(nvs);
        return httpd_resp_send_err(req, HTTPD_400_BAD_REQUEST, "rebind rejected");
    }
    // Publish one complete old-or-new blob. Boot is the only place the
    // immutable UDP peer changes. Reboot even on an ambiguous storage error.
    s_maintenance_until = 0;
    peer_record_t check;
    bool committed = nvs_set_blob(nvs, "peer0", &peer, sizeof(peer)) == ESP_OK &&
                     nvs_commit(nvs) == ESP_OK &&
                     nvs_get_blob(nvs, "peer0", &check, &len) == ESP_OK &&
                     len == sizeof(peer) && memcmp(&peer, &check, sizeof(peer)) == 0;
    nvs_close(nvs);
    return respond_and_restart(req, committed);
}
#endif
#endif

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
#ifdef FABRIC_SIGNED_MAINTENANCE
    s_maintenance_until = 0;
    owner_cancel();
    uint8_t role;
    bool started;
    ziggurat_runtime_status(&role, &started);
    bool shutdown = input[0] == 0x03 && req->content_len == 3 && role == 1 && started;
#endif
    ziggurat_host_frame(input, req->content_len);
    esp_openthread_lock_release();
    httpd_resp_set_type(req, "application/octet-stream");
    QueueHandle_t queue = ziggurat_control_queue();
    control_frame_t frame;
    esp_err_t result = ESP_FAIL;
    // StartNetwork replies only after the driver has started and reserved counters.
    unsigned wait_ms = input[0] == 0x16 ? 15000 : 2000;
    for (unsigned i = 0; i < 128; ++i) {
        if (xQueueReceive(queue, &frame, pdMS_TO_TICKS(wait_ms)) != pdTRUE) {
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
#ifdef FABRIC_SIGNED_MAINTENANCE
            if (shutdown && frame.len == 4 && frame.data[3] == 0) {
                s_maintenance_until = esp_timer_get_time() + 60000000;
            }
#endif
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
    if (!s_recovery && err == ESP_ERR_NVS_NOT_FOUND && nvs != 0) {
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
    to_hex(s_token, 32, s_token_hex);
    if (created) {
        ESP_LOGW(TAG, "event=initial_management_token token=%s store_off_device=true", s_token_hex);
#ifdef FABRIC_RELEASE_KEY
        char secret[65];
        to_hex(s_token + 32, 32, secret);
        ESP_LOGW(TAG, "event=initial_update_secret secret=%s store_off_device=true", secret);
        mbedtls_platform_zeroize(secret, sizeof(secret));
#endif
    }
    return err;
}

esp_err_t management_start(bool recovery)
{
#ifndef FABRIC_MG24_OTA
    if (recovery) return ESP_ERR_INVALID_STATE;
#endif
    s_recovery = recovery;
    ESP_RETURN_ON_ERROR(load_token(), TAG, "management token");
    if (!recovery) ESP_RETURN_ON_ERROR(configure_peer(NULL), TAG, "pinned peer");
    s_control_lock = xSemaphoreCreateMutex();
    if (s_control_lock == NULL) {
        return ESP_ERR_NO_MEM;
    }
    httpd_config_t config = HTTPD_DEFAULT_CONFIG();
    config.stack_size = 6144;
#ifdef FABRIC_SIGNED_MAINTENANCE
    config.stack_size = 12288;
#endif
    config.max_uri_handlers = 9;
    httpd_handle_t server = NULL;
    ESP_RETURN_ON_ERROR(httpd_start(&server, &config), TAG, "HTTP server");
#ifdef FABRIC_MG24_OTA
    const httpd_uri_t radio_routes[] = {
        {.uri = "/v1/radio", .method = HTTP_GET, .handler = radio_get},
        {.uri = "/v1/radio", .method = HTTP_PUT, .handler = radio_put},
        {.uri = "/v1/challenge", .method = HTTP_GET, .handler = challenge_get},
    };
    for (size_t i = 0; i < sizeof(radio_routes) / sizeof(*radio_routes); ++i)
        ESP_RETURN_ON_ERROR(httpd_register_uri_handler(server, &radio_routes[i]), TAG, "radio route");
    if (recovery) return ESP_OK;
#endif
    const httpd_uri_t routes[] = {
        {.uri = "/v1/status", .method = HTTP_GET, .handler = status_get},
        {.uri = "/v1/control", .method = HTTP_POST, .handler = control_post},
        {.uri = "/v1/backbone-key", .method = HTTP_PUT, .handler = backbone_key_put},
        {.uri = "/v1/peer", .method = HTTP_PUT, .handler = peer_put},
#ifdef FABRIC_SIGNED_MAINTENANCE
#ifdef FABRIC_OWNER_KEY
        {.uri = "/v1/rebind", .method = HTTP_PUT, .handler = rebind_put},
#endif
#ifndef FABRIC_MG24_OTA
        {.uri = "/v1/challenge", .method = HTTP_GET, .handler = challenge_get},
#endif
        {.uri = "/v1/update", .method = HTTP_PUT, .handler = update_put},
#endif
    };
    for (size_t i = 0; i < sizeof(routes) / sizeof(routes[0]); ++i) {
        ESP_RETURN_ON_ERROR(httpd_register_uri_handler(server, &routes[i]), TAG, "HTTP route");
    }
    ESP_LOGI(TAG, "event=management_ready port=%u auth=bearer", config.server_port);
    return ESP_OK;
}
