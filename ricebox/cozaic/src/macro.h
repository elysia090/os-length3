#ifndef COZAIC_MACRO_H
#define COZAIC_MACRO_H
#include "pp_lex.h"

enum { PP_MACRO_TEXT=16, PP_MACRO_CAP=128, PP_TEXT_CAP=128*1024 };
#define PP_FUNCTION (1u<<31)
#define PP_ALIAS (1u<<30)
#define PP_GROUP (1u<<29)
#define PP_SPECIAL (PP_FUNCTION|PP_ALIAS|PP_GROUP)
typedef struct {
    U32 definition;
    unsigned short first,used,quoted,pasted;
    U8 count,signature,slot,first_paste;
} Function;
typedef struct { U32 offset; U8 slot; } Alias;
/* Grouped objects borrow only the number. The fixed punctuation and
 * the observed separator bits fit beside its length in the size word. */
enum GroupShape {
    GROUP_LENGTH=15, GROUP_NEG=16, GROUP_OPEN_SPACE=32,
    GROUP_NEG_SPACE=64, GROUP_CLOSE_SPACE=128,
};
_Static_assert(PP_MACRO_TEXT==GROUP_LENGTH+1,"grouped number length fits its packed field");
typedef struct {
    union { U8 bytes[PP_MACRO_TEXT]; Function fn; Alias alias; U32 group_number; };
    U32 size;
} Replacement;
const U8 *pp_group_number(const Replacement *r);
int pp_group_emit(const Replacement *r,U32 file,U32 origin);

/* Lookup alone is also used by defined: it never follows an alias.
 * Plain object sizes include empty (0); a tagged size gives the length
 * of a function definition or aliased identifier, or the group shape. */
const Replacement *pp_replacement(const U8 *name,U32 length);
enum AliasKind { ALIAS_NUMBER, ALIAS_UNBOUND, ALIAS_CYCLE, ALIAS_FUNCTION, ALIAS_GROUP };
typedef struct {
    union { const U8 *text; const Replacement *replacement; };
    U32 length;
    enum AliasKind kind;
} AliasToken;
_Static_assert(sizeof(AliasToken)==sizeof(void*)+2*sizeof(U32),
               "alias terminals retain one borrowed pointer and two words");
/* Follow a source-defined alias against the current macro map.
 * Borrow the spelling, or the terminal function/group record.
 * NUMBER with length 0 means empty. Distinguish an absent name from a cycle. */
AliasToken pp_alias_token(const Replacement *r);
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
static inline int pp_is_alias(const Replacement*r){return (r->size&PP_ALIAS)!=0;}
static inline int pp_is_group(const Replacement*r){return (r->size&PP_GROUP)!=0;}
static inline U32 pp_group_length(const Replacement*r){return r->size&GROUP_LENGTH;}
#endif
