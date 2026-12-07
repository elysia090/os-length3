#ifndef RICEBOX_BAREMETAL_PLATFORM_H
#define RICEBOX_BAREMETAL_PLATFORM_H

#include <stddef.h>
#include <stdint.h>

enum result { OK, NO_DEVICE, RANGE, TIMEOUT, IO_ERROR, READ_ONLY, NOT_READY };
enum { SECTOR = 512 };
struct arena { uint8_t *base; size_t bytes; };
/* Slices never wrap or partially succeed. No guessed host virtual memory. */
static inline enum result slice(struct arena a, size_t off, size_t n, uint8_t **p) {
    if (off > a.bytes || n > a.bytes - off) return RANGE;
    *p = a.base + off;
    return OK;
}
const char *result_name(enum result);
void console_init(void);
enum result console_put(uint8_t);
enum result console_get(uint8_t *); /* nonblocking: NOT_READY if no byte */
enum result storage_probe(uint32_t *sectors);
enum result storage_read(uint32_t sectors, uint32_t lba, struct arena, size_t offset);
static inline enum result storage_write(void) { return READ_ONLY; }

#endif
