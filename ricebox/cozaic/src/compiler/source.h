#ifndef COZAIC_SOURCE_H
#define COZAIC_SOURCE_H

#include "base.h"

enum {
    TOKEN_SITE_BITS = COZAIC_LARGE_HOST ? 23 : 18 + COZAIC_WIDE_HOST,
    TOKEN_SITE_MASK = (1u << TOKEN_SITE_BITS) - 1,
    TOKEN_VALUE_HIGH_BITS = 32 - TOKEN_SITE_BITS,
    TOKEN_VALUE_KIND_MASK = (1u << (16 - TOKEN_VALUE_HIGH_BITS)) - 1u
};
#if COZAIC_LARGE_HOST
#define OUTPUT_CAPACITY (hosted_language ? COZAIC_HOSTED_OUTPUT_CAP : COZAIC_OUTPUT_CAP)
#else
#define OUTPUT_CAPACITY COZAIC_OUTPUT_CAP
#endif
/* The lexer has already found the exact span. A fixed-length comparison
 * observes only the requested bytes and does not scan for a sentinel. */
#ifdef __wasm__
static inline U16 spelling16(const void *p) {
    U16 bits;
    HOST_COPY(&bits, p, sizeof bits);
    return bits;
}
static inline U32 spelling32(const void *p) {
    U32 bits;
    HOST_COPY(&bits, p, sizeof bits);
    return bits;
}
static inline U64 spelling64(const void *p) {
    U64 bits;
    HOST_COPY(&bits, p, sizeof bits);
    return bits;
}
/* Fixed-width loads let the Wasm build compare short constant spellings
 * a word at a time. The final load ends at the end of each spelling. */
static inline int word_equal(const U8 *text, const char *spelling, U32 n) {
    if (n >= 8u) {
        for (U32 i = 0; i < n - 8u; i += 8u)
            if (spelling64(text + i) != spelling64(spelling + i)) return 0;
        return spelling64(text + n - 8u) == spelling64(spelling + n - 8u);
    }
    if (n >= 4u)
        return spelling32(text) == spelling32(spelling) &&
               spelling32(text + n - 4u) == spelling32(spelling + n - 4u);
    if (n >= 2u)
        return spelling16(text) == spelling16(spelling) && (n == 2u || text[2] == (U8)spelling[2]);
    return n == 0u || text[0] == (U8)spelling[0];
}
#else
static inline int word_equal(const U8 *text, const char *spelling, U32 n) {
    for (U32 i = 0; i < n; ++i)
        if (text[i] != (U8)spelling[i]) return 0;
    return 1;
}
#endif

extern U8 source[COZAIC_HOSTED_INPUT_CAP + 1];
extern CompileScratch cozaic_scratch;
extern U32 at_error;
extern U32 source_len;
extern int hosted_language;
extern const char *errmsg;

void bytes(Buf *b, const U8 *x, U32 n);
int same(U32 a, U32 an, U32 b, U32 bn);

static inline void fail(U32 at, const char *msg) {
    if (!errmsg) {
        errmsg = msg;
        at_error = at & TOKEN_SITE_MASK;
    }
}
static inline void put(Buf *b, U32 x) {
    if (b->n < b->cap)
        b->p[b->n++] = (U8)x;
    else
        fail(0, "module exceeds output capacity");
}
static inline int digit(U32 x) { return x >= '0' && x <= '9'; }
static inline int ws(U32 c) {
    return c == ' ' || c == '\t' || c == '\r' || c == '\n' || c == '\v' || c == '\f';
}

#endif
