#include "declaration.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "symbol.h"
#include "constant.h"
#include "literal.h"
#include "scope.h"
#include "name.h"
#include "attribute.h"
#include "static-object.h"
#include "record.h"
#include "enumeration.h"

static int scalar_head(U32 k) {
    return k == T_INT || k == T_UNSIGNED || k == T_LONG || k == T_SIGNED || k == T_SHORT ||
           k == T_CHAR || k == T_BOOL || k == T_FLOAT || k == T_DOUBLE || k == T_COMPLEX;
}
/* Type specifiers are order independent. Only long may appear twice;
 * signedness and int can accompany the permitted width specifiers. */
static U32 type_qualifier(U32 kind) {
    return kind == T_CONST      ? QUAL_CONST
           : kind == T_VOLATILE ? QUAL_VOLATILE
           : kind == T_RESTRICT ? QUAL_RESTRICT
           : kind == T_ATOMIC   ? QUAL_ATOMIC
                                : 0;
}
static U32 take_qualifiers(void) {
    U32 qualifiers = 0, flag;
    while ((flag = type_qualifier(cur())) != 0) {
        qualifiers |= flag;
        ++pos;
    }
    return qualifiers;
}
static int take_declaration_attribute(Body *x, DeclarationSpecifiers *spec, U32 kind) {
    if (!spec || !declaration_attribute(kind)) return 0;
    if (kind == T_GNU_ATTRIBUTE) {
        gnu_attributes(&spec->gnu, GNU_DECLARATION);
        return 1;
    }
    if (kind == T_ALIGNAS) {
        spec->aligned = 1;
        alignment_specifiers(x, &spec->alignment);
        return 1;
    }
    const U32 site = pos++;
    if (kind == T_INLINE)
        spec->inline_specifier = 1;
    else if (kind == T_NORETURN)
        spec->noreturn_specifier = 1;
    else if (kind == T_THREAD_LOCAL) {
        if (spec->thread_storage) fail(tok[site].offset, "duplicate _Thread_local specifier");
        spec->thread_storage = 1;
    } else if (spec->storage)
        fail(tok[site].offset, "multiple storage-class specifiers");
    else
        spec->storage = kind;
    return 1;
}
static U32 declaration_qualifiers(Body *x, DeclarationSpecifiers *spec) {
    U32 qualifiers = 0;
    while (!errmsg) {
        const U32 kind = cur(), flag = type_qualifier(kind);
        if (kind == T_ATOMIC && tok[pos + 1u].kind == '(') break;
        if (flag) {
            qualifiers |= flag;
            ++pos;
        } else if (!take_declaration_attribute(x, spec, kind))
            break;
    }
    return qualifiers;
}
static U32 scalar_type(Body *x, U32 *qualified, DeclarationSpecifiers *attributes) {
    enum {
        SPEC_INT = 1,
        SPEC_SHORT = 2,
        SPEC_CHAR = 4,
        SPEC_BOOL = 8,
        SPEC_SIGNED = 16,
        SPEC_UNSIGNED = 32,
        SPEC_FLOAT = 64,
        SPEC_DOUBLE = 128,
        SPEC_COMPLEX = 256
    };
    const U32 start = pos;
    const U32 next = tok[start + 1u].kind;
    if (!scalar_head(next) && !type_qualifier(next) &&
        (!attributes || !declaration_attribute(next))) {
        const U32 k = tok[pos++].kind;
        switch (k) {
        case T_INT:
        case T_SIGNED: return TY_INT;
        case T_UNSIGNED: return TY_UINT;
        case T_LONG: return TY_LONG;
        case T_CHAR: return TY_CHAR;
        case T_SHORT: return TY_S16;
        case T_FLOAT: return TY_FLOAT;
        case T_DOUBLE: return TY_DOUBLE;
        case T_COMPLEX:
            fail(tok[start].offset, "_Complex requires a real floating type");
            return TY_INT;
        default: return TY_BOOL; /* scalar_head bounds this call. */
        }
    }
    U32 spec = 0, longs = 0;
    while (!errmsg) {
        const U32 site = pos, k = cur(), flag = type_qualifier(k);
        if (flag) {
            *qualified |= flag;
            ++pos;
            continue;
        }
        if (!scalar_head(k)) {
            if (take_declaration_attribute(x, attributes, k)) continue;
            break;
        }
        ++pos;
        if (k == T_LONG && ++longs <= 2) continue;
        const U32 bit = k == T_INT        ? SPEC_INT
                        : k == T_SHORT    ? SPEC_SHORT
                        : k == T_CHAR     ? SPEC_CHAR
                        : k == T_BOOL     ? SPEC_BOOL
                        : k == T_SIGNED   ? SPEC_SIGNED
                        : k == T_UNSIGNED ? SPEC_UNSIGNED
                        : k == T_FLOAT    ? SPEC_FLOAT
                        : k == T_DOUBLE   ? SPEC_DOUBLE
                        : k == T_COMPLEX  ? SPEC_COMPLEX
                                          : 0;
        if (!bit || (spec & bit)) {
            fail(tok[site].offset, "repeated integer type specifier");
            return TY_INT;
        }
        spec |= bit;
    }
    const U32 domain = (spec & SPEC_COMPLEX) ? TY_FLOAT_COMPLEX - TY_FLOAT : 0u;
    if (domain) complex_values = 1;
    spec &= ~SPEC_COMPLEX;
    if (spec == SPEC_FLOAT && !longs) return TY_FLOAT + domain;
    if (spec == SPEC_DOUBLE && longs < 2) return (longs ? TY_LDOUBLE : TY_DOUBLE) + domain;
    const U32 sign = spec & (SPEC_SIGNED | SPEC_UNSIGNED);
    const U32 uns = (spec & SPEC_UNSIGNED) != 0;
    const U32 width = spec & (SPEC_SHORT | SPEC_CHAR | SPEC_BOOL);
    if (!domain && !(spec & (SPEC_FLOAT | SPEC_DOUBLE)) && sign != (SPEC_SIGNED | SPEC_UNSIGNED)) {
        if (width == SPEC_BOOL && !longs && spec == SPEC_BOOL) return TY_BOOL;
        if (width == SPEC_CHAR && !longs && !(spec & SPEC_INT)) return sign ? TY_S8 + uns : TY_CHAR;
        if (width == SPEC_SHORT && !longs) return TY_S16 + uns;
        if (!width) return (longs == 2 ? TY_LLONG : longs ? TY_LONG : TY_INT) + uns;
    }
    fail(tok[start].offset, "invalid combination of integer type specifiers");
    return TY_INT;
}
static const char narrow_main[] = "narrow integer types are outside the main entry-point subset";
const char narrow_visible[] = "narrow integer transport requires a visible function declaration";
/* The platform va_list is an array of one cursor record. Keep the record
 * private and intern the ordinary array and pointer identities on demand. */
