#ifndef SODS_RUNNER_H
#define SODS_RUNNER_H

#include "proto.h"

/* Layer 1 imports from rules.wasm (direct Wasm-to-Wasm, zero JS!) */
#define RIMP(name) __attribute__((import_module("rules"), import_name(name)))
RIMP("elfIsPie") uint32_t r_elf_is_pie(void);
RIMP("elfSegCount") uint32_t r_elf_seg_count(void);
RIMP("elfRelBase") uint64_t r_elf_rel_base(void);
RIMP("elfRelEnd") uint64_t r_elf_rel_end(void);
RIMP("elfEntryRel") uint64_t r_elf_entry_rel(void);
RIMP("elfHasPhdr") uint32_t r_elf_has_phdr(void);
RIMP("elfPhdrRel") uint64_t r_elf_phdr_rel(void);
RIMP("elfPhnum") uint32_t r_elf_phnum(void);
RIMP("elfSegRelVa") uint64_t r_elf_seg_rel_va(uint32_t i);
RIMP("elfSegFilesz") uint32_t r_elf_seg_filesz(uint32_t i);
RIMP("elfSegMemsz") uint32_t r_elf_seg_memsz(uint32_t i);
RIMP("elfSegFlags") uint32_t r_elf_seg_flags(uint32_t i);
RIMP("elfSegSrcOff") uint32_t r_elf_seg_src_off(uint32_t i);
RIMP("elfSrcWord") uint64_t r_elf_src_word(uint32_t off);
RIMP("resolveRelW0") uint64_t r_resolve_rel_w0(uint32_t seg_idx, uint32_t seg_off, uint32_t expected_idx);
RIMP("lastW1") uint64_t r_last_w1(void);
RIMP("lastRelMeta") uint32_t r_last_rel_meta(void);
RIMP("relMarkPicLoop") void r_rel_mark_pic_loop(uint32_t idx);

/* Minimal physical host I/O imports (zero CPU semantics!) */
#define IOIMP(name) __attribute__((import_module("io"), import_name(name)))
IOIMP("write") int32_t host_write(uint32_t fd, uint32_t offset, uint32_t size);
IOIMP("realtime") int64_t host_realtime(void);

#define API(name) __attribute__((export_name(name)))

/* Guest memory layout owned privately by this Runner instance */
typedef struct {
    uint64_t va;
    uint32_t filesz, memsz, flags;
    uint32_t phys; /* offset in Runner's linear memory */
} GuestSeg;

/* Direct-mapped fast Data TLB (256 entries, 32-byte stride for shift-by-5 indexing!) */
enum { DTLB_SIZE = 256, DTLB_MASK = DTLB_SIZE - 1 };
typedef struct {
    uint64_t r_tag; /* offset 0: (va >> 12) + 1 if readable; 0 = invalid */
    uint64_t w_tag; /* offset 8: (va >> 12) + 1 if writable; 0 = invalid */
    uint32_t phys;  /* offset 16: linear memory offset of page base */
    uint32_t pad0, pad1, pad2;
} DtlbEntry;
_Static_assert(sizeof(DtlbEntry) == 32, "DtlbEntry is 32 bytes for <<5 indexing");

/* Layer 3: S_page (positive-only verified exec page cache, Invariant I2) */
enum { EPAGE_SLOTS = 2048, EPAGE_MASK = EPAGE_SLOTS - 1 };
typedef struct {
    uint64_t va_page; /* (va >> 12) + 1; 0 = empty (never stores negative entries!) */
    uint32_t ctx;
    uint32_t seg_idx;
    uint32_t seg_page_off; /* offset in segment of page start */
    uint32_t avail_end;    /* valid exec bytes in this page (<= 4096) */
} ExecPageEntry;

/* DispEntry (32 B) is defined in proto.h and shared structurally with Layer 1 rel_disp */

/* Lazy RFLAGS operation tags */
enum FlagOp {
    FL_NONE = 0,
    FL_ADD8, FL_ADD16, FL_ADD32, FL_ADD64,
    FL_SUB8, FL_SUB16, FL_SUB32, FL_SUB64,
    FL_LOGIC8, FL_LOGIC16, FL_LOGIC32, FL_LOGIC64,
    FL_INC8, FL_INC16, FL_INC32, FL_INC64,
    FL_DEC8, FL_DEC16, FL_DEC32, FL_DEC64,
    FL_ADC8, FL_ADC16, FL_ADC32, FL_ADC64,
    FL_SBB8, FL_SBB16, FL_SBB32, FL_SBB64,
    FL_SHL64, FL_SHR64
};

