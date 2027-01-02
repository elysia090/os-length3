#include "source.h"
#include "base.h"

U8 source[COZAIC_HOSTED_INPUT_CAP + 1];
CompileScratch cozaic_scratch;
U32 at_error;
U32 source_len;
int hosted_language;
const char *errmsg;
/* One bounded publication copy preserves the visible prefix at capacity.
 * See test/perf/elf.md for the paired native and Worker measurements. */
void bytes(Buf *b, const U8 *x, U32 n) {
    if (errmsg) return;
    const U32 available = b->cap - b->n;
    const U32 copy = n < available ? n : available;
    HOST_COPY(b->p + b->n, x, copy);
    b->n += copy;
    if (copy != n) fail(0, "module exceeds output capacity");
}
int same(U32 a, U32 an, U32 b, U32 bn) {
    if (an != bn) return 0;
    for (U32 i = 0; i < an; ++i)
        if (source[a + i] != source[b + i]) return 0;
    return 1;
}
U8 *compiler_input(void) { return source; }
const char *compiler_error(void) { return errmsg; }
U32 compiler_error_at(void) { return at_error; }
