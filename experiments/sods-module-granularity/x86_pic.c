#include "proto.h"

/* Strict left-to-right, placement-independent x86-64 decoder.
   Never reads past `avail`. Distinguishes DEC_NEED_MORE (ran out of bytes
   before reaching 15 B) from DEC_TOO_LONG (>15 B, #GP(0)) and DEC_ILLEGAL.
   All relative branch/call targets are stored as signed offset from insn start. */

typedef struct {
    const uint8_t *p;
    uint32_t avail, pos;
    int truncated; /* 1 if need more bytes (<15), 2 if >15 bytes */
} Cursor;

static uint64_t take(Cursor *c, unsigned width) {
    if (c->truncated) return 0;
    if (c->pos + width > 15) {
        c->truncated = 2;
        return 0;
    }
    if (width > c->avail - c->pos) {
        c->truncated = 1;
        return 0;
    }
    const uint8_t *q = c->p + c->pos;
    c->pos += width;
    if (width == 1) return q[0];
    if (width == 4) { uint32_t v; __builtin_memcpy(&v, q, 4); return v; }
    if (width == 2) { uint16_t v; __builtin_memcpy(&v, q, 2); return v; }
    uint64_t v; __builtin_memcpy(&v, q, 8); return v;
}

static uint64_t signed_field(uint64_t v, unsigned n) {
    uint64_t high = UINT64_C(1) << (n * 8 - 1);
    return (v ^ high) - high;
}

static void address(Cursor *c, Rule *x, unsigned rex, unsigned mod, unsigned rm) {
    x->base = x->index = NO_REG;
    if (rm == 5 && mod == 0)
        x->base = NEXT_PC;
    if (rm == 4) {
        unsigned sib = (unsigned)take(c, 1), index = (sib >> 3) & 7;
        x->address_mode = (uint8_t)(sib >> 6);
        if (index != 4 || (rex & 2))
            x->index = (uint8_t)(index | ((rex & 2) << 2));
        rm = sib & 7;
    }
    if (!(rm == 5 && mod == 0))
        x->base = (uint8_t)(rm | ((rex & 1) << 3));
    unsigned width = mod == 1 ? 1 : mod == 2 || x->base >= NO_REG ? 4 : 0;
    if (width)
        x->mem.disp = (int32_t)signed_field(take(c, width), width);
}

static unsigned alu_width(int byte_form, int size16, unsigned rex) {
    return byte_form ? 8 : (rex & 8) ? 64 : size16 ? 16 : 32;
}
static unsigned alu_kind(unsigned group) {
    static const uint8_t op[8] = {
        OP_ALU_ADD, OP_ALU_OR, OP_ALU_ADC, OP_ALU_SBB,
        OP_ALU_AND, OP_ALU_SUB, OP_ALU_XOR, OP_ALU_CMP
    };
    return op[group];
}

static unsigned rm_operand(Cursor *c, Rule *x, unsigned rex, unsigned m) {
    if ((m >> 6) == 3)
        return (m & 7) | ((rex & 1) << 3);
    address(c, x, rex, m >> 6, m & 7);
    return MEM_OPERAND;
}

static unsigned byte_operand(unsigned operand, unsigned rex) {
    return !rex && operand >= 4 && operand < 8 ? HIGH8_OPERAND + operand - 4 : operand;
}

