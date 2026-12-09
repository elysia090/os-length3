#include "runner.h"

/* Tier-1: Pure-Wasm PIC Hot-Loop Trace Emitter.
   Operates strictly over ALREADY-VERIFIED Layer 1 PIC Rules in S_disp
   (zero speculative fetch, zero x86 decoding, zero loadBias dependence).
   Emits tiny Wasm 1.0 MVP functions (typically 150..500 B) with:
   - Live GPRs cached in Wasm locals (physical host CPU registers via TurboFan)
   - Backward dead-flag elimination (zero flag work for overwritten ALU ops)
   - Inline 32-byte-stride DTLB checks with exact fault rollback to Tier-0
   - Exact budget & Stop checks on every iteration (Proof 1 all-prefix exact)
   - Bias-independent `entry_pc` parameter (shared across processes & loadBiases!) */

enum {
    MAX_TRACE = 32,
    JIT_BUF_CAP = 8192,
    JIT_KEY_CAP = 1024
};

enum EdgeKind {
    EDGE_FALL = 0,       /* normal non-branch fallthrough */
    EDGE_BACK_UNCOND,    /* JMP -> header_pc */
    EDGE_BACK_COND,      /* JCC taken -> header_pc; fallthrough -> next (or exit if last) */
    EDGE_SIDE_ON_TAKEN,  /* JCC taken -> side-exit; fallthrough -> next */
    EDGE_SIDE_ON_NOT,    /* JCC not-taken -> side-exit; taken -> next */
    EDGE_JMP_FWD         /* unconditional JMP to next node in trace */
};

typedef struct {
    uint16_t disp_idx;
    int32_t  rel_pc;     /* disp[disp_idx].pc - header_pc */
    int32_t  exit_rel;   /* side-exit target - header_pc (when side-exit possible) */
    uint8_t  edge;       /* enum EdgeKind */
    uint8_t  flag_live;  /* 1 if flags from this insn can be read by JCC or exit */
    uint8_t  cf_needed;  /* 1 if CF from this insn must be tracked in $fl_cf */
    Rule     rule;
} TraceNode;

/* Emitted Wasm module & exact PIC trace key (read by host.mjs on STOP_COMPILE_LOOP) */
static uint8_t  jit_wasm[JIT_BUF_CAP];
static uint32_t jit_wasm_len = 0;
static uint8_t  jit_key[JIT_KEY_CAP];
static uint32_t jit_key_len = 0;
static uint16_t jit_hdr_disp = 0;
static uint8_t  jit_trace_len = 0;
static uint8_t  jit_trace_needs_eflags = 0;
uint16_t jit_last_exit[MAX_JIT_SLOTS];
uint8_t  jit_slot_flags[MAX_JIT_SLOTS];

/* ---------------- Minimal Wasm Binary Writer (non-inline for tiny runner.wasm!) ---------------- */

typedef struct {
    uint8_t *buf;
    uint32_t pos, cap;
    int err;
} WBuf;

static void wb_u8(WBuf *w, uint8_t b) {
    if (w->pos < w->cap) w->buf[w->pos++] = b; else w->err = 1;
}
static void wb_uleb(WBuf *w, uint32_t v) {
    do {
        uint8_t b = (uint8_t)(v & 0x7fu);
        v >>= 7;
        if (v) b |= 0x80u;
        wb_u8(w, b);
    } while (v);
}
static void wb_sleb32(WBuf *w, int32_t v) {
    for (;;) {
        uint8_t b = (uint8_t)(v & 0x7f);
        v >>= 7;
        if ((v == 0 && !(b & 0x40)) || (v == -1 && (b & 0x40))) {
            wb_u8(w, b);
            break;
        }
        wb_u8(w, b | 0x80u);
    }
}
static void wb_sleb64(WBuf *w, int64_t v) {
    for (;;) {
        uint8_t b = (uint8_t)(v & 0x7f);
        v >>= 7;
        if ((v == 0 && !(b & 0x40)) || (v == -1 && (b & 0x40))) {
            wb_u8(w, b);
            break;
        }
        wb_u8(w, b | 0x80u);
    }
}
static void wb_bytes(WBuf *w, const void *p, uint32_t n) {
    const uint8_t *s = (const uint8_t *)p;
    for (uint32_t i = 0; i < n; ++i) wb_u8(w, s[i]);
}
static void wb_str(WBuf *w, const char *s) {
    uint32_t n = 0; while (s[n]) ++n;
    wb_uleb(w, n);
    wb_bytes(w, s, n);
}

/* Wasm opcodes */
enum {
    W_BLOCK = 0x02, W_LOOP = 0x03, W_IF = 0x04, W_ELSE = 0x05, W_END = 0x0b,
    W_BR = 0x0c, W_BR_IF = 0x0d, W_RETURN = 0x0f, W_CALL = 0x10, W_DROP = 0x1a, W_SELECT = 0x1b,
    W_LGET = 0x20, W_LSET = 0x21, W_LTEE = 0x22,
    W_I32_LD = 0x28, W_I64_LD = 0x29, W_I32_LD8U = 0x2d,
    W_I64_LD8U = 0x31, W_I64_LD16U = 0x33, W_I64_LD32U = 0x35,
    W_I32_ST = 0x36, W_I64_ST = 0x37, W_I64_ST8 = 0x3c, W_I64_ST16 = 0x3d, W_I64_ST32 = 0x3e,
    W_I32_CONST = 0x41, W_I64_CONST = 0x42,
    W_I32_EQZ = 0x45, W_I32_EQ = 0x46, W_I32_NE = 0x47, W_I32_LTS = 0x48, W_I32_LEU = 0x4d,
    W_I64_EQZ = 0x50, W_I64_EQ = 0x51, W_I64_NE = 0x52, W_I64_LTS = 0x53, W_I64_LTU = 0x54,
    W_I64_GTS = 0x55, W_I64_LES = 0x57, W_I64_LEU = 0x58,
    W_I32_ADD = 0x6a, W_I32_SUB = 0x6b, W_I32_AND = 0x71, W_I32_OR = 0x72, W_I32_XOR = 0x73, W_I32_SHL = 0x74,
    W_I64_POPCNT = 0x7b, W_I64_ADD = 0x7c, W_I64_SUB = 0x7d, W_I64_AND = 0x83, W_I64_OR = 0x84, W_I64_XOR = 0x85,
    W_I64_SHL = 0x86, W_I64_SHRS = 0x87, W_I64_SHRU = 0x88,
    W_I32_WRAP = 0xa7, W_I64_EXTU32 = 0xad, W_I64_EXTS32 = 0xac,
    W_I64_EXT8S = 0xc2, W_I64_EXT16S = 0xc3, W_I64_EXT32S = 0xc4
};

static void w_i32(WBuf *w, int32_t v) { wb_u8(w, W_I32_CONST); wb_sleb32(w, v); }
static void w_i64(WBuf *w, int64_t v) { wb_u8(w, W_I64_CONST); wb_sleb64(w, v); }
static void w_lget(WBuf *w, uint32_t l) { wb_u8(w, W_LGET); wb_uleb(w, l); }
static void w_lset(WBuf *w, uint32_t l) { wb_u8(w, W_LSET); wb_uleb(w, l); }
static void w_ltee(WBuf *w, uint32_t l) { wb_u8(w, W_LTEE); wb_uleb(w, l); }
static void w_memop(WBuf *w, uint8_t op, uint32_t align, uint32_t off) {
    wb_u8(w, op); wb_uleb(w, align); wb_uleb(w, off);
}

/* ---------------- Trace Eligibility & Discovery ---------------- */

static int op_supported_in_jit(const Rule *r) {
    switch (r->op) {
    case OP_NOP:
    case OP_MOV_IMM:
    case OP_MOV_REG:
    case OP_LEA:
    case OP_LOAD:
    case OP_STORE:
    case OP_STORE_IMM:
    case OP_MOVZX:
    case OP_MOVSX8:
    case OP_MOVSX16:
    case OP_MOVSXD:
    case OP_JMP:
    case OP_JCC:
    case OP_BT_REG:
        return 1;
    case OP_ALU_ADD: case OP_ALU_SUB: case OP_ALU_AND: case OP_ALU_OR: case OP_ALU_XOR:
    case OP_ALU_INC: case OP_ALU_DEC: case OP_ALU_NOT: case OP_ALU_NEG:
        return r->dst != MEM_OPERAND; /* read-only memory ALU allowed below */
    case OP_ALU_CMP: case OP_ALU_TEST:
        return 1; /* even with MEM_OPERAND dst (e.g. BusyBox `cmpb $0, (%rax)`)! */
    case OP_SHIFT_LEFT: case OP_SHIFT_RIGHT: case OP_SHIFT_SIGNED_RIGHT:
        return r->dst != MEM_OPERAND && r->src == IMM_OPERAND;
    default:
        return 0;
    }
}

static int op_writes_flags(unsigned op) {
    switch (op) {
    case OP_ALU_ADD: case OP_ALU_SUB: case OP_ALU_CMP: case OP_ALU_AND: case OP_ALU_OR:
    case OP_ALU_XOR: case OP_ALU_TEST: case OP_ALU_INC: case OP_ALU_DEC: case OP_ALU_NEG:
    case OP_SHIFT_LEFT: case OP_SHIFT_RIGHT: case OP_SHIFT_SIGNED_RIGHT:
    case OP_BT_REG:
        return 1;
    default:
        return 0;
    }
}

