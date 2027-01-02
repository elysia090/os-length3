#ifndef COZAIC_LAPS_H
#define COZAIC_LAPS_H

#include "base.h"

/* Put before each loop whose laps have a closed form a statement that
 * advances many of them at once. Returns the new statement list. */
U32 advance_laps(U32 statements);

#endif
