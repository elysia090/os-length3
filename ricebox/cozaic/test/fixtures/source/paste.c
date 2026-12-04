#include "local/paste.h"
unsigned paste_value(void) {
    return PASTE_JOIN(PASTE_N,4) + PASTE_EXPAND(PASTE_N,4u)
         + PASTE_PACK(PASTE_N,4) + PASTE_JOIN(,PASTE_BIAS)
         + PASTE_CALL(PASTE_,INC,10u);
}
