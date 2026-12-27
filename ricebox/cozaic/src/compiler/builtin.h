#ifndef COZAIC_BUILTIN_H
#define COZAIC_BUILTIN_H

#include "base.h"
#include "scope.h"

enum AtomicBuiltin {
    ATOMIC_INVALID,
    ATOMIC_LOAD,
    ATOMIC_STORE,
    ATOMIC_INIT,
    ATOMIC_EXCHANGE,
    ATOMIC_COMPARE,
    ATOMIC_ADD,
    ATOMIC_SUB,
    ATOMIC_AND,
    ATOMIC_OR,
    ATOMIC_XOR,
    ATOMIC_IS_LOCK_FREE,
    ATOMIC_THREAD_FENCE,
    ATOMIC_SIGNAL_FENCE
};

extern const char copy_discard[];

U32 long_bit_count(U32 len, const U8 *text);
U32 bit_count_argument(Body *x, U32 name, U32 kind);
U32 copy_arguments(Body *x, U32 name);
U32 atomic_builtin_name(const U8 *text, U32 length);
U32 atomic_builtin(Body *x, U32 site, U32 op);
U32 complex_constructor(Body *x, U32 site);
U32 variadic_builtin(Body *x, U32 name, U32 op);
U32 offsetof_expression(Body *x, U32 name);

#endif
