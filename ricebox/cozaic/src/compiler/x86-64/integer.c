#include "integer.h"
#include "../token.h"

U32 base_operator(U32 op) {
    switch (op) {
    case T_ADD_EQ:
    case T_INC: return '+';
    case T_SUB_EQ:
    case T_DEC: return '-';
    case T_MUL_EQ: return '*';
    case T_DIV_EQ: return '/';
    case T_REM_EQ: return '%';
    case T_AND_EQ: return '&';
    case T_OR_EQ: return '|';
    case T_XOR_EQ: return '^';
    case T_SHL_EQ: return T_SHL;
    case T_SHR_EQ: return T_SHR;
    default: return op;
    }
}
static int alu_operation(U32 op, enum Alu *alu) {
    switch (op) {
    case '+': *alu = ALU_ADD; return 1;
    case '-': *alu = ALU_SUB; return 1;
    case '&': *alu = ALU_AND; return 1;
    case '|': *alu = ALU_OR; return 1;
    case '^': *alu = ALU_XOR; return 1;
    default: return 0;
    }
}
static int small_immediate(const Operand *o, U32 width) {
    return o->kind == O_IMM && (width < 8u || sign_extended_32(o->bits));
}
static int register_or_memory(const Operand *o) { return o->kind == O_REG || o->kind == O_MEMORY; }
static int power_of_two(U64 value, U32 *shift) {
    if (!value || value & (value - 1u)) return 0;
    for (*shift = 0; value > 1u; value >>= 1) ++*shift;
    return 1;
}
/* Combine a writable register with any operand. */
static void combine(enum Alu alu, U32 width, U32 reg, Operand *right) {
    if (small_immediate(right, width))
        alu_place_imm(alu, width, direct(reg), (I32)right->bits);
    else {
        if (!register_or_memory(right)) load(right, NO_REGISTER);
        alu_reg_place(alu, width, reg, source_place(right));
    }
}
static Operand add_registers(U32 type, Operand left, Operand right, U32 want) {
    /* Three operands, so neither variable has to be copied first. */
    Memory sum = {.base = (U8)physical(left.base), .index = NO_REGISTER, .reference = REF_NONE};
    if (right.kind == O_IMM)
        sum.disp = (I32)right.bits;
    else {
        sum.index = (U8)physical(right.base);
        sum.scale = 1;
    }
    release(&left);
    release(&right);
    const Ref result = variable_register(want) ? want : fresh(0, want);
    lea(written(result), sum, register_width(type));
    return in_register(result, type);
}
static Operand shift(U32 op, U32 type, Operand left, Operand right, U32 want) {
    const U32 width = register_width(type), field = op == T_SHL              ? 4
                                                    : unsigned_integer(type) ? 5
                                                                             : 7;
    if (right.kind == O_IMM) {
        const U32 count = (U32)right.bits & (width * 8u - 1u);
        if (!count) return left;
        own_result(&left, 0, want);
        shift_imm(field, width, direct(written(left.base)), count);
        left.dirty = 0;
        left.small = field == 5 && width == 4u;
        return left;
    }
    right.type = TY_INT; /* only the low byte counts */
    own_at(&right, RCX);
    own_result(&left, &right, want);
    op_place(0xd3 | (width == 8u ? WIDE : 0u), field, direct(written(left.base)));
    release(&right);
    left.dirty = left.small = 0;
    return left;
}
static Operand multiply(U32 type, Operand left, Operand right, U32 want) {
    const U32 width = register_width(type), wide = width == 8u ? WIDE : 0u;
    U32 count;
    if (right.kind == O_IMM) {
        const U64 factor = width == 8u ? right.bits : (U32)right.bits;
        if (!factor) {
            release(&left);
            return immediate(0, type);
        }
        if (power_of_two(factor, &count))
            return shift(T_SHL, type, left, immediate(count, TY_INT), want);
        if (factor == 3 || factor == 5 || factor == 9) {
            load(&left, NO_REGISTER);
            const U8 base = (U8)physical(left.base);
            release(&left);
            const Ref result = variable_register(want) ? want : fresh(0, want);
            lea(written(result),
                (Memory){
                    .base = base, .index = base, .scale = (U8)(factor - 1u), .reference = REF_NONE},
                width);
            return in_register(result, type);
        }
        if (small_immediate(&right, width)) {
            const I32 k = (I32)right.bits;
            const int byte = k >= -128 && k <= 127;
            if (!register_or_memory(&left)) load(&left, NO_REGISTER);
            const Place place = place_of(&left);
            release(&left);
            const Ref result = variable_register(want) ? want : fresh(0, want);
            op_place_imm((byte ? 0x6b : 0x69) | wide, written(result), place, (U32)k, byte ? 1 : 4);
            return in_register(result, type);
        }
    }
    own_result(&left, &right, want);
    if (!register_or_memory(&right)) load(&right, NO_REGISTER);
    op_place(0x0faf | wide, written(left.base), source_place(&right));
    release(&right);
    left.dirty = left.small = 0;
    return left;
}
/* Unsigned division by a power of two is a shift or a mask. A signed
 * dividend below zero first gets divisor-1 added, to round to zero. */
