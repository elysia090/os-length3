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

static void scalar_access(Writer *w, unsigned bits, int store) {
    wasm_scalar_mem(w, bits == 64 ? 3 : bits == 32 ? 2 : bits == 16 ? 1 : 0, store);
}

static void read_register(Writer *w, unsigned reg, unsigned bits) {
    op_index(w, GET, register_number(reg));
    if (reg >= HIGH8_OPERAND) {
        i64(w, 8);
        byte(w, 0x88); /* i64.shr_u */
    }
    narrow(w, bits);
}

/* The Wasm operand is already reduced to the instruction width. A byte
   or word write preserves the rest of the GPR; a dword write clears it. */
static void write_register(Writer *w, unsigned reg, unsigned bits) {
    unsigned physical = register_number(reg);
    if (bits < 32) {
        uint64_t mask = bits == 8 ? 255 : 65535;
        if (reg >= HIGH8_OPERAND) {
            i64(w, 8);
            byte(w, 0x86);
            mask <<= 8;
        }
        op_index(w, GET, physical);
        i64(w, ~mask);
        byte(w, I64_AND);
        byte(w, I64_OR);
    }
    op_index(w, SET, physical);
}

/* The whole memory destination was already checked once, before reading
   it. No guest flag has changed while the result remained in local 2. */
static void write_result(Writer *w, const Insn *x) {
    if (x->dst == MEM_OPERAND) op_index(w, LOCAL_GET, 3);
    op_index(w, LOCAL_GET, 2);
    if (x->dst == MEM_OPERAND) scalar_access(w, x->bits, 1);
    else write_register(w, x->dst, x->bits);
}

static void memory_operand(Writer *w, const Elf *e, const Insn *x, uint64_t next_pc) {
    int store = x->op != LOAD;
    if (!wasm_operand_offset(w, e, x, next_pc, x->bits / 8, store ? 2 : 4))
        return;
    if (x->op == STORE)
        read_register(w, x->src, 64); /* The store itself truncates, including AH after shift. */
    else if (x->op == STORE_IMM)
        i64(w, (uint64_t)(int64_t)x->mem.imm);
    scalar_access(w, x->bits, store);
    if (!store)
        write_register(w, x->dst, x->bits);
}

/* Extend the flags word on the Wasm stack with PF, ZF and SF. Local 2
   holds the result already normalized to its architectural width. */
static void result_flags(Writer *w, uint64_t sign) {
    op_index(w, LOCAL_GET, 2);
    i64(w, 255);
    byte(w, I64_AND);
    byte(w, 0x7b); /* popcnt */
    i64(w, 1);
    byte(w, I64_AND);
    byte(w, I64_EQZ);
    bool_bit(w, 2);
    op_index(w, LOCAL_GET, 2);
    byte(w, I64_EQZ);
    bool_bit(w, 6);
    op_index(w, LOCAL_GET, 2);
    i64(w, sign);
    byte(w, I64_AND);
    byte(w, I64_EQZ);
    byte(w, 0x45);
    bool_bit(w, 7);
}

/* Locals 0/1/2 retain the two inputs and the reduced result. Ordinary
   arithmetic and memory CMPXCHG must agree on the same subtraction flags. */
