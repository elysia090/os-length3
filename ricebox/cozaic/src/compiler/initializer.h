#ifndef COZAIC_INITIALIZER_H
#define COZAIC_INITIALIZER_H

#include "base.h"
#include "source.h"
#include "scope.h"
#include "tree.h"

/* Initializer entries keep source order. Their offsets use the array's
 * element width, including for brace elision and nested designators.
 * The plan completes an omitted outer bound before the object is laid out. */
enum { INIT_EXPRESSION, INIT_STRING, INIT_CLEAR, INIT_BIT_FIELD };
enum { INIT_CAP = 4096 };
typedef struct {
    U32 offset, node, bytes;
    U16 ty, kind, member, next;
} Initializer;
typedef struct {
    U16 first, last, identity;
    U32 count, limit;
} InitPlan;
typedef struct {
    U64 offset;
    U32 type, member;
} InitTarget;

extern Initializer initializers[INIT_CAP];
extern U32 ninitializers, nplans;

U32 build_initializer_with_limit(Body *x, InitTarget target, InitPlan *plan, U32 limit);

static inline void reset_expression(void) { na = ninitializers = 0; }
static inline U32 build_initializer(Body *x, InitTarget target, InitPlan *plan) {
    return build_initializer_with_limit(x, target, plan, OUTPUT_CAPACITY);
}

#endif
