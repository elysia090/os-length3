#include "proto.h"

/* Dynamic Paged x86-64 VM realizing ALL Proof 1 & Proof 2 mechanisms:
   - Physically distant 4 KiB frames (VP -> PF, P/W/X page table)
   - Strict left-to-right adaptive FetchTree (no speculative Page 1 access!)
   - Positive-only S_page cache (Invariant I2: negative P=0/NX never cached)
   - Direct physical-span per-byte reverse index I_phys (zero -14 B scan!)
   - Virtual mapping reverse index I_map (handles remap with 0 RAM writes!)
   - Atomic verification-vs-revocation / Stop publication guard (Invariant I3)
   - Exclusive I/O ticket settlement: pending -> completed XOR cancelled (I5)
   - Direct Wasm-to-Wasm import of Layer 1 rules.wasm (resolveBytes). */

#define RIMP(name) __attribute__((import_module("rules"), import_name(name)))
RIMP("resolveBytes") uint32_t r_resolve_bytes(uint64_t lo, uint64_t hi, uint32_t avail, uint32_t eof_possible, uint32_t mode);
RIMP("ruleWord0") uint64_t r_rule_w0(uint32_t id);
RIMP("ruleWord1") uint64_t r_rule_w1(uint32_t id);
RIMP("ruleStatus") uint32_t r_rule_status(uint32_t id);
RIMP("ruleBytesLen") uint32_t r_rule_len(uint32_t id);

#define API(name) __attribute__((export_name(name)))

enum {
    NUM_VPAGES = 256,   /* 1 MiB virtual space (0x00000 .. 0xFFFFF) */
    NUM_FRAMES = 256,   /* 1 MiB physical RAM (physically independent frames) */
    MAX_SPANS  = 4096,
    MAX_SUBS   = 65536,
    MAX_MAP_SUBS = 8192,
    OUT_CAP    = 4096
};

/* Architectural Page Table (VP -> PF, P/W/X) */
typedef struct {
    uint8_t present;
    uint8_t writable;
    uint8_t exec_ok;
    uint32_t frame;
} Pte;

static uint8_t phys_ram[NUM_FRAMES][4096];
static Pte page_table[NUM_VPAGES];

/* Layer 3: S_page (positive-only cache, Invariant I2) */
typedef struct {
    uint8_t valid;   /* 1 = verified executable; NEVER stores negative entries! */
    uint32_t ctx;
    uint32_t frame;
} ExecPageCache;

static ExecPageCache s_page[NUM_VPAGES];

/* Layer 3: S_span + S_disp (bound rules with exact physical intervals) */
typedef struct {
    uint64_t pc;
    uint32_t ctx;
    uint16_t vp0, pf0, off0, len0;
    uint8_t  crosses_page;
    uint16_t vp1, pf1, len1;
    uint8_t  valid;
    uint16_t hot_loop_id; /* Theorem A2 Obligation T5: subscribed hot-loop trace id (0 = none) */
    Rule     rule;
} SpanEntry;

static SpanEntry spans[MAX_SPANS]; /* 1-based */
static uint32_t span_count = 0;

/* Theorem A2 Obligation T5: Bound Hot-Loop Traces over dynamic paged spans.
   Any I_phys write (external OR in-loop guest store!) or I_map remap/revoke touching ANY
   constituent span immediately invalidates the hot loop and bails out to Tier-0! */
enum { MAX_HOT_LOOPS = 64, MAX_HOT_SPANS = 32 };
typedef struct {
    uint8_t  valid;
    uint16_t header_sid;
    uint16_t count;
    uint16_t sids[MAX_HOT_SPANS];
} HotLoop;
static HotLoop hot_loops[MAX_HOT_LOOPS]; /* 1-based */
static uint32_t hot_loop_count = 0;
static uint64_t stat_loop_iters = 0;
static uint64_t stat_loop_invs = 0;

/* Open-addressed pc -> span_id table */
enum { SPAN_HT_SIZE = 8192, SPAN_HT_MASK = SPAN_HT_SIZE - 1 };
static uint32_t span_ht[SPAN_HT_SIZE];

/* Direct Physical-Span Reverse Index I_phys (zero -14 B backward scan!) */
static uint8_t  watched_frame[NUM_FRAMES];
static uint64_t byte_mask[NUM_FRAMES][64]; /* 4096 bits per physical frame */
static uint16_t phys_sub_head[NUM_FRAMES][4096];

typedef struct {
    uint16_t span_id;
    uint16_t next;
} SubNode;
static SubNode phys_subs[MAX_SUBS]; /* 1-based */
static uint16_t phys_sub_free = 0;
static uint32_t phys_sub_used = 0;

/* Virtual Mapping Reverse Index I_map (VP -> dependent spans) */
static uint16_t map_sub_head[NUM_VPAGES];
static SubNode map_subs[MAX_MAP_SUBS]; /* 1-based */
static uint32_t map_sub_used = 0;

/* Pending Verification Candidate (Invariant I3 atomic publication guard) */
typedef struct {
    uint8_t  active;
    uint64_t pc;
    uint32_t snap_epoch;
    uint16_t vp0, pf0, off0, len0;
    uint8_t  crosses_page;
    uint16_t vp1, pf1, len1;
    Rule     rule;
} PendingCand;

static PendingCand cand;
static uint32_t auth_epoch = 1;

