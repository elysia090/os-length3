#include "wasm.h"

enum { RAX = 0, RCX = 1, RSI = 6, RDI = 7, FLAGS = 16 };
enum {
    ELSE = 0x05, SELECT = 0x1b, TEE = 0x22, I32_EQ = 0x46, I32_LTU = 0x49,
    I32_ADD = 0x6a, I32_SUB = 0x6b, I32_SHL = 0x74, I32_SHRU = 0x76,
    I64_MUL = 0x7e, I64_SHL = 0x86, I64_SHRU = 0x88
};

static void direction(Writer *w) {
    op_index(w, GET, FLAGS);
    i64(w, 0x400);
    byte(w, I64_AND);
    byte(w, I32_WRAP); /* select accepts any nonzero i32 for DF=1. */
}
void wasm_string_memory(Writer *w, const Insn *x, unsigned repeat_to) {
    unsigned shift = x->bits == 64 ? 3 : x->bits == 32 ? 2 : x->bits == 16 ? 1 : 0;
    uint64_t width = UINT64_C(1) << shift;
    if (x->op == REP_STOS || x->op == REP_MOVS) {
        i32(w, shift | (x->op == REP_MOVS ? REPEAT_MOVE : 0) | (x->address_mode & USE_FS ? REPEAT_FS : 0));
        op_index(w, 0x10, repeat_to);
        return;
    }
    if (x->op == MOVS) {
        op_index(w, GET, RSI);
        if (x->address_mode & USE_FS) { op_index(w, GET, FS_BASE); byte(w, I64_ADD); }
        i64(w, width); i32(w, 4); op_index(w, 0x10, ADDRESS);
        wasm_scalar_mem(w, shift, 0); op_index(w, LOCAL_SET, 0); /* Old source before any write. */
    }
    op_index(w, GET, RDI); i64(w, width); i32(w, 2); op_index(w, 0x10, ADDRESS);
    if (x->op == MOVS) op_index(w, LOCAL_GET, 0); else op_index(w, GET, RAX);
    wasm_scalar_mem(w, shift, 1); /* Invalid offset traps before either index changes. */
    if (x->op != MOVS) op_index(w, GET, RDI);
    i64(w, -width); i64(w, width); direction(w); byte(w, SELECT);
    if (x->op == MOVS) {
        op_index(w, LOCAL_SET, 0); /* Select the post-retirement stride once for both indexes. */
        op_index(w, GET, RSI); op_index(w, LOCAL_GET, 0); byte(w, I64_ADD); op_index(w, SET, RSI);
        op_index(w, GET, RDI); op_index(w, LOCAL_GET, 0);
    }
    byte(w, I64_ADD); op_index(w, SET, RDI);
}

/* SPAN returns (available bytes in the requested direction, physical
   offset of the current element) as two u32s. A permitted first element
   implies nonzero length, even when the physical address itself is zero. */
static void permitted_range(Writer *w, Region r) {
    unsigned access = r.flags & 6;
    if (!access)
        return;
    wasm_region_contains(w, r); /* Includes the whole first element. */
    if (access != 6) {
        op_index(w, LOCAL_GET, 3); i32(w, access); byte(w, I32_EQ); byte(w, 0x71);
    }
    begin_if(w);
    op_index(w, LOCAL_GET, 2);
    byte(w, 0x04);
    byte(w, W_I64);
    op_index(w, LOCAL_GET, 0);
    region_bound(w, r.lo);
    byte(w, I64_SUB);
    op_index(w, LOCAL_GET, 1);
    byte(w, I64_ADD);
    byte(w, ELSE);
    region_bound(w, r.hi);
    op_index(w, LOCAL_GET, 0);
    byte(w, I64_SUB);
    byte(w, END);
    i64(w, 32);
    byte(w, I64_SHL);
    wasm_region_offset(w, r); byte(w, I64_FROM_BOOL);
    byte(w, I64_OR);
    byte(w, RETURN);
    byte(w, END);
}
void wasm_span_body(Writer *w, const Elf *e, unsigned heap) {
    uint32_t body = begin(w);
    if (heap) wasm_anon_locals(w,4); else uleb(w,0);
    wasm_visit_regions(w, e, permitted_range, heap);
    i64(w, 0);
    byte(w, END);
    close_size(w, body);
}

/* Internal REP locals. CURSOR and LIMIT are offsets in private Wasm RAM;
   only RDI/RCX are architectural, and their arithmetic is always 64-bit. */
