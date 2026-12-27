#include "complex-constant.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "constant.h"
#include "literal.h"
#include "static-object.h"
#include "tree.h"

static U32 real_component_type(U32 type) {
    return complex_type(type) ? complex_component(type) : type;
}
static int complex_constant_truth(U32 type, ComplexBits value) {
    const U32 real = real_component_type(type);
    return constant_truth(real, value.real) ||
           (complex_type(type) && constant_truth(real, value.imag));
}
ComplexBits cast_complex_constant(ComplexBits value, U32 from, U32 to, U32 site) {
    if (to == TY_BOOL) return (ComplexBits){.real = {(U64)complex_constant_truth(from, value), 0}};
    const U32 source = real_component_type(from), target = real_component_type(to);
    const RealBits real = cast_constant(value.real, source, target, site);
    const RealBits imag = complex_type(from) && complex_type(to)
                              ? cast_constant(value.imag, source, target, site)
                              : (RealBits){0};
    return (ComplexBits){real, imag};
}
static RealBits scale_constant(U32 type, RealBits value, I32 scale) {
    const UnpackedReal u = unpack_real(type, value);
    if (u.kind != REAL_FINITE || !u.magnitude) return value;
    magnitude_set(&real_left, u.magnitude);
    magnitude_set(&real_right, 1);
    return round_real(&real_left, &real_right, type, u.scale + scale, u.negative, 0);
}
static I32 component_exponent(UnpackedReal value) {
    return value.magnitude ? value.scale + 63 - (I32)__builtin_clzll(value.magnitude) : -32768;
}
static I32 pair_exponent(U32 type, ComplexBits value) {
    const I32 a = component_exponent(unpack_real(type, value.real));
    const I32 b = component_exponent(unpack_real(type, value.imag));
    const I32 max = a > b ? a : b;
    return max == -32768 ? 0 : max;
}
static ComplexBits scale_pair(U32 type, ComplexBits value, I32 scale) {
    const RealBits real = scale_constant(type, value.real, scale);
    const RealBits imag = scale_constant(type, value.imag, scale);
    return (ComplexBits){real, imag};
}
static ComplexBits complex_products(U32 type, ComplexBits a, ComplexBits b, int divide) {
    const RealBits arbr = arithmetic_real(type, '*', a.real, b.real);
    const RealBits aibi = arithmetic_real(type, '*', a.imag, b.imag);
    const RealBits aibr = arithmetic_real(type, '*', a.imag, b.real);
    const RealBits arbi = arithmetic_real(type, '*', a.real, b.imag);
    const RealBits real = arithmetic_real(type, divide ? '+' : '-', arbr, aibi);
    const RealBits imag = arithmetic_real(type, divide ? '-' : '+', aibr, arbi);
    return (ComplexBits){real, imag};
}
static int pair_has_class(U32 type, ComplexBits value, enum RealClass kind) {
    return unpack_real(type, value.real).kind == kind || unpack_real(type, value.imag).kind == kind;
}
static RealBits normalize_infinity(U32 type, RealBits value, int has_infinity) {
    const UnpackedReal u = unpack_real(type, value);
    if (has_infinity || u.kind == REAL_NAN) {
        const RealFormat f = real_format(type);
        return u.kind == REAL_INFINITY
                   ? pack_real(type, 1ULL << (f.precision - 1u), f.bias, u.negative)
                   : pack_real(type, 0, 0, u.negative);
    }
    return value;
}
static ComplexBits normalize_infinities(U32 type, ComplexBits value) {
    const int infinite = pair_has_class(type, value, REAL_INFINITY);
    return (ComplexBits){normalize_infinity(type, value.real, infinite),
                         normalize_infinity(type, value.imag, infinite)};
}
static ComplexBits multiply_pair(U32 type, ComplexBits value, RealBits factor) {
    return (ComplexBits){arithmetic_real(type, '*', value.real, factor),
                         arithmetic_real(type, '*', value.imag, factor)};
}
static ComplexBits complex_multiplicative_constant(U32 type, U32 op, ComplexBits a, ComplexBits b) {
    const U32 work = TY_LDOUBLE;
    const U32 source = type + TY_FLOAT_COMPLEX - TY_FLOAT;
    a = cast_complex_constant(a, source, TY_LDOUBLE_COMPLEX, 0);
    b = cast_complex_constant(b, source, TY_LDOUBLE_COMPLEX, 0);
    const int ai = pair_has_class(work, a, REAL_INFINITY),
              bi = pair_has_class(work, b, REAL_INFINITY);
    const int an = pair_has_class(work, a, REAL_NAN), bn = pair_has_class(work, b, REAL_NAN);
    const int zero = !complex_constant_truth(TY_LDOUBLE_COMPLEX, b);
    const RealBits infinity = real_special(work, REAL_INFINITY, 0);
    ComplexBits out;
    if (!ai && !bi && !an && !bn && (op == '*' || !zero)) {
        const I32 exp_a = pair_exponent(work, a), exp_b = pair_exponent(work, b);
        a = scale_pair(work, a, -exp_a);
        b = scale_pair(work, b, -exp_b);
        out = complex_products(work, a, b, op == '/');
        if (op == '/') {
            const RealBits c = arithmetic_real(work, '*', b.real, b.real);
            const RealBits d = arithmetic_real(work, '*', b.imag, b.imag);
            const RealBits divisor = arithmetic_real(work, '+', c, d);
            out.real = arithmetic_real(work, '/', out.real, divisor);
            out.imag = arithmetic_real(work, '/', out.imag, divisor);
        }
        out = scale_pair(work, out, op == '/' ? exp_a - exp_b : exp_a + exp_b);
    } else if (op == '*') {
        out = complex_products(work, a, b, 0);
        if ((ai || bi) && unpack_real(work, out.real).kind == REAL_NAN &&
            unpack_real(work, out.imag).kind == REAL_NAN)
            out = multiply_pair(work,
                                complex_products(work, normalize_infinities(work, a),
                                                 normalize_infinities(work, b), 0),
                                infinity);
    } else if (zero && (unpack_real(work, a.real).kind != REAL_NAN ||
                        unpack_real(work, a.imag).kind != REAL_NAN)) {
        out = multiply_pair(work, a,
                            unpack_real(work, b.real).negative ? flip_real_sign(work, infinity)
                                                               : infinity);
    } else if (ai && !bi && !bn) {
        out = multiply_pair(work, complex_products(work, normalize_infinities(work, a), b, 1),
                            infinity);
    } else if (bi && !ai && !an) {
        out = multiply_pair(work, complex_products(work, a, normalize_infinities(work, b), 1),
                            (RealBits){0});
    } else {
        const RealBits nan = real_special(work, REAL_NAN, 0);
        out = (ComplexBits){nan, nan};
    }
    return cast_complex_constant(out, TY_LDOUBLE_COMPLEX, source, 0);
}
static ComplexBits complex_binary_constant(const Node *n, ComplexBits a, ComplexBits b) {
    const U32 left = ast[n->a].ty, right = ast[n->b].ty, type = n->value, op = n->op;
    if (op == T_LOG_AND || op == T_LOG_OR) {
        const int l = complex_constant_truth(left, a), r = complex_constant_truth(right, b);
        return (ComplexBits){.real = {(U64)(op == T_LOG_AND ? l && r : l || r), 0}};
    }
    if (!complex_type(type))
        return (ComplexBits){.real = binary_arithmetic_constant(n, a.real, b.real)};
    const U32 real = complex_component(type);
    a = cast_complex_constant(a, left, type, n->site);
    b = cast_complex_constant(b, right, type, n->site);
    if (op == T_EQ || op == T_NE) {
        const int equal = compare_real_constants(real, T_EQ, a.real, b.real) &&
                          compare_real_constants(real, T_EQ, a.imag, b.imag);
        return (ComplexBits){.real = {(U64)(op == T_EQ ? equal : !equal), 0}};
    }
    const int lc = complex_type(left), rc = complex_type(right);
    if ((op == '*' && lc && rc) || (op == '/' && rc))
        return complex_multiplicative_constant(real, op, a, b);
    const RealBits re = arithmetic_real(real, op, a.real, b.real);
    if (op == '+' || op == '-') {
        const RealBits im = lc && rc    ? arithmetic_real(real, op, a.imag, b.imag)
                            : lc        ? a.imag
                            : op == '-' ? flip_real_sign(real, b.imag)
                                        : b.imag;
        return (ComplexBits){re, im};
    }
    return (ComplexBits){re, arithmetic_real(real, op, lc ? a.imag : a.real, rc ? b.imag : b.real)};
}
/* Match the ordinary constant evaluator's bounded walk and its lazy
 * conditional, while retaining both components only for complex TUs. */
