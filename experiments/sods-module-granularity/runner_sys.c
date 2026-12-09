#include "runner.h"

/* Process memory, stack/auxv construction, heap/anonymous mmap arenas,
   immutable guest namespace, descriptors, and standalone Linux syscalls.
   All private to THIS Runner Wasm instance (zero shared mutable state!). */

enum { WASM_PAGE = 65536 };

CpuState cpu;
GuestSeg g_segs[MAX_LOADS];
uint32_t g_seg_count = 0;
uint64_t g_base = 0, g_end = 0, g_entry = 0, g_phdr = 0, g_bias = 0;
uint16_t g_phnum = 0;
uint8_t g_has_phdr = 0;
uint32_t g_stack_phys = 0;
DtlbEntry dtlb[DTLB_SIZE];

uint64_t stat_retired = 0;
uint64_t stat_disp_hits = 0;
uint64_t stat_disp_misses = 0;
uint64_t stat_v_auth = 0;
uint64_t stat_b_place = 0;
uint64_t stat_u_fault = 0;
uint64_t stat_syscalls = 0;
uint64_t stat_jit_compiles = 0;
uint64_t stat_jit_entries = 0;

/* Linear memory allocator */
static uint32_t mem_cursor = 0, mem_limit = 0;

uint32_t runner_alloc(uint32_t bytes) {
    if (!mem_limit) {
        mem_cursor = mem_limit = __builtin_wasm_memory_size(0) * WASM_PAGE;
    }
    bytes = (bytes + 15u) & ~15u;
    if (mem_cursor + bytes > mem_limit) {
        uint32_t need = ((mem_cursor + bytes - mem_limit) + WASM_PAGE - 1) / WASM_PAGE;
        if (__builtin_wasm_memory_grow(0, need) == (uintptr_t)-1) return 0;
        mem_limit += need * WASM_PAGE;
    }
    uint32_t p = mem_cursor;
    mem_cursor += bytes;
    return p;
}

void dtlb_flush(void) {
    for (unsigned i = 0; i < DTLB_SIZE; ++i) {
        dtlb[i].r_tag = 0;
        dtlb[i].w_tag = 0;
    }
}

/* Dynamic arenas: private program break + anonymous RW arena */
static uint64_t g_heap_base, g_heap_limit, g_heap_brk, g_heap_mapped;
static uint64_t g_guard_lo, g_guard_hi;
static uint32_t g_heap_phys, g_heap_cap;

static uint64_t g_anon_base, g_anon_mapped;
static uint32_t g_anon_phys, g_anon_cap;
static uint64_t g_anon_holes[64]; /* 1 bit per 4 KiB page in 16 MiB anon arena (1 = unmapped hole) */

static uint32_t ensure_arena(uint32_t *phys, uint32_t *cap, uint32_t need_bytes) {
    if (need_bytes <= *cap) return 1;
    uint32_t new_cap = *cap ? *cap * 2 : WASM_PAGE;
    while (new_cap < need_bytes) new_cap *= 2;
    if (new_cap > MAX_ARENA) new_cap = MAX_ARENA;
    if (new_cap < need_bytes) return 0;
    /* Extend in place if at tail of arena! */
    if (*phys && *phys + *cap == mem_cursor) {
        uint32_t extra = new_cap - *cap;
        if (!runner_alloc(extra)) return 0;
        *cap = new_cap;
        return 1;
    }
    uint32_t np = runner_alloc(new_cap);
    if (!np) return 0;
    if (*phys && *cap) {
        __builtin_memcpy((void *)(uintptr_t)np, (const void *)(uintptr_t)*phys, *cap);
    }
    *phys = np;
    *cap = new_cap;
    dtlb_flush();
    return 1;
}

static inline int anon_page_present(uint32_t pg) {
    return (g_anon_holes[pg >> 6] & (UINT64_C(1) << (pg & 63))) == 0;
}

/* Checked translation for [va, va + len) within a single permitted region.
   Populates DTLB for 4 KiB page fast path! */
uint32_t guest_translate(uint64_t va, uint64_t len, unsigned perm) {
    if (!len || va > UINT64_MAX - len) return UINT32_MAX;
    uint64_t end = va + len;

    /* 1. Stack (RW) */
    if (va >= STACK_VA && end <= STACK_VA + STACK_BYTES) {
        if ((perm & 6) != perm) return UINT32_MAX;
        uint32_t off = g_stack_phys + (uint32_t)(va - STACK_VA);
        uint64_t pg = va >> 12;
        DtlbEntry *e = &dtlb[pg & DTLB_MASK];
        e->r_tag = pg + 1; e->w_tag = pg + 1;
        e->phys = g_stack_phys + (uint32_t)((pg << 12) - STACK_VA);
        return off;
    }

    /* 2. ELF PT_LOAD segments (sorted by va) */
    if (va >= g_base && va < g_end) {
        unsigned lo = 0, hi = g_seg_count;
        while (lo < hi) {
            unsigned mid = (lo + hi) >> 1;
            if (g_segs[mid].va <= va) lo = mid + 1; else hi = mid;
        }
        if (lo) {
            const GuestSeg *s = &g_segs[lo - 1];
            if (end <= s->va + s->memsz && (s->flags & perm) == perm) {
                uint32_t off = s->phys + (uint32_t)(va - s->va);
                uint64_t pg = va >> 12, pstart = pg << 12;
                if (pstart >= s->va && pstart + 4096 <= s->va + s->memsz) {
                    DtlbEntry *e = &dtlb[pg & DTLB_MASK];
                    e->r_tag = (s->flags & 4) ? pg + 1 : 0;
                    e->w_tag = (s->flags & 2) ? pg + 1 : 0;
                    e->phys = s->phys + (uint32_t)(pstart - s->va);
                }
                return off;
            }
        }
        return UINT32_MAX;
    }

    /* 3. Program break heap (RW, split around optional PROT_NONE guard) */
    if (va >= g_heap_base && end <= g_heap_mapped) {
        if ((perm & 6) != perm) return UINT32_MAX;
        if (g_guard_lo < g_guard_hi && !(end <= g_guard_lo || va >= g_guard_hi))
            return UINT32_MAX;
        uint32_t off = g_heap_phys + (uint32_t)(va - g_heap_base);
        uint64_t pg = va >> 12, pstart = pg << 12;
        if (pstart >= g_heap_base && pstart + 4096 <= g_heap_mapped &&
            !(g_guard_lo < g_guard_hi && !(pstart + 4096 <= g_guard_lo || pstart >= g_guard_hi))) {
            DtlbEntry *e = &dtlb[pg & DTLB_MASK];
            e->r_tag = pg + 1; e->w_tag = pg + 1;
            e->phys = g_heap_phys + (uint32_t)(pstart - g_heap_base);
        }
        return off;
    }

    /* 4. Anonymous RW mmap arena (with per-page hole bitmap) */
    if (va >= g_anon_base && end <= g_anon_mapped) {
        if ((perm & 6) != perm) return UINT32_MAX;
        uint32_t p0 = (uint32_t)((va - g_anon_base) >> 12);
        uint32_t p1 = (uint32_t)((end - 1 - g_anon_base) >> 12);
        for (uint32_t p = p0; p <= p1; ++p) {
            if (!anon_page_present(p)) return UINT32_MAX;
        }
        uint32_t off = g_anon_phys + (uint32_t)(va - g_anon_base);
        if (p0 == p1) {
            uint64_t pg = va >> 12;
            DtlbEntry *e = &dtlb[pg & DTLB_MASK];
            e->r_tag = pg + 1; e->w_tag = pg + 1;
            e->phys = g_anon_phys + (p0 << 12);
        }
        return off;
    }

    return UINT32_MAX;
}

