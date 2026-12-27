#include "record.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "symbol.h"
#include "constant.h"
#include "scope.h"
#include "name.h"
#include "declaration.h"
#include "attribute.h"

int find_member(U32 type, U32 name, MemberPath *path) {
    const Record *r = records + type - RECORD_BASE;
    for (U32 id = r->first; id; id = members[id - 1u].next) {
        const Member *m = members + id - 1u;
        if (m->name && names(name, m->name)) {
            *path = (MemberPath){.offset = m->offset, .type = m->type, .member = (U16)id};
            return 1;
        }
        if ((m->flags & MEMBER_ANONYMOUS) && find_member(unqualified(m->type), name, path)) {
            path->offset += m->offset;
            path->type = qualify(path->type, m->type & (QUAL_CONST | QUAL_VOLATILE));
            return 1;
        }
    }
    return 0;
}
static int distinct_member_names(U32 outer, const Member *m) {
    if (m->name) {
        MemberPath old;
        return !find_member(outer, m->name, &old);
    }
    const Record *r = records + unqualified(m->type) - RECORD_BASE;
    for (U32 id = r->first; id; id = members[id - 1u].next)
        if (!distinct_member_names(outer, members + id - 1u)) return 0;
    return 1;
}
static void add_member(U32 type, Member member, U32 site) {
    Record *r = records + type - RECORD_BASE;
    if (nmembers == (hosted_language ? LIM_MEMBERS : COMPACT_MEMBERS)) {
        fail(tok[site].offset, "too many record members");
        return;
    }
    if (!distinct_member_names(type, &member)) {
        fail(tok[site].offset, "duplicate record member");
        return;
    }
    const U32 id = ++nmembers;
    members[id - 1u] = member;
    if (r->last)
        members[r->last - 1u].next = (U16)id;
    else
        r->first = (U16)id;
    r->last = (U16)id;
    ++r->count;
}
static int contains_const(U32 type) {
    for (;;) {
        if (type & QUAL_CONST) return 1;
        type = unqualified(type);
        if (!array_type(type)) break;
        type = pointed_type(type);
    }
    return agg(type) && (records[type - RECORD_BASE].flags & RECORD_CONST);
}
/* GCC packing changes placement, not the integer element type. */
static U32 member_element(U32 type) {
    while (array_type(unqualified(type))) type = pointed_type(unqualified(type));
    return type;
}
static void record_member(Body *x, U32 record, RecordLayout *layout, U32 base,
                          const DeclarationSpecifiers *spec, int anonymous) {
    const U32 site = pos;
    U32 name = 0, type = base;
    if (!anonymous && cur() != ':') type = declarator(x, base, DECL_NEEDS_NAME, &name, 0);
    if (errmsg) return;
    Record *r = records + record - RECORD_BASE;
    if (r->last && (members[r->last - 1u].flags & MEMBER_FLEXIBLE)) {
        fail(tok[site].offset, "flexible array must be the last member");
        return;
    }
    const int is_union = (r->flags & RECORD_UNION) != 0, packed = (r->flags & RECORD_PACKED) != 0;
    const U32 plain = unqualified(type);
    if (variably_modified(type)) {
        fail(tok[site].offset, "record member has a variably modified type");
        return;
    }
    Member member = {
        .name = (TokenIndex)name, .type = (U16)type, .flags = anonymous ? MEMBER_ANONYMOUS : 0};
    if (!anonymous && take(':')) {
        if (packed) {
            fail(tok[site].offset, "packed bit-fields are not supported");
            return;
        }
        if (spec->aligned) {
            fail(tok[site].offset, "bit-field cannot specify an alignment");
            return;
        }
        U64 width;
        if (!integer_constant_expression(x, &width, 0, "expected constant bit-field width")) return;
        if ((type & QUAL_ATOMIC) || !value_integer(plain) ||
            width > (plain == TY_BOOL ? 1u : object_bytes(plain) * 8u) || (!width && name)) {
            fail(tok[site].offset, "invalid bit-field type or width");
            return;
        }
        unsigned shift;
        member.offset =
            layout_bit_field(layout, is_union, name != 0, object_bytes(plain), (U32)width, &shift);
        if (!name) return;
        member.width = (U8)width;
        member.shift = (U8)shift;
        member.flags = MEMBER_BIT_FIELD;
    } else {
        const int flexible = array_type(plain) && array_extent(plain) == ARRAY_UNSIZED;
        if (plain == TY_VOID || function_type(plain) ||
            (agg(plain) &&
             (!complete_record(plain, site) ||
              (!is_union && (records[plain - RECORD_BASE].flags & RECORD_FLEXIBLE)))) ||
            (flexible && (is_union || !r->count))) {
            fail(tok[site].offset, "record member requires a complete object type");
            return;
        }
        if (flexible) member.flags |= MEMBER_FLEXIBLE;
        const U32 element = member_element(type), element_type = unqualified(element);
        if (packed && (spec->aligned || (element & QUAL_ATOMIC) || !value_integer(element_type))) {
            fail(tok[site].offset,
                 "packed members require non-atomic integer elements without explicit alignment");
            return;
        }
        if (agg(element_type) &&
            (records[element_type - RECORD_BASE].flags & (RECORD_PACKED | RECORD_PACKED_MEMBER)))
            r->flags |= RECORD_PACKED_MEMBER;
        const U64 size = flexible ? 0 : object_size(plain);
        if (!validate_alignment(plain, spec->alignment, site)) return;
        const U32 alignment = packed            ? 1u
                              : spec->alignment ? spec->alignment
                                                : object_alignment(plain);
        const U64 next = is_union ? 0 : layout_align(layout->bytes + (layout->bit != 0), alignment);
        if (next > 0x7fffffffffffffffULL || size > 0x7fffffffffffffffULL - next) {
            fail(tok[site].offset, "record type exceeds the target object size");
            return;
        }
        member.offset = layout_member(layout, is_union, size, alignment);
    }
    if (contains_const(type)) r->flags |= RECORD_CONST;
    if ((member.flags & MEMBER_FLEXIBLE) ||
        (agg(plain) && (records[plain - RECORD_BASE].flags & RECORD_FLEXIBLE)))
        r->flags |= RECORD_FLEXIBLE;
    add_member(record, member, site);
}
static U32 record_depth;
U32 record_specifier(Body *x, U8 *form) {
    const U32 start = pos++;
    const U8 kind = tok[start].kind == T_UNION ? RECORD_UNION : 0;
    GnuAttributes attributes = {0};
    while (cur() == T_GNU_ATTRIBUTE && !errmsg) gnu_attributes(&attributes, GNU_RECORD);
    if (errmsg) return TY_INT;
    const int packed = (attributes.flags & GNU_PACKED) != 0;
    const U32 tag = cur() == T_ID ? pos++ : 0;
    const int definition = take('{');
    if (form) *form = tag ? SPEC_TAG : SPEC_TAGLESS_RECORD;
    const U32 parameters = parameter_tag_scope();
    if (!tag && !definition) {
        fail(tok[pos].offset, "expected record tag or definition");
        return TY_INT;
    }
    if (packed && !definition) {
        fail(tok[start].offset, "packed attribute requires a record definition");
        return TY_INT;
    }
    U32 type = NO_TYPE;
    if (tag) {
        if (definition || cur() == ';') {
            const U32 first = x ? x->tag_scope : 0;
            for (U32 i = ntags; i > first;) {
                const Tag *prior = tags + --i;
                if (prior->parameters == parameters && prior->name < tag &&
                    names(tag, prior->name)) {
                    type = prior->type;
                    break;
                }
            }
        } else
            type = tag_type(tag);
    }
    if (type == NO_TYPE) {
        if (nrecords == (hosted_language ? LIM_RECORDS : COMPACT_RECORDS) ||
            (tag && ntags == (hosted_language ? LIM_TAGS : COMPACT_TAGS))) {
            fail(tok[start].offset, "too many record types");
            return TY_INT;
        }
        type = RECORD_BASE + nrecords++;
        records[type - RECORD_BASE] = (Record){.complete_at = NO_TYPE, .flags = kind};
        if (tag) tags[ntags++] = (Tag){tag, type, parameter_range()};
    } else if (!agg(type) || (records[type - RECORD_BASE].flags & RECORD_UNION) != kind) {
        fail(tok[tag].offset, "conflicting record tag kind");
        return TY_INT;
    }
    if (!definition) return type;
    Record *record = records + type - RECORD_BASE;
    if (record->complete_at != NO_TYPE) {
        fail(tok[start].offset, "duplicate record definition");
        return TY_INT;
    }
    if (++record_depth > RECORD_DEPTH) {
        fail(tok[start].offset, "record nesting too deep");
        --record_depth;
        return TY_INT;
    }
    if (packed) record->flags |= RECORD_PACKED;
    RecordLayout layout = {.alignment = 1};
    while (cur() != '}' && cur() != T_END && !errmsg) {
        if (cur() == T_STATIC_ASSERT) {
            static_assertion(x);
            continue;
        }
        const U32 member_at = pos;
        DeclarationSpecifiers spec = {0};
        const U32 base = declaration_specifiers(x, NO_TYPE, &spec);
        if (spec.storage || spec.inline_specifier || spec.noreturn_specifier ||
            spec.thread_storage || gnu_declaration_attributes(&spec.gnu))
            fail(tok[member_at].offset, "invalid record member declaration specifier");
        if (errmsg) break;
        const int anonymous = spec.form == SPEC_TAGLESS_RECORD && cur() == ';';
        do {
            record_member(x, type, &layout, base, &spec, anonymous);
        } while (!errmsg && !anonymous && take(','));
        need(';', "expected ; after record member");
    }
    need('}', "expected } after record definition");
    --record_depth;
    if (errmsg) return TY_INT;
    if (!record->count) {
        fail(tok[start].offset, "record requires a named member");
        return TY_INT;
    }
    record->size = layout_size(&layout);
    record->alignment = layout.alignment;
    record->complete_at = pos;
    /* A pre-existing _Atomic alias must not make this definition silently
     * acquire an incorrect atomic alignment. Ordinary records need no mark. */
    if (record->flags & RECORD_ATOMIC_FORWARD) {
        if (record->flags & (RECORD_PACKED | RECORD_PACKED_MEMBER)) {
            fail(tok[start].offset, "atomic objects with packed layout are not supported");
            return TY_INT;
        }
        record->flags &= ~RECORD_ATOMIC_FORWARD;
    }
    if (record->size > 0x7fffffffffffffffULL) {
        fail(tok[start].offset, "record type exceeds the target object size");
        return TY_INT;
    }
    if (!record->flags && record->count == 2) {
        const Member *a = members + record->first - 1u, *b = members + record->last - 1u;
        if (a->type <= TY_UINT && b->type <= TY_UINT && !a->flags && !b->flags)
            record->flags |= RECORD_WORD_PAIR;
    }
    return type;
}
