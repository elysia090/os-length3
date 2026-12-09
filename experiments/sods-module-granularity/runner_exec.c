#include "runner.h"

/* Layers 2–4: Theorem A2 + Theorem C1 + Theorem C2 Pure-Wasm Engine.
   - Theorem C2: Shares bias-independent Layer 1 `rel_disp` across processes & loadBiases
     (0 B_read, 0 D_rule, 0 dispMisses on warm/relocated runs) while enforcing
     THIS process's positive-only `auth_page_bits` (Invariant I2) on every page crossing!
   - Theorem C1: Work-based Ski-Rental promotion (`W_COLD=6144`, `W_WARM=768`) +
     per-invocation profitability gate (`K_ENTER=32`), preventing short-trip thrashing!
   - Theorem A2: Direct Wasm call_indirect into PIC Tier-1 hot loops with exact
     all-prefix budget/Stop/fault/RFLAGS equivalence! */

static ExecPageEntry epage[EPAGE_SLOTS];

DispEntry disp[MAX_DISP + 1];
static uint16_t disp_ht[DISP_HT_SIZE];
static uint16_t disp_count = 0;
static uint32_t disp_epoch = 1;

/* Per-process positive-only page authorization bitmap (Invariant I2: starts all 0!) */
static uint64_t auth_page_bits[65]; /* covers up to 16 MiB + 1 page */

/* Theorem C1: Per-loop profiler (zero bytes added to DispEntry hot path!) */
typedef struct {
    uint32_t work;      /* cumulative retired insns inside this loop */
    uint32_t entries;   /* number of separate invocations */
    uint16_t trace_len; /* |L| measured once lazily */
    uint8_t  state;     /* 0 = active, 1 = declined, 2 = compiled */
    uint8_t  pad;
} LoopProf;

static LoopProf loop_profs[MAX_LOOP_PROFS]; /* 1-based */
static uint16_t loop_prof_count = 0;

typedef int32_t (*JitLoopFn)(uint64_t entry_pc, int32_t steps);
static int32_t jit_dummy_stub(uint64_t a, int32_t b) { (void)a; return b; }
API("jitDummySlot") uint32_t jit_dummy_slot(void) { return (uint32_t)(uintptr_t)&jit_dummy_stub; }

/* Exports for Theorem C2 bulk copy of bias-independent rel_disp on process start */
API("dispPtr") uint32_t disp_ptr(void) { return (uint32_t)(uintptr_t)disp; }
API("dispHtPtr") uint32_t disp_ht_ptr(void) { return (uint32_t)(uintptr_t)disp_ht; }
API("syncRelDisp") void sync_rel_disp(uint32_t count) {
    disp_count = (uint16_t)(count > MAX_DISP ? MAX_DISP : count);
    __builtin_memset(auth_page_bits, 0, sizeof(auth_page_bits));
    __builtin_memset(epage, 0, sizeof(epage));
    loop_prof_count = 0;
}

static inline uint32_t hash_rel_pc(uint32_t rel_pc) {
    uint32_t h = rel_pc * 2654435761u;
    h ^= h >> 16;
    return h & DISP_HT_MASK;
}

static uint16_t disp_lookup(uint32_t rel_pc) {
    uint32_t slot = hash_rel_pc(rel_pc);
    for (;;) {
        uint16_t idx = disp_ht[slot];
        if (!idx) return 0;
        if (disp[idx].rel_pc == rel_pc && disp[idx].rule.op != 0) return idx;
        slot = (slot + 1) & DISP_HT_MASK;
    }
}

/* Layer 3 S_page: positive-only verified executable page lookup (Invariant I2). */
static const ExecPageEntry *verify_exec_page(uint64_t va_page_addr) {
    uint64_t tag = (va_page_addr >> 12) + 1;
    ExecPageEntry *e = &epage[(va_page_addr >> 12) & EPAGE_MASK];
    if (__builtin_expect(e->va_page == tag && e->ctx == cpu.cur_ctx, 1))
        return e;

    ++stat_v_auth;
    unsigned lo = 0, hi = g_seg_count;
    while (lo < hi) {
        unsigned mid = (lo + hi) >> 1;
        if (g_segs[mid].va <= va_page_addr) lo = mid + 1; else hi = mid;
    }
    const GuestSeg *s = 0;
    uint32_t seg_idx = 0;
    if (lo) {
        const GuestSeg *cand = &g_segs[lo - 1];
        if ((cand->flags & 1) && va_page_addr < cand->va + cand->filesz) {
            s = cand; seg_idx = lo - 1;
        }
    }
    if (!s && lo < g_seg_count) {
        const GuestSeg *cand = &g_segs[lo];
        if ((cand->flags & 1) && cand->va < va_page_addr + 4096 && cand->filesz) {
            s = cand; seg_idx = lo;
        }
    }
    if (!s) {
        ++stat_u_fault;
        return 0; /* Invariant I2: NEVER cache negative result! */
    }
    uint64_t seg_end = s->va + s->filesz;
    uint32_t avail_end = (seg_end - va_page_addr >= 4096) ? 4096u : (uint32_t)(seg_end - va_page_addr);
    if (va_page_addr >= s->va) {
        e->va_page = tag;
        e->ctx = cpu.cur_ctx;
        e->seg_idx = seg_idx;
        e->seg_page_off = (uint32_t)(va_page_addr - s->va);
        e->avail_end = avail_end;
        return e;
    }
    static ExecPageEntry tmp_ep;
    tmp_ep = (ExecPageEntry){
        .va_page = tag, .ctx = cpu.cur_ctx, .seg_idx = seg_idx,
        .seg_page_off = 0, .avail_end = avail_end
    };
    return &tmp_ep;
}

static uint16_t fault_at(uint32_t vec, uint64_t cr2, uint64_t rip) {
    cpu.stop_code = STOP_FAULT;
    cpu.fault_vec = vec;
    cpu.fault_cr2 = cr2;
    cpu.fault_rip = rip;
    return 0;
}

static inline int page_bit_get(uint32_t pg) {
    return pg < 4160u && ((auth_page_bits[pg >> 6] >> (pg & 63)) & 1u) != 0;
}
static inline void page_bit_set(uint32_t pg) {
    if (pg < 4160u) auth_page_bits[pg >> 6] |= UINT64_C(1) << (pg & 63);
}

/* Theorem A2 Obligation T1 + Theorem C2: verify THIS process authorized all pages of disp[idx]! */
int runner_disp_authorized(uint16_t idx) {
    return idx && idx <= disp_count && disp[idx].rule.op != 0 && disp[idx].jit_slot != 0;
}

/* Lazily verify THIS process's page authority for disp entry `de` on first visit (jit_slot == 0).
   Marks de->jit_slot = 1 (authorized, no JIT) ONLY after all pages positively verified (Invariant I2). */
__attribute__((noinline))
static int authorize_disp_entry(DispEntry *de, uint64_t pc) {
    uint64_t base_pg = g_base & ~UINT64_C(4095);
    uint64_t va_pg = pc & ~UINT64_C(4095);
    if (pc < g_base || pc >= g_end) {
        verify_exec_page(va_pg);
        fault_at(14, pc, pc);
        return 0;
    }
    uint32_t pg = (uint32_t)((va_pg - base_pg) >> 12);
    if (!page_bit_get(pg)) {
        if (!verify_exec_page(va_pg)) { fault_at(14, pc, pc); return 0; }
        page_bit_set(pg);
    }
    if (__builtin_expect((de->flags & RDISP_CROSSES_PAGE) != 0, 0)) {
        if (!page_bit_get(pg + 1)) {
            uint64_t pg1_va = va_pg + 4096u;
            if (!verify_exec_page(pg1_va)) { fault_at(14, pg1_va, pc); return 0; }
            page_bit_set(pg + 1);
        }
    }
    de->jit_slot = 1; /* Authorized in THIS process; 0 extra work on all subsequent Tier-0 hits! */
    return 1;
}

/* Resolve uncached PC via Layer 1 packed 1.5-call `resolveRelW0` (ONLY called on genuine S_disp miss!) */
__attribute__((noinline))
static uint16_t resolve_pc(uint64_t pc) {
    if (pc < g_base || pc >= g_end) {
        verify_exec_page(pc & ~UINT64_C(4095));
        return fault_at(14, pc, pc);
    }
    uint32_t rel_pc = (uint32_t)(pc - g_base);
    uint16_t idx = disp_lookup(rel_pc);
    if (idx) return idx;

    ++stat_disp_misses;
    uint64_t pg0_va = pc & ~UINT64_C(4095);
    const ExecPageEntry *ep0 = verify_exec_page(pg0_va);
    if (!ep0) return fault_at(14, pc, pc);
    page_bit_set((uint32_t)((pg0_va - (g_base & ~UINT64_C(4095))) >> 12));

    const GuestSeg *s = &g_segs[ep0->seg_idx];
    if (pc < s->va || pc - s->va >= s->filesz) {
        ++stat_u_fault;
        return fault_at(14, pc, pc);
    }
    uint32_t seg_off = (uint32_t)(pc - s->va);

    uint32_t expected_idx = (uint32_t)disp_count + 1u;
    uint64_t w0 = r_resolve_rel_w0(ep0->seg_idx, seg_off, expected_idx);
    if (__builtin_expect((w0 & 0xffu) == 0, 0)) {
        uint32_t st = (uint32_t)((w0 >> 8) & 0xffu);
        if (st == DEC_NEED_MORE) {
            ++stat_u_fault;
            return fault_at(14, s->va + s->filesz, pc);
        }
        if (st == DEC_TOO_LONG) return fault_at(13, 0, pc);
        cpu.stop_code = STOP_UNSUPPORTED;
        cpu.fault_rip = pc;
        return 0;
    }

    uint32_t pack = (uint32_t)((w0 >> 8) & 0xe0u);
    w0 &= ~(UINT64_C(0xe0) << 8);
    uint64_t w1 = (pack & 0x80u) ? 0 : r_last_w1();
    uint16_t fl = (pack & 0x40u) ? RDISP_CROSSES_PAGE : 0u;
    if (__builtin_expect((pack & 0x20u) != 0, 0)) {
        uint32_t meta = r_last_rel_meta();
        idx = (uint16_t)(meta & 0xffffu);
        fl = (uint16_t)(meta >> 16);
    } else {
        idx = (uint16_t)expected_idx;
    }

    Rule rule;
    __builtin_memcpy(&rule, &w0, 8);
    __builtin_memcpy((uint8_t *)&rule + 8, &w1, 8);

    if (fl & RDISP_CROSSES_PAGE) {
        uint64_t pg1_va = pg0_va + 4096u;
        if (!verify_exec_page(pg1_va)) return fault_at(14, pg1_va, pc);
        page_bit_set((uint32_t)((pg1_va - (g_base & ~UINT64_C(4095))) >> 12));
    }

    disp[idx] = (DispEntry){
        .rel_pc = rel_pc, .flags = fl, .prof_id = 0, .rule = rule,
        .next_disp = 0, .tgt_disp = 0, .hot_cnt = 0, .jit_slot = 1 /* already authorized! */
    };
    if (idx > disp_count) disp_count = idx;
    uint32_t slot = hash_rel_pc(rel_pc);
    while (disp_ht[slot] && disp_ht[slot] != idx) slot = (slot + 1) & DISP_HT_MASK;
    disp_ht[slot] = idx;
    ++stat_b_place;
    return idx;
}