enum { SHIFT, WIDTH, BACKWARD, UNIFORM, ELEMENTS, BYTES, CURSOR, LIMIT, SPAN };
static void uniform_pattern(Writer *w) {
    /* Only the stored low WIDTH bytes matter. Ignore unused bits of RAX. */
    op_index(w, GET, RAX);
    op_index(w, GET, RAX);
    i64(w, 255);
    byte(w, I64_AND);
    i64(w, UINT64_C(0x0101010101010101));
    byte(w, I64_MUL);
    byte(w, I64_XOR);
    i32(w, 8);
    op_index(w, LOCAL_GET, WIDTH);
    byte(w, I32_SUB);
    i32(w, 3);
    byte(w, I32_SHL);
    byte(w, I64_FROM_BOOL);
    byte(w, I64_SHL);
    byte(w, I64_EQZ);
    op_index(w, LOCAL_SET, UNIFORM);
}
static void store_words(Writer *w, unsigned shift) {
    byte(w, 0x03);
    byte(w, 0x40);
    op_index(w, LOCAL_GET, CURSOR);
    op_index(w, GET, RAX);
    wasm_scalar_mem(w, shift, 1);
    op_index(w, LOCAL_GET, CURSOR);
    i32(w, 1u << shift);
    byte(w, I32_ADD);
    op_index(w, TEE, CURSOR);
    op_index(w, LOCAL_GET, LIMIT);
    byte(w, I32_LTU);
    op_index(w, 0x0d, 0);
    byte(w, END);
}
static void fill_span(Writer *w) {
    op_index(w, LOCAL_GET, UNIFORM);
    begin_if(w);
    op_index(w, LOCAL_GET, CURSOR);
    op_index(w, GET, RAX);
    byte(w, I32_WRAP);
    op_index(w, LOCAL_GET, BYTES);
    op_index(w, 0xfc, 11); /* memory.fill: one bulk operation for a byte pattern */
    uleb(w, 0);
    byte(w, ELSE);
    op_index(w, LOCAL_GET, SHIFT);
    i32(w, 3);
    byte(w, I32_EQ);
    begin_if(w);
    store_words(w, 3);
    byte(w, ELSE);
    op_index(w, LOCAL_GET, SHIFT);
    i32(w, 2);
    byte(w, I32_EQ);
    begin_if(w);
    store_words(w, 2);
    byte(w, ELSE);
    store_words(w, 1); /* A single-byte pattern always took memory.fill above. */
    byte(w, END);
    byte(w, END);
    byte(w, END);
}

/* Synchronous, unshared process memory: there is no observer inside an
   already validated span. RDI/RCX must reflect *exactly* its completed
   elements before attempting the next (possibly denied) span. */
void wasm_repeat_body(Writer *w, unsigned span_fn, unsigned has_move) {
    uint32_t body = begin(w);
    uleb(w, 2);
    uleb(w, 7); byte(w, W_I32);
    uleb(w, 1); byte(w, W_I64);
    if (has_move) { /* Shared cold entry: dispatch once, never per element. */
        op_index(w, LOCAL_GET, SHIFT); i32(w, REPEAT_MOVE); byte(w, 0x71); begin_if(w);
        op_index(w, LOCAL_GET, SHIFT); op_index(w, 0x12, span_fn + 2); byte(w, END);
    }
    op_index(w, GET, RCX);
    byte(w, I64_EQZ);
    begin_if(w);
    byte(w, RETURN); /* Even a noncanonical RDI is untouched. */
    byte(w, END);
    i32(w, 1);
    op_index(w, LOCAL_GET, SHIFT);
    byte(w, I32_SHL);
    op_index(w, LOCAL_SET, WIDTH);
    direction(w);
    op_index(w, LOCAL_SET, BACKWARD);
    uniform_pattern(w);
    byte(w, 0x03); byte(w, 0x40); /* One iteration per admitted span. */
    op_index(w, GET, RDI);
    op_index(w, LOCAL_GET, WIDTH);
    byte(w, I64_FROM_BOOL);
    op_index(w, LOCAL_GET, BACKWARD); i32(w, 2);
    op_index(w, 0x10, span_fn);
    op_index(w, TEE, SPAN);
    byte(w, I64_EQZ);
    begin_if(w);
    byte(w, 0); /* No whole writable element remains. */
    byte(w, END);
    op_index(w, LOCAL_GET, SPAN);
    i64(w, 32);
    byte(w, I64_SHRU);
    byte(w, I32_WRAP);
    op_index(w, LOCAL_GET, SHIFT);
    byte(w, I32_SHRU);
    op_index(w, LOCAL_SET, ELEMENTS);
    /* The span bound fits u32, but the *comparison* with RCX must not wrap. */
    op_index(w, GET, RCX);
    byte(w, I32_WRAP);
    op_index(w, LOCAL_GET, ELEMENTS);
    op_index(w, GET, RCX);
    op_index(w, LOCAL_GET, ELEMENTS);
    byte(w, I64_FROM_BOOL);
    byte(w, I64_LTU);
    byte(w, SELECT);
    op_index(w, TEE, ELEMENTS);
    op_index(w, LOCAL_GET, SHIFT);
    byte(w, I32_SHL);
    op_index(w, LOCAL_SET, BYTES);
    op_index(w, LOCAL_GET, SPAN);
    byte(w, I32_WRAP);
    op_index(w, LOCAL_GET, BYTES);
    op_index(w, LOCAL_GET, WIDTH);
    byte(w, I32_SUB);
    i32(w, 0);
    op_index(w, LOCAL_GET, BACKWARD);
    byte(w, SELECT);
    byte(w, I32_SUB);
    op_index(w, TEE, CURSOR);
    op_index(w, LOCAL_GET, BYTES);
    byte(w, I32_ADD);
    op_index(w, LOCAL_SET, LIMIT);
    fill_span(w);
    op_index(w, GET, RDI);
    i64(w, 0);
    op_index(w, LOCAL_GET, BYTES);
    byte(w, I64_FROM_BOOL);
    byte(w, I64_SUB);
    op_index(w, LOCAL_GET, BYTES);
    byte(w, I64_FROM_BOOL);
    op_index(w, LOCAL_GET, BACKWARD);
    byte(w, SELECT);
    byte(w, I64_ADD);
    op_index(w, SET, RDI);
    op_index(w, GET, RCX);
    op_index(w, LOCAL_GET, ELEMENTS);
    byte(w, I64_FROM_BOOL);
    byte(w, I64_SUB);
    op_index(w, SET, RCX);
    op_index(w, GET, RCX);
    byte(w, I64_EQZ);
    byte(w, 0x45);
    op_index(w, 0x0d, 0);
    byte(w, END);
    byte(w, END);
    close_size(w, body);
}
