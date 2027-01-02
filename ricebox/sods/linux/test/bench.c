// Operating system costs inside the guest: `bench OP N` runs N operations.
// The host times two counts and takes the difference, so the request,
// process start and exit are not part of the per-operation figure.
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>

static void fail(const char *what) { perror(what); exit(2); }

// A step the solver cannot close: a data-dependent branch on a mixed state.
static unsigned long mix(unsigned long x) {
    x ^= x << 13; x ^= x >> 7; x ^= x << 17;
    return x & 64 ? x + 3 : x - 1;
}
__attribute__((noinline)) static unsigned long step(unsigned long x) { return mix(x); }

int main(int argc, char **argv) {
    if (argc != 3) return 2;
    const char *op = argv[1];
    long n = atol(argv[2]);
    char buffer[4096];
    long sum = 0;
    if (!strcmp(op, "getppid")) {
        for (long i = 0; i < n; i++) sum += syscall(SYS_getppid);
    } else if (!strcmp(op, "read64")) {
        int fd = open("/dev/zero", O_RDONLY);
        if (fd < 0) fail("open");
        for (long i = 0; i < n; i++) if (read(fd, buffer, 64) != 64) fail("read");
    } else if (!strcmp(op, "write64")) {
        int fd = open("/dev/null", O_WRONLY);
        if (fd < 0) fail("open");
        for (long i = 0; i < n; i++) if (write(fd, buffer, 64) != 64) fail("write");
    } else if (!strcmp(op, "pipe")) {
        // One write and one read of 64 bytes through the same pipe.
        int p[2];
        if (pipe(p)) fail("pipe");
        for (long i = 0; i < n; i++) {
            if (write(p[1], buffer, 64) != 64 || read(p[0], buffer, 64) != 64) fail("pipe io");
        }
    } else if (!strcmp(op, "pingpong")) {
        // A round trip between two processes: two context switches.
        int a[2], b[2];
        if (pipe(a) || pipe(b)) fail("pipe");
        pid_t child = fork();
        if (child < 0) fail("fork");
        if (!child) {
            for (long i = 0; i < n; i++) {
                if (read(a[0], buffer, 1) != 1 || write(b[1], buffer, 1) != 1) _exit(3);
            }
            _exit(0);
        }
        for (long i = 0; i < n; i++) {
            if (write(a[1], buffer, 1) != 1 || read(b[0], buffer, 1) != 1) fail("pingpong");
        }
        int status;
        if (waitpid(child, &status, 0) != child || status) fail("wait");
    } else if (!strcmp(op, "fork")) {
        for (long i = 0; i < n; i++) {
            pid_t child = fork();
            if (child < 0) fail("fork");
            if (!child) _exit(0);
            int status;
            if (waitpid(child, &status, 0) != child || status) fail("wait");
        }
    } else if (!strcmp(op, "pages")) {
        // Each of n touched pages through 64 forks: its entry is copied
        // once and removed once per fork.
        char *m = mmap(0, (size_t)n << 12, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
        if (m == MAP_FAILED) fail("mmap");
        for (long i = 0; i < n; i++) m[i << 12] = 1;
        for (int i = 0; i < 64; i++) {
            pid_t child = fork();
            if (child < 0) fail("fork");
            if (!child) _exit(0);
            int status;
            if (waitpid(child, &status, 0) != child || status) fail("wait");
        }
    } else if (!strcmp(op, "exec")) {
        for (long i = 0; i < n; i++) {
            pid_t child = fork();
            if (child < 0) fail("fork");
            if (!child) { execl("/usr/bin/true", "true", (char *)0); _exit(4); }
            int status;
            if (waitpid(child, &status, 0) != child || status) fail("wait");
        }
    } else if (!strcmp(op, "open")) {
        for (long i = 0; i < n; i++) {
            int fd = open("/etc/os-release", O_RDONLY);
            if (fd < 0) fail("open");
            close(fd);
        }
    } else if (!strcmp(op, "stat")) {
        struct stat st;
        for (long i = 0; i < n; i++) if (stat("/usr/bin/bash", &st)) fail("stat");
    } else if (!strcmp(op, "fault")) {
        // First touch of each anonymous page.
        char *m = mmap(0, (size_t)n << 12, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
        if (m == MAP_FAILED) fail("mmap");
        for (long i = 0; i < n; i++) m[i << 12] = 1;
    } else if (!strcmp(op, "mmap")) {
        for (long i = 0; i < n; i++) {
            void *m = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
            if (m == MAP_FAILED) fail("mmap");
            munmap(m, 4096);
        }
    } else if (!strcmp(op, "mix")) {
        // Straight-line user code: the cost of a compiled body.
        unsigned long x = 88172645463325252ul;
        for (long i = 0; i < n; i++) x = mix(x);
        sum = (long)x;
    } else if (!strcmp(op, "calls")) {
        // The same step through a call and a return.
        unsigned long x = 88172645463325252ul;
        for (long i = 0; i < n; i++) x = step(x);
        sum = (long)x;
    } else {
        return 2;
    }
    printf("ok %ld\n", sum & 1);
    return 0;
}