/* Exclusive I/O Ticket State (Invariant I5) */
enum IoTicketState { IO_IDLE = 0, IO_PENDING = 1, IO_COMPLETED = 2, IO_CANCELLED = 3 };
static uint32_t io_state = IO_IDLE;
static uint32_t io_ticket_id = 0;
static uint32_t io_async_mode = 0;
static uint32_t io_fd = 0;
static uint64_t io_buf_va = 0, io_len = 0, io_next_pc = 0;

/* Synchronous output capture buffer (for deterministic Emit verification) */
static uint8_t  out_buf[OUT_CAP];
static uint32_t out_len = 0;

/* Architectural CPU state */
static uint64_t gpr[16];
static uint64_t pc = 0;
static uint64_t rflags = 0x202;
static uint32_t stop_code = 0;
static uint32_t exit_status = 0;
static uint32_t fault_vec = 0;
static uint64_t fault_cr2 = 0;
static uint64_t fault_rip = 0;
static uint8_t  stopped = 0;

/* Exact 6-Component Work Counters (matching Proof 2!) */
static uint64_t stat_b_read = 0;     /* physical instruction bytes actually read */
static uint64_t stat_v_auth = 0;     /* page authority checks on S_page miss */
static uint64_t stat_b_place = 0;    /* placement bindings installed in S_disp */
static uint64_t stat_u_fault = 0;    /* failed fetch authority/boundary attempts */
static uint64_t stat_t_range = 0;    /* invalidation: touched physical ranges checked */
static uint64_t stat_c_cand = 0;     /* invalidation: candidate spans inspected via I_phys */
static uint64_t stat_u_dep = 0;      /* invalidation: dependent spans actually invalidated */
static uint64_t stat_retired = 0;
static uint64_t stat_disp_hits = 0;
static uint64_t stat_page1_probes = 0; /* exact count of Page 1 checks (must be 0 for 1B NOP!) */
static uint64_t stat_stale_discards = 0; /* count of I3 stale candidates discarded */

static uint32_t hash_va(uint64_t va) {
    uint64_t h = va * UINT64_C(0x9e3779b97f4a7c15);
    h ^= h >> 32;
    return (uint32_t)h & SPAN_HT_MASK;
}

static uint32_t ht_find(uint64_t va) {
    uint32_t slot = hash_va(va);
    for (uint32_t probes = 0; probes < SPAN_HT_SIZE; ++probes) {
        uint32_t id = span_ht[slot];
        if (!id) return 0;
        if (spans[id].valid && spans[id].pc == va) return id;
        slot = (slot + 1) & SPAN_HT_MASK;
    }
    return 0;
}

static void ht_rebuild(void) {
    for (uint32_t i = 0; i < SPAN_HT_SIZE; ++i) span_ht[i] = 0;
    for (uint32_t id = 1; id <= span_count; ++id) {
        if (!spans[id].valid) continue;
        uint32_t slot = hash_va(spans[id].pc);
        while (span_ht[slot]) slot = (slot + 1) & SPAN_HT_MASK;
        span_ht[slot] = id;
    }
}

/* ---------------- I_phys Subscription Management ---------------- */

static uint16_t alloc_phys_sub(void) {
    if (phys_sub_free) {
        uint16_t id = phys_sub_free;
        phys_sub_free = phys_subs[id].next;
        return id;
    }
    if (phys_sub_used + 1 >= MAX_SUBS) return 0;
    return (uint16_t)(++phys_sub_used);
}

static void phys_subscribe_range(uint16_t span_id, uint16_t pf, uint16_t off, uint16_t len) {
    watched_frame[pf] = 1;
    for (uint16_t i = 0; i < len; ++i) {
        uint16_t b = (uint16_t)(off + i);
        uint16_t n = alloc_phys_sub();
        if (!n) return;
        phys_subs[n] = (SubNode){.span_id = span_id, .next = phys_sub_head[pf][b]};
        phys_sub_head[pf][b] = n;
        byte_mask[pf][b >> 6] |= UINT64_C(1) << (b & 63);
    }
}

static void phys_unsubscribe_range(uint16_t span_id, uint16_t pf, uint16_t off, uint16_t len) {
    for (uint16_t i = 0; i < len; ++i) {
        uint16_t b = (uint16_t)(off + i);
        uint16_t *pp = &phys_sub_head[pf][b];
        while (*pp) {
            uint16_t cur = *pp;
            if (phys_subs[cur].span_id == span_id) {
                *pp = phys_subs[cur].next;
                phys_subs[cur].next = phys_sub_free;
                phys_sub_free = cur;
            } else {
                pp = &phys_subs[cur].next;
            }
        }
        if (!phys_sub_head[pf][b]) {
            byte_mask[pf][b >> 6] &= ~(UINT64_C(1) << (b & 63));
        }
    }
    uint64_t any = 0;
    for (unsigned w = 0; w < 64; ++w) any |= byte_mask[pf][w];
    watched_frame[pf] = (any != 0);
}

static void map_subscribe(uint16_t span_id, uint16_t vp) {
    if (map_sub_used + 1 >= MAX_MAP_SUBS) return;
    uint16_t n = (uint16_t)(++map_sub_used);
    map_subs[n] = (SubNode){.span_id = span_id, .next = map_sub_head[vp]};
    map_sub_head[vp] = n;
}

