#include "wasm.h"

/* Even conditions test O, B, E, BE, S, P, L or LE; an odd condition is
   exactly its complement. Select the mask while emitting, never at runtime. */
void wasm_condition(Writer *w, unsigned cc) {
    enum { CF = 1, PF = 4, ZF = 64, SF = 128, OF = 2048, FLAGS = 16 };
    const uint16_t mask[8] = {OF, CF, ZF, CF | ZF, SF, PF, SF, SF | ZF};
    op_index(w, GET, FLAGS);
    if (cc >= 12) {
        /* Replace SF by SF xor OF for signed order, leaving ZF untouched. */
        op_index(w, GET, FLAGS);
        i64(w, OF);
        byte(w, I64_AND);
        i64(w, 4);
        byte(w, 0x88); /* i64.shr_u */
        byte(w, I64_XOR);
    }
    i64(w, mask[cc >> 1]);
    byte(w, I64_AND);
    byte(w, I64_EQZ);
    if (!(cc & 1))
        byte(w, 0x45); /* i32.eqz */
}

static int fixed_address(const Insn *x) {
    return x->base >= NO_REG && x->index == NO_REG;
}

static uint64_t address_constant(const Insn *x, uint64_t next_pc) {
    return (x->base == NEXT_PC ? next_pc : 0) + (uint64_t)(int64_t)x->mem.disp;
}

static void effective_address(Writer *w, const Insn *x, uint64_t next_pc) {
    if (fixed_address(x)) {
        i64(w, address_constant(x, next_pc));
        return;
    }
    if (x->base < NO_REG)
        op_index(w, GET, x->base);
    if (x->index != NO_REG) {
        op_index(w, GET, x->index);
        if (x->scale) {
            i64(w, x->scale);
            byte(w, 0x86); /* i64.shl */
        }
        if (x->base < NO_REG)
            byte(w, I64_ADD);
    }
    if (x->mem.disp) {
        i64(w, (uint64_t)(int64_t)x->mem.disp);
        byte(w, I64_ADD);
    }
}

/* Produce one physical address with one full-span permission check. A
   constant denial is terminal here. A dynamic denial returns -1 and the
   following non-wrapping Wasm access traps before changing guest state. */
static int checked_offset(Writer *w, const Elf *e, const Insn *x, uint64_t next_pc,
                          unsigned width, unsigned permission) {
    if (fixed_address(x)) {
        uint32_t off = fixed_offset(e, address_constant(x, next_pc), width, permission);
        if (off == UINT32_MAX) {
            byte(w, 0x00);
            return 0;
        }
        i32(w, off);
    } else {
        effective_address(w, x, next_pc);
        i64(w, width);
        i32(w, permission);
        op_index(w, 0x10, ADDRESS);
    }
    return 1;
}

static void scalar_access(Writer *w, unsigned bits, int store) {
    wasm_scalar_mem(w, bits == 64 ? 3 : bits == 32 ? 2 : bits == 16 ? 1 : 0, store);
}

static void read_register(Writer *w, unsigned reg, unsigned bits) {
    if (reg >= HIGH8_OPERAND) {
        op_index(w, GET, reg - HIGH8_OPERAND);
        i64(w, 8);
        byte(w, 0x88); /* i64.shr_u */
    } else
        op_index(w, GET, reg);
    narrow(w, bits);
}

static void memory_operand(Writer *w, const Elf *e, const Insn *x, uint64_t next_pc) {
    int store = x->op != LOAD;
    if (!checked_offset(w, e, x, next_pc, x->bits / 8, store ? 2 : 4))
        return;
    if (x->op == STORE)
        op_index(w, GET, x->src);
    else if (x->op == STORE_IMM)
        i64(w, (uint64_t)(int64_t)x->mem.imm);
    scalar_access(w, x->bits, store);
    if (!store)
        op_index(w, SET, x->dst);
}

/* Locals 0..2 hold the normalized lhs, rhs and result. For a modifying
   memory operand local 3 holds its already verified physical address. No
   second lookup, architectural flag change, or register write precedes
   the only potentially faulting read. */
