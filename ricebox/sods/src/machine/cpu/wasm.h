#ifndef SODS_WASM_H
#define SODS_WASM_H

#include "translate.h"

/* Code and size fields are emitted forward. Section/body lengths may use
   the five-byte padded LEB32 encoding permitted by the Wasm binary format.
   Patching a length never moves the previously emitted payload. */
/* Only the immutable-ELF fragment format opts in. XMM globals occupy the
   leading slots; used scalar CPU globals follow in first-reference order. */
typedef struct {
    uint8_t lanes, n, position[GLOBAL_COUNT], reg[GLOBAL_COUNT];
    uint8_t compact, functions, fnpos[4], fn[4];
} FragmentGlobals;

typedef struct {
    uint8_t *p;
    uint32_t at, cap;
    FragmentGlobals *globals;
    unsigned fp_function;
    int failed;
    unsigned fragment, wide_quotient; /* private function index in this emitted module */
} Writer;
enum {
    W_I32 = 0x7f,
    W_I64 = 0x7e,
    END = 0x0b,
    RETURN = 0x0f,
    GET = 0x23,
    SET = 0x24,
    LOCAL_GET = 0x20,
    LOCAL_SET = 0x21,
    I64_AND = 0x83,
    I64_OR = 0x84,
    I64_XOR = 0x85,
    I64_ADD = 0x7c,
    I64_SUB = 0x7d,
    I64_EQZ = 0x50,
    I64_EQ = 0x51,
    I64_LTU = 0x54,
    I64_LEU = 0x58,
    I64_GEU = 0x5a,
    I64_FROM_BOOL = 0xad,
    I32_WRAP = 0xa7
};

static inline void byte(Writer *w, uint8_t x) {
    if (w->at == w->cap) {
        w->failed = 1;
        return;
    }
    w->p[w->at++] = x;
}
/* Emit one already-sized payload, with one capacity check before copying. */
static inline void write_bytes(Writer *w, const uint8_t *src, uint32_t count) {
    if (count > w->cap - w->at) {
        w->failed = 1;
        return;
    }
    uint8_t *dst = w->p + w->at;
    for (uint32_t i = 0; i < count; ++i)
        dst[i] = src[i];
    w->at += count;
}
static inline void uleb(Writer *w, uint32_t x) {
    do {
        uint8_t b = x & 127;
        x >>= 7;
        byte(w, b | (x ? 128 : 0));
    } while (x);
}
static inline void sleb(Writer *w, int64_t x) {
    for (;;) {
        uint8_t b = (uint64_t)x & 127;
        x >>= 7;
        if ((x == 0 && !(b & 64)) || (x == -1 && (b & 64))) {
            byte(w, b);
            return;
        }
        byte(w, b | 128);
    }
}
static inline void name(Writer *w, const char *s) {
    unsigned len = 0;
    while (s[len])
        ++len;
    uleb(w, len);
    for (unsigned i = 0; i < len; ++i)
        byte(w, s[i]);
}
/* Stable opaque names for sharing exact Wasm globals between code units.
   All lane and core indices are in [0,31]. */
