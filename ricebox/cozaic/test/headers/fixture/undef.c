#define KEEP_LEFT 1
#define VALUE 7
#define KEEP_TAIL 31
int before(void) { return VALUE; }
#include "local/undef.h"
int after(void) { return KEEP_LEFT + KEEP_TAIL + VALUE; }
