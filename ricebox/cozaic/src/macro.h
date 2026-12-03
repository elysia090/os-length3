#ifndef COZAIC_MACRO_H
#define COZAIC_MACRO_H
#include "pp_lex.h"

enum { PP_MACRO_TEXT=16, PP_MACRO_CAP=256, PP_TEXT_CAP=128*1024 };
enum { PP_NAMED_PARAMS=8 };
typedef struct { U32 at[PP_NAMED_PARAMS], count; } PpFormalCuts;
/* Borrowed offsets within one raw file, valid only during a
 * signature/context walk. length==head means no right span. */
typedef struct { U32 start,length,head,tail; } PpFormal;
typedef struct {
    PpFormalCuts declaration;
    PpFormal names[PP_NAMED_PARAMS];
    U32 body,named;
} PpMacroCutProof;
#define PP_MACRO_GAP "function macro line splicing requires a continued line and retained whitespace"
#define PP_GROUP_LEAF_ERROR "grouped macro name must resolve to one integer token or an ordinary unbound identifier"
#define PP_GROUP_FANOUT_ERROR "grouped macro expansion requires at most one compound occurrence"
#define PP_GROUP_CYCLE_ERROR "recursive grouped macro expansion is unsupported"
enum { PP_GROUP_DEPTH = 64 };
/* The shared, invocation-scoped disabled slots also cover closed
 * group edges. A parent is marked only while descending its child. */
int pp_group_enter(U32 parent,U32 child);
void pp_group_leave(U32 parent);
#define PP_BAD_BODY_JOIN ((U32)-1)
#define PP_FUNCTION (1u<<31)
#define PP_ALIAS (1u<<30)
#define PP_COMPOUND (1u<<29)
#define PP_OPERATOR (1u<<28)
#define PP_QUOTED (1u<<27)
#define PP_STRING (1u<<26)
/* Storage flag, not part of PP_SPECIAL: this still expands as a number. */
#define PP_SOURCE_NUMBER (1u<<25)
#define PP_SPECIAL (PP_FUNCTION|PP_ALIAS|PP_COMPOUND|PP_OPERATOR|PP_QUOTED)
enum { PP_CHARACTER_VALUE_SHIFT=8, PP_QUOTED_LENGTH_MASK=255 };
_Static_assert(PP_MACRO_TEXT<=PP_QUOTED_LENGTH_MASK+1,
               "owned quoted spelling length fits its tagged word");
_Static_assert(PP_MACRO_CAP<=256, "all live function and alias slot indices fit one byte");
typedef struct {
    U32 definition;
    unsigned short first,used,quoted,pasted;
    U8 count,signature,slot,first_paste;
} Function;
typedef struct { U32 offset; U8 slot; } Alias;
typedef struct { U32 offset[2]; } Compound;
/* Compact groups borrow numeric spelling. The largest canonical
 * uintmax token is leading-zero octal with U (24 bytes); standalone
 * macros continue to use the existing short inline storage. */
enum CompoundShape {
    GROUP_NUMBER_CAP=24, GROUP_LENGTH_MASK=31, GROUP_RHS_SHIFT=5,
    GROUP_NEG=1u<<10, GROUP_OPEN_SPACE=1u<<11, GROUP_NEG_SPACE=1u<<12,
    GROUP_BEFORE_SUB_SPACE=1u<<13, GROUP_AFTER_SUB_SPACE=1u<<14,
    GROUP_CLOSE_SPACE=1u<<15,
    /* A borrowed view uses offset[0] as raw start and the low byte as
     * physical extent. A quoted tail is a list, not a numeric group. */
    COMPOUND_SOURCE=1u<<16, SOURCE_NAMES=1u<<17, SOURCE_STRING_TAIL=1u<<18,
    SOURCE_KIND_MASK=SOURCE_NAMES|SOURCE_STRING_TAIL,
    COMPOUND_SOURCE_MASK=255, COMPOUND_SOURCE_CAP=128,
};
_Static_assert(GROUP_NUMBER_CAP<=GROUP_LENGTH_MASK&&COMPOUND_SOURCE_CAP<=COMPOUND_SOURCE_MASK&&
               sizeof(Compound)<=PP_MACRO_TEXT, "compound views fit the tagged replacement");
