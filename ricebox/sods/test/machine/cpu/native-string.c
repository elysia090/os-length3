// A normal Linux process copies input in its own two-page file. This is a
// separate observation of ordinary execution, not a reference for every CPU's
// fast-string policy. MAP_FIXED replaces only this process's own reservation.
#define _GNU_SOURCE
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

enum { PAGE = 4096, RESERVED = PAGE * 9 };
int main(int argc, char **argv) {
    if (argc != 7 || sysconf(_SC_PAGESIZE) != PAGE)
        return 2;
    long gap = strtol(argv[1], NULL, 10), from = strtol(argv[2], NULL, 10),
         to = strtol(argv[3], NULL, 10), count = strtol(argv[4], NULL, 10),
         back = strtol(argv[5], NULL, 10), passes = strtol(argv[6], NULL, 10);
    if ((gap != 0 && gap != 1 && gap != 4 && gap != 8) || count < 1 || count > 256 ||
        (back != 0 && back != 1) || passes < 1 || passes > 2)
        return 2;
    long delta = (count - 1) * (back ? -4 : 4);
    if (from < 0 || to < 0 || from > PAGE - 4 || to > PAGE - 4 || from + delta < 0 || to + delta < 0 ||
        from + delta > PAGE - 4 || to + delta > PAGE - 4)
        return 2;
    unsigned char input[2 * PAGE];
    if (fread(input, 1, sizeof(input), stdin) != sizeof(input))
        return 2;
    int fd = memfd_create("sods-independent-copy", MFD_CLOEXEC);
    if (fd < 0 || ftruncate(fd, 2 * PAGE))
        return 3;
    unsigned char *area = mmap(NULL, RESERVED, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (area == MAP_FAILED)
        return 3;
    unsigned char *source = mmap(area, PAGE, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_FIXED, fd, 0),
                  *dest = source;
    if (source == MAP_FAILED)
        return 3;
    if (gap)
        dest = mmap(area + gap * PAGE, PAGE, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_FIXED, fd,
                    gap == 1 ? PAGE : 0);
    if (dest == MAP_FAILED)
        return 3;
    close(fd);
    for (long pass = 0; pass < passes; pass++) {
        memcpy(source, input, PAGE);
        if (gap == 1)
            memcpy(dest, input + PAGE, PAGE);
        unsigned char *s = source + from, *d = dest + to;
        size_t n = (size_t)count;
        if (back)
            __asm__ volatile("std; rep movsl; cld" : "+S"(s), "+D"(d), "+c"(n)::"memory", "cc");
        else
            __asm__ volatile("cld; rep movsl" : "+S"(s), "+D"(d), "+c"(n)::"memory", "cc");
        // The pointer may end one element beyond the mapped operand: use
        // integer differences to check architectural pointers, not a dereference.
        if (n || (uintptr_t)s - (uintptr_t)(source + from) != (uintptr_t)(count * (back ? -4 : 4)) ||
            (uintptr_t)d - (uintptr_t)(dest + to) != (uintptr_t)(count * (back ? -4 : 4)))
            return 4;
    }
    int ok = fwrite(dest, 1, PAGE, stdout) == PAGE && fflush(stdout) == 0;
    munmap(area, RESERVED);
    return ok ? 0 : 5;
}
