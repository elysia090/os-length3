#ifndef COZAIC_HOST_COMPILER_H
#define COZAIC_HOST_COMPILER_H

/* Helpers for the C implementation, not extensions to the input language.
 * Native C hosts without GNU builtins use the ordinary library functions.
 * The freestanding Wasm build keeps builtin loads/stores and has no imports. */
#if defined(__GNUC__) || defined(__clang__)
#define HOST_COLD __attribute__((noinline,cold))
#define HOST_NOINLINE __attribute__((noinline))
#define HOST_ALWAYS_INLINE __attribute__((always_inline))
#define HOST_UNLIKELY(test) __builtin_expect((test),0)
#define HOST_COPY(dst,src,n) __builtin_memcpy((dst),(src),(n))
#define HOST_FILL(dst,byte,n) __builtin_memset((dst),(byte),(n))
#define HOST_CLZ32(word) __builtin_clz(word)
#else
#include <string.h>
#define HOST_COLD
#define HOST_NOINLINE
#define HOST_ALWAYS_INLINE
#define HOST_UNLIKELY(test) (test)
#define HOST_COPY(dst,src,n) memcpy((dst),(src),(n))
#define HOST_FILL(dst,byte,n) memset((dst),(byte),(n))
/* Callers pass a nonzero top word of a normalized integer. */
static inline unsigned HOST_CLZ32(unsigned word){
    unsigned count=0;
    while(!(word&0x80000000u)){word<<=1;++count;}
    return count;
}
#endif

#endif
