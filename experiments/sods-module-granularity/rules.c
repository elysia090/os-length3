#include "proto.h"

/* Layer 1: Content-keyed, placement-independent, authority-free, owner-free
   Shareable Rule Store (S_rule) + Bias-Independent Immutable ELF Store.
   Zero imports; freestanding wasm32. */

#define API(name) __attribute__((export_name(name)))

enum {
    WASM_PAGE = 65536,
    MAX_RULES = 65536,
    RULE_BUCKETS = 131072, /* load <= 0.5 */
    SRC_TRIE_PAGES = 4096  /* up to 16 MiB compact source */
};

typedef struct {
    uint64_t b0, b1;   /* exact fetched bytes (zero-padded beyond len) */
    uint8_t len;       /* 0..15 */
    uint8_t eof_cut;   /* 1 if decode stopped at extent EOF (<15 B) */
    uint8_t mode;      /* 0 = standalone, 1 = mapped */
    uint8_t status;    /* enum DecodeStatus */
    Rule rule;         /* 16-byte PIC Rule */
} RuleEntry;

static RuleEntry rules[MAX_RULES]; /* 1-based; 0 = empty */
static uint32_t rule_buckets[RULE_BUCKETS];
static uint32_t rule_count = 0;

/* Exact work counters owned by Layer 1 */
static uint64_t cnt_b_read = 0;
static uint64_t cnt_d_rule = 0;
static uint64_t cnt_rule_hits = 0;
static uint64_t cnt_src_hits = 0;

/* Dynamic arena above static BSS for immutable ELF bytes & src_cache trie */
static uint32_t arena_base = 0, arena_cursor = 0, arena_limit = 0;

static void arena_init(void) {
    if (!arena_base) {
        arena_base = arena_cursor = arena_limit = __builtin_wasm_memory_size(0) * WASM_PAGE;
    }
}
static uint32_t arena_alloc(uint32_t bytes) {
    arena_init();
    bytes = (bytes + 7u) & ~7u;
    if (arena_cursor + bytes > arena_limit) {
        uint32_t need = ((arena_cursor + bytes - arena_limit) + WASM_PAGE - 1) / WASM_PAGE;
        if (__builtin_wasm_memory_grow(0, need) == (uintptr_t)-1) return 0;
        arena_limit += need * WASM_PAGE;
    }
    uint32_t at = arena_cursor;
    arena_cursor += bytes;
    return at;
}

static uint64_t mask_bytes(uint64_t w, unsigned n) {
    if (n == 0) return 0;
    if (n >= 8) return w;
    return w & ((UINT64_C(1) << (n * 8)) - 1);
}

static uint32_t hash_key(uint64_t b0, uint64_t b1, uint32_t meta) {
    uint64_t h = b0 ^ (b1 * UINT64_C(0x9e3779b97f4a7c15)) ^ ((uint64_t)meta * UINT64_C(0xbf58476d1ce4e5b9));
    h ^= h >> 30;
    h *= UINT64_C(0xbf58476d1ce4e5b9);
    h ^= h >> 27;
    return (uint32_t)h & (RULE_BUCKETS - 1);
}

static uint32_t intern_or_get(uint64_t b0, uint64_t b1, unsigned len, unsigned eof_cut, unsigned mode, DecodeResult dr) {
    b0 = mask_bytes(b0, len);
    b1 = len > 8 ? mask_bytes(b1, len - 8) : 0;
    uint32_t meta = len | (eof_cut << 5) | (mode << 6);
    uint32_t slot = hash_key(b0, b1, meta);
    for (;;) {
        uint32_t id = rule_buckets[slot];
        if (!id) break;
        const RuleEntry *e = &rules[id];
        if (e->b0 == b0 && e->b1 == b1 && e->len == len && e->eof_cut == eof_cut && e->mode == mode) {
            ++cnt_rule_hits;
            return id;
        }
        slot = (slot + 1) & (RULE_BUCKETS - 1);
    }
    if (rule_count + 1 >= MAX_RULES) return 0;
    uint32_t id = ++rule_count;
    rules[id] = (RuleEntry){
        .b0 = b0, .b1 = b1,
        .len = (uint8_t)len, .eof_cut = (uint8_t)eof_cut, .mode = (uint8_t)mode,
        .status = dr.status, .rule = dr.rule
    };
    rule_buckets[slot] = id;
    ++cnt_d_rule;
    return id;
}