/* Theorem C1: Online Ski-Rental + Per-Entry Profitability Promotion Check.
   Returns 1 if a Tier-1 loop was emitted and ready for host bind, 0 otherwise. */
__attribute__((noinline))
static int check_loop_promotion(uint16_t back_d, uint16_t hdr_d, int new_entry, uint32_t streak) {
    DispEntry *hdr = &disp[hdr_d];
    if (hdr->jit_slot > 1) return 0;

    uint16_t pid = disp[back_d].prof_id;
    if (!pid) {
        /* Wait until 8th back-edge before allocating a LoopProf (0 overhead on cold loops!).
           While prof_id == 0: bits 0..3 hold exact back-edge count (0..8), bits 4..7 hold exact entry count! */
        uint16_t raw = disp[back_d].hot_cnt;
        uint16_t hc = raw & 0x0fu;
        uint16_t ec = (raw >> 4) & 0x0fu;
        if (hc < 8) {
            uint16_t nec = (uint16_t)(ec + (new_entry ? 1u : 0u));
            if (nec > 15u) nec = 15u;
            disp[back_d].hot_cnt = (uint16_t)((raw & 0x8000u) | (nec << 4) | (hc + 1u));
            return 0;
        }
        uint16_t tlen = jit_measure_trace_len(hdr_d);
        if (!tlen || loop_prof_count + 1 >= MAX_LOOP_PROFS) {
            disp[back_d].hot_cnt = (uint16_t)((raw & 0x8000u) | 0x7fffu);
            return 0;
        }
        pid = ++loop_prof_count;
        disp[back_d].prof_id = pid;
        loop_profs[pid] = (LoopProf){
            .work = (uint32_t)hc * tlen, /* exact work of prior 8 back-edges; 9th added below! */
            .entries = ec,               /* exact entries of prior 8 back-edges; 9th added below! */
            .trace_len = tlen, .state = 0
        };
    }

    LoopProf *p = &loop_profs[pid];
    if (p->state != 0) return 0;

    if (new_entry) ++p->entries;
    p->work += p->trace_len;

    /* Theorem C1 Gate 2 (Cold vs Warm Ski-Rental break-even work W*) */
    uint32_t w_thresh = (hdr->flags & RDISP_HAS_PIC_LOOP) ? W_WARM : W_COLD;
    if (p->work < w_thresh) return 0;

    /* Theorem C1 Gate 1 (Per-invocation profitability: avg work/entry > K_ENTER OR active long streak!) */
    uint32_t ent = p->entries ? p->entries : 1u;
    if (p->work <= ent * K_ENTER && streak * p->trace_len < K_ENTER * 4u)
        return 0;

    if (jit_try_emit_loop(hdr_d)) {
        p->state = 2;
        return 1;
    }
    p->state = 1;
    disp[back_d].hot_cnt = (uint16_t)((disp[back_d].hot_cnt & 0x8000u) | 0x7fffu);
    return 0;
}

/* ==========================================================================
   Exact Lazy RFLAGS Engine
   ========================================================================== */

static inline uint64_t width_mask(unsigned bits) {
    return bits == 64 ? UINT64_MAX : (UINT64_C(1) << bits) - 1;
}
static inline uint64_t sign_bit(unsigned bits) {
    return UINT64_C(1) << (bits - 1);
}
static inline int64_t sign_ext(uint64_t v, unsigned bits) {
    unsigned sh = 64 - bits;
    return (int64_t)(v << sh) >> sh;
}
static inline unsigned parity_flag(uint8_t b) {
    return (__builtin_parity((unsigned)b) ^ 1u) << 2;
}

static unsigned eval_cf(uint32_t op, uint64_t a, uint64_t b, uint64_t res, uint64_t rflags) {
    switch (op) {
    case FL_NONE:
    case FL_INC8: case FL_INC16: case FL_INC32: case FL_INC64:
    case FL_DEC8: case FL_DEC16: case FL_DEC32: case FL_DEC64:
        return (unsigned)(rflags & 1u);
    case FL_LOGIC8: case FL_LOGIC16: case FL_LOGIC32: case FL_LOGIC64:
        return 0;
    case FL_ADD8:  return (uint8_t)res < (uint8_t)a;
    case FL_ADD16: return (uint16_t)res < (uint16_t)a;
    case FL_ADD32: return (uint32_t)res < (uint32_t)a;
    case FL_ADD64: return res < a;
    case FL_SUB8:  return (uint8_t)a < (uint8_t)b;
    case FL_SUB16: return (uint16_t)a < (uint16_t)b;
    case FL_SUB32: return (uint32_t)a < (uint32_t)b;
    case FL_SUB64: return a < b;
    case FL_ADC8:  return ((res ^ a ^ b) & 1u) ? ((uint8_t)res <= (uint8_t)a) : ((uint8_t)res < (uint8_t)a);
    case FL_ADC16: return ((res ^ a ^ b) & 1u) ? ((uint16_t)res <= (uint16_t)a) : ((uint16_t)res < (uint16_t)a);
    case FL_ADC32: return ((res ^ a ^ b) & 1u) ? ((uint32_t)res <= (uint32_t)a) : ((uint32_t)res < (uint32_t)a);
    case FL_ADC64: return ((res ^ a ^ b) & 1u) ? (res <= a) : (res < a);
    case FL_SBB8:  return ((res ^ a ^ b) & 1u) ? ((uint8_t)a <= (uint8_t)b) : ((uint8_t)a < (uint8_t)b);
    case FL_SBB16: return ((res ^ a ^ b) & 1u) ? ((uint16_t)a <= (uint16_t)b) : ((uint16_t)a < (uint16_t)b);
    case FL_SBB32: return ((res ^ a ^ b) & 1u) ? ((uint32_t)a <= (uint32_t)b) : ((uint32_t)a < (uint32_t)b);
    case FL_SBB64: return ((res ^ a ^ b) & 1u) ? (a <= b) : (a < b);
    case FL_SHL64: return (unsigned)((a >> (64u - (unsigned)b)) & 1u);
    case FL_SHR64: return (unsigned)((a >> ((unsigned)b - 1u)) & 1u);
    default: return (unsigned)(rflags & 1u);
    }
}

static unsigned eval_zf(uint32_t op, uint64_t res, uint64_t rflags) {
    switch (op) {
    case FL_NONE: return (unsigned)((rflags >> 6) & 1u);
    case FL_ADD8: case FL_SUB8: case FL_LOGIC8: case FL_INC8: case FL_DEC8: case FL_ADC8: case FL_SBB8:
        return (uint8_t)res == 0;
    case FL_ADD16: case FL_SUB16: case FL_LOGIC16: case FL_INC16: case FL_DEC16: case FL_ADC16: case FL_SBB16:
        return (uint16_t)res == 0;
    case FL_ADD32: case FL_SUB32: case FL_LOGIC32: case FL_INC32: case FL_DEC32: case FL_ADC32: case FL_SBB32:
        return (uint32_t)res == 0;
    default:
        return res == 0;
    }
}

static unsigned eval_sf(uint32_t op, uint64_t res, uint64_t rflags) {
    switch (op) {
    case FL_NONE: return (unsigned)((rflags >> 7) & 1u);
    case FL_ADD8: case FL_SUB8: case FL_LOGIC8: case FL_INC8: case FL_DEC8: case FL_ADC8: case FL_SBB8:
        return (unsigned)((res >> 7) & 1u);
    case FL_ADD16: case FL_SUB16: case FL_LOGIC16: case FL_INC16: case FL_DEC16: case FL_ADC16: case FL_SBB16:
        return (unsigned)((res >> 15) & 1u);
    case FL_ADD32: case FL_SUB32: case FL_LOGIC32: case FL_INC32: case FL_DEC32: case FL_ADC32: case FL_SBB32:
        return (unsigned)((res >> 31) & 1u);
    default:
        return (unsigned)(res >> 63);
    }
}

static unsigned eval_of(uint32_t op, uint64_t a, uint64_t b, uint64_t res, uint64_t rflags) {
    switch (op) {
    case FL_NONE: return (unsigned)((rflags >> 11) & 1u);
    case FL_LOGIC8: case FL_LOGIC16: case FL_LOGIC32: case FL_LOGIC64:
        return 0;
    case FL_ADD8:  case FL_INC8:  case FL_ADC8:  return (unsigned)((((a ^ res) & (b ^ res)) >> 7) & 1u);
    case FL_ADD16: case FL_INC16: case FL_ADC16: return (unsigned)((((a ^ res) & (b ^ res)) >> 15) & 1u);
    case FL_ADD32: case FL_INC32: case FL_ADC32: return (unsigned)((((a ^ res) & (b ^ res)) >> 31) & 1u);
    case FL_ADD64: case FL_INC64: case FL_ADC64: return (unsigned)((((a ^ res) & (b ^ res)) >> 63) & 1u);
    case FL_SUB8:  case FL_DEC8:  case FL_SBB8:  return (unsigned)((((a ^ b) & (a ^ res)) >> 7) & 1u);
    case FL_SUB16: case FL_DEC16: case FL_SBB16: return (unsigned)((((a ^ b) & (a ^ res)) >> 15) & 1u);
    case FL_SUB32: case FL_DEC32: case FL_SBB32: return (unsigned)((((a ^ b) & (a ^ res)) >> 31) & 1u);
    case FL_SUB64: case FL_DEC64: case FL_SBB64: return (unsigned)((((a ^ b) & (a ^ res)) >> 63) & 1u);
    case FL_SHL64: return b == 1 ? (unsigned)(((res ^ a) >> 63) & 1u) : 0;
    case FL_SHR64: return b == 1 ? (unsigned)(a >> 63) : 0;
    default: return 0;
    }
}