static U32 va_list_type(void) {
    if (!va_record) {
        if (nrecords == (hosted_language ? LIM_RECORDS : COMPACT_RECORDS)) {
            fail(tok[pos].offset, "too many record types");
            return TY_INT;
        }
        va_record = RECORD_BASE + nrecords;
        records[nrecords++] = (Record){.size = 24, .alignment = 8};
    }
    return derived_type_id(va_record, 1);
}
U32 type_hint(Body *x) {
    const U32 k = cur();
    if (k == T_ID) return visible_alias(x, pos);
    if (scalar_head(k) || type_qualifier(k) || k == T_VOID || k == T_STRUCT || k == T_UNION ||
        k == T_ENUM || k == T_VA_LIST)
        return TYPE_KEYWORD;
    return NO_TYPE;
}
U32 declaration_specifiers(Body *x, U32 hint, DeclarationSpecifiers *spec) {
    const U32 start = pos, head = cur();
    if (head == T_INT || head == T_UNSIGNED) {
        const U32 next = tok[pos + 1u].kind;
        if (next == T_ID || next == ')' || next == ',' || next == '*' || next == '[' ||
            next == '(') {
            ++pos;
            return head == T_INT ? TY_INT : TY_UINT;
        }
    }
    U32 qualifiers = declaration_qualifiers(x, spec);
    U32 type = pos != start || hint == NO_TYPE ? type_hint(x) : hint;
    if (type == TYPE_KEYWORD) {
        const U32 k = cur();
        if (scalar_head(k))
            type = scalar_type(x, &qualifiers, spec);
        else if (take(T_ATOMIC)) {
            need('(', "expected ( after _Atomic");
            type = type_name(x, NO_TYPE);
            need(')', "expected ) after atomic type");
            if (type & QUALIFIERS)
                fail(tok[start].offset, "_Atomic type specifier requires an unqualified type");
            qualifiers |= QUAL_ATOMIC;
        } else if (take(T_VOID))
            type = TY_VOID;
        else if (take(T_VA_LIST))
            type = va_list_type();
        else if (k == T_ENUM) {
            if (spec) spec->form = SPEC_TAG;
            type = enum_specifier(x);
        } else if (k == T_STRUCT || k == T_UNION)
            type = record_specifier(x, spec ? &spec->form : 0);
    } else if (type != NO_TYPE)
        ++pos;
    if (type == NO_TYPE || type == TYPE_KEYWORD) {
        fail(tok[pos].offset, "expected int, unsigned int, or declared type name");
        return TY_INT;
    }
    qualifiers |= declaration_qualifiers(x, spec);
    if (qualifiers & QUAL_ATOMIC) {
        const U32 plain = unqualified(type);
        if (plain == TY_VOID || array_type(plain) || function_type(plain))
            fail(tok[start].offset, "_Atomic requires a non-array object type");
        if (agg(plain)) {
            Record *record = records + plain - RECORD_BASE;
            if (record->flags & (RECORD_PACKED | RECORD_PACKED_MEMBER))
                fail(tok[start].offset, "atomic objects with packed layout are not supported");
            else if (record->complete_at == NO_TYPE)
                record->flags |= RECORD_ATOMIC_FORWARD;
        }
    }
    return qualify(type, qualifiers & ~QUAL_RESTRICT) | (qualifiers & QUAL_RESTRICT);
}
enum { DECL_POINTER, DECL_ARRAY, DECL_FUNCTION, DECL_IDENTIFIER_FUNCTION };
enum { DECL_ARRAY_STATIC = 1u };
typedef struct {
    U64 extent;
    U16 kind, detail, qualifiers, count;
} DeclPart;
ParameterScope *parameter_scope;
U32 parameter_range(void) {
    if (!parameter_scope) return 0;
    if (!parameter_scope->range) {
        if (nparameter_ranges + 1u == PARAMETER_RANGES) {
            fail(tok[pos].offset, "too many parameter type scopes");
            return 0;
        }
        parameter_scope->range = ++nparameter_ranges;
        parameter_ranges[nparameter_ranges] =
            (ParameterRange){(TokenIndex)parameter_scope->begin, (TokenIndex)LIM_TOKENS};
    }
    return parameter_scope->range;
}
ParameterEnumerator parameter_enums[LIM_FILE_ENUMERATORS];
U32 nparameter_enums;
int parameter_enum_value(U32 use, U32 *bits) {
    for (U32 i = nparameter_enums; i;) {
        const ParameterEnumerator *entry = parameter_enums + --i;
        if (entry->name < use && in_parameter_scope(entry->scope, use) && names(entry->name, use)) {
            if (bits) *bits = entry->bits;
            return 1;
        }
    }
    return 0;
}
static DeclPart decl_parts[DECL_CAP];
static DeclParameter decl_parameters[DECL_PARAM_CAP];
static U32 ndecl_parts, ndecl_parameters, decl_depth;
static void declarator_part(DeclPart part) {
    if (ndecl_parts == DECL_CAP)
        fail(tok[pos].offset, "declarator is too complex");
    else
        decl_parts[ndecl_parts++] = part;
}
static U32 parameter_type(Body *x, DeclarationSpecifiers *spec) {
    const U32 base = declaration_specifiers(x, NO_TYPE, spec);
    if ((spec->storage && spec->storage != T_REGISTER) || spec->aligned || spec->inline_specifier ||
        spec->noreturn_specifier || spec->thread_storage || gnu_declaration_attributes(&spec->gnu))
        fail(tok[pos].offset, "invalid parameter declaration specifier");
    return base;
}
static DeclParameter parameter_declarator(Body *x, U32 base, int register_object) {
    U32 name = 0;
    U32 type = declarator(x, base, DECL_PARAMETER, &name, 0);
    if (unqualified(type) == TY_VOID)
        fail(tok[pos].offset, "parameter requires an object type");
    else if (function_type(unqualified(type)))
        type = pointer_to(type);
    else if (array_type(unqualified(type)))
        type = pointer_to(pointed_type(unqualified(type)));
    return (DeclParameter){type, name, register_object};
}
static void declarator_parameters(Body *x) {
    ParameterScope scope;
    scope.outer = parameter_scope;
    scope.count = 0;
    scope.begin = pos;
    scope.first_enum = nparameter_enums;
    scope.range = 0;
    parameter_scope = &scope;
    const int identifiers = cur() == T_ID && visible_alias(x, pos) == NO_TYPE;
    U32 style = cur() == ')' ? SIG_UNPROTOTYPED : SIG_PROTOTYPE;
    if (cur() == T_VOID && tok[pos + 1].kind == ')')
        ++pos;
    else if (style == SIG_PROTOTYPE)
        do {
            if (!identifiers && scope.count && take(T_ELLIPSIS)) {
                style = SIG_VARIADIC;
                break;
            }
            if (scope.count == LIM_ARGS) {
                fail(tok[pos].offset, "too many parameters");
                break;
            }
            DeclParameter param;
            if (identifiers) {
                if (cur() != T_ID) {
                    fail(tok[pos].offset, "expected parameter identifier");
                    break;
                }
                param = (DeclParameter){.name = pos++, .type = NO_TYPE};
            } else {
                DeclarationSpecifiers spec = {0};
                const U32 base = parameter_type(x, &spec);
                param = parameter_declarator(x, base, spec.storage == T_REGISTER);
            }
            const U32 name = param.name;
            for (U32 i = 0; !errmsg && name && i < scope.count; i++)
                if (scope.params[i].name && names(name, scope.params[i].name))
                    fail(tok[name].offset, "duplicate parameter name");
            scope.params[scope.count++] = param;
        } while (!errmsg && take(','));
    parameter_scope = scope.outer;
    need(')', "expected closing parenthesis");
    if (scope.range) parameter_ranges[scope.range].end = (TokenIndex)pos;
    if (errmsg) return;
    const U32 count = scope.count;
    if (count > DECL_PARAM_CAP - ndecl_parameters) {
        fail(tok[pos].offset, "too many parameters in declarator");
        return;
    }
    U32 first = ndecl_parameters;
    for (U32 i = 0; i < count; i++) decl_parameters[ndecl_parameters++] = scope.params[i];
    declarator_part((DeclPart){.kind = identifiers ? DECL_IDENTIFIER_FUNCTION : DECL_FUNCTION,
                               .detail = (U16)first,
                               .extent = ((U64)scope.begin << 16) | scope.range,
                               .count = (U16)count,
                               .qualifiers = (U16)style});
}
static void declarator_shape(Body *x, enum NameRequirement requirement, U32 *name) {
    if (errmsg) return;
    if (++decl_depth > DECLARATOR_DEPTH) {
        fail(tok[pos].offset, "declarator nesting too deep");
        --decl_depth;
        return;
    }
    if (take('*')) {
        U32 qualifiers = take_qualifiers();
        declarator_shape(x, requirement, name);
        if (!errmsg)
            declarator_part((DeclPart){.kind = DECL_POINTER, .qualifiers = (U16)qualifiers});
        --decl_depth;
        return;
    }
    const U32 next = cur() == '(' ? tok[pos + 1].kind : T_END;
    /* A bracket can start a grouped abstract declarator, not a parameter declaration. */
    if (next == '*' || next == '(' || (next == '[' && requirement != DECL_NEEDS_NAME) ||
        (next == T_ID && requirement != DECL_ABSTRACT &&
         (requirement == DECL_NEEDS_NAME || visible_alias(x, pos + 1) == NO_TYPE))) {
        ++pos;
        declarator_shape(x, requirement, name);
        need(')', "expected ) after nested declarator");
    } else if (requirement != DECL_ABSTRACT && cur() == T_ID)
        *name = pos++;
    else if (requirement == DECL_NEEDS_NAME)
        fail(tok[pos].offset, "expected declaration name");
    while (!errmsg) {
        if (take('('))
            declarator_parameters(x);
        else if (take('[')) {
            const U32 site = pos;
            U32 qualifiers = take_qualifiers();
            if (take(T_STATIC)) qualifiers |= DECL_ARRAY_STATIC | take_qualifiers();
            U64 extent = ARRAY_UNSIZED;
            U32 bound = 0;
            if (cur() == '*' && tok[pos + 1u].kind == ']') {
                if (!parameter_scope || capture_parameters) {
                    fail(tok[site].offset, "[*] requires function prototype scope");
                    break;
                }
                ++pos;
                extent = ARRAY_PROTOTYPE;
                ++nprototype_extents;
            } else if (cur() != ']') {
                if (!array_bound(x, &extent, &bound)) break;
                if (!extent)
                    fail(tok[site].offset, "zero-length arrays are not supported");
                else if (extent > 0x7fffffffffffffffULL && extent != ARRAY_PROTOTYPE)
                    fail(tok[site].offset, "array type exceeds the target object size");
            } else if (qualifiers & DECL_ARRAY_STATIC)
                fail(tok[site].offset, "static array parameter requires a bound");
            need(']', "expected ] after array length");
            if (!errmsg)
                declarator_part((DeclPart){.kind = DECL_ARRAY,
                                           .extent = extent,
                                           .detail = (U16)bound,
                                           .qualifiers = (U16)qualifiers});
        } else
            break;
    }
    --decl_depth;
}
U32 declarator(Body *x, U32 base, enum NameRequirement requirement, U32 *name,
               DeclFormals *formals) {
    const U32 k = cur();
    /* A plain name or an omitted formal has no declarator operations.
     * Skip the scratch stack for the common scalar declaration. */
    if (!(base & QUAL_RESTRICT)) {
        if (k == T_ID && requirement != DECL_ABSTRACT && tok[pos + 1].kind != '(' &&
            tok[pos + 1].kind != '[') {
            *name = pos++;
            return base;
        }
        if (requirement != DECL_NEEDS_NAME && (k == ',' || k == ')')) {
            *name = 0;
            return base;
        }
    }
    const U32 part_start = ndecl_parts, param_start = ndecl_parameters;
    *name = 0;
    declarator_shape(x, requirement, name);
    if (!errmsg && (base & QUAL_RESTRICT)) {
        const U32 plain = unqualified(base);
        if (!pointer_type(plain))
            fail(tok[pos].offset, "restrict requires a pointer type");
        else if (function_type(unqualified(pointed_type(plain))))
            fail(tok[pos].offset, "restrict requires a pointer to an object");
    }
    U32 type = base;
    for (U32 i = ndecl_parts; i > part_start && !errmsg;) {
        const DeclPart *part = decl_parts + --i;
        const U32 plain = unqualified(type);
        if (part->kind == DECL_POINTER) {
            if ((part->qualifiers & QUAL_RESTRICT) && function_type(plain))
                fail(tok[pos].offset, "restrict requires a pointer to an object");
            type = pointer_to(type) | part->qualifiers;
        } else if (part->kind == DECL_ARRAY) {
            const int adjusts = requirement == DECL_PARAMETER && i == part_start;
            if (part->qualifiers && !adjusts) {
                fail(tok[pos].offset, "array qualifiers require the outer parameter bound");
                break;
            }
            if (plain == TY_VOID || function_type(plain) ||
                (enum_type(plain) && !complete_enum(plain)) ||
                (agg(plain) && (!complete_record(plain, pos) ||
                                (records[plain - RECORD_BASE].flags & RECORD_FLEXIBLE))) ||
                (array_type(plain) && array_extent(plain) == ARRAY_UNSIZED)) {
                fail(tok[pos].offset, "array element must have a complete object type");
                break;
            }
            if (adjusts) {
                if (part->detail)
                    (void)variable_array_type(x, type, part->extent, part->detail, pos);
                type = pointer_to(type) | (part->qualifiers & QUALIFIERS);
            } else if (part->extent != ARRAY_UNSIZED &&
                       (part->extent == ARRAY_PROTOTYPE || runtime_array(plain))) {
                type = variable_array_type(x, type, part->extent, part->detail, pos);
            } else {
                if (part->extent != ARRAY_UNSIZED &&
                    part->extent > 0x7fffffffffffffffULL / object_size(type)) {
                    fail(tok[pos].offset, "array type exceeds the target object size");
                    break;
                }
                type = derived_type_id(type, part->extent);
            }
        } else {
            if (array_type(plain) || function_type(plain)) {
                fail(tok[pos].offset, "function cannot return an array or function");
                break;
            }
            if (formals && i == part_start) {
                formals->scope = (U16)part->extent;
                formals->begin = (U32)(part->extent >> 16);
            }
            if (part->kind == DECL_IDENTIFIER_FUNCTION) {
                if (!formals || i != part_start) {
                    fail(tok[pos].offset, "identifier lists require a function definition");
                    break;
                }
                formals->identifiers = part->count;
                for (U32 j = 0; j < part->count; j++)
                    formals->params[j] = decl_parameters[part->detail + j];
                type = signature_type(plain, 0, 0, SIG_UNPROTOTYPED);
                continue;
            }
            U32 params[part->count ? part->count : 1u];
            for (U32 j = 0; j < part->count; j++) {
                const DeclParameter *p = decl_parameters + part->detail + j;
                if (formals && i == part_start) formals->params[j] = *p;
                params[j] = unqualified(p->type);
            }
            type = signature_type(plain, params, part->count, part->qualifiers);
        }
    }
    ndecl_parts = part_start;
    ndecl_parameters = param_start;
    return type;
}
void alignment_specifiers(Body *x, U32 *alignment) {
    while (take(T_ALIGNAS) && !errmsg) {
        const U32 site = pos - 1u;
        need('(', "expected ( after _Alignas");
        const U32 hint = type_hint(x);
        U64 bound;
        if (hint == NO_TYPE) {
            if (!integer_constant_expression(x, &bound, 0, "expected constant alignment")) return;
        } else {
            const U32 type = unqualified(type_name(x, hint));
            if (type == TY_VOID || function_type(type) ||
                (agg(type) && !complete_record(type, site)) ||
                (array_type(type) && array_extent(type) == ARRAY_UNSIZED)) {
                fail(tok[site].offset, "alignment requires a complete object type");
                return;
            }
            bound = object_alignment(type);
        }
        need(')', "expected ) after alignment");
        if (bound > 32768u || (bound && (bound & (bound - 1u)))) {
            fail(tok[site].offset, "unsupported alignment");
            return;
        }
        if (bound > *alignment) *alignment = (U32)bound;
    }
}
int validate_alignment(U32 type, U32 requested, U32 site) {
    if (requested && requested < object_alignment(type)) {
        fail(tok[site].offset, "alignment would weaken the object type");
        return 0;
    }
    return 1;
}
static void data_decl(U32 name, U32 qualified, U32 alignment, int ext, int local, U8 thread,
                      U8 visibility, U32 *nlocal) {
    const U32 ty = unqualified(qualified), qualifiers = qualified & QUALIFIERS;
    if (variably_modified(ty)) {
        fail(tok[name].offset, "file scope requires a fixed object type");
        return;
    }
    if (agg(ty) && !complete_record(ty, name) && (local || cur() == '=')) {
        fail(tok[name].offset, "definition requires a complete record type");
        return;
    }
    if (alias_type(name) != NO_TYPE) {
        fail(tok[name].offset, "typedef conflicts with an ordinary declaration");
        return;
    }
    if (enum_value(name, 0)) {
        fail(tok[name].offset, "enumerator conflicts with an ordinary declaration");
        return;
    }
    if (!(value_integer(ty) || floating_or_complex(ty) || pointer_type(ty) || array_type(ty) ||
          agg(ty)) ||
        findfn(name) >= 0) {
        fail(tok[name].offset, "global data requires a supported object type");
        return;
    }
    int prior = finddata(name);
    if (prior < 0) {
        if (nd >= data_limit) {
            fail(tok[name].offset, "too many global data symbols");
            return;
        }
        prior = (int)nd++;
        index_symbol(&data_names, (U32)prior, name);
        data[prior] = (Data){.name = name,
                             .ty = ty,
                             .qualifiers = qualifiers,
                             .payload = NO_TYPE,
                             .defined = local ? DATA_LOCAL_ZERO : DATA_DECLARED,
                             .thread_storage = thread};
        *nlocal += (U32)local;
    }
    Data *d = data + prior;
    if (local != local_data(d) && !(ext && local_data(d))) {
        fail(tok[name].offset, "conflicting scalar data linkage");
        return;
    }
    if (!compatible_type(d->ty, ty) || d->qualifiers != qualifiers || d->thread_storage != thread) {
        fail(tok[name].offset, "conflicting scalar data type");
        return;
    }
    if (visibility) {
        if (local_data(d)) {
            fail(tok[name].offset, "visibility requires external linkage");
            return;
        }
        U8 previous = d->visibility;
        merge_visibility(&previous, visibility, name);
        d->visibility = previous;
        if (errmsg) return;
    }
    if (d->ty != ty) complete_data_type(d, composite_type(d->ty, ty), name);
    if (alignment) {
        if ((d->alignment && d->alignment != alignment) ||
            !validate_alignment(ty, alignment, name)) {
            fail(tok[name].offset, "conflicting object alignment");
            return;
        }
        d->alignment = (U16)alignment;
    }
    if (cur() == ';' || cur() == ',') {
        if (!ext && d->defined == DATA_DECLARED) d->defined = DATA_TENTATIVE;
        return;
    }
    if (d->defined == DATA_DEFINED || d->defined == DATA_LOCAL_VALUE) {
        fail(tok[name].offset, "duplicate scalar data definition");
        return;
    }
    need('=', "expected integer data initializer");
    if (errmsg) return;
    if (value_integer(ty) && ty != TY_BOOL && cur() != '{') {
        d->value = file_integer_initializer(ty);
    } else
        static_initializer(0, d);
    if (cur() != ',' && cur() != ';') {
        fail(tok[pos].offset, "expected , or ; after scalar data");
        return;
    }
    d->defined = local_data(d) ? DATA_LOCAL_VALUE : DATA_DEFINED;
}
static void bind_alias(U32 name, U32 ty) {
    const U32 old = alias_type(name);
    if (old != NO_TYPE) {
        if (!compatible_type(old, ty)) fail(tok[name].offset, "conflicting typedef types");
        return;
    }
    if (findfn(name) >= 0 || finddata(name) >= 0 || enum_value(name, 0)) {
        fail(tok[name].offset, "typedef conflicts with an ordinary declaration");
        return;
    }
    if (naliases == LIM_TYPE_ALIASES) {
        fail(tok[name].offset, "too many typedef names");
        return;
    }
    index_symbol(&alias_names, naliases, name);
    aliases[naliases++] = (TypeAlias){name, ty};
}
static void declare_typedef(U32 base) {
    do {
        U32 name;
        const U32 ty = declarator(0, base, DECL_NEEDS_NAME, &name, 0);
        if (errmsg) return;
        bind_alias(name, ty);
    } while (!errmsg && take(','));
    need(';', "expected ; after typedef");
}
/* Resolve declarations in source order so an array bound can use an
 * earlier declaration, even when argument order is different. */
