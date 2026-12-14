#include "secure_zloe_codec.h"
#include <string.h>
#include "mbedtls/gcm.h"
#include "mbedtls/md.h"
#include "mbedtls/platform_util.h"

static void put64(uint8_t *out, uint64_t value)
{
    for (unsigned i = 0; i < 8; ++i) {
        out[7 - i] = (uint8_t)(value >> (i * 8));
    }
}

static uint64_t get64(const uint8_t *in)
{
    uint64_t value = 0;
    for (unsigned i = 0; i < 8; ++i) {
        value = (value << 8) | in[i];
    }
    return value;
}

// Separate AES keys for the two senders. The counter lease is committed
// before use. Authenticate the entire header, including the exact length.
static bool crypt_packet(const uint8_t key[32], const uint8_t *header,
                         const uint8_t *in, size_t len, uint8_t *out, bool seal)
{
    uint8_t nonce[12] = {0};
    uint8_t derived[32];
    memcpy(nonce + 4, header + 13, 8);
    mbedtls_gcm_context ctx;
    mbedtls_gcm_init(&ctx);
    int rc = mbedtls_md_hmac(mbedtls_md_info_from_type(MBEDTLS_MD_SHA256),
                             key, 32, header, 13, derived);
    if (rc == 0) {
        rc = mbedtls_gcm_setkey(&ctx, MBEDTLS_CIPHER_ID_AES, derived, 256);
    }
    mbedtls_platform_zeroize(derived, sizeof(derived));
    if (rc == 0 && seal) {
        rc = mbedtls_gcm_crypt_and_tag(&ctx, MBEDTLS_GCM_ENCRYPT, len, nonce,
                sizeof(nonce), header, SECURE_ZLOE_WIRE_HEADER, in, out,
                SECURE_ZLOE_WIRE_TAG, out + len);
    } else if (rc == 0) {
        rc = mbedtls_gcm_auth_decrypt(&ctx, len, nonce, sizeof(nonce), header,
                SECURE_ZLOE_WIRE_HEADER, in + len, SECURE_ZLOE_WIRE_TAG, in, out);
    }
    mbedtls_gcm_free(&ctx);
    return rc == 0;
}

bool secure_zloe_seal(const uint8_t key[32], uint64_t sender, uint64_t counter,
                      const uint8_t *plain, size_t len, uint8_t *wire, size_t cap)
{
    if (!sender || !counter || !len || len > SECURE_ZLOE_MAX_DATAGRAM ||
        cap < SECURE_ZLOE_WIRE_HEADER + len + SECURE_ZLOE_WIRE_TAG) {
        return false;
    }
    memcpy(wire, SECURE_ZLOE_PREFIX, 5);
    put64(wire + 5, sender);
    put64(wire + 13, counter);
    wire[21] = (uint8_t)(len >> 8);
    wire[22] = (uint8_t)len;
    return crypt_packet(key, wire, plain, len, wire + SECURE_ZLOE_WIRE_HEADER, true);
}

bool secure_zloe_open(const uint8_t key[32], const uint8_t *wire, size_t len,
                      uint8_t *plain, size_t cap, size_t *size, uint64_t *sender,
                      uint64_t *counter)
{
    if (!secure_zloe_wire_payload_length(wire, len, cap, size) ||
        !crypt_packet(key, wire, wire + SECURE_ZLOE_WIRE_HEADER, *size, plain, false)) {
        return false;
    }
    *sender = get64(wire + 5);
    *counter = get64(wire + 13);
    return *sender && *counter;
}