/* Decode & intern from raw bytes (used by mutable-RAM / unauthenticated-grant paths).
   Does NOT increment cnt_b_read because caller accounts for its own byte reads. */
API("resolveBytes") uint32_t resolve_bytes(uint64_t lo, uint64_t hi, uint32_t avail, uint32_t eof_possible, uint32_t mode) {
    uint8_t buf[16];
    __builtin_memcpy(buf, &lo, 8);
    __builtin_memcpy(buf + 8, &hi, 8);
    unsigned n = avail > 15 ? 15 : avail;
    DecodeResult dr = x86_decode_pic(buf, n, mode != 0);
    unsigned used = dr.status == DEC_OK ? dr.rule.nbytes : (dr.consumed ? dr.consumed : n);
    unsigned eof_cut = (dr.status == DEC_NEED_MORE) || (eof_possible && dr.status != DEC_OK && used == n);
    return intern_or_get(lo, hi, used, eof_cut, mode, dr);
}

API("ruleWord0") uint64_t rule_word0(uint32_t id) {
    if (!id || id > rule_count) return 0;
    uint64_t w;
    __builtin_memcpy(&w, &rules[id].rule, 8);
    return w;
}
API("ruleWord1") uint64_t rule_word1(uint32_t id) {
    if (!id || id > rule_count) return 0;
    uint64_t w;
    __builtin_memcpy(&w, (const uint8_t *)&rules[id].rule + 8, 8);
    return w;
}
API("ruleStatus") uint32_t rule_status(uint32_t id) {
    return (id && id <= rule_count) ? rules[id].status : DEC_ILLEGAL;
}
API("ruleBytesLen") uint32_t rule_bytes_len(uint32_t id) {
    return (id && id <= rule_count) ? rules[id].len : 0;
}

/* ==========================================================================
   Bias-Independent Immutable ELF Store + Authenticated Source-Offset Cache
   ========================================================================== */

typedef struct {
    RelSegment segs[MAX_LOADS];
    uint32_t seg_count;
    uint32_t src_base;    /* arena pointer to compact ELF bytes */
    uint32_t src_len;
    uint64_t rel_base;    /* lowest PT_LOAD p_vaddr (0-shifted) */
    uint64_t rel_end;     /* highest PT_LOAD end - rel_base */
    uint64_t entry_rel;   /* e_entry - rel_base */
    uint64_t phdr_rel;    /* mapped phdr - rel_base */
    uint16_t phnum;
    uint8_t pie, has_phdr;
    /* Authenticated source-offset -> rule_id cache (bias-independent & owner-independent!) */
    uint32_t *src_pages[SRC_TRIE_PAGES];
} ElfImage;

static ElfImage elf_img;
static DispEntry rel_disp[MAX_DISP + 1];
static uint16_t  rel_ht[DISP_HT_SIZE];
static uint16_t  rel_disp_count = 0;
static uint8_t staging_hdr[64];

static uint64_t rd_le(const uint8_t *p, unsigned w) {
    uint64_t v = 0;
    for (unsigned i = 0; i < w; ++i) v |= (uint64_t)p[i] << (8 * i);
    return v;
}
static int span_ok(uint64_t off, uint64_t n, uint64_t lim) {
    return off <= lim && n <= lim - off;
}

/* Stage full ELF bytes once into owned immutable arena (or compact PT_LOADs).
   Returns arena pointer for host copy, or 0 on error. */
static uint32_t staged_elf_ptr = 0, staged_elf_len = 0;
API("elfAlloc") uint32_t elf_alloc(uint32_t size) {
    if (size < 64 || size > (64 << 20)) return 0;
    staged_elf_ptr = arena_alloc(size);
    staged_elf_len = staged_elf_ptr ? size : 0;
    return staged_elf_ptr;
}