typedef struct {
    union { U8 bytes[PP_MACRO_TEXT]; Function fn; Alias alias; Compound compound; U32 number_offset; };
    U32 size;
} Replacement;
const U8 *pp_group_number(const Replacement *r,U32 part);
static inline const U8 *pp_compound_source(const Replacement *r){return pp_group_number(r,0);}
int pp_compound_emit(const Replacement *r,U32 file,U32 origin);
int pp_source_emit(const Replacement *r,U32 source,U32 file,U32 origin);
int pp_source_tokens_equal(const U8 *p,U32 n,const U8 *q,U32 m);
const U8 *pp_source_number(const Replacement *r);
static inline U32 pp_spelling_size(const Replacement *r){return r->size&~PP_SOURCE_NUMBER;}
static inline const U8 *pp_spelling(const Replacement *r){
    return r->size&PP_SOURCE_NUMBER?pp_source_number(r):r->bytes;
}

/* Lookup alone is also used by defined: it never follows an alias.
 * Plain object sizes include empty (0); the tag selects function,
 * alias, compound replacement, operator spelling or one quoted token. Characters
 * pack a decoded byte next to the length. Strings keep only spelling.
 * The source-number storage flag borrows spelling without a numeric type. */
const Replacement *pp_replacement(const U8 *name,U32 length);
enum AliasKind { ALIAS_NUMBER, ALIAS_UNBOUND, ALIAS_CYCLE, ALIAS_FUNCTION, ALIAS_COMPOUND, ALIAS_OPERATOR,
                 ALIAS_QUOTED };
typedef struct {
    union { const U8 *text; const Replacement *replacement; };
    U32 length;
    enum AliasKind kind;
} AliasToken;
_Static_assert(sizeof(AliasToken)==sizeof(void*)+2*sizeof(U32),
               "alias terminals retain one borrowed pointer and two words");
/* Follow a source-defined alias against the current macro map.
 * Borrow the spelling, or the terminal function/compound/quoted-token record.
 * NUMBER with length 0 means empty. Distinguish an absent name from a cycle. */
AliasToken pp_alias_token(const Replacement *r);
enum SourceLeaf { LEAF_INTEGER, LEAF_STRING };
/* In a borrowed span, accept the required spelled terminal or an ordinary
 * unbound name. Successful quoted leaves retain their record and length.
 * Zero length means unsupported here, not an empty replacement. */
AliasToken pp_source_leaf(const U8 *name,U32 length,enum SourceLeaf want);
void pp_macro_reset(void);
/* Structural signature view for an already-candidate definition.
 * No active binding, body parsing or plan writes. */
void pp_macro_cut_proof(const U8 *p,U32 open,U32 end,PpMacroCutProof *proof);
/* a..cut is the name atom; cut points to a raw backslash. Zero is
 * not a split name, bad is unsupported, otherwise return a fixed slot. */
U32 pp_macro_body_slot(const U8 *p,U32 a,U32 cut,U32 end,const PpFormal *names,U32 named,U32 *after);
const char *pp_macro_define(const U8 *p,U32 a,U32 end,Function *out,U32 *bad,int logical);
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
static inline int pp_is_compound(const Replacement*r){return (r->size&PP_COMPOUND)!=0;}
static inline int pp_is_operator(const Replacement*r){return (r->size&PP_OPERATOR)!=0;}
static inline U32 pp_operator_length(const Replacement*r){return r->size&~PP_OPERATOR;}
static inline int pp_is_quoted(const Replacement*r){return (r->size&PP_QUOTED)!=0;}
static inline int pp_is_string(const Replacement*r){return (r->size&PP_STRING)!=0;}
static inline U32 pp_quoted_length(const Replacement*r){return r->size&PP_QUOTED_LENGTH_MASK;}
static inline U8 pp_character_bits(const Replacement*r){return (U8)(r->size>>PP_CHARACTER_VALUE_SHIFT);}
static inline U32 pp_group_length(const Replacement*r,U32 part){
    return (r->size>>(part*GROUP_RHS_SHIFT))&GROUP_LENGTH_MASK;
}
static inline U32 pp_compound_source_length(const Replacement*r){
    return (r->size&(PP_COMPOUND|COMPOUND_SOURCE))==(PP_COMPOUND|COMPOUND_SOURCE)?
           r->size&COMPOUND_SOURCE_MASK:0;
}
static inline int pp_source_has_names(const Replacement*r){return (r->size&SOURCE_NAMES)!=0;}
static inline int pp_source_has_string_tail(const Replacement*r){return (r->size&SOURCE_STRING_TAIL)!=0;}
static inline int pp_named_integer_group(const Replacement*r){
    const U32 tag=PP_COMPOUND|COMPOUND_SOURCE|SOURCE_NAMES;
    return (r->size&(tag|SOURCE_STRING_TAIL))==tag;
}
#endif
