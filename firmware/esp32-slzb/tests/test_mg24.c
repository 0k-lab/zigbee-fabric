// In-memory Gecko, persistent ticket and owner verifier. No serial or network I/O.
#include "mg24.h"
#include "owner.h"
#include "nvs.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>

static uint8_t store[256];
static size_t stored;
static unsigned loaders, boots, packets, naks;
static const uint8_t *response;
static size_t left;
enum { OK, WRONG_LOADER, NAK_ONCE, NAK_FOREVER, CANCEL, POWER, EOT_LOST, ABORTED,
       NO_COMMIT, BAD_READ, RESET_FAILED };
static int fault;

int64_t esp_timer_get_time(void) { return 1234; }

esp_err_t nvs_open(const char *name, nvs_open_mode_t mode, nvs_handle_t *handle)
{
    assert(!strcmp(name, "zig-mgmt"));
    *handle = mode;
    return ESP_OK;
}
void nvs_close(nvs_handle_t handle) { (void)handle; }
esp_err_t nvs_get_blob(nvs_handle_t h, const char *key, void *data, size_t *len)
{
    (void)h;
    assert(!strcmp(key, "mg24-v1"));
    if (fault == BAD_READ) return -1;
    if (!stored) return ESP_ERR_NVS_NOT_FOUND;
    assert(stored <= *len);
    *len = stored;
    memcpy(data, store, stored);
    return ESP_OK;
}
esp_err_t nvs_set_blob(nvs_handle_t h, const char *key, const void *data, size_t len)
{
    assert(h == NVS_READWRITE && !strcmp(key, "mg24-v1") && len <= sizeof(store));
    memcpy(store, data, len);
    stored = len;
    return ESP_OK;
}
esp_err_t nvs_commit(nvs_handle_t h)
{
    assert(h == NVS_READWRITE);
    return fault == NO_COMMIT ? -1 : ESP_OK;
}

#define MENU "\r\nGecko Bootloader v2.05.03\r\n1. upload gbl\r\n2. run\r\n3. ebl info\r\nBL > "
#define REPLY(bytes) do { response = (const uint8_t *)(bytes); left = sizeof(bytes)-1; } while (0)

bool mg24_reset(bool loader)
{
    if (!loader) {
        ++boots;
        return fault != RESET_FAILED;
    }
    ++loaders;
    packets = naks = 0;
    if (fault == WRONG_LOADER) REPLY("\r\nGecko Bootloader v2.05.04\r\nBL > ");
    else REPLY(MENU "\0");
    return true;
}
void mg24_release(void) {}
int mg24_receive(unsigned timeout)
{
    assert(timeout && timeout <= 3000);
    if (!left) return -1;
    --left;
    return *response++;
}

bool mg24_send(const uint8_t *data, size_t len)
{
    if (len == 1 && *data == '1') {
        assert(!packets && left == 1 && !*response);
        REPLY("\0\r\nbegin upload\r\n\0C");
    } else if (len == 1 && *data == 4) {
        assert(packets == (mg24_size + 127) / 128);
        if (fault == EOT_LOST) return true;
        if (fault == ABORTED) REPLY("\006\r\nSerial upload aborted\r\n");
        else REPLY("\006\r\nSerial upload complete\r\n\0" MENU);
    } else {
        assert(!left && len == 133 && data[0] == 1);
        assert(data[1] == (uint8_t)(packets + 1) && data[1] + data[2] == 255);
        for (size_t i = 0; i < 128; ++i) {
            size_t offset = packets * 128 + i;
            assert(data[3+i] == (offset < mg24_size ? mg24_image[offset] : 0x1a));
        }
        // The complete XMODEM data and its two CRC bytes have residue zero.
        unsigned crc = 0;
        for (size_t i = 3; i < len; ++i)
            for (int bit = 7; bit >= 0; --bit)
                crc = ((crc << 1) & 0xffff) ^ ((((crc >> 15) ^ (data[i] >> bit)) & 1) ? 0x1021 : 0);
        assert(crc == 0);
        if (fault == POWER && packets == 2) return true;
        if (fault == CANCEL) REPLY("\030");
        else if (fault == NAK_FOREVER || (fault == NAK_ONCE && !naks)) {
            ++naks;
            REPLY("\025");
        } else {
            ++packets;
            REPLY("\006");
        }
    }
    return true;
}

