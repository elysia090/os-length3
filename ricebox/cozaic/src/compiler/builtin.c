#include "builtin.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "expression.h"
#include "constant.h"
#include "scope.h"
#include "declaration.h"
#include "tree.h"
#include "record.h"

U32 long_bit_count(U32 len, const U8 *text) {
    const U32 split = sizeof "__builtin_c" - 1u;
    if (len != sizeof "__builtin_clzll" - 1u) return 0;
    const U32 direction = text[split];
    if (direction != 'l' && direction != 't') return 0;
    if (!word_equal(text, "__builtin_c", split) || !word_equal(text + split + 1, "zll", 3))
        return 0;
    return direction == 'l' ? A_CLZLL : A_CTZLL;
}
U32 bit_count_argument(Body *x, U32 name, U32 kind) {
    const U32 child = cur() == ')' ? 0 : expression(x, 1);
    if (errmsg) return 0;
    if (!child || cur() == ',') {
        fail(tok[name].offset, kind == A_CTZ     ? "__builtin_ctz requires exactly one argument"
                               : kind == A_CTZLL ? "__builtin_ctzll requires exactly one argument"
                                                 : "__builtin_clzll requires exactly one argument");
        return 0;
    }
    if (!take(')')) {
        fail(tok[pos].offset, "expected ) after builtin argument");
        return 0;
    }
    if (!value_integer(ast[child].ty)) {
        fail(tok[name].offset, kind == A_CTZ     ? "__builtin_ctz requires an integer argument"
                               : kind == A_CTZLL ? "__builtin_ctzll requires an integer argument"
                                                 : "__builtin_clzll requires an integer argument");
        return 0;
    }
    return op_ast(kind, 0, TY_INT, child, 0, 0);
}
static const char copy_destination[] =
    "fixed byte copy requires & of a mutable unsigned long local";
