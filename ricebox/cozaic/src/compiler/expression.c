#include "expression.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "symbol.h"
#include "constant.h"
#include "literal.h"
#include "scope.h"
#include "name.h"
#include "declaration.h"
#include "static-object.h"
#include "tree.h"
#include "builtin.h"
#include "record.h"

U32 count_depth;
static U32 unary(Body *x);
/* A cast keeps its node even when the representation does not change:
 * its result is a value, not the object it was read from. */
static U32 value_cast(Body *x, U32 ty, U32 at) {
    const U32 operand = unary(x);
    if (errmsg || !operand) return 0;
    const U32 from = value_type(operand);
    const char *error = 0;
    if (pointer_type(ty)) {
        if (!pointer_type(from) && !value_integer(from))
            error = "pointer cast requires an integer or pointer operand";
    } else if (pointer_type(from)) {
        if (ty != TY_VOID && !value_integer(ty))
            error = "pointer cast requires an integer or pointer result";
    } else if (ty != TY_VOID && !value_integer(from) && !floating_or_complex(from))
        error = "cast requires an arithmetic operand";
    if (error) {
        fail(at, error);
        return 0;
    }
    return fold_constant(op_ast(A_CAST, 0, ty, operand, 0, 0));
}
static U32 call_arguments(Body *x, U32 site, U32 kind, U32 target, U32 type, int visible) {
    const Signature *sig = signatures + type - SIGNATURE_BASE;
    const U16 *params = signature_params(sig);
    U32 first = 0, last = 0, count = 0;
    if (agg(sig->result) && !complete_record(sig->result, site)) {
        fail(tok[site].offset, "call requires a complete result type");
        return 0;
    }
    if (!take(')')) {
        do {
            if (count == LIM_ARGS) {
                fail(tok[site].offset, "too many call arguments");
                break;
            }
            const U32 formal = count < sig->count ? params[count] : NO_TYPE;
            const U32 arg = expression(x, 1);
            if (formal != NO_TYPE)
                matches_argument(arg, formal, visible, site);
            else if (sig->style != SIG_PROTOTYPE && !agg(ast[arg].ty))
                (void)scalar_value(arg);
            const U32 carrier = formal == NO_TYPE ? value_type(arg) : formal;
            if (agg(carrier) && !complete_record(carrier, site))
                fail(tok[site].offset, "call requires a complete argument type");
            if (last)
                ast[last].next = arg;
            else
                first = arg;
            last = arg;
            ++count;
        } while (!errmsg && take(','));
        need(')', "expected ) after arguments");
    }
    if ((sig->style == SIG_PROTOTYPE && count != sig->count) ||
        (sig->style == SIG_VARIADIC && count < sig->count))
        fail(tok[site].offset, "wrong number of call arguments");
    if (errmsg) return 0;
    if (last) ast[last].next = 0;
    return add_node(kind, sig->result, count, 0, first, type, target, tok[site].offset);
}
static U32 direct_call(Body *x, U32 name, int function) {
    if (function >= 0) {
        const Fn *target = fn + function;
        const int visible = target->first_file_decl && target->first_file_decl <= name;
        if (!visible) {
            if (target->definition == FN_LOCAL_DEF) {
                fail(tok[name].offset, "static inline function is not yet visible");
                return 0;
            }
            if (narrow_integer(target->ty)) {
                fail(tok[name].offset, narrow_visible);
                return 0;
            }
            if (pointer_type(target->ty)) {
                fail(tok[name].offset, "pointer result requires a visible function declaration");
                return 0;
            }
        }
        return call_arguments(x, name, A_CALL, (U32)function, visible_signature(target, name),
                              visible);
    }
    const Tok *token = tok + name;
    const U8 *text = source + token->offset;
    if (token->len == sizeof "__builtin_offsetof" - 1u &&
        word_equal(text, "__builtin_offsetof", token->len) && alias_type(name) == NO_TYPE &&
        !enum_value(name, 0))
        return offsetof_expression(x, name);
    if (hosted_language && token->len == sizeof "__builtin_complex" - 1u &&
        word_equal(text, "__builtin_complex", token->len) && alias_type(name) == NO_TYPE &&
        !enum_value(name, 0))
        return complex_constructor(x, name);
    const U32 atomic_op = hosted_language ? atomic_builtin_name(text, token->len) : ATOMIC_INVALID;
    if (atomic_op && alias_type(name) == NO_TYPE && !enum_value(name, 0))
        return atomic_builtin(x, name, atomic_op);
    if (token->len >= sizeof "__builtin_va_end" - 1u &&
        token->len <= sizeof "__builtin_va_start" - 1u &&
        word_equal(text, "__builtin_va_", sizeof "__builtin_va_" - 1u) &&
        alias_type(name) == NO_TYPE && !enum_value(name, 0)) {
        const U32 offset = sizeof "__builtin_va_" - 1u, length = token->len - offset;
        const U8 *tail = text + offset;
        const U32 op = length == 3 && word_equal(tail, "arg", 3)     ? A_VA_ARG
                       : length == 3 && word_equal(tail, "end", 3)   ? A_VA_END
                       : length == 4 && word_equal(tail, "copy", 4)  ? A_VA_COPY
                       : length == 5 && word_equal(tail, "start", 5) ? A_VA_START
                                                                     : 0;
        if (op) return variadic_builtin(x, name, op);
    }
    if (alias_type(name) == NO_TYPE && !enum_value(name, 0)) {
        if (token->len == sizeof "__builtin_memcpy" - 1u &&
            word_equal(text, "__builtin_memcpy", token->len))
            return copy_builtin(x, name);
        const U32 argument = bit_count_argument_type(text, token->len);
        if (argument != NO_TYPE) return bit_count_builtin(x, name, argument);
    }
    fail(token->offset, "unknown function");
    return 0;
}
static U32 object_name(Body *x, U32 name, int local, int global) {
    const U32 site = tok[name].offset;
    if (parameter_scope && !capture_parameters) {
        for (const ParameterScope *scope = parameter_scope; scope; scope = scope->outer)
            for (U32 i = 0; i < scope->count; i++)
                if (scope->params[i].name && names(name, scope->params[i].name))
                    return leaf(A_FORMAL_BOUND, unqualified(scope->params[i].type), 0);
    }
    if (local >= 0) {
        const Binding *v = x->v + local;
        if (v->mode == BIND_ENUM) return integer_leaf(TY_INT, v->value, site);
        if (v->mode == BIND_TYPEDEF) {
            fail(site, "typedef name is not an expression");
            return 0;
        }
        if (v->mode == BIND_FUNCTION) return leaf(A_FUNCTION, v->ty, v->value);
        if (v->mode == BIND_DATA) {
            const U32 kind = data[v->value].thread_storage ? A_TLS_DATA : A_DATA;
            return leaf_at(kind, v->ty, v->value, v->qualifiers, site);
        }
        return leaf_at(A_VAR, v->ty, v->value, v->qualifiers, site);
    }
    U32 bits;
    if (enum_value(name, &bits)) return integer_leaf(TY_INT, bits, site);
    if (global >= 0 && !data[global].block_only && !later_local_data(data + global, name)) {
        const Data *d = data + global;
        const U32 kind = d->thread_storage ? A_TLS_DATA : A_DATA;
        return leaf_at(kind, visible_data_type(d, name), (U32)global, d->qualifiers, site);
    }
    const int function = findfn(name);
    if (function >= 0 && fn[function].first_file_decl && fn[function].first_file_decl <= name)
        return leaf(A_FUNCTION, visible_signature(fn + function, name), (U32)function);
    fail(site, global >= 0 ? "static scalar data is not yet visible" : "unknown variable");
    return 0;
}
static U32 dereference(U32 pointer, U32 site) {
    const U32 type = value_type(pointer);
    if (!pointer_type(type)) {
        fail(tok[site].offset, "indirection requires a pointer");
        return 0;
    }
    const U32 pointed = pointed_type(type), target = unqualified(pointed);
    return operator_ast(A_DEREF, pointed & QUALIFIERS, target, pointer, 0, 0, site);
}
/* a[b] is *(a + b), with the pointer on either side. */
static U32 subscript(Body *x, U32 a, U32 site) {
    U32 b = comma_expression(x);
    need(']', "expected ]");
    if (errmsg) return 0;
    const U32 atype = value_type(a), btype = value_type(b);
    const int normal = pointer_type(atype) && value_integer(btype);
    if (!normal && (!pointer_type(btype) || !value_integer(atype))) {
        fail(tok[site].offset, "subscript requires a pointer and an integer");
        return 0;
    }
    if (!normal) {
        const U32 swap = a;
        a = b;
        b = swap;
    }
    const U32 type = value_type(a);
    const U64 stride = pointer_stride(type, site);
    const U32 element = operator_ast(A_POINTER_OP, '+', type, a, b, (U32)(stride >> 32), site);
    ast[element].value = (U32)stride;
    return dereference(element, site);
}
static U32 update_value(U32 n, U32 op, int postfix, U32 site) {
    if (!writable(n) || agg(ast[n].ty)) {
        fail(tok[postfix ? site : pos].offset, "increment needs a writable scalar lvalue");
        return 0;
    }
    const U32 ty = ast[n].ty;
    U64 stride = 1;
    if (pointer_type(ty))
        stride = pointer_stride(ty, site);
    else if (!floating_type(ty))
        integer_scalar(n);
    const U32 change = operator_ast(A_CHANGE, op, ty, n, (U32)stride, (U32)(stride >> 32), site);
    ast[change].value = (U32)postfix;
    return change;
}
HOST_NOINLINE static U32 generic_selection(Body *x, U32 site) {
    need('(', "expected ( after _Generic");
    const U32 control = expression(x, 1);
    const U32 type = value_type(control);
    need(',', "expected , after generic controlling expression");
    U32 types[DECL_CAP], count = 0, selected = 0, fallback = 0;
    do {
        const U32 item = pos;
        if (take(T_DEFAULT)) {
            if (fallback) {
                fail(tok[item].offset, "duplicate default generic association");
                return 0;
            }
            need(':', "expected : after default");
            fallback = expression(x, 1);
        } else {
            const U32 association = type_name(x, NO_TYPE);
            const U32 plain = unqualified(association);
            if (plain == TY_VOID || function_type(plain) || variably_modified(plain) ||
                (agg(plain) && !complete_record(plain, item)) ||
                (array_type(plain) && array_extent(plain) == ARRAY_UNSIZED)) {
                fail(tok[item].offset, "generic association requires a complete object type");
                return 0;
            }
            if (count == DECL_CAP) {
                fail(tok[item].offset, "too many generic associations");
                return 0;
            }
            for (U32 i = 0; i < count; i++)
                if (compatible_type(association, types[i])) {
                    fail(tok[item].offset, "compatible duplicate generic association");
                    return 0;
                }
            types[count++] = association;
            need(':', "expected : after generic type");
            const U32 value = expression(x, 1);
            if (compatible_type(type, association)) {
                if (selected) {
                    fail(tok[item].offset, "multiple matching generic associations");
                    return 0;
                }
                selected = value;
            }
        }
    } while (!errmsg && take(','));
    need(')', "expected ) after generic associations");
    if (!selected) selected = fallback;
    if (!selected) fail(tok[site].offset, "no matching generic association");
    return selected;
}
/* Keep temporary spelling and member-path storage in the forms
 * that need it. Identifier and integer operands need no stack frame. */