static uint64_t materialize_flags(uint32_t op, uint64_t a, uint64_t b, uint64_t res, uint64_t rflags) {
    if (op == FL_NONE) return rflags;
    uint64_t f = (rflags & ~UINT64_C(0x8d5)) | 2u;
    if (eval_cf(op, a, b, res, rflags)) f |= 1u;
    f |= parity_flag((uint8_t)res);
    if ((op < FL_LOGIC8 || op > FL_LOGIC64) && op != FL_SHL64 && op != FL_SHR64) {
        if ((a ^ b ^ res) & 0x10u) f |= 0x10u;
    }
    if (eval_zf(op, res, rflags)) f |= 0x40u;
    if (eval_sf(op, res, rflags)) f |= 0x80u;
    if (eval_of(op, a, b, res, rflags)) f |= 0x800u;
    return f;
}

static inline int eval_cc(unsigned cc, uint32_t op, uint64_t a, uint64_t b, uint64_t res, uint64_t rflags) {
    int inv = (int)(cc & 1u), v = 0;
    switch (cc >> 1) {
    case 0: v = (int)eval_of(op, a, b, res, rflags); break;
    case 1: v = (int)eval_cf(op, a, b, res, rflags); break;
    case 2: v = (int)eval_zf(op, res, rflags); break;
    case 3: v = (int)(eval_cf(op, a, b, res, rflags) | eval_zf(op, res, rflags)); break;
    case 4: v = (int)eval_sf(op, res, rflags); break;
    case 5: v = (op == FL_NONE) ? (int)((rflags >> 2) & 1u) : (int)(__builtin_parity((unsigned)(uint8_t)res) ^ 1); break;
    case 6: v = (int)(eval_sf(op, res, rflags) ^ eval_of(op, a, b, res, rflags)); break;
    case 7: v = (int)(eval_zf(op, res, rflags) | (eval_sf(op, res, rflags) ^ eval_of(op, a, b, res, rflags))); break;
    }
    return v ^ inv;
}

static inline uint32_t fl_tag(uint32_t base, unsigned bits) {
    return base + (bits == 8 ? 0 : bits == 16 ? 1 : bits == 32 ? 2 : 3);
}

/* ==========================================================================
   Operand & Wide Arithmetic Helpers
   ========================================================================== */

static inline uint64_t read_gpr(const uint64_t *gpr, unsigned operand, unsigned bits) {
    if (operand >= HIGH8_OPERAND) return (gpr[operand - HIGH8_OPERAND] >> 8) & 0xffu;
    uint64_t v = gpr[operand];
    if (bits == 64) return v;
    if (bits == 32) return (uint32_t)v;
    if (bits == 16) return (uint16_t)v;
    return (uint8_t)v;
}

static inline void write_gpr(uint64_t *gpr, unsigned operand, unsigned bits, uint64_t val) {
    if (operand >= HIGH8_OPERAND) {
        unsigned r = operand - HIGH8_OPERAND;
        gpr[r] = (gpr[r] & ~UINT64_C(0xff00)) | ((val & 0xffu) << 8);
        return;
    }
    if (bits == 64) { gpr[operand] = val; return; }
    if (bits == 32) { gpr[operand] = (uint32_t)val; return; }
    if (bits == 16) { gpr[operand] = (gpr[operand] & ~UINT64_C(0xffff)) | (val & 0xffffu); return; }
    gpr[operand] = (gpr[operand] & ~UINT64_C(0xff)) | (val & 0xffu);
}

static inline uint64_t calc_ea(const uint64_t *gpr, const Rule *r, uint64_t next_pc, int with_fs) {
    uint64_t a = (uint64_t)(int64_t)r->mem.disp;
    if (r->base < NO_REG) a += gpr[r->base];
    else if (r->base == NEXT_PC) a += next_pc;
    if (r->index < NO_REG) a += gpr[r->index] << (r->address_mode & SCALE_MASK);
    if (with_fs && (r->address_mode & USE_FS)) a += cpu.fs_base;
    return a;
}

__attribute__((noinline, optnone))
static uint64_t mulhi_u64(uint64_t a, uint64_t b) {
    uint64_t al = (uint32_t)a, ah = a >> 32;
    uint64_t bl = (uint32_t)b, bh = b >> 32;
    uint64_t p0 = al * bl;
    uint64_t t = ah * bl + (p0 >> 32);
    uint64_t m = al * bh + (uint32_t)t;
    return ah * bh + (t >> 32) + (m >> 32);
}

static int64_t mulhi_s64(int64_t a, int64_t b) {
    uint64_t hi = mulhi_u64((uint64_t)a, (uint64_t)b);
    if (a < 0) hi -= (uint64_t)b;
    if (b < 0) hi -= (uint64_t)a;
    return (int64_t)hi;
}

static uint64_t udiv128_64(uint64_t hi, uint64_t lo, uint64_t d, uint64_t *rem_out) {
    if (hi == 0) { *rem_out = lo % d; return lo / d; }
    const uint64_t B = UINT64_C(1) << 32;
    unsigned s = (unsigned)__builtin_clzll(d);
    uint64_t v = d << s;
    uint64_t v1 = v >> 32, v0 = (uint32_t)v;
    uint64_t u_hi = (hi << s) | (s ? (lo >> (64 - s)) : 0);
    uint64_t u_lo = lo << s;
    uint64_t un1 = u_lo >> 32, un0 = (uint32_t)u_lo;
    uint64_t q1 = u_hi / v1, r1 = u_hi - q1 * v1;
    while (q1 >= B || q1 * v0 > (r1 << 32) + un1) { --q1; r1 += v1; if (r1 >= B) break; }
    uint64_t u2 = (u_hi << 32) + un1 - q1 * v;
    uint64_t q0 = u2 / v1, r0 = u2 - q0 * v1;
    while (q0 >= B || q0 * v0 > (r0 << 32) + un0) { --q0; r0 += v1; if (r0 >= B) break; }
    *rem_out = ((u2 << 32) + un0 - q0 * v) >> s;
    return (q1 << 32) | q0;
}

static uint64_t xmm_spread32(uint32_t v, unsigned bits) {
    uint64_t x = v;
    if (bits <= 16) x = (x | (x << 16)) & UINT64_C(0x0000ffff0000ffff);
    if (bits == 8)  x = (x | (x << 8))  & UINT64_C(0x00ff00ff00ff00ff);
    return x;
}
static inline uint32_t xmm_dword(const uint64_t lane[2], unsigned idx) {
    return (uint32_t)(lane[idx >> 1] >> ((idx & 1u) * 32));
}
static inline int read_xmm_mem(uint64_t ea, unsigned mode, uint64_t out[2]) {
    if ((mode & ALIGN_16) && (ea & 15u)) return -13;
    uint32_t off = guest_translate(ea, 16, 4);
    if (off == UINT32_MAX) return -14;
    __builtin_memcpy(out, (const void *)(uintptr_t)off, 16);
    return 0;
}
static inline int write_xmm_mem(uint64_t ea, unsigned mode, const uint64_t in[2]) {
    if ((mode & ALIGN_16) && (ea & 15u)) return -13;
    uint32_t off = guest_translate(ea, 16, 2);
    if (off == UINT32_MAX) return -14;
    __builtin_memcpy((void *)(uintptr_t)off, in, 16);
    return 0;
}

/* ==========================================================================
   Outlined Cold / Rare Instruction Handler
   ========================================================================== */

