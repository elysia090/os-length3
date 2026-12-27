#include "constant.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "expression.h"
#include "literal.h"
#include "scope.h"
#include "declaration.h"
#include "static-object.h"
#include "tree.h"
#include "complex-constant.h"

U32 const_context;
int complex_values;
/* Required constant contexts use the already typed expression tree.
 * Dead operands still have to be integer constant expressions, but
 * are never evaluated for arithmetic errors. All arithmetic here uses
 * unsigned host values and checks the target's signed range. */
static U64 shift_constant(const Node *n, U64 left, U64 count) {
    const U32 type = n->ty, width = integer_width(type);
    if (count >= width) {
        fail(ast[n->b].site, "constant shift count is outside the left operand width");
        return 0;
    }
    if (n->op == T_SHL) {
        if (!unsigned_integer(type) && (left >> 63 || left > (integer_mask(type) >> 1) >> count)) {
            fail(ast[n->a].site, "signed constant shift is outside the result type");
            return 0;
        }
        return integer_bits(left << count, type);
    }
    U64 value = left >> count;
    if (count && !unsigned_integer(type) && (left >> 63)) value |= ~0ull << (64u - count);
    return integer_bits(value, type);
}
static U64 constant_overflow(const Node *n) {
    fail(n->site, "signed integer overflow in constant expression");
    return 0;
}
static U64 binary_constant(const Node *n, U64 a, U64 b) {
    if (n->op == T_SHL || n->op == T_SHR) return shift_constant(n, a, b);
    const U32 type = n->value;
    const int sign = !unsigned_integer(type);
    a = integer_bits(a, type);
    b = integer_bits(b, type);
    const U64 high = 1ull << 63;
    const U64 comparison = sign ? high : 0u;
    switch (n->op) {
    case T_EQ: return a == b;
    case T_NE: return a != b;
    case '<': return (a ^ comparison) < (b ^ comparison);
    case '>': return (a ^ comparison) > (b ^ comparison);
    case T_LE: return (a ^ comparison) <= (b ^ comparison);
    case T_GE: return (a ^ comparison) >= (b ^ comparison);
    case '&': return a & b;
    case '|': return a | b;
    case '^': return a ^ b;
    case '+':
    case '-': {
        const int subtract = n->op == '-';
        const U64 result = integer_bits(subtract ? a - b : a + b, type);
        const U64 overflow = (subtract ? a ^ b : a ^ ~b) & (a ^ result);
        return sign && (overflow & high) ? constant_overflow(n) : result;
    }
    case '*':
    case '/':
    case '%': {
        const U64 min = (integer_mask(type) >> 1) + 1;
        const int neg_a = sign && (a & high), neg_b = sign && (b & high);
        const U64 x = neg_a ? 0ull - a : a, y = neg_b ? 0ull - b : b;
        if (n->op == '*') {
            if (sign && y && x > (min - ((neg_a ^ neg_b) == 0)) / y) return constant_overflow(n);
            return integer_bits(neg_a ^ neg_b ? 0ull - x * y : x * y, type);
        }
        if (!y) {
            fail(n->site, "division by zero in constant expression");
            return 0;
        }
        if (sign && x == min && neg_a && b == ~0ull) return constant_overflow(n);
        if (n->op == '%') return integer_bits(neg_a ? 0ull - x % y : x % y, type);
        return integer_bits(neg_a ^ neg_b ? 0ull - x / y : x / y, type);
    }
    default: fail(n->site, "unsupported operator in constant expression"); return 0;
    }
}
static U64 unary_constant(const Node *n, U64 value) {
    if (n->op == '!') return value == 0;
    if (n->op == '~') return integer_bits(~value, n->ty);
    if (!unsigned_integer(n->ty) && value == ~(integer_mask(n->ty) >> 1))
        return constant_overflow(n);
    return integer_bits(0ull - value, n->ty);
}
RealBits cast_constant(RealBits value, U32 from, U32 to, U32 site) {
    if (from == to) return value;
    const int source_real = floating_type(from), target_real = floating_type(to);
    if (!source_real && !target_real) return (RealBits){integer_bits(value.bits, to), 0};
    if (to == TY_BOOL) return (RealBits){(U64)constant_truth(from, value), 0};
    UnpackedReal a;
    if (source_real)
        a = unpack_real(from, value);
    else {
        const int negative = !unsigned_integer(from) && (value.bits >> 63) != 0;
        a = (UnpackedReal){negative ? 0ull - value.bits : value.bits, 0, negative, REAL_FINITE};
    }
    if (target_real) {
        if (a.kind != REAL_FINITE) return real_special(to, a.kind, a.negative);
        magnitude_set(&real_left, a.magnitude);
        magnitude_set(&real_right, 1);
        return round_real(&real_left, &real_right, to, a.scale, a.negative, 0);
    }
    U64 bits = 0;
    if (a.kind != REAL_FINITE ||
        (a.magnitude && a.scale >= 0 && (a.scale >= 64 || a.magnitude > (~0ULL >> (U32)a.scale)))) {
        fail(site, "floating constant is outside the destination integer range");
        return value;
    }
    if (a.magnitude && a.scale >= 0)
        bits = a.magnitude << (U32)a.scale;
    else if (a.scale > -64 && a.magnitude)
        bits = a.magnitude >> (U32)-a.scale;
    const U64 mask = integer_mask(to);
    const int uns = unsigned_integer(to);
    const U64 limit = uns ? mask : (mask >> 1) + (U32)a.negative;
    if (bits > limit || (uns && a.negative && bits))
        fail(site, "floating constant is outside the destination integer range");
    return (RealBits){integer_bits(a.negative ? 0ull - bits : bits, to), 0};
}
RealBits unary_arithmetic_constant(const Node *n, RealBits operand) {
    const U32 type = ast[n->a].ty;
    if (n->op == '!') return (RealBits){(U64)!constant_truth(type, operand), 0};
    if (floating_type(type)) return flip_real_sign(type, operand);
    return (RealBits){unary_constant(n, operand.bits), 0};
}
RealBits binary_arithmetic_constant(const Node *n, RealBits left, RealBits right) {
    const U32 op = n->op, a = ast[n->a].ty, b = ast[n->b].ty, type = n->value;
    if (op == T_LOG_AND)
        return (RealBits){(U64)(constant_truth(a, left) && constant_truth(b, right)), 0};
    if (op == T_LOG_OR)
        return (RealBits){(U64)(constant_truth(a, left) || constant_truth(b, right)), 0};
    if (!floating_type(type)) return (RealBits){binary_constant(n, left.bits, right.bits), 0};
    left = cast_constant(left, a, type, n->site);
    right = cast_constant(right, b, type, n->site);
    if (op == '+' || op == '-' || op == '*' || op == '/')
        return arithmetic_real(type, op, left, right);
    return (RealBits){(U64)compare_real_constants(type, op, left, right), 0};
}
typedef struct {
    U64 left;
    U32 id;
    U16 exponent;
    U8 phase, live : 1, select_left : 1;
} ConstantFrame;
/* A long flat expression creates a deep left spine. Walk the typed tree
 * with an explicit path. A pointer difference inside a constant starts
 * a nested walk above the current one. */
