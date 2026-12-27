#include "enumeration.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "symbol.h"
#include "constant.h"
#include "scope.h"
#include "name.h"
#include "declaration.h"

static int declare_parameter_enum(U32 name, U32 bits) {
    const ParameterScope *scope = parameter_scope;
    for (U32 i = scope->first_enum; i < nparameter_enums; i++)
        if (parameter_enums[i].scope == scope->range && names(parameter_enums[i].name, name)) {
            fail(tok[name].offset, "duplicate enumerator in parameter scope");
            return 0;
        }
    for (U32 i = 0; i < scope->count; i++)
        if (scope->params[i].name && names(scope->params[i].name, name)) {
            fail(tok[name].offset, "enumerator conflicts with a parameter");
            return 0;
        }
    if (nparameter_enums == LIM_FILE_ENUMERATORS) {
        fail(tok[name].offset, "too many enumerators in parameter lists");
        return 0;
    }
    const U32 range = parameter_range();
    if (!range) return 0;
    parameter_enums[nparameter_enums++] = (ParameterEnumerator){bits, (TokenIndex)name, (U16)range};
    return 1;
}
U32 enum_specifier(Body *x) {
    const U32 start = pos++;
    const U32 tag = cur() == T_ID ? pos++ : 0;
    if (!take('{')) {
        const U32 type = tag ? tag_type(tag) : NO_TYPE;
        if (!complete_enum(type))
            fail(tok[tag ? tag : start].offset, "expected a complete enum type");
        return errmsg ? TY_INT : type;
    }
    const U32 scope = x ? x->tag_scope : 0;
    const U32 parameters = parameter_tag_scope();
    U32 type = NO_TYPE;
    if (tag) {
        for (U32 i = scope; i < ntags; i++)
            if (tags[i].parameters == parameters && tags[i].name < tag &&
                names(tag, tags[i].name)) {
                fail(tok[tag].offset, "enum tag conflicts with an existing tag");
                return TY_INT;
            }
        if (ntags == (hosted_language ? LIM_TAGS : COMPACT_TAGS)) {
            fail(tok[tag].offset, "too many file-scope tags");
            return TY_INT;
        }
        if (nenum_types == LIM_ENUM_TYPES) {
            fail(tok[tag].offset, "too many live enum types");
            return TY_INT;
        }
        /* Register the tag at its declaration point. C17 permits
         * a tag-only enum specifier after the type is complete. */
        type = TY_ENUM + nenum_types;
        enum_rep[nenum_types++] = TY_VOID;
        tags[ntags++] = (Tag){tag, type, parameter_range()};
    }
    U32 previous = 0, negative = 0;
    int first = 1;
    do {
        const U32 name = need(T_ID, "expected enumerator name");
        if (errmsg) return TY_INT;
        U32 bits;
        if (take('=')) {
            const U32 expr = pos;
            U64 value;
            U32 type;
            if (!integer_constant_expression(x, &value, &type,
                                             "expected integer constant expression for enumerator"))
                return TY_INT;
            bits = (U32)value;
            if ((unsigned_integer(type) && value > 0x7fffffffu) ||
                integer_bits(bits, TY_INT) != value) {
                fail(tok[expr].offset, "enumerator value is outside int");
                return TY_INT;
            }
        } else {
            if (!first && previous == 0x7fffffffu) {
                fail(tok[name].offset, "implicit enumerator overflows int");
                return TY_INT;
            }
            bits = first ? 0 : previous + 1u;
        }
        U32 bucket = 0;
        if (parameter_scope) {
            if (!declare_parameter_enum(name, bits)) return TY_INT;
        } else if (x) {
            if (!bind_local(x, name, x->name_scope)) return TY_INT;
            const U32 index = x->vn++;
            x->v[index] = (Var){.name = name, .ty = TY_INT, .mode = VAR_ENUM, .offset = bits};
            index_local(x, index);
        } else {
            const Enumerator *existing;
            bucket = enum_slot(name, &existing);
            if (existing || alias_type(name) != NO_TYPE || findfn(name) >= 0 ||
                finddata(name) >= 0) {
                fail(tok[name].offset, "enumerator conflicts with an ordinary declaration");
                return TY_INT;
            }
            if (nenum == LIM_FILE_ENUMERATORS) {
                fail(tok[name].offset, "too many enumerators");
                return TY_INT;
            }
            enumerators[nenum] =
                (Enumerator){.bits = bits, .name = (TokenIndex)name, .bucket = (U16)bucket};
            enum_indices[bucket] = (U16)++nenum;
        }
        negative |= bits >> 31;
        previous = bits;
        first = 0;
    } while (take(',') && cur() != '}');
    need('}', "expected } after enum constants");
    if (errmsg) return TY_INT;
    /* GCC's x86-64 C17 profile uses int for a negative enumerator and
     * unsigned int otherwise. The enumerator constants always have int. */
    const U32 rep = negative ? TY_INT : TY_UINT;
    if (type == NO_TYPE) {
        if (cur() == ';') return rep; /* an anonymous list without a declarator */
        if (nenum_types == LIM_ENUM_TYPES) {
            fail(tok[start].offset, "too many live enum types");
            return TY_INT;
        }
        type = TY_ENUM + nenum_types++;
    }
    enum_rep[type - TY_ENUM] = (U8)rep;
    return type;
}
