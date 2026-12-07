#ifdef MISSING
#include "header-if-must-not-open.h"
#else
int option(void) { return 13; }
#endif
