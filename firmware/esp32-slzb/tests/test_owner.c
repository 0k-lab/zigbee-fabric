#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "owner.h"
#define OTA_TEST_MAIN
#include "esp_ota_ops.h"

int fault, begins, aborts, selects;
static int64_t now = 1000;
int64_t esp_timer_get_time(void) { return now; }

int main(int argc, char **argv)
{
    uint8_t challenge[OWNER_CHALLENGE_SIZE], peer[64+47], app[64+9000], original[9000];
    assert(fread(challenge, 1, sizeof(challenge), stdin) == sizeof(challenge));
    if (argc == 2 && !strcmp(argv[1], "--image")) {
        static uint8_t candidate[64 + OWNER_IMAGE_MAX + 1];
        size_t n = fread(candidate, 1, sizeof(candidate), stdin);
        assert(feof(stdin) && n > 64 && n < sizeof(candidate));
        owner_issue(challenge);
        assert(owner_approve_image(candidate + 64, n - 64, candidate));
        assert(!owner_approve_image(candidate + 64, n - 64, candidate));
        return 0;
    }
    assert(fread(peer, 1, sizeof(peer), stdin) == sizeof(peer));
    assert(fread(app, 1, sizeof(app), stdin) == sizeof(app));
    assert(!owner_approve(OWNER_REBIND, peer+64, 47, peer));
    owner_issue(challenge);
    owner_cancel();
    assert(!owner_approve(OWNER_REBIND, peer+64, 47, peer));
    owner_issue(challenge);
    assert(owner_approve(OWNER_REBIND, peer+64, 47, peer));
    assert(!owner_approve(OWNER_REBIND, peer+64, 47, peer));
    owner_issue(challenge);
    assert(!owner_approve(OWNER_UPDATE, peer+64, 47, peer));
    owner_issue(challenge);
    peer[110] ^= 1;
    assert(!owner_approve(OWNER_REBIND, peer+64, 47, peer));
    owner_issue(challenge);
    now += 60000000;
    assert(!owner_approve_image(app+64, 9000, app));
    for (size_t i = 0; i < sizeof(challenge); ++i) {
        challenge[i] ^= 1;
        owner_issue(challenge);
        challenge[i] ^= 1;
        assert(!owner_approve_image(app+64, 9000, app));
    }
    for (size_t i = 0; i < sizeof(app); i += 43) {
        owner_issue(challenge);
        app[i] ^= 1;
        assert(!owner_approve_image(app+64, 9000, app));
        app[i] ^= 1;
    }
    owner_issue(challenge);
    assert(owner_approve_image(app+64, 9000, app));
    assert(!owner_approve_image(app+64, 9000, app));
    memcpy(original, app+64, sizeof(original));
    for (fault = OK; fault <= SELECT; ++fault) {
        uint32_t running, boot;
        owner_app_offsets(&running, &boot);
        assert(running == 0x20000 && boot == (fault == PENDING ? 0x420000 : 0x20000));
        begins = aborts = selects = 0;
        memcpy(app+64, original, sizeof(original));
        assert(install_inactive_app(app+64, 9000) == (fault == OK));
        assert(begins == (fault != PENDING && fault != WRONG_LAYOUT));
        assert(aborts == (fault == WRITE));
        assert(selects == (fault == OK || fault == SELECT));
    }
}
