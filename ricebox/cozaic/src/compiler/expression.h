#ifndef COZAIC_EXPRESSION_H
#define COZAIC_EXPRESSION_H

#include "base.h"
#include "scope.h"

extern U32 count_depth;

/* Parse operators binding at least as tightly as `min`: 1 admits an
 * assignment, 2 a conditional. A null body means file scope. */
U32 expression(Body *x, U32 min);
U32 comma_expression(Body *x);

#endif
