#include "complex.h"
#include "call.h"
#include "real.h"
#include "../token.h"

static Operand real_zero(U32 real) { return real_constant(real, (RealBits){0}); }
Operand complex_value(U32 type, Operand real, Operand imaginary) {
    const Operand object = temporary_object(type);
    const U32 part = complex_component(type);
    store(component(&object, object_bytes(part), part), imaginary);
    unpin();
    store(component(&object, 0, part), real);
    return object;
}
/* Copies of a frame operand own no register, so its parts can be used
 * separately and more than once. */
static Operand in_frame(Operand o) {
    if (o.kind == O_MEMORY && o.base == REF_FRAME && o.index == NO_REF) return o;
    const Operand object = temporary_object(o.type);
    unpin();
    store(object, o);
    return object;
}
static Operand real_part(const Operand *o) {
    return complex_type(o->type) ? component(o, 0, complex_component(o->type)) : *o;
}
static Operand imaginary_part(const Operand *o) {
    const U32 real = complex_type(o->type) ? complex_component(o->type) : o->type;
    return complex_type(o->type) ? component(o, object_bytes(real), real) : real_zero(real);
}
Operand complex_operation(U32 op, U32 type, Operand left, Operand right) {
    const U32 real = complex_component(type);
    const int l = complex_type(left.type), r = complex_type(right.type);
    left = in_frame(left);
    right = in_frame(right);
    if (r && (op == '/' || (op == '*' && l))) {
        if (!l) left = complex_value(type, left, real_zero(real));
        const U32 symbol = (op == '*' ? RUNTIME_MULSC3 : RUNTIME_DIVSC3) + real - TY_FLOAT;
        Operand parts[4] = {real_part(&left), imaginary_part(&left), real_part(&right),
                            imaginary_part(&right)};
        return call_runtime(symbol, type, parts, 4);
    }
    Operand re = real_operation(op, real, real_part(&left), real_part(&right), NO_REGISTER), im;
    if (op == '*' || op == '/')
        im = real_operation(op, real, l ? imaginary_part(&left) : left,
                            r ? imaginary_part(&right) : right, NO_REGISTER);
    else if (l && r)
        im = real_operation(op, real, imaginary_part(&left), imaginary_part(&right), NO_REGISTER);
    else if (l)
        im = imaginary_part(&left);
    else
        im =
            op == '-' ? real_negation(imaginary_part(&right), NO_REGISTER) : imaginary_part(&right);
    return complex_value(type, re, im);
}
Operand complex_equality(U32 op, Operand left, Operand right) {
    const U32 real = complex_component(complex_type(left.type) ? left.type : right.type);
    left = in_frame(left);
    right = in_frame(right);
    Operand re = test_result(compare_reals(op, real, real_part(&left), real_part(&right)), TY_INT,
                             NO_REGISTER);
    Operand im = test_result(compare_reals(op, real, imaginary_part(&left), imaginary_part(&right)),
                             TY_INT, NO_REGISTER);
    unpin();
    const U32 other = physical(im.base);
    alu_place_reg(op == T_EQ ? ALU_AND : ALU_OR, 4, direct(written(re.base)), other);
    release(&im);
    return re;
}
Operand complex_negation(Operand value) {
    value = in_frame(value);
    const Operand re = real_negation(real_part(&value), NO_REGISTER);
    const Operand im = real_negation(imaginary_part(&value), NO_REGISTER);
    return complex_value(value.type, re, im);
}
Operand complex_conversion(Operand value, U32 to) {
    if (value.type == to) return value;
    value = in_frame(value);
    const U32 from = complex_component(value.type);
    if (to == TY_BOOL) {
        Operand truth = complex_equality(T_NE, value, real_zero(from));
        truth.type = TY_BOOL;
        return truth;
    }
    if (!complex_type(to)) return real_part(&value);
    const U32 real = complex_component(to);
    const Operand re = real_to_real(real_part(&value), real, NO_REGISTER);
    const Operand im = real_to_real(imaginary_part(&value), real, NO_REGISTER);
    return complex_value(to, re, im);
}