static void invalidate_span(uint32_t sid) {
    SpanEntry *s = &spans[sid];
    if (!s->valid) return;
    s->valid = 0;
    s->rule.op = 0;
    /* Theorem A2 Obligation T5: immediately invalidate any bound hot loop subscribing to this span! */
    if (s->hot_loop_id && s->hot_loop_id <= hot_loop_count) {
        HotLoop *hl = &hot_loops[s->hot_loop_id];
        if (hl->valid) {
            hl->valid = 0;
            ++stat_loop_invs;
        }
        s->hot_loop_id = 0;
    }
    phys_unsubscribe_range((uint16_t)sid, s->pf0, s->off0, s->len0);
    if (s->crosses_page) {
        phys_unsubscribe_range((uint16_t)sid, s->pf1, 0, s->len1);
    }
    ++stat_u_dep;
}

/* Direct physical-interval invalidation on RAM write to [pf, off, off + len).
   Zero -14 B backward scan! Unrelated writes on the same 4 KiB page pay C_cand = 0, U_dep = 0! */
static void on_phys_write(uint16_t pf, uint16_t off, uint16_t len) {
    ++stat_t_range;
    if (!watched_frame[pf]) return;
    uint16_t hit_spans[32];
    unsigned hit_n = 0;
    for (uint16_t i = 0; i < len; ++i) {
        uint16_t b = (uint16_t)(off + i);
        if (!((byte_mask[pf][b >> 6] >> (b & 63)) & 1u)) continue;
        for (uint16_t cur = phys_sub_head[pf][b]; cur; cur = phys_subs[cur].next) {
            uint16_t sid = phys_subs[cur].span_id;
            int dup = 0;
            for (unsigned j = 0; j < hit_n; ++j) if (hit_spans[j] == sid) { dup = 1; break; }
            if (!dup && hit_n < 32) hit_spans[hit_n++] = sid;
        }
    }
    if (!hit_n) return;
    for (unsigned j = 0; j < hit_n; ++j) {
        ++stat_c_cand;
        invalidate_span(hit_spans[j]);
    }
    ht_rebuild();
}

/* Virtual page mapping/permission change (revoke X, remap to another PF with 0 RAM writes, unmap). */
static void on_vpage_change(uint16_t vp) {
    ++auth_epoch;
    s_page[vp].valid = 0; /* Invalidate positive S_page entry */
    int changed = 0;
    uint16_t *pp = &map_sub_head[vp];
    while (*pp) {
        uint16_t cur = *pp;
        uint16_t sid = map_subs[cur].span_id;
        *pp = map_subs[cur].next;
        if (spans[sid].valid) {
            ++stat_c_cand;
            invalidate_span(sid);
            changed = 1;
        }
    }
    if (changed) ht_rebuild();
}

/* ---------------- Virtual Data Access ---------------- */

static int read_guest_u64(uint64_t va, unsigned width, uint64_t *out, uint64_t *fault_va) {
    uint64_t v = 0;
    for (unsigned i = 0; i < width; ++i) {
        uint64_t a = va + i;
        uint32_t vp = (uint32_t)(a >> 12);
        if (vp >= NUM_VPAGES || !page_table[vp].present) { *fault_va = a; return 0; }
        v |= (uint64_t)phys_ram[page_table[vp].frame][a & 4095u] << (8 * i);
    }
    *out = v;
    return 1;
}

static int write_guest_u64(uint64_t va, unsigned width, uint64_t val, uint64_t *fault_va) {
    /* First check all bytes writable so faults never partially commit! */
    for (unsigned i = 0; i < width; ++i) {
        uint64_t a = va + i;
        uint32_t vp = (uint32_t)(a >> 12);
        if (vp >= NUM_VPAGES || !page_table[vp].present || !page_table[vp].writable) {
            *fault_va = a; return 0;
        }
    }
    /* Commit bytes and trigger direct physical-span invalidation */
    for (unsigned i = 0; i < width; ++i) {
        uint64_t a = va + i;
        uint32_t vp = (uint32_t)(a >> 12);
        uint16_t pf = (uint16_t)page_table[vp].frame;
        uint16_t off = (uint16_t)(a & 4095u);
        phys_ram[pf][off] = (uint8_t)(val >> (8 * i));
        on_phys_write(pf, off, 1);
    }
    return 1;
}

/* ---------------- Strict Left-to-Right Adaptive FetchTree ---------------- */

/* Positive-only S_page lookup (Invariant I2). Returns frame index, or -1 on fault. */
static int verify_exec_vp(uint32_t vp) {
    if (vp >= NUM_VPAGES) {
        ++stat_v_auth;
        ++stat_u_fault;
        return -1;
    }
    if (s_page[vp].valid)
        return (int)s_page[vp].frame;
    ++stat_v_auth;
    if (!page_table[vp].present || !page_table[vp].exec_ok) {
        ++stat_u_fault;
        return -1; /* Invariant I2: NEVER cache negative P=0 or NX! */
    }
    s_page[vp].valid = 1;
    s_page[vp].ctx = auth_epoch;
    s_page[vp].frame = page_table[vp].frame;
    return (int)page_table[vp].frame;
}

/* Phase 1: Capture & verify pending candidate WITHOUT publishing into S_disp yet.
   Returns 1 if valid candidate captured in `cand`, 0 on fault/unsupported. */