static uint32_t flag_op_for_rule(const Rule *r) {
    unsigned sh = r->bits == 8 ? 0 : r->bits == 16 ? 1 : r->bits == 32 ? 2 : 3;
    switch (r->op) {
    case OP_ALU_ADD:  return FL_ADD8 + sh;
    case OP_ALU_SUB:
    case OP_ALU_CMP:
    case OP_ALU_NEG:  return FL_SUB8 + sh;
    case OP_ALU_AND:
    case OP_ALU_OR:
    case OP_ALU_XOR:
    case OP_ALU_TEST: return FL_LOGIC8 + sh;
    case OP_ALU_INC:  return FL_INC8 + sh;
    case OP_ALU_DEC:  return FL_DEC8 + sh;
    case OP_SHIFT_LEFT:  return (r->bits == 64 && r->mem.imm > 0 && r->mem.imm < 64) ? FL_SHL64 : FL_NONE;
    case OP_SHIFT_RIGHT: return (r->bits == 64 && r->mem.imm > 0 && r->mem.imm < 64) ? FL_SHR64 : FL_NONE;
    default: return FL_NONE;
    }
}

/* Check if walking hot edges from `start_d` reaches `header_rel` within `rem` steps */
static int reaches_header(uint16_t start_d, uint32_t header_rel, unsigned rem) {
    uint16_t cur = start_d;
    while (rem-- && cur) {
        const DispEntry *de = &disp[cur];
        if (!de->rule.op || !op_supported_in_jit(&de->rule)) return 0;
        if (de->rule.op == OP_JMP) {
            if (de->rel_pc + (uint32_t)de->rule.value == header_rel) return 1;
            cur = de->tgt_disp;
        } else if (de->rule.op == OP_JCC) {
            if (de->rel_pc + (uint32_t)de->rule.value == header_rel) return 1;
            int taken = (de->hot_cnt & 0x8000u) != 0;
            cur = taken ? de->tgt_disp : de->next_disp;
        } else {
            cur = de->next_disp;
        }
    }
    return 0;
}

static unsigned build_trace(uint16_t header_d, TraceNode tn[MAX_TRACE]) {
    if (!header_d || !disp[header_d].rule.op) return 0;
    uint32_t header_rel = disp[header_d].rel_pc;
    uint16_t cur = header_d;
    unsigned n = 0;

    while (n < MAX_TRACE && cur) {
        const DispEntry *de = &disp[cur];
        if (!de->rule.op || !runner_disp_authorized(cur) || !op_supported_in_jit(&de->rule)) return 0;
        for (unsigned j = 0; j < n; ++j) if (tn[j].disp_idx == cur) return 0;

        int32_t rel = (int32_t)(de->rel_pc - header_rel);
        if (rel < -32768 || rel > 32767) return 0;

        TraceNode *t = &tn[n++];
        *t = (TraceNode){.disp_idx = cur, .rel_pc = rel, .rule = de->rule};

        if (de->rule.op == OP_JMP) {
            uint32_t tgt = de->rel_pc + (uint32_t)de->rule.value;
            if (tgt == header_rel) {
                t->edge = EDGE_BACK_UNCOND;
                return n;
            }
            t->edge = EDGE_JMP_FWD;
            cur = de->tgt_disp;
        } else if (de->rule.op == OP_JCC) {
            uint32_t tgt = de->rel_pc + (uint32_t)de->rule.value;
            uint32_t fall = de->rel_pc + de->rule.nbytes;
            if (tgt == header_rel) {
                t->edge = EDGE_BACK_COND;
                t->exit_rel = (int32_t)(fall - header_rel);
                if (de->next_disp && n < MAX_TRACE && reaches_header(de->next_disp, header_rel, MAX_TRACE - n)) {
                    cur = de->next_disp;
                    continue;
                }
                return n;
            }
            int last_taken = (de->hot_cnt & 0x8000u) != 0;
            if (last_taken && de->tgt_disp && reaches_header(de->tgt_disp, header_rel, MAX_TRACE - n)) {
                t->edge = EDGE_SIDE_ON_NOT;
                t->exit_rel = (int32_t)(fall - header_rel);
                cur = de->tgt_disp;
            } else if (de->next_disp && reaches_header(de->next_disp, header_rel, MAX_TRACE - n)) {
                t->edge = EDGE_SIDE_ON_TAKEN;
                t->exit_rel = (int32_t)(tgt - header_rel);
                cur = de->next_disp;
            } else if (!last_taken && de->tgt_disp && reaches_header(de->tgt_disp, header_rel, MAX_TRACE - n)) {
                t->edge = EDGE_SIDE_ON_NOT;
                t->exit_rel = (int32_t)(fall - header_rel);
                cur = de->tgt_disp;
            } else {
                return 0;
            }
        } else {
            t->edge = EDGE_FALL;
            cur = de->next_disp;
        }
    }
    return 0;
}

uint16_t jit_measure_trace_len(uint16_t header_d) {
    TraceNode tn[MAX_TRACE];
    unsigned n = build_trace(header_d, tn);
    return (n >= 2 && n <= MAX_TRACE) ? (uint16_t)n : 0;
}

/* ---------------- Register & Flag Liveness + Codegen ---------------- */

typedef struct {
    WBuf *w;
    TraceNode *tn;
    unsigned n;
    uint32_t gpr_read_mask;
    uint32_t gpr_write_mask;
    uint8_t  reg_loc[16]; /* Wasm local index for GPR r (0xff if unused) */
    uint32_t l_fla, l_flb, l_flres, l_t0, l_t1, l_ea;
    uint32_t l_init_steps, l_phys, l_cf, l_exit_id, l_tmp32, l_last_flop;
    uint32_t end_flop;
    int end_cf_kind;
    int end_bt_active;
    int multi_back;
} JitCtx;

static void mark_addr_regs(JitCtx *c, const Rule *r) {
    if (r->base < NO_REG) c->gpr_read_mask |= 1u << r->base;
    if (r->index < NO_REG) c->gpr_read_mask |= 1u << r->index;
}
static void mark_src_reg(JitCtx *c, unsigned op) {
    if (op < 16) c->gpr_read_mask |= 1u << op;
    else if (op >= HIGH8_OPERAND) c->gpr_read_mask |= 1u << (op - HIGH8_OPERAND);
}
static void mark_dst_reg(JitCtx *c, unsigned op, unsigned bits) {
    unsigned r = op >= HIGH8_OPERAND ? op - HIGH8_OPERAND : op;
    if (r < 16) {
        c->gpr_write_mask |= 1u << r;
        if (bits < 32 || op >= HIGH8_OPERAND) c->gpr_read_mask |= 1u << r;
    }
}

/* Emit reading guest register/partial into top of Wasm stack (i64, zero-extended to bits) */
static void emit_rd_gpr(JitCtx *c, unsigned op, unsigned bits) {
    WBuf *w = c->w;
    if (op >= HIGH8_OPERAND) {
        w_lget(w, c->reg_loc[op - HIGH8_OPERAND]);
        w_i64(w, 8); wb_u8(w, W_I64_SHRU);
        w_i64(w, 0xff); wb_u8(w, W_I64_AND);
        return;
    }
    w_lget(w, c->reg_loc[op]);
    if (bits == 32) { w_i64(w, 0xffffffffll); wb_u8(w, W_I64_AND); }
    else if (bits == 16) { w_i64(w, 0xffffll); wb_u8(w, W_I64_AND); }
    else if (bits == 8) { w_i64(w, 0xffll); wb_u8(w, W_I64_AND); }
}

/* Emit writing top-of-stack i64 into guest register/partial local */
static void emit_wr_gpr(JitCtx *c, unsigned op, unsigned bits) {
    WBuf *w = c->w;
    if (op >= HIGH8_OPERAND) {
        unsigned r = op - HIGH8_OPERAND;
        w_i64(w, 0xff); wb_u8(w, W_I64_AND);
        w_i64(w, 8); wb_u8(w, W_I64_SHL);
        w_lget(w, c->reg_loc[r]);
        w_i64(w, ~0xff00ll); wb_u8(w, W_I64_AND);
        wb_u8(w, W_I64_OR);
        w_lset(w, c->reg_loc[r]);
        return;
    }
    if (bits == 64) {
        w_lset(w, c->reg_loc[op]);
    } else if (bits == 32) {
        wb_u8(w, W_I32_WRAP); wb_u8(w, W_I64_EXTU32);
        w_lset(w, c->reg_loc[op]);
    } else {
        int64_t m = bits == 16 ? 0xffffll : 0xffll;
        w_i64(w, m); wb_u8(w, W_I64_AND);
        w_lget(w, c->reg_loc[op]);
        w_i64(w, ~m); wb_u8(w, W_I64_AND);
        wb_u8(w, W_I64_OR);
        w_lset(w, c->reg_loc[op]);
    }
}

