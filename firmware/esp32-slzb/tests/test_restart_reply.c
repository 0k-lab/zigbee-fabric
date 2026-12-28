#define _DEFAULT_SOURCE
#define _DARWIN_C_SOURCE
#include <assert.h>
#include <netinet/in.h>
#include <pthread.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include "restart_reply.h"

static const char reply[] = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 19\r\n\r\n{\"restarting\":true}";

static void *slow_reader(void *arg)
{
    int client = *(int *)arg;
    struct timespec delay = {.tv_nsec = 100000000};
    nanosleep(&delay, NULL);
    char data[sizeof(reply)];
    assert(recv(client, data, sizeof(data), MSG_WAITALL) == (ssize_t)sizeof(reply) - 1);
    assert(!memcmp(data, reply, sizeof(reply) - 1));
    assert(close(client) == 0);
    return NULL;
}

int main(void)
{
    alarm(6);
    int listener = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in addr = {.sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    socklen_t len = sizeof(addr);
    assert(bind(listener, (struct sockaddr *)&addr, len) == 0);
    assert(listen(listener, 1) == 0);
    assert(getsockname(listener, (struct sockaddr *)&addr, &len) == 0);
    for (int i = 0; i < 3; i++) {
        int client = socket(AF_INET, SOCK_STREAM, 0);
        assert(connect(client, (struct sockaddr *)&addr, len) == 0);
        int server = accept(listener, NULL, NULL);
        assert(send(server, reply, sizeof(reply)-1, 0) == (ssize_t)sizeof(reply)-1);
        if (i == 0) {
            pthread_t reader;
            assert(pthread_create(&reader, NULL, slow_reader, &client) == 0);
            assert(finish_restart_reply(server));
            assert(pthread_join(reader, NULL) == 0);
        } else {
            if (i == 1) assert(send(client, "x", 1, 0) == 1);
            assert(!finish_restart_reply(server)); // extra input or silent peer
            close(client);
        }
        assert(close(server) == 0);
    }
    assert(!finish_restart_reply(-1));
    close(listener);
}
