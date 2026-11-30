#ifndef COZAIC_CONDITION_H
#define COZAIC_CONDITION_H
#include "pp_lex.h"

enum { PP_MACRO_TEXT=16 };
typedef struct { U8 bytes[PP_MACRO_TEXT]; U32 size; } Replacement;
/* Null means undefined; a present empty replacement expands to no
 * token. The read-only view avoids materializing a length for defined. */
const Replacement *pp_replacement(const U8 *name,U32 length);
int pp_condition(const U8 *source,U32 start,U32 end,U32 *at,const char **reason);
#endif
