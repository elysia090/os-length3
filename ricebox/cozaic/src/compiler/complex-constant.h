#ifndef COZAIC_COMPLEX_CONSTANT_H
#define COZAIC_COMPLEX_CONSTANT_H

#include "base.h"
#include "source.h"
#include "literal.h"
#include "tree.h"

/* Static arithmetic has the target formats on every compiler host. */
typedef struct {
    RealBits real, imag;
} ComplexBits;

ComplexBits cast_complex_constant(ComplexBits value, U32 from, U32 to, U32 site);
ComplexBits evaluate_complex_constant(U32 root, U32 count, const char *required);

static inline ComplexBits complex_initializer(U32 id, U32 count, U32 type) {
    const ComplexBits value =
        evaluate_complex_constant(id, count, "expected constant arithmetic initializer");
    return errmsg ? (ComplexBits){0} : cast_complex_constant(value, ast[id].ty, type, ast[id].site);
}

#endif