static Operand divide_by_power(U32 op, U32 type, Operand left, U32 count, U32 want) {
    const U32 width = register_width(type), bits = width * 8u;
    const U64 mask = (1ull << count) - 1u;
    if (!count) {
        if (op == '/') return left;
        release(&left);
        return immediate(0, type);
    }
    if (unsigned_integer(type)) {
        if (op == '/') return shift(T_SHR, type, left, immediate(count, TY_INT), want);
        return integer_operation('&', type, left, immediate(mask, type), want);
    }
    load(&left, NO_REGISTER);
    Operand bias = left;
    if (temporary(left.base)) {
        const Ref copy = fresh(0, NO_REGISTER);
        move_reg(written(copy), physical(left.base), width);
        bias = in_register(copy, type);
    } else
        own(&bias, NO_REGISTER);
    const U32 reg = written(bias.base);
    if (count > 1u) shift_imm(7, width, direct(reg), bits - 1u);
    shift_imm(5, width, direct(reg), bits - count);
    alu_reg_place(ALU_ADD, width, reg, place_of(&left));
    if (op == '/') {
        release(&left);
        shift_imm(7, width, direct(reg), count);
        return bias;
    }
    bias = integer_operation('&', type, bias, immediate(~mask, type), NO_REGISTER);
    return integer_operation('-', type, left, bias, want);
}
static Operand divide(U32 op, U32 type, Operand left, Operand right) {
    const U32 width = register_width(type), wide = width == 8u ? WIDE : 0u;
    const int is_signed = !unsigned_integer(type);
    U32 count;
    if (right.kind == O_IMM && power_of_two(width == 8u ? right.bits : (U32)right.bits, &count) &&
        !(is_signed && count == width * 8u - 1u))
        return divide_by_power(op, type, left, count, NO_REGISTER);
    if (!register_or_memory(&right)) load(&right, NO_REGISTER);
    own_at(&left, RAX);
    const Ref high = claim(0, RDX);
    const U32 upper = written(high);
    if (is_signed)
        op_bytes(width == 8u ? "\x48\x99" : "\x99", width == 8u ? 2 : 1);
    else
        move_imm(upper, 0);
    op_place(0xf7 | wide, is_signed ? 7 : 6, place_of(&right));
    release(&right);
    left.dirty = left.small = 0;
    if (op == '/') {
        release_ref(high);
        return left;
    }
    release(&left);
    return in_register(high, type);
}
static int temporary_value(const Operand *o) { return o->kind == O_REG && temporary(o->base); }
Operand integer_operation(U32 op, U32 type, Operand left, Operand right, U32 want) {
    const U32 width = register_width(type);
    unpin();
    if (op != '-' && op != '/' && op != '%' && op != T_SHL && op != T_SHR &&
        (left.kind == O_IMM || (temporary_value(&right) && !temporary_value(&left)) ||
         (variable_register(want) && right.kind == O_REG && right.base == want))) {
        const Operand swapped = left;
        left = right;
        right = swapped;
    }
    enum Alu alu;
    if (!alu_operation(op, &alu)) {
        if (op == T_SHL || op == T_SHR) return shift(op, type, left, right, want);
        if (op == '*') return multiply(type, left, right, want);
        return divide(op, type, left, right);
    }
    if (op == '-' && right.kind == O_IMM && (I32)right.bits != -0x7fffffff - 1) {
        right.bits = 0ull - right.bits;
        alu = ALU_ADD;
    }
    if (alu == ALU_ADD && left.kind == O_REG && left.base != want && !temporary(left.base) &&
        (small_immediate(&right, width) || right.kind == O_REG))
        return add_registers(type, left, right, want);
    const int small = alu == ALU_AND && right.kind == O_IMM && right.bits < 1ull << 31;
    own_result(&left, &right, want);
    combine(alu, width, written(left.base), &right);
    release(&right);
    left.dirty = 0;
    left.small = small;
    return left;
}
Operand integer_unary(U32 op, U32 type, Operand value, U32 want) {
    unpin();
    own_result(&value, 0, want);
    op_place(0xf7 | (register_width(type) == 8u ? WIDE : 0u), op == '~' ? 2 : 3,
             direct(written(value.base)));
    value.dirty = value.small = 0;
    return value;
}
static U32 mirrored(U32 op) {
    return op == '<' ? '>' : op == '>' ? '<' : op == T_LE ? T_GE : op == T_GE ? T_LE : op;
}
enum Condition compare_integers(U32 op, U32 type, Operand left, Operand right) {
    const U32 width = object_bytes(type);
    const int is_unsigned = pointer_type(type) || unsigned_integer(type);
    unpin();
    if (left.kind == O_IMM || (left.kind == O_MEMORY && right.kind == O_REG)) {
        const Operand swapped = left;
        left = right;
        right = swapped;
        op = mirrored(op);
    }
    if (right.kind == O_IMM && !right.bits && (op == T_EQ || op == T_NE)) {
        left.type = type;
        const enum Condition truth = test_value(&left);
        return op == T_NE ? truth : truth ^ 1u;
    }
    if (small_immediate(&right, width)) {
        if (!register_or_memory(&left)) load(&left, NO_REGISTER);
        alu_place_imm(ALU_CMP, width, source_place(&left), (I32)right.bits);
    } else {
        load(&left, NO_REGISTER);
        if (!register_or_memory(&right)) load(&right, NO_REGISTER);
        const U32 reg = physical(left.base);
        alu_reg_place(ALU_CMP, width, reg, source_place(&right));
    }
    release(&left);
    release(&right);
    switch (op) {
    case '<': return is_unsigned ? CC_B : CC_L;
    case '>': return is_unsigned ? CC_A : CC_G;
    case T_LE: return is_unsigned ? CC_BE : CC_LE;
    case T_GE: return is_unsigned ? CC_AE : CC_GE;
    case T_EQ: return CC_E;
    default: return CC_NE;
    }
}
int modifies_in_place(U32 op, const Operand *right) {
    enum Alu alu;
    return alu_operation(op, &alu) || ((op == T_SHL || op == T_SHR) && right->kind == O_IMM);
}
void modify_integer(U32 op, const Operand *object, Operand right) {
    const U32 type = object->type;
    const U32 width = object->kind == O_REG ? register_width(type) : object_bytes(type);
    enum Alu alu;
    unpin();
    if (!alu_operation(op, &alu)) {
        const U32 field = op == T_SHL ? 4 : unsigned_integer(type) ? 5 : 7;
        if (right.bits & 63u) shift_imm(field, width, place_of(object), (U32)right.bits & 63u);
    } else if (small_immediate(&right, width))
        alu_place_imm(alu, width, place_of(object), (I32)right.bits);
    else if (object->kind == O_REG)
        combine(alu, width, physical(object->base), &right);
    else {
        load(&right, NO_REGISTER);
        const U32 reg = physical(right.base);
        alu_place_reg(alu, width, place_of(object), reg);
    }
    release(&right);
    if (object->kind == O_REG && object_bytes(type) < 4u) {
        const U32 reg = physical(object->base);
        load_place(reg, direct(reg), object_bytes(type), signed_narrow(type), 4);
    }
}
