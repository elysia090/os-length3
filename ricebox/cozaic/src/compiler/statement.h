#ifndef COZAIC_STATEMENT_H
#define COZAIC_STATEMENT_H

#include "base.h"
#include "symbol.h"

/* Statement labels of the current function are numbered from one. */
enum { LIM_LABELS = COZAIC_LARGE_HOST ? 65536 : 16384 };
extern U32 nlabels;

/* Parse one definition into the shared tree and return its statement
 * list. The tree stays valid until the next definition is parsed. */
U32 function_tree(Fn *f);

#endif