API("elfAdmit") uint32_t elf_admit(void) {
    if (!staged_elf_ptr || staged_elf_len < 64) return 0;
    const uint8_t *raw = (const uint8_t *)(uintptr_t)staged_elf_ptr;
    uint32_t size = staged_elf_len;
    if (rd_le(raw, 4) != 0x464c457f || raw[4] != 2 || raw[5] != 1 || raw[6] != 1 ||
        rd_le(raw + 18, 2) != 62 || rd_le(raw + 20, 4) != 1 || rd_le(raw + 52, 2) != 64 ||
        rd_le(raw + 54, 2) != 56)
        return 0;
    unsigned type = (unsigned)rd_le(raw + 16, 2);
    int pie = (type == 3);
    if (!pie && type != 2) return 0;
    uint64_t phoff = rd_le(raw + 32, 8), phnum = rd_le(raw + 56, 2);
    if (!phnum || phnum == UINT16_MAX || !span_ok(phoff, phnum * 56, size)) return 0;

    elf_img = (ElfImage){0};
    rel_disp_count = 0;
    __builtin_memset(rel_ht, 0, sizeof(rel_ht));
    elf_img.pie = (uint8_t)pie;
    elf_img.phnum = (uint16_t)phnum;
    elf_img.src_base = staged_elf_ptr;
    elf_img.src_len = size;
    const uint8_t *dyn_hdr = 0;
    uint64_t raw_base = UINT64_MAX, raw_end = 0;

    for (unsigned i = 0; i < phnum; ++i) {
        const uint8_t *h = raw + phoff + i * 56;
        uint32_t pt = (uint32_t)rd_le(h, 4), fl = (uint32_t)rd_le(h + 4, 4);
        if (pt == 3 || pt == 7) return 0; /* no PT_INTERP or PT_TLS in standalone profile */
        if (pt == 2) {
            if (!pie || dyn_hdr) return 0;
            dyn_hdr = h;
        }
        if (pt != 1) continue;
        uint64_t off = rd_le(h + 8, 8), va = rd_le(h + 16, 8);
        uint64_t fs = rd_le(h + 32, 8), ms = rd_le(h + 40, 8), align = rd_le(h + 48, 8);
        if ((fs && !span_ok(off, fs, size)) || ms < fs || ms > MAX_IMAGE || !span_ok(va, ms, UINT64_MAX) ||
            (fl & 3) == 3 || (align > 1 && ((align & (align - 1)) || ((off ^ va) & (align - 1)))))
            return 0;
        if (!ms) continue;
        if (elf_img.seg_count == MAX_LOADS) return 0;
        if (elf_img.seg_count && va < raw_end) return 0;
        if (elf_img.seg_count == 0) raw_base = va;
        elf_img.segs[elf_img.seg_count++] = (RelSegment){
            .rel_va = va - raw_base,
            .file_off = (uint32_t)off,
            .filesz = (uint32_t)fs,
            .memsz = (uint32_t)ms,
            .flags = fl,
            .src_off = (uint32_t)off
        };
        raw_end = va + ms;
        if ((fl & 4) && phoff >= off && span_ok(phoff - off, phnum * 56, fs)) {
            elf_img.phdr_rel = (va - raw_base) + (phoff - off);
            elf_img.has_phdr = 1;
        }
    }
    if (!elf_img.seg_count || raw_end - raw_base > MAX_IMAGE) return 0;
    elf_img.rel_base = raw_base;
    elf_img.rel_end = raw_end - raw_base;
    uint64_t raw_entry = rd_le(raw + 24, 8);
    if (raw_entry < raw_base || raw_entry >= raw_end) return 0;
    elf_img.entry_rel = raw_entry - raw_base;

    /* Validate self-relocating static PIE DF_1_PIE, no DT_NEEDED */
    if (pie) {
        if (!dyn_hdr) return 0;
        uint64_t doff = rd_le(dyn_hdr + 8, 8), dva = rd_le(dyn_hdr + 16, 8), dfs = rd_le(dyn_hdr + 32, 8);
        if (!dfs || (dfs % 16) || !span_ok(doff, dfs, size) || rd_le(dyn_hdr + 40, 8) < dfs) return 0;
        (void)dva;
        const uint8_t *tab = raw + doff;
        int is_pie = 0, seen_flags = 0;
        for (uint64_t i = 0; i < dfs; i += 16) {
            uint64_t tag = rd_le(tab + i, 8), val = rd_le(tab + i + 8, 8);
            if (!tag) break;
            if (tag == 1 || tag == 0x7ffffffd || tag == 0x7fffffff) return 0;
            if (tag == 0x6ffffffb) {
                if (seen_flags) return 0;
                seen_flags = 1;
                is_pie = (val & 0x08000000) != 0;
            }
        }
        if (!is_pie) return 0;
    }
    /* Ensure entry is inside an executable segment */
    int found_entry = 0;
    for (unsigned i = 0; i < elf_img.seg_count; ++i) {
        const RelSegment *s = &elf_img.segs[i];
        if ((s->flags & 1) && elf_img.entry_rel >= s->rel_va && elf_img.entry_rel - s->rel_va < s->filesz) {
            found_entry = 1;
            break;
        }
    }
    (void)staging_hdr;
    return found_entry ? 1 : 0;
}

