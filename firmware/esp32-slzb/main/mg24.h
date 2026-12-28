#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// A private build embeds one verified IM48-U application, never a loader.
extern const uint8_t mg24_image[], mg24_digest[32];
extern const size_t mg24_size;
extern const char mg24_version[];

// A false result starts only authenticated recovery, without OpenThread.
bool mg24_boot(const uint8_t elf[32], bool software_reset);
bool mg24_identify(const uint8_t eui[8], const char *version);
const char *mg24_status(void);
const char *mg24_running(void);
bool mg24_request(const uint8_t payload[41]);

// Boot owns UART1 exclusively until it hands the port to OpenThread.
bool mg24_reset(bool loader);
bool mg24_send(const uint8_t *data, size_t len);
int mg24_receive(unsigned timeout_ms);
void mg24_release(void);
