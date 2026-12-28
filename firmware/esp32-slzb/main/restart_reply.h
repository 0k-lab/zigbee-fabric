#pragma once

#include <stdbool.h>
#include <sys/select.h>
#include <sys/socket.h>

// The HTTP server owns the socket. Queue FIN after the response and allow
// one bounded wait for peer EOF. Never serve another request after commit.
static inline bool finish_restart_reply(int fd)
{
    if (fd < 0 || fd >= FD_SETSIZE || shutdown(fd, SHUT_WR) != 0) return false;
    fd_set readfds;
    FD_ZERO(&readfds);
    FD_SET(fd, &readfds);
    struct timeval timeout = {.tv_sec = 1};
    char byte;
    return select(fd + 1, &readfds, NULL, NULL, &timeout) == 1 &&
           recv(fd, &byte, 1, MSG_DONTWAIT) == 0;
}
