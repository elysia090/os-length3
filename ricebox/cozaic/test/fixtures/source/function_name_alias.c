#include "local/function_name_alias.h"
void seqbuf_dump(void);
void seqbuf_next(void);
void alias_name_argument(void) { INVOKE(SEQ_DUMPBUF); }
void alias_name_body(void) { INVOKE_DUMP(); }
