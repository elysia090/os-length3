#ifndef COZAIC_INLINE_H
#define COZAIC_INLINE_H

#include "base.h"
#include "symbol.h"

void begin_inlining(void);
/* Put the bodies of small local functions in place of the calls to them.
 * Returns the new statement list. */
U32 inline_calls(U32 statements);
/* Keep the body of a small local function for the calls that follow it.
 * Returns whether its only call is to take the body over, so that the
 * function itself is needed only if something still names it. */
int remember_body(const Fn *f, U32 statements, int keeps_objects);

#endif
