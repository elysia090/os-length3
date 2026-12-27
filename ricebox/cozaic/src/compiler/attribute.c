#include "attribute.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "literal.h"

void merge_visibility(U8 *current, U8 visibility, U32 site) {
    if (*current && *current != visibility)
        fail(tok[site].offset, "conflicting symbol visibility");
    else
        *current = visibility;
}
static U8 visibility_value(void) {
    const U32 start = pos;
    U32 end;
    if (string_sequence(start, &end) != STRING_BYTE || end == start) {
        fail(tok[start].offset, "visibility requires a plain string literal");
        return 0;
    }
    const U32 units = string_units(start, end, STRING_BYTE);
    const char *expected = units == 7u ? "hidden" : units == 8u ? "default" : 0;
    if (expected) {
        U32 i = 0;
        for (U32 part = start; part < end; ++part) {
            const Tok *segment = tok + part;
            U32 a = segment->offset + 1u, stop = segment->offset + segment->len;
            while (a + 1u < stop) {
                U32 count;
                if (string_unit(&a, stop, STRING_BYTE, &count) != (U8)expected[i] || count != 1u)
                    goto unsupported;
                ++i;
            }
        }
        pos = end;
        return units == 7u ? VISIBILITY_HIDDEN : VISIBILITY_DEFAULT;
    }
unsupported:
    fail(tok[start].offset, "only hidden and default symbol visibility are supported");
    return 0;
}
static U8 gnu_parameter_index(void) {
    const Tok *t = tok + pos;
    if (t->kind != T_NUMBER || !digit(source[t->offset]) || !t->value || t->value > LIM_ARGS) {
        fail(t->offset, "alloc_size requires a positive parameter index");
        return 0;
    }
    ++pos;
    return (U8)t->value;
}
static void gnu_attribute(GnuAttributes *attr, enum GnuAttributeContext context) {
    const U32 site = need(T_ID, "expected GNU attribute name");
    if (errmsg) return;
    const Tok *token = tok + site;
    const U8 *name = source + token->offset;
    U32 length = token->len;
    if (length > 4u && name[0] == '_' && name[1] == '_' && name[length - 2u] == '_' &&
        name[length - 1u] == '_') {
        name += 2u;
        length -= 4u;
    }
#define ATTRIBUTE(word) (length == sizeof(word) - 1u && word_equal(name, word, length))
    if (context == GNU_RECORD) {
        if (ATTRIBUTE("packed"))
            attr->flags |= GNU_PACKED;
        else
            fail(token->offset, "unsupported GNU record attribute");
    } else if (ATTRIBUTE("visibility")) {
        need('(', "expected ( after visibility");
        if (errmsg) return;
        const U8 value = visibility_value();
        need(')', "expected ) after visibility value");
        if (errmsg) return;
        U8 previous = gnu_visibility(attr);
        merge_visibility(&previous, value, site);
        attr->flags = (attr->flags & ~GNU_VISIBILITY_MASK) | previous;
    } else if (ATTRIBUTE("noinline"))
        attr->flags |= GNU_NOINLINE;
    else if (ATTRIBUTE("returns_twice"))
        attr->flags |= GNU_RETURNS_TWICE;
    else if (ATTRIBUTE("malloc"))
        attr->flags |= GNU_MALLOC;
    else if (ATTRIBUTE("alloc_size")) {
        if (attr->size_arg) {
            fail(token->offset, "duplicate alloc_size attribute");
            return;
        }
        need('(', "expected ( after alloc_size");
        if (errmsg) return;
        attr->size_arg = gnu_parameter_index();
        if (!errmsg && take(',')) attr->count_arg = gnu_parameter_index();
        need(')', "expected ) after alloc_size");
    } else
        fail(token->offset, "unsupported GNU declaration attribute");
#undef ATTRIBUTE
}
void gnu_attributes(GnuAttributes *attr, enum GnuAttributeContext context) {
    ++pos; /* __attribute__ */
    need('(', "expected ( after __attribute__");
    need('(', "expected another ( after __attribute__");
    while (cur() != ')' && !errmsg) {
        gnu_attribute(attr, context);
        if (errmsg || !take(',')) break;
    }
    need(')', "expected ) after GNU attributes");
    need(')', "expected ) after GNU attribute list");
}
void check_gnu_function_hints(const GnuAttributes *attr, U32 type, U32 name) {
    if (!function_type(type)) {
        fail(tok[name].offset, "GNU function attributes require a function declaration");
        return;
    }
    const Signature *sig = signatures + type - SIGNATURE_BASE;
    if (((attr->flags & GNU_MALLOC) || attr->size_arg) && !pointer_type(sig->result)) {
        fail(tok[name].offset, "allocation attributes require a pointer return type");
        return;
    }
    if (attr->size_arg) {
        const U16 *params = signature_params(sig);
        if (attr->size_arg > sig->count ||
            !value_integer(unqualified(params[attr->size_arg - 1u])) ||
            (attr->count_arg && (attr->count_arg > sig->count ||
                                 !value_integer(unqualified(params[attr->count_arg - 1u])))))
            fail(tok[name].offset, "alloc_size must name integer parameters");
    }
}
