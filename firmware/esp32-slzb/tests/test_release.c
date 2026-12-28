#include <assert.h>
#include <stdio.h>
#include "owner.h"

static int64_t now = 1000;
int64_t esp_timer_get_time(void) { return now; }

int main(void)
{
    uint8_t challenge[OWNER_CHALLENGE_SIZE], secret[32], expected;
    static uint8_t body[UPDATE_PREFIX + OWNER_IMAGE_MAX + 1];
    assert(fread(&expected, 1, 1, stdin) == 1);
    assert(fread(challenge, 1, sizeof(challenge), stdin) == sizeof(challenge));
    assert(fread(secret, 1, sizeof(secret), stdin) == sizeof(secret));
    size_t n = fread(body, 1, sizeof(body), stdin);
    assert(feof(stdin) && n > UPDATE_PREFIX && n < sizeof(body));
    const uint8_t *image = body + UPDATE_PREFIX;
    size_t len = n - UPDATE_PREFIX;

    assert(!release_approve_image(image, len, body, secret));
    owner_issue(challenge);
    assert(release_approve_image(image, len, body, secret) == (expected == 1));
    assert(!release_approve_image(image, len, body, secret));
    if (!expected) return 0;

    owner_issue(challenge);
    now += 60000000;
    assert(!release_approve_image(image, len, body, secret));
    owner_issue(challenge);
    secret[0] ^= 1;
    assert(!release_approve_image(image, len, body, secret));
    secret[0] ^= 1;
    for (size_t i = 0; i < sizeof(challenge); i += 6) {
        challenge[i] ^= 1;
        owner_issue(challenge);
        challenge[i] ^= 1;
        assert(!release_approve_image(image, len, body, secret));
    }
    const size_t offsets[] = {0,31,32,95,UPDATE_PREFIX,UPDATE_PREFIX+61,n-33,n-1};
    for (size_t i = 0; i < sizeof(offsets)/sizeof(offsets[0]); ++i) {
        owner_issue(challenge);
        body[offsets[i]] ^= 1;
        assert(!release_approve_image(image, len, body, secret));
        body[offsets[i]] ^= 1;
        assert(!release_approve_image(image, len, body, secret));
    }
}
