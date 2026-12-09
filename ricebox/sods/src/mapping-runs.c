#include "wasm.h"

/* Private anonymous VA: 4096 pages, one bit per inaccessible interior page.
   A second 64-bit word names the 64 nonempty words. Thus the nearest hole
   in either direction costs at most two indexed loads, independent of mmap
   history. Contiguous arenas take the original bound/offset path. */
enum { WORD=4, OTHER, PAGE, SUMMARY, BITS, BIT, CANDIDATES, RUN_LO, RUN_HI };
enum { ELSE=0x05, TEE=0x22, I32_ADD=0x6a, I32_AND=0x71, I32_SHL=0x74,I32_SHR=0x76,
       CLZ=0x79,CTZ=0x7a,SHL=0x86,SHR=0x88 };
static uint32_t hole_index(const Elf *e) { return dynamic_offset(e)-ANON_INDEX_BYTES; }
static void word_address(Writer *w, unsigned word) {
    op_index(w,LOCAL_GET,word); i32(w,3);byte(w,I32_SHL);
}
static void load64(Writer *w,unsigned off) {byte(w,0x29);uleb(w,3);uleb(w,off);}
static void store64(Writer *w,unsigned off){byte(w,0x37);uleb(w,3);uleb(w,off);}
static void one_bit(Writer *w,unsigned value){i64(w,1);op_index(w,LOCAL_GET,value);byte(w,I64_FROM_BOOL);byte(w,SHL);}
static void if64(Writer *w){byte(w,0x04);byte(w,W_I64);}
void wasm_anon_locals(Writer *w,unsigned nparams) {
    uleb(w,2);uleb(w,7-nparams);byte(w,W_I32);uleb(w,6);byte(w,W_I64);
}
/* Emit the virtual boundary adjacent to the nearest occupied hole bit. */
static void bound_at(Writer *w,unsigned group,unsigned candidates,int lower,uint64_t base) {
    op_index(w,LOCAL_GET,group);byte(w,I64_FROM_BOOL);i64(w,6);byte(w,SHL);
    if(lower)i64(w,64);
    op_index(w,LOCAL_GET,candidates);byte(w,lower?CLZ:CTZ);
    if(lower)byte(w,I64_SUB);/* previous hole page + 1 */
    byte(w,I64_ADD);i64(w,12);byte(w,SHL);i64(w,base);byte(w,I64_ADD);
}
static void bound(Writer *w,const Elf *e,Region outer,int lower){
    /* Local candidates on this side of the selected (known mapped) page. */
    if(!lower)i64(w,0);
    op_index(w,LOCAL_GET,BIT);if(lower)i64(w,1);byte(w,I64_SUB);
    op_index(w,LOCAL_GET,BITS);byte(w,I64_AND);op_index(w,TEE,CANDIDATES);byte(w,I64_EQZ);
    if64(w);
    /* If this group has none, locate the nearest nonempty group. Exclude
       this group, including word 63 without shifting by an invalid 64. */
    if(!lower)i64(w,0);
    one_bit(w,WORD);
    if(lower)i64(w,1);else{i64(w,1);byte(w,SHL);}
    byte(w,I64_SUB);op_index(w,LOCAL_GET,SUMMARY);byte(w,I64_AND);
    op_index(w,TEE,CANDIDATES);byte(w,I64_EQZ);if64(w);
    region_bound(w,lower?outer.lo:outer.hi);
    byte(w,ELSE);
    if(lower)i64(w,63);
    op_index(w,LOCAL_GET,CANDIDATES);byte(w,lower?CLZ:CTZ);if(lower)byte(w,I64_SUB);
    byte(w,I32_WRAP);op_index(w,LOCAL_SET,OTHER);
    word_address(w,OTHER);load64(w,hole_index(e)+8);op_index(w,LOCAL_SET,CANDIDATES);
    bound_at(w,OTHER,CANDIDATES,lower,outer.origin);byte(w,END);
    byte(w,ELSE);bound_at(w,WORD,CANDIDATES,lower,outer.origin);byte(w,END);
    op_index(w,LOCAL_SET,lower?RUN_LO:RUN_HI);
}
void wasm_anon_runs(Writer *w,const Elf *e,RegionEmitter leaf,Region r){
    i32(w,0);load64(w,hole_index(e));op_index(w,TEE,SUMMARY);byte(w,I64_EQZ);
    begin_if(w);leaf(w,r);byte(w,ELSE);
    op_index(w,LOCAL_GET,0);i64(w,r.origin);byte(w,I64_GEU);
    op_index(w,LOCAL_GET,0);region_bound(w,r.hi);byte(w,I64_LTU);byte(w,I32_AND);
    begin_if(w);op_index(w,LOCAL_GET,0);i64(w,r.origin);byte(w,I64_SUB);byte(w,I32_WRAP);
    i32(w,12);byte(w,I32_SHR);op_index(w,TEE,PAGE);i32(w,6);byte(w,I32_SHR);op_index(w,LOCAL_SET,WORD);
    one_bit(w,PAGE);op_index(w,LOCAL_SET,BIT);/* Wasm masks the shift by 63. */
    word_address(w,WORD);load64(w,hole_index(e)+8);op_index(w,TEE,BITS);
    op_index(w,LOCAL_GET,BIT);byte(w,I64_AND);byte(w,I64_EQZ);begin_if(w);
    bound(w,e,r,1);bound(w,e,r,0);
    r.lo=(Bound){.local=RUN_LO};r.hi=(Bound){.local=RUN_HI};
    leaf(w,r);byte(w,END);byte(w,END);byte(w,END);
}

/* Unmap pages within the admitted private arena. Never unmap the stack,
   the program image or the host's address space. RAX owns every errno. */
