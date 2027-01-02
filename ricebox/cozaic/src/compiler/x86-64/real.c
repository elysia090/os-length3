#include "real.h"
#include "../token.h"

enum { ROUND_TO_ZERO = 0x0c00 };
#define TWO_63 0x43e0000000000000ull
#define TWO_64 0x43f0000000000000ull

static U32 scalar_prefix(U32 type) { return type == TY_FLOAT ? PREFIX_F3 : PREFIX_F2; }
Operand real_constant(U32 type, RealBits value) {
    if (type == TY_LDOUBLE) {
        const Operand object = temporary_object(type);
        store(component(&object, 0, TY_ULONG), immediate(value.bits, TY_ULONG));
        store(component(&object, 8, TY_U16), immediate(value.exponent, TY_U16));
        return object;
    }
    Operand o = frame_object(0, type);
    const Memory at = pool_constant(value.bits).memory;
    o.base = NO_REF;
    o.reference = at.reference;
    o.symbol = at.symbol;
    return o;
}
static Operand double_constant(U64 bits) { return real_constant(TY_DOUBLE, (RealBits){bits, 0}); }
/* The x87 unit reads memory only. */
static Operand in_memory(Operand o) {
    if (o.kind == O_MEMORY) return o;
    const Operand object = temporary_object(o.type);
    store(object, o);
    return object;
}
void push_x87(const Operand *object) {
    const Place place = place_of(object);
    if (object->type == TY_LDOUBLE)
        op_place(0xdb, 5, place);
    else
        op_place(object->type == TY_FLOAT ? 0xd9 : 0xdd, 0, place);
}
void pop_x87(const Operand *object) {
    const Place place = place_of(object);
    if (object->type == TY_LDOUBLE)
        op_place(0xdb, 7, place);
    else
        op_place(object->type == TY_FLOAT ? 0xd9 : 0xdd, 3, place);
}
static Operand x87_result(U32 type) {
    const Operand object = temporary_object(type);
    pop_x87(&object);
    return object;
}
Operand real_operation(U32 op, U32 type, Operand left, Operand right, U32 want) {
    unpin();
    if (type == TY_LDOUBLE) {
        push_x87(&left);
        push_x87(&right);
        release(&left);
        release(&right);
        op_bytes(op == '+'   ? "\xde\xc1"
                 : op == '-' ? "\xde\xe9"
                 : op == '*' ? "\xde\xc9"
                             : "\xde\xf9",
                 2);
        return x87_result(type);
    }
    if ((op == '+' || op == '*') &&
        ((right.kind == O_XMM && temporary(right.base) &&
          !(left.kind == O_XMM && temporary(left.base))) ||
         (variable_register(want) && right.kind == O_XMM && right.base == want))) {
        const Operand swapped = left;
        left = right;
        right = swapped;
    }
    own_result(&left, &right, want);
    const U32 opcode = op == '+' ? 0x0f58 : op == '-' ? 0x0f5c : op == '*' ? 0x0f59 : 0x0f5e;
    op_place(opcode | scalar_prefix(type), written(left.base), place_of(&right));
    release(&right);
    return left;
}
Operand real_negation(Operand value, U32 want) {
    const U32 type = value.type;
    unpin();
    if (type == TY_LDOUBLE) {
        push_x87(&value);
        release(&value);
        op_bytes("\xd9\xe0", 2); /* fchs */
        return x87_result(type);
    }
    Operand sign = real_constant(type, (RealBits){type == TY_FLOAT ? 1u << 31 : 1ull << 63, 0});
    own_result(&value, 0, want);
    load(&sign, NO_REGISTER);
    op_place(0x0f57, written(value.base), place_of(&sign));
    release(&sign);
    return value;
}
/* Only above and above-or-equal are false when unordered, so the other
 * orderings compare the operands the other way round. */