enum FlagSource { LOGIC_FLAGS, ADD_FLAGS, SUB_FLAGS };
static void arithmetic_flags(Writer *w, unsigned bits, enum FlagSource kind, int keep_carry) {
    int logical = kind == LOGIC_FLAGS, add = kind == ADD_FLAGS;
    uint64_t sign = UINT64_C(1) << (bits - 1);
    op_index(w, GET, 16);
    i64(w, ~(uint64_t)(keep_carry ? 0x8d4 : 0x8d5));
    byte(w, I64_AND);
    if (!logical && !keep_carry) {
        op_index(w, LOCAL_GET, add ? 2 : 0);
        op_index(w, LOCAL_GET, add ? 0 : 1);
        byte(w, I64_LTU);
        bool_bit(w, 0);
    }
    result_flags(w, sign);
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

/* Locals 0..2 hold the normalized lhs, rhs and result. For a modifying
   memory operand local 3 holds its already verified physical address. No
   second lookup, architectural flag change, or register write precedes
   the only potentially faulting read. */
static void arithmetic(Writer *w, const Elf *e, const Insn *x, uint64_t next_pc) {
    int logical = x->op == ALU_AND || x->op == ALU_OR || x->op == ALU_XOR || x->op == ALU_TEST;
    int add = x->op == ALU_ADD || x->op == ALU_INC;
    int keep_carry = x->op == ALU_INC || x->op == ALU_DEC;
    int compare = x->op == ALU_CMP || x->op == ALU_TEST;

    if (x->dst == MEM_OPERAND) {
        if (!wasm_operand_offset(w, e, x, next_pc, x->bits / 8, compare ? 4 : 6))
            return;
        if (!compare)
            op_index(w, 0x22, 3); /* local.tee: reused at the write. */
        scalar_access(w, x->bits, 0);
    } else {
        read_register(w, x->dst, x->bits);
    }
    if (x->op == ALU_NOT) {
        /* No flags are computed or changed by NOT. */
        i64(w, x->bits == 64 ? UINT64_MAX : (UINT64_C(1) << x->bits) - 1);
        byte(w, I64_XOR);
        op_index(w, LOCAL_SET, 2);
        write_result(w, x);
        return;
    }
    if (x->op == ALU_NEG) {
        /* NEG is exactly 0 - old, including CF, AF and the signed minimum. */
        op_index(w, LOCAL_SET, 1);
        i64(w, 0);
        op_index(w, LOCAL_SET, 0);
    } else {
        op_index(w, LOCAL_SET, 0);
        if (x->src == IMM_OPERAND) {
            i64(w, x->bits == 32 ? (uint32_t)x->mem.imm : (uint64_t)(int64_t)x->mem.imm);
        } else if (x->src == MEM_OPERAND) {
            if (!wasm_operand_offset(w, e, x, next_pc, x->bits / 8, 4))
                return;
            scalar_access(w, x->bits, 0);
        } else
            read_register(w, x->src, x->bits);
        op_index(w, LOCAL_SET, 1);
    }
    op_index(w, LOCAL_GET, 0);
    op_index(w, LOCAL_GET, 1);
    unsigned op = add ? I64_ADD : I64_SUB;
    if (logical)
        op = x->op == ALU_XOR ? I64_XOR : x->op == ALU_OR ? I64_OR : I64_AND;
    byte(w, op);
    narrow(w, x->bits);
    op_index(w, LOCAL_SET, 2);
    if (!compare) write_result(w, x);

    arithmetic_flags(w, x->bits, logical ? LOGIC_FLAGS : add ? ADD_FLAGS : SUB_FLAGS, keep_carry);
}

/* The guest owns unshared RAM and executes a Wasm instruction sequence
   without I/O or a suspension. Both outcomes must validate the writable
   whole operand, even though an unchanged failure write is unobservable
   in this memory contract. This is not an implementation for shared RAM. */
static void compare_exchange(Writer *w, const Elf *e, const Insn *x, uint64_t next_pc) {
    if (!wasm_operand_offset(w, e, x, next_pc, x->bits / 8, 6)) return;
    op_index(w, 0x22, 3); /* One checked offset, computed with the original GPRs. */
    scalar_access(w, x->bits, 0);
    op_index(w, LOCAL_SET, 1); /* destination before the operation */
    read_register(w, 0, x->bits);
    op_index(w, 0x22, 0); /* original accumulator lane */
    op_index(w, LOCAL_GET, 1); byte(w, I64_SUB); narrow(w, x->bits);
    op_index(w, 0x22, 2); byte(w, I64_EQZ);
    begin_if(w);
    op_index(w, LOCAL_GET, 3);
    read_register(w, x->src, x->bits);
    scalar_access(w, x->bits, 1); /* A successful compare never writes RAX. */
    byte(w, 0x05);
    op_index(w, LOCAL_GET, 1);
    write_register(w, 0, x->bits); /* A failed dword compare zero-extends EAX. */
    byte(w, END);
    arithmetic_flags(w, x->bits, SUB_FLAGS, 0);
}

/* A fixed count selects both the data operation and the architecturally
   defined flags while decoding/emitting, not on the warm guest path.
   For memory even count zero must validate the complete R|W operand. */
static void shift_constant(Writer *w, const Elf *e, const Insn *x, uint64_t next_pc) {
    enum { CF = 1, PF = 4, ZF = 64, SF = 128, OF = 2048 };
    unsigned bits = x->bits, k = (unsigned)x->mem.imm;
    int left = x->op == SHL_CONST, arithmetic_right = x->op == SAR_CONST;
    if (x->dst == MEM_OPERAND) {
        if (!wasm_operand_offset(w, e, x, next_pc, bits / 8, 6)) return;
        if (k) op_index(w, 0x22, 3); /* Save this one checked address for the write. */
        scalar_access(w, bits, 0);   /* A dynamic invalid physical offset must still fault. */
        if (!k) { byte(w, 0x1a); return; } /* Unshared RAM is unchanged; no redundant write. */
    } else {
        if (!k && bits != 32) return;
        read_register(w, x->dst, bits);
        if (!k) { write_register(w, x->dst, 32); return; } /* EAX writes zero-extend. */
    }
    op_index(w, LOCAL_SET, 0);
    if (!arithmetic_right && k >= bits) i64(w, 0);
    else {
        op_index(w, LOCAL_GET, 0);
        if (arithmetic_right && bits < 64)
            byte(w, bits == 8 ? 0xc2 : bits == 16 ? 0xc3 : 0xc4); /* i64.extend{8,16,32}_s */
        i64(w, k); byte(w, left ? 0x86 : arithmetic_right ? 0x87 : 0x88);
        if (left || arithmetic_right) narrow(w, bits);
    }
    op_index(w, LOCAL_SET, 2);
    write_result(w, x);
    uint64_t sign = UINT64_C(1) << (bits - 1);
    int defined_carry = k < bits || arithmetic_right;
    uint64_t defined = PF | ZF | SF | (defined_carry ? CF : 0) | (k == 1 ? OF : 0);
    op_index(w, GET, 16); i64(w, ~defined); byte(w, I64_AND);
    result_flags(w, sign);
    if (defined_carry) {
        /* For an over-wide SAR the last bit shifted out is the sign. */
        unsigned pos = left ? bits - k : k >= bits ? bits - 1 : k - 1;
        op_index(w, LOCAL_GET, 0); i64(w, pos); byte(w, 0x88);
        i64(w, 1); byte(w, I64_AND); byte(w, I64_OR);
    }
    if (k == 1 && !arithmetic_right) {
        /* SHL: top bit changed. SHR: original sign. SAR clears OF. */
        op_index(w, LOCAL_GET, 0);
        if (left) { op_index(w, LOCAL_GET, 2); byte(w, I64_XOR); }
        i64(w, sign); byte(w, I64_AND); byte(w, I64_EQZ); byte(w, 0x45);
        bool_bit(w, 11);
    }
    op_index(w, SET, 16);
}

/* IMUL r, r/m, immediate. Only CF and OF have defined arithmetic results.
   For a *constant* c, all signed a whose product fits form one interval.
   Calculate the interval while translating; the guest needs neither wide
   multiplication nor division. Local 0 is the sign-extended source. */
static void multiply_immediate(Writer *w, const Elf *e, const Insn *x, uint64_t next_pc) {
    enum { MUL = 0x7e, GT_U = 0x56, CF_OF = 0x801 };
    const int64_t c = x->mem.imm, high = INT64_MAX >> (64 - x->bits), low = -high - 1;
    if (x->src == MEM_OPERAND) {
        if (!wasm_operand_offset(w, e, x, next_pc, x->bits / 8, 4))
            return;
        /* Complete the signed read even for a zero multiplier. */
        byte(w, x->bits == 16 ? 0x32 : x->bits == 32 ? 0x34 : 0x29);
        uleb(w, x->bits == 16 ? 1 : x->bits == 32 ? 2 : 3); uleb(w, 0);
    } else {
        op_index(w, GET, x->src);
        if (x->bits < 64) byte(w, x->bits == 16 ? 0xc3 : 0xc4);
    }
    op_index(w, 0x22, 0); /* local.tee */
    i64(w, (uint64_t)c); byte(w, MUL);
    narrow(w, x->bits);
    write_register(w, x->dst, x->bits);
    op_index(w, GET, 16);
    i64(w, ~(uint64_t)CF_OF); byte(w, I64_AND);
    if (c != 0 && c != 1) {
        op_index(w, LOCAL_GET, 0);
        if (c == -1) {
            i64(w, (uint64_t)low); byte(w, I64_EQ); /* Never evaluate MIN / -1. */
        } else {
            /* C rounds toward zero: the negative quotient is ceil, the
               positive quotient is floor. Unsigned subtraction makes a
               single comparison correct on both sides of the interval. */
            int64_t first = c > 0 ? low / c : high / c;
            int64_t last = c > 0 ? high / c : low / c;
            i64(w, (uint64_t)first); byte(w, I64_SUB);
            i64(w, (uint64_t)last - (uint64_t)first); byte(w, GT_U);
        }
        byte(w, I64_FROM_BOOL); i64(w, CF_OF); byte(w, MUL); byte(w, I64_OR);
    }
    op_index(w, SET, 16);
}

void wasm_integer(Writer *w, const Elf *e, const Insn *x, uint64_t next_pc) {
    switch (x->op) {
    case MOV_IMM:
        i64(w, x->value);
        write_register(w, x->dst, x->bits); /* The decoder already normalized the constant. */
        break;
    case EXTEND_ACC:
        op_index(w, GET, 0);
        byte(w, x->bits == 64 ? 0xc4 : 0xc3); /* i64.extend32_s / i64.extend16_s */
        narrow(w, x->bits); /* CWDE writes EAX and clears its upper 32 bits. */
        op_index(w, SET, 0);
        break;
    case SHL_CONST: case SHR_CONST: case SAR_CONST:
        shift_constant(w, e, x, next_pc);
        break;
    case IMUL_IMM:
        multiply_immediate(w, e, x, next_pc);
        break;
    case LEA:
        wasm_effective_address(w, x, next_pc);
        narrow(w, x->bits);
        op_index(w, SET, x->dst);
        break;
    case LOAD:
    case STORE:
    case STORE_IMM:
        memory_operand(w, e, x, next_pc);
        break;
    case CMPXCHG_MEM:
        compare_exchange(w, e, x, next_pc);
        break;
    case XCHG_REG:
        if (x->src == x->dst) {
            /* ModRM EAX,EAX is a real dword write, unlike the short NOP. */
            if (x->bits == 32) {
                read_register(w, x->dst, 32);
                write_register(w, x->dst, 32);
            }
        } else {
            /* Keep both old lanes on the Wasm operand stack. This also
               exchanges AH/AL correctly without temporary guest state. */
            read_register(w, x->dst, x->bits);
            read_register(w, x->src, x->bits);
            write_register(w, x->dst, x->bits);
            write_register(w, x->src, x->bits);
        }
        break;
    case MOV_REG:
        read_register(w, x->src, x->bits);
        write_register(w, x->dst, x->bits);
        break;
    case CMOV:
        /* The memory source must be readable even when the condition is false.
           Select the low lane, then apply the ordinary destination-width rule. */
        if (x->src == x->dst) {
            if (x->bits == 32) {
                read_register(w, x->dst, 32);
                write_register(w, x->dst, 32);
            }
        } else {
            if (x->src == MEM_OPERAND) {
                if (!wasm_operand_offset(w, e, x, next_pc, x->bits / 8, 4)) break;
                scalar_access(w, x->bits, 0);
            } else
                read_register(w, x->src, x->bits);
            read_register(w, x->dst, x->bits);
            wasm_condition(w, x->mem.predicate);
            byte(w, 0x1b); /* select */
            write_register(w, x->dst, x->bits);
        }
        break;
    case MOVSX8: case MOVSX16: {
        unsigned bytes = x->op == MOVSX8 ? 1 : 2;
        if (x->src == MEM_OPERAND) {
            if (!wasm_operand_offset(w, e, x, next_pc, bytes, 4)) break;
            byte(w, bytes == 1 ? 0x30 : 0x32); /* i64.load8_s / i64.load16_s */
            uleb(w, bytes == 1 ? 0 : 1); uleb(w, 0);
        } else {
            read_register(w, x->src, 64); /* AH..BH are in position before extension. */
            byte(w, bytes == 1 ? 0xc2 : 0xc3);
        }
        narrow(w, x->bits);
        write_register(w, x->dst, x->bits);
        break;
    }
    case MOVSXD:
        /* The source is exactly four bytes even if the destination is R64.
           Without REX.W the 32-bit register write clears the upper half. */
        if (x->src == MEM_OPERAND) {
            if (!wasm_operand_offset(w, e, x, next_pc, 4, 4))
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
            if (!wasm_operand_offset(w, e, x, next_pc, x->bits / 8, 4))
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