DecodeResult x86_decode_pic(const uint8_t *p, uint32_t avail, int mapped) {
    if (!avail) return (DecodeResult){.status = DEC_NEED_MORE, .consumed = 0};
    if (mapped && avail >= 2 && p[0] == 0x67 && p[1] == 0xe8) {
        DecodeResult r = x86_decode_pic(p + 1, avail - 1, mapped);
        if (r.status == DEC_OK && r.rule.op == OP_CALL) {
            r.rule.nbytes++;
            r.rule.value += 1; /* offset from start including 0x67 prefix */
            r.consumed++;
            return r;
        }
        if (r.status == DEC_NEED_MORE) {
            r.consumed = (uint8_t)(r.consumed + 1);
            return r;
        }
        return (DecodeResult){.status = r.status == DEC_TOO_LONG ? DEC_TOO_LONG : DEC_ILLEGAL};
    }

    Cursor c = {p, avail, 0, 0};
    Rule x = {0};
    unsigned op = (unsigned)take(&c, 1);
    unsigned rex = 0, size16 = 0, cs = 0, repeat = 0, repne = 0, fs = 0, locked = 0;

    if (__builtin_expect(op == 0x66 || op == 0x2e || op == 0xf3 || op == 0xf2 || op == 0x64 || op == 0xf0, 0)) {
        while (!c.truncated &&
               (op == 0x66 || op == 0x2e || op == 0xf3 || (mapped && op == 0xf2) || op == 0x64 || op == 0xf0)) {
            if (op == 0x66) size16 = 1;
            if (op == 0x2e) cs = 1;
            if (op == 0xf3) repeat = 1;
            if (op == 0xf2) repne = 1;
            if (op == 0x64) fs = 1;
            if (op == 0xf0) {
                if (locked) return (DecodeResult){.status = DEC_ILLEGAL, .consumed = (uint8_t)c.pos};
                locked = 1;
            }
            op = (unsigned)take(&c, 1);
        }
    }
    if (!c.truncated && op >= 0x40 && op <= 0x4f) {
        rex = op;
        op = (unsigned)take(&c, 1);
    }
    if (c.truncated)
        return (DecodeResult){.status = c.truncated == 1 ? DEC_NEED_MORE : DEC_TOO_LONG, .consumed = (uint8_t)c.pos};

    x.bits = (rex & 8) ? 64 : 32;
    if (op == 0xa4 || op == 0xa5) {
        x.op = repeat ? OP_REP_MOVS : OP_MOVS;
        x.bits = op == 0xa4 ? 8 : (rex & 8) ? 64 : size16 ? 16 : 32;
    } else if (op == 0xaa || op == 0xab) {
        x.op = repeat ? OP_REP_STOS : OP_STOS;
        x.bits = op == 0xaa ? 8 : (rex & 8) ? 64 : size16 ? 16 : 32;
    } else if (mapped && op == 0x9c) {
        x.op = OP_PUSH_FLAGS;
    } else if (op == 0xfc || op == 0xfd || (mapped && (op == 0xf5 || op == 0xf8 || op == 0xf9))) {
        x.op = OP_CHANGE_FLAG;
        x.bits = op >= 0xfc ? 10 : 0;
        x.value = op == 0xf5 ? 2 : (op & 1);
    } else if (op >= 0x50 && op <= 0x5f) {
        x.op = op < 0x58 ? OP_PUSH_REG : OP_POP_REG;
        x.dst = (uint8_t)((op & 7) | ((rex & 1) << 3));
        x.bits = 64;
    } else if (op == 0x68 || op == 0x6a) {
        unsigned width = op == 0x68 ? 4 : 1;
        x.op = OP_PUSH_IMM;
        x.value = signed_field(take(&c, width), width);
    } else if (op == 0xc9 && mapped && !size16) {
        x.op = OP_LEAVE; x.base = 5; x.index = NO_REG; x.dst = MEM_OPERAND;
    } else if (op == 0xc3 || op == 0xc2) {
        x.op = OP_RET;
        x.value = 8 + (op == 0xc2 ? take(&c, 2) : 0);
    } else if (op >= 0xb0 && op <= 0xbf) {
        x.op = OP_MOV_IMM;
        x.dst = (uint8_t)((op & 7) | ((rex & 1) << 3));
        x.bits = op < 0xb8 ? 8 : (rex & 8) ? 64 : size16 ? 16 : 32;
        if (x.bits == 8) x.dst = (uint8_t)byte_operand(x.dst, rex);
        x.value = take(&c, x.bits / 8);
    } else if (op == 0x98) {
        x.op = OP_EXTEND_ACC;
    } else if (op == 0x99) {
        x.op = OP_SIGN_EXTEND_DX;
        x.bits = (rex & 8) ? 64 : size16 ? 16 : 32;
    } else if ((op < 0x40 && (op & 6) == 4) || op == 0xa8 || op == 0xa9) {
        x.bits = (uint8_t)alu_width(!(op & 1), size16, rex);
        x.op = (uint8_t)(op == 0xa9 || op == 0xa8 ? OP_ALU_TEST : alu_kind(op >> 3));
        x.dst = 0;
        x.src = IMM_OPERAND;
        unsigned w = x.bits == 64 ? 4 : x.bits / 8;
        x.mem.imm = (int32_t)signed_field(take(&c, w), w);
    } else if (op >= 0x90 && op <= 0x97) {
        x.dst = 0;
        x.src = (uint8_t)((op & 7) | ((rex & 1) << 3));
        x.op = x.src == 0 ? OP_NOP : OP_XCHG_REG;
        x.bits = (rex & 8) ? 64 : size16 ? 16 : 32;
    } else if (op == 0x0f || op == 0xe8 || op == 0xe9 || op == 0xeb || (op & 0xf0) == 0x70) {
        unsigned nrel = op == 0xe8 || op == 0xe9 || op == 0x0f ? 4 : 1;
        if (op == 0x0f) {
            unsigned second = (unsigned)take(&c, 1);
            if (!c.truncated) {
                if (second == 5)
                    x.op = OP_SYSCALL;
                else if (mapped && second == 0x18 && !repeat && !repne && !size16) {
                    unsigned m = (unsigned)take(&c, 1);
                    if (!c.truncated && (m >> 6) != 3 && ((m >> 3) & 7) <= 3) {
                        (void)rm_operand(&c, &x, rex, m);
                        x.op = OP_NOP;
                    }
                } else if (second == 0xa2 && mapped && !repeat && !size16 && !cs && !fs && !locked && !rex)
                    x.op = OP_CPUID;
                else if (second == 0x31 && mapped && !repeat && !size16 && !cs && !fs && !locked && !rex)
                    x.op = OP_RDTSC;
                else if (second == 0x1e && repeat && c.pos == 3 && take(&c, 1) == 0xfa) {
                    x.op = OP_NOP;
                    repeat = 0;
                } else if ((second & 0xf0) == 0x40) {
                    unsigned m = (unsigned)take(&c, 1);
                    x.op = OP_CMOV;
                    x.bits = (rex & 8) ? 64 : size16 ? 16 : 32;
                    x.mem.predicate = second & 15;
                    x.dst = (uint8_t)(((m >> 3) & 7) | ((rex & 4) << 1));
                    x.src = (uint8_t)rm_operand(&c, &x, rex, m);
                } else if ((second & 0xf0) == 0x90) {
                    unsigned m = (unsigned)take(&c, 1);
                    x.op = OP_SETCC;
                    x.bits = 8;
                    x.dst = (uint8_t)byte_operand(rm_operand(&c, &x, rex, m), rex);
                    x.mem.predicate = second & 15;
                } else if (second == 0xbc || second == 0xbd) {
                    if (mapped && repeat) repeat = 0;
                    unsigned m = (unsigned)take(&c, 1);
                    x.op = second == 0xbc ? OP_SCAN_LOW : OP_SCAN_HIGH;
                    x.bits = (rex & 8) ? 64 : size16 ? 16 : 32;
                    x.dst = (uint8_t)(((m >> 3) & 7) | ((rex & 4) << 1));
                    x.src = (uint8_t)rm_operand(&c, &x, rex, m);
                } else if (second == 0xa4 || second == 0xac) {
                    unsigned m = (unsigned)take(&c, 1);
                    if (!c.truncated && (m >> 6) == 3) {
                        x.bits = (rex & 8) ? 64 : size16 ? 16 : 32;
                        x.src = (uint8_t)(((m >> 3) & 7) | ((rex & 4) << 1));
                        x.dst = (uint8_t)((m & 7) | ((rex & 1) << 3));
                        x.mem.imm = (int32_t)(take(&c, 1) & (x.bits == 64 ? 63 : 31));
                        if (x.mem.imm <= x.bits)
                            x.op = second == 0xa4 ? OP_DOUBLE_LEFT : OP_DOUBLE_RIGHT;
                    }
                } else if (second == 0xa3 || second == 0xba || (mapped && (second == 0xab || second == 0xb3 || second == 0xbb))) {
                    unsigned m = (unsigned)take(&c, 1), reg = (m >> 3) & 7;
                    if (!c.truncated && (m >> 6) == 3 && (second != 0xba || reg == 4 || (mapped && reg >= 4))) {
                        unsigned operation = second == 0xba ? reg - 4 : ((second >> 3) & 3);
                        static const uint8_t btops[4] = {OP_BT_REG, OP_BTS_REG, OP_BTR_REG, OP_BTC_REG};
                        x.op = btops[operation];
                        x.bits = (rex & 8) ? 64 : size16 ? 16 : 32;
                        x.dst = (uint8_t)((m & 7) | ((rex & 1) << 3));
                        if (second != 0xba) x.src = (uint8_t)(reg | ((rex & 4) << 1));
                        else { x.src = IMM_OPERAND; x.value = take(&c, 1) & (x.bits - 1); }
                    }
                } else if (second == 0xaf) {
                    unsigned m = (unsigned)take(&c, 1);
                    x.op = OP_IMUL_REG;
                    x.bits = (rex & 8) ? 64 : size16 ? 16 : 32;
                    x.dst = (uint8_t)(((m >> 3) & 7) | ((rex & 4) << 1));
                    x.src = (uint8_t)rm_operand(&c, &x, rex, m);
                } else if (mapped && (second == 0xc0 || second == 0xc1)) {
                    unsigned m = (unsigned)take(&c, 1), reg = ((m >> 3) & 7) | ((rex & 4) << 1);
                    unsigned rm = rm_operand(&c, &x, rex, m);
                    x.op = OP_XADD; x.bits = (uint8_t)alu_width(second == 0xc0, size16, rex);
                    x.src = (uint8_t)(x.bits == 8 ? byte_operand(reg, rex) : reg);
                    x.dst = (uint8_t)(x.bits == 8 ? byte_operand(rm, rex) : rm);
                } else if (second == 0xb0 || second == 0xb1) {
                    unsigned m = (unsigned)take(&c, 1);
                    if (!c.truncated && (m >> 6) != 3) {
                        unsigned source = ((m >> 3) & 7) | ((rex & 4) << 1);
                        x.op = OP_CMPXCHG_MEM;
                        x.bits = second == 0xb0 ? 8 : (rex & 8) ? 64 : size16 ? 16 : 32;
                        x.dst = (uint8_t)rm_operand(&c, &x, rex, m);
                        x.src = (uint8_t)(x.bits == 8 ? byte_operand(source, rex) : source);
                    }
                } else if (!repeat && ((size16 && (second == 0x70 || second == 0x72 || second == 0xeb)) ||
                                       (!size16 && second == 0xc6))) {
                    unsigned m = (unsigned)take(&c, 1), reg = (m >> 3) & 7;
                    if (!c.truncated && (m >> 6) == 3) {
                        x.dst = (uint8_t)(reg | ((rex & 4) << 1));
                        x.src = (uint8_t)((m & 7) | ((rex & 1) << 3));
                        if (second == 0x70 || second == 0xc6) {
                            x.op = OP_XMM_SHUFFLE; x.lane = second == 0xc6; x.mem.imm = (int32_t)take(&c, 1);
                        } else if (second == 0xeb) {
                            x.op = OP_XMM_OR;
                        } else if (reg == 2 || reg == 6) {
                            x.op = OP_XMM_DWORD_SHIFT; x.dst = x.src; x.lane = reg == 6; x.mem.imm = (int32_t)take(&c, 1);
                        }
                    }
                } else if (size16 && !repeat && (second == 0x6e || second == 0x7e)) {
                    unsigned m = (unsigned)take(&c, 1), reg = ((m >> 3) & 7) | ((rex & 4) << 1);
                    unsigned rm = rm_operand(&c, &x, rex, m);
                    x.op = second == 0x6e ? OP_XMM_FROM_SCALAR : OP_XMM_TO_SCALAR;
                    x.dst = (uint8_t)(second == 0x6e ? reg : rm);
                    x.src = (uint8_t)(second == 0x6e ? rm : reg);
                } else if ((!size16 && repeat && second == 0x7e) ||
                           (size16 && !repeat && second == 0xd6)) {
                    unsigned m = (unsigned)take(&c, 1), reg = ((m >> 3) & 7) | ((rex & 4) << 1);
                    unsigned rm = rm_operand(&c, &x, rex, m);
                    x.op = OP_XMM_LOW;
                    x.dst = (uint8_t)(second == 0x7e ? reg : rm);
                    x.src = (uint8_t)(second == 0x7e ? rm : reg);
                } else if (!repeat && ((second & 0xfe) == 0x12 || (second & 0xfe) == 0x16)) {
                    unsigned m = (unsigned)take(&c, 1), reg = ((m >> 3) & 7) | ((rex & 4) << 1);
                    int store = second & 1;
                    if (!c.truncated && ((m >> 6) != 3 || (!size16 && !store))) {
                        unsigned rm = rm_operand(&c, &x, rex, m);
                        x.op = OP_XMM_LANE;
                        x.lane = (second & 4) != 0;
                        x.dst = (uint8_t)(store ? rm : reg);
                        x.src = (uint8_t)(store ? reg : rm);
                    }
                } else if (size16 && !repeat && ((second >= 0x60 && second <= 0x62) ||
                           (second >= 0x68 && second <= 0x6a) || second == 0x6d)) {
                    unsigned m = (unsigned)take(&c, 1);
                    if (!c.truncated && (m >> 6) == 3) {
                        x.op = OP_XMM_UNPACK;
                        x.bits = (uint8_t)(second == 0x6d ? 64 : 8u << (second & 3));
                        x.value = (second & 8) != 0;
                        x.dst = (uint8_t)(((m >> 3) & 7) | ((rex & 4) << 1));
                        x.src = (uint8_t)((m & 7) | ((rex & 1) << 3));
                    }
                } else if (!repeat && (second == 0x57 || (size16 && (second == 0x6c || second == 0xef)))) {
                    unsigned m = (unsigned)take(&c, 1);
                    if (!c.truncated && ((m >> 6) == 3 || (mapped && second != 0x6c))) {
                        x.op = second == 0x6c ? OP_XMM_LANE : OP_XMM_XOR;
                        x.lane = 1;
                        x.dst = (uint8_t)(((m >> 3) & 7) | ((rex & 4) << 1));
                        x.src = (uint8_t)rm_operand(&c, &x, rex, m);
                        if (x.src == MEM_OPERAND) x.address_mode |= ALIGN_16;
                    }
                } else if ((!repeat && ((second & 0xfe) == 0x10 || (second & 0xfe) == 0x28)) ||
                           (size16 != repeat && (second == 0x6f || second == 0x7f))) {
                    unsigned m = (unsigned)take(&c, 1), reg = ((m >> 3) & 7) | ((rex & 4) << 1);
                    unsigned rm = rm_operand(&c, &x, rex, m);
                    int store = second == 0x11 || second == 0x29 || second == 0x7f;
                    if (rm == MEM_OPERAND && ((second & 0xfe) == 0x28 ||
                        (size16 && (second == 0x6f || second == 0x7f)))) x.address_mode |= ALIGN_16;
                    x.op = OP_XMM_COPY;
                    x.dst = (uint8_t)(store ? rm : reg);
                    x.src = (uint8_t)(store ? reg : rm);
                } else if (second == 0xbe || second == 0xbf) {
                    unsigned source_bits = second == 0xbe ? 8 : 16;
                    x.bits = (rex & 8) ? 64 : size16 ? 16 : 32;
                    if (x.bits > source_bits) {
                        unsigned m = (unsigned)take(&c, 1);
                        x.op = source_bits == 8 ? OP_MOVSX8 : OP_MOVSX16;
                        x.dst = (uint8_t)(((m >> 3) & 7) | ((rex & 4) << 1));
                        x.src = (uint8_t)rm_operand(&c, &x, rex, m);
                        if (source_bits == 8) x.src = (uint8_t)byte_operand(x.src, rex);
                    }
                } else if (second == 0xb6 || second == 0xb7) {
                    unsigned m = (unsigned)take(&c, 1);
                    x.op = OP_MOVZX;
                    x.bits = second == 0xb6 ? 8 : 16;
                    x.dst = (uint8_t)(((m >> 3) & 7) | ((rex & 4) << 1));
                    x.src = (uint8_t)rm_operand(&c, &x, rex, m);
                    if (x.bits == 8) x.src = (uint8_t)byte_operand(x.src, rex);
                } else if (second == 0x1f) {
                    unsigned m = (unsigned)take(&c, 1);
                    if (!c.truncated && !(m & 0x38)) {
                        x.op = OP_NOP;
                        if ((m >> 6) != 3) address(&c, &x, rex, m >> 6, m & 7);
                    }
                } else if ((second & 0xf0) == 0x80) {
                    x.op = OP_JCC;
                    x.cc = (uint8_t)(second & 15);
                }
            }
        } else if ((op & 0xf0) == 0x70) {
            x.op = OP_JCC;
            x.cc = (uint8_t)(op & 15);
        } else {
            x.op = op == 0xe8 ? OP_CALL : OP_JMP;
        }
        if (!c.truncated && (x.op == OP_JCC || x.op == OP_JMP || x.op == OP_CALL)) {
            uint64_t rel = signed_field(take(&c, nrel), nrel);
            /* Placement-independent: target_pc = insn_pc + x.value */
            x.value = (uint64_t)c.pos + rel;
        }
    } else {
        unsigned m = (unsigned)take(&c, 1);
        if (!c.truncated) {
            unsigned mod = m >> 6, ext = (m >> 3) & 7;
            unsigned r = ext | ((rex & 4) << 1);
            if (mapped && mod == 3 && ext <= 1 && (op == 0xc1 || op == 0xd1 || op == 0xd3) && !size16) {
                x.op = ext ? OP_ROTR_REG : OP_ROTL_REG;
                x.bits = (rex & 8) ? 64 : 32;
                x.dst = (uint8_t)((m & 7) | ((rex & 1) << 3));
                x.src = op == 0xd3 ? 1 : IMM_OPERAND;
                x.value = op == 0xc1 ? take(&c, 1) : 1;
            } else if ((op == 0xc0 || op == 0xc1 || (op >= 0xd0 && op <= 0xd3)) &&
                       (ext == 4 || ext == 5 || ext == 7)) {
                x.op = ext == 4 ? OP_SHIFT_LEFT : ext == 5 ? OP_SHIFT_RIGHT : OP_SHIFT_SIGNED_RIGHT;
                x.bits = !(op & 1) ? 8 : (rex & 8) ? 64 : size16 ? 16 : 32;
                x.dst = (uint8_t)rm_operand(&c, &x, rex, m);
                if (x.bits == 8) x.dst = (uint8_t)byte_operand(x.dst, rex);
                x.src = (op & 2) ? 1 : IMM_OPERAND;
                if (x.src == IMM_OPERAND) {
                    unsigned count = (op & 0x10) ? 1 : (unsigned)take(&c, 1);
                    x.mem.imm = (int32_t)(count & (x.bits == 64 ? 63 : 31));
                }
            } else if (op == 0x69 || op == 0x6b) {
                x.op = OP_IMUL_IMM;
                x.bits = (rex & 8) ? 64 : size16 ? 16 : 32;
                x.dst = (uint8_t)r;
                x.src = (uint8_t)rm_operand(&c, &x, rex, m);
                unsigned width = op == 0x6b ? 1 : x.bits == 16 ? 2 : 4;
                x.mem.imm = (int32_t)signed_field(take(&c, width), width);
            } else if ((op == 0x86 || op == 0x87) && (mod == 3 || mapped)) {
                x.op = mod == 3 ? OP_XCHG_REG : OP_XCHG_MEM;
                x.bits = op == 0x86 ? 8 : (rex & 8) ? 64 : size16 ? 16 : 32;
                unsigned rm = rm_operand(&c, &x, rex, m);
                x.dst = (uint8_t)(x.bits == 8 ? byte_operand(rm, rex) : rm);
                x.src = (uint8_t)(x.bits == 8 ? byte_operand(r, rex) : r);
            } else if (op == 0x63) {
                x.op = OP_MOVSXD;
                x.dst = (uint8_t)r;
                x.src = (uint8_t)rm_operand(&c, &x, rex, m);
            } else if ((op >= 0x88 && op <= 0x8b) || (op == 0x8d && mod != 3)) {
                unsigned rm = rm_operand(&c, &x, rex, m);
                int load = !!(op & 2);
                if (op != 0x8d) x.bits = !(op & 1) ? 8 : (rex & 8) ? 64 : size16 ? 16 : 32;
                if (x.bits == 8) {
                    r = byte_operand(r, rex);
                    rm = byte_operand(rm, rex);
                }
                if (rm == MEM_OPERAND) {
                    x.op = op == 0x8d ? OP_LEA : load ? OP_LOAD : OP_STORE;
                    x.src = x.dst = (uint8_t)r;
                } else {
                    x.op = OP_MOV_REG;
                    x.dst = (uint8_t)(load ? r : rm);
                    x.src = (uint8_t)(load ? rm : r);
                }
            } else if ((op == 0xc6 || op == 0xc7) && ext == 0) {
                x.bits = op == 0xc6 ? 8 : (rex & 8) ? 64 : size16 ? 16 : 32;
                x.dst = (uint8_t)rm_operand(&c, &x, rex, m);
                if (x.bits == 8) x.dst = (uint8_t)byte_operand(x.dst, rex);
                unsigned width = x.bits == 64 ? 4 : x.bits / 8;
                uint32_t word = (uint32_t)take(&c, width);
                if (x.dst == MEM_OPERAND) {
                    x.op = OP_STORE_IMM;
                    x.mem.imm = (int32_t)word;
                } else {
                    x.op = OP_MOV_IMM;
                    x.value = x.bits == 64 ? signed_field(word, 4) : word;
                }
            } else if ((op < 0x40 && (op & 7) < 4) || op == 0x84 || op == 0x85) {
                x.op = (uint8_t)(op == 0x85 || op == 0x84 ? OP_ALU_TEST : alu_kind(op >> 3));
                unsigned rm = rm_operand(&c, &x, rex, m);
                x.bits = (uint8_t)alu_width(!(op & 1), size16, rex);
                if (x.bits == 8) {
                    r = byte_operand(r, rex);
                    rm = byte_operand(rm, rex);
                }
                x.dst = (uint8_t)((op & 2) ? r : rm);
                x.src = (uint8_t)((op & 2) ? rm : r);
            } else if ((op == 0xf6 || op == 0xf7) && (ext >= 4 && ext <= 7)) {
                x.op = ext == 4 ? OP_UMUL : ext == 5 ? OP_SMUL : ext == 6 ? OP_UDIV : OP_IDIV;
                x.bits = (uint8_t)alu_width(op == 0xf6, size16, rex);
                x.src = (uint8_t)rm_operand(&c, &x, rex, m);
                if (x.bits == 8) x.src = (uint8_t)byte_operand(x.src, rex);
            } else if ((op == 0xf6 || op == 0xf7) && (ext == 2 || ext == 3)) {
                x.op = ext == 2 ? OP_ALU_NOT : OP_ALU_NEG;
                x.bits = op == 0xf6 ? 8 : (rex & 8) ? 64 : size16 ? 16 : 32;
                x.dst = (uint8_t)rm_operand(&c, &x, rex, m);
                if (x.bits == 8) x.dst = (uint8_t)byte_operand(x.dst, rex);
            } else if (op == 0x80 || op == 0x81 || op == 0x83 || ((op == 0xf6 || op == 0xf7) && ext == 0)) {
                x.op = (uint8_t)(op >= 0xf6 ? OP_ALU_TEST : alu_kind(ext));
                x.bits = (uint8_t)alu_width(op == 0x80 || op == 0xf6, size16, rex);
                x.dst = (uint8_t)rm_operand(&c, &x, rex, m);
                if (x.bits == 8) x.dst = (uint8_t)byte_operand(x.dst, rex);
                x.src = IMM_OPERAND;
                unsigned width = op == 0x83 || x.bits == 8 ? 1 : x.bits == 16 ? 2 : 4;
                x.mem.imm = (int32_t)signed_field(take(&c, width), width);
            } else if ((op == 0xfe || op == 0xff) && ext < 2) {
                x.op = ext == 0 ? OP_ALU_INC : OP_ALU_DEC;
                x.bits = (uint8_t)alu_width(op == 0xfe, size16, rex);
                x.dst = (uint8_t)rm_operand(&c, &x, rex, m);
                if (x.bits == 8) x.dst = (uint8_t)byte_operand(x.dst, rex);
                x.src = IMM_OPERAND;
                x.mem.imm = 1;
            } else if (mod != 3 && ((op == 0xff && ext == 6) || (op == 0x8f && ext == 0))) {
                x.op = op == 0xff ? OP_PUSH_MEM : OP_POP_MEM;
                x.bits = 64;
                unsigned rm = rm_operand(&c, &x, rex, m);
                if (x.op == OP_PUSH_MEM) x.src = (uint8_t)rm; else x.dst = (uint8_t)rm;
            } else if (op == 0xff && ext == 2) {
                x.op = OP_CALL_INDIRECT;
                x.bits = 64;
                x.src = (uint8_t)rm_operand(&c, &x, rex, m);
            } else if (op == 0xff && ext == 4) {
                x.op = mod == 3 ? OP_JMP_REG : OP_JMP_MEM;
                x.bits = 64;
                x.src = (uint8_t)rm_operand(&c, &x, rex, m);
            }
        }
    }

    if (c.truncated)
        return (DecodeResult){.status = c.truncated == 1 ? DEC_NEED_MORE : DEC_TOO_LONG, .consumed = (uint8_t)c.pos};

    if (fs && x.op != OP_LEA && x.op != OP_NOP) {
        if (x.op == OP_MOVS || x.op == OP_REP_MOVS || x.op == OP_LOAD || x.op == OP_STORE || x.op == OP_STORE_IMM ||
            x.src == MEM_OPERAND || x.dst == MEM_OPERAND)
            x.address_mode |= USE_FS;
        else
            return (DecodeResult){.status = DEC_ILLEGAL, .consumed = (uint8_t)c.pos};
    }

    if (repne || x.op == OP_ILLEGAL ||
        (locked && !(x.dst == MEM_OPERAND && (is_alu_rmw(x.op) || x.op == OP_XADD || x.op == OP_CMPXCHG_MEM || x.op == OP_XCHG_MEM))) ||
        (cs && (fs || x.op != OP_NOP)) ||
        (repeat && x.op != OP_REP_MOVS && x.op != OP_REP_STOS && x.op != OP_XMM_COPY && x.op != OP_XMM_LOW) ||
        (size16 && x.op != OP_NOP && x.op != OP_MOVS && x.op != OP_REP_MOVS && x.op != OP_STOS && x.op != OP_REP_STOS &&
         !is_scalar_alu(x.op) && !(x.op >= OP_BT_REG && x.op <= OP_BTC_REG) && x.op != OP_SCAN_LOW && x.op != OP_SCAN_HIGH &&
         x.op != OP_IMUL_IMM && x.op != OP_IMUL_REG && x.op != OP_UMUL && x.op != OP_SMUL && x.op != OP_UDIV && x.op != OP_IDIV && x.op != OP_SIGN_EXTEND_DX &&
         x.op != OP_SHIFT_LEFT && x.op != OP_SHIFT_RIGHT && x.op != OP_SHIFT_SIGNED_RIGHT &&
         x.op != OP_DOUBLE_LEFT && x.op != OP_DOUBLE_RIGHT && !is_xmm_op(x.op) &&
         x.op != OP_MOV_REG && x.op != OP_MOV_IMM && x.op != OP_XADD && x.op != OP_XCHG_REG && x.op != OP_XCHG_MEM &&
         x.op != OP_CMPXCHG_MEM && x.op != OP_MOVSX8 && x.op != OP_MOVSX16 && x.op != OP_CMOV && x.op != OP_SETCC &&
         x.op != OP_LOAD && x.op != OP_STORE && x.op != OP_STORE_IMM))
        return (DecodeResult){.status = DEC_ILLEGAL, .consumed = (uint8_t)c.pos};

    x.nbytes = (uint8_t)c.pos;
    return (DecodeResult){.rule = x, .status = DEC_OK, .consumed = (uint8_t)c.pos};
}