__attribute__((noinline))
static int exec_cold_op(const Rule *rp, uint64_t pc, uint64_t next_pc) {
    const Rule r = *rp;
    uint64_t * const gpr = cpu.gpr;
#define CFAULT(vec, cr2) do { fault_at((vec), (cr2), pc); return 0; } while (0)

    switch (r.op) {
    case OP_EXTEND_ACC:
        if (r.bits == 64) gpr[0] = (uint64_t)(int64_t)(int32_t)gpr[0];
        else gpr[0] = (uint32_t)(int32_t)(int16_t)gpr[0];
        return 1;
    case OP_SIGN_EXTEND_DX:
        if (r.bits == 64) gpr[2] = ((int64_t)gpr[0] < 0) ? UINT64_MAX : 0;
        else if (r.bits == 32) gpr[2] = ((int32_t)gpr[0] < 0) ? UINT32_MAX : 0;
        else write_gpr(gpr, 2, 16, ((int16_t)gpr[0] < 0) ? 0xffffu : 0u);
        return 1;
    case OP_PUSH_MEM: {
        uint64_t ea = calc_ea(gpr, &r, next_pc, 1), v = 0;
        if (!fast_read_u64(ea, 8, &v)) CFAULT(14, ea);
        uint64_t sp = gpr[4] - 8;
        if (!fast_write_u64(sp, 8, v)) CFAULT(14, sp);
        gpr[4] = sp; return 1;
    }
    case OP_POP_MEM: {
        uint64_t old_sp = gpr[4], v = 0;
        if (!fast_read_u64(old_sp, 8, &v)) CFAULT(14, old_sp);
        gpr[4] = old_sp + 8;
        uint64_t ea = calc_ea(gpr, &r, next_pc, 1);
        if (!fast_write_u64(ea, 8, v)) { gpr[4] = old_sp; CFAULT(14, ea); }
        return 1;
    }
    case OP_LEAVE: {
        uint64_t bp = gpr[5], v = 0;
        if (!fast_read_u64(bp, 8, &v)) CFAULT(14, bp);
        gpr[4] = bp + 8; gpr[5] = v; return 1;
    }
    case OP_XCHG_REG: {
        uint64_t a = read_gpr(gpr, r.dst, r.bits), b = read_gpr(gpr, r.src, r.bits);
        write_gpr(gpr, r.dst, r.bits, b); write_gpr(gpr, r.src, r.bits, a); return 1;
    }
    case OP_XCHG_MEM: {
        unsigned w = r.bits >> 3;
        uint64_t ea = calc_ea(gpr, &r, next_pc, 1);
        uint32_t off = guest_translate(ea, w, 6);
        if (off == UINT32_MAX) CFAULT(14, ea);
        uint64_t old = 0, sv = read_gpr(gpr, r.src, r.bits);
        __builtin_memcpy(&old, (const void *)(uintptr_t)off, w);
        __builtin_memcpy((void *)(uintptr_t)off, &sv, w);
        write_gpr(gpr, r.src, r.bits, old); return 1;
    }
    case OP_CMPXCHG_MEM: {
        unsigned bits = r.bits, w = bits >> 3;
        uint64_t ea = calc_ea(gpr, &r, next_pc, 1);
        uint32_t off = guest_translate(ea, w, 6);
        if (off == UINT32_MAX) CFAULT(14, ea);
        uint64_t mval = 0, acc = read_gpr(gpr, 0, bits);
        __builtin_memcpy(&mval, (const void *)(uintptr_t)off, w);
        cpu.fl_a = acc; cpu.fl_b = mval; cpu.fl_res = (acc - mval) & width_mask(bits);
        cpu.fl_op = fl_tag(FL_SUB8, bits);
        if (acc == mval) { uint64_t sv = read_gpr(gpr, r.src, bits); __builtin_memcpy((void *)(uintptr_t)off, &sv, w); }
        else write_gpr(gpr, 0, bits, mval);
        return 1;
    }
    case OP_XADD: {
        unsigned bits = r.bits, w = bits >> 3;
        uint64_t mask = width_mask(bits), sval = read_gpr(gpr, r.src, bits), dval = 0, res;
        if (r.dst == MEM_OPERAND) {
            uint64_t ea = calc_ea(gpr, &r, next_pc, 1);
            uint32_t off = guest_translate(ea, w, 6);
            if (off == UINT32_MAX) CFAULT(14, ea);
            __builtin_memcpy(&dval, (const void *)(uintptr_t)off, w);
            res = (dval + sval) & mask;
            __builtin_memcpy((void *)(uintptr_t)off, &res, w);
            write_gpr(gpr, r.src, bits, dval);
        } else {
            dval = read_gpr(gpr, r.dst, bits); res = (dval + sval) & mask;
            write_gpr(gpr, r.src, bits, dval); write_gpr(gpr, r.dst, bits, res);
        }
        cpu.fl_a = dval; cpu.fl_b = sval; cpu.fl_res = res; cpu.fl_op = fl_tag(FL_ADD8, bits);
        return 1;
    }
    case OP_IMUL_IMM:
    case OP_IMUL_REG: {
        unsigned bits = r.bits, w = bits >> 3;
        uint64_t raw_s;
        if (r.src == MEM_OPERAND) { uint64_t ea = calc_ea(gpr, &r, next_pc, 1); if (!fast_read_u64(ea, w, &raw_s)) CFAULT(14, ea); }
        else raw_s = read_gpr(gpr, r.src, bits);
        int64_t a = (r.op == OP_IMUL_IMM) ? sign_ext(raw_s, bits) : sign_ext(read_gpr(gpr, r.dst, bits), bits);
        int64_t b = (r.op == OP_IMUL_IMM) ? (int64_t)r.mem.imm : sign_ext(raw_s, bits);
        uint64_t prod = (uint64_t)a * (uint64_t)b;
        int ovf = (bits < 64) ? (sign_ext(prod, bits) != (int64_t)prod) : (mulhi_s64(a, b) != ((int64_t)prod >> 63));
        cpu.rflags = materialize_flags(cpu.fl_op, cpu.fl_a, cpu.fl_b, cpu.fl_res, cpu.rflags);
        cpu.fl_op = FL_NONE;
        cpu.rflags = (cpu.rflags & ~UINT64_C(0x801)) | (ovf ? 0x801u : 0u);
        write_gpr(gpr, r.dst, bits, prod); return 1;
    }
    case OP_UMUL:
    case OP_SMUL: {
        unsigned bits = r.bits, w = bits >> 3;
        uint64_t raw_s;
        if (r.src == MEM_OPERAND) { uint64_t ea = calc_ea(gpr, &r, next_pc, 1); if (!fast_read_u64(ea, w, &raw_s)) CFAULT(14, ea); }
        else raw_s = read_gpr(gpr, r.src, bits);
        uint64_t raw_a = read_gpr(gpr, 0, bits), lo_p, hi_p;
        int ovf;
        if (r.op == OP_UMUL) {
            if (bits < 64) { uint64_t p = raw_a * raw_s; lo_p = p & width_mask(bits); hi_p = (p >> bits) & width_mask(bits); }
            else { lo_p = raw_a * raw_s; hi_p = mulhi_u64(raw_a, raw_s); }
            ovf = (hi_p != 0);
        } else {
            int64_t sa = sign_ext(raw_a, bits), sb = sign_ext(raw_s, bits);
            if (bits < 64) { int64_t p = sa * sb; lo_p = (uint64_t)p & width_mask(bits); hi_p = ((uint64_t)p >> bits) & width_mask(bits); ovf = (sign_ext(lo_p, bits) != p); }
            else { lo_p = (uint64_t)sa * (uint64_t)sb; hi_p = (uint64_t)mulhi_s64(sa, sb); ovf = ((int64_t)hi_p != ((int64_t)lo_p >> 63)); }
        }
        if (bits == 8) write_gpr(gpr, 0, 16, lo_p | (hi_p << 8));
        else { write_gpr(gpr, 0, bits, lo_p); write_gpr(gpr, 2, bits, hi_p); }
        cpu.rflags = materialize_flags(cpu.fl_op, cpu.fl_a, cpu.fl_b, cpu.fl_res, cpu.rflags);
        cpu.fl_op = FL_NONE;
        cpu.rflags = (cpu.rflags & ~UINT64_C(0x801)) | (ovf ? 0x801u : 0u);
        return 1;
    }
    case OP_UDIV: {
        unsigned bits = r.bits, w = bits >> 3;
        uint64_t d;
        if (r.src == MEM_OPERAND) { uint64_t ea = calc_ea(gpr, &r, next_pc, 1); if (!fast_read_u64(ea, w, &d)) CFAULT(14, ea); }
        else d = read_gpr(gpr, r.src, bits);
        if (d == 0) CFAULT(0, 0);
        if (bits == 8) { uint64_t num = gpr[0] & 0xffffu, q = num / d, rem = num % d; if (q > 0xffu) CFAULT(0, 0); write_gpr(gpr, 0, 16, q | (rem << 8)); }
        else if (bits < 64) { uint64_t hi = read_gpr(gpr, 2, bits), lo = read_gpr(gpr, 0, bits); if (hi >= d) CFAULT(0, 0); uint64_t num = (hi << bits) | lo; write_gpr(gpr, 0, bits, num / d); write_gpr(gpr, 2, bits, num % d); }
        else { uint64_t hi = gpr[2], lo = gpr[0], rem = 0; if (hi >= d) CFAULT(0, 0); gpr[0] = udiv128_64(hi, lo, d, &rem); gpr[2] = rem; }
        return 1;
    }
    case OP_IDIV: {
        unsigned bits = r.bits, w = bits >> 3;
        uint64_t raw_d;
        if (r.src == MEM_OPERAND) { uint64_t ea = calc_ea(gpr, &r, next_pc, 1); if (!fast_read_u64(ea, w, &raw_d)) CFAULT(14, ea); }
        else raw_d = read_gpr(gpr, r.src, bits);
        int64_t d = sign_ext(raw_d, bits);
        if (d == 0) CFAULT(0, 0);
        if (bits == 8) { int64_t num = (int16_t)gpr[0], q = num / d, rem = num % d; if (q < -128 || q > 127) CFAULT(0, 0); write_gpr(gpr, 0, 16, ((uint64_t)q & 0xffu) | (((uint64_t)rem & 0xffu) << 8)); }
        else if (bits == 16) { int64_t num = ((int64_t)(int16_t)gpr[2] << 16) | (uint16_t)gpr[0], q = num / d, rem = num % d; if (q < -32768 || q > 32767) CFAULT(0, 0); write_gpr(gpr, 0, 16, (uint64_t)q); write_gpr(gpr, 2, 16, (uint64_t)rem); }
        else if (bits == 32) { int64_t num = ((int64_t)(int32_t)gpr[2] << 32) | (uint32_t)gpr[0]; if (num == INT64_MIN && d == -1) CFAULT(0, 0); int64_t q = num / d, rem = num % d; if (q < INT32_MIN || q > INT32_MAX) CFAULT(0, 0); gpr[0] = (uint32_t)q; gpr[2] = (uint32_t)rem; }
        else {
            uint64_t uhi = gpr[2], ulo = gpr[0];
            int neg_num = (int64_t)uhi < 0;
            if (neg_num) { ulo = 0 - ulo; uhi = ~uhi + (ulo == 0 ? 1u : 0u); }
            int neg_den = d < 0;
            uint64_t ud = neg_den ? (0 - (uint64_t)d) : (uint64_t)d;
            if (uhi >= ud) CFAULT(0, 0);
            uint64_t urem = 0, uq = udiv128_64(uhi, ulo, ud, &urem);
            int neg_q = neg_num ^ neg_den;
            if (neg_q ? (uq > (UINT64_C(1) << 63)) : (uq > (uint64_t)INT64_MAX)) CFAULT(0, 0);
            gpr[0] = neg_q ? (0 - uq) : uq; gpr[2] = neg_num ? (0 - urem) : urem;
        }
        return 1;
    }
    case OP_DOUBLE_LEFT:
    case OP_DOUBLE_RIGHT: {
        unsigned bits = r.bits;
        uint64_t mask = width_mask(bits), sb = sign_bit(bits);
        unsigned cnt = (unsigned)r.mem.imm & (bits == 64 ? 63u : 31u);
        if (cnt != 0 && cnt <= bits) {
            uint64_t d = read_gpr(gpr, r.dst, bits), s = read_gpr(gpr, r.src, bits), res;
            unsigned cf;
            if (r.op == OP_DOUBLE_LEFT) { cf = (unsigned)((d >> (bits - cnt)) & 1u); res = (cnt == bits) ? s : (((d << cnt) | (s >> (bits - cnt))) & mask); }
            else { cf = (unsigned)((d >> (cnt - 1)) & 1u); res = (cnt == bits) ? s : (((d >> cnt) | (s << (bits - cnt))) & mask); }
            write_gpr(gpr, r.dst, bits, res);
            cpu.rflags = materialize_flags(cpu.fl_op, cpu.fl_a, cpu.fl_b, cpu.fl_res, cpu.rflags);
            cpu.fl_op = FL_NONE;
            cpu.rflags = (cpu.rflags & ~UINT64_C(0x8d5)) | 2u | cf | parity_flag((uint8_t)res)
                       | (res == 0 ? 0x40u : 0u) | ((res & sb) ? 0x80u : 0u)
                       | ((cnt == 1 && (((res ^ d) & sb) != 0)) ? 0x800u : 0u);
        }
        return 1;
    }
    case OP_ROTL_REG:
    case OP_ROTR_REG: {
        unsigned bits = r.bits;
        unsigned cnt = (r.src == IMM_OPERAND ? (unsigned)r.value : (unsigned)gpr[1]) & (bits == 64 ? 63u : 31u);
        unsigned eff = cnt & (bits - 1);
        if (cnt != 0) {
            uint64_t a = read_gpr(gpr, r.dst, bits), res = a;
            unsigned cf, of;
            if (r.op == OP_ROTL_REG) { if (eff) res = ((a << eff) | (a >> (bits - eff))) & width_mask(bits); cf = (unsigned)(res & 1u); of = (unsigned)((res >> (bits - 1)) & 1u) ^ cf; }
            else { if (eff) res = ((a >> eff) | (a << (bits - eff))) & width_mask(bits); cf = (unsigned)((res >> (bits - 1)) & 1u); of = cf ^ (unsigned)((res >> (bits - 2)) & 1u); }
            write_gpr(gpr, r.dst, bits, res);
            cpu.rflags = materialize_flags(cpu.fl_op, cpu.fl_a, cpu.fl_b, cpu.fl_res, cpu.rflags);
            cpu.fl_op = FL_NONE;
            cpu.rflags = (cpu.rflags & ~UINT64_C(1)) | cf;
            if (cnt == 1) cpu.rflags = (cpu.rflags & ~UINT64_C(0x800)) | ((uint64_t)of << 11);
        }
        return 1;
    }
    case OP_SCAN_LOW:
    case OP_SCAN_HIGH: {
        unsigned bits = r.bits, w = bits >> 3;
        uint64_t v;
        if (r.src == MEM_OPERAND) { uint64_t ea = calc_ea(gpr, &r, next_pc, 1); if (!fast_read_u64(ea, w, &v)) CFAULT(14, ea); }
        else v = read_gpr(gpr, r.src, bits);
        cpu.rflags = materialize_flags(cpu.fl_op, cpu.fl_a, cpu.fl_b, cpu.fl_res, cpu.rflags);
        cpu.fl_op = FL_NONE;
        if (v == 0) cpu.rflags |= 0x40u;
        else { cpu.rflags &= ~UINT64_C(0x40); unsigned idx = (r.op == OP_SCAN_LOW) ? (unsigned)__builtin_ctzll(v) : (63u - (unsigned)__builtin_clzll(v)); write_gpr(gpr, r.dst, bits, idx); }
        return 1;
    }
    case OP_BT_REG: case OP_BTS_REG: case OP_BTR_REG: case OP_BTC_REG: {
        unsigned bits = r.bits;
        unsigned k = (r.src == IMM_OPERAND ? (unsigned)r.value : (unsigned)gpr[r.src]) & (bits - 1);
        uint64_t a = read_gpr(gpr, r.dst, bits);
        unsigned cf = (unsigned)((a >> k) & 1u);
        cpu.rflags = materialize_flags(cpu.fl_op, cpu.fl_a, cpu.fl_b, cpu.fl_res, cpu.rflags);
        cpu.fl_op = FL_NONE;
        cpu.rflags = (cpu.rflags & ~UINT64_C(1)) | cf;
        if (r.op == OP_BTS_REG) write_gpr(gpr, r.dst, bits, a | (UINT64_C(1) << k));
        else if (r.op == OP_BTR_REG) write_gpr(gpr, r.dst, bits, a & ~(UINT64_C(1) << k));
        else if (r.op == OP_BTC_REG) write_gpr(gpr, r.dst, bits, a ^ (UINT64_C(1) << k));
        return 1;
    }
    case OP_CHANGE_FLAG:
        if (r.bits == 10) { if (r.value) cpu.rflags |= UINT64_C(1) << 10; else cpu.rflags &= ~(UINT64_C(1) << 10); }
        else {
            cpu.rflags = materialize_flags(cpu.fl_op, cpu.fl_a, cpu.fl_b, cpu.fl_res, cpu.rflags);
            cpu.fl_op = FL_NONE;
            if (r.value == 0) cpu.rflags &= ~UINT64_C(1); else if (r.value == 1) cpu.rflags |= 1u; else cpu.rflags ^= 1u;
        }
        return 1;
    case OP_PUSH_FLAGS: {
        cpu.rflags = materialize_flags(cpu.fl_op, cpu.fl_a, cpu.fl_b, cpu.fl_res, cpu.rflags);
        cpu.fl_op = FL_NONE;
        uint64_t sp = gpr[4] - 8;
        if (!fast_write_u64(sp, 8, cpu.rflags)) CFAULT(14, sp);
        gpr[4] = sp; return 1;
    }
    case OP_MOVS:
    case OP_REP_MOVS: {
        uint64_t cnt = (r.op == OP_REP_MOVS) ? gpr[1] : 1;
        if (cnt) {
            unsigned w = r.bits >> 3;
            int back = (cpu.rflags & (UINT64_C(1) << 10)) != 0;
            uint64_t fs_add = (r.address_mode & USE_FS) ? cpu.fs_base : 0;
            uint64_t si = gpr[6], di = gpr[7];
            while (cnt) {
                uint32_t s_avail = 0, d_avail = 0;
                uint32_t s_off = guest_span(si + fs_add, w, back, 4, &s_avail);
                if (s_off == UINT32_MAX) { gpr[6] = si; gpr[7] = di; if (r.op == OP_REP_MOVS) gpr[1] = cnt; CFAULT(14, si + fs_add); }
                uint32_t d_off = guest_span(di, w, back, 2, &d_avail);
                if (d_off == UINT32_MAX) { gpr[6] = si; gpr[7] = di; if (r.op == OP_REP_MOVS) gpr[1] = cnt; CFAULT(14, di); }
                uint32_t chunk_b = s_avail < d_avail ? s_avail : d_avail;
                uint64_t elems = chunk_b / w; if (elems > cnt) elems = cnt; if (!elems) elems = 1;
                uint32_t bytes = (uint32_t)(elems * w);
                if (!back) {
                    uint8_t *dp = (uint8_t *)(uintptr_t)d_off; const uint8_t *sp = (const uint8_t *)(uintptr_t)s_off;
                    if (d_off > s_off && d_off < s_off + bytes) { for (uint32_t i = 0; i < bytes; i += w) __builtin_memcpy(dp + i, sp + i, w); }
                    else __builtin_memcpy(dp, sp, bytes);
                    si += bytes; di += bytes;
                } else {
                    uint8_t *dp = (uint8_t *)(uintptr_t)(d_off + w - bytes); const uint8_t *sp = (const uint8_t *)(uintptr_t)(s_off + w - bytes);
                    if (s_off > d_off && s_off < d_off + bytes) {
                        uint8_t *dcur = (uint8_t *)(uintptr_t)d_off; const uint8_t *scur = (const uint8_t *)(uintptr_t)s_off;
                        for (uint64_t i = 0; i < elems; ++i) { __builtin_memcpy(dcur, scur, w); dcur -= w; scur -= w; }
                    } else __builtin_memmove(dp, sp, bytes);
                    si -= bytes; di -= bytes;
                }
                cnt -= elems;
            }
            gpr[6] = si; gpr[7] = di; if (r.op == OP_REP_MOVS) gpr[1] = 0;
        }
        return 1;
    }
    case OP_STOS:
    case OP_REP_STOS: {
        uint64_t cnt = (r.op == OP_REP_STOS) ? gpr[1] : 1;
        if (cnt) {
            unsigned w = r.bits >> 3;
            int back = (cpu.rflags & (UINT64_C(1) << 10)) != 0;
            uint64_t di = gpr[7], val = gpr[0];
            while (cnt) {
                uint32_t d_avail = 0;
                uint32_t d_off = guest_span(di, w, back, 2, &d_avail);
                if (d_off == UINT32_MAX) { gpr[7] = di; if (r.op == OP_REP_STOS) gpr[1] = cnt; CFAULT(14, di); }
                uint64_t elems = d_avail / w; if (elems > cnt) elems = cnt; if (!elems) elems = 1;
                uint32_t bytes = (uint32_t)(elems * w);
                uint8_t *base = (uint8_t *)(uintptr_t)(back ? (d_off + w - bytes) : d_off);
                if (w == 1) __builtin_memset(base, (uint8_t)val, bytes);
                else if (w == 8) { for (uint32_t i = 0; i < bytes; i += 8) __builtin_memcpy(base + i, &val, 8); }
                else if (w == 4) { uint32_t v32 = (uint32_t)val; for (uint32_t i = 0; i < bytes; i += 4) __builtin_memcpy(base + i, &v32, 4); }
                else { uint16_t v16 = (uint16_t)val; for (uint32_t i = 0; i < bytes; i += 2) __builtin_memcpy(base + i, &v16, 2); }
                di = back ? (di - bytes) : (di + bytes);
                cnt -= elems;
            }
            gpr[7] = di; if (r.op == OP_REP_STOS) gpr[1] = 0;
        }
        return 1;
    }
    case OP_XMM_FROM_SCALAR: {
        uint64_t v = 0;
        if (r.src == MEM_OPERAND) { uint64_t ea = calc_ea(gpr, &r, next_pc, 1); if (!fast_read_u64(ea, r.bits >> 3, &v)) CFAULT(14, ea); }
        else v = read_gpr(gpr, r.src, r.bits);
        cpu.xmm[r.dst][0] = v; cpu.xmm[r.dst][1] = 0; return 1;
    }
    case OP_XMM_TO_SCALAR: {
        uint64_t v = cpu.xmm[r.src][0];
        if (r.dst == MEM_OPERAND) { uint64_t ea = calc_ea(gpr, &r, next_pc, 1); if (!fast_write_u64(ea, r.bits >> 3, v)) CFAULT(14, ea); }
        else write_gpr(gpr, r.dst, r.bits, v);
        return 1;
    }
    case OP_XMM_COPY: {
        if (r.dst == MEM_OPERAND) { uint64_t ea = calc_ea(gpr, &r, next_pc, 1); int rc = write_xmm_mem(ea, r.address_mode, cpu.xmm[r.src]); if (rc) CFAULT((uint32_t)(-rc), rc == -14 ? ea : 0); }
        else if (r.src == MEM_OPERAND) { uint64_t ea = calc_ea(gpr, &r, next_pc, 1); uint64_t tmp[2]; int rc = read_xmm_mem(ea, r.address_mode, tmp); if (rc) CFAULT((uint32_t)(-rc), rc == -14 ? ea : 0); cpu.xmm[r.dst][0] = tmp[0]; cpu.xmm[r.dst][1] = tmp[1]; }
        else { cpu.xmm[r.dst][0] = cpu.xmm[r.src][0]; cpu.xmm[r.dst][1] = cpu.xmm[r.src][1]; }
        return 1;
    }
    case OP_XMM_LOW:
    case OP_XMM_LANE: {
        int movq = (r.op == OP_XMM_LOW); unsigned lane = movq ? 0u : r.lane;
        if (r.dst == MEM_OPERAND) { uint64_t ea = calc_ea(gpr, &r, next_pc, 1); if (!fast_write_u64(ea, 8, cpu.xmm[r.src][lane])) CFAULT(14, ea); }
        else {
            uint64_t v = 0;
            if (r.src == MEM_OPERAND) { uint64_t ea = calc_ea(gpr, &r, next_pc, 1); if (!fast_read_u64(ea, 8, &v)) CFAULT(14, ea); }
            else v = cpu.xmm[r.src][movq ? 0u : (1u - lane)];
            cpu.xmm[r.dst][lane] = v; if (movq) cpu.xmm[r.dst][1] = 0;
        }
        return 1;
    }
    case OP_XMM_XOR:
    case OP_XMM_OR: {
        uint64_t s[2];
        if (r.src == MEM_OPERAND) { uint64_t ea = calc_ea(gpr, &r, next_pc, 1); int rc = read_xmm_mem(ea, r.address_mode, s); if (rc) CFAULT((uint32_t)(-rc), rc == -14 ? ea : 0); }
        else { s[0] = cpu.xmm[r.src][0]; s[1] = cpu.xmm[r.src][1]; }
        if (r.op == OP_XMM_XOR) { cpu.xmm[r.dst][0] ^= s[0]; cpu.xmm[r.dst][1] ^= s[1]; }
        else { cpu.xmm[r.dst][0] |= s[0]; cpu.xmm[r.dst][1] |= s[1]; }
        return 1;
    }
    case OP_XMM_DWORD_SHIFT: {
        unsigned k = (unsigned)r.mem.imm;
        if (k >= 32) { cpu.xmm[r.dst][0] = 0; cpu.xmm[r.dst][1] = 0; }
        else if (k > 0) {
            uint64_t m = r.lane ? ((uint64_t)(UINT32_MAX << k)) : ((uint64_t)(UINT32_MAX >> k)), m2 = m | (m << 32);
            if (r.lane) { cpu.xmm[r.dst][0] = (cpu.xmm[r.dst][0] << k) & m2; cpu.xmm[r.dst][1] = (cpu.xmm[r.dst][1] << k) & m2; }
            else { cpu.xmm[r.dst][0] = (cpu.xmm[r.dst][0] >> k) & m2; cpu.xmm[r.dst][1] = (cpu.xmm[r.dst][1] >> k) & m2; }
        }
        return 1;
    }
    case OP_XMM_SHUFFLE: {
        uint64_t d_in[2] = {cpu.xmm[r.dst][0], cpu.xmm[r.dst][1]}, s_in[2] = {cpu.xmm[r.src][0], cpu.xmm[r.src][1]};
        const uint64_t *lo_src = r.lane ? d_in : s_in;
        unsigned imm = (unsigned)r.mem.imm;
        cpu.xmm[r.dst][0] = (uint64_t)xmm_dword(lo_src, imm & 3u) | ((uint64_t)xmm_dword(lo_src, (imm >> 2) & 3u) << 32);
        cpu.xmm[r.dst][1] = (uint64_t)xmm_dword(s_in, (imm >> 4) & 3u) | ((uint64_t)xmm_dword(s_in, (imm >> 6) & 3u) << 32);
        return 1;
    }
    case OP_XMM_UNPACK: {
        unsigned half = (unsigned)r.value;
        uint64_t dv = cpu.xmm[r.dst][half], sv = cpu.xmm[r.src][half];
        if (r.bits == 64) { cpu.xmm[r.dst][0] = dv; cpu.xmm[r.dst][1] = sv; }
        else {
            cpu.xmm[r.dst][0] = xmm_spread32((uint32_t)dv, r.bits) | (xmm_spread32((uint32_t)sv, r.bits) << r.bits);
            cpu.xmm[r.dst][1] = xmm_spread32((uint32_t)(dv >> 32), r.bits) | (xmm_spread32((uint32_t)(sv >> 32), r.bits) << r.bits);
        }
        return 1;
    }
    default:
        cpu.stop_code = STOP_UNSUPPORTED;
        cpu.fault_rip = pc;
        return 0;
    }
#undef CFAULT
}