/* Metadata exports for Runner (all bias-independent; Runner applies its chosen loadBias!) */
API("elfIsPie") uint32_t elf_is_pie(void) { return elf_img.pie; }
API("elfSegCount") uint32_t elf_seg_count(void) { return elf_img.seg_count; }
API("elfRelBase") uint64_t elf_rel_base(void) { return elf_img.rel_base; }
API("elfRelEnd") uint64_t elf_rel_end(void) { return elf_img.rel_end; }
API("elfEntryRel") uint64_t elf_entry_rel(void) { return elf_img.entry_rel; }
API("elfHasPhdr") uint32_t elf_has_phdr(void) { return elf_img.has_phdr; }
API("elfPhdrRel") uint64_t elf_phdr_rel(void) { return elf_img.phdr_rel; }
API("elfPhnum") uint32_t elf_phnum(void) { return elf_img.phnum; }
API("elfSegRelVa") uint64_t elf_seg_rel_va(uint32_t i) { return i < elf_img.seg_count ? elf_img.segs[i].rel_va : 0; }
API("elfSegFilesz") uint32_t elf_seg_filesz(uint32_t i) { return i < elf_img.seg_count ? elf_img.segs[i].filesz : 0; }
API("elfSegMemsz") uint32_t elf_seg_memsz(uint32_t i) { return i < elf_img.seg_count ? elf_img.segs[i].memsz : 0; }
API("elfSegFlags") uint32_t elf_seg_flags(uint32_t i) { return i < elf_img.seg_count ? elf_img.segs[i].flags : 0; }
API("elfSegSrcOff") uint32_t elf_seg_src_off(uint32_t i) { return i < elf_img.seg_count ? elf_img.segs[i].src_off : 0; }
API("elfSrcBase") uint32_t elf_src_base(void) { return elf_img.src_base; }
API("elfSrcWord") uint64_t elf_src_word(uint32_t off) {
    const uint8_t *p = (const uint8_t *)(uintptr_t)elf_img.src_base;
    if (off + 8 <= elf_img.src_len) {
        uint64_t w;
        __builtin_memcpy(&w, p + off, 8);
        return w;
    }
    uint64_t w = 0;
    for (unsigned i = 0; i < 8 && off + i < elf_img.src_len; ++i)
        w |= (uint64_t)p[off + i] << (8 * i);
    return w;
}

/* Authenticated source-offset resolution:
   Bias-independent & owner-independent!
   - First visit across ANY process / ANY loadBias: decodes from immutable ELF source,
     charges B_read = exact consumed bytes, interns in S_rule (D_rule += 1 if novel).
   - Subsequent visits (2nd process OR 2nd loadBias): hits src_pages cache with
     B_read = 0 AND D_rule = 0! */
API("resolveElf") uint32_t resolve_elf(uint32_t seg_idx, uint32_t seg_off) {
    if (seg_idx >= elf_img.seg_count) return 0;
    const RelSegment *s = &elf_img.segs[seg_idx];
    if (!(s->flags & 1) || seg_off >= s->filesz) return 0;
    uint32_t src_off = s->src_off + seg_off;
    uint32_t page = src_off >> 12, in_page = src_off & 4095;
    if (page < SRC_TRIE_PAGES && elf_img.src_pages[page]) {
        uint32_t cached = elf_img.src_pages[page][in_page];
        if (cached) {
            ++cnt_src_hits;
            return cached;
        }
    }
    const uint8_t *p = (const uint8_t *)(uintptr_t)(elf_img.src_base + src_off);
    uint32_t avail = s->filesz - seg_off;
    unsigned n = avail > 15 ? 15 : avail;
    DecodeResult dr = x86_decode_pic(p, n, 0);
    unsigned used = dr.status == DEC_OK ? dr.rule.nbytes : (dr.consumed ? dr.consumed : n);
    cnt_b_read += used;
    uint64_t b0 = 0, b1 = 0;
    if (used >= 8) {
        __builtin_memcpy(&b0, p, 8);
        if (used == 15) {
            __builtin_memcpy(&b1, p + 8, 7);
        } else {
            for (unsigned i = 8; i < used; ++i) b1 |= (uint64_t)p[i] << (8 * (i - 8));
        }
    } else {
        for (unsigned i = 0; i < used; ++i) b0 |= (uint64_t)p[i] << (8 * i);
    }
    unsigned eof_cut = (dr.status == DEC_NEED_MORE) || (dr.status != DEC_OK && avail < 15 && used == n);
    uint32_t id = intern_or_get(b0, b1, used, eof_cut, 0, dr);
    if (id && page < SRC_TRIE_PAGES) {
        if (!elf_img.src_pages[page]) {
            uint32_t mem = arena_alloc(4096 * sizeof(uint32_t));
            if (mem) {
                uint32_t *arr = (uint32_t *)(uintptr_t)mem;
                __builtin_memset(arr, 0, 4096 * sizeof(uint32_t));
                elf_img.src_pages[page] = arr;
            }
        }
        if (elf_img.src_pages[page]) elf_img.src_pages[page][in_page] = id;
    }
    return id;
}

