#include "name.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "symbol.h"
#include "literal.h"

HOST_COLD static int same_extended_name(const Tok *a, const Tok *b) {
    return pp_same_name(source + a->offset, a->len, source + b->offset, b->len);
}
int names(U32 a, U32 b) {
    const Tok *left = tok + a, *right = tok + b;
    return same(left->offset, left->len, right->offset, right->len) ||
           (HOST_UNLIKELY(ucn_names) && same_extended_name(left, right));
}
void write_identifier(Buf *b, U32 name) {
    const Tok *t = tok + name;
    if (HOST_UNLIKELY(ucn_names))
        encode_identifier(source + t->offset, t->len, b, 0);
    else
        bytes(b, source + t->offset, t->len);
}
_Static_assert(LIM_LOCAL <= UINT16_MAX && !(LOCAL_BUCKETS & (LOCAL_BUCKETS - 1u)),
               "one-based local slots fit the bucket heads");
U32 name_hash(U32 name) {
    Tok *t = tok + name;
    if (t->value) return t->value;
    U32 h = 2166136261u;
    const U32 end = t->offset + t->len;
    for (U32 i = t->offset; i < end; i++) h = (h ^ source[i]) * 16777619u;
    return t->value = finish_name_hash(h);
}
U32 tag_type(U32 use) {
    for (U32 i = ntags; i; --i) {
        const U32 tag = tags[i - 1].name;
        if (tag < use && in_parameter_scope(tags[i - 1].parameters, use) && names(use, tag))
            return tags[i - 1].type;
    }
    return NO_TYPE;
}
