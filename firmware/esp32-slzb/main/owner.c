#include "owner.h"
#ifdef FABRIC_SIGNED_MAINTENANCE
#include <string.h>
#include "mbedtls/ecdsa.h"
#include "mbedtls/sha256.h"
#ifdef ESP_PLATFORM
#include "esp_timer.h"
#else
extern int64_t esp_timer_get_time(void);
#endif

#ifdef FABRIC_RELEASE_KEY
#include "mbedtls/md.h"
#include "mbedtls/constant_time.h"
#define PIN_PREFIX "ZBF-RELEASE-U-v1:"
static const char pin[] = PIN_PREFIX FABRIC_RELEASE_KEY;
#else
#define PIN_PREFIX "ZBF-U-v1:"
static const char pin[] = PIN_PREFIX FABRIC_OWNER_KEY;
#endif
static uint8_t pending[OWNER_CHALLENGE_SIZE];
static int64_t expires;
_Static_assert(sizeof(pin) == sizeof(PIN_PREFIX) + 130, "bad P-256 key length");

void owner_issue(const uint8_t challenge[OWNER_CHALLENGE_SIZE])
{
    memcpy(pending, challenge, sizeof(pending));
    expires = esp_timer_get_time() + 60000000;
}

void owner_cancel(void)
{
    expires = 0;
}

static bool verify_digest(const uint8_t digest[32], const uint8_t signature[64])
{
    // Keep a recognizable key pin in the binary for the offline signer.
    const char *encoded = pin + sizeof(PIN_PREFIX) - 1;
    uint8_t key[65];
    for (size_t i = 0; i < sizeof(key); ++i) {
        const char *hex = "0123456789abcdef";
        const char *hi = strchr(hex, encoded[2*i]);
        const char *lo = strchr(hex, encoded[2*i + 1]);
        if (!hi || !lo) {
            return false;
        }
        key[i] = (uint8_t)(((hi - hex) << 4) | (lo - hex));
    }
    mbedtls_ecp_group group;
    mbedtls_ecp_point point;
    mbedtls_mpi r, s;
    mbedtls_ecp_group_init(&group);
    mbedtls_ecp_point_init(&point);
    mbedtls_mpi_init(&r);
    mbedtls_mpi_init(&s);
    bool valid = mbedtls_ecp_group_load(&group, MBEDTLS_ECP_DP_SECP256R1) == 0 &&
        mbedtls_ecp_point_read_binary(&group, &point, key, sizeof(key)) == 0 &&
        mbedtls_ecp_check_pubkey(&group, &point) == 0 &&
        mbedtls_mpi_read_binary(&r, signature, 32) == 0 &&
        mbedtls_mpi_read_binary(&s, signature + 32, 32) == 0 &&
        mbedtls_ecdsa_verify(&group, digest, 32, &point, &r, &s) == 0;
    mbedtls_mpi_free(&s);
    mbedtls_mpi_free(&r);
    mbedtls_ecp_point_free(&point);
    mbedtls_ecp_group_free(&group);
    return valid;
}

static bool compatible_image(const uint8_t *image, size_t len)
{
    uint8_t trailer[32];
    if (len < 320 || len > OWNER_IMAGE_MAX || image[0] != 0xe9 ||
        image[3] >> 4 != 4 || image[12] != 9 || image[13] != 0 || image[23] != 1 ||
        memcmp(image + 32, "\x32\x54\xcd\xab", 4) ||
        memcmp(image + 80, "ziggurat_slzb_esp32s3_u", sizeof("ziggurat_slzb_esp32s3_u")) ||
        memcmp(image + 176, pending + 38, 32) == 0 ||
        mbedtls_sha256(image, len-32, trailer, 0) != 0 ||
        memcmp(image + len-32, trailer, 32)) {
        return false;
    }
    for (size_t offset = 0; offset + sizeof(pin) <= len - 32; ++offset) {
        if (image[offset] == pin[0] && !memcmp(image + offset, pin, sizeof(pin))) {
            return true;
        }
    }
    return false;
}

#ifdef FABRIC_RELEASE_KEY
bool release_approve_image(const uint8_t *image, size_t len, const uint8_t auth[UPDATE_PREFIX],
                           const uint8_t secret[32])
{
    // The project signature is reusable across APs. The operator approves
    // one exact release for this device, running ELF and fresh challenge.
    const int64_t deadline = expires;
    expires = 0;
    if (deadline <= esp_timer_get_time() || !compatible_image(image, len)) return false;
    const uint8_t *version = image + 48; // esp_app_desc_t.version
    if (memcmp(version, "zbf-u-", 6) || version[14] ||
        memcmp(version + 6, FABRIC_RELEASE_BUILD, 8) <= 0) return false;
    for (size_t i = 6; i < 14; ++i) {
        if (version[i] < '0' || version[i] > '9') return false;
    }

    uint8_t digest[32], tag[32];
    static const char domain[] = "ZigbeeFabric-Install-U-v1";
    uint8_t message[sizeof(domain) - 1 + sizeof(pending) + sizeof(digest)];
    if (mbedtls_sha256(image, len, digest, 0) != 0) return false;
    memcpy(message, domain, sizeof(domain) - 1);
    memcpy(message + sizeof(domain) - 1, pending, sizeof(pending));
    memcpy(message + sizeof(domain) - 1 + sizeof(pending), digest, sizeof(digest));
    return mbedtls_md_hmac(mbedtls_md_info_from_type(MBEDTLS_MD_SHA256), secret, 32,
                           message, sizeof(message), tag) == 0 &&
           mbedtls_ct_memcmp(tag, auth, 32) == 0 && verify_digest(digest, auth + 32) &&
           esp_timer_get_time() < deadline;
}
#else
bool owner_approve(uint8_t op, const uint8_t *payload, size_t len, const uint8_t signature[64])
{
    const int64_t deadline = expires;
    expires = 0;
    if (deadline <= esp_timer_get_time() ||
        !((op == OWNER_UPDATE && len == 36) || (op == OWNER_RADIO && len == 41) ||
          (op == OWNER_REBIND && len == 47))) {
        return false;
    }
    static const char domain[] = "ZigbeeFabric-SLZB-U-v1";
    uint8_t message[sizeof(domain) + sizeof(pending) + 47];
    memcpy(message, domain, sizeof(domain) - 1);
    message[sizeof(domain) - 1] = op;
    memcpy(message + sizeof(domain), pending, sizeof(pending));
    memcpy(message + sizeof(domain) + sizeof(pending), payload, len);
    uint8_t digest[32];
    if (mbedtls_sha256(message, sizeof(domain) + sizeof(pending) + len, digest, 0) != 0) {
        return false;
    }

    return verify_digest(digest, signature);
}

bool owner_approve_image(const uint8_t *image, size_t len, const uint8_t signature[64])
{
    // IDF 5.5.6 ESP32-S3, 16 MiB flash, SHA-256 trailer and U app descriptor.
    uint8_t manifest[36] = {(uint8_t)len, (uint8_t)(len >> 8), (uint8_t)(len >> 16), 0};
    if (!compatible_image(image, len) ||
        mbedtls_sha256(image, len, manifest+4, 0) != 0 ||
        !owner_approve(OWNER_UPDATE, manifest, sizeof(manifest), signature)) {
        expires = 0;
        return false;
    }
    return true;
}
#endif
#endif
