#define ACTIVE
#ifdef ACTIVE
#undef ACTIVE
int preserved(void) { return 7; }
#else
#include "active-else-must-not-open.h"
#endif
#ifdef ACTIVE
#ifdef MISSING
#include "outer-if-must-not-open.h"
#else
#include "outer-else-must-not-open.h"
#endif
#else // open a new per-file conditional state
#include "local/otherwise.h"
#endif
#ifndef ACTIVE
int otherwise(void) { return preserved() + option(); }
#else
#include "sibling-else-must-not-open.h"
#endif
