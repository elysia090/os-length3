#include "wasm.h"

/* The initial mmap operation replaces a range of already admitted anonymous
   heap pages by one coalesced inaccessible interval. It never mutates the
   code image, stack, host mappings, or program break. No file descriptor is
   accessed for MAP_ANONYMOUS. Header-level unsupported forms remain traps. */
enum { RAX=0, RDX=2, RSI=6, RDI=7, R9=9, R10=10, PAGE_END=3 };
static void refuse(Writer *w, int err) {
    const_register(w, RAX, (uint64_t)(int64_t)-err);
    i32(w, UINT32_MAX); byte(w, RETURN); /* resume the syscall site */
}
static void reject_misaligned(Writer *w, unsigned reg) {
    op_index(w, GET, reg); i64(w, 4095); byte(w, I64_AND);
    byte(w, I64_EQZ); byte(w, 0x45);
    begin_if(w); refuse(w, 22); byte(w, END);
}
void wasm_guard_map(Writer *w, const Elf *e, unsigned heap) {
    /* Only private anonymous MAP_FIXED with PROT_NONE. */
    op_index(w, GET, R10); i64(w, 0x32); byte(w, I64_EQ);
    op_index(w, GET, RDX); byte(w, I64_EQZ); byte(w, 0x71); byte(w, 0x45);
    begin_if(w); byte(w, 0); byte(w, END);
    reject_misaligned(w, RDI); reject_misaligned(w, R9);
    op_index(w, GET, RSI); byte(w, I64_EQZ);
    begin_if(w); refuse(w, 22); byte(w, END);
    /* Nonzero aligned offsets are not part of this profile. */
    op_index(w, GET, R9); byte(w, I64_EQZ); byte(w, 0x45);
    begin_if(w); byte(w, 0); byte(w, END);
    if (!heap) { refuse(w, 12); return; }

    uint64_t base=heap_base(e);
    unsigned lo=heap+GUARD_LO, hi=heap+GUARD_HI, mapped=heap+HEAP_MAPPED;
    /* A full 64-bit bounds check before any round-up also excludes wrap. */
    op_index(w, GET, RDI); i64(w, base); byte(w, I64_LTU);
    op_index(w, GET, RDI); op_index(w, GET, mapped); byte(w, I64_GEU); byte(w, 0x72);
    op_index(w, GET, mapped); op_index(w, GET, RDI); byte(w, I64_SUB);
    op_index(w, GET, RSI); byte(w, I64_LTU); byte(w, 0x72);
    begin_if(w); refuse(w, 12); byte(w, END);
    op_index(w, GET, RDI); op_index(w, GET, RSI); byte(w, I64_ADD);
    i64(w, 4095); byte(w, I64_ADD); i64(w, ~UINT64_C(4095)); byte(w, I64_AND);
    op_index(w, LOCAL_SET, PAGE_END);

    op_index(w, GET, hi); i64(w, base); byte(w, I64_EQ);
    begin_if(w); /* Empty guard. */
    op_index(w, GET, RDI); op_index(w, SET, lo);
    op_index(w, LOCAL_GET, PAGE_END); op_index(w, SET, hi);
    byte(w, 0x05);
    /* Touching or overlapping inaccessible pages are the same guard.
       A second disjoint one exceeds this profile's mapping budget. */
    op_index(w, LOCAL_GET, PAGE_END); op_index(w, GET, lo); byte(w, I64_LTU);
    op_index(w, GET, hi); op_index(w, GET, RDI); byte(w, I64_LTU); byte(w, 0x72);
    begin_if(w); refuse(w, 12); byte(w, END);
    op_index(w, GET, RDI); op_index(w, GET, lo); byte(w, I64_LTU);
    begin_if(w); op_index(w, GET, RDI); op_index(w, SET, lo); byte(w, END);
    op_index(w, GET, hi); op_index(w, LOCAL_GET, PAGE_END); byte(w, I64_LTU);
    begin_if(w); op_index(w, LOCAL_GET, PAGE_END); op_index(w, SET, hi); byte(w, END);
    byte(w, END);
    op_index(w, GET, RDI); op_index(w, SET, RAX);
}
