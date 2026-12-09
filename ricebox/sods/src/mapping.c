#include "wasm.h"

/* Two private guest mappings: an inaccessible guard in the brk heap,
   or a fresh nonfixed RW extent in the disjoint anonymous window. Neither
   touches host mappings or host descriptors. Unsupported operations trap. */
enum { RAX=0, RDX=2, RSI=6, RDI=7, R9=9, R10=10 };
static void refuse(Writer *w, int err) {
    const_register(w, RAX, (uint64_t)(int64_t)-err);
    i32(w, UINT32_MAX); byte(w, RETURN); /* resume the syscall site */
}
static void reject_misaligned(Writer *w, unsigned reg) {
    op_index(w, GET, reg); i64(w, 4095); byte(w, I64_AND);
    byte(w, I64_EQZ); byte(w, 0x45);
    begin_if(w); refuse(w, 22); byte(w, END);
}
static void length_and_offset(Writer *w) {
    reject_misaligned(w,R9);
    op_index(w,GET,RSI); byte(w,I64_EQZ);
    begin_if(w); refuse(w,22); byte(w,END);
    /* A nonzero aligned offset is outside this explicit anonymous profile. */
    op_index(w,GET,R9); byte(w,I64_EQZ); byte(w,0x45);
    begin_if(w); byte(w,0); byte(w,END);
}
static void guard_map(Writer *w, const Elf *e, unsigned heap) {
    op_index(w,GET,R10); i64(w,0x32); byte(w,I64_EQ);
    op_index(w,GET,RDX); byte(w,I64_EQZ); byte(w,0x71); byte(w,0x45);
    begin_if(w); byte(w,0); byte(w,END);
    reject_misaligned(w,RDI); length_and_offset(w);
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
    op_index(w, LOCAL_SET, MAP_END);

    op_index(w, GET, hi); i64(w, base); byte(w, I64_EQ);
    begin_if(w); /* Empty guard. */
    op_index(w, GET, RDI); op_index(w, SET, lo);
    op_index(w, LOCAL_GET, MAP_END); op_index(w, SET, hi);
    byte(w, 0x05);
    /* Touching or overlapping inaccessible pages are the same guard.
       A second disjoint one exceeds this profile's mapping budget. */
    op_index(w, LOCAL_GET, MAP_END); op_index(w, GET, lo); byte(w, I64_LTU);
    op_index(w, GET, hi); op_index(w, GET, RDI); byte(w, I64_LTU); byte(w, 0x72);
    begin_if(w); refuse(w, 12); byte(w, END);
    op_index(w, GET, RDI); op_index(w, GET, lo); byte(w, I64_LTU);
    begin_if(w); op_index(w, GET, RDI); op_index(w, SET, lo); byte(w, END);
    op_index(w, GET, hi); op_index(w, LOCAL_GET, MAP_END); byte(w, I64_LTU);
    begin_if(w); op_index(w, LOCAL_GET, MAP_END); op_index(w, SET, hi); byte(w, END);
    byte(w, END);
    op_index(w, GET, RDI); op_index(w, SET, RAX);
}

static void anonymous_rw(Writer *w, const Elf *e, unsigned state) {
    length_and_offset(w);
    if (!state) { refuse(w,12); return; }
    uint64_t base=anon_base(e);
    unsigned end=state+ANON_MAPPED;
    /* Bound the raw u64 length against the remaining aligned VA window
       before rounding, wrapping or allocating. The file descriptor is ignored. */
    i64(w,base+MAX_ARENA); op_index(w,GET,end); byte(w,I64_SUB);
    op_index(w,GET,RSI); byte(w,I64_LTU);
    begin_if(w); refuse(w,12); byte(w,END);
    op_index(w,GET,end); i64(w,base); byte(w,I64_SUB); byte(w,I32_WRAP);
    op_index(w,0x22,ARENA_OLD);
    op_index(w,GET,RSI); byte(w,I32_WRAP); i32(w,4095); byte(w,0x6a);
    i32(w,~4095u); byte(w,0x71); byte(w,0x6a); op_index(w,LOCAL_SET,ARENA_NEXT);
    wasm_reserve_arena(w,state+ANON_PHYS,state+ANON_HIGH,0);
    wasm_expose_pages(w,state+ANON_HIGH,state+ANON_PHYS);
    op_index(w,GET,end); op_index(w,SET,RAX);
    i64(w,base); op_index(w,LOCAL_GET,ARENA_NEXT); byte(w,I64_FROM_BOOL); byte(w,I64_ADD); op_index(w,SET,end);
}
void wasm_mmap(Writer *w, const Elf *e, unsigned state) {
    op_index(w,GET,R10); i64(w,0x22); byte(w,I64_EQ);
    op_index(w,GET,RDX); i64(w,3); byte(w,I64_EQ); byte(w,0x71);
    op_index(w,GET,RDI); byte(w,I64_EQZ); byte(w,0x71);
    begin_if(w); anonymous_rw(w,e,state); byte(w,0x05); guard_map(w,e,state); byte(w,END);
}
