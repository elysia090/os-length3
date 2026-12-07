#include "local/mode.h"
#if defined(OVERRIDE) || defined(EXPLICIT)
#include "override-must-not-open.h"
#elif !defined(DISABLED) && MODE >= 4L
int selected(void) { return 4; }
#elif MODE == 3
int selected(void) { return 3; }
#else
int selected(void) { return 0; }
#endif

#if MODE || defined(FALLBACK)
int already_selected(void) { return 7; }
#elif 1 / 0
#include "unselected-must-not-open.h"
#else
#include "otherwise-must-not-open.h"
#endif

#if 0
#if unsupported + arbitrary ## tokens
#include "masked-must-not-open.h"
#elif still_unreachable()
#include "masked-elif-must-not-open.h"
#endif
#endif
