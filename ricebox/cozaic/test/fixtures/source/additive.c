#include "local/additive.h"
#if defined(FILE_BITS) && FILE_BITS - 0 == 64
int additive_value(void) { return 64; }
#else
int additive_value(void) { return 32; }
#endif
#if 0
#elif (8 - 3 - 2 == 3) && (-1 + 0U > 0 || (9223372036854775807L + 1))
int additive_order(void) { return 7; }
#endif
