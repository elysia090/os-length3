/* Host adapter only. Cozaic's compiler is separately compiled, unmodified. */
#include "platform.h"
#include "compiler/core.h"

void *memcpy(void *dest, const void *source, size_t n) {
    uint8_t *d = dest;
    const uint8_t *s = source;
    while (n--) *d++ = *s++;
    return dest;
}
void *memset(void *dest, int byte, size_t n) {
    uint8_t *p = dest;
    while (n--) *p++ = (uint8_t)byte;
    return dest;
}

static void line(const char *s) { while (*s) (void)console_put((uint8_t)*s++); }

/*
 * Raw input medium: little-endian uint32 length followed by those C bytes.
 * One bounded platform read at a time; never treat padding as source.
 * Binary stdout: a literal header, u32 length, exactly those object bytes.
 */
void run_cozaic(uint32_t sectors, struct arena a) {
    if (!sectors || storage_read(sectors,0,a,0) != OK) goto bad_medium;
    uint8_t *sector = a.base;
    uint32_t n = sector[0] | ((uint32_t)sector[1] << 8) |
                 ((uint32_t)sector[2] << 16) | ((uint32_t)sector[3] << 24);
    if (n > COZAIC_INPUT_CAP || (uint64_t)n + 4 > (uint64_t)sectors * SECTOR)
        goto bad_medium;
    uint8_t *input = compiler_input();
    for (uint32_t copied = 0, lba = 0; copied < n; ++lba) {
        if (lba && storage_read(sectors,lba,a,0) != OK) goto bad_medium;
        unsigned skip = lba ? 0 : 4, count = SECTOR - skip;
        if (count > n - copied) count = n - copied;
        memcpy(input + copied, sector + skip, count);
        copied += count;
    }
    unsigned size = compiler_run(n);
    if (!size) {
        line("ricebox: cozaic rejected source\r\n");
        return;
    }
    const uint8_t *result = compiler_output();
    line("ricebox: cozaic object\r\n");
    for (unsigned i = 0; i != 4; ++i) (void)console_put((uint8_t)(size >> (i*8)));
    for (unsigned i = 0; i < size; ++i) (void)console_put(result[i]);
    line("\r\nricebox: cozaic done\r\n");
    return;
bad_medium:
    line("ricebox: cozaic invalid medium\r\n");
}
