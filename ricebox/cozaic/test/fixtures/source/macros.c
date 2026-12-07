#include "local/range.h"
int range_width(void) { return TWICE(APPLY(WIDTH,2,UPPER)); }
int dropped(void) { return IGNORE(WIDTH(1,2,3)) + ZERO(); }