typedef struct {
    U16 id;
    U8 phase, live, selected;
} ComplexFrame;
ComplexBits evaluate_complex_constant(U32 root, U32 count, const char *required) {
    /* A flat left-associated expression needs path entries, and saves
     * operands only while visiting a right child. Those visits follow
     * the parser's bounded recursive depth. */
    ComplexFrame frames[count ? count : 1u];
    ComplexBits left[EXPRESSION_PARSE_DEPTH + 1u];
    U32 depth = 1, saved = 0;
    ComplexBits result = {0};
    frames[0] = (ComplexFrame){.id = (U16)root, .live = 1};
    while (depth && !errmsg) {
        ComplexFrame *f = frames + depth - 1u;
        const Node *n = ast + f->id;
        const U32 a = n->a, b = n->b;
        U32 child = 0;
        int live = f->live;
        if (!value_integer(n->ty) && !floating_or_complex(n->ty)) {
            fail(n->kind == A_CALL ? n->op & TOKEN_SITE_MASK : n->site, required);
            break;
        }
        switch (n->kind) {
        case A_CONST:
        case A_CONST64: result = (ComplexBits){.real = {live ? atom_value(n) : 0, 0}}; break;
        case A_REAL: result = (ComplexBits){.real = live ? real_node(n) : (RealBits){0}}; break;
        case A_POINTER_OP:
            result = (ComplexBits){0};
            if (live && !constant_pointer_difference(n, &result.real.bits)) fail(n->site, required);
            break;
        case A_CAST:
        case A_WIDTH_CAST:
            if (!f->phase) {
                f->phase = 1;
                child = a;
            } else if (live)
                result = cast_complex_constant(result, ast[a].ty, n->ty, n->site);
            break;
        case A_UNARY:
            if (!f->phase) {
                f->phase = 1;
                child = a;
            } else if (live) {
                if (n->op == '!')
                    result =
                        (ComplexBits){.real = {(U64)!complex_constant_truth(ast[a].ty, result), 0}};
                else if (complex_type(n->ty)) {
                    const U32 real = complex_component(n->ty);
                    result = (ComplexBits){flip_real_sign(real, result.real),
                                           flip_real_sign(real, result.imag)};
                } else
                    result = (ComplexBits){.real = unary_arithmetic_constant(n, result.real)};
            }
            break;
        case A_CHOICE:
            if (!f->phase) {
                f->phase = 1;
                child = a;
            } else if (f->phase == 1) {
                f->phase = 2;
                f->selected = (U8)complex_constant_truth(ast[a].ty, result);
                child = b;
                live = live && f->selected;
            } else if (f->phase == 2) {
                if (saved == sizeof left / sizeof *left) {
                    fail(n->site, "complex constant nesting too deep");
                    break;
                }
                f->phase = 3;
                left[saved++] = result;
                child = n->c;
                live = live && !f->selected;
            } else {
                const ComplexBits value = left[--saved];
                if (live) {
                    const U32 selected = f->selected ? b : n->c;
                    result = cast_complex_constant(f->selected ? value : result, ast[selected].ty,
                                                   n->ty, n->site);
                }
            }
            break;
        case A_COMPLEX:
        case A_BINARY:
            if (!f->phase && a) {
                f->phase = 1;
                child = a;
            } else if (f->phase <= 1) {
                if (saved == sizeof left / sizeof *left) {
                    fail(n->site, "complex constant nesting too deep");
                    break;
                }
                left[saved++] = f->phase ? result : (ComplexBits){0};
                f->phase = 2;
                child = b;
                if (n->op == T_LOG_AND)
                    live = live && complex_constant_truth(ast[a].ty, result);
                else if (n->op == T_LOG_OR)
                    live = live && !complex_constant_truth(ast[a].ty, result);
            } else {
                const ComplexBits value = left[--saved];
                if (live)
                    result = n->kind == A_COMPLEX ? (ComplexBits){value.real, result.real}
                                                  : complex_binary_constant(n, value, result);
            }
            break;
        default: fail(n->kind == A_CALL ? n->op & TOKEN_SITE_MASK : n->site, required); break;
        }
        if (child) {
            if (depth == count) {
                fail(n->site, "invalid constant expression tree");
                break;
            }
            frames[depth++] = (ComplexFrame){.id = (U16)child, .live = (U8)live};
        } else {
            if (!f->live) result = (ComplexBits){0};
            --depth;
        }
    }
    return result;
}
