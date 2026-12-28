// MG24 application update on an enrolled U. No PAN or ESP OTA partition writes.
#include "mg24.h"
#include "mg24_image.h"
#include "mbedtls/sha256.h"
#include "nvs.h"
#include <string.h>

enum { IDLE, ARMED, INTERRUPTED, CHECK, CHECKING, LOCKED };
enum { INSTALL = 1, VERIFY, RETRY };
typedef struct {
    uint8_t phase, elf[32], digest[32], eui[8];
    char previous[128];
} ticket_t;

static ticket_t job;
static char running[128];

static bool image_ok(void)
{
    uint8_t hash[32];
    return mbedtls_sha256(mg24_image, mg24_size, hash, 0) == 0 &&
           !memcmp(mg24_digest, hash, sizeof(hash));
}

static bool read_job(nvs_handle_t nvs, ticket_t *record)
{
    size_t size = sizeof(*record);
    esp_err_t err = nvs_get_blob(nvs, "mg24-v1", record, &size);
    if (err == ESP_ERR_NVS_NOT_FOUND) {
        *record = (ticket_t){0};
        return true;
    }
    return err == ESP_OK && size == sizeof(*record);
}

// Publish one complete intent, read it back, then allow the next side effect.
static bool save(uint8_t phase)
{
    nvs_handle_t nvs;
    ticket_t next = job, check;
    next.phase = phase;
    job.phase = LOCKED;
    if (nvs_open("zig-mgmt", NVS_READWRITE, &nvs) != ESP_OK) return false;
    bool ok = nvs_set_blob(nvs, "mg24-v1", &next, sizeof(next)) == ESP_OK &&
              nvs_commit(nvs) == ESP_OK && read_job(nvs, &check) &&
              !memcmp(&next, &check, sizeof(next));
    nvs_close(nvs);
    if (ok) job = next;
    return ok;
}

static bool expect(const char *text)
{
    // The Gecko UART sends a trailing NUL after some menu strings.
    for (unsigned i = 0; i < 256; ++i) {
        int c = mg24_receive(i ? 100 : 3000);
        if (c < 0) return false;
        if (!c && !i) continue;
        if (c != *text++) return false;
        if (!*text) return true;
    }
    return false;
}

static bool menu(void)
{
    return expect("\r\nGecko Bootloader v2.05.03\r\n1. upload gbl\r\n"
                  "2. run\r\n3. ebl info\r\nBL > ");
}

static bool block(uint8_t sequence, const uint8_t *data, size_t len)
{
    uint8_t packet[133] = {1, sequence, (uint8_t)~sequence};
    memcpy(packet + 3, data, len);
    memset(packet + 3 + len, 0x1a, 128 - len);
    uint16_t crc = 0;
    for (size_t i = 3; i < 131; ++i) {
        crc ^= (uint16_t)packet[i] << 8;
        for (unsigned bit = 0; bit < 8; ++bit) {
            crc = (crc << 1) ^ ((crc & 0x8000) ? 0x1021 : 0);
        }
    }
    packet[131] = crc >> 8;
    packet[132] = (uint8_t)crc;
    for (unsigned attempt = 0; attempt < 3; ++attempt) {
        if (!mg24_send(packet, sizeof(packet))) return false;
        int reply = mg24_receive(3000);
        if (reply == 0x06) return true;
        if (reply != 0x15) return false; // Only retry explicit NAK.
    }
    return false;
}

static bool transfer(void)
{
    if (!mg24_reset(true) || !menu() || !mg24_send((const uint8_t *)"1", 1) ||
        !expect("\r\nbegin upload\r\n") || !expect("C")) return false;
    for (size_t offset = 0; offset < mg24_size; offset += 128) {
        size_t left = mg24_size - offset;
        if (!block((uint8_t)(1 + offset / 128), mg24_image + offset, left > 128 ? 128 : left))
            return false;
    }
    const uint8_t eot = 4;
    return mg24_send(&eot, 1) && mg24_receive(3000) == 0x06 &&
           expect("\r\nSerial upload complete\r\n") && menu();
}

