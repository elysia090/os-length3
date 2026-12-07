#include "local/continued.h"
#if defined(CONTINUED_MODE) && \
    CONTINUED_MODE == 3 && \
    (1 + 2 == 3)
int continued_value(void) { return 3; }
#else
int continued_value(void) { return 0; }
#endif
#if 0
#elif 2 + \
    5 == 7
int continued_order(void) { return 7; }
#endif
