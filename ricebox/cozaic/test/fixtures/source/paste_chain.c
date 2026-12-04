#include "local/paste_chain.h"
unsigned paste_chain_value(void) {
    return CHAIN(CHAIN_N,2,3) + CHAIN_EXPAND(CHAIN_N,2,3u)
         + CHAIN(,CHAIN_VAL,) + CHAIN_APPLY(CHAIN_,PL,US,9u)
         + CHAIN(CHAIN_,PART+TAIL,_SUFFIX);
}