/* Fast packed 1.5-call ABI: returns w0 directly (setting bit 7 of nbytes byte
   when w1 == 0 so caller skips lastW1!). When op == 0, upper bits hold DecodeStatus. */
static uint64_t g_last_w1 = 0;
API("resolveElfW0") uint64_t resolve_elf_w0(uint32_t seg_idx, uint32_t seg_off) {
    uint32_t id = resolve_elf(seg_idx, seg_off);
    if (!id || id > rule_count) return (uint64_t)DEC_ILLEGAL << 8;
    const RuleEntry *e = &rules[id];
    if (e->status != DEC_OK) return (uint64_t)e->status << 8;
    uint64_t w0, w1;
    __builtin_memcpy(&w0, &e->rule, 8);
    __builtin_memcpy(&w1, (const uint8_t *)&e->rule + 8, 8);
    if (w1 == 0) {
        w0 |= UINT64_C(0x80) << 8; /* nbytes bit 7 marks w1 == 0 -> 1 cross-instance call total! */
    } else {
        g_last_w1 = w1;
    }
    return w0;
}
API("lastW1") uint64_t last_w1(void) { return g_last_w1; }

/* Theorem C2: Bias-independent, append-only relative dispatch graph for immutable W^X ELF.
   Strictly populated ONLY on reached offsets (never speculatively decoded!).
   Never stores loadBias, absolute PC, page authority, or owner private state. */

static inline uint32_t hash_rel_pc(uint32_t rel_pc) {
    uint32_t h = rel_pc * 2654435761u;
    h ^= h >> 16;
    return h & DISP_HT_MASK;
}

static uint16_t rel_disp_find(uint32_t rel_pc) {
    uint32_t slot = hash_rel_pc(rel_pc);
    for (;;) {
        uint16_t idx = rel_ht[slot];
        if (!idx) return 0;
        if (rel_disp[idx].rel_pc == rel_pc) return idx;
        slot = (slot + 1) & DISP_HT_MASK;
    }
}

/* Resolve (seg_idx, seg_off) -> 1-based index in rel_disp[] (or (status << 16) on error).
   Populates rel_disp[idx] once so subsequent processes / loadBiases reuse it with 0 misses! */
API("resolveRel") uint32_t resolve_rel(uint32_t seg_idx, uint32_t seg_off) {
    if (seg_idx >= elf_img.seg_count) return (uint32_t)DEC_ILLEGAL << 16;
    const RelSegment *s = &elf_img.segs[seg_idx];
    if (!(s->flags & 1) || seg_off >= s->filesz) return (uint32_t)DEC_ILLEGAL << 16;
    uint32_t rel_pc = (uint32_t)s->rel_va + seg_off;

    uint16_t existing = rel_disp_find(rel_pc);
    if (existing) {
        ++cnt_src_hits;
        return existing;
    }

    uint32_t rid = resolve_elf(seg_idx, seg_off);
    if (!rid || rid > rule_count) return (uint32_t)DEC_ILLEGAL << 16;
    const RuleEntry *e = &rules[rid];
    if (e->status != DEC_OK) return (uint32_t)e->status << 16;

    if (rel_disp_count >= MAX_DISP) return (uint32_t)DEC_ILLEGAL << 16;
    uint16_t idx = ++rel_disp_count;
    uint16_t fl = (((rel_pc & 4095u) + e->rule.nbytes) > 4096u) ? RDISP_CROSSES_PAGE : 0u;
    if (e->rule.op == OP_JMP || e->rule.op == OP_JCC || e->rule.op == OP_CALL)
        fl |= RDISP_DIRECT_TGT;
    rel_disp[idx] = (DispEntry){
        .rel_pc = rel_pc, .flags = fl, .prof_id = 0, .rule = e->rule,
        .next_disp = 0, .tgt_disp = 0, .hot_cnt = 0, .jit_slot = 0
    };
    uint32_t slot = hash_rel_pc(rel_pc);
    while (rel_ht[slot]) slot = (slot + 1) & DISP_HT_MASK;
    rel_ht[slot] = idx;
    return idx;
}