bool mg24_boot(const uint8_t elf[32], bool software_reset)
{
    nvs_handle_t nvs;
    running[0] = 0;
    job = (ticket_t){0};
    esp_err_t err = nvs_open("zig-mgmt", NVS_READONLY, &nvs);
    if (err == ESP_OK) {
        bool ok = read_job(nvs, &job);
        nvs_close(nvs);
        if (!ok) job.phase = LOCKED;
    } else if (err != ESP_ERR_NVS_NOT_FOUND) {
        job.phase = LOCKED;
    }
    if (job.phase == IDLE) {
        memcpy(job.elf, elf, 32);
        memcpy(job.digest, mg24_digest, 32);
        return true;
    }
    if (job.phase > CHECKING || memcmp(job.elf, elf, 32) ||
        memcmp(job.digest, mg24_digest, 32) || !image_ok() ||
        !memchr(job.previous, 0, sizeof(job.previous)) || !job.previous[0]) {
        job.phase = LOCKED;
        return false;
    }
    if (job.phase == ARMED) {
        // Consume permission BEFORE pulsing BSL. A reboot cannot repeat a write.
        if (!save(INTERRUPTED) || !software_reset) return false;
        bool accepted = transfer();
        mg24_release();
        if (!accepted) return false;
    } else if (job.phase == CHECK) {
        // Only a separately authorized read-only boot can unlock a retry.
        if (!save(CHECKING)) return false;
    } else {
        return false;
    }
    // A reset during Spinel startup leaves INTERRUPTED or CHECKING.
    // The next boot must serve Ethernet before trying the radio again.
    bool ready = mg24_reset(false);
    mg24_release();
    return ready;
}

bool mg24_identify(const uint8_t eui[8], const char *version)
{
    // Never reflect arbitrary serial data into the authenticated JSON status.
    bool safe = version && !strncmp(version, "SL-OPENTHREAD/", 14) &&
                strlen(version) < sizeof(running) && strstr(version, "; EFR32; ");
    for (const char *c = version; safe && *c; ++c)
        if (*c < 32 || *c > 126 || *c == '"' || *c == '\\') safe = false;
    if (job.phase == INTERRUPTED || job.phase == CHECKING) {
        if (memcmp(job.eui, eui, 8)) {
            save(LOCKED); // Never offer another write to a different radio.
            return false;
        }
        if (!safe || (strcmp(version, mg24_version) &&
                      (job.phase != CHECKING || strcmp(version, job.previous))) ||
            !save(IDLE)) return false;
    }
    if (!safe) return job.phase == IDLE;
    if (job.phase != IDLE) return false;
    memcpy(job.eui, eui, 8);
    strcpy(running, version);
    return true;
}

bool mg24_request(const uint8_t payload[41])
{
    if (memcmp(payload + 1, job.eui, 8) || memcmp(payload + 9, mg24_digest, 32) ||
        !image_ok()) return false;
    if (job.phase == IDLE) {
        if (payload[0] != INSTALL || !running[0] || !strcmp(running, mg24_version)) return false;
        strcpy(job.previous, running);
    } else if (job.phase == INTERRUPTED || job.phase == CHECKING) {
        if (payload[0] == VERIFY) return save(CHECK);
        if (job.phase != CHECKING || payload[0] != RETRY) return false;
    } else {
        return false;
    }
    return save(ARMED);
}

const char *mg24_running(void) { return running; }

const char *mg24_status(void)
{
    switch (job.phase) {
    case IDLE:
        if (!running[0]) return "unsupported";
        return strcmp(running, mg24_version) ? "available" : "current";
    case INTERRUPTED: return "interrupted";
    case CHECKING: return "unconfirmed";
    case ARMED: case CHECK: return "pending";
    default: return "locked";
    }
}
