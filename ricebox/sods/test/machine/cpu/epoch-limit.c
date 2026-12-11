/* Supplemental boundary test, never linked into a shipped module. Set only
   an administrative cache counter: the real CR3 instructions perform the two
   increments, invalidations and translations on the normal production paths. */
#include "../../../src/machine/cpu/core.h"
MACHINE_PORT("placeAtLastEpoch") void place_at_last_epoch(void) { cpu.context = UINT64_MAX; }
