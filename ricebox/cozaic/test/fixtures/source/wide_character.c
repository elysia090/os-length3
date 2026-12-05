#include "local/wide_character.h"
int wide_character_value(void) { return WIDE_MARK; }
#if 0
#elif L'\xff' == 255 && L'\xffffffff' == -1 && \
    (1 ? -1 : (L'\x80000000' / 0)) < 0
int wide_character_order(void) { return 7; }
#endif