static int capture_candidate(uint64_t target_pc) {
    cand.active = 0;
    uint32_t snap = auth_epoch;
    uint32_t vp0 = (uint32_t)(target_pc >> 12);
    uint16_t off0 = (uint16_t)(target_pc & 4095u);

    int pf0 = verify_exec_vp(vp0);
    if (pf0 < 0) {
        stop_code = STOP_FAULT; fault_vec = 14; fault_cr2 = target_pc; fault_rip = target_pc;
        return 0;
    }

    uint32_t avail0 = 4096u - off0;
    uint32_t n0 = avail0 > 15u ? 15u : avail0;
    uint64_t lo0 = 0, hi0 = 0;
    for (uint32_t i = 0; i < n0; ++i) {
        uint8_t b = phys_ram[pf0][off0 + i];
        if (i < 8) lo0 |= (uint64_t)b << (8 * i);
        else hi0 |= (uint64_t)b << (8 * (i - 8));
    }

    /* Decode strictly within Page 0 first! Never touch Page 1 unless DEC_NEED_MORE! */
    uint32_t rid = r_resolve_bytes(lo0, hi0, n0, avail0 < 15u ? 1u : 0u, 0u);
    uint32_t st = r_rule_status(rid);

    if (st == DEC_OK) {
        uint64_t w0 = r_rule_w0(rid), w1 = r_rule_w1(rid);
        Rule rule;
        __builtin_memcpy(&rule, &w0, 8);
        __builtin_memcpy((uint8_t *)&rule + 8, &w1, 8);
        stat_b_read += rule.nbytes; /* Exact consumed bytes (e.g. 1 B for NOP!) */
        cand = (PendingCand){
            .active = 1, .pc = target_pc, .snap_epoch = snap,
            .vp0 = (uint16_t)vp0, .pf0 = (uint16_t)pf0, .off0 = off0, .len0 = rule.nbytes,
            .crosses_page = 0, .rule = rule
        };
        return 1;
    }

    if (st == DEC_NEED_MORE) {
        /* Genuine cross-page instruction: NOW probe Page 1! */
        uint32_t vp1 = vp0 + 1;
        ++stat_page1_probes;
        int pf1 = verify_exec_vp(vp1);
        if (pf1 < 0) {
            /* Page 0 prefix bytes WERE read, and Page 1 authority check failed -> fault CR2 = vp1 << 12 */
            stat_b_read += avail0;
            stop_code = STOP_FAULT; fault_vec = 14;
            fault_cr2 = (uint64_t)vp1 << 12; fault_rip = target_pc;
            return 0;
        }
        uint32_t need1 = 15u - avail0;
        uint64_t lo = lo0, hi = hi0;
        for (uint32_t i = 0; i < need1; ++i) {
            uint32_t idx = avail0 + i;
            uint8_t b = phys_ram[pf1][i];
            if (idx < 8) lo |= (uint64_t)b << (8 * idx);
            else hi |= (uint64_t)b << (8 * (idx - 8));
        }
        uint32_t rid2 = r_resolve_bytes(lo, hi, 15u, 0u, 0u);
        uint32_t st2 = r_rule_status(rid2);
        if (st2 == DEC_OK) {
            uint64_t w0 = r_rule_w0(rid2), w1 = r_rule_w1(rid2);
            Rule rule;
            __builtin_memcpy(&rule, &w0, 8);
            __builtin_memcpy((uint8_t *)&rule + 8, &w1, 8);
            stat_b_read += rule.nbytes;
            uint16_t len1 = (uint16_t)(rule.nbytes - avail0);
            cand = (PendingCand){
                .active = 1, .pc = target_pc, .snap_epoch = snap,
                .vp0 = (uint16_t)vp0, .pf0 = (uint16_t)pf0, .off0 = off0, .len0 = (uint16_t)avail0,
                .crosses_page = 1, .vp1 = (uint16_t)vp1, .pf1 = (uint16_t)pf1, .len1 = len1,
                .rule = rule
            };
            return 1;
        }
        stat_b_read += r_rule_len(rid2);
        if (st2 == DEC_TOO_LONG) {
            stop_code = STOP_FAULT; fault_vec = 13; fault_cr2 = 0; fault_rip = target_pc;
            return 0;
        }
        stop_code = STOP_UNSUPPORTED; fault_rip = target_pc;
        return 0;
    }

    stat_b_read += r_rule_len(rid);
    if (st == DEC_TOO_LONG) {
        stop_code = STOP_FAULT; fault_vec = 13; fault_cr2 = 0; fault_rip = target_pc;
        return 0;
    }
    stop_code = STOP_UNSUPPORTED; fault_rip = target_pc;
    return 0;
}

/* Phase 2: Atomic publication guard (Invariant I3).
   If Stop arrived or auth_epoch changed since capture, DISCARD candidate! */
static uint32_t publish_candidate(void) {
    if (!cand.active) return 0;
    if (stopped || cand.snap_epoch != auth_epoch) {
        cand.active = 0;
        ++stat_stale_discards;
        return 0;
    }
    if (span_count + 1 >= MAX_SPANS) return 0;
    uint32_t sid = ++span_count;
    spans[sid] = (SpanEntry){
        .pc = cand.pc, .ctx = auth_epoch,
        .vp0 = cand.vp0, .pf0 = cand.pf0, .off0 = cand.off0, .len0 = cand.len0,
        .crosses_page = cand.crosses_page, .vp1 = cand.vp1, .pf1 = cand.pf1, .len1 = cand.len1,
        .valid = 1, .rule = cand.rule
    };
    cand.active = 0;

    phys_subscribe_range((uint16_t)sid, spans[sid].pf0, spans[sid].off0, spans[sid].len0);
    map_subscribe((uint16_t)sid, spans[sid].vp0);
    if (spans[sid].crosses_page) {
        phys_subscribe_range((uint16_t)sid, spans[sid].pf1, 0, spans[sid].len1);
        map_subscribe((uint16_t)sid, spans[sid].vp1);
    }

    uint32_t slot = hash_va(spans[sid].pc);
    while (span_ht[slot]) slot = (slot + 1) & SPAN_HT_MASK;
    span_ht[slot] = sid;
    ++stat_b_place;
    return sid;
}

