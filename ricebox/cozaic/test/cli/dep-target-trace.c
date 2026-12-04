/* Linker observation for the -MT proof fixture only, never part of Cozaic.
 * Log returned counts, not attempted writes; libc-internal activity is not
 * interposed. Each wrapper delegates the operation exactly once. */
#include <stdio.h>
#include <unistd.h>

unsigned __real_pp_feed(unsigned size);
unsigned __real_compiler_run(unsigned size);
ssize_t __real_write(int fd, const void *buf, size_t size);

unsigned __wrap_pp_feed(unsigned size) {
    fprintf(stderr, "feed %u\n", size);
    return __real_pp_feed(size);
}
unsigned __wrap_compiler_run(unsigned size) {
    unsigned n=__real_compiler_run(size);
    fprintf(stderr, "object %u\n", n);
    return n;
}
ssize_t __wrap_write(int fd, const void *buf, size_t size) {
    ssize_t n=__real_write(fd, buf, size);
    if(n>0)fprintf(stderr, "write %zd\n", n);
    return n;
}