int guest_read_bytes(uint64_t va, void *dst, uint32_t n) {
    uint32_t off = guest_translate(va, n, 4);
    if (off == UINT32_MAX) return 0;
    __builtin_memcpy(dst, (const void *)(uintptr_t)off, n);
    return 1;
}

int guest_write_bytes(uint64_t va, const void *src, uint32_t n) {
    uint32_t off = guest_translate(va, n, 2);
    if (off == UINT32_MAX) return 0;
    __builtin_memcpy((void *)(uintptr_t)off, src, n);
    return 1;
}

/* Compute maximal contiguous permitted physical span from `va` in direction `backwards` for REP */
uint32_t guest_span(uint64_t va, uint32_t elem_w, int backwards, unsigned perm, uint32_t *out_bytes) {
    uint32_t off = guest_translate(va, elem_w, perm);
    if (off == UINT32_MAX) { *out_bytes = 0; return UINT32_MAX; }
    uint64_t lo = 0, hi = 0;
    if (va >= STACK_VA && va < STACK_VA + STACK_BYTES) {
        lo = STACK_VA; hi = STACK_VA + STACK_BYTES;
    } else if (va >= g_base && va < g_end) {
        unsigned l = 0, r = g_seg_count;
        while (l < r) { unsigned m = (l + r) >> 1; if (g_segs[m].va <= va) l = m + 1; else r = m; }
        const GuestSeg *s = &g_segs[l - 1];
        lo = s->va; hi = s->va + s->memsz;
    } else if (va >= g_heap_base && va < g_heap_mapped) {
        if (g_guard_lo < g_guard_hi) {
            if (va < g_guard_lo) { lo = g_heap_base; hi = g_guard_lo; }
            else { lo = g_guard_hi; hi = g_heap_mapped; }
        } else { lo = g_heap_base; hi = g_heap_mapped; }
    } else if (va >= g_anon_base && va < g_anon_mapped) {
        uint32_t pg = (uint32_t)((va - g_anon_base) >> 12);
        uint32_t total_pg = (uint32_t)((g_anon_mapped - g_anon_base) >> 12);
        if (!backwards) {
            uint32_t p = pg;
            while (p < total_pg && anon_page_present(p)) ++p;
            lo = g_anon_base + ((uint64_t)pg << 12);
            hi = g_anon_base + ((uint64_t)p << 12);
        } else {
            uint32_t p = pg;
            while (p > 0 && anon_page_present(p - 1)) --p;
            lo = g_anon_base + ((uint64_t)p << 12);
            hi = g_anon_base + ((uint64_t)(pg + 1) << 12);
        }
    }
    if (!backwards) {
        uint64_t avail = hi - va;
        *out_bytes = avail > (1u << 24) ? (1u << 24) : (uint32_t)avail;
    } else {
        uint64_t avail = (va + elem_w) - lo;
        *out_bytes = avail > (1u << 24) ? (1u << 24) : (uint32_t)avail;
    }
    return off;
}

/* ==========================================================================
   Standalone Immutable Namespace & Guest Descriptors
   ========================================================================== */

enum { NS_MAX_NODES = 16, NS_MAX_NAMES = 512, NS_MAX_DATA = 16384 };
enum { NS_DIR = 1, NS_TTY = 2, NS_FILE = 3, NS_META = 4 };

typedef struct {
    uint8_t parent, kind, namelen, closed, subdirs;
    uint16_t name_off, mode;
    uint32_t uid, gid, data_off, size;
} NsNode;

static NsNode ns_nodes[NS_MAX_NODES + 1];
static uint8_t ns_names[NS_MAX_NAMES];
static uint8_t ns_data[NS_MAX_DATA];
static uint8_t ns_path_scratch[256];
static uint32_t ns_count = 0, ns_names_end = 0, ns_data_end = 0;

static int bytes_eq(const uint8_t *a, const uint8_t *b, unsigned n) {
    for (unsigned i = 0; i < n; ++i) if (a[i] != b[i]) return 0;
    return 1;
}
static unsigned ns_child(unsigned parent, const uint8_t *s, unsigned n) {
    for (unsigned i = 2; i <= ns_count; ++i)
        if (ns_nodes[i].parent == parent && ns_nodes[i].namelen == n &&
            bytes_eq(ns_names + ns_nodes[i].name_off, s, n))
            return i;
    return 0;
}
static int ns_add_raw(unsigned parent, const uint8_t *s, unsigned n, unsigned kind,
                      unsigned mode, uint32_t uid, uint32_t gid, uint32_t size, unsigned closed) {
    if (!n || n > 255 || n > NS_MAX_NAMES - ns_names_end || ns_count >= NS_MAX_NODES) return 0;
    if (kind == NS_FILE && size > NS_MAX_DATA - ns_data_end) return 0;
    if ((n <= 2 && s[0] == '.' && (n == 1 || s[1] == '.')) || ns_child(parent, s, n)) return 0;
    NsNode *v = &ns_nodes[++ns_count];
    *v = (NsNode){
        .parent = (uint8_t)parent, .kind = (uint8_t)kind, .namelen = (uint8_t)n,
        .closed = (uint8_t)closed, .name_off = (uint16_t)ns_names_end, .mode = (uint16_t)mode,
        .uid = uid, .gid = gid, .data_off = ns_data_end, .size = size
    };
    for (unsigned i = 0; i < n; ++i) ns_names[ns_names_end++] = s[i];
    if (kind == NS_DIR) ++ns_nodes[parent].subdirs;
    if (kind == NS_FILE) ns_data_end += size;
    return 1;
}