/* ==========================================================================
   Main Loop: Theorem C2 Relative Dispatch + Theorem C1 Promotion + Tier-1
   ========================================================================== */

static uint32_t last_rem_budget = 0;
API("remainingBudget") uint32_t remaining_budget(void) { return last_rem_budget; }
API("requestStop") void request_stop(void) { cpu.stopped = 1; }

API("execRun") uint32_t exec_run(uint32_t budget) {
    if (!cpu.launched) return STOP_UNSUPPORTED;
    if (cpu.stopped) { cpu.stop_code = STOP_EXTERNAL; return STOP_EXTERNAL; }

    uint64_t * const gpr = cpu.gpr;
    const uint64_t base = g_base;
    const uint64_t rel_lim = g_end - g_base;
    uint64_t pc = cpu.pc;
    uint64_t rflags = cpu.rflags;
    uint64_t fl_a = cpu.fl_a, fl_b = cpu.fl_b, fl_res = cpu.fl_res;
    uint32_t fl_op = cpu.fl_op;
    uint16_t cur_d = (uint16_t)cpu.cur_disp;
    uint16_t prev_d = 0;
    unsigned prev_edge = 0; /* 1=fallthrough, 2=direct tgt, 3=indirect tgt (Runner-only!) */
    uint32_t steps = budget ? budget : 0x7fffffffu;
    uint64_t retired = stat_retired;
    uint64_t hits = stat_disp_hits;
    uint64_t cur_loop_hdr = 0, cur_loop_back = 0;
    uint32_t cur_streak = 0;
    int skip_jit_once = 0;

#define SYNC_OUT() do { \
    cpu.pc = pc; cpu.rflags = rflags; \
    cpu.fl_a = fl_a; cpu.fl_b = fl_b; cpu.fl_res = fl_res; cpu.fl_op = fl_op; \
    cpu.cur_disp = cur_d; stat_retired = retired; stat_disp_hits = hits; \
    last_rem_budget = budget ? steps : 0; \
} while (0)