static void emit_sign_ext_tos(WBuf *w, unsigned bits) {
    if (bits == 8) wb_u8(w, W_I64_EXT8S);
    else if (bits == 16) wb_u8(w, W_I64_EXT16S);
    else if (bits == 32) wb_u8(w, W_I64_EXT32S);
}

/* Compute effective address into `$ea` */
static void emit_ea(JitCtx *c, const Rule *r, int32_t next_rel, int with_fs) {
    WBuf *w = c->w;
    int have = 0;
    if (r->base < NO_REG) {
        w_lget(w, c->reg_loc[r->base]);
        have = 1;
    } else if (r->base == NEXT_PC) {
        w_lget(w, 0); /* $epc */
        if (next_rel) { w_i64(w, next_rel); wb_u8(w, W_I64_ADD); }
        have = 1;
    }
    if (r->index < NO_REG) {
        w_lget(w, c->reg_loc[r->index]);
        unsigned sc = r->address_mode & SCALE_MASK;
        if (sc) { w_i64(w, sc); wb_u8(w, W_I64_SHL); }
        if (have) wb_u8(w, W_I64_ADD);
        have = 1;
    }
    if (r->mem.disp || !have) {
        w_i64(w, r->mem.disp);
        if (have) wb_u8(w, W_I64_ADD);
    }
    if (with_fs && (r->address_mode & USE_FS)) {
        w_i32(w, (int32_t)(uint32_t)(uintptr_t)&cpu.fs_base);
        w_memop(w, W_I64_LD, 3, 0);
        wb_u8(w, W_I64_ADD);
    }
    w_lset(w, c->l_ea);
}

/* Store lazy flag tuple to `cpu` on cold exit (side-exit, budget-exit, or fault).
   When bt_active == 1 and flop is FL_LOGIC*, materializes exact RFLAGS with BT's CF! */
static void emit_store_exit_flags(JitCtx *c, uint32_t flop, int cf_kind, int dynamic_flop, int bt_active) {
    WBuf *w = c->w;
    if (bt_active && !dynamic_flop && flop >= FL_LOGIC8 && flop <= FL_LOGIC64) {
        unsigned bits = (flop == FL_LOGIC8) ? 8 : (flop == FL_LOGIC16) ? 16 : (flop == FL_LOGIC32) ? 32 : 64;
        /* cpu.rflags = (cpu.rflags & ~0x8d5) | 2 | $fl_cf | ZF | SF | PF; cpu.fl_op = FL_NONE */
        w_i32(w, (int32_t)(uint32_t)(uintptr_t)&cpu.rflags);
        w_i32(w, (int32_t)(uint32_t)(uintptr_t)&cpu.rflags);
        w_memop(w, W_I64_LD, 3, 0);
        w_i64(w, ~0x8d5ll); wb_u8(w, W_I64_AND);
        w_i64(w, 2); wb_u8(w, W_I64_OR);
        w_lget(w, c->l_cf); wb_u8(w, W_I64_EXTU32); wb_u8(w, W_I64_OR);
        /* ZF = (flres == 0) << 6 */
        w_lget(w, c->l_flres); wb_u8(w, W_I64_EQZ); w_i32(w, 6); wb_u8(w, W_I32_SHL);
        wb_u8(w, W_I64_EXTU32); wb_u8(w, W_I64_OR);
        /* SF = ((flres >> (bits-1)) & 1) << 7 */
        w_lget(w, c->l_flres); w_i64(w, (int64_t)(bits - 1)); wb_u8(w, W_I64_SHRU);
        w_i64(w, 1); wb_u8(w, W_I64_AND); w_i64(w, 7); wb_u8(w, W_I64_SHL); wb_u8(w, W_I64_OR);
        /* PF = (((popcnt(flres & 0xff) & 1) ^ 1) << 2) */
        w_lget(w, c->l_flres); w_i64(w, 0xff); wb_u8(w, W_I64_AND); wb_u8(w, W_I64_POPCNT);
        w_i64(w, 1); wb_u8(w, W_I64_AND); w_i64(w, 1); wb_u8(w, W_I64_XOR);
        w_i64(w, 2); wb_u8(w, W_I64_SHL); wb_u8(w, W_I64_OR);
        w_memop(w, W_I64_ST, 3, 0);
        w_i32(w, (int32_t)(uint32_t)(uintptr_t)&cpu.fl_op); w_i32(w, FL_NONE); w_memop(w, W_I32_ST, 2, 0);
        return;
    }
    if (!dynamic_flop && flop == FL_NONE) {
        if (cf_kind == 2) {
            w_i32(w, (int32_t)(uint32_t)(uintptr_t)&cpu.rflags);
            w_i32(w, (int32_t)(uint32_t)(uintptr_t)&cpu.rflags);
            w_memop(w, W_I64_LD, 3, 0);
            w_i64(w, ~1ll); wb_u8(w, W_I64_AND);
            w_lget(w, c->l_cf); wb_u8(w, W_I64_EXTU32); wb_u8(w, W_I64_OR);
            w_memop(w, W_I64_ST, 3, 0);
        }
        return;
    }
    if (cf_kind == 1) {
        w_i32(w, (int32_t)(uint32_t)(uintptr_t)&cpu.rflags);
        w_i32(w, (int32_t)(uint32_t)(uintptr_t)&cpu.rflags);
        w_memop(w, W_I64_LD, 3, 0);
        w_i64(w, ~1ll); wb_u8(w, W_I64_AND);
        w_memop(w, W_I64_ST, 3, 0);
    } else if (cf_kind == 2) {
        w_i32(w, (int32_t)(uint32_t)(uintptr_t)&cpu.rflags);
        w_i32(w, (int32_t)(uint32_t)(uintptr_t)&cpu.rflags);
        w_memop(w, W_I64_LD, 3, 0);
        w_i64(w, ~1ll); wb_u8(w, W_I64_AND);
        w_lget(w, c->l_cf); wb_u8(w, W_I64_EXTU32); wb_u8(w, W_I64_OR);
        w_memop(w, W_I64_ST, 3, 0);
    }
    w_i32(w, (int32_t)(uint32_t)(uintptr_t)&cpu.fl_a);   w_lget(w, c->l_fla);   w_memop(w, W_I64_ST, 3, 0);
    w_i32(w, (int32_t)(uint32_t)(uintptr_t)&cpu.fl_b);   w_lget(w, c->l_flb);   w_memop(w, W_I64_ST, 3, 0);
    w_i32(w, (int32_t)(uint32_t)(uintptr_t)&cpu.fl_res); w_lget(w, c->l_flres); w_memop(w, W_I64_ST, 3, 0);
    w_i32(w, (int32_t)(uint32_t)(uintptr_t)&cpu.fl_op);
    if (dynamic_flop) w_lget(w, c->l_last_flop); else w_i32(w, (int32_t)flop);
    w_memop(w, W_I32_ST, 2, 0);
}

/* Emit a cold fault rollback block at instruction index `k` (breaks out of `$done` via depth) */
static void emit_fault_rollback(JitCtx *c, unsigned k, uint32_t cur_flop, int cur_cf_kind, int bt_active, uint32_t br_depth) {
    WBuf *w = c->w;
    w_i32(w, (int32_t)(uint32_t)(uintptr_t)&cpu.jit_fault);
    w_i32(w, 0);
    w_memop(w, 0x3a, 0, 0);
    if (k > 0) {
        w_lget(w, 1); w_i32(w, (int32_t)k); wb_u8(w, W_I32_SUB); w_lset(w, 1);
    }
    w_i32(w, (int32_t)(uint32_t)(uintptr_t)&cpu.pc);
    w_lget(w, 0);
    if (c->tn[k].rel_pc) { w_i64(w, c->tn[k].rel_pc); wb_u8(w, W_I64_ADD); }
    w_memop(w, W_I64_ST, 3, 0);
    emit_store_exit_flags(c, cur_flop, cur_cf_kind, 0, bt_active);
    if (cur_flop == FL_NONE && (c->end_flop != FL_NONE || c->end_cf_kind != 0)) {
        /* Theorem A2 Obligation T2+T3: if faulting at index < first flag-writer on iteration >= 2,
           commit the previous iteration's tail flags before rolling back to Tier-0! */
        w_lget(w, c->l_init_steps); w_lget(w, 1); wb_u8(w, W_I32_NE);
        wb_u8(w, W_IF); wb_u8(w, 0x40);
            emit_store_exit_flags(c, c->end_flop, c->end_cf_kind, c->multi_back, c->end_bt_active);
        wb_u8(w, W_END);
    }
    w_i32(w, -1); w_lset(w, c->l_exit_id);
    wb_u8(w, W_BR); wb_uleb(w, br_depth);
}

