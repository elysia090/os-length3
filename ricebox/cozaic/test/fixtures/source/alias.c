#include "local/alias.h"
#define SELECTED STABILITY_ALIAS
#if defined(SELECTED) && SELECTED >= 41
int alias_value(void) { return SELECTED; }
#endif
#undef STABILITY_TARGET
#if defined(SELECTED) && !SELECTED
#define STABILITY_TARGET 7
#endif
int alias_late_value(void) { return SELECTED; }
#define C_FUNCTION alias_late_value
int alias_call(void) { return C_FUNCTION(); }
