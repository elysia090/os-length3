#ifndef COZAIC_MACRO_H
#define COZAIC_MACRO_H
#include "pp_lex.h"

enum { PP_MACRO_TEXT=16, PP_MACRO_CAP=128, PP_TEXT_CAP=128*1024 };
#define PP_FUNCTION (1u<<31)
typedef struct {
    U32 definition,first;
    unsigned short used,quoted; /* one bit per named argument or optional pack */
    U8 count,named,variadic,slot;
} Function;
typedef struct {
    union { U8 bytes[PP_MACRO_TEXT]; Function fn; };
    U32 size;
} Replacement;

/* Null means undefined. An object replacement with size zero expands
 * to no token. A function's size encodes PP_FUNCTION | definition_size. */
const Replacement *pp_replacement(const U8 *name,U32 length);
void pp_macro_reset(void);
const char *pp_macro_define(const U8 *p,U32 a,U32 end,Function *out,U32 *bad);
int pp_macro_open(const U8 *p,U32 a,U32 end,U32 limit,U32 *open);
int pp_macro_expand(const Replacement *r,const U8 *p,U32 open,U32 end,U32 limit,
                    U32 file,U32 origin,U32 *after);
void pp_macro_error(U32 file,U32 offset,const char *reason);
int pp_macro_emit(const U8 *p,U32 size,U32 file,U32 offset,int literal);
/* A generated token can write its final span in place, then commit it.
 * No other output append is allowed while the view is borrowed. */
U8 *pp_macro_output(U32 *room);
int pp_macro_commit(U32 size,U32 file,U32 offset);
static inline int pp_is_function(const Replacement*r){return (r->size&PP_FUNCTION)!=0;}
#endif
