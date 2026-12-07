#define OMIT
#ifndef OMIT
/*
#endif
*/
#include "must-not-open.h"
#ifdef UNUSED
#include "must-not-open-either.h"
#endif
#endif
#include "local/guard.h"
#include "local/guard.h"
#define EMPTY
int grouped(int x) { return guard_value() + (x+EMPTY+1); }
