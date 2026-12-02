/* Same Linux ELF: check the raw iovec range before clipping or writing a prefix.
 * An empty vector does not touch payload memory, but its address is still checked. */
#define _GNU_SOURCE
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/uio.h>
#include <unistd.h>

static ssize_t two(int fd, uintptr_t a, size_t n, uintptr_t b, size_t m) {
    struct iovec iov[2] = {{(void *)a, n}, {(void *)b, m}};
    return writev(fd, iov, 2);
}

int main(void) {
    char path[] = "/tmp/sods-writev-XXXXXX", x = 'x';
    int fd = mkstemp(path);
    if (fd < 0 || unlink(path)) return 1;
    uintptr_t data = (uintptr_t)&x;
    if (two(fd, data, 1, UINTPTR_MAX, 0) != -1 || errno != EFAULT) return 2;
    if (two(fd, UINTPTR_MAX, 0, data, 1) != -1 || errno != EFAULT) return 3;
    if (two(fd, UINTPTR_MAX, 0, data, SIZE_MAX) != -1 || errno != EINVAL) return 4;
    if (two(fd, data, 0x7ffff000, UINTPTR_MAX, 1) != -1 || errno != EFAULT) return 5;
    if (lseek(fd, 0, SEEK_CUR) != 0) return 6;
    if (two(fd, 1, 0, data, 1) != 1 || two(fd, data, 1, 1, 0) != 1) return 7;
    char out[2] = {0};
    if (pread(fd, out, 2, 0) != 2 || out[0] != x || out[1] != x || close(fd)) return 8;
    puts("writev ranges ok");
    return 0;
}