/* Emit inline DTLB load of width `bytes` from `$ea` -> pushes i64 value on stack */
static void emit_mem_load(JitCtx *c, unsigned bytes, unsigned k, uint32_t cur_flop, int cur_cf_kind, int bt_active, uint32_t done_depth) {
    WBuf *w = c->w;
    uint8_t ld_op = bytes == 8 ? W_I64_LD : bytes == 4 ? W_I64_LD32U : bytes == 2 ? W_I64_LD16U : W_I64_LD8U;
    uint32_t dtlb_addr = (uint32_t)(uintptr_t)&dtlb[0];

    w_lget(w, c->l_ea); wb_u8(w, W_I32_WRAP); w_i32(w, 4095); wb_u8(w, W_I32_AND); w_ltee(w, c->l_tmp32);
    w_i32(w, (int32_t)(4096u - bytes)); wb_u8(w, W_I32_LEU);
    w_lget(w, c->l_ea); w_i64(w, 12); wb_u8(w, W_I64_SHRU); w_ltee(w, c->l_t0);
    wb_u8(w, W_I32_WRAP); w_i32(w, DTLB_MASK); wb_u8(w, W_I32_AND);
    w_i32(w, 5); wb_u8(w, W_I32_SHL);
    w_i32(w, (int32_t)dtlb_addr); wb_u8(w, W_I32_ADD); w_ltee(w, c->l_phys);
    w_memop(w, W_I64_LD, 3, 0); /* r_tag */
    w_lget(w, c->l_t0); w_i64(w, 1); wb_u8(w, W_I64_ADD); wb_u8(w, W_I64_EQ);
    wb_u8(w, W_I32_AND);
    wb_u8(w, W_IF); wb_u8(w, 0x7e); /* (result i64) */
        w_lget(w, c->l_phys); w_memop(w, W_I32_LD, 2, 16);
        w_lget(w, c->l_tmp32); wb_u8(w, W_I32_ADD);
        w_memop(w, ld_op, 0, 0);
    wb_u8(w, W_ELSE);
        w_lget(w, c->l_ea); w_i32(w, (int32_t)bytes);
        wb_u8(w, W_CALL); wb_uleb(w, 0);
        w_i32(w, (int32_t)(uint32_t)(uintptr_t)&cpu.jit_fault);
        w_memop(w, W_I32_LD8U, 0, 0);
        wb_u8(w, W_IF); wb_u8(w, 0x40);
            emit_fault_rollback(c, k, cur_flop, cur_cf_kind, bt_active, done_depth + 2);
        wb_u8(w, W_END);
    wb_u8(w, W_END);
}

/* Emit inline DTLB store of width `bytes` from `$t1` (value) to `$ea` */
static void emit_mem_store(JitCtx *c, unsigned bytes, unsigned k, uint32_t cur_flop, int cur_cf_kind, int bt_active, uint32_t done_depth) {
    WBuf *w = c->w;
    uint8_t st_op = bytes == 8 ? W_I64_ST : bytes == 4 ? W_I64_ST32 : bytes == 2 ? W_I64_ST16 : W_I64_ST8;
    uint32_t dtlb_addr = (uint32_t)(uintptr_t)&dtlb[0];

    w_lget(w, c->l_ea); wb_u8(w, W_I32_WRAP); w_i32(w, 4095); wb_u8(w, W_I32_AND); w_ltee(w, c->l_tmp32);
    w_i32(w, (int32_t)(4096u - bytes)); wb_u8(w, W_I32_LEU);
    w_lget(w, c->l_ea); w_i64(w, 12); wb_u8(w, W_I64_SHRU); w_ltee(w, c->l_t0);
    wb_u8(w, W_I32_WRAP); w_i32(w, DTLB_MASK); wb_u8(w, W_I32_AND);
    w_i32(w, 5); wb_u8(w, W_I32_SHL);
    w_i32(w, (int32_t)dtlb_addr); wb_u8(w, W_I32_ADD); w_ltee(w, c->l_phys);
    w_memop(w, W_I64_LD, 3, 8); /* w_tag */
    w_lget(w, c->l_t0); w_i64(w, 1); wb_u8(w, W_I64_ADD); wb_u8(w, W_I64_EQ);
    wb_u8(w, W_I32_AND);
    wb_u8(w, W_IF); wb_u8(w, 0x40);
        w_lget(w, c->l_phys); w_memop(w, W_I32_LD, 2, 16);
        w_lget(w, c->l_tmp32); wb_u8(w, W_I32_ADD);
        w_lget(w, c->l_t1);
        w_memop(w, st_op, 0, 0);
    wb_u8(w, W_ELSE);
        w_lget(w, c->l_ea); w_i32(w, (int32_t)bytes); w_lget(w, c->l_t1);
        wb_u8(w, W_CALL); wb_uleb(w, 1);
        wb_u8(w, W_I32_EQZ);
        wb_u8(w, W_IF); wb_u8(w, 0x40);
            emit_fault_rollback(c, k, cur_flop, cur_cf_kind, bt_active, done_depth + 2);
        wb_u8(w, W_END);
    wb_u8(w, W_END);
}

static unsigned flop_bits(uint32_t flop) {
    if (flop == FL_SHL64 || flop == FL_SHR64) return 64;
    unsigned off = (flop - FL_ADD8) & 3u;
    return off == 0 ? 8 : off == 1 ? 16 : off == 2 ? 32 : 64;
}

/* Emit exact i32 condition (0 or 1) for x86 condition code `cc` from abstract flag state!
   Returns 0 if unsupported (causing trace decline). */
static int emit_cc_test(JitCtx *c, unsigned cc, uint32_t flop, int cf_kind, int bt_active) {
    WBuf *w = c->w;
    unsigned inv = cc & 1u;
    unsigned kind = cc >> 1;

    if (bt_active) {
        if (kind != 1) return 0; /* only B/AE after BT */
        w_lget(w, c->l_cf);
        if (inv) wb_u8(w, W_I32_EQZ);
        return 1;
    }
    if (flop == FL_NONE) return 0; /* condition depends on pre-loop flags -> decline for simplicity */
    unsigned bits = flop_bits(flop);
    int is_sub = (flop >= FL_SUB8 && flop <= FL_SUB64);
    int is_add = (flop >= FL_ADD8 && flop <= FL_ADD64);
    int is_log = (flop >= FL_LOGIC8 && flop <= FL_LOGIC64);
    int is_inc = (flop >= FL_INC8 && flop <= FL_INC64);
    int is_dec = (flop >= FL_DEC8 && flop <= FL_DEC64);

    switch (kind) {
    case 2: /* E / NE (ZF) */
        w_lget(w, c->l_flres);
        wb_u8(w, W_I64_EQZ);
        break;
    case 1: /* B / AE (CF) */
        if (is_sub) { w_lget(w, c->l_fla); w_lget(w, c->l_flb); wb_u8(w, W_I64_LTU); }
        else if (is_add) { w_lget(w, c->l_flres); w_lget(w, c->l_fla); wb_u8(w, W_I64_LTU); }
        else if (is_log) { w_i32(w, 0); }
        else if (is_inc || is_dec) {
            if (cf_kind == 1) w_i32(w, 0);
            else if (cf_kind == 2) w_lget(w, c->l_cf);
            else {
                w_i32(w, (int32_t)(uint32_t)(uintptr_t)&cpu.rflags);
                w_memop(w, W_I32_LD8U, 0, 0);
                w_i32(w, 1); wb_u8(w, W_I32_AND);
            }
        } else if (flop == FL_SHL64) {
            w_lget(w, c->l_fla); w_i64(w, 64); w_lget(w, c->l_flb); wb_u8(w, W_I64_SUB);
            wb_u8(w, W_I64_SHRU); wb_u8(w, W_I32_WRAP); w_i32(w, 1); wb_u8(w, W_I32_AND);
        } else if (flop == FL_SHR64) {
            w_lget(w, c->l_fla); w_lget(w, c->l_flb); w_i64(w, 1); wb_u8(w, W_I64_SUB);
            wb_u8(w, W_I64_SHRU); wb_u8(w, W_I32_WRAP); w_i32(w, 1); wb_u8(w, W_I32_AND);
        } else return 0;
        break;
    case 3: /* BE / A (CF | ZF) */
        if (is_sub) {
            w_lget(w, c->l_fla); w_lget(w, c->l_flb); wb_u8(w, W_I64_LEU);
        } else {
            if (!emit_cc_test(c, 2, flop, cf_kind, 0)) return 0;
            w_lget(w, c->l_flres); wb_u8(w, W_I64_EQZ);
            wb_u8(w, W_I32_OR);
        }
        break;
    case 4: /* S / NS (SF) */
        w_lget(w, c->l_flres);
        if (bits == 64) { w_i64(w, 0); wb_u8(w, W_I64_LTS); }
        else { w_i64(w, (int64_t)(bits - 1)); wb_u8(w, W_I64_SHRU); wb_u8(w, W_I32_WRAP); w_i32(w, 1); wb_u8(w, W_I32_AND); }
        break;
    case 6: /* L / GE (SF ^ OF) */
        if (is_sub) {
            w_lget(w, c->l_fla); emit_sign_ext_tos(w, bits);
            w_lget(w, c->l_flb); emit_sign_ext_tos(w, bits);
            wb_u8(w, W_I64_LTS);
        } else if (is_log) {
            w_lget(w, c->l_flres);
            if (bits == 64) { w_i64(w, 0); wb_u8(w, W_I64_LTS); }
            else { w_i64(w, (int64_t)(bits - 1)); wb_u8(w, W_I64_SHRU); wb_u8(w, W_I32_WRAP); w_i32(w, 1); wb_u8(w, W_I32_AND); }
        } else {
            if (!emit_cc_test(c, 8, flop, cf_kind, 0)) return 0;
            if (!emit_cc_test(c, 0, flop, cf_kind, 0)) return 0;
            wb_u8(w, W_I32_XOR);
        }
        break;
    case 7: /* LE / G (ZF | (SF ^ OF)) */
        if (is_sub) {
            w_lget(w, c->l_fla); emit_sign_ext_tos(w, bits);
            w_lget(w, c->l_flb); emit_sign_ext_tos(w, bits);
            wb_u8(w, W_I64_LES);
        } else {
            w_lget(w, c->l_flres); wb_u8(w, W_I64_EQZ);
            if (!emit_cc_test(c, 12, flop, cf_kind, 0)) return 0;
            wb_u8(w, W_I32_OR);
        }
        break;
    case 0: /* O / NO (OF) */
        if (is_log) { w_i32(w, 0); }
        else if (is_add || is_inc) {
            w_lget(w, c->l_fla); w_lget(w, c->l_flres); wb_u8(w, W_I64_XOR);
            w_lget(w, c->l_flb); w_lget(w, c->l_flres); wb_u8(w, W_I64_XOR);
            wb_u8(w, W_I64_AND); w_i64(w, (int64_t)(bits - 1)); wb_u8(w, W_I64_SHRU);
            wb_u8(w, W_I32_WRAP); w_i32(w, 1); wb_u8(w, W_I32_AND);
        } else if (is_sub || is_dec) {
            w_lget(w, c->l_fla); w_lget(w, c->l_flb); wb_u8(w, W_I64_XOR);
            w_lget(w, c->l_fla); w_lget(w, c->l_flres); wb_u8(w, W_I64_XOR);
            wb_u8(w, W_I64_AND); w_i64(w, (int64_t)(bits - 1)); wb_u8(w, W_I64_SHRU);
            wb_u8(w, W_I32_WRAP); w_i32(w, 1); wb_u8(w, W_I32_AND);
        } else return 0;
        break;
    case 5: /* P / NP */
        w_lget(w, c->l_flres); w_i64(w, 0xff); wb_u8(w, W_I64_AND);
        wb_u8(w, W_I64_POPCNT); wb_u8(w, W_I32_WRAP); w_i32(w, 1); wb_u8(w, W_I32_AND);
        wb_u8(w, W_I32_EQZ);
        break;
    default:
        return 0;
    }
    if (inv) wb_u8(w, W_I32_EQZ);
    return 1;
}