static inline void slot_name(Writer *w, unsigned prefix, unsigned slot) {
    uleb(w, slot < 10 ? 2 : 3); byte(w, prefix);
    if (slot >= 10) byte(w, '0' + slot / 10);
    byte(w, '0' + slot % 10);
}
static inline uint32_t begin(Writer *w) {
    uint32_t at = w->at;
    for (unsigned i = 0; i < 5; ++i)
        byte(w, 0);
    return at;
}
static inline void close_size(Writer *w, uint32_t at) {
    if (w->failed)
        return;
    uint32_t n = w->at - at - 5;
    for (unsigned i = 0; i < 5; ++i) {
        w->p[at + i] = (n & 127) | (i < 4 ? 128 : 0);
        n >>= 7;
    }
}
static inline uint32_t section(Writer *w, unsigned id) {
    byte(w, id);
    return begin(w);
}
static inline void op_index(Writer *w, unsigned op, unsigned i) {
    if (w->globals && w->globals->compact && (op==0x10 || op==0x12)) {
        FragmentGlobals *g=w->globals;
        if(i>=4){w->failed=1;return;}
        unsigned pos=g->fnpos[i];
        if(!pos){g->fn[g->functions]=i;pos=g->fnpos[i]=++g->functions;}
        i=pos-1;
    } else if (w->globals && (op == GET || op == SET)) {
        FragmentGlobals *g = w->globals;
        if (i >= GLOBAL_COUNT) i -= GLOBAL_COUNT;
        else {
            if (i >= INPUT_LENGTHS && i != FS_BASE) { w->failed = 1; return; }
            unsigned pos = g->position[i];
            if (!pos) { g->reg[g->n] = i; pos = g->position[i] = ++g->n; }
            i = g->lanes + pos - 1;
        }
    } else if (w->fragment && (op == GET || op == SET) && i >= INPUT_LENGTHS) {
        if (i < FS_BASE) { w->failed = 1; return; } /* No fragment can touch launch state. */
        i -= FS_BASE - INPUT_LENGTHS;
    }
    byte(w, op);
    uleb(w, i);
}
static inline void i64(Writer *w, uint64_t x) {
    byte(w, 0x42);
    sleb(w, (int64_t)x);
}
static inline void i32(Writer *w, uint32_t x) {
    byte(w, 0x41);
    sleb(w, (int32_t)x);
}
static inline void narrow(Writer *w, unsigned width) {
    if (width == 32) {
        byte(w, I32_WRAP);
        byte(w, I64_FROM_BOOL);
    } else if (width == 8 || width == 16) {
        i64(w, width == 8 ? 255 : 65535);
        byte(w, I64_AND);
    }
}
/* Unsigned load or low-width store with exactly 1,2,4,8 bytes. */
static inline void wasm_scalar_mem(Writer *w, unsigned log_bytes, int store) {
    const uint8_t load_op[] = {0x31, 0x33, 0x35, 0x29}, store_op[] = {0x3c, 0x3d, 0x3e, 0x37};
    byte(w, store ? store_op[log_bytes] : load_op[log_bytes]);
    uleb(w, log_bytes);
    uleb(w, 0);
}
static inline void bool_bit(Writer *w, unsigned bit) {
    byte(w, I64_FROM_BOOL);
    if (bit) {
        i64(w, bit);
        byte(w, 0x86);
    }
    byte(w, I64_OR);
}
static inline void const_register(Writer *w, unsigned reg, uint64_t value) {
    i64(w, value);
    op_index(w, SET, reg);
}
static inline void begin_if(Writer *w) {
    byte(w, 0x04);
    byte(w, 0x40);
}
static inline void tail(Writer *w, unsigned function) {
    op_index(w, 0x12, function);
} /* Wasm return_call. No native/host target lookup. */

void wasm_linear(Writer *, const Elf *, const Insn *, uint64_t next, unsigned repeat,
                 unsigned service, unsigned xmm_mask);
void wasm_push(Writer *, const Insn *, uint64_t);
void wasm_pop(Writer *, unsigned destination);
void wasm_stack_memory(Writer *, const Elf *, const Insn *, uint64_t next_pc);
void wasm_ret(Writer *, unsigned pop_bytes, unsigned return_to);
void wasm_indirect_transfer(Writer *, const Elf *, const Insn *, uint64_t next, unsigned target_fn);
void wasm_returns_body(Writer *, const Node *, uint16_t returns, int indirect, unsigned cold_pc);

void wasm_offset_body(Writer *, const Elf *, unsigned heap);
void wasm_strings_body(Writer *, const Elf *);
void wasm_start_body(Writer *, const Elf *, unsigned entry);
void wasm_syscall_site(Writer *, uint64_t next, unsigned service);
void wasm_syscall_body(Writer *, const Elf *, unsigned clear_tid_global, unsigned logical_break, unsigned signal_mask,
                       unsigned clock_type, unsigned clock_table);
