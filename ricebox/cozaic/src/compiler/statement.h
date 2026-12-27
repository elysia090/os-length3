#ifndef COZAIC_STATEMENT_H
#define COZAIC_STATEMENT_H

#include "base.h"
#include "symbol.h"
#include "scope.h"

/* subject is an integer type, or one home slot for the if-only sentinel. */
typedef struct {
    U32 subject, opcode;
} BranchTest;
struct Switch {
    Switch *outer;
    U32 type, first, fallback, scope;
};

BranchTest condition(Body *x, Buf *b, U32 context);
void body(Fn *f);

#endif