static void ns_init_default(void) {
    ns_count = 1; ns_names_end = 0; ns_data_end = 0;
    ns_nodes[1] = (NsNode){.parent = 1, .kind = NS_DIR, .mode = 0755};
    (void)ns_add_raw(1, (const uint8_t *)"dev", 3, NS_DIR, 0755, 0, 0, 0, 0);
    (void)ns_add_raw(2, (const uint8_t *)"tty", 3, NS_TTY, 0666, 0, 0, 0, 0);
}

API("nsPathBuf") uint32_t ns_path_buf(void) { return (uint32_t)(uintptr_t)ns_path_scratch; }
API("nsPayloadBuf") uint32_t ns_payload_buf(uint32_t n) {
    return n <= NS_MAX_DATA - ns_data_end ? (uint32_t)(uintptr_t)(ns_data + ns_data_end) : 0;
}
API("nsAdd") uint32_t ns_add(uint32_t n, uint32_t kind, uint32_t size, uint32_t mode,
                             uint32_t uid, uint32_t gid, uint32_t closed) {
    if (!ns_count) ns_init_default();
    if (n < 2 || n > sizeof(ns_path_scratch) || ns_path_scratch[0] != '/') return 0;
    if ((kind != NS_DIR && kind != NS_FILE && kind != NS_META) || (kind == NS_DIR && size)) return 0;
    if ((closed && kind != NS_DIR) || closed > 1 || mode > 0777) return 0;
    unsigned from = 1, parent = 1;
    for (unsigned i = 1; i <= n; ++i) {
        if (i < n && !ns_path_scratch[i]) return 0;
        if (i < n && ns_path_scratch[i] != '/') continue;
        if (i == from) return 0;
        if (i == n) return (uint32_t)ns_add_raw(parent, ns_path_scratch + from, i - from, kind, mode, uid, gid, size, closed);
        parent = ns_child(parent, ns_path_scratch + from, i - from);
        if (!parent || ns_nodes[parent].kind != NS_DIR) return 0;
        from = i + 1;
    }
    return 0;
}

/* Open file descriptions & 64-slot fd table */
enum { FD_IN = 1, FD_OUT = 2, FD_ERR = 3, FD_OBJ_MASK = 127, FD_CLOEXEC = 128 };
typedef struct { uint32_t node, refs, offset, flags; } Ofd;
static uint64_t fd_bitmap = 7;
static uint8_t fd_slots[FD_COUNT] = {FD_IN, FD_OUT, FD_ERR};
static uint64_t ofd_bitmap = 0;
static Ofd ofd_table[FD_COUNT];

static uint64_t g_clear_tid = 0;
static uint64_t g_sigmask = 0;
static uint8_t g_sigactions[SIGNAL_COUNT][32];

static unsigned ns_perms(const NsNode *v) {
    unsigned shift = v->uid == GUEST_PRINCIPAL ? 6 : v->gid == GUEST_PRINCIPAL ? 3 : 0;
    return (v->mode >> shift) & 7u;
}

static void fill_stat(uint8_t out[144], unsigned node_id) {
    const NsNode *v = &ns_nodes[node_id];
    __builtin_memset(out, 0, 144);
    uint64_t dev = 1, ino = node_id;
    uint64_t nlink = v->kind == NS_DIR ? 2u + v->subdirs : 1u;
    uint32_t mode = v->mode | (v->kind == NS_DIR ? 0040000u : v->kind == NS_TTY ? 0020000u : 0100000u);
    uint64_t rdev = v->kind == NS_TTY ? (5u << 8) : 0;
    uint64_t sz = v->size, blksz = 4096, blocks = (sz + 511) / 512;
    __builtin_memcpy(out + 0, &dev, 8);
    __builtin_memcpy(out + 8, &ino, 8);
    __builtin_memcpy(out + 16, &nlink, 8);
    __builtin_memcpy(out + 24, &mode, 4);
    __builtin_memcpy(out + 28, &v->uid, 4);
    __builtin_memcpy(out + 32, &v->gid, 4);
    __builtin_memcpy(out + 40, &rdev, 8);
    __builtin_memcpy(out + 48, &sz, 8);
    __builtin_memcpy(out + 56, &blksz, 8);
    __builtin_memcpy(out + 64, &blocks, 8);
}

/* Returns >0 node_id, <0 negative Linux errno, or 0 for unsupported/partial-dir unknown */
static int resolve_guest_path(uint64_t va, int check_dirfd, int32_t dirfd) {
    uint8_t buf[4096];
    unsigned len = 0;
    for (;;) {
        if (len == 4096) return -36; /* ENAMETOOLONG */
        uint64_t b = 0;
        if (!fast_read_u64(va + len, 1, &b)) return -14; /* EFAULT */
        buf[len++] = (uint8_t)b;
        if (b == 0) break;
    }
    if (len == 1) return -2; /* ENOENT on "" */
    if (check_dirfd && buf[0] != '/' && dirfd != -100) {
        if ((uint32_t)dirfd >= FD_COUNT || !fd_slots[dirfd]) return -9;
        return -20; /* ENOTDIR */
    }
    unsigned node = 1; /* root/cwd */
    unsigned pos = 0;
    while (pos < len - 1) {
        while (pos < len - 1 && buf[pos] == '/') ++pos;
        if (pos >= len - 1) break;
        if (ns_nodes[node].kind != NS_DIR) return -20;
        if (!(ns_perms(&ns_nodes[node]) & 1)) return -13; /* EACCES */
        unsigned start = pos;
        while (pos < len - 1 && buf[pos] != '/') ++pos;
        unsigned clen = pos - start;
        if (clen > 255) return -36;
        unsigned next = 0;
        if (clen == 1 && buf[start] == '.') next = node;
        else if (clen == 2 && buf[start] == '.' && buf[start + 1] == '.') next = ns_nodes[node].parent;
        else next = ns_child(node, buf + start, clen);
        if (!next) return ns_nodes[node].closed ? -2 : 0; /* ENOENT if complete, else unsupported */
        node = next;
    }
    return (int)node;
}