void wasm_syscall_result(Writer *, int64_t value);
void wasm_sigmask(Writer *, unsigned signal_mask);
void wasm_sigaction(Writer *, const Elf *);
unsigned wasm_uts_segments(void);
void wasm_uts_data(Writer *, const Elf *);
void wasm_uts(Writer *, const Elf *);
void wasm_fd_data(Writer *, const Elf *);
void wasm_fd_output(Writer *, const Elf *); /* On success local 1 names the stable output channel. */
void wasm_fcntl(Writer *, const Elf *);
void wasm_dup2(Writer *, const Elf *);
void wasm_close(Writer *, const Elf *);
void wasm_file_copy(Writer *,unsigned pointer,unsigned source_local,unsigned positive_count_local);
void wasm_file_read(Writer *,const Elf *);
void wasm_file_seek(Writer *,const Elf *);
void wasm_path_service(Writer *,const Elf *);
void wasm_user_dynamic_record(Writer *,unsigned pointer,unsigned offset_local,unsigned bytes);
void wasm_pipe_ioctl(Writer *, const Elf *);
/* Service locals after the first six shared scratch slots. */
enum { VECTOR_I32_LOCALS = 15, VECTOR_I64_LOCALS = 2 };
void wasm_vector_write(Writer *, const Elf *);
void wasm_user_record_out(Writer *, unsigned pointer, uint32_t private_offset, unsigned bytes);
void wasm_user_resids(Writer *);
void wasm_user_short_out(Writer *, unsigned pointer, uint16_t value);
void wasm_user_word(Writer *, unsigned pointer, unsigned word_local, int to_guest);
void wasm_user_buffer(Writer *, unsigned pointer, uint32_t private_offset, unsigned n, int to_guest);
static inline void wasm_memory_copy(Writer *w) {
    byte(w, 0xfc); uleb(w, 10); byte(w, 0); byte(w, 0);
}
enum { HEAP_BREAK, HEAP_MAPPED, HEAP_HIGH, GUARD_LO, GUARD_HI, ANON_MAPPED,
       HEAP_PHYS, HEAP_CAP, ANON_PHYS, ANON_CAP, ANON_HIGH, HEAP_GLOBALS };
/* Service scratch shared by brk/mmap and the arena reservation emitter.
   NEXT/OLD are mapped byte counts, PLACE receives memory.grow's old page count. */
enum { ARENA_NEXT, ARENA_OLD, ARENA_TEMP, MAP_END, ARENA_PLACE };
void wasm_reserve_arena(Writer *, unsigned phys, unsigned high, unsigned refusal_break);
void wasm_expose_pages(Writer *, unsigned high, unsigned physical);
void wasm_munmap(Writer *, const Elf *, unsigned);
void wasm_brk(Writer *, const Elf *, unsigned heap);
void wasm_mmap(Writer *, const Elf *, unsigned heap);
void wasm_condition(Writer *, unsigned cc);
void wasm_wide_quotient(Writer *);
void wasm_quotient_type(Writer *);
void wasm_integer(Writer *, const Elf *, const Insn *, uint64_t next_pc);
/* Consumes the explicit source. Locals 0/1 receive the product and
   its width-limited upper half; the caller commits the correct architectural registers. */
void wasm_full_product(Writer *,unsigned bits,int signed_product);
int wasm_multiply(Writer *, const Elf *, const Insn *, uint64_t next_pc);
void wasm_effective_address(Writer *, const Insn *, uint64_t next_pc);
int wasm_operand_offset(Writer *, const Elf *, const Insn *, uint64_t next_pc,
                   unsigned access_bytes, unsigned permission);
int wasm_pop_destination(Writer *, const Elf *, const Insn *, uint64_t next_pc);
void wasm_xmm(Writer *, const Elf *, const Insn *, uint64_t next_pc, unsigned xmm_mask);
/* A region may be bounded by instance globals. Its backing origin never
   changes when a guard divides the same linear memory into two spans. */
typedef struct { uint64_t constant; unsigned global,local; } Bound;
typedef struct { Bound lo, hi; uint64_t origin; uint32_t physical, physical_global, flags; } Region;
static inline void region_bound(Writer *w, Bound b) {
    if (b.global) op_index(w, GET, b.global); else if(b.local) op_index(w,LOCAL_GET,b.local); else i64(w, b.constant);
}
typedef void (*RegionEmitter)(Writer *, Region);
void wasm_anon_locals(Writer *,unsigned nparams);
void wasm_anon_runs(Writer *,const Elf *,RegionEmitter,Region);
void wasm_region_contains(Writer *, Region);
void wasm_region_offset(Writer *, Region);
void wasm_visit_regions(Writer *, const Elf *, RegionEmitter, unsigned heap);
void wasm_string_memory(Writer *, const Insn *, unsigned repeat_to);
enum { REPEAT_MOVE = 4, REPEAT_FS = 8 }; /* Opaque to the host; low two bits specify width. */
void wasm_span_body(Writer *, const Elf *, unsigned heap);
void wasm_repeat_body(Writer *, unsigned span_fn, unsigned has_move);
void wasm_repeat_move(Writer *, unsigned span_fn);

#endif
