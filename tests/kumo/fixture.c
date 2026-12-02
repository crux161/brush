/* Original native-launcher fixture; no shell implementation dependency. */
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static int put(int fd, const char *text, size_t length) {
    while (length) {
        ssize_t n = write(fd, text, length);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) return 80;
        text += n;
        length -= n;
    }
    return 0;
}

int main(int argc, char **argv) {
    if (argc < 2) return 81;
    if (!strcmp(argv[1], "emit")) {
        if (put(1, "out\n", 4)) return 82;
        return put(2, "err\n", 4);
    }
    if (!strcmp(argv[1], "cat") || !strcmp(argv[1], "count")) {
        char buffer[2048];
        size_t total = 0;
        for (;;) {
            ssize_t n = read(0, buffer, sizeof(buffer));
            if (n < 0 && errno == EINTR) continue;
            if (n < 0) return 83;
            if (!n) break;
            total += n;
            if (!strcmp(argv[1], "cat") && put(1, buffer, n)) return 84;
        }
        if (!strcmp(argv[1], "count")) printf("%zu\n", total);
        return 0;
    }
    if (!strcmp(argv[1], "big")) {
        char buffer[1024];
        memset(buffer, 'x', sizeof(buffer));
        for (int i = 0; i < 128; ++i) if (put(1, buffer, sizeof(buffer))) return 85;
        return 0;
    }
    if (!strcmp(argv[1], "env")) {
        const char *value = getenv("NS2_VALUE");
        puts(value ? value : "missing");
        return 0;
    }
    if (!strcmp(argv[1], "cwd")) {
        char buffer[1024];
        if (!getcwd(buffer, sizeof(buffer))) return 86;
        puts(buffer);
        return 0;
    }
    if (!strcmp(argv[1], "fd") && argc == 3) return put(atoi(argv[2]), "fd-ok\n", 6);
    if (!strcmp(argv[1], "fds")) {
        for (int i = 0; i < 64; ++i) if (fcntl(i, F_GETFD) >= 0) printf("%d ", i);
        puts("");
        return 0;
    }
    if (!strcmp(argv[1], "status") && argc == 3) return atoi(argv[2]);
    if (!strcmp(argv[1], "args")) {
        for (int i = 2; i < argc; ++i) printf("[%s]\n", argv[i]);
        return 0;
    }
    return 87;
}
