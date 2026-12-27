#include "symbol.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "name.h"
#include "declaration.h"

U32 nf;
TypeAlias aliases[LIM_TYPE_ALIASES];
Tag tags[LIM_TAGS];
ParameterRange parameter_ranges[PARAMETER_RANGES];
U32 nparameter_ranges;
U32 naliases, ntags;
_Static_assert(LIM_TOKENS <= TOKEN_INDEX_MAX && FORMAL_CAP <= UINT16_MAX,
               "formal names and their separate halfword slice indices fit");
Formal formals[FORMAL_CAP];
U32 nformals;
_Static_assert((COZAIC_WIDE_HOST || sizeof(Fn) == 40) && LIM_ARGS <= UINT8_MAX &&
                   LIM_TOKENS <= TOKEN_INDEX_MAX,
               "source-side function indices fit; preserve the compact symbol row");
Fn fn[LIM_FN];
U32 function_limit = ORDINARY_FN;
_Static_assert(COZAIC_WIDE_HOST || sizeof(Data) == 32,
               "object names, type identities and flags fit compact rows");
Data data[LIM_DATA];
U32 data_limit = ORDINARY_DATA;
U32 nd, nblock_static;
enum { DATA_TYPE_CHANGES_CAP = 1024 };
typedef struct {
    U32 at;
    U16 previous, type;
} DataTypeChange;
static DataTypeChange data_type_changes[DATA_TYPE_CHANGES_CAP];
U32 ndata_type_changes;
/* ELF needs the final type. A body parsed after all declarations still
 * uses the type that was visible at the source occurrence. */
void complete_data_type(Data *d, U32 type, U32 at) {
    if (type == d->ty) return;
    if (ndata_type_changes == DATA_TYPE_CHANGES_CAP) {
        fail(tok[at].offset, "too many object type redeclarations");
        return;
    }
    data_type_changes[ndata_type_changes] = (DataTypeChange){at, d->previous_type, (U16)d->ty};
    d->previous_type = (U16)++ndata_type_changes;
    d->ty = type;
}
U32 visible_data_type(const Data *d, U32 use) {
    U32 type = d->ty;
    for (U32 i = d->previous_type; i;) {
        const DataTypeChange *change = data_type_changes + i - 1u;
        if (change->at <= use) break;
        type = change->type;
        i = change->previous;
    }
    return type;
}
int readonly_data(const Data *d) {
    U32 type = d->ty;
    while (array_type(type)) type = pointed_type(type);
    return ((type | d->qualifiers) & QUAL_CONST) != 0;
}
Enumerator enumerators[LIM_FILE_ENUMERATORS];
U16 enum_indices[ENUM_BUCKETS];
U32 nenum;
_Static_assert((COZAIC_WIDE_HOST || sizeof(Enumerator) == 8) && LIM_TOKENS <= TOKEN_INDEX_MAX &&
                   ENUM_BUCKETS <= UINT16_MAX + 1u && 2u * LIM_FILE_ENUMERATORS < ENUM_BUCKETS &&
                   !(ENUM_BUCKETS & (ENUM_BUCKETS - 1u)),
               "enum name indices fit and hashes stay below half full");
/* One-based bucket index plus the current entry's backpointer. Stale
 * buckets are vacant without clearing a table or carrying a generation. */
U32 enum_slot(U32 name, const Enumerator **found) {
    const U32 hash = name_hash(name);
    for (U32 slot = hash & (ENUM_BUCKETS - 1u);; slot = (slot + 1u) & (ENUM_BUCKETS - 1u)) {
        const U32 index = enum_indices[slot];
        if (!index || index > nenum) {
            *found = 0;
            return slot;
        }
        const Enumerator *e = &enumerators[index - 1u];
        if (e->bucket != slot) {
            *found = 0;
            return slot;
        }
        if (name_hash(e->name) == hash && names(name, e->name)) {
            *found = e;
            return slot;
        }
    }
}
int enum_value(U32 name, U32 *bits) {
    if (nparameter_enums && parameter_enum_value(name, bits)) return 1;
    if (!nenum) return 0;
    const Enumerator *e;
    enum_slot(name, &e);
    if (!e || e->name >= name) return 0;
    if (bits) *bits = e->bits;
    return 1;
}
_Static_assert((U32)SYMBOL_NAME_CAP * 2u <= SYMBOL_BUCKETS && LIM_TOKENS <= TOKEN_INDEX_MAX &&
                   LIM_DATA < UINT16_MAX,
               "one-based symbol and token indices fit");
SymbolNames function_names, data_names, alias_names;
DataName recent_data[DATA_NAME_CACHE];
static U32 symbol_bucket(const SymbolNames *index, U32 name) {
    const U32 hash = name_hash(name);
    U32 slot = hash & index->bucket_mask;
    while (index->buckets[slot]) {
        const U32 candidate = index->tokens[index->buckets[slot] - 1u];
        if (name_hash(candidate) == hash && names(name, candidate)) break;
        slot = (slot + 1u) & index->bucket_mask;
    }
    return slot;
}
int find_symbol(const SymbolNames *index, U32 name) {
    if (index->count < NAME_INDEX_MIN) {
        for (U32 i = 0; i < index->count; i++)
            if (names(name, index->tokens[i])) return index->symbols[i];
        return -1;
    }
    const U32 row = index->buckets[symbol_bucket(index, name)];
    return row ? index->symbols[row - 1u] : -1;
}
void index_symbol(SymbolNames *index, U32 symbol, U32 name) {
    const U32 row = index->count++;
    index->tokens[row] = (TokenIndex)name;
    index->symbols[row] = (U16)symbol;
    if (index->count < NAME_INDEX_MIN) return;
    U32 first = row;
    const U32 buckets = index->bucket_mask + 1u;
    if (index->count == NAME_INDEX_MIN || index->count > buckets / 2u) {
        if (index->count > buckets / 2u) index->bucket_mask = 2u * buckets - 1u;
        HOST_FILL(index->buckets, 0, (index->bucket_mask + 1u) * sizeof *index->buckets);
        first = 0;
    }
    for (U32 i = first; i <= row; i++) {
        U32 slot = name_hash(index->tokens[i]) & index->bucket_mask;
        while (index->buckets[slot]) slot = (slot + 1u) & index->bucket_mask;
        index->buckets[slot] = (U16)(i + 1u);
    }
}
U32 alias_type(U32 use) {
    if (!naliases) return NO_TYPE;
    /* Bodies are parsed after file declarations. Preserve visibility at
     * the original token even though the finished index is searchable. */
    const int index = find_symbol(&alias_names, use);
    return index >= 0 && aliases[index].name < use ? aliases[index].type : NO_TYPE;
}
int find_data_reference(U32 name) {
    const Tok *t = tok + name;
    if (data_names.count < NAME_INDEX_MIN || t->len - 4u > 4u) return finddata(name);
    /* Repeated external references avoid hashing the same spelling.
     * These two bounded reads cover the entire 4- to 8-byte spelling.
     * The caller resolves visibility. See test/perf/elf.md. */
    const U8 *p = source + t->offset;
    U32 first, last;
    HOST_COPY(&first, p, 4);
    HOST_COPY(&last, p + t->len - 4u, 4);
    const U32 mixed = (first ^ (last >> 16 | last << 16)) * 0x9e3779b1u;
    DataName *entry = recent_data + (mixed >> 24);
    if (entry->slot && entry->length == t->len && entry->first == first && entry->last == last)
        return (int)entry->slot - 1;
    const int slot = finddata(name);
    if (slot >= 0) *entry = (DataName){first, last, (U16)(slot + 1), t->len};
    return slot;
}
