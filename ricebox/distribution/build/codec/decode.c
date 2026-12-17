// The Ricebox producer and the browser both use the pinned upstream zstd
// format. All inputs and outputs belong to this decoder's private memory.
#include <stdint.h>
#include <stdlib.h>
#include <zstd.h>

void *allocate(uint32_t bytes) { return malloc(bytes ? bytes : 1u); }
void release(void *bytes) { free(bytes); }
uint32_t decode(const void *src, uint32_t src_size, void *dst, uint32_t expected) {
    size_t n = ZSTD_decompress(dst, expected, src, src_size);
    return !ZSTD_isError(n) && n == expected;
}