#define SYNC_IN() do { \
    rflags = cpu.rflags; fl_a = cpu.fl_a; fl_b = cpu.fl_b; fl_res = cpu.fl_res; fl_op = cpu.fl_op; \
} while (0)

#define FAULT(vec, cr2) do { \
    SYNC_OUT(); fault_at((vec), (cr2), pc); return STOP_FAULT; \
} while (0)

    while (steps > 0) {
        if (__builtin_expect(cpu.stopped, 0)) {
            SYNC_OUT(); cpu.stop_code = STOP_EXTERNAL; return STOP_EXTERNAL;
        }

        uint64_t rel64 = pc - base;
        uint32_t rel32 = (uint32_t)rel64;
        DispEntry *de = &disp[cur_d];

        if (__builtin_expect(cur_d != 0 && rel64 < rel_lim && de->rel_pc == rel32 && de->rule.op != 0, 1)) {
            ++hits;
        } else {
            uint32_t ep_before = disp_epoch;
            cur_d = resolve_pc(pc);
            if (__builtin_expect(!cur_d, 0)) { SYNC_OUT(); return cpu.stop_code; }
            if (prev_d && ep_before == disp_epoch) {
                if (prev_edge == 1) disp[prev_d].next_disp = cur_d;
                else if (prev_edge >= 2) disp[prev_d].tgt_disp = cur_d;
            }
            de = &disp[cur_d];
        }

        /* Combined zero-overhead gate (Theorem C2 per-process auth + Theorem A2 Tier-1 entry):
           jit_slot == 1 -> positively authorized in THIS process, no Tier-1 (99.9% fast path = 1 compare!)
           jit_slot == 0 -> first visit in THIS process; verify page(s) once and set jit_slot = 1!
           jit_slot >= 2 -> positively authorized AND has compiled Tier-1 hot loop! */
        uint16_t jslot = de->jit_slot;
        if (__builtin_expect(jslot != 1, 0)) {
            if (jslot == 0) {
                if (!authorize_disp_entry(de, pc)) { SYNC_OUT(); return cpu.stop_code; }
            } else if (!skip_jit_once) {
                uint32_t tlen = (uint32_t)(jslot >> 10);
                if (steps >= tlen) {
                    uint32_t slot = jslot & 0x3ffu;
                    if (fl_op != FL_NONE && (jit_slot_flags[slot] & 1u)) {
                        rflags = materialize_flags(fl_op, fl_a, fl_b, fl_res, rflags);
                        fl_op = FL_NONE;
                        cpu.rflags = rflags;
                        cpu.fl_op = FL_NONE;
                    } else {
                        cpu.rflags = rflags;
                        cpu.fl_a = fl_a; cpu.fl_b = fl_b; cpu.fl_res = fl_res; cpu.fl_op = fl_op;
                    }
                    cpu.jit_fault = 0;
                    stat_retired = retired;
                    ++stat_jit_entries;

                    JitLoopFn fn = (JitLoopFn)(uintptr_t)slot;
                    int32_t rem = fn(pc, (int32_t)steps);

                    uint64_t delta = stat_retired - retired;
                    retired = stat_retired;
                    pc = cpu.pc;
                    SYNC_IN();
                    prev_d = 0; cur_loop_hdr = 0;
                    if (__builtin_expect(rem < 0, 0)) {
                        steps -= (uint32_t)delta;
                        skip_jit_once = 1;
                        cur_d = 0;
                        continue;
                    }
                    steps = (uint32_t)rem;
                    uint16_t ed = jit_last_exit[slot];
                    if (__builtin_expect(ed != 0 && (pc - base) < rel_lim &&
                                         disp[ed].rel_pc == (uint32_t)(pc - base) && disp[ed].rule.op != 0, 1)) {
                        cur_d = ed;
                    } else if (steps > 0 && !cpu.stopped) {
                        cur_d = resolve_pc(pc);
                        if (cur_d) jit_last_exit[slot] = cur_d;
                        else { SYNC_OUT(); return cpu.stop_code; }
                    } else {
                        cur_d = 0;
                    }
                    continue;
                }
            } else {
                skip_jit_once = 0;
            }
        }

        const Rule r = de->rule;
        uint64_t next_pc = pc + r.nbytes;

        switch (r.op) {
        case OP_NOP: goto fallthrough;
        case OP_MOV_IMM: write_gpr(gpr, r.dst, r.bits, r.value); goto fallthrough;
        case OP_MOV_REG:
            if (__builtin_expect(r.bits >= 32, 1))
                gpr[r.dst] = (r.bits == 64) ? gpr[r.src] : (uint32_t)gpr[r.src];
            else
                write_gpr(gpr, r.dst, r.bits, read_gpr(gpr, r.src, r.bits));
            goto fallthrough;
        case OP_LEA: write_gpr(gpr, r.dst, r.bits, calc_ea(gpr, &r, next_pc, 0)); goto fallthrough;
        case OP_LOAD: {
            uint64_t ea = (__builtin_expect(r.base < NO_REG && r.index == NO_REG && !(r.address_mode & USE_FS), 1))
                ? (gpr[r.base] + (uint64_t)(int64_t)r.mem.disp)
                : calc_ea(gpr, &r, next_pc, 1);
            uint64_t v = 0;
            if (__builtin_expect(!fast_read_u64(ea, r.bits >> 3, &v), 0)) FAULT(14, ea);
            if (__builtin_expect(r.bits >= 32, 1)) gpr[r.dst] = v;
            else write_gpr(gpr, r.dst, r.bits, v);
            goto fallthrough;
        }
        case OP_STORE: {
            uint64_t ea = (__builtin_expect(r.base < NO_REG && r.index == NO_REG && !(r.address_mode & USE_FS), 1))
                ? (gpr[r.base] + (uint64_t)(int64_t)r.mem.disp)
                : calc_ea(gpr, &r, next_pc, 1);
            uint64_t v = (__builtin_expect(r.bits >= 32, 1)) ? gpr[r.src] : read_gpr(gpr, r.src, r.bits);
            if (__builtin_expect(!fast_write_u64(ea, r.bits >> 3, v), 0)) FAULT(14, ea);
            goto fallthrough;
        }
        case OP_STORE_IMM: {
            uint64_t ea = calc_ea(gpr, &r, next_pc, 1);
            if (__builtin_expect(!fast_write_u64(ea, r.bits >> 3, (uint64_t)(int64_t)r.mem.imm), 0)) FAULT(14, ea);
            goto fallthrough;
        }
        case OP_MOVZX: {
            uint64_t v;
            if (r.src == MEM_OPERAND) {
                uint64_t ea = calc_ea(gpr, &r, next_pc, 1);
                if (__builtin_expect(!fast_read_u64(ea, r.bits >> 3, &v), 0)) FAULT(14, ea);
            } else v = read_gpr(gpr, r.src, r.bits);
            gpr[r.dst] = v & width_mask(r.bits); goto fallthrough;
        }
        case OP_MOVSX8:
        case OP_MOVSX16: {
            unsigned sb = r.op == OP_MOVSX8 ? 8 : 16;
            uint64_t v;
            if (r.src == MEM_OPERAND) {
                uint64_t ea = calc_ea(gpr, &r, next_pc, 1);
                if (__builtin_expect(!fast_read_u64(ea, sb >> 3, &v), 0)) FAULT(14, ea);
            } else v = read_gpr(gpr, r.src, sb);
            write_gpr(gpr, r.dst, r.bits, (uint64_t)sign_ext(v, sb)); goto fallthrough;
        }
        case OP_MOVSXD: {
            uint64_t v;
            if (r.src == MEM_OPERAND) {
                uint64_t ea = calc_ea(gpr, &r, next_pc, 1);
                if (__builtin_expect(!fast_read_u64(ea, 4, &v), 0)) FAULT(14, ea);
            } else v = (uint32_t)gpr[r.src];
            gpr[r.dst] = (r.bits == 64) ? (uint64_t)(int64_t)(int32_t)v : (uint32_t)v; goto fallthrough;
        }
        case OP_PUSH_REG: {
            uint64_t sp = gpr[4] - 8;
            if (__builtin_expect(!fast_write_u64(sp, 8, gpr[r.dst]), 0)) FAULT(14, sp);
            gpr[4] = sp; goto fallthrough;
        }
        case OP_PUSH_IMM: {
            uint64_t sp = gpr[4] - 8;
            if (__builtin_expect(!fast_write_u64(sp, 8, r.value), 0)) FAULT(14, sp);
            gpr[4] = sp; goto fallthrough;
        }
        case OP_POP_REG: {
            uint64_t sp = gpr[4], v = 0;
            if (__builtin_expect(!fast_read_u64(sp, 8, &v), 0)) FAULT(14, sp);
            gpr[4] = sp + 8; gpr[r.dst] = v; goto fallthrough;
        }
        case OP_CMOV: {
            uint64_t v;
            if (r.src == MEM_OPERAND) {
                uint64_t ea = calc_ea(gpr, &r, next_pc, 1);
                if (__builtin_expect(!fast_read_u64(ea, r.bits >> 3, &v), 0)) FAULT(14, ea);
            } else v = read_gpr(gpr, r.src, r.bits);
            if (eval_cc(r.mem.predicate, fl_op, fl_a, fl_b, fl_res, rflags)) write_gpr(gpr, r.dst, r.bits, v);
            else if (r.bits == 32) gpr[r.dst] = (uint32_t)gpr[r.dst];
            goto fallthrough;
        }
        case OP_SETCC: {
            uint64_t v = eval_cc(r.mem.predicate, fl_op, fl_a, fl_b, fl_res, rflags) ? 1u : 0u;
            if (r.dst == MEM_OPERAND) {
                uint64_t ea = calc_ea(gpr, &r, next_pc, 1);
                if (__builtin_expect(!fast_write_u64(ea, 1, v), 0)) FAULT(14, ea);
            } else write_gpr(gpr, r.dst, 8, v);
            goto fallthrough;
        }
        case OP_ALU_ADD: case OP_ALU_ADC: case OP_ALU_SUB: case OP_ALU_SBB:
        case OP_ALU_CMP: case OP_ALU_AND: case OP_ALU_OR:  case OP_ALU_XOR:
        case OP_ALU_TEST: case OP_ALU_INC: case OP_ALU_DEC: case OP_ALU_NEG: case OP_ALU_NOT: {
            unsigned bits = r.bits, w = bits >> 3;
            uint64_t mask = width_mask(bits), a, b = 0, ea = 0;
            uint32_t mem_off = UINT32_MAX;
            int write_back = (r.op != OP_ALU_CMP && r.op != OP_ALU_TEST);
            if (r.dst == MEM_OPERAND) {
                ea = calc_ea(gpr, &r, next_pc, 1);
                if (write_back) {
                    mem_off = guest_translate(ea, w, 6);
                    if (__builtin_expect(mem_off == UINT32_MAX, 0)) FAULT(14, ea);
                    a = 0; __builtin_memcpy(&a, (const void *)(uintptr_t)mem_off, w);
                } else {
                    if (__builtin_expect(!fast_read_u64(ea, w, &a), 0)) FAULT(14, ea);
                }
            } else a = read_gpr(gpr, r.dst, bits);
            if (r.op != OP_ALU_NEG && r.op != OP_ALU_NOT) {
                if (r.src == IMM_OPERAND) b = (uint64_t)(int64_t)r.mem.imm & mask;
                else if (r.src == MEM_OPERAND) {
                    uint64_t sea = calc_ea(gpr, &r, next_pc, 1);
                    if (__builtin_expect(!fast_read_u64(sea, w, &b), 0)) FAULT(14, sea);
                } else b = read_gpr(gpr, r.src, bits);
            }
            uint64_t res;
            switch (r.op) {
            case OP_ALU_ADD: res = (a + b) & mask; fl_a = a; fl_b = b; fl_res = res; fl_op = fl_tag(FL_ADD8, bits); break;
            case OP_ALU_ADC: { uint64_t c = eval_cf(fl_op, fl_a, fl_b, fl_res, rflags); res = (a + b + c) & mask; fl_a = a; fl_b = b; fl_res = res; fl_op = fl_tag(FL_ADC8, bits); break; }
            case OP_ALU_SUB: case OP_ALU_CMP: res = (a - b) & mask; fl_a = a; fl_b = b; fl_res = res; fl_op = fl_tag(FL_SUB8, bits); break;
            case OP_ALU_SBB: { uint64_t c = eval_cf(fl_op, fl_a, fl_b, fl_res, rflags); res = (a - b - c) & mask; fl_a = a; fl_b = b; fl_res = res; fl_op = fl_tag(FL_SBB8, bits); break; }
            case OP_ALU_AND: case OP_ALU_TEST: res = a & b; fl_res = res; fl_op = fl_tag(FL_LOGIC8, bits); break;
            case OP_ALU_OR:  res = a | b; fl_res = res; fl_op = fl_tag(FL_LOGIC8, bits); break;
            case OP_ALU_XOR: res = a ^ b; fl_res = res; fl_op = fl_tag(FL_LOGIC8, bits); break;
            case OP_ALU_INC: { rflags = (rflags & ~UINT64_C(1)) | eval_cf(fl_op, fl_a, fl_b, fl_res, rflags); res = (a + 1) & mask; fl_a = a; fl_b = 1; fl_res = res; fl_op = fl_tag(FL_INC8, bits); break; }
            case OP_ALU_DEC: { rflags = (rflags & ~UINT64_C(1)) | eval_cf(fl_op, fl_a, fl_b, fl_res, rflags); res = (a - 1) & mask; fl_a = a; fl_b = 1; fl_res = res; fl_op = fl_tag(FL_DEC8, bits); break; }
            case OP_ALU_NEG: res = (0 - a) & mask; fl_a = 0; fl_b = a; fl_res = res; fl_op = fl_tag(FL_SUB8, bits); break;
            default: res = (~a) & mask; break;
            }
            if (write_back) {
                if (r.dst == MEM_OPERAND) __builtin_memcpy((void *)(uintptr_t)mem_off, &res, w);
                else write_gpr(gpr, r.dst, bits, res);
            }
            goto fallthrough;
        }
        case OP_SHIFT_LEFT:
        case OP_SHIFT_RIGHT:
        case OP_SHIFT_SIGNED_RIGHT: {
            unsigned bits = r.bits, w = bits >> 3;
            uint64_t mask = width_mask(bits), sb = sign_bit(bits);
            unsigned cnt = (r.src == IMM_OPERAND ? (unsigned)r.mem.imm : (unsigned)gpr[1]) & (bits == 64 ? 63u : 31u);
            uint64_t a = 0;
            uint32_t mem_off = UINT32_MAX;
            if (r.dst == MEM_OPERAND) {
                uint64_t ea = calc_ea(gpr, &r, next_pc, 1);
                mem_off = guest_translate(ea, w, 6);
                if (__builtin_expect(mem_off == UINT32_MAX, 0)) FAULT(14, ea);
                __builtin_memcpy(&a, (const void *)(uintptr_t)mem_off, w);
            } else a = read_gpr(gpr, r.dst, bits);
            if (cnt != 0) {
                uint64_t res;
                unsigned cf, of;
                if (r.op == OP_SHIFT_LEFT) { res = (cnt < bits) ? ((a << cnt) & mask) : 0; cf = (cnt <= bits) ? (unsigned)((a >> (bits - cnt)) & 1u) : 0; of = (unsigned)(((res & sb) != 0) ^ cf); }
                else if (r.op == OP_SHIFT_RIGHT) { res = (cnt < bits) ? (a >> cnt) : 0; cf = (cnt <= bits) ? (unsigned)((a >> (cnt - 1)) & 1u) : 0; of = (unsigned)((a & sb) != 0); }
                else { int64_t sa = sign_ext(a, bits); res = (cnt < bits) ? ((uint64_t)(sa >> cnt) & mask) : (sa < 0 ? mask : 0); cf = (cnt <= bits) ? (unsigned)(((uint64_t)sa >> (cnt - 1)) & 1u) : (sa < 0 ? 1u : 0u); of = 0; }
                if (r.dst == MEM_OPERAND) __builtin_memcpy((void *)(uintptr_t)mem_off, &res, w);
                else write_gpr(gpr, r.dst, bits, res);
                rflags = materialize_flags(fl_op, fl_a, fl_b, fl_res, rflags);
                fl_op = FL_NONE;
                rflags = (rflags & ~UINT64_C(0x8d5)) | 2u | cf | parity_flag((uint8_t)res)
                       | (res == 0 ? 0x40u : 0u) | ((res & sb) ? 0x80u : 0u)
                       | ((cnt == 1 && of) ? 0x800u : 0u);
            }
            goto fallthrough;
        }

        /* ---------------- Control Flow + Theorem C1 Promotion ---------------- */
        case OP_JMP: {
            uint64_t tgt = pc + r.value;
            ++retired; --steps;
            uint16_t td = de->tgt_disp;
            if (__builtin_expect(tgt <= pc && td != 0 && (de->hot_cnt & 0x7fffu) != 0x7fffu, 0)) {
                int new_ent = (tgt != cur_loop_hdr);
                if (new_ent) { cur_loop_hdr = tgt; cur_loop_back = pc; cur_streak = 1; }
                else ++cur_streak;
                if (check_loop_promotion(cur_d, td, new_ent, cur_streak)) {
                    pc = tgt; cur_d = td; SYNC_OUT();
                    cpu.stop_code = STOP_COMPILE_LOOP;
                    return STOP_COMPILE_LOOP;
                }
            }
            prev_d = cur_d; prev_edge = 2; cur_d = td; pc = tgt;
            continue;
        }
        case OP_JCC: {
            int taken;
            if (__builtin_expect((r.cc & ~1u) == 4u && fl_op != FL_NONE, 1)) {
                unsigned wsel = (fl_op - FL_ADD8) & 3u;
                int z = (fl_op >= FL_SHL64 || wsel == 3) ? (fl_res == 0)
                      : (wsel == 2) ? ((uint32_t)fl_res == 0)
                      : (wsel == 1) ? ((uint16_t)fl_res == 0)
                      : ((uint8_t)fl_res == 0);
                taken = z ^ (int)(r.cc & 1u);
            } else {
                taken = eval_cc(r.cc, fl_op, fl_a, fl_b, fl_res, rflags);
            }
            ++retired; --steps;
            if (taken) {
                de->hot_cnt |= 0x8000u;
                uint64_t tgt = pc + r.value;
                uint16_t td = de->tgt_disp;
                if (__builtin_expect(tgt <= pc && td != 0, 0)) {
                    if ((de->hot_cnt & 0x7fffu) != 0x7fffu) {
                        int new_ent = (tgt != cur_loop_hdr);
                        if (new_ent) { cur_loop_hdr = tgt; cur_loop_back = pc; cur_streak = 1; }
                        else ++cur_streak;
                        if (check_loop_promotion(cur_d, td, new_ent, cur_streak)) {
                            pc = tgt; cur_d = td; SYNC_OUT();
                            cpu.stop_code = STOP_COMPILE_LOOP;
                            return STOP_COMPILE_LOOP;
                        }
                    }
                } else if (tgt > cur_loop_back) {
                    cur_loop_hdr = 0; /* side-exit out of current loop */
                }
                prev_d = cur_d; prev_edge = 2; cur_d = td; pc = tgt;
            } else {
                de->hot_cnt &= 0x7fffu;
                if (pc == cur_loop_back) cur_loop_hdr = 0; /* exited loop via back-edge fallthrough */
                prev_d = cur_d; prev_edge = 1; cur_d = de->next_disp; pc = next_pc;
            }
            continue;
        }
        case OP_CALL: {
            uint64_t sp = gpr[4] - 8;
            if (__builtin_expect(!fast_write_u64(sp, 8, next_pc), 0)) FAULT(14, sp);
            gpr[4] = sp;
            ++retired; --steps; cur_loop_hdr = 0;
            prev_d = cur_d; prev_edge = 2; cur_d = de->tgt_disp; pc = pc + r.value; continue;
        }
        case OP_CALL_INDIRECT: {
            uint64_t tgt;
            if (r.src == MEM_OPERAND) {
                uint64_t ea = calc_ea(gpr, &r, next_pc, 1);
                if (__builtin_expect(!fast_read_u64(ea, 8, &tgt), 0)) FAULT(14, ea);
            } else tgt = gpr[r.src];
            uint64_t sp = gpr[4] - 8;
            if (__builtin_expect(!fast_write_u64(sp, 8, next_pc), 0)) FAULT(14, sp);
            gpr[4] = sp;
            ++retired; --steps; cur_loop_hdr = 0;
            prev_d = cur_d; prev_edge = 3; cur_d = de->tgt_disp; pc = tgt; continue;
        }
        case OP_JMP_REG:
        case OP_JMP_MEM: {
            uint64_t tgt;
            if (r.op == OP_JMP_MEM) {
                uint64_t ea = calc_ea(gpr, &r, next_pc, 1);
                if (__builtin_expect(!fast_read_u64(ea, 8, &tgt), 0)) FAULT(14, ea);
            } else tgt = gpr[r.src];
            ++retired; --steps; cur_loop_hdr = 0;
            prev_d = cur_d; prev_edge = 3; cur_d = de->tgt_disp; pc = tgt; continue;
        }
        case OP_RET: {
            uint64_t sp = gpr[4], tgt = 0;
            if (__builtin_expect(!fast_read_u64(sp, 8, &tgt), 0)) FAULT(14, sp);
            gpr[4] = sp + r.value;
            ++retired; --steps; cur_loop_hdr = 0;
            prev_d = cur_d; prev_edge = 3; cur_d = de->tgt_disp; pc = tgt; continue;
        }
        case OP_SYSCALL: {
            rflags = materialize_flags(fl_op, fl_a, fl_b, fl_res, rflags);
            fl_op = FL_NONE; cpu.rflags = rflags;
            ++retired; --steps; cur_loop_hdr = 0;
            if (!handle_syscall(next_pc)) {
                pc = next_pc; cur_d = 0; SYNC_OUT(); return cpu.stop_code;
            }
            prev_d = cur_d; prev_edge = 1; cur_d = de->next_disp; pc = next_pc; continue;
        }
        default: {
            SYNC_OUT();
            if (!exec_cold_op(&r, pc, next_pc)) return cpu.stop_code;
            SYNC_IN();
            goto fallthrough;
        }
        }

    fallthrough:
        ++retired;
        --steps;
        prev_d = cur_d;
        prev_edge = 1;
        cur_d = de->next_disp;
        pc = next_pc;
    }

    SYNC_OUT();
    cpu.stop_code = STOP_BUDGET;
    return STOP_BUDGET;
}