static int copy_out_prefix(uint64_t va, const void *src, uint32_t n) {
    uint32_t off = guest_translate(va, n, 2);
    if (off != UINT32_MAX) {
        __builtin_memcpy((void *)(uintptr_t)off, src, n);
        return 1;
    }
    const uint8_t *p = (const uint8_t *)src;
    for (uint32_t i = 0; i < n; ++i) {
        if (!fast_write_u64(va + i, 1, p[i])) return 0;
    }
    return 1;
}

static void drop_fd_ref(uint8_t entry) {
    unsigned obj = entry & FD_OBJ_MASK;
    if (obj >= 4) {
        unsigned slot = obj - 4;
        if (--ofd_table[slot].refs == 0) ofd_bitmap &= ~(UINT64_C(1) << slot);
    }
}

/* ==========================================================================
   Process Launch & Stack Initialization (Bias-Parameterized!)
   ========================================================================== */

static uint32_t input_lengths[MAX_STRINGS];
static uint32_t input_str_phys = 0;

API("initProcess") uint32_t init_process(uint64_t bias, uint32_t explicit_bias) {
    if (cpu.launched) return 0;
    if (!ns_count) ns_init_default();
    int pie = (int)r_elf_is_pie();
    if (!pie && explicit_bias && bias) return 0;
    uint64_t use_bias = pie ? (explicit_bias ? bias : UINT64_C(0x555500000000)) : 0;
    if (pie && (use_bias < 65536 || use_bias >= TASK_END || (use_bias & 4095))) return 0;

    uint64_t rel_base = r_elf_rel_base(), rel_end = r_elf_rel_end();
    g_bias = use_bias;
    g_base = use_bias + rel_base;
    g_end = g_base + rel_end;
    if (g_end > TASK_END || (g_base < STACK_VA + STACK_BYTES && STACK_VA < g_end)) return 0;
    g_entry = g_base + r_elf_entry_rel();
    g_has_phdr = (uint8_t)r_elf_has_phdr();
    g_phdr = g_base + r_elf_phdr_rel();
    g_phnum = (uint16_t)r_elf_phnum();
    g_seg_count = r_elf_seg_count();

    uint32_t img_size = (uint32_t)rel_end;
    uint32_t img_phys = runner_alloc((img_size + 65535u) & ~65535u);
    if (!img_phys) return 0;
    for (unsigned i = 0; i < g_seg_count; ++i) {
        uint64_t rva = r_elf_seg_rel_va(i);
        uint32_t fsz = r_elf_seg_filesz(i), msz = r_elf_seg_memsz(i);
        uint32_t fl = r_elf_seg_flags(i);
        uint32_t dphys = img_phys + (uint32_t)rva;
        g_segs[i] = (GuestSeg){.va = g_base + rva, .filesz = fsz, .memsz = msz, .flags = fl, .phys = dphys};
    }

    g_stack_phys = runner_alloc(STACK_BYTES);
    if (!g_stack_phys) return 0;

    g_heap_base = (g_end + 4095) & ~UINT64_C(4095);
    uint64_t ceiling = g_end <= STACK_VA ? STACK_VA : TASK_END;
    g_heap_limit = (ceiling - g_heap_base < MAX_ARENA) ? ceiling : g_heap_base + MAX_ARENA;
    g_heap_brk = g_heap_mapped = g_guard_lo = g_guard_hi = g_heap_base;
    g_heap_phys = g_heap_cap = 0;

    const uint64_t upper = STACK_VA - 4096 - MAX_ARENA;
    g_anon_base = (g_heap_limit <= upper || g_base >= STACK_VA) ? upper : UINT64_C(0x100000000);
    g_anon_mapped = g_anon_base;
    g_anon_phys = g_anon_cap = 0;
    for (unsigned i = 0; i < 64; ++i) g_anon_holes[i] = 0;

    dtlb_flush();
    return 1;
}

API("segPhys") uint32_t seg_phys(uint32_t i) { return i < g_seg_count ? g_segs[i].phys : 0; }
API("lengthsPtr") uint32_t lengths_ptr(void) { return (uint32_t)(uintptr_t)input_lengths; }
API("stringsPtr") uint32_t strings_ptr(uint32_t total) {
    if (total > MAX_STRING_BYTES || !g_stack_phys) return 0;
    input_str_phys = g_stack_phys + STACK_BYTES - RANDOM_BYTES - total;
    return input_str_phys;
}

API("setupEntry") uint32_t setup_entry(uint32_t argc, uint32_t envc, uint32_t str_bytes,
                                       uint64_t rand_lo, uint64_t rand_hi) {
    if (cpu.launched || !g_stack_phys || !argc || argc > MAX_STRINGS || envc > MAX_STRINGS ||
        argc + envc > MAX_STRINGS || str_bytes > MAX_STRING_BYTES)
        return 0;
    cpu.launched = 1;
    uint32_t count = argc + envc;
    uint32_t random_phys = g_stack_phys + STACK_BYTES - RANDOM_BYTES;
    uint32_t str_phys = random_phys - str_bytes;
    __builtin_memcpy((void *)(uintptr_t)random_phys, &rand_lo, 8);
    __builtin_memcpy((void *)(uintptr_t)(random_phys + 8), &rand_hi, 8);

    unsigned pairs = (g_has_phdr ? 7u : 4u) + 4u;
    uint32_t sp_phys = (str_phys - (3u + count + 2u * pairs) * 8u) & ~15u;
    uint64_t *frame = (uint64_t *)(uintptr_t)sp_phys;
    unsigned idx = 0;
    frame[idx++] = argc;
    uint32_t cur = str_phys;
    for (uint32_t i = 0; i < count; ++i) {
        if (i == argc) frame[idx++] = 0;
        uint32_t len = input_lengths[i];
        if (len >= random_phys - cur) return 0;
        frame[idx++] = STACK_VA + (cur - g_stack_phys);
        *((uint8_t *)(uintptr_t)(cur + len)) = 0;
        cur += len + 1;
    }
    if (cur != random_phys) return 0;
    if (argc == count) frame[idx++] = 0;
    frame[idx++] = 0;

    if (g_has_phdr) {
        frame[idx++] = 3; frame[idx++] = g_phdr;
        frame[idx++] = 4; frame[idx++] = 56;
        frame[idx++] = 5; frame[idx++] = g_phnum;
    }
    frame[idx++] = 6; frame[idx++] = 4096;
    frame[idx++] = 9; frame[idx++] = g_entry;
    for (unsigned tag = 11; tag <= 14; ++tag) { frame[idx++] = tag; frame[idx++] = GUEST_PRINCIPAL; }
    frame[idx++] = 25; frame[idx++] = STACK_VA + STACK_BYTES - RANDOM_BYTES;
    frame[idx++] = 0; frame[idx++] = 0;

    cpu.pc = g_entry;
    cpu.gpr[4] = STACK_VA + (sp_phys - g_stack_phys); /* RSP */
    cpu.rflags = 0x202;
    cpu.fl_op = FL_NONE;
    cpu.cur_ctx = 1;
    cpu.cur_disp = 0;
    return 1;
}

