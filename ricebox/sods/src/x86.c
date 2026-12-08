#include "translate.h"

/* This decoder never speculatively reads the next byte. An unsupported or
   incomplete encoding is a terminal node, not a request to reinterpret it. */
typedef struct {
    const uint8_t *p;
    unsigned n, pos;
    int ok;
} Cursor;

static uint64_t take(Cursor *c, unsigned width) {
    if (width > c->n - c->pos) {
        c->ok = 0;
        return 0;
    }
    uint64_t v = 0;
    for (unsigned i = 0; i < width; ++i)
        v |= (uint64_t)c->p[c->pos++] << (8 * i);
    return v;
}

static uint64_t signed_field(uint64_t v, unsigned n) {
    uint64_t high = UINT64_C(1) << (n * 8 - 1);
    return (v ^ high) - high;
}

/* RIP denotes the end of the *whole* instruction, including any later
   immediate. SIB base=5/mod=0 instead denotes no base. */
static void address(Cursor *c, Insn *x, unsigned rex, unsigned mod, unsigned rm) {
    x->base = x->index = NO_REG;
    if (rm == 5 && mod == 0)
        x->base = NEXT_PC;
    if (rm == 4) {
        unsigned sib = take(c, 1), index = (sib >> 3) & 7;
        x->scale = sib >> 6;
        if (index != 4 || (rex & 2))
            x->index = index | ((rex & 2) << 2);
        rm = sib & 7;
    }
    if (!(rm == 5 && mod == 0))
        x->base = rm | ((rex & 1) << 3);
    unsigned width = mod == 1 ? 1 : mod == 2 || x->base >= NO_REG ? 4 : 0;
    if (width)
        x->mem.disp = (int32_t)signed_field(take(c, width), width);
}

Insn x86_decode(const uint8_t *p, uint32_t n, uint64_t pc) {
    Cursor c = {p, n < 15 ? n : 15, 0, 1};
    Insn x = {0};
    unsigned op = take(&c, 1), rex = 0, nop_prefixes = 0;
    /* GCC's alignment padding commonly repeats 66 and CS. They are
       admitted only for a real NOP, not silently ignored on another op. */
    while (op == 0x66 || op == 0x2e) {
        ++nop_prefixes;
        op = take(&c, 1);
    }
    if (op >= 0x40 && op <= 0x4f) {
        rex = op;
        op = take(&c, 1);
    }
    x.bits = rex & 8 ? 64 : 32;
    if (op >= 0x50 && op <= 0x5f) {
        x.op = op < 0x58 ? PUSH_REG : POP_REG;
        x.dst = (op & 7) | ((rex & 1) << 3);
        x.bits = 64;
    } else if (op == 0x68 || op == 0x6a) {
        unsigned width = op == 0x68 ? 4 : 1;
        x.op = PUSH_IMM;
        x.value = signed_field(take(&c, width), width);
    } else if (op == 0xc3 || op == 0xc2) {
        x.op = RET;
        x.value = 8 + (op == 0xc2 ? take(&c, 2) : 0);
    } else if (op >= 0xb8 && op <= 0xbf) {
        x.op = MOV_IMM;
        x.dst = (op & 7) | ((rex & 1) << 3);
        x.value = take(&c, x.bits / 8);
    } else if (op == 0x98) {
        x.op = EXTEND_ACC; /* CWDE or REX.W CDQE */
    } else if (op == 0x05 || op == 0x25 || op == 0x2d || op == 0x3d || op == 0xa9) {
        x.op = op == 0x05 ? ADD_IMM : op == 0x25 ? AND_IMM : op == 0x2d ? SUB_IMM :
               op == 0xa9 ? TEST_IMM : CMP_IMM;
        x.dst = 0;
        x.value = signed_field(take(&c, 4), 4);
    } else if (op == 0x90 && !(rex & 1)) {
        x.op = NOP;
    } else if (op == 0x0f || op == 0xe8 || op == 0xe9 || op == 0xeb || (op & 0xf0) == 0x70) {
        unsigned nrel = op == 0xe8 || op == 0xe9 || op == 0x0f ? 4 : 1;
        if (op == 0x0f) {
            unsigned second = take(&c, 1);
            if (second == 5)
                x.op = SYSCALL;
            else if (second == 0x1f) {
                unsigned m = take(&c, 1);
                if (!(m & 0x38)) {
                    x.op = NOP;
                    if ((m >> 6) != 3)
                        address(&c, &x, rex, m >> 6, m & 7);
                    /* Consume the addressing bytes but emit no access. */
                }
            } else if ((second & 0xf0) == 0x80) {
                x.op = JCC;
                x.cc = second & 15;
            }
        } else if ((op & 0xf0) == 0x70) {
            x.op = JCC;
            x.cc = op & 15;
        } else
            x.op = op == 0xe8 ? CALL : JMP;
        if (x.op == JCC || x.op == JMP || x.op == CALL) {
            uint64_t rel = signed_field(take(&c, nrel), nrel);
            x.value = pc + c.pos + rel;
        }
    } else {
        unsigned m = take(&c, 1), mod = m >> 6, ext = (m >> 3) & 7;
        unsigned r = ext | ((rex & 4) << 1), rm = (m & 7) | ((rex & 1) << 3);
        x.dst = rm;
        x.src = r;
        if (mod != 3 && (op == 0x8d || op == 0x8b || op == 0x89)) {
            x.op = op == 0x8d ? LEA : op == 0x8b ? LOAD : STORE;
            x.dst = r;
            x.src = r;
            address(&c, &x, rex, mod, m & 7);
        } else if (mod != 3 && op == 0xc7 && ext == 0) {
            x.op = STORE_IMM;
            address(&c, &x, rex, mod, m & 7);
            x.mem.imm = (int32_t)take(&c, 4);
        } else if (mod == 3) {
            if (op == 0x89 || op == 0x8b)
                x.op = MOV_REG;
            if (op == 0x31 || op == 0x33)
                x.op = XOR_REG;
            if (op == 0x21 || op == 0x23)
                x.op = AND_REG;
            if (op == 0x85)
                x.op = TEST_REG;
            if (op == 0x01 || op == 0x03)
                x.op = ADD_REG;
            if (op == 0x29 || op == 0x2b)
                x.op = SUB_REG;
            if (op == 0x39 || op == 0x3b)
                x.op = CMP_REG;
            if (op == 0x8b || op == 0x33 || op == 0x23 || op == 0x03 || op == 0x2b || op == 0x3b) {
                x.dst = r;
                x.src = rm;
            }
            if ((op == 0xc7 || op == 0xf7) && ext == 0) {
                x.op = op == 0xc7 ? MOV_IMM : TEST_IMM;
                x.value = signed_field(take(&c, 4), 4);
            } else if ((op == 0x81 || op == 0x83) &&
                       (ext == 0 || ext == 4 || ext == 5 || ext == 7)) {
                unsigned width = op == 0x83 ? 1 : 4;
                x.op = ext == 0 ? ADD_IMM : ext == 4 ? AND_IMM : ext == 5 ? SUB_IMM : CMP_IMM;
                x.value = signed_field(take(&c, width), width);
            } else if (op == 0xff && ext < 2) {
                x.op = ext == 0 ? INC_REG : DEC_REG;
                x.value = 1;
            }
        }
    }
    if (!c.ok || x.op == ILLEGAL || (nop_prefixes && x.op != NOP))
        return (Insn){0};
    x.nbytes = c.pos;
    return x;
}