static void arithmetic(Writer *w, const Elf *e, const Insn *x, uint64_t next_pc) {
    int logical = x->op == ALU_AND || x->op == ALU_OR || x->op == ALU_XOR || x->op == ALU_TEST;
    int add = x->op == ALU_ADD || x->op == ALU_INC;
    int keep_carry = x->op == ALU_INC || x->op == ALU_DEC;
    int compare = x->op == ALU_CMP || x->op == ALU_TEST;
    uint64_t sign = UINT64_C(1) << (x->bits - 1);

    if (x->dst == MEM_OPERAND) {
        if (!checked_offset(w, e, x, next_pc, x->bits / 8, compare ? 4 : 6))
            return;
        if (!compare)
            op_index(w, 0x22, 3); /* local.tee: reused at the write. */
        scalar_access(w, x->bits, 0);
    } else {
        read_register(w, x->dst, x->bits);
    }
    op_index(w, LOCAL_SET, 0);
    if (x->src == IMM_OPERAND) {
        i64(w, x->bits == 32 ? (uint32_t)x->mem.imm : (uint64_t)(int64_t)x->mem.imm);
    } else if (x->src == MEM_OPERAND) {
        if (!checked_offset(w, e, x, next_pc, x->bits / 8, 4))
            return;
        scalar_access(w, x->bits, 0);
    } else {
        read_register(w, x->src, x->bits);
    }
    op_index(w, LOCAL_SET, 1);
    op_index(w, LOCAL_GET, 0);
    op_index(w, LOCAL_GET, 1);
    unsigned op = add ? I64_ADD : I64_SUB;
    if (logical)
        op = x->op == ALU_XOR ? I64_XOR : x->op == ALU_OR ? I64_OR : I64_AND;
    byte(w, op);
    narrow(w, x->bits);
    op_index(w, LOCAL_SET, 2);
    if (!compare) {
        if (x->dst == MEM_OPERAND)
            op_index(w, LOCAL_GET, 3);
        op_index(w, LOCAL_GET, 2);
        if (x->dst == MEM_OPERAND)
            scalar_access(w, x->bits, 1);
        else
            op_index(w, SET, x->dst);
    }

    op_index(w, GET, 16);
    i64(w, ~(uint64_t)(keep_carry ? 0x8d4 : 0x8d5));
    byte(w, I64_AND);
    if (!logical && !keep_carry) {
        op_index(w, LOCAL_GET, add ? 2 : 0);
        op_index(w, LOCAL_GET, add ? 0 : 1);
        byte(w, I64_LTU);
        bool_bit(w, 0);
    }
    op_index(w, LOCAL_GET, 2);
    i64(w, 255);
    byte(w, I64_AND);
    byte(w, 0x7b); /* popcnt */
    i64(w, 1);
    byte(w, I64_AND);
    byte(w, I64_EQZ);
    bool_bit(w, 2);
    if (!logical) {
        op_index(w, LOCAL_GET, 0);
        op_index(w, LOCAL_GET, 1);
        byte(w, I64_XOR);
        op_index(w, LOCAL_GET, 2);
        byte(w, I64_XOR);
        i64(w, 16);
        byte(w, I64_AND);
        byte(w, I64_OR);
    }
    op_index(w, LOCAL_GET, 2);
    byte(w, I64_EQZ);
    bool_bit(w, 6);
    op_index(w, LOCAL_GET, 2);
    i64(w, sign);
    byte(w, I64_AND);
    byte(w, I64_EQZ);
    byte(w, 0x45);
    bool_bit(w, 7);
    if (!logical) {
        op_index(w, LOCAL_GET, 0);
        op_index(w, LOCAL_GET, 1);
        byte(w, I64_XOR);
        if (add) {
            i64(w, UINT64_MAX);
            byte(w, I64_XOR);
        }
        op_index(w, LOCAL_GET, 0);
        op_index(w, LOCAL_GET, 2);
        byte(w, I64_XOR);
        byte(w, I64_AND);
        i64(w, sign);
        byte(w, I64_AND);
        byte(w, I64_EQZ);
        byte(w, 0x45);
        bool_bit(w, 11);
    }
    op_index(w, SET, 16);
}

void wasm_integer(Writer *w, const Elf *e, const Insn *x, uint64_t next_pc) {
    switch (x->op) {
    case MOV_IMM:
        const_register(w, x->dst, x->bits == 32 ? (uint32_t)x->value : x->value);
        break;
    case EXTEND_ACC:
        op_index(w, GET, 0);
        byte(w, x->bits == 64 ? 0xc4 : 0xc3); /* i64.extend32_s / i64.extend16_s */
        narrow(w, x->bits); /* CWDE writes EAX and clears its upper 32 bits. */
        op_index(w, SET, 0);
        break;
    case LEA:
        effective_address(w, x, next_pc);
        narrow(w, x->bits);
        op_index(w, SET, x->dst);
        break;
    case LOAD:
    case STORE:
    case STORE_IMM:
        memory_operand(w, e, x, next_pc);
        break;
    case MOV_REG:
        op_index(w, GET, x->src);
        narrow(w, x->bits);
        op_index(w, SET, x->dst);
        break;
    case MOVSXD:
        /* The source is exactly four bytes even if the destination is R64.
           Without REX.W the 32-bit register write clears the upper half. */
        if (x->src == MEM_OPERAND) {
            if (!checked_offset(w, e, x, next_pc, 4, 4))
                break;
            byte(w, x->bits == 64 ? 0x34 : 0x35); /* i64.load32_s/u */
            uleb(w, 2);
            uleb(w, 0);
        } else {
            op_index(w, GET, x->src);
            byte(w, I32_WRAP);
            byte(w, x->bits == 64 ? 0xac : I64_FROM_BOOL); /* i64.extend_i32_s/u */
        }
        op_index(w, SET, x->dst);
        break;
    case MOVZX:
        if (x->src == MEM_OPERAND) {
            if (!checked_offset(w, e, x, next_pc, x->bits / 8, 4))
                break;
            scalar_access(w, x->bits, 0);
        } else
            read_register(w, x->src, x->bits);
        op_index(w, SET, x->dst); /* One complete GPR; no flags are touched. */
        break;
    default:
        arithmetic(w, e, x, next_pc);
        break;
    }
}