/* ---------------- Main Emitter Entry ---------------- */

int jit_try_emit_loop(uint16_t header_d) {
    TraceNode tn[MAX_TRACE];
    unsigned n = build_trace(header_d, tn);
    if (n < 2 || n > MAX_TRACE) return 0;

    /* Count back-edges and compute exact backward flag liveness! */
    int num_back = 0;
    int has_bt = 0;
    for (unsigned i = 0; i < n; ++i) {
        if (tn[i].edge == EDGE_BACK_UNCOND || tn[i].edge == EDGE_BACK_COND) ++num_back;
        if (tn[i].rule.op == OP_BT_REG) has_bt = 1;
    }
    if (!num_back) return 0;

    /* Backward flag liveness: flags of insn `i` are live if ANY JCC, side-exit,
       back-edge, memory fault, or BT_REG occurs before the next full flag-writer! */
    int live = 1; /* live at end of trace (loop back-edge / exit at header!) */
    int cf_live = 1;
    for (int i = (int)n - 1; i >= 0; --i) {
        const Rule *r = &tn[i].rule;
        if (tn[i].edge == EDGE_BACK_COND || tn[i].edge == EDGE_SIDE_ON_TAKEN || tn[i].edge == EDGE_SIDE_ON_NOT) {
            live = 1;
            cf_live = 1;
        }
        /* Memory ops can fault -> flags must be preserved for exact rollback! */
        if (r->op == OP_LOAD || r->op == OP_STORE || r->op == OP_STORE_IMM ||
            r->src == MEM_OPERAND || r->dst == MEM_OPERAND) {
            live = 1;
            cf_live = 1;
        }
        if (op_writes_flags(r->op)) {
            tn[i].flag_live = (uint8_t)live;
            if (r->op == OP_ALU_INC || r->op == OP_ALU_DEC) {
                /* INC/DEC writes ZF/SF/OF/PF/AF but PRESERVES CF! */
                tn[i].cf_needed = 0;
                live = 0;
                /* cf_live remains 1 for earlier CF writers! */
            } else if (r->op == OP_BT_REG) {
                /* BT_REG only writes CF; decline if earlier flags might escape across it to side-exit */
                tn[i].cf_needed = 1;
                cf_live = 0;
            } else {
                uint32_t fo = flag_op_for_rule(r);
                if (live && fo == FL_NONE) return 0; /* e.g. 8/16/32 shift whose flags are live -> decline */
                tn[i].cf_needed = (uint8_t)cf_live;
                live = 0;
                cf_live = 0;
            }
        }
    }
    /* Pre-pass: compute tail abstract flag state (end_flop, end_cf_kind, end_bt_active) and
       enforce exact Theorem A2 Obligation T2 soundness across ALL iterations 1, 2, ...! */
    if (has_bt && num_back > 1) return 0;
    uint32_t sim_flop = FL_NONE;
    int sim_cf_kind = 0, sim_bt = 0;
    int inc_before_cf = 0, bt_before_fw = 0;
    for (unsigned i = 0; i < n; ++i) {
        const Rule *r = &tn[i].rule;
        if (r->op == OP_BT_REG) {
            if (sim_flop == FL_NONE) bt_before_fw = 1;
            else if (!(sim_flop >= FL_LOGIC8 && sim_flop <= FL_LOGIC64)) return 0;
            sim_cf_kind = 2;
            sim_bt = 1;
        } else if (op_writes_flags(r->op)) {
            if (r->op == OP_ALU_INC || r->op == OP_ALU_DEC) {
                if (sim_cf_kind == 0) inc_before_cf = 1;
                if (tn[i].flag_live) sim_flop = flag_op_for_rule(r);
            } else {
                sim_bt = 0;
                if (r->op == OP_ALU_AND || r->op == OP_ALU_OR || r->op == OP_ALU_XOR || r->op == OP_ALU_TEST) {
                    sim_cf_kind = 1;
                } else if (tn[i].cf_needed) {
                    sim_cf_kind = 2;
                } else {
                    sim_cf_kind = 2;
                }
                if (tn[i].flag_live || (tn[i].cf_needed && r->op == OP_ALU_ADD))
                    sim_flop = flag_op_for_rule(r);
            }
        }
    }
    /* If BT_REG appeared before any flag-writer, require no full flag-writer anywhere in loop;
       if INC/DEC appeared before any CF-writer and loop writes CF later, decline for simplicity. */
    if (bt_before_fw && sim_flop != FL_NONE) return 0;
    if (inc_before_cf && sim_cf_kind != 0) return 0;

    /* Does this trace ever read pre-loop flags (e.g. INC/DEC before any CF writer, or memory fault before first flag writer)? */
    int needs_eflags = 0;
    {
        int fw_seen = 0;
        for (unsigned i = 0; i < n; ++i) {
            const Rule *r = &tn[i].rule;
            if (!fw_seen && (r->op == OP_ALU_INC || r->op == OP_ALU_DEC || r->op == OP_BT_REG ||
                             r->op == OP_LOAD || r->op == OP_STORE || r->op == OP_STORE_IMM ||
                             r->src == MEM_OPERAND || r->dst == MEM_OPERAND))
                needs_eflags = 1;
            if (op_writes_flags(r->op) && r->op != OP_ALU_INC && r->op != OP_ALU_DEC && r->op != OP_BT_REG)
                fw_seen = 1;
        }
    }

    /* Compute live GPR bitmasks */
    JitCtx ctx = {.tn = tn, .n = n, .end_flop = sim_flop, .end_cf_kind = sim_cf_kind,
                  .end_bt_active = sim_bt, .multi_back = (num_back > 1)};
    for (unsigned i = 0; i < 16; ++i) ctx.reg_loc[i] = 0xff;
    for (unsigned i = 0; i < n; ++i) {
        const Rule *r = &tn[i].rule;
        switch (r->op) {
        case OP_MOV_IMM: mark_dst_reg(&ctx, r->dst, r->bits); break;
        case OP_MOV_REG: mark_src_reg(&ctx, r->src); mark_dst_reg(&ctx, r->dst, r->bits); break;
        case OP_LEA:     mark_addr_regs(&ctx, r); mark_dst_reg(&ctx, r->dst, r->bits); break;
        case OP_LOAD:    mark_addr_regs(&ctx, r); mark_dst_reg(&ctx, r->dst, r->bits); break;
        case OP_STORE:   mark_addr_regs(&ctx, r); mark_src_reg(&ctx, r->src); break;
        case OP_STORE_IMM: mark_addr_regs(&ctx, r); break;
        case OP_MOVZX: case OP_MOVSX8: case OP_MOVSX16: case OP_MOVSXD:
            if (r->src == MEM_OPERAND) mark_addr_regs(&ctx, r); else mark_src_reg(&ctx, r->src);
            mark_dst_reg(&ctx, r->dst, r->op == OP_MOVZX ? 64 : r->bits);
            break;
        case OP_ALU_CMP: case OP_ALU_TEST:
            if (r->dst == MEM_OPERAND) mark_addr_regs(&ctx, r); else mark_src_reg(&ctx, r->dst);
            if (r->src == MEM_OPERAND) mark_addr_regs(&ctx, r);
            else if (r->src != IMM_OPERAND) mark_src_reg(&ctx, r->src);
            break;
        case OP_ALU_ADD: case OP_ALU_SUB: case OP_ALU_AND: case OP_ALU_OR: case OP_ALU_XOR:
        case OP_ALU_INC: case OP_ALU_DEC: case OP_ALU_NOT: case OP_ALU_NEG:
            mark_src_reg(&ctx, r->dst);
            mark_dst_reg(&ctx, r->dst, r->bits);
            if (r->op != OP_ALU_NOT && r->op != OP_ALU_NEG) {
                if (r->src == MEM_OPERAND) mark_addr_regs(&ctx, r);
                else if (r->src != IMM_OPERAND) mark_src_reg(&ctx, r->src);
            }
            break;
        case OP_SHIFT_LEFT: case OP_SHIFT_RIGHT: case OP_SHIFT_SIGNED_RIGHT:
            mark_src_reg(&ctx, r->dst);
            mark_dst_reg(&ctx, r->dst, r->bits);
            break;
        case OP_BT_REG:
            mark_src_reg(&ctx, r->dst);
            if (r->src != IMM_OPERAND) mark_src_reg(&ctx, r->src);
            break;
        default: break;
        }
    }

    uint32_t all_gprs = ctx.gpr_read_mask | ctx.gpr_write_mask;
    uint32_t next_loc = 2; /* 0 = $epc (i64), 1 = $steps (i32) */
    for (unsigned r = 0; r < 16; ++r) {
        if (all_gprs & (1u << r)) ctx.reg_loc[r] = (uint8_t)(next_loc++);
    }
    ctx.l_fla = next_loc++;
    ctx.l_flb = next_loc++;
    ctx.l_flres = next_loc++;
    ctx.l_t0 = next_loc++;
    ctx.l_t1 = next_loc++;
    ctx.l_ea = next_loc++;
    uint32_t n_i64_locals = next_loc - 2;

    ctx.l_init_steps = next_loc++;
    ctx.l_phys = next_loc++;
    ctx.l_cf = next_loc++;
    ctx.l_exit_id = next_loc++;
    ctx.l_tmp32 = next_loc++;
    ctx.l_last_flop = next_loc++;
    uint32_t n_i32_locals = 6;

    /* Emit function body into temporary buffer first */
    static uint8_t body_buf[JIT_BUF_CAP - 128];
    WBuf bw = {.buf = body_buf, .pos = 0, .cap = sizeof(body_buf), .err = 0};
    ctx.w = &bw;

    /* Local declarations: 2 groups (n_i64_locals x i64, n_i32_locals x i32) */
    wb_uleb(&bw, 2);
    wb_uleb(&bw, n_i64_locals); wb_u8(&bw, 0x7e);
    wb_uleb(&bw, n_i32_locals); wb_u8(&bw, 0x7f);

    /* Save $init_steps = $steps (exact retired = $init_steps - $steps at epilogue, ZERO per-iter $ret update!) */
    w_lget(&bw, 1); w_lset(&bw, ctx.l_init_steps);

    /* Prologue: load live GPRs from cpu.gpr[] */
    for (unsigned r = 0; r < 16; ++r) {
        if (ctx.reg_loc[r] != 0xff && (ctx.gpr_read_mask & (1u << r))) {
            w_i32(&bw, (int32_t)(uint32_t)(uintptr_t)&cpu.gpr[r]);
            w_memop(&bw, W_I64_LD, 3, 0);
            w_lset(&bw, ctx.reg_loc[r]);
        }
    }

    /* Main loop: (block $done (loop $L ...)) */
    wb_u8(&bw, W_BLOCK); wb_u8(&bw, 0x40); /* depth 1 from inside $L */
    wb_u8(&bw, W_LOOP);  wb_u8(&bw, 0x40); /* depth 0 from inside $L */

    /* Check budget >= n (cpu.stopped cannot mutate inside a synchronous callback-free loop!) */
    w_lget(&bw, 1); w_i32(&bw, (int32_t)n); wb_u8(&bw, W_I32_LTS);
    wb_u8(&bw, W_BR_IF); wb_uleb(&bw, 1); /* br $done with $exit_id == 0 */

    /* Emit instructions 0..n-1 */
    uint32_t cur_flop = FL_NONE;
    int cur_cf_kind = 0;
    int bt_active = 0;
    uint32_t back_flop = FL_NONE;
    int back_cf_kind = 0;
    int back_bt_active = 0;

    for (unsigned i = 0; i < n; ++i) {
        const Rule *r = &tn[i].rule;
        int32_t next_rel = tn[i].rel_pc + r->nbytes;

        switch (r->op) {
        case OP_NOP:
            break;
        case OP_MOV_IMM:
            w_i64(&bw, (int64_t)r->value);
            emit_wr_gpr(&ctx, r->dst, r->bits);
            break;
        case OP_MOV_REG:
            emit_rd_gpr(&ctx, r->src, r->bits);
            emit_wr_gpr(&ctx, r->dst, r->bits);
            break;
        case OP_LEA:
            emit_ea(&ctx, r, next_rel, 0);
            w_lget(&bw, ctx.l_ea);
            emit_wr_gpr(&ctx, r->dst, r->bits);
            break;
        case OP_LOAD:
            emit_ea(&ctx, r, next_rel, 1);
            emit_mem_load(&ctx, r->bits >> 3, i, cur_flop, cur_cf_kind, bt_active, 1);
            emit_wr_gpr(&ctx, r->dst, r->bits);
            break;
        case OP_STORE:
            emit_ea(&ctx, r, next_rel, 1);
            emit_rd_gpr(&ctx, r->src, r->bits);
            w_lset(&bw, ctx.l_t1);
            emit_mem_store(&ctx, r->bits >> 3, i, cur_flop, cur_cf_kind, bt_active, 1);
            break;
        case OP_STORE_IMM:
            emit_ea(&ctx, r, next_rel, 1);
            w_i64(&bw, (int64_t)r->mem.imm);
            w_lset(&bw, ctx.l_t1);
            emit_mem_store(&ctx, r->bits >> 3, i, cur_flop, cur_cf_kind, bt_active, 1);
            break;
        case OP_MOVZX:
            if (r->src == MEM_OPERAND) {
                emit_ea(&ctx, r, next_rel, 1);
                emit_mem_load(&ctx, r->bits >> 3, i, cur_flop, cur_cf_kind, bt_active, 1);
            } else emit_rd_gpr(&ctx, r->src, r->bits);
            w_lset(&bw, ctx.reg_loc[r->dst]);
            break;
        case OP_MOVSX8:
        case OP_MOVSX16: {
            unsigned sb = r->op == OP_MOVSX8 ? 8 : 16;
            if (r->src == MEM_OPERAND) {
                emit_ea(&ctx, r, next_rel, 1);
                emit_mem_load(&ctx, sb >> 3, i, cur_flop, cur_cf_kind, bt_active, 1);
            } else emit_rd_gpr(&ctx, r->src, sb);
            emit_sign_ext_tos(&bw, sb);
            emit_wr_gpr(&ctx, r->dst, r->bits);
            break;
        }
        case OP_MOVSXD:
            if (r->src == MEM_OPERAND) {
                emit_ea(&ctx, r, next_rel, 1);
                emit_mem_load(&ctx, 4, i, cur_flop, cur_cf_kind, bt_active, 1);
            } else emit_rd_gpr(&ctx, r->src, 32);
            if (r->bits == 64) wb_u8(&bw, W_I64_EXT32S);
            emit_wr_gpr(&ctx, r->dst, r->bits);
            break;
        case OP_ALU_NOT:
            emit_rd_gpr(&ctx, r->dst, r->bits);
            w_i64(&bw, -1); wb_u8(&bw, W_I64_XOR);
            emit_wr_gpr(&ctx, r->dst, r->bits);
            break;
        case OP_ALU_ADD: case OP_ALU_SUB: case OP_ALU_CMP:
        case OP_ALU_AND: case OP_ALU_OR:  case OP_ALU_XOR: case OP_ALU_TEST:
        case OP_ALU_INC: case OP_ALU_DEC: case OP_ALU_NEG: {
            unsigned bits = r->bits;
            int64_t mask = bits == 64 ? -1ll : (int64_t)((UINT64_C(1) << bits) - 1);
            int wb = (r->op != OP_ALU_CMP && r->op != OP_ALU_TEST);
            int fl = tn[i].flag_live || (tn[i].cf_needed && r->op == OP_ALU_ADD);

            if (r->op == OP_ALU_NEG) w_i64(&bw, 0);
            else if (r->dst == MEM_OPERAND) {
                emit_ea(&ctx, r, next_rel, 1);
                emit_mem_load(&ctx, bits >> 3, i, cur_flop, cur_cf_kind, bt_active, 1);
            } else emit_rd_gpr(&ctx, r->dst, bits);
            uint32_t la = fl ? ctx.l_fla : ctx.l_t0;
            w_lset(&bw, la);

            if (r->op == OP_ALU_NEG) emit_rd_gpr(&ctx, r->dst, bits);
            else if (r->op == OP_ALU_INC || r->op == OP_ALU_DEC) w_i64(&bw, 1);
            else if (r->src == IMM_OPERAND) w_i64(&bw, (int64_t)((uint64_t)(int64_t)r->mem.imm & (uint64_t)mask));
            else if (r->src == MEM_OPERAND) {
                emit_ea(&ctx, r, next_rel, 1);
                emit_mem_load(&ctx, bits >> 3, i, cur_flop, cur_cf_kind, bt_active, 1);
            } else emit_rd_gpr(&ctx, r->src, bits);
            uint32_t lb = fl ? ctx.l_flb : ctx.l_t1;
            w_lset(&bw, lb);

            w_lget(&bw, la); w_lget(&bw, lb);
            if (r->op == OP_ALU_ADD || r->op == OP_ALU_INC) wb_u8(&bw, W_I64_ADD);
            else if (r->op == OP_ALU_SUB || r->op == OP_ALU_CMP || r->op == OP_ALU_DEC || r->op == OP_ALU_NEG) wb_u8(&bw, W_I64_SUB);
            else if (r->op == OP_ALU_AND || r->op == OP_ALU_TEST) wb_u8(&bw, W_I64_AND);
            else if (r->op == OP_ALU_OR) wb_u8(&bw, W_I64_OR);
            else wb_u8(&bw, W_I64_XOR);

            if (bits < 64 && (r->op == OP_ALU_ADD || r->op == OP_ALU_SUB || r->op == OP_ALU_CMP ||
                              r->op == OP_ALU_INC || r->op == OP_ALU_DEC || r->op == OP_ALU_NEG)) {
                w_i64(&bw, mask); wb_u8(&bw, W_I64_AND);
            }

            if (fl && wb) { w_ltee(&bw, ctx.l_flres); emit_wr_gpr(&ctx, r->dst, bits); }
            else if (fl) { w_lset(&bw, ctx.l_flres); }
            else if (wb) { emit_wr_gpr(&ctx, r->dst, bits); }
            else { wb_u8(&bw, W_DROP); }

            if (r->op != OP_ALU_INC && r->op != OP_ALU_DEC) {
                bt_active = 0;
                if (r->op == OP_ALU_AND || r->op == OP_ALU_OR || r->op == OP_ALU_XOR || r->op == OP_ALU_TEST) {
                    cur_cf_kind = 1;
                } else if (tn[i].cf_needed) {
                    if (r->op == OP_ALU_ADD) {
                        w_lget(&bw, ctx.l_flres); w_lget(&bw, la); wb_u8(&bw, W_I64_LTU); w_lset(&bw, ctx.l_cf);
                    } else {
                        w_lget(&bw, la); w_lget(&bw, lb); wb_u8(&bw, W_I64_LTU); w_lset(&bw, ctx.l_cf);
                    }
                    cur_cf_kind = 2;
                }
            }
            if (fl) cur_flop = flag_op_for_rule(r);
            break;
        }
        case OP_SHIFT_LEFT:
        case OP_SHIFT_RIGHT:
        case OP_SHIFT_SIGNED_RIGHT: {
            unsigned bits = r->bits;
            unsigned cnt = (unsigned)r->mem.imm & (bits == 64 ? 63u : 31u);
            if (cnt != 0) {
                int fl = tn[i].flag_live || tn[i].cf_needed;
                emit_rd_gpr(&ctx, r->dst, bits);
                if (fl) w_ltee(&bw, ctx.l_fla);
                if (r->op == OP_SHIFT_SIGNED_RIGHT) emit_sign_ext_tos(&bw, bits);
                if (cnt < bits) {
                    w_i64(&bw, (int64_t)cnt);
                    wb_u8(&bw, r->op == OP_SHIFT_LEFT ? W_I64_SHL : r->op == OP_SHIFT_RIGHT ? W_I64_SHRU : W_I64_SHRS);
                    if (bits < 64) { w_i64(&bw, (int64_t)((UINT64_C(1) << bits) - 1)); wb_u8(&bw, W_I64_AND); }
                } else {
                    if (r->op == OP_SHIFT_SIGNED_RIGHT) {
                        w_i64(&bw, 63); wb_u8(&bw, W_I64_SHRS);
                        if (bits < 64) { w_i64(&bw, (int64_t)((UINT64_C(1) << bits) - 1)); wb_u8(&bw, W_I64_AND); }
                    } else { wb_u8(&bw, W_DROP); w_i64(&bw, 0); }
                }
                if (fl) {
                    w_ltee(&bw, ctx.l_flres);
                    w_i64(&bw, (int64_t)cnt); w_lset(&bw, ctx.l_flb);
                    cur_flop = flag_op_for_rule(r);
                    bt_active = 0;
                    if (tn[i].cf_needed) {
                        if (r->op == OP_SHIFT_LEFT) {
                            w_lget(&bw, ctx.l_fla); w_i64(&bw, 64 - (int64_t)cnt); wb_u8(&bw, W_I64_SHRU);
                        } else {
                            w_lget(&bw, ctx.l_fla); w_i64(&bw, (int64_t)cnt - 1); wb_u8(&bw, W_I64_SHRU);
                        }
                        wb_u8(&bw, W_I32_WRAP); w_i32(&bw, 1); wb_u8(&bw, W_I32_AND);
                        w_lset(&bw, ctx.l_cf);
                        cur_cf_kind = 2;
                    }
                }
                emit_wr_gpr(&ctx, r->dst, bits);
            }
            break;
        }
        case OP_BT_REG: {
            emit_rd_gpr(&ctx, r->dst, r->bits);
            if (r->src == IMM_OPERAND) w_i64(&bw, (int64_t)(r->value & (r->bits - 1)));
            else { w_lget(&bw, ctx.reg_loc[r->src]); w_i64(&bw, (int64_t)(r->bits - 1)); wb_u8(&bw, W_I64_AND); }
            wb_u8(&bw, W_I64_SHRU); wb_u8(&bw, W_I32_WRAP); w_i32(&bw, 1); wb_u8(&bw, W_I32_AND);
            w_lset(&bw, ctx.l_cf);
            cur_cf_kind = 2;
            bt_active = 1;
            break;
        }
        case OP_JMP:
            if (tn[i].edge == EDGE_BACK_UNCOND) {
                w_lget(&bw, 1); w_i32(&bw, (int32_t)(i + 1)); wb_u8(&bw, W_I32_SUB); w_lset(&bw, 1);
                if (ctx.multi_back) { w_i32(&bw, (int32_t)cur_flop); w_lset(&bw, ctx.l_last_flop); }
                back_flop = cur_flop; back_cf_kind = cur_cf_kind; back_bt_active = bt_active;
                wb_u8(&bw, W_BR); wb_uleb(&bw, 0);
            }
            break;
        case OP_JCC: {
            if (tn[i].edge == EDGE_BACK_COND) {
                if (!emit_cc_test(&ctx, r->cc, cur_flop, cur_cf_kind, bt_active)) return 0;
                wb_u8(&bw, W_IF); wb_u8(&bw, 0x40);
                    w_lget(&bw, 1); w_i32(&bw, (int32_t)(i + 1)); wb_u8(&bw, W_I32_SUB); w_lset(&bw, 1);
                    if (ctx.multi_back) { w_i32(&bw, (int32_t)cur_flop); w_lset(&bw, ctx.l_last_flop); }
                    wb_u8(&bw, W_BR); wb_uleb(&bw, 1);
                wb_u8(&bw, W_END);
                back_flop = cur_flop; back_cf_kind = cur_cf_kind; back_bt_active = bt_active;
                if (i + 1 == n) {
                    w_lget(&bw, 1); w_i32(&bw, (int32_t)(i + 1)); wb_u8(&bw, W_I32_SUB); w_lset(&bw, 1);
                    w_i32(&bw, (int32_t)(uint32_t)(uintptr_t)&cpu.pc);
                    w_lget(&bw, 0);
                    if (tn[i].exit_rel) { w_i64(&bw, tn[i].exit_rel); wb_u8(&bw, W_I64_ADD); }
                    w_memop(&bw, W_I64_ST, 3, 0);
                    emit_store_exit_flags(&ctx, cur_flop, cur_cf_kind, 0, bt_active);
                    w_i32(&bw, 1); w_lset(&bw, ctx.l_exit_id);
                    wb_u8(&bw, W_BR); wb_uleb(&bw, 1);
                }
            } else {
                unsigned exit_cc = (tn[i].edge == EDGE_SIDE_ON_TAKEN) ? r->cc : (r->cc ^ 1u);
                if (!emit_cc_test(&ctx, exit_cc, cur_flop, cur_cf_kind, bt_active)) return 0;
                wb_u8(&bw, W_IF); wb_u8(&bw, 0x40);
                    w_lget(&bw, 1); w_i32(&bw, (int32_t)(i + 1)); wb_u8(&bw, W_I32_SUB); w_lset(&bw, 1);
                    w_i32(&bw, (int32_t)(uint32_t)(uintptr_t)&cpu.pc);
                    w_lget(&bw, 0);
                    if (tn[i].exit_rel) { w_i64(&bw, tn[i].exit_rel); wb_u8(&bw, W_I64_ADD); }
                    w_memop(&bw, W_I64_ST, 3, 0);
                    emit_store_exit_flags(&ctx, cur_flop, cur_cf_kind, 0, bt_active);
                    w_i32(&bw, 1); w_lset(&bw, ctx.l_exit_id);
                    wb_u8(&bw, W_BR); wb_uleb(&bw, 2);
                wb_u8(&bw, W_END);
            }
            break;
        }
        default:
            return 0;
        }
    }

    wb_u8(&bw, W_END); /* end loop $L */
    wb_u8(&bw, W_END); /* end block $done */

    /* Unified Epilogue: spill ONLY written live GPRs back to cpu.gpr[] */
    for (unsigned r = 0; r < 16; ++r) {
        if (ctx.reg_loc[r] != 0xff && (ctx.gpr_write_mask & (1u << r))) {
            w_i32(&bw, (int32_t)(uint32_t)(uintptr_t)&cpu.gpr[r]);
            w_lget(&bw, ctx.reg_loc[r]);
            w_memop(&bw, W_I64_ST, 3, 0);
        }
    }
    /* stat_retired += (i64)($init_steps - $steps) — computed ONCE at epilogue! */
    w_i32(&bw, (int32_t)(uint32_t)(uintptr_t)&stat_retired);
    w_i32(&bw, (int32_t)(uint32_t)(uintptr_t)&stat_retired);
    w_memop(&bw, W_I64_LD, 3, 0);
    w_lget(&bw, ctx.l_init_steps); w_lget(&bw, 1); wb_u8(&bw, W_I32_SUB);
    wb_u8(&bw, W_I64_EXTU32);
    wb_u8(&bw, W_I64_ADD);
    w_memop(&bw, W_I64_ST, 3, 0);

    /* If $exit_id == 0: budget exit at loop header $epc */
    w_lget(&bw, ctx.l_exit_id); wb_u8(&bw, W_I32_EQZ);
    wb_u8(&bw, W_IF); wb_u8(&bw, 0x40);
        w_i32(&bw, (int32_t)(uint32_t)(uintptr_t)&cpu.pc);
        w_lget(&bw, 0);
        w_memop(&bw, W_I64_ST, 3, 0);
        w_lget(&bw, ctx.l_init_steps); w_lget(&bw, 1); wb_u8(&bw, W_I32_NE);
        wb_u8(&bw, W_IF); wb_u8(&bw, 0x40);
            emit_store_exit_flags(&ctx, back_flop, back_cf_kind, ctx.multi_back, back_bt_active);
        wb_u8(&bw, W_END);
        w_lget(&bw, 1); wb_u8(&bw, W_RETURN);
    wb_u8(&bw, W_END);

    /* If $exit_id < 0: fault -> return -1; else return $steps */
    w_lget(&bw, ctx.l_exit_id); w_i32(&bw, 0); wb_u8(&bw, W_I32_LTS);
    wb_u8(&bw, W_IF); wb_u8(&bw, 0x7f);
        w_i32(&bw, -1);
    wb_u8(&bw, W_ELSE);
        w_lget(&bw, 1);
    wb_u8(&bw, W_END);
    wb_u8(&bw, W_END); /* end function */

    if (bw.err) return 0;

    /* Assemble complete Wasm module into jit_wasm[] */
    WBuf mw = {.buf = jit_wasm, .pos = 0, .cap = JIT_BUF_CAP, .err = 0};
    static const uint8_t hdr[8] = {0, 0x61, 0x73, 0x6d, 1, 0, 0, 0};
    wb_bytes(&mw, hdr, 8);

    /* Section 1: Type (3 types) */
    static const uint8_t sec_type[] = {
        1, 20, 3,
        0x60, 2, 0x7e, 0x7f, 1, 0x7e,       /* type 0: (i64, i32) -> i64 */
        0x60, 3, 0x7e, 0x7f, 0x7e, 1, 0x7f, /* type 1: (i64, i32, i64) -> i32 */
        0x60, 2, 0x7e, 0x7f, 1, 0x7f        /* type 2: (i64, i32) -> i32 */
    };
    wb_bytes(&mw, sec_type, sizeof(sec_type));

    /* Section 2: Import (e.m memory, e.r func 0, e.w func 1) */
    uint8_t imp_buf[64];
    WBuf iw = {.buf = imp_buf, .pos = 0, .cap = sizeof(imp_buf), .err = 0};
    wb_uleb(&iw, 3);
    wb_str(&iw, "e"); wb_str(&iw, "m"); wb_u8(&iw, 2); wb_u8(&iw, 0); wb_uleb(&iw, 1);
    wb_str(&iw, "e"); wb_str(&iw, "r"); wb_u8(&iw, 0); wb_uleb(&iw, 0);
    wb_str(&iw, "e"); wb_str(&iw, "w"); wb_u8(&iw, 0); wb_uleb(&iw, 1);
    wb_u8(&mw, 2); wb_uleb(&mw, iw.pos); wb_bytes(&mw, imp_buf, iw.pos);

    /* Section 3: Function (1 func of type 2) */
    static const uint8_t sec_func[] = {3, 2, 1, 2};
    wb_bytes(&mw, sec_func, sizeof(sec_func));

    /* Section 7: Export ("f" -> func 2) */
    static const uint8_t sec_exp[] = {7, 5, 1, 1, 'f', 0, 2};
    wb_bytes(&mw, sec_exp, sizeof(sec_exp));

    /* Section 10: Code (1 body) */
    uint8_t sz_buf[8];
    WBuf sw = {.buf = sz_buf, .pos = 0, .cap = sizeof(sz_buf), .err = 0};
    wb_uleb(&sw, bw.pos);
    wb_u8(&mw, 10);
    wb_uleb(&mw, 1 + sw.pos + bw.pos);
    wb_uleb(&mw, 1);
    wb_bytes(&mw, sz_buf, sw.pos);
    wb_bytes(&mw, body_buf, bw.pos);

    if (mw.err) return 0;

    /* Build exact PIC trace key (for sharing compiled WebAssembly.Module across runs & loadBiases!) */
    WBuf kw = {.buf = jit_key, .pos = 0, .cap = JIT_KEY_CAP, .err = 0};
    wb_u8(&kw, (uint8_t)n);
    for (unsigned i = 0; i < n; ++i) {
        wb_bytes(&kw, &tn[i].rule, sizeof(Rule));
        wb_u8(&kw, tn[i].edge);
        wb_bytes(&kw, &tn[i].rel_pc, 4);
        wb_bytes(&kw, &tn[i].exit_rel, 4);
    }
    if (kw.err) return 0;

    jit_wasm_len = mw.pos;
    jit_key_len = kw.pos;
    jit_hdr_disp = header_d;
    jit_trace_len = (uint8_t)n;
    jit_trace_needs_eflags = (uint8_t)needs_eflags;
    return 1;
}

