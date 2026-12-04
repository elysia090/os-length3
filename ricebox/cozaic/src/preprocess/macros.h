#ifndef COZAIC_PP_MACROS_H
#define COZAIC_PP_MACROS_H
#include "../lex/token.h"

enum { PP_MACRO_CAP=1024, PP_TEXT_CAP=128*1024, PP_NAMED_PARAMS=8 };
enum { PP_FUNCTION=32, PP_VARIADIC=16, PP_PASTE=64, PP_LITERAL_GROUP=128 };
enum PpBuiltin { PP_ORDINARY, PP_BUILTIN_LINE, PP_BUILTIN_FILE };
typedef struct {
    const U8 *definition;
    U32 length;
    unsigned short first,used,quoted,pasted,slot;
    U8 count,signature,builtin;
} Replacement;

typedef struct {
    const U8 *text;
    U32 length,origin;
    U8 kind,space;
} PpToken;

const Replacement *pp_replacement(const U8 *name,U32 length);
void pp_macro_reset(void);
/* Returns whether removing the plan moved any later tokens. */
int pp_macro_forget(U32 first,U32 count);
int pp_macro_same(const Replacement *r,const U8 *p,U32 n,int function_like);
const char *pp_macro_define(const U8 *p,U32 a,U32 end,Replacement *out,U32 *bad,int function_like);
/* Expand an ordinary source name. Return 0 for a bare function-like macro,
 * 1 for replacement and -1 for error. 'after' includes any source arguments
 * consumed by rescanning, possibly past the original logical line. */
int pp_macro_expand(const Replacement *r,const U8 *p,U32 origin,U32 end,U32 limit,
                    U32 file,PpToken previous,U32 *after);
/* Expand a bounded directive operand. The returned token tape is valid
 * until the next expansion. There is no preprocessing output side effect. */
int pp_macro_tokens(const U8 *p,U32 start,U32 end,U32 file,int condition,U32 *head);
int pp_token_next(U32 *head,PpToken *out);
const U8 *pp_presumed_name(U32 file,U32 *length);
U32 pp_presumed_line(U32 file,U32 offset);
void pp_macro_error(U32 file,U32 offset,const char *reason);
int pp_macro_emit(const U8 *p,U32 size,U32 file,U32 offset,int literal);
U8 *pp_macro_output(U32 *room);
int pp_macro_commit(U32 size,U32 file,U32 offset);
#endif
