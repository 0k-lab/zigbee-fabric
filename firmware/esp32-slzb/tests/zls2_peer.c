// Standalone host fixture using the firmware's real mbedTLS implementation.
// Only synthetic data is accepted. The PSK is deliberately public.
#include "secure_zloe_codec.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int main(int argc, char **argv)
{
    uint8_t key[32];
    memset(key, 0x42, sizeof(key));
    uint8_t wire[SECURE_ZLOE_MAX_DATAGRAM + SECURE_ZLOE_WIRE_HEADER + SECURE_ZLOE_WIRE_TAG];
    uint8_t plain[SECURE_ZLOE_MAX_DATAGRAM];
    uint64_t sender, counter;
    size_t size;
    const bool verify = argc == 2 && strcmp(argv[1], "--verify") == 0;
    if (argc == 1 || verify) {
        size_t n = fread(wire, 1, sizeof(wire), stdin);
        if (getchar() != EOF || !secure_zloe_open(key, wire, n, plain, sizeof(plain),
                                                  &size, &sender, &counter) ||
            (sender != 1 && !(verify && sender == (UINT64_C(1) << 63)))) {
            return 1;
        }
        if (verify) {
            uint8_t copy[sizeof(wire)];
            if (!secure_zloe_seal(key, sender, counter, plain, size, copy, sizeof(copy)) ||
                memcmp(copy, wire, n) != 0) {
                return 1;
            }
        }
        return fwrite(plain, 1, size, stdout) != size;
    }
    size = fread(plain, 1, sizeof(plain), stdin);
    counter = strtoull(argv[1], NULL, 10);
    if (getchar() != EOF || !secure_zloe_seal(key, UINT64_C(1) << 63, counter, plain,
                                              size, wire, sizeof(wire))) {
        return 1;
    }
    size += SECURE_ZLOE_WIRE_HEADER + SECURE_ZLOE_WIRE_TAG;
    return fwrite(wire, 1, size, stdout) != size;
}