void identifier_parameters(Body *x, DeclFormals *formals_out) {
    ParameterScope scope;
    scope.outer = parameter_scope;
    scope.count = 0;
    scope.begin = formals_out->begin;
    scope.first_enum = nparameter_enums;
    scope.range = formals_out->scope;
    if (scope.range) parameter_ranges[scope.range].end = (TokenIndex)LIM_TOKENS;
    parameter_scope = &scope;
    while (cur() != '{' && !errmsg) {
        DeclarationSpecifiers spec = {0};
        const U32 base = parameter_type(x, &spec);
        do {
            const DeclParameter param = parameter_declarator(x, base, spec.storage == T_REGISTER);
            if (errmsg) break;
            U32 i = 0;
            while (param.name && i < formals_out->identifiers &&
                   !names(formals_out->params[i].name, param.name))
                ++i;
            if (!param.name || i == formals_out->identifiers) {
                fail(tok[param.name ? param.name : pos].offset,
                     "declaration does not name an identifier-list parameter");
                break;
            }
            if (formals_out->params[i].type != NO_TYPE) {
                fail(tok[param.name].offset, "duplicate parameter declaration");
                break;
            }
            formals_out->params[i] = param;
            scope.params[scope.count++] = param;
        } while (!errmsg && take(','));
        need(';', "expected ; after parameter declaration");
    }
    parameter_scope = scope.outer;
    formals_out->scope = scope.range;
    if (scope.range) parameter_ranges[scope.range].end = (TokenIndex)pos;
    for (U32 i = 0; i < formals_out->identifiers && !errmsg; i++)
        if (formals_out->params[i].type == NO_TYPE)
            fail(tok[formals_out->params[i].name].offset,
                 "identifier-list parameter needs a declaration");
}
int function_symbol(U32 name, U32 type, int internal, int file_scope) {
    const Signature *sig = signatures + type - SIGNATURE_BASE;
    if (finddata(name) >= 0) {
        fail(tok[name].offset, "invalid or conflicting function declaration");
        return -1;
    }
    int i = findfn(name);
    if (i < 0) {
        if (nf == function_limit) {
            fail(tok[name].offset, "too many functions");
            return -1;
        }
        i = (int)nf++;
        fn[i] = (Fn){.name = name, .ty = sig->result, .signature = type, .internal = internal};
        index_symbol(&function_names, (U32)i, name);
    } else if ((internal && !fn[i].internal) || !compatible_type(fn[i].signature, type) ||
               (fn[i].entry_signature && sig->style != SIG_UNPROTOTYPED &&
                !compatible_type(fn[i].entry_signature, type))) {
        const Signature *old = signatures + fn[i].signature - SIGNATURE_BASE;
        const char *reason = !compatible_type(old->result, sig->result) ||
                                     old->count != sig->count || internal != fn[i].internal
                                 ? "conflicting function declaration"
                                 : "conflicting parameter type";
        fail(tok[name].offset, reason);
        return -1;
    }
    Fn *f = fn + i;
    if (!file_scope) return i;
    if (sig->style != SIG_UNPROTOTYPED) {
        if (f->definition && f->nparam != sig->count) {
            fail(tok[name].offset, "conflicting function declaration");
            return -1;
        }
        if (!f->first_prototype || f->first_prototype > name) f->first_prototype = name;
        if (f->signature != type) f->signature = composite_type(f->signature, type);
    } else if (!f->unprototyped)
        f->unprototyped = type;
    if (!f->first_file_decl) f->first_file_decl = name;
    return i;
}
/* C headers need not mark these, so compilers know them by name. */
static int returns_twice_by_name(U32 name) {
    static const char *const names[] = {"setjmp",      "_setjmp", "sigsetjmp",
                                        "__sigsetjmp", "vfork",   "getcontext"};
    for (U32 i = 0; i < sizeof names / sizeof *names; i++) {
        U32 length = 0;
        while (names[i][length]) ++length;
        if (tok[name].len == length && word_equal(source + tok[name].offset, names[i], length))
            return 1;
    }
    return 0;
}
static void function_decl(U32 name, U32 type, const DeclFormals *parameters, int local, U32 *nlocal,
                          U32 declarator_at, U32 result_base, int inlined, int external,
                          U8 visibility) {
    const Signature *sig = signatures + type - SIGNATURE_BASE;
    const DeclParameter *params = parameters->params;
    const U32 ty = sig->result, n = parameters->identifiers ? parameters->identifiers : sig->count;
    U32 entry = 0;
    if (parameters->identifiers) {
        U32 promoted[LIM_ARGS];
        for (U32 i = 0; i < n; i++)
            promoted[i] = default_argument_type(unqualified(params[i].type));
        entry = signature_type(ty, promoted, n, SIG_PROTOTYPE);
        if (errmsg) return;
    }
    if (alias_type(name) != NO_TYPE || enum_value(name, 0)) {
        fail(tok[name].offset, "invalid or conflicting function declaration");
        return;
    }
    if (main_name(name)) {
        const U16 *types =
            signature_params(parameters->identifiers ? signatures + entry - SIGNATURE_BASE : sig);
        if (local) {
            fail(tok[name].offset, "static inline main is outside subset");
            return;
        }
        if (narrow_integer(ty)) {
            fail(tok[name].offset, narrow_main);
            return;
        }
        if (ty != TY_INT) {
            fail(tok[name].offset, "main requires an int return type");
            return;
        }
        for (U32 i = 0; i < n; i++) {
            const U32 formal = parameters->identifiers ? unqualified(params[i].type) : types[i];
            if (narrow_integer(formal)) {
                fail(tok[name].offset, narrow_main);
                return;
            }
            if (pointer_type(formal) &&
                !(i == 1 && n == 2 && types[0] == TY_INT && pointer_type(pointed_type(formal)) &&
                  pointed_type(pointed_type(formal)) == TY_CHAR)) {
                fail(tok[name].offset, "main supports char ** as its second parameter");
                return;
            }
        }
    }
    const int index = function_symbol(name, type, local, 1);
    if (index < 0) return;
    Fn *f = fn + index;
    if (visibility) {
        if (f->internal) {
            fail(tok[name].offset, "visibility requires external linkage");
            return;
        }
        U8 previous = f->visibility;
        merge_visibility(&previous, visibility, name);
        f->visibility = previous;
        if (errmsg) return;
    }
    if (inlined) f->inline_declared = 1;
    if (!inlined || external) f->external_definition = 1;
    if (cur() == ';' || cur() == ',') return;
    if (f->definition) {
        fail(tok[name].offset, "duplicate function definition");
        return;
    }
    if (cur() != '{') {
        fail(tok[pos].offset, "expected function body");
        return;
    }
    if (agg(ty) && !complete_record(ty, name)) {
        fail(tok[name].offset, "definition requires a complete result type");
        return;
    }
    if (sig->style == SIG_UNPROTOTYPED &&
        (entry ? (signatures[f->signature - SIGNATURE_BASE].style != SIG_UNPROTOTYPED &&
                  !compatible_type(entry, f->signature))
               : signatures[f->signature - SIGNATURE_BASE].count != 0)) {
        fail(tok[name].offset, "conflicting function declaration");
        return;
    }
    f->nparam = n;
    f->first_param = nformals;
    if (n > sizeof formals / sizeof *formals - nformals) {
        fail(tok[name].offset, "too many function formals");
        return;
    }
    for (U32 i = 0; i < n; i++) {
        if (!params[i].name) {
            fail(tok[pos].offset, "parameter of a definition needs a name");
            return;
        }
        const U32 param = unqualified(params[i].type);
        if (agg(param) && !complete_record(param, params[i].name)) {
            fail(tok[params[i].name].offset, "definition requires a complete argument type");
            return;
        }
        formals[nformals++] = (Formal){(TokenIndex)params[i].name, (U16)params[i].type,
                                       (U8)params[i].register_object};
    }
    f->declarator_at = declarator_at;
    f->result_base = result_base;
    f->entry_signature = (U16)entry;
    f->formal_scope = (U16)parameters->scope;
    f->definition = f->internal ? FN_LOCAL_DEF : FN_PUBLIC_DEF;
    f->begin = pos++;
    *nlocal += (U32)f->internal;
    /* This pass only finds the matching brace. Braces in initializers
     * and type declarations do not consume statement nesting. */
    U32 depth = 1;
    for (U32 next = pos;; ++next) {
        const U32 k = tok[next].kind;
        if (k == '}') {
            if (!--depth) {
                f->end = pos = next + 1u;
                if (f->formal_scope) parameter_ranges[f->formal_scope].end = (TokenIndex)pos;
                return;
            }
        } else if (k == '{')
            ++depth;
        else if (k == T_END) {
            f->end = pos = next;
            fail(tok[next].offset, "unclosed function body");
            return;
        }
    }
}
U32 declarations(void) {
    U32 nlocal = 0;
    /* An index is live only while its type row points to that bucket.
     * Reset the dense counts, as for the enumerator table. */
    nderived = nsignatures = nsignature_parameters = ndecl_parts = ndecl_parameters = decl_depth =
        nformals = 0;
    reset_static_initializers();
    if (data_names.count >= NAME_INDEX_MIN) HOST_FILL(recent_data, 0, sizeof recent_data);
    function_names.count = data_names.count = alias_names.count = 0;
    function_names.bucket_mask = function_limit == ORDINARY_FN ? 2u * ORDINARY_FN - 1u : 1023u;
    data_names.bucket_mask = 2u * ORDINARY_DATA - 1u;
    alias_names.bucket_mask = NAME_BUCKETS - 1u;
    nruntime_extents = nprototype_extents = 0;
    capture_parameters = 0;
    pos = nf = nd = nblock_static = naliases = nenum = nparameter_enums = nparameter_ranges =
        ntags = nenum_types = ndata_type_changes = nrecords = nmembers = va_record = 0;
    while (cur() != T_END && !errmsg) {
        if (cur() == T_STATIC_ASSERT) {
            static_assertion(0);
            continue;
        }
        const U32 start = pos;
        DeclarationSpecifiers spec = {0};
        const U32 base = declaration_specifiers(0, NO_TYPE, &spec);
        if (errmsg) break;
        if (spec.storage == T_TYPEDEF) {
            if (gnu_function_hints(&spec.gnu)) {
                fail(tok[start].offset, "GNU function attributes require a function declaration");
                break;
            }
            if (spec.aligned || spec.inline_specifier || spec.noreturn_specifier ||
                spec.thread_storage || gnu_visibility(&spec.gnu))
                fail(tok[start].offset, "invalid typedef declaration specifier");
            else
                declare_typedef(base);
            continue;
        }
        if (spec.storage == T_AUTO || spec.storage == T_REGISTER) {
            fail(tok[start].offset, "invalid file-scope storage class");
            break;
        }
        const int local = spec.storage == T_STATIC, ext = spec.storage == T_EXTERN;
        if (spec.form != SPEC_OTHER && take(';')) {
            if (gnu_visibility(&spec.gnu))
                fail(tok[start].offset,
                     "visibility requires a file-scope object or function declaration");
            if (gnu_function_hints(&spec.gnu))
                fail(tok[start].offset, "GNU function attributes require a function declaration");
            if (spec.thread_storage)
                fail(tok[start].offset, "_Thread_local requires an object declaration");
            if (spec.noreturn_specifier)
                fail(tok[start].offset, "_Noreturn requires a function declaration");
            continue;
        }
        int definition = 0;
        do {
            DeclFormals params;
            params.identifiers = params.scope = params.begin = 0;
            U32 name;
            const U32 head = pos, prior = nprototype_extents;
            const U32 qualified = declarator(0, base, DECL_NEEDS_NAME, &name, &params);
            const U32 ty = unqualified(qualified);
            GnuAttributes attributes = spec.gnu;
            while (cur() == T_GNU_ATTRIBUTE && !errmsg)
                gnu_attributes(&attributes, GNU_DECLARATION);
            if (errmsg) break;
            if (gnu_function_hints(&attributes)) check_gnu_function_hints(&attributes, ty, name);
            if (errmsg) break;
            const U8 visibility = gnu_visibility(&attributes);
            if (function_type(ty)) {
                if (spec.aligned) {
                    fail(tok[name].offset, "alignment requires an object");
                    break;
                }
                if (spec.thread_storage) {
                    fail(tok[name].offset, "_Thread_local requires an object declaration");
                    break;
                }
                if (params.identifiers) {
                    if (cur() == ';' || cur() == ',') {
                        fail(tok[pos].offset, "identifier lists require a function definition");
                        break;
                    }
                    identifier_parameters(0, &params);
                }
                if (errmsg) break;
                definition = cur() == '{';
                if (definition && ty == unqualified(base)) {
                    fail(tok[name].offset, "function definition requires a function declarator");
                    break;
                }
                function_decl(name, ty, &params, local, &nlocal,
                              nprototype_extents == prior ? 0 : head, base, spec.inline_specifier,
                              ext, visibility);
                const int index = errmsg ? -1 : findfn(name);
                if (index >= 0 && attributes.flags & GNU_NOINLINE) fn[index].noinline = 1;
                if (index >= 0 &&
                    (attributes.flags & GNU_RETURNS_TWICE || returns_twice_by_name(name)))
                    fn[index].returns_twice = 1;
            } else if (spec.noreturn_specifier) {
                fail(tok[start].offset, "_Noreturn requires a function declaration");
            } else if (spec.inline_specifier || (local && main_name(name))) {
                fail(tok[start].offset, "inline requires a function declaration");
            } else
                data_decl(name, qualified, spec.alignment, ext, local, spec.thread_storage,
                          visibility, &nlocal);
        } while (!errmsg && !definition && take(','));
        if (!definition) need(';', "expected ; after declaration");
    }
    for (U32 i = 0; i < nf && !errmsg; i++) {
        Fn *f = fn + i;
        if (f->definition == FN_PUBLIC_DEF && f->inline_declared && !f->external_definition)
            f->definition = FN_INLINE_DEF;
    }
    for (U32 i = 0; i < nd && !errmsg; i++) {
        Data *d = data + i;
        if (!d->defined) continue;
        if (array_type(d->ty) && array_extent(d->ty) == ARRAY_UNSIZED) {
            if (local_data(d)) {
                fail(tok[d->name].offset, "internal tentative array requires a bound");
                break;
            }
            complete_data_type(d, derived_type_id(pointed_type(d->ty), 1), pos);
        }
        if (agg(d->ty) && !complete_record(d->ty, pos))
            fail(tok[d->name].offset, "definition requires a complete record type");
        else if (object_size(d->ty) > OUTPUT_CAPACITY && !zero_fill_data(d))
            fail(tok[d->name].offset, "global object exceeds output capacity");
    }
    if (!nt && !errmsg) fail(0, "empty translation unit");
    return nlocal;
}
void static_assertion(Body *x) {
    const U32 at = pos++;
    need('(', "expected ( after _Static_assert");
    U64 value;
    if (!integer_constant_expression(x, &value, 0,
                                     "expected integer constant expression in static assertion"))
        return;
    need(',', "expected , after static assertion expression");
    if (!string_token(cur()))
        fail(tok[pos].offset, "expected static assertion message");
    else {
        U32 end;
        (void)string_sequence(pos, &end);
        pos = end;
    }
    need(')', "expected ) after static assertion");
    need(';', "expected ; after static assertion");
    if (!value) fail(tok[at].offset, "static assertion failed");
}
