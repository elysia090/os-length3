#include "wasm.h"

/* One contiguous private extent per arena. Capacity is in 64 KiB Wasm pages;
   physical addresses are i32 bytes. Existing capacity costs no copy or grow. */
enum { ADD=0x6a, SUB=0x6b, SHL=0x74, SHR=0x76, GT=0x4b, LT=0x49, EQ=0x46, L_TEE=0x22 };
static void pages(Writer *w) { byte(w,0x3f); byte(w,0); }
static void checked_grow(Writer *w, unsigned refusal_break) {
    byte(w,0x40); byte(w,0); op_index(w,L_TEE,ARENA_PLACE); i32(w,UINT32_MAX); byte(w,EQ);
    begin_if(w);
    if (refusal_break) op_index(w,GET,refusal_break); else i64(w,(uint64_t)-12);
    op_index(w,SET,0); i32(w,UINT32_MAX); byte(w,RETURN); byte(w,END);
}
void wasm_reserve_arena(Writer *w, unsigned phys, unsigned high, unsigned refusal_break) {
    unsigned cap=phys+1; /* corresponding HEAP_CAP or ANON_CAP */
    op_index(w,LOCAL_GET,ARENA_NEXT); i32(w,65535); byte(w,ADD);
    i32(w,16); byte(w,SHR); op_index(w,L_TEE,ARENA_TEMP);
    op_index(w,GET,cap); byte(w,GT); begin_if(w);
    op_index(w,GET,phys); i32(w,16); byte(w,SHR); op_index(w,GET,cap); byte(w,ADD);
    pages(w); byte(w,EQ); begin_if(w);
    /* This extent is last: append just the additional pages in place. */
    op_index(w,LOCAL_GET,ARENA_TEMP); op_index(w,GET,cap); byte(w,SUB); checked_grow(w,refusal_break);
    byte(w,0x05);
    /* Another arena follows. Relocate only this one to fresh zero pages;
       round its new capacity up to at least double, capped at MAX_ARENA. */
    op_index(w,GET,cap); i32(w,1); byte(w,SHL); op_index(w,LOCAL_SET,ARENA_PLACE);
    op_index(w,LOCAL_GET,ARENA_PLACE); i32(w,MAX_ARENA/65536); byte(w,GT); begin_if(w);
    i32(w,MAX_ARENA/65536); op_index(w,LOCAL_SET,ARENA_PLACE); byte(w,END);
    op_index(w,LOCAL_GET,ARENA_TEMP); op_index(w,LOCAL_GET,ARENA_PLACE); byte(w,LT); begin_if(w);
    op_index(w,LOCAL_GET,ARENA_PLACE); op_index(w,LOCAL_SET,ARENA_TEMP); byte(w,END);
    op_index(w,LOCAL_GET,ARENA_TEMP); checked_grow(w,refusal_break);
    /* All fallible work succeeded. Both spans are already allocated;
       the old live extent is at most its capacity, including guarded bytes. */
    op_index(w,LOCAL_GET,ARENA_PLACE); i32(w,16); byte(w,SHL); op_index(w,LOCAL_SET,ARENA_PLACE);
    op_index(w,LOCAL_GET,ARENA_OLD); begin_if(w); /* No copy at first allocation. */
    op_index(w,LOCAL_GET,ARENA_PLACE); op_index(w,GET,phys); op_index(w,LOCAL_GET,ARENA_OLD);
    byte(w,0xfc); uleb(w,10); byte(w,0); byte(w,0); byte(w,END); /* memory.copy */
    op_index(w,LOCAL_GET,ARENA_PLACE); op_index(w,SET,phys);
    if (high) { op_index(w,LOCAL_GET,ARENA_OLD); op_index(w,SET,high); }
    byte(w,END);
    op_index(w,LOCAL_GET,ARENA_TEMP); op_index(w,SET,cap); byte(w,END);
}
