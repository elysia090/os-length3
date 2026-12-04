/* A regular file grows under a retained private page and a live shared
 * mapping. Do not touch a page beyond EOF until ftruncate makes it valid. */
#define _GNU_SOURCE
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

int main(void) {
    enum { P = 4096, END = 2 * P + 13 };
    unsigned char before[P], out[END], marker = 199;
    for (size_t i = 0; i < P; ++i) before[i] = (unsigned char)(17 + 31 * i);
    char name[] = "/tmp/sods-growth-XXXXXX";
    int fd = mkstemp(name);
    if (fd < 0 || unlink(name) || write(fd, before, P) != P) return 1;
    unsigned char *keep = mmap(NULL, P, PROT_READ | PROT_WRITE, MAP_PRIVATE, fd, 0);
    unsigned char *live = mmap(NULL, 3 * P, PROT_READ, MAP_SHARED, fd, 0);
    if (keep == MAP_FAILED || live == MAP_FAILED) return 2;
    keep[0] = 77; /* force a private copy: Linux need not freeze a clean private page */
    struct stat st;
    if (ftruncate(fd, -1) != -1 || errno != EINVAL || fstat(fd, &st) || st.st_size != P) return 3;
    if (ftruncate(fd, END) || fstat(fd, &st) || st.st_size != END ||
        lseek(fd, 0, SEEK_CUR) != P || pread(fd, out, END, 0) != END) return 4;
    for (size_t i = 0; i < END; ++i)
        if (out[i] != (i < P ? before[i] : 0) || live[i] != out[i]) return 5;
    if (pwrite(fd, &marker, 1, 1) != 1 || pwrite(fd, &marker, 1, END - 1) != 1 ||
        keep[0] != 77 || keep[1] != before[1] || live[1] != marker || live[END - 1] != marker) return 6;
    if (ftruncate(fd, P) || ftruncate(fd, END) || live[END - 1] != 0 ||
        pread(fd, out, 1, END - 1) != 1 || out[0] != 0) return 7;
    if (munmap(keep, P) || munmap(live, 3 * P) || close(fd)) return 8;
    puts("shared growth ok");
    return 0;
}
