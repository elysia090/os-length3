#include "local/multiplicative.h"
#if 100 * VERSION_MAJOR + VERSION_MINOR >= 303
int multiplicative_version(void) { return 303; }
#else
int multiplicative_version(void) { return 302; }
#endif
#if 0
#elif (-17 / 5 == -3) && (-17 % 5 == -2) && (1 || (1 / 0))
int multiplicative_division(void) { return 7; }
#endif