HOST_NOINLINE static U32 real_primary(U32 site) {
    const Tok *t = tok + site;
    RealSpelling spelling;
    if (!real_spelling(t->offset, &spelling)) return 0;
    const RealBits bits = floating_constant(&spelling);
    const U32 real = add_node(A_REAL, spelling.type, 0, (U32)(bits.bits >> 32), bits.exponent, 0,
                              (U32)bits.bits, t->offset);
    return spelling.imaginary ? operator_ast(A_COMPLEX, 0, t->value, 0, real, 0, site) : real;
}
HOST_NOINLINE static U32 string_primary(U32 origin) {
    U32 end;
    const enum StringEncoding encoding = string_sequence(pos, &end);
    const U32 length = string_units(pos, end, encoding);
    if (errmsg) return 0;
    pos = end;
    return leaf(A_STRING, derived_type_id(string_element(encoding), length), origin);
}
HOST_NOINLINE static U32 member_primary(U32 n, U32 site) {
    const U32 name = need(T_ID, "expected pair member name");
    const U32 parent = ast[n].ty;
    if (!agg(parent) || !complete_record(parent, site)) {
        fail(tok[name].offset, "member access requires a complete record");
        return 0;
    }
    MemberPath path;
    if (!find_member(parent, name, &path)) {
        fail(tok[name].offset, "unknown record member");
        return 0;
    }
    const U32 qualified = qualify(path.type, lvalue_type(n) & (QUAL_CONST | QUAL_VOLATILE));
    const Member *member = members + path.member - 1u;
    U32 type = unqualified(qualified);
    if (member->flags & MEMBER_BIT_FIELD) {
        const U32 sign = unsigned_integer(type) ? UNSIGNED_BIT_FIELD : 0;
        if (type != TY_BOOL && member->width < 32u && integer_width(type) >= 32u) type = TY_INT;
        n = operator_ast(A_BIT_FIELD, qualified & QUALIFIERS, type, n, (U32)(path.offset >> 32),
                         sign | (U32)member->width << 8 | member->shift, site);
    } else
        n = operator_ast(A_MEMBER, qualified & QUALIFIERS, type, n, (U32)(path.offset >> 32), 0,
                         site);
    ast[n].value = (U32)path.offset;
    return n;
}
static inline U32 ordinary_operand(Body *x, U32 site, U32 kind) {
    ++pos;
    if (kind != T_ID) {
        const Tok *t = tok + site;
        return leaf_at(A_CONST, kind == T_NUMBER ? TY_INT : TY_UINT, t->value, 0, t->offset);
    }
    const int local = varno(x, site);
    return object_name(x, site, local, local < 0 ? find_data_reference(site) : -1);
}
static U32 postfix_expression(Body *x, U32 n) {
    while (!errmsg) {
        const U32 site = pos, post = cur();
        if (post == '[') {
            ++pos;
            n = subscript(x, n, site);
        } else if (post == '(') {
            ++pos;
            const U32 type = value_type(n);
            const U32 target = pointer_type(type) ? unqualified(pointed_type(type)) : NO_TYPE;
            if (!function_type(target)) {
                fail(tok[site].offset, "call requires a function pointer");
                return 0;
            }
            n = call_arguments(x, site, A_INDIRECT_CALL, n, target, 1);
        } else if (post == '.' || post == T_ARROW) {
            ++pos;
            if (post == T_ARROW) n = dereference(n, site);
            n = member_primary(n, site);
        } else if (post == T_INC || post == T_DEC) {
            ++pos;
            n = update_value(n, post, 1, site);
        } else
            break;
    }
    return n;
}
static U32 primary(Body *x) {
    const U32 kind = cur(), origin = pos;
    U32 n = 0;
    if (kind == T_ID && tok[origin + 1u].kind == '(') {
        ++pos;
        const int local = varno(x, origin);
        if (local >= 0 && x->v[local].mode == BIND_FUNCTION) {
            const Binding *v = x->v + local;
            ++pos;
            n = call_arguments(x, origin, A_CALL, v->value, v->ty, 1);
        } else if (local < 0) {
            const int function = findfn(origin);
            if (function >= 0 && fn[function].first_file_decl) {
                ++pos;
                n = direct_call(x, origin, function);
            } else {
                const int global = finddata(origin);
                if (global >= 0 && !data[global].block_only &&
                    !later_local_data(data + global, origin))
                    n = object_name(x, origin, local, global);
                else {
                    ++pos;
                    n = direct_call(x, origin, -1);
                }
            }
        } else
            n = object_name(x, origin, local, -1);
    } else if (kind == T_ID || number_kind(kind)) {
        n = ordinary_operand(x, origin, kind);
    } else if (kind == T_FUNC_NAME) {
        ++pos;
        n = predefined_function_name(x, origin);
    } else if (kind == '(') {
        ++pos;
        const U32 hint = type_hint(x);
        if (hint != NO_TYPE) {
            const U32 first = nruntime_extents;
            const U32 qualified = type_name(x, hint), ty = unqualified(qualified);
            const U32 last = nruntime_extents;
            need(')', agg(ty) ? "expected ) after record type" : "expected ) after type");
            if (errmsg) return 0;
            if (cur() == '{')
                n = compound_literal(x, qualified, origin);
            else if (value_integer(ty) || floating_or_complex(ty) || pointer_type(ty) ||
                     ty == TY_VOID) {
                n = value_cast(x, ty, tok[origin].offset);
                if (first != last && !errmsg)
                    n = operator_ast(A_RUNTIME_CAST, delimit_runtime_bounds(first, last), ty, n,
                                     first, last, origin);
                return n;
            } else {
                fail(tok[origin].offset, "cast requires a scalar type");
                return 0;
            }
        } else {
            n = comma_expression(x);
            need(')', "expected )");
        }
    } else if (kind == T_GENERIC) {
        ++pos;
        n = generic_selection(x, origin);
    } else if (integer_token_type(kind) != NO_TYPE) {
        const Tok *t = tok + pos++;
        n = integer_leaf(integer_token_type(kind),
                         full_integer(kind) ? full_magnitude(t) : t->value, t->offset);
    } else if (kind == T_REAL_NUMBER) {
        ++pos;
        n = real_primary(origin);
        if (!n) return 0;
    } else if (string_token(kind)) {
        n = string_primary(origin);
    } else {
        fail(tok[pos].offset, "unsupported or missing expression");
        return 0;
    }
    return postfix_expression(x, n);
}
HOST_NOINLINE static U32 size_operand(Body *x, U32 site) {
    const U32 first = nruntime_extents;
    U32 evaluated = 0;
    const int alignment = tok[pos++].kind == T_ALIGNOF;
    const U32 operand = pos, checkpoint = na;
    U32 type = NO_TYPE, child = 0;
    if (take('(')) {
        const U32 hint = type_hint(x);
        if (hint != NO_TYPE) {
            const U32 qualified = type_name(x, hint);
            type = unqualified(qualified);
            need(')', "expected ) after type name");
            /* A brace continues the unary operand as a compound literal. */
            if (!alignment && !errmsg && cur() == '{') {
                if (count_depth >= EXPRESSION_PARSE_DEPTH) {
                    fail(tok[operand].offset, "expression nesting too deep");
                    return 0;
                }
                ++count_depth;
                child = postfix_expression(x, compound_literal(x, qualified, operand));
                --count_depth;
                if (errmsg || !child) return 0;
            }
        } else
            pos = operand;
    }
    if (type == NO_TYPE) {
        if (alignment) {
            fail(tok[operand].offset, "_Alignof requires a parenthesized type name");
            return 0;
        }
        child = unary(x);
        if (errmsg || !child) return 0;
    }
    if (child) {
        if (ast[child].kind == A_BIT_FIELD) {
            fail(tok[site].offset, "sizeof cannot be applied to a bit-field");
            return 0;
        }
        type = ast[child].ty;
        if (!alignment && runtime_array(type))
            evaluated = child;
        else
            na = checkpoint;
    }
    if (errmsg) return 0;
    if (type == TY_VOID || function_type(type) || (enum_type(type) && !complete_enum(type)) ||
        (agg(type) && !complete_record(type, pos)) ||
        (array_type(type) && derived[type - DERIVED_BASE].extent == ARRAY_UNSIZED)) {
        fail(tok[site].offset, "size or alignment requires a complete object type");
        return 0;
    }
    if (!alignment && runtime_array(type)) {
        if (!x || array_extent(type) == ARRAY_PROTOTYPE) {
            fail(tok[site].offset, "variable size needs an evaluated bound");
            return 0;
        }
        const U32 group = delimit_runtime_bounds(first, nruntime_extents);
        const U32 n =
            operator_ast(A_RUNTIME_SIZE, group, TY_ULONG, evaluated, first, nruntime_extents, site);
        if (n) ast[n].value = (U32)array_extent(type);
        return n;
    }
    if (first != nruntime_extents) (void)delimit_runtime_bounds(first, nruntime_extents);
    return integer_leaf(TY_ULONG, alignment ? object_alignment(type) : object_size(type),
                        tok[site].offset);
}
static U32 address_of(U32 a, U32 site) {
    Node *place = ast + a;
    if (place->kind == A_BIT_FIELD) {
        fail(tok[site].offset, "cannot take the address of a bit-field");
        return 0;
    }
    if (register_place(a)) {
        fail(tok[site].offset, "cannot take the address of a register object");
        return 0;
    }
    if (place->kind == A_DEREF) return op_ast(A_CAST, 0, value_type(place->a), place->a, 0, 0);
    if (!lvalue(a) && !function_type(place->ty)) {
        fail(tok[site].offset, "address-of requires an lvalue or function");
        return 0;
    }
    if (place->kind == A_VAR) locals[place->value].flags |= LOCAL_ADDRESSED;
    return operator_ast(A_ADDRESS, 0, pointer_to(lvalue_type(a)), a, 0, 0, site);
}
static U32 unary_operation(U32 k, U32 a, U32 site) {
    if (k == '!')
        (void)scalar_value(a);
    else if (k == '~' || !floating_or_complex(ast[a].ty))
        integer_scalar(a);
    if (errmsg) return 0;
    const U32 type = k == '!' ? TY_INT : promote(ast[a].ty);
    if (k == '+') return fold_constant(op_ast(A_CAST, 0, type, a, 0, 0));
    return fold_constant(operator_ast(A_UNARY, k, type, a, 0, 0, site));
}
HOST_NOINLINE static U32 unary_expression(Body *x, U32 site, U32 k) {
    ++count_depth;
    U32 n = 0;
    if (k == T_SIZEOF || k == T_ALIGNOF)
        n = size_operand(x, site);
    else if (k == '+' || k == '-' || k == '!' || k == '~' || k == T_INC || k == T_DEC || k == '*' ||
             k == '&') {
        ++pos;
        const U32 a = unary(x);
        if (errmsg)
            n = 0;
        else if (k == T_INC || k == T_DEC)
            n = update_value(a, k, 0, site);
        else if (k == '*')
            n = dereference(a, site);
        else if (k == '&')
            n = address_of(a, site);
        else
            n = unary_operation(k, a, site);
    } else
        n = primary(x);
    --count_depth;
    return n;
}
static U32 unary(Body *x) {
    const U32 site = pos, k = cur();
    if (count_depth >= EXPRESSION_PARSE_DEPTH) {
        fail(tok[site].offset, "expression nesting too deep");
        return 0;
    }
    /* These tokens do not recurse unless followed by a postfix
     * operator. The depth check still accounts for this unary level. */
    if (k == T_ID || number_kind(k)) {
        const U32 next = tok[site + 1u].kind;
        if (next != '(' && next != '[' && next != '.' && next != T_ARROW && next != T_INC &&
            next != T_DEC)
            return ordinary_operand(x, site, k);
    }
    return unary_expression(x, site, k);
}
static U32 precedence_of(U32 k) {
    static const U8 precedence[T_SHR_EQ + 1] = {
        ['='] = 1,      [T_ADD_EQ] = 1, [T_SUB_EQ] = 1, [T_MUL_EQ] = 1,  [T_DIV_EQ] = 1,
        [T_REM_EQ] = 1, [T_AND_EQ] = 1, [T_OR_EQ] = 1,  [T_XOR_EQ] = 1,  [T_SHL_EQ] = 1,
        [T_SHR_EQ] = 1, ['?'] = 2,      [T_LOG_OR] = 3, [T_LOG_AND] = 4, ['|'] = 5,
        ['^'] = 6,      ['&'] = 7,      [T_EQ] = 8,     [T_NE] = 8,      ['<'] = 9,
        ['>'] = 9,      [T_LE] = 9,     [T_GE] = 9,     [T_SHL] = 10,    [T_SHR] = 10,
        ['+'] = 11,     ['-'] = 11,     ['*'] = 12,     ['/'] = 12,      ['%'] = 12,
    };
    return k < sizeof precedence ? precedence[k] : 0;
}
static U32 conditional_pointer(U32 a, U32 b, U32 at) {
    const U32 left = value_type(a), right = value_type(b);
    if (pointer_type(left) && null_pointer_constant(b)) return left;
    if (pointer_type(right) && null_pointer_constant(a)) return right;
    if (pointer_type(left) && pointer_type(right)) {
        const U32 l = pointed_type(left), r = pointed_type(right);
        if (compatible_pointees(l, r, 1)) {
            const U32 plain_left = unqualified(l), plain_right = unqualified(r);
            const U32 base = plain_left == TY_VOID || plain_right == TY_VOID
                                 ? TY_VOID
                                 : composite_type(plain_left, plain_right);
            const U32 quals = base == TY_VOID ? QUALIFIERS & ~QUAL_ATOMIC : QUALIFIERS;
            return pointer_to(base | ((l | r) & quals));
        }
    }
    fail(tok[at].offset, "incompatible pointer operands in conditional");
    return TY_INT;
}
static U32 pointer_operation(U32 k, U32 a, U32 b, U32 site) {
    U32 left = value_type(a), right = value_type(b);
    int left_pointer = pointer_type(left), right_pointer = pointer_type(right);
    if (k == '+' && !left_pointer && right_pointer) {
        const U32 operand = a;
        a = b;
        b = operand;
        left = right;
        right = ast[b].ty;
        left_pointer = 1;
        right_pointer = 0;
    }
    U32 type = TY_INT;
    U64 stride = 0;
    if (left_pointer && value_integer(right) && (k == '+' || k == '-')) {
        type = left;
        stride = pointer_stride(left, site);
    } else if (k == '-' && left_pointer && right_pointer &&
               compatible_pointees(pointed_type(left), pointed_type(right), 0)) {
        type = TY_LONG;
        stride = pointer_stride(left, site);
    } else {
        const int equal = k == T_EQ || k == T_NE;
        const int relation = k == '<' || k == '>' || k == T_LE || k == T_GE;
        const int compatible = left_pointer && right_pointer &&
                               compatible_pointees(pointed_type(left), pointed_type(right), equal);
        if (!((equal && (compatible || (left_pointer && null_pointer_constant(b)) ||
                         (right_pointer && null_pointer_constant(a)))) ||
              (relation && compatible && !function_type(unqualified(pointed_type(left))))))
            fail(tok[site].offset, "incompatible operands for pointer operation");
    }
    const U32 n = operator_ast(A_POINTER_OP, k, type, a, b, (U32)(stride >> 32), site);
    ast[n].value = (U32)stride;
    return n;
}
static U32 real_arithmetic_type(U32 a, U32 b) {
    if (a == TY_LDOUBLE || b == TY_LDOUBLE) return TY_LDOUBLE;
    return a == TY_DOUBLE || b == TY_DOUBLE ? TY_DOUBLE : TY_FLOAT;
}
static U32 floating_arithmetic(U32 op, U32 left, U32 right, U32 site) {
    if ((!floating_or_complex(left) && !value_integer(left)) ||
        (!floating_or_complex(right) && !value_integer(right)))
        fail(tok[site].offset, "arithmetic requires arithmetic operands");
    const int lc = complex_type(left), rc = complex_type(right);
    if ((lc || rc) && (op == '<' || op == '>' || op == T_LE || op == T_GE))
        fail(tok[site].offset, "ordered comparison requires real operands");
    switch (op) {
    case '+':
    case '-':
    case '*':
    case '/':
    case T_EQ:
    case T_NE:
    case '<':
    case '>':
    case T_LE:
    case T_GE:
    case T_ADD_EQ:
    case T_SUB_EQ:
    case T_MUL_EQ:
    case T_DIV_EQ:
    case '?': break;
    default: fail(tok[site].offset, "operator requires integer operands"); break;
    }
    const U32 real = real_arithmetic_type(lc ? complex_component(left) : left,
                                          rc ? complex_component(right) : right);
    return real + (lc || rc ? TY_FLOAT_COMPLEX - TY_FLOAT : 0u);
}
/* The selected value has the common type of both arms, not the width or
 * signedness of the control. */