static const char previous[] = "SL-OPENTHREAD/previous; EFR32; test";
static uint8_t challenge[70], actions[3][105];
static const uint8_t *elf = challenge + 38;
static const uint8_t *eui = actions[0] + 65;

static bool request(unsigned action)
{
    uint8_t *body = actions[action-1];
    owner_issue(challenge);
    assert(owner_approve(OWNER_RADIO, body+64, 41, body));
    assert(!owner_approve(OWNER_RADIO, body+64, 41, body));
    return mg24_request(body+64);
}

static void stage(void)
{
    fault = OK;
    stored = loaders = boots = packets = 0;
    assert(mg24_boot(elf, true) && mg24_identify(eui, previous));
    assert(!request(2) && !request(3));
    assert(request(1) && !request(1));
    assert(!loaders && !boots);
}

int main(void)
{
    assert(fread(challenge, 1, sizeof(challenge), stdin) == sizeof(challenge));
    assert(fread(actions, 1, sizeof(actions), stdin) == sizeof(actions));
    uint8_t *body = actions[0];
    assert(!memcmp(body+73, mg24_digest, 32));
    for (unsigned i = 64; i < 105; ++i) {
        owner_issue(challenge);
        body[i] ^= 1;
        assert(!owner_approve(OWNER_RADIO, body+64, 41, body));
        body[i] ^= 1;
    }
    assert(mg24_boot(elf, true) && mg24_identify(eui, "bad\"version") && !request(1));
    assert(mg24_identify(eui, previous));
    for (unsigned i = 64; i < 105; ++i) {
        body[i] ^= 1;
        assert(!mg24_request(body+64));
        body[i] ^= 1;
    }
    stage();
    fault = NAK_ONCE;
    assert(mg24_boot(elf, true) && naks == 1 && boots == 1);
    assert(mg24_identify(eui, mg24_version) && !strcmp(mg24_status(), "current"));
    assert(!request(1) && mg24_boot(elf, false) && loaders == 1);
    for (int problem = WRONG_LOADER; problem <= RESET_FAILED; ++problem) {
        if (problem == NAK_ONCE) continue;
        stage();
        fault = problem;
        assert(!mg24_boot(elf, true));
        if (fault == WRONG_LOADER) assert(!packets);
        if (fault == NAK_FOREVER) assert(naks == 3);
        if (fault == NO_COMMIT || fault == BAD_READ) assert(!loaders);
        unsigned before = loaders;
        fault = OK;
        assert(!mg24_boot(elf, false) && !mg24_boot(elf, true) && loaders == before);
        assert(!request(1) && request(2));
        assert(mg24_boot(elf, true) && loaders == before);
        assert(mg24_identify(eui, problem == EOT_LOST ? mg24_version : previous));
    }
    stage();
    assert(!mg24_boot(elf, false) && !loaders);
    assert(!request(3) && request(2) && mg24_boot(elf, true) && !loaders);
    // Simulate a reset in the IDF driver before any identity response.
    assert(!mg24_boot(elf, false) && !strcmp(mg24_status(), "unconfirmed"));
    assert(request(3) && mg24_boot(elf, true) && loaders == 1);
    assert(!mg24_identify(eui, previous));
    assert(!mg24_boot(elf, true) && !request(3));
    assert(request(2) && mg24_boot(elf, true) && loaders == 1);
    assert(mg24_identify(eui, mg24_version));
    stage();
    assert(mg24_boot(elf, true));
    assert(!mg24_identify((uint8_t[8]){1}, mg24_version));
    assert(!mg24_boot(elf, true) && !request(3) && !request(2));
    stage();
    assert(!mg24_boot((uint8_t[32]){1}, true) && !loaders && !request(3));
    stage();
    --stored;
    assert(!mg24_boot(elf, true) && !loaders);
    printf("Signed MG24 operations, %zu-byte XMODEM, interruption and recovery OK\n", mg24_size);
}
