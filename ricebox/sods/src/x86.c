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
        x->address_mode = sib >> 6;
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

/* Opcode families and group-1 ModRM extensions use the same three bits.
   ADC/SBB carry distinct operations even though the addressing shapes agree. */
static unsigned alu_width(int byte_form, int size16, unsigned rex) {
    return byte_form ? 8 : rex & 8 ? 64 : size16 ? 16 : 32;
}
static unsigned alu_kind(unsigned group) {
    static const uint8_t op[8] = {ALU_ADD, ALU_OR, ALU_ADC, ALU_SBB, ALU_AND, ALU_SUB, ALU_XOR, ALU_CMP};
    return op[group];
}

static unsigned rm_operand(Cursor *c, Insn *x, unsigned rex, unsigned m) {
    if ((m >> 6) == 3)
        return (m & 7) | ((rex & 1) << 3);
    address(c, x, rex, m >> 6, m & 7);
    return MEM_OPERAND;
}

static unsigned byte_operand(unsigned operand, unsigned rex) {
    /* Any REX prefix (even 40) changes AH..BH to SPL..DIL. Addressing
       registers use normal 64-bit numbering, independent of data width. */
    return !rex && operand >= 4 && operand < 8 ? HIGH8_OPERAND + operand - 4 : operand;
}

