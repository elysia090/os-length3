/* Linux workload inside the authenticated acceptance capsule, never shipped
 * as a product command. The terminal is the only witness transport. */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <termios.h>
#include <unistd.h>

enum { TOKEN_BYTES = 32 };
static const char name[] = "starter-durable-proof";

static _Noreturn void park(void)
{
    for (;;) pause();
}

static _Noreturn void fail(const char *operation, const char *token)
{
    const int error = errno;
    printf("SODS-IO %s %d %s\n", operation, error, token);
    if (tcdrain(STDOUT_FILENO) < 0) _exit(78);
    park();
}

static void send_marker(const char *kind, const char *token)
{
    if (printf("SODS-%s %s\n", kind, token) < 0 || tcdrain(STDOUT_FILENO) < 0)
        _exit(78);
}

static _Noreturn void write_exact(const char *token)
{
    send_marker("HELPER", token);
    int dir = open(".", O_DIRECTORY | O_RDONLY | O_CLOEXEC);
    if (dir < 0 || syncfs(dir) < 0) fail("prepare", token);
    /* Before the host arms the next physical FLUSH, let all earlier work
     * drain and wait at a real foreground tty read. */
    send_marker("FSYNC-ARM", token);
    int go = getchar();
    if (go != '\n') { errno = EPROTO; fail("gate", token); }

    int fd = open(name, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0600);
    if (fd < 0) fail("create", token);
    size_t written = 0;
    while (written < TOKEN_BYTES) {
        ssize_t n = write(fd, token + written, TOKEN_BYTES - written);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) { if (!n) errno = EIO; fail("write", token); }
        written += (size_t)n;
    }
    if (fsync(fd) < 0) fail("fsync-file", token);
    send_marker("FSYNC-FILE", token);
    if (close(fd) < 0) fail("close-file", token);
    if (fsync(dir) < 0) fail("fsync-directory", token);
    if (close(dir) < 0) fail("close-directory", token);
    send_marker("COMMITTED", token);
    /* This workload never returns through Prompt's orderly umount path. */
    park();
}

static void read_exact(const char *token)
{
    int fd = open(name, O_RDONLY | O_CLOEXEC);
    if (fd < 0) fail("reopen", token);
    char bytes[TOKEN_BYTES + 1];
    size_t got = 0;
    while (got < sizeof bytes) {
        ssize_t n = read(fd, bytes + got, sizeof bytes - got);
        if (n < 0 && errno == EINTR) continue;
        if (n < 0) fail("read", token);
        if (!n) break;
        got += (size_t)n;
    }
    if (got != TOKEN_BYTES || memcmp(bytes, token, TOKEN_BYTES)) {
        errno = EBADMSG;
        fail("different-bytes", token);
    }
    if (close(fd) < 0) fail("close-reopen", token);
    send_marker("REOPENED", token);
}

int main(int argc, char **argv)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc != 3 || strlen(argv[2]) != TOKEN_BYTES ||
        strspn(argv[2], "0123456789abcdef") != TOKEN_BYTES) return 64;
    if (!strcmp(argv[1], "write")) write_exact(argv[2]);
    if (strcmp(argv[1], "verify")) return 64;
    read_exact(argv[2]);
    return 0;
}