/* ==========================================================================
   Standalone Linux x86-64 Syscall Dispatcher (returns 1 to continue, 0 to stop)
   ========================================================================== */

int handle_syscall(uint64_t next_pc) {
    ++stat_syscalls;
    cpu.gpr[1] = next_pc; /* RCX = return PC */
    cpu.gpr[11] = cpu.rflags; /* R11 = RFLAGS (caller materialized before calling) */
    uint64_t nr = cpu.gpr[0];
    uint64_t a0 = cpu.gpr[7], a1 = cpu.gpr[6], a2 = cpu.gpr[2];
    uint64_t a3 = cpu.gpr[10], a4 = cpu.gpr[8], a5 = cpu.gpr[9];

    switch (nr) {
    case 60: /* exit */
    case 231: /* exit_group */
        g_clear_tid = 0;
        cpu.stop_code = STOP_EXIT;
        cpu.exit_status = (uint32_t)(a0 & 255);
        return 0;

    case 1: { /* write */
        uint32_t fd = (uint32_t)a0;
        if (fd >= FD_COUNT || !fd_slots[fd]) { cpu.gpr[0] = (uint64_t)-9; return 1; }
        unsigned obj = fd_slots[fd] & FD_OBJ_MASK;
        if (obj != FD_OUT && obj != FD_ERR) { cpu.gpr[0] = (uint64_t)-9; return 1; }
        if (!a2) { cpu.gpr[0] = 0; return 1; }
        uint32_t off = guest_translate(a1, a2, 4);
        if (off == UINT32_MAX) { cpu.gpr[0] = (uint64_t)-14; return 1; }
        int32_t res = host_write(obj == FD_OUT ? 1u : 2u, off, (uint32_t)a2);
        cpu.gpr[0] = (uint64_t)(int64_t)res;
        return 1;
    }

    case 20: { /* writev */
        uint32_t fd = (uint32_t)a0;
        int32_t vlen = (int32_t)a2;
        if (fd >= FD_COUNT || !fd_slots[fd]) { cpu.gpr[0] = (uint64_t)-9; return 1; }
        unsigned obj = fd_slots[fd] & FD_OBJ_MASK;
        if (obj != FD_OUT && obj != FD_ERR) { cpu.gpr[0] = (uint64_t)-9; return 1; }
        if (vlen < 0 || vlen > IOV_LIMIT) { cpu.gpr[0] = (uint64_t)-22; return 1; }
        if (!vlen) { cpu.gpr[0] = 0; return 1; }
        static uint64_t iov[IOV_LIMIT][2];
        static uint8_t pipe_buf[PIPE_CHUNK];
        uint64_t total_req = 0;
        for (int32_t i = 0; i < vlen; ++i) {
            if (!guest_read_bytes(a1 + (uint64_t)i * 16, iov[i], 16)) { cpu.gpr[0] = (uint64_t)-14; return 1; }
            if ((int64_t)iov[i][1] < 0) { cpu.gpr[0] = (uint64_t)-22; return 1; }
            if (iov[i][1] > 0x7ffff000u - total_req) iov[i][1] = 0x7ffff000u - total_req;
            total_req += iov[i][1];
        }
        uint32_t chan = obj == FD_OUT ? 1u : 2u;
        uint64_t written = 0;
        uint32_t buf_used = 0;
        for (int32_t i = 0; i < vlen; ++i) {
            uint64_t ptr = iov[i][0], rem = iov[i][1];
            while (rem) {
                uint32_t take = rem > PIPE_CHUNK - buf_used ? PIPE_CHUNK - buf_used : (uint32_t)rem;
                if (!buf_used && rem <= PIPE_CHUNK && i + 1 == vlen) {
                    uint32_t off = guest_translate(ptr, take, 4);
                    if (off == UINT32_MAX) { cpu.gpr[0] = written ? written : (uint64_t)-14; return 1; }
                    int32_t r = host_write(chan, off, take);
                    if (r < 0) { cpu.gpr[0] = written ? written : (uint64_t)(int64_t)r; return 1; }
                    written += (uint32_t)r;
                    cpu.gpr[0] = written;
                    return 1;
                }
                if (!guest_read_bytes(ptr, pipe_buf + buf_used, take)) {
                    if (buf_used) {
                        int32_t r = host_write(chan, (uint32_t)(uintptr_t)pipe_buf, buf_used);
                        if (r > 0) written += (uint32_t)r;
                    }
                    cpu.gpr[0] = written ? written : (uint64_t)-14;
                    return 1;
                }
                buf_used += take; ptr += take; rem -= take;
                if (buf_used == PIPE_CHUNK) {
                    int32_t r = host_write(chan, (uint32_t)(uintptr_t)pipe_buf, buf_used);
                    if (r < 0) { cpu.gpr[0] = written ? written : (uint64_t)(int64_t)r; return 1; }
                    written += (uint32_t)r;
                    if ((uint32_t)r < buf_used) { cpu.gpr[0] = written; return 1; }
                    buf_used = 0;
                }
            }
        }
        if (buf_used) {
            int32_t r = host_write(chan, (uint32_t)(uintptr_t)pipe_buf, buf_used);
            if (r < 0) { cpu.gpr[0] = written ? written : (uint64_t)(int64_t)r; return 1; }
            written += (uint32_t)r;
        }
        cpu.gpr[0] = written;
        return 1;
    }

    case 0: { /* read */
        uint32_t fd = (uint32_t)a0;
        if (fd >= FD_COUNT || !fd_slots[fd]) { cpu.gpr[0] = (uint64_t)-9; return 1; }
        unsigned obj = fd_slots[fd] & FD_OBJ_MASK;
        if (obj < 4) {
            if (obj == FD_IN) { cpu.stop_code = STOP_UNSUPPORTED; return 0; }
            cpu.gpr[0] = (uint64_t)-9; return 1;
        }
        Ofd *o = &ofd_table[obj - 4];
        const NsNode *v = &ns_nodes[o->node];
        if (o->offset >= v->size || !a2) { cpu.gpr[0] = 0; return 1; }
        uint32_t rem = v->size - o->offset;
        uint32_t n = a2 < rem ? (uint32_t)a2 : rem;
        if (!guest_write_bytes(a1, ns_data + v->data_off + o->offset, n)) {
            cpu.gpr[0] = (uint64_t)-14; return 1;
        }
        o->offset += n;
        cpu.gpr[0] = n;
        return 1;
    }

    case 8: { /* lseek */
        uint32_t fd = (uint32_t)a0;
        if (fd >= FD_COUNT || !fd_slots[fd]) { cpu.gpr[0] = (uint64_t)-9; return 1; }
        unsigned obj = fd_slots[fd] & FD_OBJ_MASK;
        if (obj < 4) { cpu.gpr[0] = (uint64_t)-29; return 1; } /* ESPIPE */
        Ofd *o = &ofd_table[obj - 4];
        int64_t base = a2 == 0 ? 0 : a2 == 1 ? (int64_t)o->offset : a2 == 2 ? (int64_t)ns_nodes[o->node].size : -1;
        if (base < 0) { cpu.gpr[0] = (uint64_t)-22; return 1; }
        int64_t next = base + (int64_t)a1;
        if (next < 0 || next > 0x7fffffff) { cpu.gpr[0] = (uint64_t)-22; return 1; }
        o->offset = (uint32_t)next;
        cpu.gpr[0] = (uint64_t)next;
        return 1;
    }

    case 2: /* open */
    case 4: /* stat */
    case 439: { /* faccessat2 */
        int is_open = (nr == 2), is_stat = (nr == 4);
        if (is_open) {
            uint32_t fl = (uint32_t)a1;
            if ((fl & ~0x88903u) != 0 || (fl & 3u) == 3u) { cpu.stop_code = STOP_UNSUPPORTED; return 0; }
            if (fd_bitmap == UINT64_MAX) { cpu.gpr[0] = (uint64_t)-24; return 1; } /* EMFILE */
        }
        if (nr == 439) {
            if (((uint32_t)a2 & ~7u) != 0 || ((uint32_t)a3 & ~0x1300u) != 0) { cpu.gpr[0] = (uint64_t)-22; return 1; }
            if (((uint32_t)a3 & 0x1100u) != 0) { cpu.stop_code = STOP_UNSUPPORTED; return 0; }
        }
        int nid = resolve_guest_path(nr == 439 ? a1 : a0, nr == 439, (int32_t)a0);
        if (nid == 0) { cpu.stop_code = STOP_UNSUPPORTED; return 0; }
        if (nid < 0) { cpu.gpr[0] = (uint64_t)(int64_t)nid; return 1; }
        const NsNode *v = &ns_nodes[nid];
        if (is_stat) {
            uint8_t st[144]; fill_stat(st, (unsigned)nid);
            cpu.gpr[0] = copy_out_prefix(a1, st, 144) ? 0 : (uint64_t)-14;
            return 1;
        }
        if (nr == 439) {
            unsigned want = (uint32_t)a2, have = ns_perms(v);
            if ((have & want) != want) { cpu.gpr[0] = (uint64_t)-13; return 1; }
            if ((want & 2u) && v->kind != NS_TTY) { cpu.gpr[0] = (uint64_t)-30; return 1; }
            cpu.gpr[0] = 0;
            return 1;
        }
        /* open */
        if (v->kind == NS_TTY) { cpu.gpr[0] = (uint64_t)-6; return 1; } /* ENXIO */
        if (v->kind != NS_FILE) { cpu.stop_code = STOP_UNSUPPORTED; return 0; }
        if (((uint32_t)a1 & 3u) != 0) { cpu.gpr[0] = (uint64_t)-30; return 1; } /* EROFS */
        if (!(ns_perms(v) & 4)) { cpu.gpr[0] = (uint64_t)-13; return 1; }
        unsigned fslot = (unsigned)__builtin_ctzll(~fd_bitmap);
        unsigned oslot = (unsigned)__builtin_ctzll(~ofd_bitmap);
        fd_bitmap |= UINT64_C(1) << fslot;
        ofd_bitmap |= UINT64_C(1) << oslot;
        ofd_table[oslot] = (Ofd){.node = (uint32_t)nid, .refs = 1, .offset = 0, .flags = (((uint32_t)a1 & 0x800u) | 0x8000u)};
        fd_slots[fslot] = (uint8_t)((oslot + 4) | (((uint32_t)a1 & 0x80000u) ? FD_CLOEXEC : 0));
        cpu.gpr[0] = fslot;
        return 1;
    }

    case 3: { /* close */
        uint32_t fd = (uint32_t)a0;
        if (fd >= FD_COUNT || !fd_slots[fd]) { cpu.gpr[0] = (uint64_t)-9; return 1; }
        drop_fd_ref(fd_slots[fd]);
        fd_slots[fd] = 0;
        fd_bitmap &= ~(UINT64_C(1) << fd);
        cpu.gpr[0] = 0;
        return 1;
    }

    case 33: { /* dup2 */
        uint32_t src = (uint32_t)a0, dst = (uint32_t)a1;
        if (src >= FD_COUNT || !fd_slots[src] || dst >= FD_COUNT) { cpu.gpr[0] = (uint64_t)-9; return 1; }
        if (src == dst) { cpu.gpr[0] = dst; return 1; }
        if (fd_slots[dst]) drop_fd_ref(fd_slots[dst]);
        uint8_t obj = fd_slots[src] & FD_OBJ_MASK;
        if (obj >= 4) ++ofd_table[obj - 4].refs;
        fd_slots[dst] = obj;
        fd_bitmap |= UINT64_C(1) << dst;
        cpu.gpr[0] = dst;
        return 1;
    }

    case 72: { /* fcntl */
        uint32_t fd = (uint32_t)a0, cmd = (uint32_t)a1;
        if (fd >= FD_COUNT || !fd_slots[fd]) { cpu.gpr[0] = (uint64_t)-9; return 1; }
        uint8_t ent = fd_slots[fd], obj = ent & FD_OBJ_MASK;
        if (cmd == 1) { cpu.gpr[0] = (ent & FD_CLOEXEC) ? 1 : 0; return 1; } /* F_GETFD */
        if (cmd == 2) { fd_slots[fd] = (uint8_t)(obj | ((a2 & 1) ? FD_CLOEXEC : 0)); cpu.gpr[0] = 0; return 1; }
        if (cmd == 3) { cpu.gpr[0] = (obj >= 4) ? ofd_table[obj - 4].flags : (obj == FD_OUT || obj == FD_ERR) ? 1 : 0; return 1; } /* F_GETFL */
        if (cmd == 0 || cmd == 1030) { /* F_DUPFD / F_DUPFD_CLOEXEC */
            if (a2 >= FD_COUNT) { cpu.gpr[0] = (uint64_t)-22; return 1; }
            uint64_t avail = (~fd_bitmap) & (~((UINT64_C(1) << a2) - 1));
            if (!avail) { cpu.gpr[0] = (uint64_t)-24; return 1; }
            unsigned dst = (unsigned)__builtin_ctzll(avail);
            if (obj >= 4) ++ofd_table[obj - 4].refs;
            fd_slots[dst] = (uint8_t)(obj | (cmd == 1030 ? FD_CLOEXEC : 0));
            fd_bitmap |= UINT64_C(1) << dst;
            cpu.gpr[0] = dst;
            return 1;
        }
        cpu.stop_code = STOP_UNSUPPORTED;
        return 0;
    }

    case 16: { /* ioctl */
        uint32_t fd = (uint32_t)a0, req = (uint32_t)a1;
        if (req != 0x5413 && req != 0x540f) { cpu.stop_code = STOP_UNSUPPORTED; return 0; }
        if (fd >= FD_COUNT || !fd_slots[fd]) { cpu.gpr[0] = (uint64_t)-9; return 1; }
        cpu.gpr[0] = (uint64_t)-25; /* ENOTTY */
        return 1;
    }

    case 12: { /* brk */
        if (!a0 || a0 < g_heap_base || a0 > g_heap_limit) { cpu.gpr[0] = g_heap_brk; return 1; }
        uint64_t next_map = (a0 + 4095) & ~UINT64_C(4095);
        if (next_map > g_heap_limit) { cpu.gpr[0] = g_heap_brk; return 1; }
        if (next_map > g_heap_mapped) {
            uint32_t need = (uint32_t)(next_map - g_heap_base);
            if (!ensure_arena(&g_heap_phys, &g_heap_cap, need)) { cpu.gpr[0] = g_heap_brk; return 1; }
            uint32_t old_len = (uint32_t)(g_heap_mapped - g_heap_base);
            __builtin_memset((void *)(uintptr_t)(g_heap_phys + old_len), 0, need - old_len);
            g_heap_mapped = next_map;
        } else if (next_map < g_heap_mapped) {
            if (g_guard_hi > next_map) g_guard_hi = next_map;
            if (g_guard_lo > g_guard_hi) g_guard_lo = g_guard_hi;
            g_heap_mapped = next_map;
            dtlb_flush();
        }
        g_heap_brk = a0;
        cpu.gpr[0] = g_heap_brk;
        return 1;
    }

    case 9: { /* mmap */
        uint64_t addr = a0, len = a1;
        uint32_t prot = (uint32_t)a2, flags = (uint32_t)a3;
        int32_t fd = (int32_t)a4;
        uint64_t off = a5;
        if (!len || off) { cpu.gpr[0] = (uint64_t)-22; return 1; }
        uint64_t rounded = (len + 4095) & ~UINT64_C(4095);
        if (rounded < len) { cpu.gpr[0] = (uint64_t)-12; return 1; }
        /* Form 1: MAP_PRIVATE|MAP_ANONYMOUS|MAP_FIXED PROT_NONE guard inside heap */
        if (prot == 0 && flags == 0x32 && (fd == -1 || fd == 0)) {
            if ((addr & 4095) || addr < g_heap_base || rounded > g_heap_mapped - addr) {
                cpu.stop_code = STOP_UNSUPPORTED; return 0;
            }
            uint64_t end = addr + rounded;
            if (g_guard_lo == g_guard_hi) { g_guard_lo = addr; g_guard_hi = end; }
            else if (end >= g_guard_lo && addr <= g_guard_hi) {
                if (addr < g_guard_lo) g_guard_lo = addr;
                if (end > g_guard_hi) g_guard_hi = end;
            } else { cpu.stop_code = STOP_UNSUPPORTED; return 0; }
            dtlb_flush();
            cpu.gpr[0] = addr;
            return 1;
        }
        /* Form 2: null-hint MAP_PRIVATE|MAP_ANONYMOUS PROT_READ|PROT_WRITE */
        if (!addr && prot == 3 && flags == 0x22) {
            if (rounded > MAX_ARENA - (g_anon_mapped - g_anon_base)) { cpu.gpr[0] = (uint64_t)-12; return 1; }
            uint32_t old_len = (uint32_t)(g_anon_mapped - g_anon_base);
            uint32_t new_len = old_len + (uint32_t)rounded;
            if (!ensure_arena(&g_anon_phys, &g_anon_cap, new_len)) { cpu.gpr[0] = (uint64_t)-12; return 1; }
            __builtin_memset((void *)(uintptr_t)(g_anon_phys + old_len), 0, (uint32_t)rounded);
            uint32_t p0 = old_len >> 12, p1 = new_len >> 12;
            for (uint32_t p = p0; p < p1; ++p) g_anon_holes[p >> 6] &= ~(UINT64_C(1) << (p & 63));
            uint64_t ret = g_anon_mapped;
            g_anon_mapped += rounded;
            cpu.gpr[0] = ret;
            return 1;
        }
        cpu.stop_code = STOP_UNSUPPORTED;
        return 0;
    }

    case 11: { /* munmap */
        if ((a0 & 4095) || !a1) { cpu.gpr[0] = (uint64_t)-22; return 1; }
        uint64_t rounded = (a1 + 4095) & ~UINT64_C(4095);
        if (rounded < a1 || a0 < g_anon_base || a0 + rounded > g_anon_mapped) {
            cpu.stop_code = STOP_UNSUPPORTED; return 0;
        }
        uint32_t p0 = (uint32_t)((a0 - g_anon_base) >> 12);
        uint32_t p1 = (uint32_t)((a0 + rounded - g_anon_base) >> 12);
        for (uint32_t p = p0; p < p1; ++p) g_anon_holes[p >> 6] |= UINT64_C(1) << (p & 63);
        uint32_t top = (uint32_t)((g_anon_mapped - g_anon_base) >> 12);
        while (top > 0 && !anon_page_present(top - 1)) --top;
        g_anon_mapped = g_anon_base + ((uint64_t)top << 12);
        dtlb_flush();
        cpu.gpr[0] = 0;
        return 1;
    }

    case 158: { /* arch_prctl */
        uint32_t code = (uint32_t)a0;
        if (code == 0x1002) {
            if (a1 >= TASK_END) { cpu.gpr[0] = (uint64_t)-1; return 1; }
            cpu.fs_base = a1; cpu.gpr[0] = 0; return 1;
        }
        if (code == 0x1003) {
            cpu.gpr[0] = guest_write_bytes(a1, &cpu.fs_base, 8) ? 0 : (uint64_t)-14;
            return 1;
        }
        cpu.stop_code = STOP_UNSUPPORTED;
        return 0;
    }

    case 39: case 111: case 186: /* getpid, getpgrp, gettid */
        cpu.gpr[0] = 1; return 1;
    case 121: case 124: /* getpgid, getsid */
        cpu.gpr[0] = ((uint32_t)a0 <= 1u) ? 1 : (uint64_t)-3; return 1;
    case 110: /* getppid */
        cpu.gpr[0] = 0; return 1;
    case 218: /* set_tid_address */
        g_clear_tid = a0; cpu.gpr[0] = 1; return 1;
    case 157: /* prctl */
        if ((uint32_t)a0 == 40) {
            cpu.gpr[0] = guest_write_bytes(a1, &g_clear_tid, 8) ? 0 : (uint64_t)-14;
            return 1;
        }
        cpu.stop_code = STOP_UNSUPPORTED; return 0;
    case 102: case 104: case 107: case 108: /* getuid/gid/euid/egid */
        cpu.gpr[0] = GUEST_PRINCIPAL; return 1;
    case 118: case 120: { /* getresuid/getresgid */
        uint32_t id = GUEST_PRINCIPAL;
        uint64_t ptrs[3] = {a0, a1, a2};
        for (unsigned i = 0; i < 3; ++i) {
            if (!guest_write_bytes(ptrs[i], &id, 4)) { cpu.gpr[0] = (uint64_t)-14; return 1; }
        }
        cpu.gpr[0] = 0; return 1;
    }
    case 302: { /* prlimit64 */
        if (a2) { cpu.stop_code = STOP_UNSUPPORTED; return 0; }
        if ((uint32_t)a0 > 1u) { cpu.gpr[0] = (uint64_t)-3; return 1; }
        uint32_t res = (uint32_t)a1;
        if (res >= 16) { cpu.gpr[0] = (uint64_t)-22; return 1; }
        uint64_t lim;
        if (res == 6) lim = 1;
        else if (res == 7) lim = FD_COUNT;
        else { cpu.stop_code = STOP_UNSUPPORTED; return 0; }
        if (a3) {
            uint64_t pair[2] = {lim, lim};
            if (!copy_out_prefix(a3, pair, 16)) { cpu.gpr[0] = (uint64_t)-14; return 1; }
        }
        cpu.gpr[0] = 0; return 1;
    }
    case 63: { /* uname */
        static const char *const f[5] = {"Sods", "sods", "user-mode", "unversioned", "x86_64"};
        uint8_t buf[390]; __builtin_memset(buf, 0, sizeof(buf));
        for (unsigned i = 0; i < 5; ++i) {
            unsigned j = 0; while (f[i][j]) { buf[i * 65 + j] = (uint8_t)f[i][j]; ++j; }
        }
        cpu.gpr[0] = copy_out_prefix(a0, buf, 390) ? 0 : (uint64_t)-14;
        return 1;
    }
    case 79: { /* getcwd */
        if (a1 < 2) { cpu.gpr[0] = (uint64_t)-34; return 1; }
        uint8_t cwd[2] = {'/', 0};
        cpu.gpr[0] = copy_out_prefix(a0, cwd, 2) ? 2 : (uint64_t)-14;
        return 1;
    }
    case 14: { /* rt_sigprocmask */
        if (a3 != 8) { cpu.gpr[0] = (uint64_t)-22; return 1; }
        uint64_t old = g_sigmask;
        if (a1) {
            uint64_t in = 0;
            if (!guest_read_bytes(a1, &in, 8)) { cpu.gpr[0] = (uint64_t)-14; return 1; }
            in &= ~((UINT64_C(1) << 8) | (UINT64_C(1) << 18)); /* ignore SIGKILL(9), SIGSTOP(19) */
            uint32_t how = (uint32_t)a0;
            if (how == 0) g_sigmask |= in;
            else if (how == 1) g_sigmask &= ~in;
            else if (how == 2) g_sigmask = in;
            else { cpu.gpr[0] = (uint64_t)-22; return 1; }
        }
        if (a2 && !copy_out_prefix(a2, &old, 8)) { cpu.gpr[0] = (uint64_t)-14; return 1; }
        cpu.gpr[0] = 0; return 1;
    }
    case 13: { /* rt_sigaction */
        uint32_t sig = (uint32_t)a0;
        if (a3 != 8 || sig < 1 || sig > SIGNAL_COUNT) { cpu.gpr[0] = (uint64_t)-22; return 1; }
        if (a1 && (sig == 9 || sig == 19)) { cpu.gpr[0] = (uint64_t)-22; return 1; }
        uint8_t old[32];
        __builtin_memcpy(old, g_sigactions[sig - 1], 32);
        if (a1) {
            uint8_t in[32];
            if (!guest_read_bytes(a1, in, 32)) { cpu.gpr[0] = (uint64_t)-14; return 1; }
            uint64_t fl = 0, mask = 0;
            __builtin_memcpy(&fl, in + 8, 8);
            __builtin_memcpy(&mask, in + 24, 8);
            fl &= UINT64_C(0xdc000807);
            mask &= ~((UINT64_C(1) << 8) | (UINT64_C(1) << 18));
            __builtin_memcpy(in + 8, &fl, 8);
            __builtin_memcpy(in + 24, &mask, 8);
            __builtin_memcpy(g_sigactions[sig - 1], in, 32);
        }
        if (a2 && !copy_out_prefix(a2, old, 32)) { cpu.gpr[0] = (uint64_t)-14; return 1; }
        cpu.gpr[0] = 0; return 1;
    }
    case 228: { /* clock_gettime */
        if ((uint32_t)a0 != 0) { cpu.stop_code = STOP_UNSUPPORTED; return 0; }
        int64_t ms = host_realtime();
        int64_t sec = ms / 1000, rem = ms % 1000;
        if (rem < 0) { sec -= 1; rem += 1000; }
        int64_t ts[2] = {sec, rem * 1000000};
        cpu.gpr[0] = copy_out_prefix(a1, ts, 16) ? 0 : (uint64_t)-14;
        return 1;
    }
    default:
        cpu.stop_code = STOP_UNSUPPORTED;
        return 0;
    }
}