static Insn decode(const uint8_t *p, uint32_t n, uint64_t pc, int mapped) {
    if (mapped && n>=2 && p[0]==0x67 && p[1]==0xe8) {
        /* A direct near CALL has no address-size-selected effective address;
           its relative displacement still starts after the full instruction. */
        Insn x=decode(p+1,n-1,pc+1,mapped); if (x.op==CALL) ++x.nbytes; return x;
    }
    Cursor c = {p, n < 15 ? n : 15, 0, 1};
    Insn x = {0};
    unsigned op = take(&c, 1), rex = 0, size16 = 0, cs = 0, repeat = 0, repne = 0, fs = 0, locked = 0;
    /* Accept only the documented meaning of each prefix/opcode pair.
       In particular, 66 on another integer op cannot silently act as 32. */
    while (op == 0x66 || op == 0x2e || op == 0xf3 || (mapped && op == 0xf2) || op == 0x64 || op == 0xf0) {
        if (op == 0x66) size16 = 1;
        if (op == 0x2e) cs = 1;
        if (op == 0xf3) repeat = 1;
        if (op == 0xf2) repne = 1;
        if (op == 0x64) fs = 1;
        if (op == 0xf0) {
            if (locked) return (Insn){0};
            locked = 1;
        }
        op = take(&c, 1);
    }
    if (op >= 0x40 && op <= 0x4f) {
        rex = op;
        op = take(&c, 1);
    }
    x.bits = rex & 8 ? 64 : 32;
    if (op == 0xa4 || op == 0xa5) {
        x.op = repeat ? REP_MOVS : MOVS;
        x.bits = op == 0xa4 ? 8 : rex & 8 ? 64 : size16 ? 16 : 32;
    } else if (op == 0xaa || op == 0xab) {
        x.op = repeat ? REP_STOS : STOS;
        x.bits = op == 0xaa ? 8 : rex & 8 ? 64 : size16 ? 16 : 32;
    } else if (mapped && op == 0x9c) {
        x.op = PUSH_FLAGS; /* AMD64 PUSHFQ; 16-bit override is not in this profile. */
    } else if (op == 0xfc || op == 0xfd || (mapped && (op == 0xf5 || op == 0xf8 || op == 0xf9))) {
        x.op = CHANGE_FLAG; /* CLD/STD, or the mapped CPU's CMC/CLC/STC. */
        x.bits = op >= 0xfc ? 10 : 0;
        x.value = op == 0xf5 ? 2 : op & 1;
    } else if (op >= 0x50 && op <= 0x5f) {
        x.op = op < 0x58 ? PUSH_REG : POP_REG;
        x.dst = (op & 7) | ((rex & 1) << 3);
        x.bits = 64;
    } else if (op == 0x68 || op == 0x6a) {
        unsigned width = op == 0x68 ? 4 : 1;
        x.op = PUSH_IMM;
        x.value = signed_field(take(&c, width), width);
    } else if (op == 0xc9 && mapped && !size16) {
        x.op=LEAVE; x.base=5; x.index=NO_REG; x.dst=MEM_OPERAND;
    } else if (op == 0xc3 || op == 0xc2) {
        x.op = RET;
        x.value = 8 + (op == 0xc2 ? take(&c, 2) : 0);
    } else if (op >= 0xb0 && op <= 0xbf) {
        x.op = MOV_IMM;
        x.dst = (op & 7) | ((rex & 1) << 3);
        x.bits = op < 0xb8 ? 8 : rex & 8 ? 64 : size16 ? 16 : 32;
        if (x.bits == 8) x.dst = byte_operand(x.dst, rex);
        x.value = take(&c, x.bits / 8);
    } else if (op == 0x98) {
        x.op = EXTEND_ACC; /* CWDE or REX.W CDQE */
    } else if ((op < 0x40 && (op & 6) == 4) || op == 0xa8 || op == 0xa9) {
        x.bits = alu_width(!(op & 1), size16, rex);
        x.op = op == 0xa9 || op == 0xa8 ? ALU_TEST : alu_kind(op >> 3);
        x.dst = 0;
        x.src = IMM_OPERAND;
        x.mem.imm = (int32_t)take(&c, x.bits == 64 ? 4 : x.bits/8);
    } else if (op >= 0x90 && op <= 0x97) {
        /* Opcode 90 without REX.B is the architectural NOP, even when
           87 C0 would clear the upper half by writing EAX to itself. */
        x.dst = 0;
        x.src = (op & 7) | ((rex & 1) << 3);
        x.op = x.src == 0 ? NOP : XCHG_REG;
        x.bits = rex & 8 ? 64 : size16 ? 16 : 32;
    } else if (op == 0x0f || op == 0xe8 || op == 0xe9 || op == 0xeb || (op & 0xf0) == 0x70) {
        unsigned nrel = op == 0xe8 || op == 0xe9 || op == 0x0f ? 4 : 1;
        if (op == 0x0f) {
            unsigned second = take(&c, 1);
            if (second == 5)
                x.op = SYSCALL;
            else if (mapped && second==0x18 && !repeat && !repne && !size16) {
                unsigned m=take(&c,1);
                if ((m>>6)!=3 && ((m>>3)&7)<=3) {
                    // PREFETCHNTA/T0/T1/T2 may decline the hint. Consume its
                    // addressing bytes, but never read or grant guest memory.
                    (void)rm_operand(&c,&x,rex,m);x.op=NOP;
                }
            }
            else if (second == 0xa2 && mapped && !repeat && !size16 && !cs && !fs && !locked && !rex)
                x.op = CPUID;
            else if (second == 0x31 && mapped && !repeat && !size16 && !cs && !fs && !locked && !rex)
                x.op = RDTSC;
            else if (second == 0x1e && repeat && c.pos == 3 && take(&c, 1) == 0xfa) {
                /* F3 0F 1E FA: ENDBR64 has no effect with CET disabled.
                   c.pos excludes additional prefixes; F3 is part of the opcode. */
                x.op = NOP;
                repeat = 0;
            } else if ((second & 0xf0) == 0x40) {
                unsigned m = take(&c, 1);
                x.op = CMOV;
                x.bits = rex & 8 ? 64 : size16 ? 16 : 32;
                x.mem.predicate = second & 15;
                x.dst = ((m >> 3) & 7) | ((rex & 4) << 1);
                x.src = rm_operand(&c, &x, rex, m);
            } else if ((second & 0xf0) == 0x90) {
                unsigned m = take(&c, 1); /* SETcc ignores ModRM.reg; its only operand is r/m8. */
                x.op = SETCC;
                x.bits = 8;
                x.dst = byte_operand(rm_operand(&c, &x, rex, m), rex);
                x.mem.predicate = second & 15;
            } else if (second == 0xbc || second == 0xbd) {
                if (mapped && repeat) repeat=0; /* BMI1/ABM are not advertised: TZCNT/LZCNT aliases BSF/BSR here. */
                unsigned m = take(&c, 1);
                x.op = second == 0xbc ? SCAN_LOW : SCAN_HIGH;
                x.bits = rex & 8 ? 64 : size16 ? 16 : 32;
                x.dst = ((m >> 3) & 7) | ((rex & 4) << 1);
                x.src = rm_operand(&c, &x, rex, m);
            } else if (second == 0xa4 || second == 0xac) {
                unsigned m = take(&c, 1);
                if ((m >> 6) == 3) {
                    x.bits = rex & 8 ? 64 : size16 ? 16 : 32;
                    x.src = ((m >> 3) & 7) | ((rex & 4) << 1);
                    x.dst = (m & 7) | ((rex & 1) << 3);
                    x.mem.imm = take(&c, 1) & (x.bits == 64 ? 63 : 31);
                    /* 16-bit counts 17..31 have undefined results. */
                    if (x.mem.imm <= x.bits) x.op = second == 0xa4 ? DOUBLE_LEFT : DOUBLE_RIGHT;
                }
            } else if (second == 0xa3 || second == 0xba || (mapped && (second == 0xab || second == 0xb3 || second == 0xbb))) {
                unsigned m = take(&c, 1), reg = (m >> 3) & 7;
                /* Memory BT uses a signed bit-string displacement, not
                   register modulo arithmetic. Do not accept it here. */
                if ((m >> 6) == 3 && (second != 0xba || reg == 4 || (mapped && reg >= 4))) {
                    unsigned operation = second == 0xba ? reg - 4 : ((second >> 3) & 3);
                    x.op = (uint8_t[]){BT_REG,BTS_REG,BTR_REG,BTC_REG}[operation];
                    x.bits = rex & 8 ? 64 : size16 ? 16 : 32;
                    x.dst = (m & 7) | ((rex & 1) << 3); /* read-only bit base */
                    if (second != 0xba) x.src = reg | ((rex & 4) << 1);
                    else { x.src = IMM_OPERAND; x.value = take(&c, 1) & (x.bits - 1); }
                }
            } else if (second == 0xaf) {
                unsigned m = take(&c, 1);
                x.op = IMUL_REG;
                x.bits = rex & 8 ? 64 : size16 ? 16 : 32;
                x.dst = ((m >> 3) & 7) | ((rex & 4) << 1);
                x.src = rm_operand(&c, &x, rex, m);
            } else if (mapped && (second == 0xc0 || second == 0xc1)) {
                unsigned m=take(&c,1), reg=((m>>3)&7)|((rex&4)<<1), rm=rm_operand(&c,&x,rex,m);
                x.op=XADD; x.bits=alu_width(second==0xc0,size16,rex);
                x.src=x.bits==8 ? byte_operand(reg,rex) : reg;
                x.dst=x.bits==8 ? byte_operand(rm,rex) : rm;
            } else if (second == 0xb0 || second == 0xb1) {
                unsigned m = take(&c, 1);
                if ((m >> 6) != 3) {
                    unsigned source = ((m >> 3) & 7) | ((rex & 4) << 1);
                    x.op = CMPXCHG_MEM;
                    x.bits = second == 0xb0 ? 8 : rex & 8 ? 64 : size16 ? 16 : 32;
                    x.dst = rm_operand(&c, &x, rex, m);
                    x.src = x.bits == 8 ? byte_operand(source, rex) : source;
                }
            } else if (!repeat && ((size16 && (second==0x70 || second==0x72 || second==0xeb)) ||
                                   (!size16 && second==0xc6))) {
                unsigned m=take(&c,1), reg=(m>>3)&7;
                if ((m>>6)==3) {
                    x.dst=reg|((rex&4)<<1); x.src=(m&7)|((rex&1)<<3);
                    if(second==0x70 || second==0xc6) {
                        x.op=XMM_SHUFFLE; x.lane=second==0xc6; x.mem.imm=take(&c,1);
                    } else if(second==0xeb) x.op=XMM_OR;
                    else if(reg==2 || reg==6) {
                        x.op=XMM_DWORD_SHIFT; x.dst=x.src; x.lane=reg==6; x.mem.imm=take(&c,1);
                    }
                }
            } else if (mapped && size16 && !repne && !repeat && (second==0xc4 || second==0xc5)) {
                unsigned m=take(&c,1);
                if (second==0xc4 || (m>>6)==3) {
                    x.op=second==0xc4 ? XMM_INSERT_WORD : XMM_EXTRACT_WORD;
                    x.dst=((m>>3)&7)|((rex&4)<<1);x.src=rm_operand(&c,&x,rex,m);
                    x.mem.imm=take(&c,1)&7;
                }
            } else if (mapped && size16 && !repne && !repeat && (second==0x63 || second==0x67 || second==0x6b)) {
                unsigned m=take(&c,1);x.op=XMM_PACK_SAT;
                // 0: signed word to signed byte, 1: signed word to unsigned
                // byte, 2: signed dword to signed word.
                x.bits=second==0x63?0:second==0x67?1:2;
                x.dst=((m>>3)&7)|((rex&4)<<1);x.src=rm_operand(&c,&x,rex,m);
                if (x.src==MEM_OPERAND) x.address_mode|=ALIGN_16;
            } else if (mapped && size16 && !repne && !repeat && second==0xc6) {
                unsigned m=take(&c,1); x.op=XMM_SHUFFLE_PD;
                x.dst=((m>>3)&7)|((rex&4)<<1);x.src=rm_operand(&c,&x,rex,m);x.mem.imm=take(&c,1)&3;
                if (x.src==MEM_OPERAND) x.address_mode|=ALIGN_16;
            } else if (mapped && !size16 && (repne!=repeat) && second==0x70) {
                unsigned m=take(&c,1); x.op=XMM_SHUFFLE_WORDS; x.lane=repeat;
                x.dst=((m>>3)&7)|((rex&4)<<1);x.src=rm_operand(&c,&x,rex,m);x.mem.imm=take(&c,1);
                if (x.src==MEM_OPERAND) x.address_mode|=ALIGN_16;
                repeat=repne=0;
            } else if (mapped && repne && !repeat && !size16 &&
                       (second==0x58 || second==0x5c || second==0x59 || second==0x5e || second==0x5d || second==0x5f ||
                        second==0x2a || second==0x2c || second==0x2d)) {
                unsigned m=take(&c,1);
                x.dst=((m>>3)&7)|((rex&4)<<1); x.src=rm_operand(&c,&x,rex,m);
                if (second==0x2a) { x.op=FP_FROM_INT; x.bits=(rex&8)?5:4; }
                else if (second==0x2c || second==0x2d) {
                    x.op=FP_TO_INT; x.bits=(second==0x2c?6:10)+!!(rex&8);
                } else {
                    x.op=FP_BINARY; x.bits=second==0x58?0:second==0x5c?1:second==0x59?2:second==0x5e?3:second==0x5d?12:13;
                }
                repne=0;
            } else if (mapped && size16 && !repeat && !repne && (second==0x2e || second==0x2f)) {
                unsigned m=take(&c,1);
                x.op=FP_COMPARE; x.bits=second==0x2e?8:9;
                x.dst=((m>>3)&7)|((rex&4)<<1); x.src=rm_operand(&c,&x,rex,m);
            } else if (mapped && !size16 && !repne && !repeat && second==0xae) {
                unsigned m=take(&c,1), group=(m>>3)&7;
                if (m<192 && (group==2 || group==3)) {
                    x.op=FP_MXCSR; x.bits=group-2; x.dst=rm_operand(&c,&x,rex,m);
                }
            } else if (mapped && !size16 && (repne != repeat) && (second & 0xfe) == 0x10) {
                /* Legacy MOVSS and MOVSD. Register forms retain the untouched
                   destination bits; a memory load clears every upper bit. */
                unsigned m=take(&c,1),reg=((m>>3)&7)|((rex&4)<<1),rm=rm_operand(&c,&x,rex,m);
                x.op=XMM_SCALAR_MOVE; x.bits=repne ? 64 : 32;
                x.dst=(second&1)?rm:reg; x.src=(second&1)?reg:rm;
                repeat=repne=0;
            } else if (size16 && !repeat && (second == 0x6e || second == 0x7e)) {
                /* Legacy MOVD/MOVQ, not the unprefixed MMX or VEX forms. */
                unsigned m = take(&c, 1), reg = ((m >> 3) & 7) | ((rex & 4) << 1);
                unsigned rm = rm_operand(&c, &x, rex, m);
                x.op = second == 0x6e ? XMM_FROM_SCALAR : XMM_TO_SCALAR;
                x.dst = second == 0x6e ? reg : rm;
                x.src = second == 0x6e ? rm : reg;
            } else if ((!size16 && repeat && second == 0x7e) ||
                       (size16 && !repeat && second == 0xd6)) {
                /* XMM/m64 MOVQ uses the XMM register file in register
                   mode; 66 0F 7E instead names a GPR as its destination. */
                unsigned m = take(&c, 1), reg = ((m >> 3) & 7) | ((rex & 4) << 1);
                unsigned rm = rm_operand(&c, &x, rex, m);
                x.op = XMM_LOW;
                x.dst = second == 0x7e ? reg : rm;
                x.src = second == 0x7e ? rm : reg;
            } else if (!repeat && ((second & 0xfe) == 0x12 || (second & 0xfe) == 0x16)) {
                /* Legacy MOVLPS/LPD and MOVHPS/HPD. Only the bare load
                   opcodes also admit ModRM register mode (MOVHLPS/LHPS). */
                unsigned m = take(&c, 1), reg = ((m >> 3) & 7) | ((rex & 4) << 1);
                int store = second & 1;
                if ((m >> 6) != 3 || (!size16 && !store)) {
                    unsigned rm = rm_operand(&c, &x, rex, m);
                    x.op = XMM_LANE;
                    x.lane = (second & 4) != 0;
                    x.dst = store ? rm : reg;
                    x.src = store ? reg : rm;
                }
            } else if (mapped && size16 && !repeat && ((second >= 0x74 && second <= 0x76) || (second >= 0xf8 && second <= 0xfb) || second == 0xd7)) {
                unsigned m=take(&c,1);
                if (second != 0xd7 || (m >> 6) == 3) {
                    x.op=second<=0x76 ? XMM_PACKED_EQ : second>=0xf8 ? XMM_PACKED_SUB : XMM_BYTE_MASK;
                    x.bits=second<=0x76 ? 8u << (second-0x74) : second>=0xf8 ? 8u << (second-0xf8) : 8;
                    x.dst=((m>>3)&7)|((rex&4)<<1); x.src=rm_operand(&c,&x,rex,m);
                    if (x.src == MEM_OPERAND) x.address_mode |= ALIGN_16;
                }
            } else if (mapped && size16 && !repeat && second == 0x73) {
                unsigned m = take(&c,1), group = (m >> 3) & 7;
                if ((m >> 6) == 3 && (group == 3 || group == 7)) {
                    x.op=XMM_BYTES; x.src=x.dst=(m&7)|((rex&1)<<3);
                    x.lane=group == 7; x.value=take(&c,1);
                }
            } else if (mapped && size16 && !repeat && (second == 0xd4 || second == 0xdb || second == 0xdf)) {
                unsigned m=take(&c,1);
                x.op=second==0xd4 ? XMM_ADDQ : second==0xdb ? XMM_AND : XMM_ANDN; x.dst=((m>>3)&7)|((rex&4)<<1); x.src=rm_operand(&c,&x,rex,m);
                if (x.src == MEM_OPERAND) x.address_mode |= ALIGN_16;
            } else if(size16 && !repeat && ((second>=0x60 && second<=0x62) ||
                       (second>=0x68 && second<=0x6a) || second==0x6d)) {
                unsigned m=take(&c,1);
                if((m>>6)==3){
                    x.op=XMM_UNPACK; x.bits=second==0x6d?64:8u<<(second&3);
                    x.value=(second&8)!=0; /* half is independent of element width */
                    x.dst=((m>>3)&7)|((rex&4)<<1);
                    x.src=(m&7)|((rex&1)<<3);
                }
            } else if (!repeat && (second == 0x57 || (size16 && (second == 0x6c || second == 0xef)))) {
                /* Legacy XORPS/XORPD/PXOR have identical bit results. For a
                   mapped memory source check the whole aligned 16-byte read. */
                unsigned m=take(&c,1);
                if ((m>>6)==3 || (mapped && second!=0x6c)) {
                    x.op=second==0x6c ? XMM_LANE : XMM_XOR;
                    x.lane=1;
                    x.dst=((m>>3)&7)|((rex&4)<<1);
                    x.src=rm_operand(&c,&x,rex,m);
                    if (x.src==MEM_OPERAND) x.address_mode |= ALIGN_16;
                }
            } else if ((!repeat && ((second & 0xfe) == 0x10 || (second & 0xfe) == 0x28)) ||
                       (size16 != repeat && (second == 0x6f || second == 0x7f))) {
                /* 0F 28/29 and 66 0F 6F/7F require an aligned linear address.
                   F3 0F 6F/7F is MOVDQU; none of these inspect alignment
                   in register mode. Without 66/F3, 6F/7F is MMX, not XMM. */
                unsigned m = take(&c, 1), reg = ((m >> 3) & 7) | ((rex & 4) << 1);
                unsigned rm = rm_operand(&c, &x, rex, m);
                int store = second == 0x11 || second == 0x29 || second == 0x7f;
                if (rm == MEM_OPERAND && ((second & 0xfe) == 0x28 ||
                    (size16 && (second == 0x6f || second == 0x7f)))) x.address_mode |= ALIGN_16;
                x.op = XMM_COPY;
                x.dst = store ? rm : reg;
                x.src = store ? reg : rm;
            } else if (second == 0xbe || second == 0xbf) {
                unsigned source_bits = second == 0xbe ? 8 : 16;
                x.bits = rex & 8 ? 64 : size16 ? 16 : 32;
                if (x.bits > source_bits) {
                    unsigned m = take(&c, 1);
                    x.op = source_bits == 8 ? MOVSX8 : MOVSX16;
                    x.dst = ((m >> 3) & 7) | ((rex & 4) << 1);
                    x.src = rm_operand(&c, &x, rex, m);
                    if (source_bits == 8) x.src = byte_operand(x.src, rex);
                }
            } else if (second == 0xb6 || second == 0xb7) {
                unsigned m = take(&c, 1);
                x.op = MOVZX;
                x.bits = second == 0xb6 ? 8 : 16; /* Both r32 and r64 get the same zero extension. */
                x.dst = ((m >> 3) & 7) | ((rex & 4) << 1);
                x.src = rm_operand(&c, &x, rex, m);
                if (x.bits == 8) x.src = byte_operand(x.src, rex);
            } else if (second == 0x1f) {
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
        unsigned r = ext | ((rex & 4) << 1);
        if (mapped && mod==3 && ext<=1 && (op==0xc1 || op==0xd1 || op==0xd3) && !size16) {
            x.op=ext ? ROTR_REG : ROTL_REG; x.bits=(rex&8)?64:32;
            x.dst=(m&7)|((rex&1)<<3); x.src=op==0xd3?1:IMM_OPERAND;
            x.value=op==0xc1?take(&c,1):1;
        } else if ((op == 0xc0 || op == 0xc1 || (op >= 0xd0 && op <= 0xd3)) &&
            (ext == 4 || ext == 5 || ext == 7)) {
            x.op = ext == 4 ? SHIFT_LEFT : ext == 5 ? SHIFT_RIGHT : SHIFT_SIGNED_RIGHT;
            x.bits = !(op & 1) ? 8 : rex & 8 ? 64 : size16 ? 16 : 32;
            x.dst = rm_operand(&c, &x, rex, m);
            if (x.bits == 8) x.dst = byte_operand(x.dst, rex);
            x.src = (op & 2) ? 1 : IMM_OPERAND; /* D2/D3 use the original CL. */
            if (x.src == IMM_OPERAND) {
                unsigned count = op & 0x10 ? 1 : (unsigned)take(&c, 1);
                x.mem.imm = (int32_t)(count & (x.bits == 64 ? 63 : 31));
            }
        } else if (op == 0x69 || op == 0x6b) {
            x.op = IMUL_IMM;
            x.bits = rex & 8 ? 64 : size16 ? 16 : 32;
            x.dst = r;
            x.src = rm_operand(&c, &x, rex, m);
            unsigned width = op == 0x6b ? 1 : x.bits == 16 ? 2 : 4;
            x.mem.imm = (int32_t)signed_field(take(&c, width), width);
        } else if ((op == 0x86 || op == 0x87) && (mod == 3 || mapped)) {
            /* Mapped CPU rejects shared memories and does not yield inside
               an instruction. The checked, combined RMW is indivisible. */
            x.op = mod==3 ? XCHG_REG : XCHG_MEM;
            x.bits = op == 0x86 ? 8 : rex & 8 ? 64 : size16 ? 16 : 32;
            unsigned rm = rm_operand(&c, &x, rex, m);
            x.dst = x.bits == 8 ? byte_operand(rm, rex) : rm;
            x.src = x.bits == 8 ? byte_operand(r, rex) : r;
        } else if (op == 0x63) {
            x.op = MOVSXD;
            x.dst = r;
            x.src = rm_operand(&c, &x, rex, m);
        } else if ((op >= 0x88 && op <= 0x8b) || (op == 0x8d && mod != 3)) {
            unsigned rm = rm_operand(&c, &x, rex, m);
            int load = !!(op & 2);
            if (op != 0x8d) x.bits = !(op & 1) ? 8 : rex & 8 ? 64 : size16 ? 16 : 32;
            if (x.bits == 8) {
                r = byte_operand(r, rex);
                rm = byte_operand(rm, rex);
            }
            if (rm == MEM_OPERAND) {
                x.op = op == 0x8d ? LEA : load ? LOAD : STORE;
                x.src = x.dst = r;
            } else {
                x.op = MOV_REG;
                x.dst = load ? r : rm;
                x.src = load ? rm : r;
            }
        } else if ((op == 0xc6 || op == 0xc7) && ext == 0) {
            x.bits = op == 0xc6 ? 8 : rex & 8 ? 64 : size16 ? 16 : 32;
            x.dst = rm_operand(&c, &x, rex, m);
            if (x.bits == 8) x.dst = byte_operand(x.dst, rex);
            /* REX.W stores a sign-extended imm32; imm8/16 are exact. */
            unsigned width = x.bits == 64 ? 4 : x.bits / 8;
            uint32_t word = (uint32_t)take(&c, width);
            if (x.dst == MEM_OPERAND) {
                x.op = STORE_IMM;
                x.mem.imm = (int32_t)word;
            } else {
                x.op = MOV_IMM;
                x.value = x.bits == 64 ? signed_field(word, 4) : word;
            }
        } else if ((op < 0x40 && (op & 7) < 4) || op == 0x84 || op == 0x85) {
            x.op = op == 0x85 || op == 0x84 ? ALU_TEST : alu_kind(op >> 3);
            unsigned rm = rm_operand(&c, &x, rex, m);
            x.bits = alu_width(!(op & 1), size16, rex);
            if (x.bits == 8) {
                r = byte_operand(r, rex);
                rm = byte_operand(rm, rex);
            }
            x.dst = op & 2 ? r : rm;
            x.src = op & 2 ? rm : r;
        } else if ((op == 0xf6 || op == 0xf7) && (ext >= 4 && ext <= 6)) {
            x.op = ext == 4 ? UMUL : ext == 5 ? SMUL : UDIV;
            x.bits = alu_width(op == 0xf6,size16,rex);
            x.src = rm_operand(&c,&x,rex,m);
            if (x.bits == 8) x.src = byte_operand(x.src,rex);
        } else if ((op == 0xf6 || op == 0xf7) && (ext == 2 || ext == 3)) {
            x.op = ext == 2 ? ALU_NOT : ALU_NEG;
            x.bits = op == 0xf6 ? 8 : rex & 8 ? 64 : size16 ? 16 : 32;
            x.dst = rm_operand(&c, &x, rex, m);
            if (x.bits == 8) x.dst = byte_operand(x.dst, rex);
        } else if (op == 0x80 || op == 0x81 || op == 0x83 || ((op == 0xf6 || op == 0xf7) && ext == 0)) {
            x.op = op >= 0xf6 ? ALU_TEST : alu_kind(ext);
            x.bits = alu_width(op == 0x80 || op == 0xf6, size16, rex);
            x.dst = rm_operand(&c, &x, rex, m);
            if (x.bits == 8) x.dst = byte_operand(x.dst, rex);
            x.src = IMM_OPERAND;
            /* 83 extends imm8; the full-width immediate is at most 4 bytes. */
            unsigned width = op == 0x83 || x.bits == 8 ? 1 : x.bits == 16 ? 2 : 4;
            x.mem.imm = (int32_t)signed_field(take(&c, width), width);
        } else if ((op == 0xfe || op == 0xff) && ext < 2) {
            x.op = ext == 0 ? ALU_INC : ALU_DEC;
            x.bits = alu_width(op == 0xfe, size16, rex);
            x.dst = rm_operand(&c, &x, rex, m);
            if (x.bits == 8) x.dst = byte_operand(x.dst, rex);
            x.src = IMM_OPERAND;
            x.mem.imm = 1;
        } else if (mod != 3 && ((op == 0xff && ext == 6) || (op == 0x8f && ext == 0))) {
            x.op = op == 0xff ? PUSH_MEM : POP_MEM;
            x.bits = 64;
            unsigned rm = rm_operand(&c, &x, rex, m);
            if (x.op == PUSH_MEM) x.src = rm; else x.dst = rm;
        } else if (op == 0xff && ext == 2) {
            x.op = CALL_INDIRECT;
            x.bits = 64;
            x.src = rm_operand(&c, &x, rex, m);
        } else if (op == 0xff && ext == 4) {
            x.op = mod == 3 ? JMP_REG : JMP_MEM; /* Near jump reads a full 64-bit target. */
            x.bits = 64;
            x.src = rm_operand(&c, &x, rex, m);
        }
    }
    if (fs && x.op != LEA && x.op != NOP) {
        if (x.op == MOVS || x.op == REP_MOVS || x.op == LOAD || x.op == STORE || x.op == STORE_IMM ||
            x.src == MEM_OPERAND || x.dst == MEM_OPERAND)
            x.address_mode |= USE_FS;
        else return (Insn){0}; /* Only explicit memory operands; no ignored-prefix guessing. */
    }
    /* The current profile has one synchronous guest and unshared RAM.
       This admission does not implement inter-processor synchronization. */
    if (!c.ok || repne || x.op == ILLEGAL ||
        (locked && !(x.dst == MEM_OPERAND && (alu_rmw(x.op) || x.op == XADD || x.op == CMPXCHG_MEM || x.op == XCHG_MEM))) ||
        (cs && (fs || x.op != NOP)) ||
        (repeat && x.op != REP_MOVS && x.op != REP_STOS && x.op != XMM_COPY && x.op != XMM_LOW) ||
        (size16 && x.op != NOP && x.op != MOVS && x.op != REP_MOVS && x.op != STOS && x.op != REP_STOS &&
         !scalar_alu(x.op) && !(x.op >= BT_REG && x.op <= BTC_REG) && x.op != SCAN_LOW && x.op != SCAN_HIGH && x.op != IMUL_IMM && x.op != IMUL_REG && x.op != UMUL && x.op != SMUL && x.op != UDIV &&
         x.op != SHIFT_LEFT && x.op != SHIFT_RIGHT && x.op != SHIFT_SIGNED_RIGHT && x.op != DOUBLE_LEFT && x.op != DOUBLE_RIGHT && !xmm_op(x.op) &&
         x.op != MOV_REG && x.op != MOV_IMM && x.op != XADD && x.op != XCHG_REG && x.op != XCHG_MEM && x.op != CMPXCHG_MEM &&
         x.op != MOVSX8 && x.op != MOVSX16 && x.op != CMOV && x.op != SETCC &&
         x.op != LOAD && x.op != STORE && x.op != STORE_IMM))
        return (Insn){0};
    x.nbytes = c.pos;
    return x;
}

Insn x86_decode(const uint8_t *p, uint32_t n, uint64_t pc) { return decode(p,n,pc,0); }
Insn x86_mapped_decode(const uint8_t *p, uint32_t n, uint64_t pc) { return decode(p,n,pc,1); }