void wasm_munmap(Writer *w,const Elf *e,unsigned state){
    enum{RDI=7,RSI=6,FIRST=0,LAST=1,SUFFIX=2,NEW_BITS=3,GROUP=4,MASK=5};
    uint64_t base=anon_base(e);
    op_index(w,GET,RDI);i64(w,4095);byte(w,I64_AND);byte(w,I64_EQZ);byte(w,0x45);
    op_index(w,GET,RSI);byte(w,I64_EQZ);byte(w,0x72);
    op_index(w,GET,RDI);i64(w,TASK_END);byte(w,I64_GEU);byte(w,0x72);
    i64(w,TASK_END);op_index(w,GET,RDI);byte(w,I64_SUB);op_index(w,GET,RSI);byte(w,I64_LTU);byte(w,0x72);
    begin_if(w);wasm_syscall_result(w,-22);byte(w,END);
    if(!state){byte(w,0);return;}
    op_index(w,GET,RDI);i64(w,base);byte(w,I64_LTU);
    op_index(w,GET,RDI);i64(w,base+MAX_ARENA);byte(w,I64_GEU);byte(w,0x72);
    op_index(w,GET,RDI);op_index(w,GET,RSI);byte(w,I64_ADD);i64(w,base+MAX_ARENA);byte(w,0x56);byte(w,0x72);
    begin_if(w);byte(w,0);byte(w,END);
    unsigned end=state+ANON_MAPPED;
    op_index(w,GET,RDI);op_index(w,GET,end);byte(w,I64_GEU);
    begin_if(w);wasm_syscall_result(w,0);byte(w,END);/* released/tail pages */
    op_index(w,GET,RDI);i64(w,base);byte(w,I64_SUB);byte(w,I32_WRAP);
    i32(w,12);byte(w,I32_SHR);op_index(w,LOCAL_SET,FIRST);
    op_index(w,GET,RDI);op_index(w,GET,RSI);byte(w,I64_ADD);i64(w,4095);byte(w,I64_ADD);
    i64(w,~UINT64_C(4095));byte(w,I64_AND);op_index(w,TEE,NEW_BITS);op_index(w,GET,end);byte(w,I64_GEU);
    op_index(w,TEE,SUFFIX);if64(w);op_index(w,GET,end);byte(w,ELSE);op_index(w,LOCAL_GET,NEW_BITS);byte(w,END);
    i64(w,base+1);byte(w,I64_SUB);byte(w,I32_WRAP);i32(w,12);byte(w,I32_SHR);op_index(w,LOCAL_SET,LAST);
    /* One update per intersecting 64-page group. A discarded suffix clears
       hole bits before shrinking the outer bound; on re-exposure the common
       high-water rule zeroes only previously used physical pages. */
    op_index(w,LOCAL_GET,FIRST);i32(w,6);byte(w,I32_SHR);op_index(w,LOCAL_SET,GROUP);
    byte(w,0x03);byte(w,0x40);
    op_index(w,LOCAL_GET,GROUP);op_index(w,LOCAL_GET,FIRST);i32(w,6);byte(w,I32_SHR);byte(w,0x46);
    if64(w);i64(w,0);one_bit(w,FIRST);byte(w,I64_SUB);byte(w,ELSE);i64(w,UINT64_MAX);byte(w,END);
    op_index(w,LOCAL_GET,GROUP);op_index(w,LOCAL_GET,LAST);i32(w,6);byte(w,I32_SHR);byte(w,0x46);
    if64(w);i64(w,UINT64_MAX);i64(w,63);op_index(w,LOCAL_GET,LAST);byte(w,I64_FROM_BOOL);byte(w,I64_SUB);byte(w,SHR);
    byte(w,ELSE);i64(w,UINT64_MAX);byte(w,END);byte(w,I64_AND);op_index(w,LOCAL_SET,MASK);
    word_address(w,GROUP);load64(w,hole_index(e)+8);op_index(w,LOCAL_SET,NEW_BITS);
    op_index(w,LOCAL_GET,SUFFIX);if64(w);
    op_index(w,LOCAL_GET,NEW_BITS);op_index(w,LOCAL_GET,MASK);i64(w,UINT64_MAX);byte(w,I64_XOR);byte(w,I64_AND);
    byte(w,ELSE);op_index(w,LOCAL_GET,NEW_BITS);op_index(w,LOCAL_GET,MASK);byte(w,I64_OR);
    byte(w,END);op_index(w,LOCAL_SET,NEW_BITS);
    word_address(w,GROUP);op_index(w,LOCAL_GET,NEW_BITS);store64(w,hole_index(e)+8);
    i32(w,0);i32(w,0);load64(w,hole_index(e));op_index(w,LOCAL_SET,MASK);
    op_index(w,LOCAL_GET,NEW_BITS);byte(w,I64_EQZ);if64(w);
    op_index(w,LOCAL_GET,MASK);one_bit(w,GROUP);i64(w,UINT64_MAX);byte(w,I64_XOR);byte(w,I64_AND);
    byte(w,ELSE);op_index(w,LOCAL_GET,MASK);one_bit(w,GROUP);byte(w,I64_OR);byte(w,END);store64(w,hole_index(e));
    op_index(w,LOCAL_GET,GROUP);i32(w,1);byte(w,I32_ADD);op_index(w,TEE,GROUP);
    op_index(w,LOCAL_GET,LAST);i32(w,6);byte(w,I32_SHR);byte(w,0x4d);op_index(w,0x0d,0);byte(w,END);
    op_index(w,LOCAL_GET,SUFFIX);begin_if(w);op_index(w,GET,RDI);op_index(w,SET,end);byte(w,END);
    wasm_syscall_result(w,0);
}
