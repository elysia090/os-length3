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

/* The parameter type of a bit-counting builtin, or NO_TYPE. */
U32 bit_count_argument_type(const U8 *text, U32 length);
U32 bit_count_builtin(Body *x, U32 name, U32 argument);
U32 copy_builtin(Body *x, U32 name);
U32 atomic_builtin_name(const U8 *text, U32 length);
U32 atomic_builtin(Body *x, U32 site, U32 op);
U32 complex_constructor(Body *x, U32 site);
U32 variadic_builtin(Body *x, U32 name, U32 op);
U32 offsetof_expression(Body *x, U32 name);

#endif