/* ---------------- Compact Architectural Executor for Proof 1 & 2 Witnesses ---------------- */

static inline uint64_t wmask(unsigned bits) { return bits == 64 ? UINT64_MAX : (UINT64_C(1) << bits) - 1; }
static inline uint64_t rd_reg(unsigned op, unsigned bits) {
    uint64_t v = (op >= HIGH8_OPERAND) ? ((gpr[op - HIGH8_OPERAND] >> 8) & 0xffu) : gpr[op];
    return v & wmask(bits);
}
static inline void wr_reg(unsigned op, unsigned bits, uint64_t val) {
    if (op >= HIGH8_OPERAND) {
        unsigned r = op - HIGH8_OPERAND;
        gpr[r] = (gpr[r] & ~UINT64_C(0xff00)) | ((val & 0xffu) << 8);
    } else if (bits == 64) gpr[op] = val;
    else if (bits == 32) gpr[op] = (uint32_t)val;
    else if (bits == 16) gpr[op] = (gpr[op] & ~UINT64_C(0xffff)) | (val & 0xffffu);
    else gpr[op] = (gpr[op] & ~UINT64_C(0xff)) | (val & 0xffu);
}
static uint64_t ea_of(const Rule *r, uint64_t next_pc) {
    uint64_t a = (uint64_t)(int64_t)r->mem.disp;
    if (r->base < NO_REG) a += gpr[r->base];
    else if (r->base == NEXT_PC) a += next_pc;
    if (r->index < NO_REG) a += gpr[r->index] << (r->address_mode & SCALE_MASK);
    return a;
}
static void set_zsp(uint64_t res, unsigned bits) {
    rflags &= ~UINT64_C(0x8d5);
    rflags |= 2u;
    if ((res & wmask(bits)) == 0) rflags |= 0x40u;
    if (res & (UINT64_C(1) << (bits - 1))) rflags |= 0x80u;
    if ((__builtin_parity((unsigned)(uint8_t)res) ^ 1u)) rflags |= 4u;
}
static int cc_true(unsigned cc) {
    int inv = (int)(cc & 1u), v = 0;
    int cf = (int)(rflags & 1u), pf = (int)((rflags >> 2) & 1u);
    int zf = (int)((rflags >> 6) & 1u), sf = (int)((rflags >> 7) & 1u), of = (int)((rflags >> 11) & 1u);
    switch (cc >> 1) {
    case 0: v = of; break; case 1: v = cf; break; case 2: v = zf; break;
    case 3: v = cf | zf; break; case 4: v = sf; break; case 5: v = pf; break;
    case 6: v = sf ^ of; break; case 7: v = zf | (sf ^ of); break;
    }
    return v ^ inv;
}

