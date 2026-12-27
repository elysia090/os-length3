#ifndef COZAIC_EXPRESSION_H
#define COZAIC_EXPRESSION_H

#include "base.h"
#include "type.h"
#include "scope.h"
#include "tree.h"

/* These contexts are disjoint from types and never inherited by operands. */
#define FOR_UPDATE_ROOT   ((U32) - 4)
#define STATEMENT_ROOT    ((U32) - 5)
#define IF_CONDITION_ROOT ((U32) - 7)
enum { STEP_ULONG_INC = 128 }; /* Disjoint from old INC 0 and ADD 1..127. */

extern U32 count_depth;

int establishes_eax(const Node *n);
U32 expression_in(Body *x, U32 min, U32 context);
U32 comma_expression(Body *x, U32 left);

static inline U32 expression(Body *x, U32 min) { return expression_in(x, min, NO_TYPE); }
static inline int plain_char_param(Body *x, U32 slot) {
    return !x->abi_plan && slot < x->f->nparam && x->v[slot].ty == TY_PCONST_CHAR;
}

#endif
