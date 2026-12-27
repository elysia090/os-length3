#include "expression.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "symbol.h"
#include "constant.h"
#include "old.h"
#include "literal.h"
#include "scope.h"
#include "name.h"
#include "declaration.h"
#include "static-object.h"
#include "tree.h"
#include "builtin.h"
#include "record.h"

U32 count_depth;
static inline U32 unary_in(Body *, U32);
static U32 unary(Body *x) { return unary_in(x, NO_TYPE); }
static int automatic_byte_cursor(Body *x, const Node *n) {
    return n->kind == A_VAR && !n->op && n->ty == TY_PCONST_UCHAR && n->value >= x->f->nparam &&
           n->value < x->vn && x->v[n->value].mode == VAR_OBJECT;
}
static U32 byte_step(U32 n, U32 imm) {
    ast[n].kind = A_BYTE_STEP;
    ast[n].ty = TY_VOID;
    ast[n].op = imm;
    return n;
}
/* For a proven dword result, these producers also establish zero
 * in the upper half. Not a claim about a separate routine or a merge. */
int establishes_eax(const Node *n) {
    while (n->kind == A_CAST) n = ast + n->a;
    switch (n->kind) {
    case A_WIDTH_CAST:
    case A_CTZ:
    case A_CLZLL:
    case A_CTZLL:
    case A_CONST:
    case A_VAR:
    case A_INDEX:
    case A_DATA:
    case A_TLS_DATA:
    case A_MEMBER:
    case A_UNARY:
    case A_BINARY:
    case A_CHANGE:
    case A_BYTE_INDEX:
    case A_DEREF:
    case A_BIT_FIELD: return 1;
    default: return 0;
    }
}
static U32 value_cast(Body *x, U32 ty, U32 at) {
    const U32 operand = unary(x);
    if (errmsg || !operand) return 0;
    Node *n = ast + operand;
    const U32 from = value_type(operand);
    if (ty == TY_VOID) return op_ast(A_CAST, 0, ty, operand, 0, 0);
    if (pointer_type(ty)) {
        if (pointer_type(from)) return op_ast(A_CAST, 0, ty, operand, 0, 0);
        if (value_integer(from)) return op_ast(A_WIDTH_CAST, 0, ty, operand, 0, 0);
        fail(at, "pointer cast requires an integer or pointer operand");
        return 0;
    }
    if (pointer_type(from)) {
        if (value_integer(ty))
            return op_ast(ty == TY_ULONG ? A_CAST : A_WIDTH_CAST, 0, ty, operand, 0, 0);
        fail(at, "pointer cast requires an integer or pointer result");
        return 0;
    }
    if (!value_integer(from) && !floating_or_complex(from)) {
        fail(at, "cast requires an arithmetic operand");
        return 0;
    }
    if (floating_operands(ty, from)) return op_ast(A_WIDTH_CAST, 0, ty, operand, 0, 0);
    if (ty == n->ty || (!narrow_integer(ty) && !narrow_integer(n->ty) &&
                        object_bytes(ty) == object_bytes(n->ty))) {
        if (n->kind == A_CAST) {
            n->ty = ty;
            return operand;
        }
        return op_ast(A_CAST, 0, ty, operand, 0, 0);
    }
    return op_ast(A_WIDTH_CAST, 0, ty, operand, 0, 0);
}
static U32 call_arguments(Body *x, U32 site, U32 kind, U32 target, U32 type, int visible) {
    const Signature *sig = signatures + type - SIGNATURE_BASE;
    const U16 *params = signature_params(sig);
    U32 first = 0, last = 0, count = 0;
    U32 plan = sig->abi_plan ? CALL_ABI_PLAN : 0;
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
            const U32 arg = expression_in(x, 1, visible ? formal : NO_TYPE);
            if (formal != NO_TYPE)
                matches_argument(arg, formal, visible, site);
            else if (sig->style != SIG_PROTOTYPE && !agg(ast[arg].ty))
                (void)scalar_value(arg);
            const U32 carrier = formal == NO_TYPE ? value_type(arg) : formal;
            if (formal == NO_TYPE && needs_abi_plan(carrier)) plan = CALL_ABI_PLAN;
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
    const U32 n = leaf(kind, sig->result, target);
    ast[n].op = tok[site].offset | plan;
    ast[n].narg = count;
    ast[n].b = first;
    ast[n].c = type;
    return n;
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
    const U32 intrinsic =
        token->len == sizeof "__builtin_ctz" - 1u && word_equal(text, "__builtin_ctz", token->len)
            ? A_CTZ
        : token->len == sizeof "__builtin_memcpy" - 1u &&
                word_equal(text, "__builtin_memcpy", token->len)
            ? A_COPY_FIXED
            : long_bit_count(token->len, text);
    if (!intrinsic || alias_type(name) != NO_TYPE || enum_value(name, 0)) {
        fail(token->offset, "unknown function");
        return 0;
    }
    return intrinsic == A_COPY_FIXED ? copy_arguments(x, name)
                                     : bit_count_argument(x, name, intrinsic);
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
        const Var *v = x->v + local;
        if (v->mode == VAR_ENUM) return integer_leaf(TY_INT, v->offset, site);
        if (v->mode == VAR_TYPEDEF) {
            fail(site, "typedef name is not an expression");
            return 0;
        }
        if (v->mode == VAR_FUNCTION_DECL) return leaf(A_FUNCTION, v->ty, v->offset);
        if (v->mode == VAR_DATA) {
            const U32 kind = data[v->offset].thread_storage ? A_TLS_DATA : A_DATA;
            return leaf_at(kind, v->ty, v->offset, v->qualifiers, site);
        }
        return leaf_at(A_VAR, v->ty, (U32)local, v->qualifiers, site);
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
static U32 subscript(Body *x, U32 a, U32 site) {
    U32 b = comma_expression(x, expression(x, 1));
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
    const U32 type = value_type(a), pointed = pointed_type(type);
    const U32 target = unqualified(pointed), qualifiers = pointed & QUALIFIERS;
    const U64 stride = pointer_stride(type, site);
    const Node *base = ast + a;
    if (base->kind == A_VAR && x->v[base->value].mode == VAR_OBJECT && array_type(base->ty) &&
        !array_type(target) && !composite_value(target)) {
        U32 n = operator_ast(A_INDEX, qualifiers, target, b, 0, 0, site);
        ast[n].value = base->value;
        return n;
    }
    if (base->kind == A_VAR && x->v[base->value].mode == VAR_OBJECT &&
        ((type == TY_PCONST_UCHAR && base->value < x->f->nparam && ast[b].ty == TY_UINT) ||
         (type == TY_PUCHAR && base->value >= x->f->nparam && ast[b].ty == TY_ULONG))) {
        U32 n = operator_ast(A_BYTE_INDEX, qualifiers, target, b, 0, 0, site);
        ast[n].value = base->value;
        return n;
    }
    const U32 offset = operator_ast(A_POINTER_OP, '+', type, a, b, 0, site);
    ast[offset].value = (U32)stride;
    ast[offset].c = (U32)(stride >> 32);
    return dereference(offset, site);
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
#ifdef __wasm__
HOST_ALWAYS_INLINE
#endif
static inline U32 ordinary_operand(Body *x, U32 site, U32 kind) {
    ++pos;
    if (kind != T_ID) {
        const Tok *t = tok + site;
        return leaf_at(A_CONST, kind == T_NUMBER ? TY_INT : TY_UINT, t->value, 0, t->offset);
    }
    const int local = varno(x, site);
    return object_name(x, site, local, local < 0 ? find_data_reference(site) : -1);
}
static U32 postfix_expression(Body *x, U32 n, U32 kind, U32 context) {
    const int statement_root = context == STATEMENT_ROOT;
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
            const int update_root = context == FOR_UPDATE_ROOT;
            const int bare = (statement_root || update_root) && kind == T_ID && post == T_INC &&
                             ast[n].kind == A_VAR && !ast[n].op &&
                             x->v[ast[n].value].mode == VAR_OBJECT;
            if (statement_root && bare && plain_char_param(x, ast[n].value) &&
                (cur() == ',' || cur() == ';'))
                return byte_step(n, 0);
            if (bare && ast[n].ty == TY_ULONG && ast[n].value >= x->f->nparam) {
                if (update_root ? (cur() == ')' || cur() == ',')
                                : (cur() == ';' && site >= 2u && tok[site - 2].kind != ','))
                    return byte_step(n, STEP_ULONG_INC);
            }
            n = update_value(n, post, 1, site);
        } else
            break;
    }
    return n;
}
static U32 primary(Body *x, U32 context) {
    const U32 kind = cur(), origin = pos;
    U32 n = 0;
    if (kind == T_ID && tok[origin + 1u].kind == '(') {
        ++pos;
        const int local = varno(x, origin);
        if (local >= 0 && x->v[local].mode == VAR_FUNCTION_DECL) {
            const Var *v = x->v + local;
            ++pos;
            n = call_arguments(x, origin, A_CALL, v->offset, v->ty, 1);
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
            need(')', agg(ty) ? "expected ) after pair type" : "expected ) after type");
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
            n = comma_expression(x, expression(x, 1));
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
    return postfix_expression(x, n, kind, context);
}
static U32 char_view_argument(Body *x) {
    const U32 at = pos;
    /* Test the whole argument before binding either name. A nonmatch
     * must still be parsed at the opening parenthesis, including its
     * original first diagnostic. LOWER-BOUND.md, Named char-view offsets. */
    if (tok[at + 1].kind != T_CONST || tok[at + 2].kind != T_CHAR || tok[at + 3].kind != '*' ||
        tok[at + 4].kind != ')' || tok[at + 5].kind != T_ID)
        goto other;
    U32 end = at + 6;
    const int offset = tok[end].kind == '+';
    if (offset) {
        if (tok[end + 1].kind != T_ID) goto other;
        end += 2;
    }
    if (tok[end].kind != ',' && tok[end].kind != ')') goto other;
    const int base = varno(x, at + 5);
    if (base < 0 || (U32)base < x->f->nparam || x->v[base].ty != TY_PUCHAR ||
        x->v[base].mode != VAR_OBJECT)
        goto other;
    if (!offset) {
        pos = end;
        return leaf(A_VAR, TY_PCONST_CHAR, (U32)base);
    }
    const int index = varno(x, end - 1);
    if (index < 0 || x->v[index].ty != TY_ULONG || x->v[index].mode != VAR_OBJECT) goto other;
    pos = end;
    /* Only two independent homes are needed. Reuse A_BYTE_OFFSET's
     * full-width index load and add from the base home; no cast IR.
     * An exhausted arena is a real failure, never a grammar retry. */
    const U32 idx = leaf(A_VAR, TY_ULONG, (U32)index);
    if (!idx) return 0;
    return add_node(A_BYTE_OFFSET, TY_PCONST_CHAR, 0, idx, 0, 0, (U32)base,
                    tok[pos].offset & TOKEN_SITE_MASK);
other:
    return primary(x, NO_TYPE);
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
                child =
                    postfix_expression(x, compound_literal(x, qualified, operand), '(', NO_TYPE);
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
HOST_NOINLINE static U32 unary_expression(Body *x, U32 context, U32 site, U32 k) {
    ++count_depth;
    U32 n = 0;
    if (k == T_SIZEOF || k == T_ALIGNOF)
        n = size_operand(x, site);
    else if (k == '+' || k == '-' || k == '!' || k == '~' || k == T_INC || k == T_DEC) {
        const U32 operand = ++pos, a = unary(x);
        if (k == T_INC || k == T_DEC)
            n = update_value(a, k, 0, site);
        else if (context == IF_CONDITION_ROOT && k == '!' && !errmsg && a && pos == operand + 1u &&
                 cur() == ')' && ast[a].kind == A_VAR && !ast[a].op && ast[a].ty == TY_PUCHAR &&
                 ast[a].value >= x->f->nparam && x->v[ast[a].value].mode == VAR_OBJECT) {
            ast[a].op = '!';
            n = a;
        } else {
            if (k == '!')
                (void)scalar_value(a);
            else if (k == '~' || !floating_or_complex(ast[a].ty))
                integer_scalar(a);
            if (k == '+') {
                n = op_ast(A_CAST, 0, promote(ast[a].ty), a, 0, 0);
            } else
                n = operator_ast(A_UNARY, k, k == '!' ? TY_INT : promote(ast[a].ty), a, 0, 0, site);
        }
    } else if (take('*')) {
        const U32 a = unary(x);
        if (!errmsg) n = dereference(a, site);
    } else if (take('&')) {
        const U32 a = unary(x);
        if (!errmsg) {
            if (ast[a].kind == A_DEREF)
                n = op_ast(A_CAST, 0, value_type(ast[a].a), ast[a].a, 0, 0);
            else if (ast[a].kind == A_BIT_FIELD)
                fail(tok[site].offset, "cannot take the address of a bit-field");
            else if (register_place(x, a))
                fail(tok[site].offset, "cannot take the address of a register object");
            else if (lvalue(a) || function_type(ast[a].ty))
                n = operator_ast(A_ADDRESS, 0, pointer_to(lvalue_type(a)), a, 0, 0, site);
            else
                fail(tok[site].offset, "address-of requires an lvalue or function");
        }
    } else if (k == '(' && context == TY_PCONST_CHAR)
        n = char_view_argument(x);
    else
        n = primary(x, context);
    --count_depth;
    return n;
}
HOST_ALWAYS_INLINE static inline U32 unary_in(Body *x, U32 context) {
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
    return unary_expression(x, context, site, k);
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
    const U32 n = operator_ast(A_POINTER_OP, k, type, a, b, 0, site);
    ast[n].value = (U32)stride;
    ast[n].c = (U32)(stride >> 32);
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
#ifdef __wasm__
static inline int ends_expression(U32 kind) {
    return kind == ';' || kind == ')' || kind == ',' || kind == ']' || kind == ':';
}
#endif
U32 expression_in(Body *x, U32 min, U32 context) {
    if (errmsg) return 0;
    if (++count_depth > EXPRESSION_PARSE_DEPTH) {
        fail(tok[pos].offset, "expression nesting too deep");
        --count_depth;
        return 0;
    }
    U32 n = unary_in(x, context);
    while (!errmsg) {
        U32 k = cur(), p = precedence_of(k);
        if (!p || p < min) break;
        const U32 site = pos++;
        if (k == '?') {
            (void)scalar_value(n);
            U32 a = comma_expression(x, expression(x, 1));
            need(':', "expected : in conditional");
            U32 b = expression(x, p);
            const U32 left = value_type(a), right = value_type(b);
            if (pointer_type(left) || pointer_type(right)) {
                n = operator_ast(A_CHOICE, k, conditional_pointer(a, b, site), n, a, b, site);
                continue;
            }
            if (left == TY_VOID && right == TY_VOID) {
                n = operator_ast(A_CHOICE, k, TY_VOID, n, a, b, site);
                continue;
            }
            if (left == right && agg(left)) {
                n = operator_ast(A_CHOICE, k, left, n, a, b, site);
                continue;
            }
            /* The selected value uses the common type of both
             * arms, not the width or signedness of the control.
             * LOWER-BOUND.md, Backward byte search and scalar operations. */
            if (floating_operands(left, right))
                n = operator_ast(A_CHOICE, k, floating_arithmetic(k, left, right, site), n, a, b,
                                 site);
            else {
                integer_scalar(a);
                integer_scalar(b);
                n = operator_ast(A_CHOICE, k, errmsg ? TY_INT : usual_integer_type(left, right), n,
                                 a, b, site);
            }
            continue;
        }
#ifdef __wasm__
        /* A delimiter rules out both a postfix operator and another
         * infix operator. Account for the skipped expression and unary
         * levels before using the same operand constructor. */
        const U32 right_site = pos, right_kind = cur();
        U32 b;
        if ((right_kind == T_ID || number_kind(right_kind)) &&
            ends_expression(tok[right_site + 1u].kind) &&
            count_depth + 2u <= EXPRESSION_PARSE_DEPTH)
            b = ordinary_operand(x, right_site, right_kind);
        else
            b = expression(x, p + (p != 1));
#else
        U32 b = expression(x, p + (p != 1));
#endif
        if (p == 1) {
            Node *lhs = ast + n;
            const U32 ty = lhs->ty;
            if (k == T_ADD_EQ && !errmsg && n && b && ty == TY_PCONST_UCHAR && lhs->kind == A_VAR &&
                !lhs->op && ast[b].kind == A_CONST && ast[b].ty <= TY_UINT &&
                ast[b].value - 1u < 127u) {
                const U32 end = cur();
                const int formal = context == FOR_UPDATE_ROOT && lhs->value < x->f->nparam &&
                                   (end == ',' || end == ')');
                const int local = context == STATEMENT_ROOT && (end == ',' || end == ';') &&
                                  automatic_byte_cursor(x, lhs);
                /* Only a complete discarded root can update the
                 * private binding, not expose a writable pointer.
                 * LOWER-BOUND.md, Aligned byte cursors. */
                if (formal || local) {
                    n = byte_step(n, ast[b].value);
                    break;
                }
            }
            if (k == '=' && context == STATEMENT_ROOT && !errmsg && n && b && ty == TY_PUCHAR &&
                ast[b].ty == ty && lhs->kind == A_VAR && !lhs->op && lhs->value >= x->f->nparam &&
                x->v[lhs->value].mode == VAR_OBJECT && cur() == ';' && site >= 2u &&
                tok[site - 1].kind == T_ID && tok[site - 2].kind != ',') {
                /* The resolved leaf is live. Its ID ends a bare target;
                 * a preceding comma means the old char-step item. Reuse
                 * this unattached row without making an assignment value.
                 * LOWER-BOUND.md, Discarded mutable byte local rebinding. */
                lhs->kind = A_MUTABLE_ASSIGN;
                lhs->ty = TY_VOID;
                lhs->a = b;
                break;
            }
            if (!writable(n)) fail(tok[pos].offset, "assignment needs a writable lvalue");
            if (agg(ty) && k != '=') fail(tok[pos].offset, "compound assignment only for integers");
            const U32 right = ast[b].ty;
            const int shift = k == T_SHL_EQ || k == T_SHR_EQ;
            U64 stride = 0;
            U32 common = ty;
            if (k == '=')
                matches(b, ty);
            else if (ty <= TY_ULLONG && right <= TY_ULLONG)
                common = shift ? ty : usual_integer_type(ty, right);
            else if (pointer_type(ty)) {
                if (k != T_ADD_EQ && k != T_SUB_EQ)
                    fail(tok[site].offset, "invalid compound operation on a pointer");
                integer_scalar(b);
                stride = pointer_stride(ty, site);
                common = (U32)stride;
            } else {
                matches(b, ty);
                if (!errmsg) {
                    if (floating_operands(ty, right))
                        common = floating_arithmetic(k, ty, right, site);
                    else {
                        integer_scalar(n);
                        if (!errmsg) common = shift ? promote(ty) : usual_integer_type(ty, right);
                    }
                }
            }
            n = operator_ast(A_ASSIGN, k, ty, n, b, (U32)(stride >> 32), site);
            if (n) ast[n].value = common;
        } else {
            const U32 left = value_type(n), right = value_type(b);
            if (k == '-' && !errmsg && n && b && left == TY_PCONST_UCHAR &&
                right == TY_PCONST_UCHAR &&
                (automatic_byte_cursor(x, ast + n) || automatic_byte_cursor(x, ast + b))) {
                /* Byte stride is one. In one live allocation the
                 * full address delta is the signed LP64 difference.
                 * LOWER-BOUND.md, Aligned byte cursors. */
                n = op_ast(A_BINARY, k, TY_LONG, n, b, 0);
                if (n)
                    ast[n].value =
                        TY_LONG; /* subtraction carrier, not integer conversions of pointer types */
                continue;
            }
            if (!errmsg && n && b && k == '+' && left == context &&
                (right == TY_UINT || right == TY_LONG) &&
                (context == TY_PCONST_UCHAR || context == TY_PUCHAR) && ast[n].kind == A_VAR &&
                ast[n].value < x->f->nparam) {
                const U32 end = cur();
                if (end == ',' || end == ')') {
                    /* Only the root of this direct argument can
                     * keep an address. Its unattached variable node
                     * already holds the exact home and nominal type.
                     * LOWER-BOUND.md, Borrowed byte offsets at calls. */
                    ast[n].kind = A_BYTE_OFFSET;
                    ast[n].a = b;
                    break;
                }
            }
            if (p == 3 || p == 4) {
                (void)scalar_value(n);
                (void)scalar_value(b);
                n = operator_ast(A_BINARY, k, TY_INT, n, b, 0, site);
                continue;
            }
            if (left > TY_ULLONG || right > TY_ULLONG) {
                if (!errmsg && (pointer_type(left) || pointer_type(right))) {
                    n = pointer_operation(k, n, b, site);
                    continue;
                }
                if (floating_operands(left, right)) {
                    const U32 common = floating_arithmetic(k, left, right, site);
                    n = operator_ast(A_BINARY, k, p == 8 || p == 9 ? TY_INT : common, n, b, 0,
                                     site);
                    if (n) ast[n].value = common;
                    continue;
                }
                integer_scalar(n);
                integer_scalar(b);
            }
            if (p == 10) {
                /* Independently promoted operands. The count's type
                 * never participates in choosing the shifted type. */
                n = operator_ast(A_BINARY, k, promote(left), n, b, 0, site);
            } else {
                const U32 common = errmsg ? TY_INT : usual_integer_type(left, right);
                /* Pure bitwise constants have no arithmetic errors in
                 * a dead branch. Retain one node for formerly flat enum
                 * chains even when the source exceeds the tree capacity. */
                if (!errmsg && const_context && (k == '|' || k == '&' || k == '^') &&
                    integer_atom(ast + n) && integer_atom(ast + b)) {
                    const U64 left_bits = integer_bits(atom_value(ast + n), common);
                    const U64 right_bits = integer_bits(atom_value(ast + b), common);
                    const U64 v = k == '|'   ? left_bits | right_bits
                                  : k == '&' ? left_bits & right_bits
                                             : left_bits ^ right_bits;
                    na = n - 1;
                    n = integer_leaf(common, v, tok[site].offset);
                    continue;
                }
                n = operator_ast(A_BINARY, k, p == 8 || p == 9 ? TY_INT : common, n, b, 0, site);
                if (n) ast[n].value = common;
            }
        }
    }
    --count_depth;
    return n;
}
U32 comma_expression(Body *x, U32 left) {
    while (!errmsg && cur() == ',') {
        const U32 site = pos++;
        const U32 right = expression(x, 1);
        left = operator_ast(A_BINARY, ',', value_type(right), left, right, 0, site);
    }
    return left;
}