uint32_t jit_pending_header_disp(void) { return jit_hdr_disp; }

void jit_invalidate_all(void) {
    jit_wasm_len = 0;
    jit_key_len = 0;
    jit_hdr_disp = 0;
    jit_trace_len = 0;
    __builtin_memset(jit_last_exit, 0, sizeof(jit_last_exit));
}

/* Host/Runner glue exports */
API("jitWasmPtr") uint32_t jit_wasm_ptr(void) { return (uint32_t)(uintptr_t)jit_wasm; }
API("jitWasmLen") uint32_t jit_wasm_len_fn(void) { return jit_wasm_len; }
API("jitKeyPtr")  uint32_t jit_key_ptr(void) { return (uint32_t)(uintptr_t)jit_key; }
API("jitKeyLen")  uint32_t jit_key_len_fn(void) { return jit_key_len; }
API("jitHeaderDisp") uint32_t jit_header_disp_fn(void) { return jit_hdr_disp; }

API("jitBind") void jit_bind(uint32_t header_d, uint32_t slot) {
    if (header_d && header_d <= MAX_DISP && slot > 0 && slot < MAX_JIT_SLOTS && jit_trace_len > 0 && jit_trace_len < 64) {
        disp[header_d].jit_slot = (uint16_t)(slot | ((uint32_t)jit_trace_len << 10));
        disp[header_d].flags |= RDISP_HAS_PIC_LOOP;
        r_rel_mark_pic_loop(header_d); /* Mark in Layer 1 so subsequent processes/biases use W_WARM! */
        jit_slot_flags[slot] = jit_trace_needs_eflags;
        jit_last_exit[slot] = 0;
        ++stat_jit_compiles;
    }
}

/* Slow-path checked memory helpers imported by Tier-1 loop modules */
API("jitRead") uint64_t jit_read(uint64_t ea, uint32_t width) {
    uint64_t v = 0;
    if (!guest_read_bytes(ea, &v, width)) {
        cpu.jit_fault = 1;
        return 0;
    }
    return v;
}

API("jitWrite") uint32_t jit_write(uint64_t ea, uint32_t width, uint64_t val) {
    return guest_write_bytes(ea, &val, width) ? 1u : 0u;
}