static U32 conditional(Body *x, U32 control, U32 p, U32 site) {
    (void)scalar_value(control);
    const U32 a = comma_expression(x);
    need(':', "expected : in conditional");
    const U32 b = expression(x, p);
    if (errmsg) return 0;
    const U32 left = value_type(a), right = value_type(b);
    U32 type;
    if (pointer_type(left) || pointer_type(right))
        type = conditional_pointer(a, b, site);
    else if (left == right && (left == TY_VOID || agg(left)))
        type = left;
    else if (floating_operands(left, right))
        type = floating_arithmetic('?', left, right, site);
    else {
        integer_scalar(a);
        integer_scalar(b);
        if (errmsg) return 0;
        type = usual_integer_type(left, right);
    }
    return operator_ast(A_CHOICE, '?', type, control, a, b, site);
}
static U32 assignment(U32 k, U32 n, U32 b, U32 site) {
    const U32 ty = ast[n].ty, right = ast[b].ty;
    const int shift = k == T_SHL_EQ || k == T_SHR_EQ;
    U64 stride = 0;
    U32 common = ty;
    if (!writable(n)) fail(tok[pos].offset, "assignment needs a writable lvalue");
    if (agg(ty) && k != '=') fail(tok[pos].offset, "compound assignment only for integers");
    if (k == '=')
        matches(b, ty);
    else if (pointer_type(ty)) {
        if (k != T_ADD_EQ && k != T_SUB_EQ)
            fail(tok[site].offset, "invalid compound operation on a pointer");
        integer_scalar(b);
        stride = pointer_stride(ty, site);
        common = (U32)stride;
    } else {
        matches(b, ty);
        if (!errmsg && floating_operands(ty, right))
            common = floating_arithmetic(k, ty, right, site);
        else {
            integer_scalar(n);
            if (!errmsg) common = shift ? promote(ty) : usual_integer_type(ty, right);
        }
    }
    if (errmsg) return 0;
    n = operator_ast(A_ASSIGN, k, ty, n, b, (U32)(stride >> 32), site);
    if (n) ast[n].value = common;
    return n;
}
static U32 infix(U32 k, U32 p, U32 n, U32 b, U32 site) {
    const U32 left = value_type(n), right = value_type(b);
    U32 type = TY_INT, common = TY_INT;
    if (p == 3 || p == 4) { /* || and && */
        (void)scalar_value(n);
        (void)scalar_value(b);
    } else if (pointer_type(left) || pointer_type(right))
        return pointer_operation(k, n, b, site);
    else {
        if (floating_operands(left, right))
            common = floating_arithmetic(k, left, right, site);
        else {
            integer_scalar(n);
            integer_scalar(b);
            if (errmsg) return 0;
            /* The count of a shift never takes part in choosing its type. */
            common = p == 10 ? promote(left) : usual_integer_type(left, right);
        }
        if (p != 8 && p != 9) type = common; /* comparisons are int */
    }
    if (errmsg) return 0;
    n = operator_ast(A_BINARY, k, type, n, b, 0, site);
    if (n) ast[n].value = common;
    return fold_constant(n);
}
U32 expression(Body *x, U32 min) {
    if (errmsg) return 0;
    if (++count_depth > EXPRESSION_PARSE_DEPTH) {
        fail(tok[pos].offset, "expression nesting too deep");
        --count_depth;
        return 0;
    }
    U32 n = unary(x);
    while (!errmsg) {
        const U32 k = cur(), p = precedence_of(k);
        if (!p || p < min) break;
        const U32 site = pos++;
        if (k == '?') {
            n = conditional(x, n, p, site);
            continue;
        }
        const U32 b = expression(x, p + (p != 1));
        if (errmsg || !b) break;
        n = p == 1 ? assignment(k, n, b, site) : infix(k, p, n, b, site);
    }
    --count_depth;
    return n;
}
U32 comma_expression(Body *x) {
    U32 left = expression(x, 1);
    while (!errmsg && cur() == ',') {
        const U32 site = pos++;
        const U32 right = expression(x, 1);
        left = operator_ast(A_BINARY, ',', value_type(right), left, right, 0, site);
    }
    return left;
}
