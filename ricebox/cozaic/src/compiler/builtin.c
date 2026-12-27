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

static const struct {
    const char *name;
    U32 length, argument;
} bit_counts[] = {
#define BIT_COUNT(name, argument)                                                                  \
    { name, sizeof name - 1u, argument }
    BIT_COUNT("__builtin_ctz", TY_UINT),     BIT_COUNT("__builtin_ctzl", TY_ULONG),
    BIT_COUNT("__builtin_ctzll", TY_ULLONG), BIT_COUNT("__builtin_clz", TY_UINT),
    BIT_COUNT("__builtin_clzl", TY_ULONG),   BIT_COUNT("__builtin_clzll", TY_ULLONG),
#undef BIT_COUNT
};
U32 bit_count_argument_type(const U8 *text, U32 length) {
    for (U32 i = 0; i < sizeof bit_counts / sizeof *bit_counts; i++)
        if (length == bit_counts[i].length && word_equal(text, bit_counts[i].name, length))
            return bit_counts[i].argument;
    return NO_TYPE;
}
U32 bit_count_builtin(Body *x, U32 name, U32 argument) {
    const U32 child = cur() == ')' ? 0 : expression(x, 1);
    if (!errmsg && (!child || cur() == ','))
        fail(tok[name].offset, "bit count requires exactly one argument");
    need(')', "expected ) after builtin argument");
    if (!errmsg && !value_integer(ast[child].ty))
        fail(tok[name].offset, "bit count requires an integer argument");
    if (errmsg) return 0;
    const int leading = source[tok[name].offset + sizeof "__builtin_c" - 1u] == 'l';
    const U32 operand = op_ast(A_CAST, 0, argument, child, 0, 0);
    return op_ast(A_BIT_COUNT, leading ? COUNT_LEADING : COUNT_TRAILING, TY_INT, operand, 0, 0);
}
/* A copy of a constant size is expanded in place. */
U32 copy_builtin(Body *x, U32 name) {
    static const U32 types[2] = {TY_VOID, TY_VOID | QUAL_CONST};
    U32 places[2];
    for (U32 i = 0; i < 2; i++) {
        places[i] = expression(x, 1);
        matches(places[i], pointer_to(types[i]));
        need(',', "expected , after memory copy operand");
        if (errmsg) return 0;
    }
    U64 size;
    if (!integer_constant_expression(x, &size, 0, "memory copy requires a constant size")) return 0;
    need(')', "expected ) after memory copy operands");
    if (errmsg) return 0;
    return add_node(A_COPY, pointer_to(TY_VOID), 0, places[0], places[1], (U32)(size >> 32),
                    (U32)size, tok[name].offset);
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