/* Status, register, and work-counter exports */
API("exitStatus") uint32_t get_exit_status(void) { return cpu.exit_status; }
API("stopCode") uint32_t get_stop_code(void) { return cpu.stop_code; }
API("faultVec") uint32_t get_fault_vec(void) { return cpu.fault_vec; }
API("faultCr2") uint64_t get_fault_cr2(void) { return cpu.fault_cr2; }
API("faultRip") uint64_t get_fault_rip(void) { return cpu.fault_rip; }
API("getPc") uint64_t get_pc(void) { return cpu.pc; }
API("getGpr") uint64_t get_gpr(uint32_t i) { return i < 16 ? cpu.gpr[i] : 0; }
API("getRflags") uint64_t get_rflags(void) {
    return materialize_flags(cpu.fl_op, cpu.fl_a, cpu.fl_b, cpu.fl_res, cpu.rflags);
}

API("statsRetired") uint64_t stats_retired(void) { return stat_retired; }
API("statsDispHits") uint64_t stats_disp_hits(void) { return stat_disp_hits; }
API("statsDispMisses") uint64_t stats_disp_misses(void) { return stat_disp_misses; }
API("statsVAuth") uint64_t stats_v_auth(void) { return stat_v_auth; }
API("statsBPlace") uint64_t stats_b_place(void) { return stat_b_place; }
API("statsUFault") uint64_t stats_u_fault(void) { return stat_u_fault; }
API("statsSyscalls") uint64_t stats_syscalls(void) { return stat_syscalls; }
API("statsDispCount") uint32_t stats_disp_count(void) { return disp_count; }
API("statsJitCompiles") uint64_t stats_jit_compiles(void) { return stat_jit_compiles; }
API("statsJitEntries") uint64_t stats_jit_entries(void) { return stat_jit_entries; }