static ConstantFrame constant_path[CONSTANT_DEPTH];
static U32 constant_depth;
RealBits evaluate_arithmetic(U32 root, const char *required, int real_operands) {
    if (!root || errmsg) return (RealBits){0};
    const U32 base = constant_depth;
    ConstantFrame *const path = constant_path + base;
    U32 depth = 0;
    RealBits result = {0};
    if (base < CONSTANT_DEPTH) path[depth++] = (ConstantFrame){.id = root, .live = 1};
    while (depth && !errmsg) {
        ConstantFrame *const frame = path + depth - 1;
        const Node *const n = ast + frame->id;
        const int live = frame->live;
        int demand = live;
        U32 child = 0;
        if (!value_integer(n->ty) && !(real_operands && floating_type(n->ty))) {
            fail(n->site, required);
            break;
        }
        switch (n->kind) {
        case A_CONST: result = (RealBits){live ? atom_value(n) : 0, 0}; break;
        case A_REAL: result = live ? real_node(n) : (RealBits){0}; break;
        case A_POINTER_OP:
            result = (RealBits){0};
            if (live && !constant_pointer_difference(n, &result.bits)) fail(n->site, required);
            break;
        case A_CAST:
            /* C17 admits a floating literal directly under an integer cast
             * in an integer constant expression, including array bounds. */
            if (ast[n->a].kind == A_REAL && !real_operands) {
                result = live ? cast_constant(real_node(ast + n->a), ast[n->a].ty, n->ty, n->site)
                              : (RealBits){0};
            } else if (!frame->phase) {
                frame->phase = 1;
                child = n->a;
            } else
                result = live ? cast_constant(result, ast[n->a].ty, n->ty, n->site) : (RealBits){0};
            break;
        case A_UNARY:
            if (!frame->phase) {
                frame->phase = 1;
                child = n->a;
            } else
                result = live ? unary_arithmetic_constant(n, result) : (RealBits){0};
            break;
        case A_CHOICE:
            if (!frame->phase) {
                frame->phase = 1;
                child = n->a;
            } else if (frame->phase == 1) {
                frame->phase = 2;
                frame->select_left = constant_truth(ast[n->a].ty, result) != 0;
                child = n->b;
                demand = live && frame->select_left;
            } else if (frame->phase == 2) {
                frame->phase = 3;
                frame->left = result.bits;
                frame->exponent = result.exponent;
                child = n->c;
                demand = live && !frame->select_left;
            } else if (!live)
                result = (RealBits){0};
            else if (frame->select_left)
                result = cast_constant((RealBits){frame->left, frame->exponent}, ast[n->b].ty,
                                       n->ty, n->site);
            else
                result = cast_constant(result, ast[n->c].ty, n->ty, n->site);
            break;
        case A_BINARY:
            if (!frame->phase) {
                frame->phase = 1;
                child = n->a;
            } else if (frame->phase == 1) {
                frame->phase = 2;
                frame->left = result.bits;
                frame->exponent = result.exponent;
                child = n->b;
                if (n->op == T_LOG_AND)
                    demand = live && constant_truth(ast[n->a].ty, result);
                else if (n->op == T_LOG_OR)
                    demand = live && !constant_truth(ast[n->a].ty, result);
            } else
                result = live ? binary_arithmetic_constant(
                                    n, (RealBits){frame->left, frame->exponent}, result)
                              : (RealBits){0};
            break;
        default: fail(n->site, required); break;
        }
        if (!child) {
            --depth;
            continue;
        }
        if (base + depth == CONSTANT_DEPTH) {
            fail(n->site, "expression too complex");
            break;
        }
        path[depth++] = (ConstantFrame){.id = child, .live = demand != 0};
        constant_depth = base + depth;
    }
    constant_depth = base;
    return result;
}
U32 fold_constant(U32 id) {
    if (errmsg || !id) return id;
    const Node *n = ast + id;
    const int binary = n->kind == A_BINARY;
    if (!value_integer(n->ty) || !integer_atom(ast + n->a) || (binary && !integer_atom(ast + n->b)))
        return id;
    const RealBits left = {atom_value(ast + n->a), 0};
    const RealBits right = {binary ? atom_value(ast + n->b) : 0, 0};
    const U32 prior = at_error;
    const RealBits result = binary              ? binary_arithmetic_constant(n, left, right)
                            : n->kind == A_CAST ? cast_constant(left, ast[n->a].ty, n->ty, n->site)
                                                : unary_arithmetic_constant(n, left);
    if (errmsg) {
        errmsg = 0;
        at_error = prior;
        return id;
    }
    const U32 ty = n->ty, site = n->site, first = n->a;
    if (id == na && first + 1u + (U32)binary == id) na = first - 1u; /* reuse the operand rows */
    return integer_leaf(ty, result.bits, site);
}
RealBits arithmetic_initializer(U32 root, U32 type) {
    const char *required = floating_type(type) ? "expected scalar arithmetic initializer"
                                               : "expected scalar integer initializer";
    const Node *n = ast + root;
    if (complex_values && !errmsg && root && !integer_atom(n) && n->kind != A_REAL)
        return complex_initializer(root, type).real;
    const RealBits result = !errmsg && root && integer_atom(n) ? (RealBits){atom_value(n), 0}
                            : !errmsg && n->kind == A_REAL     ? real_node(n)
                                                           : evaluate_arithmetic(root, required, 1);
    if (errmsg) return (RealBits){0};
    return cast_constant(result, n->ty, type, n->site);
}
U64 file_integer_initializer(U32 type) {
    const U32 mark = na;
    ++const_context;
    const U32 n = expression(0, 2);
    --const_context;
    const U64 bits = arithmetic_initializer(n, type).bits;
    na = mark;
    return bits;
}
int integer_constant_expression(Body *x, U64 *value, U32 *type, const char *required) {
    const U32 mark = na;
    ++const_context;
    const U32 n = expression(x, 2);
    --const_context;
    const U64 bits = evaluate_constant(n, required);
    if (type) *type = ast[n].ty;
    *value = bits;
    na = mark;
    return !errmsg;
}
/* An int or unsigned int token followed by the closing
 * bracket needs neither an expression tree nor constant evaluation. */
