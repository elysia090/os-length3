#ifndef COZAIC_SYMBOL_H
#define COZAIC_SYMBOL_H

#include "base.h"
#include "type.h"

typedef struct {
    U32 name, type;
} TypeAlias;
typedef struct {
    U32 name, type, parameters;
} Tag;
/* A parameter scope ends with its declarator, or with the body when
 * that declarator belongs to a definition. Token order remains valid
 * in the second pass after all file declarations have been parsed. */
enum { PARAMETER_RANGES = LIM_TAGS + LIM_FILE_ENUMERATORS + 1u };
typedef struct {
    TokenIndex begin, end;
} ParameterRange;
enum { FN_DECL_ONLY, FN_PUBLIC_DEF, FN_LOCAL_DEF, FN_INLINE_DEF };
enum { OBJECT_REGISTER = 1u << 16 };
typedef struct {
    TokenIndex name;
    U16 type;
    U8 register_object;
} Formal;
static inline U32 formal_object(const Formal *formal) {
    return formal->type | (formal->register_object ? OBJECT_REGISTER : 0);
}
/* Each named formal uses distinct type, name and delimiter tokens.
 * For large inputs the halfword slice index, not the token bound,
 * limits this otherwise packed array. */
enum { FORMAL_CAP = COZAIC_LARGE_HOST ? UINT16_MAX : LIM_TOKENS / 3u };
typedef struct {
    U32 start, code_end;
    TokenIndex name;
    U16 first_param, ty;
    TokenIndex begin, end;
    U16 signature;
    TokenIndex first_file_decl, first_prototype;
    U16 unprototyped;
    TokenIndex declarator_at;
    U16 result_base, entry_signature, formal_scope;
    U8 nparam, definition, used, internal, inline_declared;
    U8 external_definition : 1, visibility : 2, noinline : 1, waiting : 1, returns_twice : 1;
} Fn;
enum { DATA_DECLARED, DATA_TENTATIVE, DATA_DEFINED, DATA_LOCAL_ZERO, DATA_LOCAL_VALUE };
typedef struct {
    U64 value;
    U32 offset, payload;
    TokenIndex name;
    U16 ty, qualifiers, first_ref, ref_count, previous_type, alignment;
    U8 defined : 3, used : 1, block_only : 1, thread_storage : 1, visibility : 2;
} Data;
typedef struct {
    U32 bits;
    TokenIndex name;
    U16 bucket;
} Enumerator;
/* File-scope function and object names use the same bounded index.
 * The dense name row also permits symbols with no file-scope name. */
enum { SYMBOL_NAME_CAP = LIM_FN > LIM_DATA ? LIM_FN : LIM_DATA, SYMBOL_BUCKETS = 8192 };
typedef struct {
    TokenIndex tokens[SYMBOL_NAME_CAP];
    U16 symbols[SYMBOL_NAME_CAP], buckets[SYMBOL_BUCKETS];
    U32 count, bucket_mask;
} SymbolNames;
enum { DATA_NAME_CACHE = 256 };
typedef struct {
    U32 first, last;
    U16 slot, length;
} DataName;

extern U32 nf;
extern TypeAlias aliases[LIM_TYPE_ALIASES];
extern Tag tags[LIM_TAGS];
extern ParameterRange parameter_ranges[PARAMETER_RANGES];
extern U32 nparameter_ranges;
extern U32 naliases, ntags;
extern Formal formals[FORMAL_CAP];
extern U32 nformals;
extern Fn fn[LIM_FN];
extern U32 function_limit;
extern Data data[LIM_DATA];
extern U32 data_limit;
extern U32 nd, nblock_static;
extern U32 ndata_type_changes;
extern Enumerator enumerators[LIM_FILE_ENUMERATORS];
extern U16 enum_indices[ENUM_BUCKETS];
extern U32 nenum;
extern SymbolNames function_names, data_names, alias_names;
extern DataName recent_data[DATA_NAME_CACHE];

void complete_data_type(Data *d, U32 type, U32 at);
U32 visible_data_type(const Data *d, U32 use);
int readonly_data(const Data *d);
U32 enum_slot(U32 name, const Enumerator **found);
int enum_value(U32 name, U32 *bits);
int find_symbol(const SymbolNames *index, U32 name);
void index_symbol(SymbolNames *index, U32 symbol, U32 name);
U32 alias_type(U32 use);
int find_data_reference(U32 name);

static inline int in_parameter_scope(U32 scope, U32 use) {
    return !scope || (use >= parameter_ranges[scope].begin && use < parameter_ranges[scope].end);
}
static inline int ordinary_writable_data(const Data *d) {
    return !d->thread_storage && !readonly_data(d);
}
static inline int zero_fill_data(const Data *d) {
    return d->payload == NO_TYPE && !d->value && !d->ref_count && ordinary_writable_data(d);
}
static inline int local_data(const Data *d) { return d->defined >= DATA_LOCAL_ZERO; }
static inline int later_local_data(const Data *d, U32 at) { return local_data(d) && d->name >= at; }
static inline int findfn(U32 name) { return find_symbol(&function_names, name); }
static inline int finddata(U32 name) { return find_symbol(&data_names, name); }
static inline U32 visible_signature(const Fn *target, U32 use) {
    return target->unprototyped && target->first_prototype > use ? target->unprototyped
                                                                 : target->signature;
}

#endif