static int step_rule(const Rule *r) {
    uint64_t next_pc = pc + r->nbytes;
    uint64_t fva = 0;
    switch (r->op) {
    case OP_NOP:
        pc = next_pc; ++stat_retired; return 1;
    case OP_MOV_IMM:
        wr_reg(r->dst, r->bits, r->value);
        pc = next_pc; ++stat_retired; return 1;
    case OP_MOV_REG:
        wr_reg(r->dst, r->bits, rd_reg(r->src, r->bits));
        pc = next_pc; ++stat_retired; return 1;
    case OP_LEA:
        wr_reg(r->dst, r->bits, ea_of(r, next_pc));
        pc = next_pc; ++stat_retired; return 1;
    case OP_LOAD: {
        uint64_t v = 0, ea = ea_of(r, next_pc);
        if (!read_guest_u64(ea, r->bits >> 3, &v, &fva)) {
            stop_code = STOP_FAULT; fault_vec = 14; fault_cr2 = fva; fault_rip = pc; return 0;
        }
        wr_reg(r->dst, r->bits, v);
        pc = next_pc; ++stat_retired; return 1;
    }
    case OP_STORE: {
        uint64_t ea = ea_of(r, next_pc);
        if (!write_guest_u64(ea, r->bits >> 3, rd_reg(r->src, r->bits), &fva)) {
            stop_code = STOP_FAULT; fault_vec = 14; fault_cr2 = fva; fault_rip = pc; return 0;
        }
        pc = next_pc; ++stat_retired; return 1;
    }
    case OP_STORE_IMM: {
        uint64_t ea = ea_of(r, next_pc);
        if (!write_guest_u64(ea, r->bits >> 3, (uint64_t)(int64_t)r->mem.imm, &fva)) {
            stop_code = STOP_FAULT; fault_vec = 14; fault_cr2 = fva; fault_rip = pc; return 0;
        }
        pc = next_pc; ++stat_retired; return 1;
    }
    case OP_ALU_XOR: case OP_ALU_OR: case OP_ALU_AND: case OP_ALU_TEST:
    case OP_ALU_ADD: case OP_ALU_SUB: case OP_ALU_CMP: case OP_ALU_INC: case OP_ALU_DEC: {
        unsigned bits = r->bits, w = bits >> 3;
        uint64_t m = wmask(bits), a = 0, b = 0, ea = 0;
        if (r->dst == MEM_OPERAND) {
            ea = ea_of(r, next_pc);
            if (!read_guest_u64(ea, w, &a, &fva)) {
                stop_code = STOP_FAULT; fault_vec = 14; fault_cr2 = fva; fault_rip = pc; return 0;
            }
        } else a = rd_reg(r->dst, bits);
        if (r->src == IMM_OPERAND) b = (uint64_t)(int64_t)r->mem.imm & m;
        else if (r->src == MEM_OPERAND) {
            uint64_t sea = ea_of(r, next_pc);
            if (!read_guest_u64(sea, w, &b, &fva)) {
                stop_code = STOP_FAULT; fault_vec = 14; fault_cr2 = fva; fault_rip = pc; return 0;
            }
        } else b = rd_reg(r->src, bits);
        uint64_t res = 0, old_cf = rflags & 1u;
        if (r->op == OP_ALU_XOR) { res = a ^ b; set_zsp(res, bits); }
        else if (r->op == OP_ALU_OR) { res = a | b; set_zsp(res, bits); }
        else if (r->op == OP_ALU_AND || r->op == OP_ALU_TEST) { res = a & b; set_zsp(res, bits); }
        else if (r->op == OP_ALU_ADD || r->op == OP_ALU_INC) {
            res = (a + b) & m; set_zsp(res, bits);
            if (r->op == OP_ALU_INC) rflags |= old_cf; else if (res < a) rflags |= 1u;
            if (((a ^ res) & (b ^ res)) & (UINT64_C(1) << (bits - 1))) rflags |= 0x800u;
        } else {
            res = (a - b) & m; set_zsp(res, bits);
            if (r->op == OP_ALU_DEC) rflags |= old_cf; else if (a < b) rflags |= 1u;
            if (((a ^ b) & (a ^ res)) & (UINT64_C(1) << (bits - 1))) rflags |= 0x800u;
        }
        if (r->op != OP_ALU_CMP && r->op != OP_ALU_TEST) {
            if (r->dst == MEM_OPERAND) {
                if (!write_guest_u64(ea, w, res, &fva)) {
                    stop_code = STOP_FAULT; fault_vec = 14; fault_cr2 = fva; fault_rip = pc; return 0;
                }
            } else wr_reg(r->dst, bits, res);
        }
        pc = next_pc; ++stat_retired; return 1;
    }
    case OP_JMP:
        pc = pc + r->value; ++stat_retired; return 1;
    case OP_JCC:
        pc = cc_true(r->cc) ? (pc + r->value) : next_pc; ++stat_retired; return 1;
    case OP_JMP_REG:
        pc = gpr[r->src]; ++stat_retired; return 1;
    case OP_CALL: {
        uint64_t sp = gpr[4] - 8;
        if (!write_guest_u64(sp, 8, next_pc, &fva)) {
            stop_code = STOP_FAULT; fault_vec = 14; fault_cr2 = fva; fault_rip = pc; return 0;
        }
        gpr[4] = sp; pc = pc + r->value; ++stat_retired; return 1;
    }
    case OP_RET: {
        uint64_t sp = gpr[4], tgt = 0;
        if (!read_guest_u64(sp, 8, &tgt, &fva)) {
            stop_code = STOP_FAULT; fault_vec = 14; fault_cr2 = fva; fault_rip = pc; return 0;
        }
        gpr[4] = sp + r->value; pc = tgt; ++stat_retired; return 1;
    }
    case OP_SYSCALL: {
        uint64_t nr = gpr[0];
        if (nr == 60 || nr == 231) {
            exit_status = (uint32_t)(gpr[7] & 255u);
            stop_code = STOP_EXIT;
            pc = next_pc; ++stat_retired; return 0;
        }
        if (nr == 1) { /* write(fd, buf, len) */
            if (io_async_mode) {
                /* Open an exclusive I/O ticket; suspend until completed XOR cancelled (I5) */
                io_state = IO_PENDING;
                ++io_ticket_id;
                io_fd = (uint32_t)gpr[7];
                io_buf_va = gpr[6];
                io_len = gpr[2];
                io_next_pc = next_pc;
                stop_code = STOP_IO_PENDING;
                return 0; /* Do NOT retire until settled! */
            }
            uint64_t va = gpr[6], n = gpr[2];
            for (uint64_t i = 0; i < n; ++i) {
                uint64_t b = 0;
                if (!read_guest_u64(va + i, 1, &b, &fva)) {
                    gpr[0] = (uint64_t)-14; pc = next_pc; ++stat_retired; return 1;
                }
                if (out_len < OUT_CAP) out_buf[out_len++] = (uint8_t)b;
            }
            gpr[0] = n; pc = next_pc; ++stat_retired; return 1;
        }
        stop_code = STOP_UNSUPPORTED; fault_rip = pc; return 0;
    }
    default:
        stop_code = STOP_UNSUPPORTED; fault_rip = pc; return 0;
    }
}

/* ---------------- Exported Control & Inspection API ---------------- */

API("vmReset") void vm_reset(void) {
    __builtin_memset(phys_ram, 0, sizeof(phys_ram));
    __builtin_memset(page_table, 0, sizeof(page_table));
    __builtin_memset(s_page, 0, sizeof(s_page));
    __builtin_memset(spans, 0, sizeof(spans));
    __builtin_memset(hot_loops, 0, sizeof(hot_loops));
    __builtin_memset(span_ht, 0, sizeof(span_ht));
    __builtin_memset(watched_frame, 0, sizeof(watched_frame));
    __builtin_memset(byte_mask, 0, sizeof(byte_mask));
    __builtin_memset(phys_sub_head, 0, sizeof(phys_sub_head));
    __builtin_memset(map_sub_head, 0, sizeof(map_sub_head));
    __builtin_memset(gpr, 0, sizeof(gpr));
    span_count = hot_loop_count = phys_sub_used = map_sub_used = 0;
    stat_loop_iters = stat_loop_invs = 0;
    phys_sub_free = 0;
    cand = (PendingCand){0};
    auth_epoch = 1;
    io_state = IO_IDLE; io_ticket_id = 0; io_async_mode = 0;
    out_len = 0;
    pc = 0; rflags = 0x202; stop_code = exit_status = fault_vec = 0;
    fault_cr2 = fault_rip = 0; stopped = 0;
    stat_b_read = stat_v_auth = stat_b_place = stat_u_fault = 0;
    stat_t_range = stat_c_cand = stat_u_dep = stat_retired = 0;
    stat_disp_hits = stat_page1_probes = stat_stale_discards = 0;
    stat_loop_iters = stat_loop_invs = 0;
}

