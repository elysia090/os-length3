#include "translate.h"

/* A plain fallthrough instruction has exactly one successor. Following its
   predecessor links from two distinct register-JMP terminals therefore never
   revisits a shared prefix: that would require a plain instruction to fork.
   An overlapping decode with two fallthrough predecessors is ambiguous.
   Do not choose one. No ELF bytes, guest values, or relocation slots are read.

   Return the one-based defining node of a possible constant target. A path
   that jumps over this definition still needs the actual register comparison.
   Final Wasm block ownership decides whether that guard can be omitted. */
uint16_t register_target(const Node *nodes, unsigned site, uint64_t *address, uint32_t *steps) {
    unsigned reg = nodes[site].insn.src;
    int low32 = 0;
    uint16_t prev = nodes[site].predecessor;
    while (prev && prev != UINT16_MAX) {
        const Node *n = &nodes[prev - 1];
        const Insn *x = &n->insn;
        ++*steps;
        if (xmm_op(x->op)) {
            if (xmm_gpr_destination(x) == reg) return 0;
            prev = n->predecessor;
            continue;
        }
        switch (x->op) {
        case BT_REG: case ALU_CMP: case ALU_TEST: case STORE: case STORE_IMM: case NOP: case CHANGE_FLAG:
            break; /* No general register is written. */
        case MOVS: case REP_MOVS:
            if (reg == 6 || reg == 7 || (x->op == REP_MOVS && reg == 1)) return 0;
            break;
        case STOS: case REP_STOS:
            if (reg == 7 || (x->op == REP_STOS && reg == 1))
                return 0;
            break;
        case PUSH_IMM: case PUSH_REG: case PUSH_FLAGS: case POP_REG: case PUSH_MEM: case POP_MEM:
            if (reg == 4 || (x->op == POP_REG && x->dst == reg))
                return 0;
            break;
        case XADD:
            if (register_number(x->dst) == reg || register_number(x->src) == reg) return 0;
            break;
        case XCHG_MEM:
            if (register_number(x->src) == reg) return 0;
            break;
        case LEAVE:
            if (reg == 4 || reg == 5) return 0;
            break;
        case RDTSC:
            if (reg == 0 || reg == 2) return 0;
            break;
        case CPUID:
            if (reg < 4) return 0;
            break;
        case XCHG_REG: {
            unsigned a = register_number(x->dst), b = register_number(x->src);
            if (reg == a || reg == b) {
                if (x->dst != x->src && x->bits < 32) return 0;
                low32 |= x->bits == 32;
                if (x->dst != x->src) reg = reg == a ? b : a;
            }
            break;
        }
        case CMOV:
            if (x->dst == reg) {
                if (x->dst != x->src) return 0; /* Either whole or partial runtime result. */
                low32 |= x->bits == 32;         /* Both arms are the same register lane. */
            }
            break;
        case MOV_REG:
            if (register_number(x->dst) == reg) {
                if (x->bits < 32) return 0; /* Only some bits changed, not a whole-value alias. */
                low32 |= x->bits == 32;
                reg = x->src;
            }
            break;
        case LEA: case MOV_IMM:
            if (register_number(x->dst) == reg) {
                if (x->bits < 32) return 0;
                uint64_t value;
                if (x->op == LEA) {
                    if (x->base < NO_REG || x->index != NO_REG)
                        return 0;
                    value = (x->base == NEXT_PC ? n->pc + x->nbytes : 0) +
                            (uint64_t)(int64_t)x->mem.disp;
                } else
                    value = x->value;
                *address = low32 || x->bits == 32 ? (uint32_t)value : value;
                return prev;
            }
            break;
        case DOUBLE_LEFT: case DOUBLE_RIGHT:
            if (x->dst == reg) {
                if (x->mem.imm) return 0;
                low32 |= x->bits == 32;
            }
            break;
        case SHIFT_LEFT: case SHIFT_RIGHT: case SHIFT_SIGNED_RIGHT:
            if (register_number(x->dst) == reg) {
                if (x->src != IMM_OPERAND || x->mem.imm) return 0; /* A runtime count may change these bits. */
                low32 |= x->bits == 32;   /* Even a zero count writes the dword destination. */
            }
            break;
        case UMUL: case SMUL: case UDIV:
            if (reg==0 || (reg==2 && x->bits!=8)) return 0;
            break; /* byte quotient/remainder share AX; wider forms also change DX. */
        case CMPXCHG_MEM: /* A mismatch replaces the accumulator. */
        case EXTEND_ACC:
            if (reg == 0)
                return 0;
            break;
        case LOAD: case MOVSXD: case MOVSX8: case MOVSX16: case MOVZX: case IMUL_IMM: case IMUL_REG:
        case BTS_REG: case BTR_REG: case BTC_REG:
        case SCAN_LOW: case SCAN_HIGH: case SETCC: case ALU_XOR: case ALU_OR: case ALU_AND: case ALU_ADD:
        case ALU_ADC: case ALU_SBB: case ALU_SUB: case ALU_INC: case ALU_DEC: case ALU_NEG: case ALU_NOT:
            if (register_number(x->dst) == reg)
                return 0; /* No inference from a load or an arithmetic result. */
            break;
        default:
            return 0; /* New control or implicit architectural effects are not aliases. */
        }
        prev = n->predecessor;
    }
    return 0;
}
