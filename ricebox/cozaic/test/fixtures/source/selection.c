#include "local/selection.h"
#if defined(SELECTION_ORDER) ? SELECTION_ORDER == 1234 : defined(SELECTION_LEGACY)
int selection_value(void) { return 4; }
#else
int selection_value(void) { return 0; }
#endif
#if 0
#elif (1 ? -1 : 1U / 0) > 0 && (1 ? -1 : !(1U / 0)) < 0 && \
    (0 ? 9 : 1 ? 2 : 0) == 2
int selection_order(void) { return 7; }
#endif