Test compare_reals(U32 op, U32 type, Operand left, Operand right) {
    unpin();
    if (op == '<' || op == T_LE) {
        const Operand swapped = left;
        left = right;
        right = swapped;
        op = op == '<' ? '>' : T_GE;
    }
    if (type == TY_LDOUBLE) {
        push_x87(&right);
        push_x87(&left);
        op_bytes("\xdf\xe9\xdd\xd8", 4); /* fucomip st(1); fstp st(0) */
    } else {
        load(&left, NO_REGISTER);
        const U32 reg = physical(left.base);
        op_place(0x0f2e | (type == TY_DOUBLE ? PREFIX_66 : 0u), reg, place_of(&right));
    }
    release(&left);
    release(&right);
    const int equality = op == T_EQ || op == T_NE;
    return (Test){op == '>' ? CC_A : op == T_GE ? CC_AE : op == T_EQ ? CC_E : CC_NE, equality};
}
Test test_real(Operand value) {
    const U32 type = value.type;
    return compare_reals(T_NE, type, value, real_constant(type, (RealBits){0}));
}
Operand test_result(Test test, U32 type, U32 want) {
    if (!test.parity) return flag_value(test.cc, type, want);
    const Ref parity = fresh(0, NO_REGISTER), result = fresh(0, want);
    const U32 p = written(parity), r = written(result);
    const int equal = test.cc == CC_E;
    op_place((0x0f90u + (equal ? CC_NP : CC_P)) | BYTE_PLACE, 0, direct(p));
    op_place((0x0f90u + test.cc) | BYTE_PLACE, 0, direct(r));
    alu_place_reg(equal ? ALU_AND : ALU_OR, 1, direct(r), p);
    load_place(r, direct(r), 1, 0, 4);
    release_ref(parity);
    return in_register(result, type);
}
Operand real_to_real(Operand value, U32 to, U32 want) {
    const U32 from = value.type;
    if (from == to) return value;
    unpin();
    if (from == TY_LDOUBLE || to == TY_LDOUBLE) {
        value = in_memory(value);
        push_x87(&value);
        release(&value);
        return x87_result(to);
    }
    load(&value, want);
    const Place place = place_of(&value);
    release(&value);
    const Ref result = variable_register(want) ? want : fresh(1, want);
    op_place(0x0f5a | scalar_prefix(from), written(result), place);
    return in_register(result, to);
}
Operand integer_to_real(Operand value, U32 to, U32 want) {
    const int large = object_bytes(value.type) == 8u && !signed_narrow(value.type);
    unpin();
    /* A 32-bit unsigned value is exact as a 64-bit signed one. */
    convert_integer(&value,
                    to == TY_LDOUBLE || object_bytes(value.type) == 8u ||
                            (object_bytes(value.type) == 4u && !signed_narrow(value.type))
                        ? TY_LONG
                        : TY_INT,
                    NO_REGISTER);
    unpin();
    if (to == TY_LDOUBLE) {
        load(&value, NO_REGISTER);
        const U32 reg = physical(value.base);
        const Operand word = temporary_object(TY_LONG);
        store_place(place_of(&word), reg, 8);
        op_place(0xdf, 5, place_of(&word)); /* fild */
        if (large) {
            const U32 done = make_label();
            const Operand bias = double_constant(TWO_64);
            alu_place_imm(ALU_CMP, 8, direct(reg), 0);
            jump_if(CC_NS, done);
            op_place(0xdc, 0, place_of(&bias)); /* fadd */
            bind_label(done);
        }
        release(&value);
        return x87_result(to);
    }
    const Ref result = variable_register(want) ? want : fresh(1, want);
    const U32 xmm = written(result);
    const U32 convert = 0x0f2a | scalar_prefix(to);
    op_place(0x0f57, xmm, direct(xmm)); /* break the false dependency */
    if (!large) {
        if (value.kind != O_REG && value.kind != O_MEMORY) load(&value, NO_REGISTER);
        op_place(convert | (register_width(value.type) == 8u ? WIDE : 0u), xmm, place_of(&value));
        release(&value);
        return in_register(result, to);
    }
    /* Halve a value with the top bit set, keeping its last bit sticky. */
    own(&value, NO_REGISTER);
    const Ref odd = fresh(0, NO_REGISTER);
    const U32 reg = physical(value.base), low = written(odd);
    const U32 small = make_label(), done = make_label();
    alu_place_imm(ALU_CMP, 8, direct(reg), 0);
    jump_if(CC_NS, small);
    move_reg(low, reg, 4);
    alu_place_imm(ALU_AND, 4, direct(low), 1);
    shift_imm(5, 8, direct(reg), 1);
    alu_place_reg(ALU_OR, 8, direct(reg), low);
    op_place(convert | WIDE, xmm, direct(reg));
    op_place(0x0f58 | scalar_prefix(to), xmm, direct(xmm));
    jump(done);
    bind_label(small);
    op_place(convert | WIDE, xmm, direct(reg));
    bind_label(done);
    release_ref(odd);
    release(&value);
    return in_register(result, to);
}
/* Truncate the top of the x87 stack whatever the rounding mode is. */
static void pop_truncated(const Operand *word) {
    const Operand mode = temporary_object(TY_U16), truncating = temporary_object(TY_U16);
    const Ref scratch = fresh(0, NO_REGISTER);
    const U32 reg = written(scratch);
    op_place(0xd9, 7, place_of(&mode)); /* fnstcw */
    load_place(reg, place_of(&mode), 2, 0, 4);
    alu_place_imm(ALU_OR, 4, direct(reg), ROUND_TO_ZERO);
    store_place(place_of(&truncating), reg, 2);
    op_place(0xd9, 5, place_of(&truncating)); /* fldcw */
    op_place(0xdf, 7, place_of(word));        /* fistp */
    op_place(0xd9, 5, place_of(&mode));
    release_ref(scratch);
}
Operand real_to_integer(Operand value, U32 to, U32 want) {
    const U32 from = value.type;
    const int large = object_bytes(to) == 8u && !signed_narrow(to);
    if (to == TY_BOOL) return test_result(test_real(value), to, want);
    unpin();
    if (from == TY_LDOUBLE) {
        const Operand word = temporary_object(TY_LONG), bias = double_constant(TWO_63);
        const Ref result = fresh(0, want);
        const U32 reg = written(result);
        move_imm(reg, 0);
        push_x87(&value);
        release(&value);
        if (large) {
            const U32 low = make_label();
            push_x87(&bias);
            op_bytes("\xdf\xe9", 2); /* fucomip st(1) */
            jump_if(CC_A, low);
            op_place(0xdc, 4, place_of(&bias)); /* fsub */
            move_imm(reg, 1ull << 63);
            bind_label(low);
        }
        pop_truncated(&word);
        alu_reg_place(ALU_XOR, 8, reg, place_of(&word));
        Operand o = in_register(result, TY_LONG);
        convert_integer(&o, to, want);
        return o;
    }
    const U32 convert = 0x0f2c | scalar_prefix(from);
    if (!large) {
        const int wide = object_bytes(to) == 8u || (object_bytes(to) == 4u && !signed_narrow(to));
        const Place place = place_of(&value);
        release(&value);
        const Ref result = fresh(0, want);
        op_place(convert | (wide ? WIDE : 0u), written(result), place);
        Operand o = in_register(result, wide ? TY_LONG : TY_INT);
        convert_integer(&o, to, want);
        return o;
    }
    own(&value, NO_REGISTER);
    const RealBits limit = {from == TY_FLOAT ? 0x5f000000u : TWO_63, 0};
    Operand bias = real_constant(from, limit);
    const Ref result = fresh(0, want), flip = fresh(0, NO_REGISTER);
    const U32 xmm = physical(value.base), reg = written(result), high = written(flip);
    const U32 low = make_label();
    load(&bias, NO_REGISTER);
    move_imm(high, 0);
    op_place(0x0f2e | (from == TY_DOUBLE ? PREFIX_66 : 0u), xmm, place_of(&bias));
    jump_if(CC_B, low);
    op_place(0x0f5c | scalar_prefix(from), xmm, place_of(&bias));
    move_imm(high, 1ull << 63);
    bind_label(low);
    op_place(convert | WIDE, reg, direct(xmm));
    alu_place_reg(ALU_XOR, 8, direct(reg), high);
    release_ref(flip);
    release(&bias);
    release(&value);
    return in_register(result, to);
}
