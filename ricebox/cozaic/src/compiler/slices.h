#ifndef COZAIC_SLICES_H
#define COZAIC_SLICES_H

#include "base.h"

/* Compute what no lap of a loop changes once, before the loop. Returns
 * the new statement list. */
U32 hoist_slices(U32 statements);

#endif