int array_designator(Body *x, U64 *index) {
    const Tok *t = tok + pos;
    if (!errmsg && number_kind(t->kind) && tok[pos + 1u].kind == ']' && na + 1u < LIM_AST &&
        count_depth + 2u <= EXPRESSION_PARSE_DEPTH) {
        U64 value = t->value;
        if (t->kind == T_NUMBER && (value >> 31)) value |= ~0ull << 32;
        *index = value;
        ++pos;
        return 1;
    }
    return integer_constant_expression(x, index, 0, "expected constant array designator");
}
int array_bound(Body *x, U64 *extent, U32 *node) {
    static const char required[] = "expected constant array length";
    const U32 mark = na, previous_error = at_error;
    ++const_context;
    const U32 bound = expression(x, 2);
    --const_context;
    if (errmsg) return 0;
    integer_scalar(bound);
    if (errmsg) return 0;
    *extent = evaluate_constant(bound, required);
    if (errmsg == required && (x || parameter_scope)) {
        errmsg = 0;
        at_error = previous_error;
        *extent = ARRAY_PROTOTYPE;
        if (parameter_scope && !capture_parameters) {
            ++nprototype_extents;
            na = mark;
        } else
            *node = bound;
        return 1;
    }
    na = mark;
    return !errmsg;
}