/* Fast packed 1.5-call ABI for resolveRel:
   Returns Rule word0 directly with packing bits in byte 1 (nbytes is always 1..15):
     bit 7 (0x80): w1 == 0 (skip lastW1() -> 1 cross-instance call total!)
     bit 6 (0x40): RDISP_CROSSES_PAGE
     bit 5 (0x20): idx != expected_idx OR (flags & RDISP_HAS_PIC_LOOP) -> read lastRelMeta()!
   When op (byte 0) == 0, bits 8..15 hold DecodeStatus. */
static uint32_t g_last_rel_meta = 0;
API("resolveRelW0") uint64_t resolve_rel_w0(uint32_t seg_idx, uint32_t seg_off, uint32_t expected_idx) {
    uint32_t res = resolve_rel(seg_idx, seg_off);
    if ((res >> 16) != 0 || res == 0) return (uint64_t)(res >> 16) << 8;
    uint16_t idx = (uint16_t)res;
    const DispEntry *de = &rel_disp[idx];
    uint64_t w0, w1;
    __builtin_memcpy(&w0, &de->rule, 8);
    __builtin_memcpy(&w1, (const uint8_t *)&de->rule + 8, 8);
    uint64_t pack = 0;
    if (w1 == 0) pack |= 0x80u; else g_last_w1 = w1;
    if (de->flags & RDISP_CROSSES_PAGE) pack |= 0x40u;
    if (idx != expected_idx || (de->flags & RDISP_HAS_PIC_LOOP)) {
        pack |= 0x20u;
        g_last_rel_meta = (uint32_t)idx | ((uint32_t)de->flags << 16);
    }
    return w0 | (pack << 8);
}
API("lastRelMeta") uint32_t last_rel_meta(void) { return g_last_rel_meta; }

/* Record an intra-image bias-independent direct edge (only for fallthrough or direct JMP/JCC/CALL!) */
API("relLinkEdge") void rel_link_edge(uint32_t prev_idx, uint32_t is_tgt, uint32_t cur_idx) {
    if (!prev_idx || prev_idx > rel_disp_count || !cur_idx || cur_idx > rel_disp_count) return;
    if (is_tgt) rel_disp[prev_idx].tgt_disp = (uint16_t)cur_idx;
    else rel_disp[prev_idx].next_disp = (uint16_t)cur_idx;
}

/* Mark that Layer 1 now caches a compiled PIC Tier-1 loop for rel_disp[idx] (Theorem C1 cold->warm!) */
API("relMarkPicLoop") void rel_mark_pic_loop(uint32_t idx) {
    if (idx && idx <= rel_disp_count) rel_disp[idx].flags |= RDISP_HAS_PIC_LOOP;
}

API("relDispPtr") uint32_t rel_disp_ptr(void) { return (uint32_t)(uintptr_t)rel_disp; }
API("relHtPtr")   uint32_t rel_ht_ptr(void)   { return (uint32_t)(uintptr_t)rel_ht; }
API("relDispCount") uint32_t rel_disp_count_fn(void) { return rel_disp_count; }
API("relDispW0") uint64_t rel_disp_w0(uint32_t idx) {
    if (!idx || idx > rel_disp_count) return 0;
    uint64_t w; __builtin_memcpy(&w, &rel_disp[idx].rule, 8); return w;
}
API("relDispW1") uint64_t rel_disp_w1(uint32_t idx) {
    if (!idx || idx > rel_disp_count) return 0;
    uint64_t w; __builtin_memcpy(&w, (const uint8_t *)&rel_disp[idx].rule + 8, 8); return w;
}
API("relDispFlags") uint32_t rel_disp_flags(uint32_t idx) {
    return (idx && idx <= rel_disp_count) ? rel_disp[idx].flags : 0;
}

API("statsBRead") uint64_t stats_b_read(void) { return cnt_b_read; }
API("statsDRule") uint64_t stats_d_rule(void) { return cnt_d_rule; }
API("statsRuleHits") uint64_t stats_rule_hits(void) { return cnt_rule_hits; }
API("statsSrcHits") uint64_t stats_src_hits(void) { return cnt_src_hits; }
API("statsRuleCount") uint32_t stats_rule_count(void) { return rule_count; }