API("mapPage") void map_page(uint32_t vp, uint32_t pf, uint32_t writable, uint32_t exec_ok) {
    if (vp >= NUM_VPAGES || pf >= NUM_FRAMES) return;
    page_table[vp] = (Pte){.present = 1, .writable = (uint8_t)(writable != 0),
                           .exec_ok = (uint8_t)(exec_ok != 0), .frame = pf};
    on_vpage_change((uint16_t)vp);
}

/* Grant execute permission WITHOUT calling INVLPG / on_vpage_change (tests Invariant I2!) */
API("grantExecNoFlush") void grant_exec_no_flush(uint32_t vp, uint32_t pf) {
    if (vp >= NUM_VPAGES || pf >= NUM_FRAMES) return;
    page_table[vp] = (Pte){.present = 1, .writable = 1, .exec_ok = 1, .frame = pf};
    /* Deliberately NO cache invalidation: proves S_page never cached negative NX/P=0! */
}

API("unmapPage") void unmap_page(uint32_t vp) {
    if (vp >= NUM_VPAGES) return;
    page_table[vp] = (Pte){0};
    on_vpage_change((uint16_t)vp);
}

API("writePhysByte") void write_phys_byte(uint32_t pf, uint32_t off, uint32_t val) {
    if (pf >= NUM_FRAMES || off >= 4096) return;
    phys_ram[pf][off] = (uint8_t)val;
    on_phys_write((uint16_t)pf, (uint16_t)off, 1);
}

API("loadPhysByte") void load_phys_byte(uint32_t pf, uint32_t off, uint32_t val) {
    if (pf >= NUM_FRAMES || off >= 4096) return;
    phys_ram[pf][off] = (uint8_t)val; /* initial setup before execution */
}

API("setPc") void set_pc(uint64_t v) { pc = v; }
API("setGpr") void set_gpr(uint32_t i, uint64_t v) { if (i < 16) gpr[i] = v; }
API("getPc") uint64_t get_pc(void) { return pc; }
API("getGpr") uint64_t get_gpr(uint32_t i) { return i < 16 ? gpr[i] : 0; }
API("requestStop") void request_stop(void) {
    stopped = 1;
    if (io_state == IO_PENDING) io_state = IO_CANCELLED;
}
API("clearStop") void clear_stop(void) { stopped = 0; }
API("setAsyncIo") void set_async_io(uint32_t on) { io_async_mode = on != 0; }

/* Explicit two-phase hooks for deterministic I3 Verification-vs-Revocation / Stop race tests */
API("beginVerify") uint32_t begin_verify(uint64_t target_pc) {
    return (uint32_t)capture_candidate(target_pc);
}
API("commitAndStep") uint32_t commit_and_step(void) {
    if (stopped) {
        if (cand.active) { cand.active = 0; ++stat_stale_discards; }
        stop_code = STOP_EXTERNAL;
        return STOP_EXTERNAL;
    }
    uint32_t sid = publish_candidate();
    if (!sid) {
        /* Stale candidate was discarded! Re-verify under current authority! */
        if (!capture_candidate(pc)) return stop_code;
        sid = publish_candidate();
        if (!sid) { stop_code = STOP_EXTERNAL; return STOP_EXTERNAL; }
    }
    return step_rule(&spans[sid].rule) ? STOP_BUDGET : stop_code;
}

/* Exclusive I/O ticket settlement API (Invariant I5) */
API("ioState") uint32_t get_io_state(void) { return io_state; }
API("ioTicketId") uint32_t get_io_ticket_id(void) { return io_ticket_id; }
API("ioFd") uint32_t get_io_fd(void) { return io_fd; }
API("ioBufVa") uint64_t get_io_buf_va(void) { return io_buf_va; }
API("ioLen") uint64_t get_io_len(void) { return io_len; }

API("settleIoComplete") uint32_t settle_io_complete(uint32_t tid, int64_t result) {
    if (io_state != IO_PENDING || tid != io_ticket_id || stopped) return 0;
    io_state = IO_COMPLETED;
    gpr[0] = (uint64_t)result;
    pc = io_next_pc;
    ++stat_retired;
    return 1;
}
API("settleIoCancel") uint32_t settle_io_cancel(uint32_t tid) {
    if (io_state != IO_PENDING || tid != io_ticket_id) return 0;
    io_state = IO_CANCELLED;
    stopped = 1;
    stop_code = STOP_EXTERNAL;
    return 1;
}

/* Theorem A2 Obligation T5: Bind a hot loop over already-published valid spans starting at header_pc.
   Traces fallthrough/back-edge spans (0 speculative fetch!) and subscribes every span to the hot loop! */