typedef struct {
    uint64_t gpr[16];
    uint64_t xmm[16][2];
    uint64_t pc;
    uint64_t rflags; /* authoritative bits when fl_op == FL_NONE; always holds DF & fixed bits */
    uint64_t fs_base;
    uint64_t fl_a, fl_b, fl_res;
    uint32_t fl_op;
    uint32_t cur_disp;
    uint32_t cur_ctx;
    uint32_t stop_code;
    uint32_t exit_status;
    uint32_t fault_vec;
    uint64_t fault_cr2;
    uint64_t fault_rip;
    uint8_t stopped;
    uint8_t launched;
    uint8_t jit_fault;
    uint8_t pad0;
} CpuState;

extern CpuState cpu;
extern DispEntry disp[MAX_DISP + 1];
extern GuestSeg g_segs[MAX_LOADS];
extern uint32_t g_seg_count;
extern uint64_t g_base, g_end, g_entry, g_phdr, g_bias;
extern uint16_t g_phnum;
extern uint8_t g_has_phdr;
extern uint32_t g_stack_phys;
extern DtlbEntry dtlb[DTLB_SIZE];

/* Work & performance counters */
extern uint64_t stat_retired;
extern uint64_t stat_disp_hits;
extern uint64_t stat_disp_misses;
extern uint64_t stat_v_auth;
extern uint64_t stat_b_place;
extern uint64_t stat_u_fault;
extern uint64_t stat_syscalls;
extern uint64_t stat_jit_compiles;
extern uint64_t stat_jit_entries;

/* Theorem C1: Work-based Ski-Rental thresholds + Per-Entry Profitability Gate */
enum {
    MAX_JIT_SLOTS = 1024,
    MAX_LOOP_PROFS = 512,
    W_COLD = 6144,   /* Cold break-even in-loop retired insns (C_comp + C_inst) / delta_c */
    W_WARM = 768,    /* Warm/Relocated break-even (PIC module already compiled: C_inst / delta_c) */
    K_ENTER = 32     /* Per-invocation profitability lower bound C_enter / delta_c */
};
extern uint16_t jit_last_exit[MAX_JIT_SLOTS];
extern uint8_t  jit_slot_flags[MAX_JIT_SLOTS]; /* bit 0: needs_entry_flags */
int runner_disp_authorized(uint16_t idx);
uint16_t jit_measure_trace_len(uint16_t header_d);
int jit_try_emit_loop(uint16_t header_d);
uint32_t jit_pending_header_disp(void);
void jit_invalidate_all(void);

/* Memory & syscall helpers (runner_sys.c) */
uint32_t runner_alloc(uint32_t bytes);
void dtlb_flush(void);
uint32_t guest_translate(uint64_t va, uint64_t len, unsigned perm); /* perm: 4=R, 2=W, 1=X */
int guest_read_bytes(uint64_t va, void *dst, uint32_t n);
int guest_write_bytes(uint64_t va, const void *src, uint32_t n);
uint32_t guest_span(uint64_t va, uint32_t elem_w, int backwards, unsigned perm, uint32_t *out_bytes);
int handle_syscall(uint64_t next_pc);

/* Fast inline 1..8 byte guest load/store via DTLB */
static inline int fast_read_u64(uint64_t va, unsigned width, uint64_t *out) {
    uint32_t in_page = (uint32_t)va & 4095u;
    if (__builtin_expect(in_page <= 4096u - width, 1)) {
        uint64_t tag = (va >> 12) + 1;
        DtlbEntry *e = &dtlb[(va >> 12) & DTLB_MASK];
        if (__builtin_expect(e->r_tag == tag, 1)) {
            const uint8_t *p = (const uint8_t *)(uintptr_t)(e->phys + in_page);
            if (width == 8) { uint64_t v; __builtin_memcpy(&v, p, 8); *out = v; return 1; }
            if (width == 4) { uint32_t v; __builtin_memcpy(&v, p, 4); *out = v; return 1; }
            if (width == 2) { uint16_t v; __builtin_memcpy(&v, p, 2); *out = v; return 1; }
            *out = *p; return 1;
        }
    }
    uint64_t v = 0;
    if (!guest_read_bytes(va, &v, width)) return 0;
    *out = v;
    return 1;
}

static inline int fast_write_u64(uint64_t va, unsigned width, uint64_t val) {
    uint32_t in_page = (uint32_t)va & 4095u;
    if (__builtin_expect(in_page <= 4096u - width, 1)) {
        uint64_t tag = (va >> 12) + 1;
        DtlbEntry *e = &dtlb[(va >> 12) & DTLB_MASK];
        if (__builtin_expect(e->w_tag == tag, 1)) {
            uint8_t *p = (uint8_t *)(uintptr_t)(e->phys + in_page);
            if (width == 8) { __builtin_memcpy(p, &val, 8); return 1; }
            if (width == 4) { uint32_t v = (uint32_t)val; __builtin_memcpy(p, &v, 4); return 1; }
            if (width == 2) { uint16_t v = (uint16_t)val; __builtin_memcpy(p, &v, 2); return 1; }
            *p = (uint8_t)val; return 1;
        }
    }
    return guest_write_bytes(va, &val, width);
}

#endif