const char copy_discard[] = "fixed byte copy requires a discarded expression statement";
static int copy_place(Body *x, int local, U32 exact_type) {
    if (cur() != T_ID) return -1;
    const int i = varno(x, pos);
    /* Parameters are the first live slots; scope rewinds drop only
     * later bindings. A place is not a source-valued pointer. */
    if (i < 0 || ((U32)i >= x->f->nparam) != local || x->v[i].mode != VAR_OBJECT) return -1;
    const U32 ty = x->v[i].ty;
    if (exact_type == NO_TYPE ? (ty != TY_U16 && ty != TY_UINT && ty != TY_ULONG)
                              : ty != exact_type)
        return -1;
    ++pos;
    return i;
}
static U32 copy_failure(const Tok *prior, const char *error) {
    fail(prior ? prior->offset : tok[pos].offset, prior ? copy_destination : error);
    return 0;
}
U32 copy_arguments(Body *x, U32 name) {
    if (errmsg) return 0;
    const int load = take('&');
    const Tok *dest = tok + pos;
    const int dst = copy_place(x, load, load ? NO_TYPE : TY_PUCHAR);
    if (dst < 0) return copy_failure(0, copy_destination);
    /* A dword local destination is provisional through the closing
     * ')'. Preserve its first failure without re-parsing.
     * LOWER-BOUND.md, Fixed-width byte copies. */
    const Tok *prior = load && x->v[dst].ty == TY_UINT ? dest : 0;
    if (!take(',')) return copy_failure(prior, "expected , after fixed byte copy destination");
    const char *source_error = load ? "fixed byte copy requires a const unsigned char * parameter"
                                    : "fixed byte store requires & of an unsigned scalar parameter";
    if (!load && !take('&')) return copy_failure(0, source_error);
    const int src = copy_place(x, 0, load ? TY_PCONST_UCHAR : NO_TYPE);
    if (src < 0) return copy_failure(prior, source_error);
    if (!take(',')) return copy_failure(prior, "expected , after fixed byte copy source");
    const U32 width = object_bytes(x->v[load ? dst : src].ty);
    const Tok *size = tok + pos;
    const U32 kind = size->kind;
    /* The fixed copy size is a literal of one of these small magnitudes. */
    if ((!number_kind(kind) && kind - T_LONG_NUMBER >= WIDE_TYPES) || size->value != width)
        return copy_failure(prior, width == 8u   ? "fixed byte copy requires literal size 8"
                                   : width == 4u ? "fixed byte copy requires literal size 4"
                                                 : "fixed byte copy requires literal size 2");
    ++pos;
    if (!take(')')) return copy_failure(prior, "expected ) after fixed byte copy arguments");
    /* TY_VOID is only a nonvalue fence. The C builtin returns a pointer,
     * which this statement-only effect never computes or exposes. */
    const U32 n = op_ast(A_COPY_FIXED, 0, TY_VOID, (U32)src, name, 0);
    if (n) ast[n].value = (U32)dst;
    return n;
}
U32 atomic_builtin_name(const U8 *text, U32 length) {
    static const char prefix[] = "__cozaic_atomic_";
    const U32 size = sizeof prefix - 1u;
    if (length <= size || !word_equal(text, prefix, size)) return ATOMIC_INVALID;
    text += size;
    length -= size;
#define ATOMIC_WORD(name, op)                                                                      \
    if (length == sizeof #name - 1u && word_equal(text, #name, length)) return op
    ATOMIC_WORD(load, ATOMIC_LOAD);
    ATOMIC_WORD(store, ATOMIC_STORE);
    ATOMIC_WORD(init, ATOMIC_INIT);
    ATOMIC_WORD(exchange, ATOMIC_EXCHANGE);
    ATOMIC_WORD(compare, ATOMIC_COMPARE);
    ATOMIC_WORD(add, ATOMIC_ADD);
    ATOMIC_WORD(sub, ATOMIC_SUB);
    ATOMIC_WORD(and, ATOMIC_AND);
    ATOMIC_WORD(or, ATOMIC_OR);
    ATOMIC_WORD(xor, ATOMIC_XOR);
    ATOMIC_WORD(is_lock_free, ATOMIC_IS_LOCK_FREE);
    ATOMIC_WORD(thread_fence, ATOMIC_THREAD_FENCE);
    ATOMIC_WORD(signal_fence, ATOMIC_SIGNAL_FENCE);
#undef ATOMIC_WORD
    return ATOMIC_INVALID;
}
U32 atomic_builtin(Body *x, U32 site, U32 op) {
    const int fence = op >= ATOMIC_THREAD_FENCE;
    const U32 count = fence || op == ATOMIC_IS_LOCK_FREE       ? 1u
                      : op == ATOMIC_COMPARE                   ? 5u
                      : op == ATOMIC_LOAD || op == ATOMIC_INIT ? 2u
                                                               : 3u;
    U32 args[5];
    for (U32 i = 0; i < count && !errmsg; i++) {
        if (i) need(',', "expected , between atomic arguments");
        if (errmsg) break;
        args[i] = expression(x, 2);
    }
    need(')', "expected ) after atomic arguments");
    if (errmsg) return 0;
    if (fence) {
        integer_scalar(args[0]);
        ast[args[0]].next = 0;
        return operator_ast(A_ATOMIC, op, TY_VOID, 0, 0, args[0], site);
    }
    const U32 pointer = value_type(args[0]),
              target = pointer_type(pointer) ? pointed_type(pointer) : NO_TYPE;
    if (target == NO_TYPE || !(target & QUAL_ATOMIC)) {
        fail(tok[site].offset, "atomic operation requires a pointer to an atomic object");
        return 0;
    }
    const U32 type = unqualified(target);
    if ((agg(type) && !complete_record(type, site)) || (enum_type(type) && !complete_enum(type))) {
        fail(tok[site].offset, "atomic operation requires a complete object type");
        return 0;
    }
    const int load = op == ATOMIC_LOAD, query = op == ATOMIC_IS_LOCK_FREE;
    if (!load && !query && (target & QUAL_CONST)) {
        fail(tok[site].offset, "atomic operation requires a writable object");
        return 0;
    }
    const U32 order = load ? 1u : op == ATOMIC_COMPARE ? 3u : 2u;
    for (U32 i = order; i < count; i++) integer_scalar(args[i]);
    U32 value = 0, expected = 0;
    if (op == ATOMIC_COMPARE) {
        const U32 p = value_type(args[1]);
        if (!pointer_type(p) || !compatible_type(pointed_type(p), type)) {
            fail(tok[site].offset, "atomic compare requires a pointer to the expected value type");
            return 0;
        }
        expected = args[1];
        value = args[2];
        matches(value, type);
    } else if (op >= ATOMIC_ADD && op <= ATOMIC_XOR) {
        if ((!value_integer(type) || type == TY_BOOL) &&
            !(pointer_type(type) && op <= ATOMIC_SUB)) {
            fail(tok[site].offset, "invalid atomic fetch operand type");
            return 0;
        }
        if (pointer_type(type)) (void)pointer_stride(type, site);
        value = args[1];
        integer_scalar(value);
    } else if (!load && !query) {
        value = args[1];
        matches(value, type);
    }
    const U32 result = op == ATOMIC_STORE || op == ATOMIC_INIT ? TY_VOID
                       : query || op == ATOMIC_COMPARE         ? TY_BOOL
                                                               : type;
    const U32 id =
        operator_ast(A_ATOMIC, op, result, args[0], value, order < count ? args[order] : 0, site);
    if (id) {
        ast[id].value = type;
        if (expected) ast[args[0]].next = expected;
        if (op == ATOMIC_COMPARE) ast[args[order]].next = args[order + 1u];
        if (order < count) ast[args[count - 1u]].next = 0;
    }
    return id;
}
U32 complex_constructor(Body *x, U32 site) {
    complex_values = 1;
    const U32 real = expression(x, 2);
    need(',', "expected imaginary component");
    const U32 imag = expression(x, 2);
    need(')', "expected ) after complex components");
    const U32 type = value_type(real);
    if (!floating_type(type) || type != value_type(imag))
        fail(tok[site].offset, "complex components require the same real floating type");
    return errmsg ? 0
                  : operator_ast(A_COMPLEX, 0, type + TY_FLOAT_COMPLEX - TY_FLOAT, real, imag, 0,
                                 site);
}
static int va_list_operand(U32 node, U32 site) {
    const U32 type = value_type(node);
    if (va_record && pointer_type(type) && pointed_type(type) == va_record) return 1;
    fail(tok[site].offset, "variadic builtin requires a va_list operand");
    return 0;
}
U32 variadic_builtin(Body *x, U32 name, U32 op) {
    const U32 list = expression(x, 1);
    if (errmsg || !va_list_operand(list, name)) return 0;
    U32 type = TY_VOID, source_list = 0;
    if (op != A_VA_END) need(',', "expected second variadic builtin operand");
    if (op == A_VA_ARG) {
        type = unqualified(type_name(x, NO_TYPE));
        if ((!value_integer(type) && !floating_or_complex(type) && !pointer_type(type) &&
             !agg(type)) ||
            (agg(type) && !complete_record(type, name)))
            fail(tok[name].offset, "va_arg requires a complete object type after promotion");
    } else if (op == A_VA_COPY) {
        source_list = expression(x, 1);
        (void)va_list_operand(source_list, name);
    } else if (op == A_VA_START) {
        const U32 last = need(T_ID, "va_start requires the last named parameter");
        if (!x || signatures[x->f->signature - SIGNATURE_BASE].style != SIG_VARIADIC ||
            varno(x, last) != (int)x->f->nparam - 1)
            fail(tok[name].offset,
                 "va_start requires the last named parameter of a variadic function");
    }
    need(')', "expected ) after variadic builtin");
    return errmsg ? 0 : operator_ast(op, 0, type, list, source_list, 0, name);
}
U32 offsetof_expression(Body *x, U32 name) {
    U32 type = unqualified(type_name(x, NO_TYPE));
    need(',', "expected , in offsetof");
    U64 offset = 0;
    do {
        const U32 field = need(T_ID, "expected member name in offsetof");
        MemberPath path;
        if (errmsg) return 0;
        if (!agg(type) || !complete_record(type, field) || !find_member(type, field, &path)) {
            fail(tok[field].offset, "offsetof requires a member of a complete record");
            return 0;
        }
        if (members[path.member - 1u].flags & MEMBER_BIT_FIELD) {
            fail(tok[field].offset, "offsetof cannot name a bit-field");
            return 0;
        }
        offset += path.offset;
        type = unqualified(path.type);
        while (take('[')) {
            const U32 site = pos;
            U64 index;
            if (!array_type(type)) {
                fail(tok[site].offset, "offsetof index requires an array");
                return 0;
            }
            if (!integer_constant_expression(x, &index, 0, "expected constant offsetof index"))
                return 0;
            need(']', "expected ] after offsetof index");
            type = unqualified(pointed_type(type));
            offset += index * object_size(type);
        }
    } while (!errmsg && take('.'));
    need(')', "expected ) after offsetof");
    return integer_leaf(TY_ULONG, offset, tok[name].offset);
}
