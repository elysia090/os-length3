#ifndef COZAIC_NAME_H
#define COZAIC_NAME_H

#include "base.h"
#include "token.h"
#include "source.h"
#include "literal.h"

/* Small scopes use their existing scan. Populated scopes share the
 * identifier's cached hash from the otherwise unused token value.
 * See test/perf/preprocessing.md for the paired lookup benchmarks. */
enum { NAME_BUCKETS = 256, NAME_INDEX_MIN = 8 };
enum { LOCAL_BUCKETS = 512 };

int names(U32 a, U32 b);
void write_identifier(Buf *b, U32 name);
U32 name_hash(U32 name);
U32 tag_type(U32 use);

static inline U32 identifier_length(U32 name) {
    const Tok *t = tok + name;
    return HOST_UNLIKELY(ucn_names) ? encode_identifier(source + t->offset, t->len, 0, 0) : t->len;
}
static inline int main_name(U32 name) {
    return tok[name].len == 4 && word_equal(source + tok[name].offset, "main", 4);
}

#endif
