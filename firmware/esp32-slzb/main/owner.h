#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

enum { OWNER_UPDATE = 1, OWNER_REBIND = 2, OWNER_RADIO = 3, OWNER_CHALLENGE_SIZE = 6 + 32 + 32 };

#if defined(FABRIC_RELEASE_KEY) && defined(FABRIC_OWNER_KEY)
#error "Choose exactly one signing authority"
#endif

#if SLZB_BOARD_U && (defined(FABRIC_OWNER_KEY) || defined(FABRIC_RELEASE_KEY))
#define FABRIC_SIGNED_MAINTENANCE 1
#endif

// Only the synchronous HTTP server owns this single-use challenge.
void owner_issue(const uint8_t challenge[OWNER_CHALLENGE_SIZE]);
void owner_cancel(void);

// The 2 MiB U board buffers the complete image before any erase.
enum { OWNER_IMAGE_MAX = 1536 * 1024 };
#ifdef FABRIC_RELEASE_KEY
// One per-AP approval tag followed by the shared project signature.
enum { UPDATE_PREFIX = 32 + 64 };
bool release_approve_image(const uint8_t *image, size_t len, const uint8_t auth[UPDATE_PREFIX],
                           const uint8_t secret[32]);
#else
enum { UPDATE_PREFIX = 64 };
bool owner_approve(uint8_t op, const uint8_t *payload, size_t len, const uint8_t signature[64]);
bool owner_approve_image(const uint8_t *image, size_t len, const uint8_t signature[64]);
#endif
// Flash offsets. Zero indicates that ESP-IDF could not identify the slot.
void owner_app_offsets(uint32_t *running, uint32_t *boot);
bool install_inactive_app(uint8_t *image, size_t len);