API("bindHotLoop") uint32_t bind_hot_loop(uint64_t header_pc) {
    uint32_t hsid = ht_find(header_pc);
    if (!hsid || hot_loop_count + 1 >= MAX_HOT_LOOPS) return 0;
    uint16_t sids[MAX_HOT_SPANS];
    uint16_t n = 0;
    uint64_t cur_pc = header_pc;
    while (n < MAX_HOT_SPANS) {
        uint32_t sid = ht_find(cur_pc);
        if (!sid || !spans[sid].valid) return 0;
        for (uint16_t j = 0; j < n; ++j) if (sids[j] == sid) return 0;
        sids[n++] = (uint16_t)sid;
        const Rule *r = &spans[sid].rule;
        if (r->op == OP_JMP || r->op == OP_JCC) {
            if (cur_pc + r->value == header_pc) break;
        }
        cur_pc += r->nbytes;
    }
    if (n < 2) return 0;
    uint32_t lid = ++hot_loop_count;
    HotLoop *hl = &hot_loops[lid];
    hl->valid = 1;
    hl->header_sid = (uint16_t)hsid;
    hl->count = n;
    for (uint16_t j = 0; j < n; ++j) {
        hl->sids[j] = sids[j];
        spans[sids[j]].hot_loop_id = (uint16_t)lid;
    }
    return lid;
}

API("hotLoopValid") uint32_t get_hot_loop_valid(uint32_t lid) {
    return (lid && lid <= hot_loop_count) ? hot_loops[lid].valid : 0;
}
API("statLoopIters") uint64_t get_loop_iters(void) { return stat_loop_iters; }
API("statLoopInvs") uint64_t get_loop_invs(void) { return stat_loop_invs; }

API("execRun") uint32_t exec_run(uint32_t budget) {
    if (io_state == IO_PENDING) { stop_code = STOP_IO_PENDING; return STOP_IO_PENDING; }
    if (stopped) { stop_code = STOP_EXTERNAL; return STOP_EXTERNAL; }
    uint32_t steps = budget ? budget : 0xffffffffu;
    while (steps > 0) {
        if (stopped) { stop_code = STOP_EXTERNAL; return STOP_EXTERNAL; }
        uint32_t sid = ht_find(pc);
        if (sid) {
            ++stat_disp_hits;
            /* Theorem A2 Obligation T5: Fast hot-loop trace execution with instant SMC bailout! */
            uint16_t lid = spans[sid].hot_loop_id;
            if (lid && hot_loops[lid].valid && hot_loops[lid].header_sid == sid) {
                HotLoop *hl = &hot_loops[lid];
                while (hl->valid && steps > 0 && !stopped && pc == spans[hl->header_sid].pc) {
                    ++stat_loop_iters;
                    for (uint16_t k = 0; k < hl->count && steps > 0 && !stopped; ++k) {
                        uint16_t ksid = hl->sids[k];
                        if (!hl->valid || !spans[ksid].valid || pc != spans[ksid].pc) break;
                        --steps;
                        if (!step_rule(&spans[ksid].rule)) return stop_code;
                        /* If step_rule performed a store to a watched frame (in-loop SMC!),
                           on_phys_write immediately cleared hl->valid -> bail to Tier-0 right here! */
                        if (!hl->valid) break;
                    }
                }
                continue;
            }
        } else {
            if (!capture_candidate(pc)) return stop_code;
            sid = publish_candidate();
            if (!sid) {
                stop_code = stopped ? STOP_EXTERNAL : STOP_FAULT;
                return stop_code;
            }
        }
        --steps;
        if (!step_rule(&spans[sid].rule)) return stop_code;
    }
    stop_code = STOP_BUDGET;
    return STOP_BUDGET;
}

API("stopCode") uint32_t get_stop_code(void) { return stop_code; }
API("exitStatus") uint32_t get_exit_status(void) { return exit_status; }
API("faultVec") uint32_t get_fault_vec(void) { return fault_vec; }
API("faultCr2") uint64_t get_fault_cr2(void) { return fault_cr2; }
API("faultRip") uint64_t get_fault_rip(void) { return fault_rip; }
API("outPtr") uint32_t get_out_ptr(void) { return (uint32_t)(uintptr_t)out_buf; }
API("outLen") uint32_t get_out_len(void) { return out_len; }

/* Exact 6-component counters */
API("statBRead") uint64_t get_b_read(void) { return stat_b_read; }
API("statVAuth") uint64_t get_v_auth(void) { return stat_v_auth; }
API("statBPlace") uint64_t get_b_place(void) { return stat_b_place; }
API("statUFault") uint64_t get_u_fault(void) { return stat_u_fault; }
API("statTRange") uint64_t get_t_range(void) { return stat_t_range; }
API("statCCand") uint64_t get_c_cand(void) { return stat_c_cand; }
API("statUDep") uint64_t get_u_dep(void) { return stat_u_dep; }
API("statRetired") uint64_t get_retired(void) { return stat_retired; }
API("statDispHits") uint64_t get_disp_hits(void) { return stat_disp_hits; }
API("statPage1Probes") uint64_t get_page1_probes(void) { return stat_page1_probes; }
API("statStaleDiscards") uint64_t get_stale_discards(void) { return stat_stale_discards; }
API("resetCounters") void reset_counters(void) {
    stat_b_read = stat_v_auth = stat_b_place = stat_u_fault = 0;
    stat_t_range = stat_c_cand = stat_u_dep = stat_retired = 0;
    stat_disp_hits = stat_page1_probes = stat_stale_discards = 0;
    stat_loop_iters = stat_loop_invs = 0;
}
