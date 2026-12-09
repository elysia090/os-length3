#include "wasm.h"

/* The logical break has byte precision; admission has 4 KiB precision.
   Wasm cannot shrink its 64 KiB pages. Shrink in O(1), retaining only
   a high-water mark to clear pages if they are ever exposed again. */
enum { ADD32=0x6a, SUB32=0x6b, AND32=0x71, GT32=0x4b, LT32=0x49 };
enum { RAX=0, RDI=7 };
static void extent(Writer *w, unsigned address, uint64_t base) {
    op_index(w, GET, address); i64(w, base); byte(w, I64_SUB); byte(w, I32_WRAP);
}
void wasm_expose_pages(Writer *w, unsigned high, uint32_t physical) {
    /* Reused interval = [ARENA_OLD, min(ARENA_NEXT, high)); untouched pages are zero. */
    op_index(w, LOCAL_GET, ARENA_NEXT); op_index(w, GET, high);
    op_index(w, LOCAL_GET, ARENA_NEXT); op_index(w, GET, high); byte(w, LT32); byte(w, 0x1b);
    op_index(w, 0x22, ARENA_TEMP); op_index(w, LOCAL_GET, ARENA_OLD); byte(w, GT32);
    begin_if(w);
    op_index(w, LOCAL_GET, ARENA_OLD); op_index(w, GET, physical); byte(w, ADD32); i32(w, 0);
    op_index(w, LOCAL_GET, ARENA_TEMP); op_index(w, LOCAL_GET, ARENA_OLD); byte(w, SUB32);
    byte(w, 0xfc); uleb(w, 11); byte(w, 0); /* memory.fill */
    byte(w, END);
    op_index(w, LOCAL_GET, ARENA_NEXT); op_index(w, GET, high); byte(w, GT32);
    begin_if(w);
    op_index(w, LOCAL_GET, ARENA_NEXT); op_index(w, SET, high);
    byte(w, END);
}
void wasm_brk(Writer *w, const Elf *e, unsigned logical) {
    uint64_t base=heap_base(e), ceiling=heap_limit(e);
    if (!logical || base==ceiling) {
        const_register(w, RAX, base);
        return; /* No room before the fixed stack or user address ceiling. */
    }
    unsigned mapped=logical+HEAP_MAPPED, high=logical+HEAP_HIGH;
    unsigned physical=logical+HEAP_PHYS;

    /* Validate the full unsigned address before any width reduction. Query
       (zero), below-base, oversized, or colliding requests return the old break. */
    op_index(w, GET, RDI); i64(w, base); byte(w, I64_GEU);
    op_index(w, GET, RDI); i64(w, ceiling); byte(w, I64_LEU); byte(w, AND32);
    begin_if(w);
    extent(w, RDI, base); i32(w, 4095); byte(w, ADD32); i32(w, ~4095u); byte(w, AND32);
    op_index(w, LOCAL_SET, ARENA_NEXT);
    extent(w, mapped, base); op_index(w, LOCAL_SET, ARENA_OLD);
    op_index(w, LOCAL_GET, ARENA_NEXT); op_index(w, LOCAL_GET, ARENA_OLD); byte(w, 0x47);
    begin_if(w); /* The page boundary actually moved. */
    op_index(w, LOCAL_GET, ARENA_NEXT); op_index(w, LOCAL_GET, ARENA_OLD); byte(w, GT32);
    begin_if(w);
    wasm_reserve_arena(w, physical, high, logical);
    wasm_expose_pages(w, high, physical);
    byte(w, 0x05); /* A shrink unmaps any intersecting suffix of the guard. */
    op_index(w, LOCAL_GET, ARENA_NEXT); byte(w, I64_FROM_BOOL); i64(w, base); byte(w, I64_ADD);
    op_index(w, LOCAL_SET, MAP_END);
    op_index(w, LOCAL_GET, MAP_END); op_index(w, GET, logical+GUARD_LO); byte(w, I64_LEU);
    begin_if(w);
    const_register(w, logical+GUARD_LO, base); const_register(w, logical+GUARD_HI, base);
    byte(w, 0x05);
    op_index(w, LOCAL_GET, MAP_END); op_index(w, GET, logical+GUARD_HI); byte(w, I64_LTU);
    begin_if(w); op_index(w, LOCAL_GET, MAP_END); op_index(w, SET, logical+GUARD_HI); byte(w, END);
    byte(w, END); byte(w, END);
    op_index(w, LOCAL_GET, ARENA_NEXT); byte(w, I64_FROM_BOOL); i64(w, base); byte(w, I64_ADD);
    op_index(w, SET, mapped);
    byte(w, END);
    op_index(w, GET, RDI); op_index(w, SET, logical);
    byte(w, END);
    op_index(w, GET, logical); op_index(w, SET, RAX);
}
